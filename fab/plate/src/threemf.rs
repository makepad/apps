//! 3MF export (3D Manufacturing Format core specification): an OPC zip
//! package with one model part holding every plate part as its own object,
//! in millimetres, with a base-material entry per filament/colour so each
//! object keeps its material and display colour.
//!
//! Package layout:
//! - `[Content_Types].xml`: the `rels` and `model` content types.
//! - `_rels/.rels`: the start-part relationship to `/3D/3dmodel.model`.
//! - `3D/3dmodel.model`: `<model unit="millimeter">` with `<basematerials>`,
//!   one `<object type="model">` per part (`pid`/`pindex` naming its material)
//!   and one `<build><item>` per object. Parts are already in printer
//!   coordinates, so items carry no transform.
//!
//! A part painted in more than one material names each triangle's own
//! (`pid`/`p1`); a triangle the paint's boundary crosses is cut along it
//! first ([`painted`]), so the colours meet on the boundary, not on the
//! mesh's edges.

use crate::{fmt_mm, Part, Plate};
use makepad_zip_file::writer::{ZipMethod, ZipWriteError, ZipWriter};

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
 <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
 <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;

pub const MODEL_PATH: &str = "3D/3dmodel.model";

/// Metadata written into the model part.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub title: String,
    pub designer: String,
}

/// Linear 0..1 to an sRGB byte.
fn srgb_byte(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// `#RRGGBBAA` in sRGB, as 3MF's `displaycolor` wants it.
pub fn display_color(linear: [f32; 4]) -> String {
    format!(
        "#{:02X}{:02X}{:02X}{:02X}",
        srgb_byte(linear[0]),
        srgb_byte(linear[1]),
        srgb_byte(linear[2]),
        (linear[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    )
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
}

type Material = (u32, [f32; 4]);

/// A painted part's mesh by material: its vertices (the part's own, then the cut points) and
/// each triangle with the paint slot it shows.
struct Painted {
    positions: Vec<[f64; 3]>,
    triangles: Vec<([u32; 3], u8)>,
}

/// How finely a boundary's place on an edge is searched: the edge halved this often.
const CUT_STEPS: usize = 12;

/// Cuts a mesh along its paint's boundaries. An edge is cut only where its two ends differ, at
/// the one point both triangles on it find, so the cut mesh is as closed as the mesh was. The
/// paint is read at the vertices and each triangle's centre: a patch smaller than a triangle
/// that holds neither is not seen, and one that holds only the centre is cut round it roughly.
struct Cutter<'a> {
    slot_at: &'a dyn Fn([f64; 3]) -> u8,
    positions: Vec<[f64; 3]>,
    /// The slot at each of the mesh's own vertices, sampled once.
    slots: Vec<Option<u8>>,
    /// The cut vertex on an edge, by its ends (lower index first).
    cuts: std::collections::HashMap<(u32, u32), u32>,
    triangles: Vec<([u32; 3], u8)>,
}

impl Cutter<'_> {
    fn slot(&mut self, v: u32) -> u8 {
        match self.slots[v as usize] {
            Some(s) => s,
            None => {
                let s = (self.slot_at)(self.positions[v as usize]);
                self.slots[v as usize] = Some(s);
                s
            }
        }
    }

    fn push(&mut self, p: [f64; 3], slot: Option<u8>) -> u32 {
        self.positions.push(p);
        self.slots.push(slot);
        (self.positions.len() - 1) as u32
    }

    /// Where the slot stops being `a`'s on the way from `a` to `b` (their slots differ), by
    /// bisection, kept off the two ends so no triangle collapses.
    fn boundary(&self, a: [f64; 3], b: [f64; 3], slot_a: u8) -> [f64; 3] {
        let at = |t: f64| std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..CUT_STEPS {
            let mid = 0.5 * (lo + hi);
            if (self.slot_at)(at(mid)) == slot_a {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        at((0.5 * (lo + hi)).clamp(1e-3, 1.0 - 1e-3))
    }

    /// The cut vertex of edge `a b`, whose ends differ: the same for both triangles on it.
    fn cut(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (a.min(b), a.max(b));
        if let Some(&v) = self.cuts.get(&(a, b)) {
            return v;
        }
        let slot_a = self.slot(a);
        let p = self.boundary(self.positions[a as usize], self.positions[b as usize], slot_a);
        let v = self.push(p, None);
        self.cuts.insert((a, b), v);
        v
    }

    fn emit(&mut self, t: [u32; 3], slot: u8) {
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            self.triangles.push((t, slot));
        }
    }

    /// One triangle, cut where its paint changes. `depth` 0 is a triangle of the mesh; a piece
    /// of one that still holds a different colour inside is cut once more.
    fn triangle(&mut self, t: [u32; 3], depth: usize) {
        let s = t.map(|v| self.slot(v));
        let p = t.map(|v| self.positions[v as usize]);
        if s[0] == s[1] && s[1] == s[2] {
            let centre = std::array::from_fn(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0);
            let inside = if depth < 2 { (self.slot_at)(centre) } else { s[0] };
            if inside == s[0] {
                return self.emit(t, s[0]);
            }
            // A colour that touches no corner: cut round the middle, leaving the edges whole.
            let m = self.push(centre, Some(inside));
            for k in 0..3 {
                self.triangle([t[k], t[(k + 1) % 3], m], depth + 1);
            }
            return;
        }
        if s[0] != s[1] && s[1] != s[2] && s[0] != s[2] {
            // Three colours: a corner each, the middle its own.
            let cuts = [self.cut(t[0], t[1]), self.cut(t[1], t[2]), self.cut(t[2], t[0])];
            let centre = std::array::from_fn(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0);
            let inside = (self.slot_at)(centre);
            for k in 0..3 {
                self.emit([t[k], cuts[k], cuts[(k + 2) % 3]], s[k]);
            }
            return self.emit(cuts, inside);
        }
        // One corner `a` differs from `b` and `c`: cut its two edges at `ab` and `ca`, and bend
        // the cut to the boundary once more between them, at a vertex inside the triangle.
        let k = (0..3).find(|&k| s[k] != s[(k + 1) % 3] && s[k] != s[(k + 2) % 3]).unwrap();
        let [a, b, c] = [t[k], t[(k + 1) % 3], t[(k + 2) % 3]];
        let (ab, ca) = (self.cut(a, b), self.cut(c, a));
        let [pa, pb, pc] = [p[k], p[(k + 1) % 3], p[(k + 2) % 3]];
        let (pab, pca) = (self.positions[ab as usize], self.positions[ca as usize]);
        let share = |q: [f64; 3], to: [f64; 3]| {
            let (d, l): ([f64; 3], [f64; 3]) = (std::array::from_fn(|i| q[i] - pa[i]), std::array::from_fn(|i| to[i] - pa[i]));
            ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) / (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).max(1e-300)).sqrt()
        };
        let (u, v) = (share(pab, pb), share(pca, pc));
        // From `a` through the middle of the cut to the far edge.
        let far: [f64; 3] = std::array::from_fn(|i| pa[i] + (u * (pb[i] - pa[i]) + v * (pc[i] - pa[i])) / (u + v));
        if (self.slot_at)(far) == s[k] {
            self.emit([a, ab, ca], s[k]);
            self.emit([ab, b, c], s[(k + 1) % 3]);
            return self.emit([ab, c, ca], s[(k + 1) % 3]);
        }
        let bend = self.boundary(pa, far, s[k]);
        let r = self.push(bend, None);
        self.emit([a, ab, r], s[k]);
        self.emit([a, r, ca], s[k]);
        for (x, y) in [(ab, b), (b, c), (c, ca)] {
            self.emit([r, x, y], s[(k + 1) % 3]);
        }
    }
}

/// A part's mesh cut along its colour paint and its triangles' slots, or `None` when one slot
/// covers it (unpainted parts, and paint that holds no second colour, are not sampled at all).
///
/// Cost: one paint sample per vertex and per triangle; a triangle the boundary crosses takes
/// `CUT_STEPS` more per cut and becomes three to five.
fn painted(part: &Part) -> Option<(Painted, u8)> {
    let paint = part.paint.as_ref().filter(|p| p.colors.len() > 1)?;
    let slot_at = |p: [f64; 3]| (paint.sample_at)(p).slot;
    let mut cutter = Cutter {
        slot_at: &slot_at,
        positions: part.mesh.positions.clone(),
        slots: vec![None; part.mesh.positions.len()],
        cuts: Default::default(),
        triangles: Vec::with_capacity(part.mesh.triangles.len()),
    };
    for t in &part.mesh.triangles {
        // Degenerate index triples are invalid 3MF, here as below.
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            cutter.triangle(*t, 0);
        }
    }
    let first = cutter.triangles.first()?.1;
    Some((Painted { positions: cutter.positions, triangles: cutter.triangles }, first))
}

/// The material a paint slot of `part` prints and shows as: slot 0 (and a slot past the list)
/// the part's own, another its colour on its tool (the part's, where the job gave it none).
fn slot_material(part: &Part, slot: u8) -> Material {
    match part.paint.as_ref().and_then(|p| p.colors.get(slot as usize)).filter(|_| slot != 0) {
        Some(c) => (c.filament.unwrap_or(part.filament), [c.rgb[0], c.rgb[1], c.rgb[2], 1.0]),
        None => (part.filament, part.color),
    }
}

/// What one part writes: its object's material, and its cut mesh with each triangle's
/// material when it is painted in more than one.
struct Object {
    index: usize,
    painted: Option<(Painted, Vec<usize>)>,
}

/// The material table: one entry per distinct (filament, colour), in first
/// use order (a part's own, then its painted ones as its triangles come);
/// returns the table and what each part writes with it.
fn materials(parts: &[Part]) -> (Vec<Material>, Vec<Object>) {
    let mut table: Vec<Material> = Vec::new();
    let mut index_of = |key: Material| match table.iter().position(|m| *m == key) {
        Some(i) => i,
        None => {
            table.push(key);
            table.len() - 1
        }
    };
    let mut objects = Vec::with_capacity(parts.len());
    for p in parts {
        let own = index_of((p.filament, p.color));
        let object = match painted(p) {
            None => Object { index: own, painted: None },
            Some((mesh, first)) => {
                let mut by_slot = [None; 256];
                let of: Vec<usize> = mesh.triangles.iter().map(|&(_, slot)| *by_slot[slot as usize].get_or_insert_with(|| index_of(slot_material(p, slot)))).collect();
                if of.iter().all(|&m| m == of[0]) {
                    // One material over all of it: the object's, as an unpainted part's.
                    Object { index: by_slot[first as usize].unwrap_or(own), painted: None }
                } else {
                    Object { index: own, painted: Some((mesh, of)) }
                }
            }
        };
        objects.push(object);
    }
    (table, objects)
}

fn vertices_xml(positions: &[[f64; 3]], x: &mut String) {
    for p in positions {
        x.push_str("     <vertex x=\"");
        x.push_str(&fmt_mm(p[0]));
        x.push_str("\" y=\"");
        x.push_str(&fmt_mm(p[1]));
        x.push_str("\" z=\"");
        x.push_str(&fmt_mm(p[2]));
        x.push_str("\"/>\n");
    }
}

/// The `3D/3dmodel.model` XML for `plate`.
pub fn model_xml(plate: &Plate, info: &Info) -> String {
    let tris = plate.triangle_count();
    let mut x = String::with_capacity(1024 + tris * 60);
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str("<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n");
    x.push_str(" <metadata name=\"Application\">Makepad Fab</metadata>\n");
    if !info.title.is_empty() {
        x.push_str(" <metadata name=\"Title\">");
        escape(&info.title, &mut x);
        x.push_str("</metadata>\n");
    }
    if !info.designer.is_empty() {
        x.push_str(" <metadata name=\"Designer\">");
        escape(&info.designer, &mut x);
        x.push_str("</metadata>\n");
    }
    x.push_str(" <resources>\n");
    let (table, objects) = materials(&plate.parts);
    let material_id = 1;
    if !table.is_empty() {
        x.push_str(&format!("  <basematerials id=\"{material_id}\">\n"));
        for (filament, color) in &table {
            x.push_str(&format!("   <base name=\"Filament {filament}\" displaycolor=\"{}\"/>\n", display_color(*color)));
        }
        x.push_str("  </basematerials>\n");
    }
    for (i, part) in plate.parts.iter().enumerate() {
        let id = i + 2;
        x.push_str(&format!("  <object id=\"{id}\" type=\"model\" name=\""));
        escape(&part.name, &mut x);
        x.push_str(&format!("\" pid=\"{material_id}\" pindex=\"{}\">\n   <mesh>\n    <vertices>\n", objects[i].index));
        if let Some((mesh, of)) = &objects[i].painted {
            vertices_xml(&mesh.positions, &mut x);
            x.push_str("    </vertices>\n    <triangles>\n");
            for ((t, _), m) in mesh.triangles.iter().zip(of) {
                x.push_str(&format!("     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\" pid=\"{material_id}\" p1=\"{m}\"/>\n", t[0], t[1], t[2]));
            }
            x.push_str("    </triangles>\n   </mesh>\n  </object>\n");
            continue;
        }
        vertices_xml(&part.mesh.positions, &mut x);
        x.push_str("    </vertices>\n    <triangles>\n");
        for t in &part.mesh.triangles {
            // Degenerate index triples are invalid 3MF; meshes from the
            // model are welded, so drop the collapsed ones here.
            if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
                continue;
            }
            x.push_str(&format!("     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n", t[0], t[1], t[2]));
        }
        x.push_str("    </triangles>\n   </mesh>\n  </object>\n");
    }
    x.push_str(" </resources>\n <build>\n");
    for i in 0..plate.parts.len() {
        x.push_str(&format!("  <item objectid=\"{}\"/>\n", i + 2));
    }
    x.push_str(" </build>\n</model>\n");
    x
}

/// The whole 3MF package as bytes.
pub fn plate_to_3mf(plate: &Plate, info: &Info) -> Result<Vec<u8>, ZipWriteError> {
    let mut zip = ZipWriter::new();
    zip.add("[Content_Types].xml", CONTENT_TYPES.as_bytes(), ZipMethod::Deflate)?;
    zip.add("_rels/.rels", RELS.as_bytes(), ZipMethod::Deflate)?;
    zip.add(MODEL_PATH, model_xml(plate, info).as_bytes(), ZipMethod::Deflate)?;
    zip.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_cube;

    fn part(name: &str, filament: u32, color: [f32; 4], min: [f64; 3]) -> Part {
        Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: name.into(), name: name.into(), filament, color, nozzle: None, mesh: test_cube(min, 10.0), field_bounds: None, field_floor: None, ..Default::default() }
    }

    #[test]
    fn two_objects_two_materials() {
        let plate = Plate {
            excluded: Vec::new(), settings: Vec::new(),
            parts: vec![
                part("base <a&b>", 1, [1.0, 0.0, 0.0, 1.0], [100.0, 100.0, 0.0]),
                part("knob", 2, [0.0, 0.0, 1.0, 1.0], [130.0, 100.0, 0.0]),
                part("knob2", 2, [0.0, 0.0, 1.0, 1.0], [160.0, 100.0, 0.0]),
            ],
        };
        let xml = model_xml(&plate, &Info { title: "Test".into(), designer: String::new() });
        assert!(xml.contains("unit=\"millimeter\""));
        assert!(xml.contains("name=\"base &lt;a&amp;b&gt;\""));
        assert_eq!(xml.matches("<base ").count(), 2, "{xml}");
        assert!(xml.contains("displaycolor=\"#FF0000FF\""));
        assert!(xml.contains("<object id=\"4\" type=\"model\" name=\"knob2\" pid=\"1\" pindex=\"1\">"));
        assert_eq!(xml.matches("<item objectid=").count(), 3);
        assert_eq!(xml.matches("<triangle ").count(), 36);
        assert!(xml.contains("<vertex x=\"110\" y=\"100\" z=\"0\"/>"));

        let zip = plate_to_3mf(&plate, &Info::default()).unwrap();
        let mut cursor = std::io::Cursor::new(&zip);
        let dir = makepad_zip_file::zip_read_central_directory(&mut cursor).unwrap();
        let names: Vec<&str> = dir.file_headers.iter().map(|h| h.file_name.as_str()).collect();
        assert_eq!(names, vec!["[Content_Types].xml", "_rels/.rels", MODEL_PATH]);
        let model = dir.file_headers[2].extract(&mut cursor).unwrap();
        assert_eq!(String::from_utf8(model).unwrap(), model_xml(&plate, &Info::default()));
    }

    struct Still;
    impl crate::PaintChange for Still {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn changed(&self, _: &dyn crate::PaintChange) -> Option<Vec<(f64, f64)>> {
            None
        }
    }

    /// A paint of slot 1 (blue, tool 2) where `inside` holds.
    fn paint(inside: impl Fn([f64; 3]) -> bool + Send + Sync + 'static) -> crate::SpatialPaint {
        let colour = |rgb, filament| crate::paint::PaintColor { rgb, color: None, filament, nozzle: None };
        crate::SpatialPaint {
            sample_at: std::sync::Arc::new(move |p| crate::PaintSample { slot: u8::from(inside(p)), dist: 0.0, mix: None }),
            support_block: None,
            support_enforce: None,
            no_trees: None,
            settings: Vec::new(),
            colors: vec![colour([1.0, 0.0, 0.0], None), colour([0.0, 0.0, 1.0], Some(2))],
            key: 1,
            no_trees_key: 0,
            regions_key: 0,
            source: std::sync::Arc::new(Still),
        }
    }

    /// The object of `name` in the model XML: its opening tag, vertices and triangles with
    /// their `p1` (`None` on a triangle that names none).
    #[allow(clippy::type_complexity)]
    fn object(xml: &str, name: &str) -> (String, Vec<[f64; 3]>, Vec<([usize; 3], Option<usize>)>) {
        let from = xml.find(&format!("name=\"{name}\"")).unwrap();
        let start = xml[..from].rfind("<object").unwrap();
        let body = &xml[start..start + xml[start..].find("</object>").unwrap()];
        let attr = |line: &str, key: &str| line.find(&format!(" {key}=\"")).map(|at| {
            let rest = &line[at + key.len() + 3..];
            rest[..rest.find('"').unwrap()].to_string()
        });
        let vertices = body.lines().filter(|l| l.contains("<vertex ")).map(|l| ["x", "y", "z"].map(|k| attr(l, k).unwrap().parse().unwrap())).collect();
        let triangles = body.lines().filter(|l| l.contains("<triangle ")).map(|l| {
            assert_eq!(attr(l, "pid").is_some(), attr(l, "p1").is_some(), "{l}");
            (["v1", "v2", "v3"].map(|k| attr(l, k).unwrap().parse().unwrap()), attr(l, "p1").map(|m| m.parse().unwrap()))
        }).collect();
        (body.lines().next().unwrap().to_string(), vertices, triangles)
    }

    #[test]
    fn threemf_multicolor_splits_boundary_and_writes_per_triangle_materials() {
        let mut flat = part("flat", 1, [1.0, 0.0, 0.0, 1.0], [100.0, 100.0, 0.0]);
        flat.paint = Some(paint(|p| p[0] > 104.0));
        // A ball round the far top corner: a curved boundary over three faces.
        let corner = [140.0, 110.0, 10.0];
        let mut round = part("round", 1, [1.0, 0.0, 0.0, 1.0], [130.0, 100.0, 0.0]);
        round.paint = Some(paint(move |p| (0..3).map(|k| (p[k] - corner[k]).powi(2)).sum::<f64>() < 36.0));
        // Paint that holds one slot everywhere, the part's own or another, and none at all.
        let mut own = part("own", 1, [1.0, 0.0, 0.0, 1.0], [160.0, 100.0, 0.0]);
        own.paint = Some(paint(|_| false));
        let mut all = part("all", 1, [1.0, 0.0, 0.0, 1.0], [190.0, 100.0, 0.0]);
        all.paint = Some(paint(|_| true));
        let bare = part("bare", 1, [1.0, 0.0, 0.0, 1.0], [220.0, 100.0, 0.0]);
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![flat, round, own, all, bare] };
        let xml = model_xml(&plate, &Info::default());
        assert!(!xml.contains("NaN") && !xml.contains("inf"));
        // Two materials, each once, in first-use order: the parts' own, then the painted one.
        assert_eq!(xml.matches("<basematerials id=\"1\">").count(), 1);
        let bases: Vec<&str> = xml.lines().filter(|l| l.contains("<base ")).map(str::trim).collect();
        assert_eq!(bases, ["<base name=\"Filament 1\" displaycolor=\"#FF0000FF\"/>", "<base name=\"Filament 2\" displaycolor=\"#0000FFFF\"/>"]);
        let area = |v: &[[f64; 3]], t: [usize; 3]| {
            let (a, b): ([f64; 3], [f64; 3]) = (std::array::from_fn(|k| v[t[1]][k] - v[t[0]][k]), std::array::from_fn(|k| v[t[2]][k] - v[t[0]][k]));
            let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
        };
        let mut painted_area = [0.0; 2];
        for (which, (name, side)) in [("flat", Box::new(|p: [f64; 3]| p[0] - 104.0) as Box<dyn Fn([f64; 3]) -> f64>), ("round", Box::new(move |p: [f64; 3]| 6.0 - (0..3).map(|k| (p[k] - corner[k]).powi(2)).sum::<f64>().sqrt()))].into_iter().enumerate() {
            let (tag, vertices, triangles) = object(&xml, name);
            assert!(tag.ends_with("pid=\"1\" pindex=\"0\">"), "{tag}");
            assert!(triangles.len() > 12 && vertices.len() > 8, "{name}: {} triangles", triangles.len());
            let mut edges = std::collections::BTreeMap::new();
            let mut total = 0.0;
            for &(t, material) in &triangles {
                let material = material.expect("a painted part names each triangle's material");
                assert!(material < 2 && t.iter().all(|&v| v < vertices.len()));
                assert!(t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && area(&vertices, t) > 1e-9, "{name}: degenerate {t:?}");
                total += area(&vertices, t);
                painted_area[which] += if material == 1 { area(&vertices, t) } else { 0.0 };
                for k in 0..3 {
                    // Each triangle lies on its own side of the boundary: the cut follows it.
                    let d = side(vertices[t[k]]);
                    assert!(if material == 1 { d > -0.02 } else { d < 0.02 }, "{name}: material {material} at {:?} ({d})", vertices[t[k]]);
                    *edges.entry((t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))).or_insert(0) += 1;
                }
            }
            assert!(triangles.iter().any(|t| t.1 == Some(0)) && triangles.iter().any(|t| t.1 == Some(1)));
            assert!((total - 600.0).abs() < 1e-6, "{name}: the cut mesh covers {total} mm2");
            assert!(edges.values().all(|&n| n == 2), "{name}: the cut mesh is closed");
        }
        // The plane leaves 6 mm of four faces and one whole face; the ball three quarter discs.
        assert!((painted_area[0] - 340.0).abs() < 0.05, "{}", painted_area[0]);
        let discs = 0.75 * std::f64::consts::PI * 36.0;
        assert!(painted_area[1] > 0.85 * discs && painted_area[1] < discs, "{} of {discs}", painted_area[1]);
        // One slot over a part is its object's material, in the compact form an unpainted part has.
        for (name, index) in [("own", 0), ("all", 1), ("bare", 0)] {
            let (tag, vertices, triangles) = object(&xml, name);
            assert!(tag.ends_with(&format!("pid=\"1\" pindex=\"{index}\">")), "{tag}");
            assert!(vertices.len() == 8 && triangles.len() == 12 && triangles.iter().all(|t| t.1.is_none()), "{name}");
        }
        let unpainted = |name: &str| Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part(name, 1, [1.0, 0.0, 0.0, 1.0], [160.0, 100.0, 0.0])] };
        let mut uniform = unpainted("own");
        uniform.parts[0].paint = Some(paint(|_| false));
        assert_eq!(model_xml(&uniform, &Info::default()), model_xml(&unpainted("own"), &Info::default()), "a single-colour part writes as it did");

        let zip = plate_to_3mf(&plate, &Info::default()).unwrap();
        let mut cursor = std::io::Cursor::new(&zip);
        let dir = makepad_zip_file::zip_read_central_directory(&mut cursor).unwrap();
        assert_eq!(dir.file_headers.iter().map(|h| h.file_name.as_str()).collect::<Vec<_>>(), vec!["[Content_Types].xml", "_rels/.rels", MODEL_PATH]);
        assert_eq!(String::from_utf8(dir.file_headers[2].extract(&mut cursor).unwrap()).unwrap(), xml);
    }
}
