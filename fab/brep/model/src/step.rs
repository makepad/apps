//! Exact STEP geometry in file axes, with lengths and occurrence translations in millimetres.
use crate::{guard, new_kernel, tessellate, Body, BrepError, CancelToken, Modelling, TessOptions};
use makepad_csg_brep::geom::step_matrix::IDENTITY;
use makepad_csg_brep_convert::brep::{to_kernel_body, to_record, Unsupported};
use makepad_csg_brep_ops::step_assembly::placed_bodies;
pub use makepad_csg_brep_ops::step_assembly::PlacedBody as Placement;
use makepad_csg_brep_record::step::product;
use makepad_csg_brep_step::{p21, topology};
pub use makepad_csg_brep_step::topology::Failure as StepItemFailure;
use makepad_csg_brep_step::write::product::{self as write_product, bodies as write_bodies, ExportBody, ExportProduct, Header};
use makepad_csg_graph::{StepSchema, TriMesh, PRINT_CHORD};
use makepad_csg_math::{dvec3, Mat4d};
use std::collections::{HashMap, HashSet};

pub struct StepImport {
    /// Messages from the exchange translator, including geometry it could only partially read.
    pub warnings: Vec<String>,
    pub bodies: Vec<(Body, Placement)>,
    pub failures: Vec<StepItemFailure>,
}

pub struct StepMesh {
    pub mesh: TriMesh,
    pub failures: Vec<StepItemFailure>,
}

struct ParseProgress<'a>(&'a CancelToken);
impl p21::Progress for ParseProgress<'_> {
    fn cancelled(&self) -> bool { self.0.is_cancelled() }
    fn progress(&self, _: &'static str, _: usize, _: usize) {}
}

/// Read an exchange on the model worker. Each body has its own placement, including repeated parts.
pub fn import_step(text: &str, cancel: &CancelToken) -> Result<StepImport, BrepError> {
    cancel.check()?;
    if !crate::engine::on_worker() {
        return crate::engine::step_bodies(text, cancel);
    }
    let parsed = p21::parse_with(text, Some(&ParseProgress(cancel)));
    cancel.check()?;
    let ex = parsed.map_err(|e| BrepError::Input(e.to_string()))?;
    let token = guard::current_token().ok_or_else(|| BrepError::Internal("STEP worker has no cancellation token".into()))?;
    let decoded = topology::read_solids_until(&ex, None, &token);
    cancel.check()?;
    let assembly = product::read(&ex).and_then(|p| placed_bodies(&p)).map_err(BrepError::Input)?;
    let mut placements = HashMap::<u64, Vec<Placement>>::new();
    for occurrence in assembly {
        for entity in topology::items(&ex, occurrence.entity) {
            placements.entry(entity).or_default().push(Placement { entity, ..occurrence });
        }
    }
    let mut kernel = new_kernel(Modelling::Exact);
    let mut out = StepImport { bodies: Vec::new(), failures: decoded.failures, warnings: Vec::new() };
    for solid in decoded.solids {
        cancel.check()?;
        let item = solid.item;
        let body = match to_kernel_body(&mut kernel, &solid.brep, false) {
            Ok(body) => body,
            Err(e) => {
                cancel.check()?;
                out.failures.push(StepItemFailure { item, message: e.to_string() });
                continue;
            }
        };
        let mut copies = placements.remove(&item).unwrap_or_default();
        // A bare solid, outside the product structure, is already in the file frame.
        let last = copies.pop().unwrap_or(Placement { entity: item, transform: IDENTITY });
        for placement in copies {
            cancel.check()?;
            out.bodies.push((body.clone_standing_for_self_keeping_definitions()?, placement));
        }
        out.bodies.push((body, last));
    }
    cancel.check()?;
    Ok(out)
}

/// Write one STEP part on the model worker. Bodies are written in their current coordinates
/// (millimetres), with no placements. Apply any occurrence placements before calling.
pub fn export_step(mut bodies: Vec<(String, Body)>, file_name: &str, cancel: &CancelToken) -> Result<String, BrepError> {
    cancel.check()?;
    if !crate::engine::on_worker() {
        return crate::engine::step_text(bodies, file_name, cancel);
    }
    write_step(&mut bodies, file_name, cancel)
}

pub(crate) fn write_step(bodies: &mut [(String, Body)], file_name: &str, cancel: &CancelToken) -> Result<String, BrepError> {
    if bodies.is_empty() {
        return Err(BrepError::Input("nothing to export".into()));
    }
    let mut kernel = new_kernel(Modelling::Exact);
    let mut records = Vec::with_capacity(bodies.len());
    for (name, body) in bodies {
        cancel.check()?;
        let (record, _) = to_record(&mut kernel, body).map_err(|error| record_error(name, error))?;
        if record.faces.is_empty() {
            return Err(BrepError::Input(format!("{name}: body has no faces to export")));
        }
        records.push((name.as_str(), record));
    }
    cancel.check()?;
    let bodies = records.iter().map(|(name, record)| ExportBody {
        name: (*name).into(), record, color: None, faces: Vec::new(), layer: String::new(), material: None,
    }).collect();
    // the product's id is its name, as in an assembly
    let name = file_name.strip_suffix(".step").unwrap_or(file_name);
    let header = Header {
        file_name: file_name.into(), part_number: name.strip_suffix(".stp").unwrap_or(name).into(),
        preprocessor_version: "Makepad Fab".into(), originating_system: "Makepad Fab".into(), ..Default::default()
    };
    let text = write_bodies(bodies, &header).map_err(|e| BrepError::Input(e.to_string()))?;
    cancel.check()?;
    Ok(text)
}

/// One placed body of a STEP assembly ([`write_step_assembly`]).
pub struct AssemblyPart {
    /// Its product's, its occurrence's and its solid's name.
    pub name: String,
    /// The body in its own frame (mm). A scale in `transform` is written into it.
    pub body: Body,
    /// Its placement in the assembly (mm), column-major 4×4: the images of X, Y and Z, then the
    /// origin, each with its homogeneous entry last. A rotation and a translation, after a
    /// scale (or a mirror) along the body's own axes.
    pub transform: [[f64; 4]; 4],
    /// Linear RGB 0..1 and opacity; written as sRGB.
    pub color: Option<[f32; 4]>,
    /// Its presentation layer; empty for none.
    pub layer: String,
}

/// `transform` as a rigid placement after a scale along the body's axes: (the placement with
/// unit, right-handed axes; the scale; whether the X axis was mirrored first).
fn rigid_and_scale(name: &str, m: &[[f64; 4]; 4]) -> Result<([[f64; 4]; 4], [f64; 3], bool), BrepError> {
    let refuse = |why: &str| BrepError::Input(format!("{name}: its placement {why}, which STEP assemblies cannot carry"));
    if m.iter().flatten().any(|v| !v.is_finite()) {
        return Err(refuse("holds a number that is not finite"));
    }
    if m[0][3].abs() > 1e-9 || m[1][3].abs() > 1e-9 || m[2][3].abs() > 1e-9 || (m[3][3] - 1.0).abs() > 1e-9 {
        return Err(refuse("is a projection"));
    }
    let axes = [dvec3(m[0][0], m[0][1], m[0][2]), dvec3(m[1][0], m[1][1], m[1][2]), dvec3(m[2][0], m[2][1], m[2][2])];
    let mut scale = axes.map(|a| a.length());
    if scale.iter().any(|s| *s < 1e-12) {
        return Err(refuse("flattens the body"));
    }
    let mut unit = [axes[0] / scale[0], axes[1] / scale[1], axes[2] / scale[2]];
    if unit[0].dot(unit[1]).abs() > 1e-9 || unit[0].dot(unit[2]).abs() > 1e-9 || unit[1].dot(unit[2]).abs() > 1e-9 {
        return Err(refuse("shears the body"));
    }
    let mirrored = unit[0].cross(unit[1]).dot(unit[2]) < 0.0;
    if mirrored {
        unit[0] = unit[0] * -1.0;
    }
    for s in &mut scale {
        if (*s - 1.0).abs() < 1e-12 {
            *s = 1.0;
        }
    }
    let column = |a: makepad_csg_math::Vec3d| [a.x, a.y, a.z, 0.0];
    Ok(([column(unit[0]), column(unit[1]), column(unit[2]), [m[3][0], m[3][1], m[3][2], 1.0]], scale, mirrored))
}

/// Linear 0..1 as sRGB 0..1 (the curve the 3MF export writes colours with).
fn srgb(linear: f32) -> f32 {
    let c = if linear.is_finite() { linear.clamp(0.0, 1.0) } else { 0.0 };
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    s.clamp(0.0, 1.0)
}

fn record_error(name: &str, error: Unsupported) -> BrepError {
    match error {
        Unsupported::Kernel(e) => match BrepError::from(e) {
            BrepError::Kernel(reason) => BrepError::Kernel(format!("{name}: {reason}")),
            BrepError::Internal(reason) => BrepError::Internal(format!("{name}: {reason}")),
            other => other,
        },
        Unsupported::Invalid(reason) | Unsupported::NotYet(reason) => BrepError::Input(format!("{name}: {reason}")),
    }
}

/// `base`, or the first of `base_2`, `base_3`, ... that `taken` does not hold; `taken` then holds it.
fn unique_name(taken: &mut HashSet<String>, base: &str) -> String {
    let mut name = base.to_string();
    let mut n = 2;
    while !taken.insert(name.clone()) {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

/// Write placed bodies as one STEP assembly on the model worker: a product per part under a
/// root product named after the file, each part placed by a rigid occurrence. A part's scale
/// is written into its body first; its colour is written as sRGB. A product's name is also its
/// `PRODUCT.id`, which ISO 10303-41 wants unique in the exchange: a part named as an earlier
/// one is numbered (`_2`, `_3`), and a root named as a part is `<name>_assembly`. Each
/// occurrence has its product's name; a solid keeps its part's.
pub(crate) fn write_step_assembly(parts: &mut [AssemblyPart], file_name: &str, schema: StepSchema, cancel: &CancelToken) -> Result<String, BrepError> {
    if parts.is_empty() {
        return Err(BrepError::Input("nothing to export".into()));
    }
    let mut kernel = new_kernel(Modelling::Exact);
    let mut records = Vec::with_capacity(parts.len());
    for part in parts.iter_mut() {
        cancel.check()?;
        let (rigid, scale, mirrored) = rigid_and_scale(&part.name, &part.transform)?;
        if mirrored {
            crate::ops::mirrored(&mut kernel, &mut part.body, [0.0; 3], [1.0, 0.0, 0.0])?;
        }
        if scale != [1.0; 3] {
            crate::ops::scale(&mut kernel, &mut part.body, scale)?;
        }
        let (record, _) = to_record(&mut kernel, &mut part.body).map_err(|e| record_error(&part.name, e))?;
        if record.faces.is_empty() {
            return Err(BrepError::Input(format!("{}: body has no faces to export", part.name)));
        }
        records.push((record, rigid));
    }
    cancel.check()?;
    let mut taken = HashSet::with_capacity(parts.len() + 1);
    let ids: Vec<String> = parts.iter().map(|part| unique_name(&mut taken, if part.name.trim().is_empty() { "Part" } else { &part.name })).collect();
    let mut products: Vec<ExportProduct> = parts.iter().zip(&records).zip(&ids).map(|((part, (record, _)), id)| {
        let color = part.color.map(|c| write_product::Colour {
            rgb: [srgb(c[0]), srgb(c[1]), srgb(c[2])],
            opacity: if c[3].is_finite() { c[3].clamp(0.0, 1.0) } else { 1.0 },
            name: String::new(),
        });
        let body = ExportBody { name: part.name.clone(), record, color, faces: Vec::new(), layer: part.layer.clone(), material: None };
        ExportProduct { part_number: id.clone(), revision: String::new(), name: id.clone(), bodies: vec![body], children: Vec::new() }
    }).collect();
    let stem = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = [".step", ".stp"].iter().find_map(|ext| {
        let cut = stem.len().checked_sub(ext.len())?;
        stem.get(cut..).filter(|tail| tail.eq_ignore_ascii_case(ext)).and(stem.get(..cut))
    }).unwrap_or(stem);
    let root = products.len();
    let children = records.iter().zip(&ids).enumerate().map(|(i, ((_, rigid), id))| (i, *rigid, id.clone())).collect();
    let stem = if stem.trim().is_empty() { "Assembly" } else { stem };
    let root_name = if taken.contains(stem) { unique_name(&mut taken, &format!("{stem}_assembly")) } else { stem.to_string() };
    products.push(ExportProduct { part_number: root_name.clone(), revision: String::new(), name: root_name, bodies: Vec::new(), children });
    let header = Header {
        file_name: file_name.into(), preprocessor_version: "Makepad Fab".into(),
        originating_system: "Makepad Fab".into(),
        schema: match schema {
            StepSchema::Ap242 => write_product::StepSchema::Ap242,
            StepSchema::Ap214 => write_product::StepSchema::Ap214,
            StepSchema::Ap203Ed2 => write_product::StepSchema::Ap203Ed2,
        },
        ..Default::default()
    };
    let text = write_product::products(&products, root, &header).map_err(|e| BrepError::Input(e.to_string()))?;
    cancel.check()?;
    Ok(text)
}

impl StepImport {
    pub(crate) fn mesh(mut self, cancel: &CancelToken) -> Result<StepMesh, BrepError> {
        let options = TessOptions { chord: PRINT_CHORD, ..TessOptions::default() };
        let kernel = new_kernel(Modelling::Exact);
        let mut mesh = TriMesh::new();
        // import_step groups the occurrences of one entity. Cut its triangles only once.
        for group in self.bodies.chunk_by_mut(|a, b| a.1.entity == b.1.entity) {
            cancel.check()?;
            let (body, placement) = &mut group[0];
            let part = match tessellate(&kernel, body, &options) {
                Ok(part) => part.mesh,
                Err(error) => {
                    cancel.check()?;
                    self.failures.push(StepItemFailure { item: placement.entity, message: error.to_string() });
                    continue;
                }
            };
            for (_, occurrence) in group {
                cancel.check()?;
                append_placed(&mut mesh, &part, occurrence)?;
            }
        }
        Ok(StepMesh { mesh, failures: self.failures })
    }
}

fn append_placed(out: &mut TriMesh, part: &TriMesh, occurrence: &Placement) -> Result<(), BrepError> {
    let offset = u32::try_from(out.vertices.len()).map_err(|_| BrepError::Input("STEP mesh exceeds the index range".into()))?;
    if part.vertices.len() > (u32::MAX - offset) as usize {
        return Err(BrepError::Input("STEP mesh exceeds the index range".into()));
    }
    // STEP's row-vector matrix has the same memory order as the column-major Mat4d.
    let rows = occurrence.transform;
    let matrix = Mat4d { v: std::array::from_fn(|i| rows[i / 4][i % 4]) };
    let [x, y, z, _] = rows.map(|v| dvec3(v[0], v[1], v[2]));
    let mirrored = x.cross(y).dot(z) < 0.0;
    let corners = if mirrored { [0, 2, 1] } else { [0, 1, 2] };
    let sign = if mirrored { -1.0 } else { 1.0 };
    let (nx, ny, nz) = (y.cross(z) * sign, z.cross(x) * sign, x.cross(y) * sign);
    out.vertices.extend(part.vertices.iter().map(|&p| matrix.transform_point(p)));
    let normals = part.exact_normals();
    for (i, tri) in part.triangles.iter().enumerate() {
        out.triangles.push(corners.map(|j| offset + tri[j]));
        for j in corners {
            let n = normals.map_or_else(|| part.triangle_normal(i), |all| all[3 * i + j]);
            out.corner_normals.push((nx * n.x + ny * n.y + nz * n.z).normalize());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine_for, query};
    use makepad_csg_brep_record::step::protocol::{declared, Protocol};
    use makepad_csg_graph::{BoolMode, BrepOp, BrepStep, StepExportPart};

    fn corners(min: [f64; 3], max: [f64; 3], m: &[[f64; 4]; 4]) -> ([f64; 3], [f64; 3]) {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for i in 0..8 {
            let p = [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
            for d in 0..3 {
                let v = m[0][d] * p[0] + m[1][d] * p[1] + m[2][d] * p[2] + m[3][d];
                lo[d] = lo[d].min(v);
                hi[d] = hi[d].max(v);
            }
        }
        (lo, hi)
    }

    /// A two-part exact assembly (a turned, moved box and a moved cylinder, each coloured and
    /// on a layer) written as AP242, AP214 and AP203 edition 2 reads back whole: the declared
    /// protocol without a warning, both bodies at their placements, their boxes within 1e-5 mm
    /// and volumes within 1e-3 mm³. AP203 leaves colours and layers out. A scaled placement is
    /// written into its body, and a sheared one is refused by name.
    #[test]
    fn step_export_round_trip_ap242_ap214_ap203() {
        let engine = engine_for(Modelling::Exact);
        let cancel = CancelToken::new();
        let block = vec![BrepStep { key: [201; 32], op: BrepOp::Box { size: [10.0, 20.0, 30.0] }, inputs: vec![] }];
        let pin = vec![BrepStep { key: [202; 32], op: BrepOp::Cylinder { radius: 4.0, top_radius: 4.0, height: 12.0 }, inputs: vec![] }];
        // The box turned a quarter about Z (X to Y, Y to -X) and moved; the cylinder moved.
        let turned = [[0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [40.0, -5.0, 2.5, 1.0]];
        let moved = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [-15.0, 6.0, 9.0, 1.0]];
        let parts = [
            StepExportPart { name: "Block".into(), steps: block.clone(), transform: turned, color: Some([1.0, 0.2, 0.0, 1.0]), layer: "Frame".into() },
            StepExportPart { name: "Pin".into(), steps: pin.clone(), transform: moved, color: Some([0.0, 0.5, 1.0, 0.5]), layer: "Pins".into() },
        ];
        let measures = [engine.measure(block.clone()).unwrap(), engine.measure(pin).unwrap()];
        assert!((measures[0].volume - 6000.0).abs() < 1e-6, "the box's volume: {}", measures[0].volume);
        let kernel = new_kernel(Modelling::Exact);
        let cases = [
            (StepSchema::Ap242, "FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));", Protocol::Ap242(Some(makepad_csg_brep_record::step::protocol::Ap242Edition::First))),
            (StepSchema::Ap214, "FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));", Protocol::Ap214),
            (StepSchema::Ap203Ed2, "FILE_SCHEMA(('AP203_CONFIGURATION_CONTROLLED_3D_DESIGN_OF_MECHANICAL_PARTS_AND_ASSEMBLIES_MIM_LF { 1 0 10303 403 1 1 4 }'));", Protocol::Ap203),
        ];
        for (schema, file_schema, protocol) in cases {
            let text = engine.export_step(&parts, "out/two parts.step", schema, None).unwrap_or_else(|f| panic!("{schema:?}: {}", f.message));
            assert!(text.starts_with("ISO-10303-21;\nHEADER;\n") && text.ends_with("END-ISO-10303-21;\n"), "{schema:?}: an ISO 10303-21 exchange");
            assert_eq!(text.lines().filter(|l| l.starts_with("FILE_SCHEMA(")).collect::<Vec<_>>(), [file_schema], "{schema:?}: its FILE_SCHEMA line");
            let ex = p21::parse(&text).unwrap_or_else(|e| panic!("{schema:?} parses: {e}"));
            let said = declared(&ex.schemas);
            assert_eq!((said.protocol, said.warning), (protocol, None), "{schema:?}: the protocol read back, with no warning");
            for name in ["PRODUCT('two parts'", "PRODUCT('Block'", "PRODUCT('Pin'", "MANIFOLD_SOLID_BREP('Block'", "MANIFOLD_SOLID_BREP('Pin'"] {
                assert!(text.contains(name), "{schema:?}: missing {name}");
            }
            assert_eq!(text.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(), 2, "{schema:?}: one occurrence per part");
            let presentation = schema != StepSchema::Ap203Ed2;
            for entity in ["COLOUR_RGB(", "STYLED_ITEM(", "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION(", "PRESENTATION_LAYER_ASSIGNMENT(", "SURFACE_STYLE_TRANSPARENT("] {
                assert_eq!(text.contains(entity), presentation, "{schema:?}: {entity}");
            }
            if presentation {
                // linear 0.2 is sRGB 0.4845, linear 0.5 is sRGB 0.7354
                let reals: Vec<f64> = text.lines().filter(|l| l.contains("=COLOUR_RGB(")).flat_map(|l| l.split([',', ')']).filter_map(|v| v.parse::<f64>().ok()).collect::<Vec<_>>()).collect();
                assert!(reals.iter().any(|v| (v - 0.4845).abs() < 1e-3) && reals.iter().any(|v| (v - 0.7354).abs() < 1e-3), "{schema:?}: colours are written as sRGB: {reals:?}");
            }
            let mut import = import_step(&text, &cancel).unwrap_or_else(|e| panic!("{schema:?} reads back: {e}"));
            assert!(import.failures.is_empty() && import.warnings.is_empty(), "{schema:?}: {:?} {:?}", import.failures, import.warnings);
            assert_eq!(import.bodies.len(), 2, "{schema:?}: both placed bodies");
            for (part, original) in parts.iter().zip(&measures) {
                let at = |m: &[[f64; 4]; 4]| (0..3).map(|d| (m[3][d] - part.transform[3][d]).abs()).fold(0.0, f64::max);
                let (body, placement) = import.bodies.iter_mut().min_by(|a, b| at(&a.1.transform).total_cmp(&at(&b.1.transform))).unwrap();
                for (got, want) in placement.transform.iter().flatten().zip(part.transform.iter().flatten()) {
                    assert!((got - want).abs() < 1e-9, "{schema:?} {}: placement {:?}", part.name, placement.transform);
                }
                let read = query::measure(&kernel, body).unwrap();
                assert!(read.solid && (read.volume - original.volume).abs() <= 1e-3, "{schema:?} {}: volume {} for {}", part.name, read.volume, original.volume);
                let (want_lo, want_hi) = corners(original.min, original.max, &part.transform);
                let (lo, hi) = corners(read.min, read.max, &placement.transform);
                for d in 0..3 {
                    assert!((lo[d] - want_lo[d]).abs() <= 1e-5 && (hi[d] - want_hi[d]).abs() <= 1e-5,
                        "{schema:?} {}: box {lo:?}..{hi:?} for {want_lo:?}..{want_hi:?}", part.name);
                }
            }
        }

        // A stretched, turned placement: the stretch is in the body, the occurrence is rigid.
        let stretched = [[0.0, 2.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.5, 0.0], [7.0, 8.0, 9.0, 1.0]];
        let scaled = [StepExportPart { name: "Stretched".into(), steps: block.clone(), transform: stretched, color: None, layer: String::new() }];
        let text = engine.export_step(&scaled, "stretched.stp", StepSchema::Ap242, None).unwrap_or_else(|f| panic!("{}", f.message));
        assert!(text.contains("PRODUCT('stretched'"), "the root product is named after the file");
        let mut import = import_step(&text, &cancel).unwrap();
        assert_eq!(import.bodies.len(), 1);
        let (body, placement) = &mut import.bodies[0];
        let rigid = [[0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [7.0, 8.0, 9.0, 1.0]];
        for (got, want) in placement.transform.iter().flatten().zip(rigid.iter().flatten()) {
            assert!((got - want).abs() < 1e-9, "the occurrence is the placement without its scale: {:?}", placement.transform);
        }
        let read = query::measure(&kernel, body).unwrap();
        assert!((read.volume - 6000.0).abs() <= 1e-3, "2 x 1 x 0.5 keeps the volume: {}", read.volume);
        let (lo, hi) = corners(read.min, read.max, &placement.transform);
        let (want_lo, want_hi) = corners(measures[0].min, measures[0].max, &stretched);
        for d in 0..3 {
            assert!((lo[d] - want_lo[d]).abs() <= 1e-5 && (hi[d] - want_hi[d]).abs() <= 1e-5, "the stretched box {lo:?}..{hi:?} for {want_lo:?}..{want_hi:?}");
        }

        let sheared = [[1.0, 0.0, 0.0, 0.0], [0.5, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let refused = engine.export_step(&[StepExportPart { name: "Skew".into(), steps: block, transform: sheared, color: None, layer: String::new() }], "skew.step", StepSchema::Ap242, None);
        assert!(matches!(&refused, Err(f) if f.message.contains("Skew") && f.message.contains("shears")), "a sheared placement is refused by name: {refused:?}");
        assert!(matches!(engine.export_step(&[], "none.step", StepSchema::Ap242, None), Err(f) if f.message.contains("nothing to export")));
    }

    /// Every product in an exported assembly has its own `PRODUCT.id` and every occurrence its
    /// own name, also when the file is named as a part and parts share a name. And a mirrored
    /// placement (a negative determinant, with a stretch and a turn) of a body with no mirror
    /// plane is written into the body: it reads back as a solid of the same positive volume,
    /// wound outward, under a rigid occurrence, at the placement's bounds.
    #[test]
    fn step_assembly_ids_are_unique_and_a_mirrored_placement_round_trips() {
        let engine = engine_for(Modelling::Exact);
        let cancel = CancelToken::new();
        let kernel = new_kernel(Modelling::Exact);
        let block = vec![BrepStep { key: [211; 32], op: BrepOp::Box { size: [10.0, 20.0, 30.0] }, inputs: vec![] }];
        let at = |x: f64| [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 0.0, 0.0, 1.0]];
        let part = |name: &str, x: f64| StepExportPart { name: name.into(), steps: block.clone(), transform: at(x), color: None, layer: String::new() };
        let ids = |text: &str, entity: &str| -> Vec<String> {
            text.split(&format!("={entity}('")).skip(1).map(|rest| rest.split('\'').next().unwrap_or_default().to_string()).collect()
        };
        let unique = |mut names: Vec<String>| {
            let count = names.len();
            names.sort();
            names.dedup();
            names.len() == count
        };

        // the file is named as its one part
        let text = engine.export_step(&[part("bracket", 0.0)], "out/bracket.step", StepSchema::Ap242, None).unwrap_or_else(|f| panic!("{}", f.message));
        assert_eq!(ids(&text, "PRODUCT"), ["bracket", "bracket_assembly"], "the root is told apart from its part");
        assert_eq!(text.matches("MANIFOLD_SOLID_BREP('bracket'").count(), 1, "the solid keeps the part's name");

        // parts that share a name, one of them the file's, one a numbered name and one blank
        let same = [part("bracket", 0.0), part("bracket", 20.0), part("bracket_2", 40.0), part("bracket", 60.0), part(" ", 80.0), part("", 100.0)];
        let text = engine.export_step(&same, "bracket.stp", StepSchema::Ap214, None).unwrap_or_else(|f| panic!("{}", f.message));
        let products = ids(&text, "PRODUCT");
        assert_eq!(products, ["bracket", "bracket_2", "bracket_2_2", "bracket_3", "Part", "Part_2", "bracket_assembly"], "each PRODUCT.id is its own");
        let occurrences = ids(&text, "NEXT_ASSEMBLY_USAGE_OCCURRENCE");
        assert!(unique(products) && occurrences.len() == 6 && unique(occurrences.clone()), "each occurrence under the root has its own name: {occurrences:?}");
        let import = import_step(&text, &cancel).unwrap();
        assert!(import.failures.is_empty() && import.bodies.len() == 6, "all six placed bodies read back: {:?}", import.failures);
        let mut xs: Vec<f64> = import.bodies.iter().map(|(_, placement)| placement.transform[3][0]).collect();
        xs.sort_by(f64::total_cmp);
        assert_eq!(xs, [0.0, 20.0, 40.0, 60.0, 80.0, 100.0], "each at its own placement");

        // A box with a smaller one out of one corner: no plane mirrors it onto itself.
        let lopsided = vec![
            block[0].clone(),
            BrepStep { key: [212; 32], op: BrepOp::Box { size: [4.0, 6.0, 8.0] }, inputs: vec![] },
            BrepStep { key: [213; 32], op: BrepOp::Place { at: [6.0, 9.0, 14.0], rotate: [0.0; 3], scale: [1.0; 3] }, inputs: vec![[212; 32]] },
            BrepStep { key: [214; 32], op: BrepOp::Boolean { mode: BoolMode::Union }, inputs: vec![[211; 32], [213; 32]] },
        ];
        let original = engine.measure(lopsided.clone()).unwrap();
        assert!((original.volume - 6172.0).abs() < 1e-6 && original.min == [-5.0, -10.0, -15.0] && original.max == [8.0, 12.0, 18.0], "the lopsided body: {original:?}");
        // X to 2 Y, Y to X, Z to Z / 2: a quarter turn, a stretch and a mirror (determinant -1).
        let mirrored = [[0.0, 2.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.5, 0.0], [7.0, 8.0, 9.0, 1.0]];
        let parts = [StepExportPart { name: "Lopsided".into(), steps: lopsided, transform: mirrored, color: None, layer: String::new() }];
        for schema in [StepSchema::Ap242, StepSchema::Ap203Ed2] {
            let text = engine.export_step(&parts, "mirrored.step", schema, None).unwrap_or_else(|f| panic!("{schema:?}: {}", f.message));
            let mut import = import_step(&text, &cancel).unwrap_or_else(|e| panic!("{schema:?} reads back: {e}"));
            assert!(import.failures.is_empty() && import.warnings.is_empty() && import.bodies.len() == 1, "{schema:?}: {:?} {:?}", import.failures, import.warnings);
            let (body, placement) = &mut import.bodies[0];
            let m = placement.transform;
            let axes = [dvec3(m[0][0], m[0][1], m[0][2]), dvec3(m[1][0], m[1][1], m[1][2]), dvec3(m[2][0], m[2][1], m[2][2])];
            assert!((axes[0].cross(axes[1]).dot(axes[2]) - 1.0).abs() < 1e-9 && (0..3).all(|d| (m[3][d] - mirrored[3][d]).abs() < 1e-9), "{schema:?}: the occurrence is rigid and right-handed, at the placement's origin: {m:?}");
            let read = query::measure(&kernel, body).unwrap();
            assert!(read.solid && (read.volume - original.volume).abs() <= 1e-3, "{schema:?}: a solid of positive volume {} for {}", read.volume, original.volume);
            let (want_lo, want_hi) = corners(original.min, original.max, &mirrored);
            let (lo, hi) = corners(read.min, read.max, &m);
            for d in 0..3 {
                assert!((lo[d] - want_lo[d]).abs() <= 1e-5 && (hi[d] - want_hi[d]).abs() <= 1e-5, "{schema:?}: the mirrored box {lo:?}..{hi:?} for {want_lo:?}..{want_hi:?}");
            }
            // its facets wind outward: their signed volume is the body's, not its negative
            let mesh = tessellate(&kernel, body, &TessOptions { chord: PRINT_CHORD, ..TessOptions::default() }).unwrap().mesh;
            let signed: f64 = mesh.triangles.iter().map(|t| {
                let [a, b, c] = t.map(|v| mesh.vertices[v as usize]);
                a.dot(b.cross(c)) / 6.0
            }).sum();
            assert!((signed - original.volume).abs() <= 1e-3, "{schema:?}: the facets' signed volume is {signed} for {}", original.volume);
        }
    }
}
