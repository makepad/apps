//! Wavefront OBJ with its MTL: one object per part, each with a material of its colour and a
//! normal per facet. Coordinates are the plate's (printer mm, Z up).

use crate::{Part, Plate};
use std::fmt::Write;
use std::path::Path;

/// A name as one OBJ token: whitespace and control characters become `_`; `part` when empty.
fn token(name: &str) -> String {
    let token: String = name.trim().chars().map(|c| if c.is_whitespace() || c.is_control() { '_' } else { c }).collect();
    if token.is_empty() { "part".into() } else { token }
}

/// The file name of the MTL that goes beside the OBJ at `obj_path`: the OBJ's stem as one token
/// with `.mtl`. An `mtllib` line is split at whitespace, so the file on disk has none in its
/// name: write the MTL under this name and give the same name to [`plate_to_obj`].
pub fn mtl_file_name(obj_path: &Path) -> String {
    format!("{}.mtl", token(&obj_path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()))
}

/// Each part's object name: its own name (else its object's) as a token, numbered where an
/// earlier part has the same.
fn object_names(plate: &Plate) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(plate.parts.len());
    for part in &plate.parts {
        let base = token(if part.name.trim().is_empty() { &part.object } else { &part.name });
        let mut name = base.clone();
        let mut n = 2;
        while names.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        names.push(name);
    }
    names
}

/// Linear 0..1 as sRGB 0..1 (the curve 3MF's `displaycolor` is written with).
fn srgb(linear: f32) -> f32 {
    let c = if linear.is_finite() { linear.clamp(0.0, 1.0) } else { 0.0 };
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// The sRGB colour and opacity a part's material is written with, rounded to four decimals.
fn material(part: &Part) -> [i32; 4] {
    let alpha = if part.color[3].is_finite() { part.color[3].clamp(0.0, 1.0) } else { 1.0 };
    [srgb(part.color[0]), srgb(part.color[1]), srgb(part.color[2]), alpha].map(|v| (v * 10_000.0).round() as i32)
}

/// Each part's material: an index into the distinct materials, in the order first met.
fn materials(plate: &Plate) -> (Vec<[i32; 4]>, Vec<usize>) {
    let mut distinct: Vec<[i32; 4]> = Vec::new();
    let of = plate.parts.iter().map(|part| {
        let m = material(part);
        distinct.iter().position(|d| *d == m).unwrap_or_else(|| {
            distinct.push(m);
            distinct.len() - 1
        })
    }).collect();
    (distinct, of)
}

fn material_name(index: usize) -> String {
    format!("fab_colour_{}", index + 1)
}

/// The plate's printed parts as one OBJ: an `o` object per part with its vertices (`v`), a
/// unit normal per facet (`vn`; a facet without area has `0 0 1`) and `f v//vn` faces, indices
/// 1-based and running on through the file. A triangle with an index outside its part's vertices
/// is left out. With `mtl_file` (a name from [`mtl_file_name`]), an `mtllib` line names it and
/// each part has the `usemtl` of its colour ([`plate_to_mtl`] writes that file).
pub fn plate_to_obj(plate: &Plate, mtl_file: Option<&str>) -> String {
    let mut out = String::from("# Makepad Fab\n");
    if let Some(mtl) = mtl_file {
        let _ = writeln!(out, "mtllib {}", token(mtl));
    }
    let names = object_names(plate);
    let (_, material_of) = materials(plate);
    let (mut vertex, mut normal) = (1usize, 1usize);
    for ((part, name), material) in plate.parts.iter().zip(&names).zip(&material_of) {
        let m = &part.mesh;
        let _ = writeln!(out, "o {name}");
        for p in &m.positions {
            let _ = writeln!(out, "v {} {} {}", p[0], p[1], p[2]);
        }
        if mtl_file.is_some() {
            let _ = writeln!(out, "usemtl {}", material_name(*material));
        }
        for t in &m.triangles {
            let (Some(&a), Some(&b), Some(&c)) = (m.positions.get(t[0] as usize), m.positions.get(t[1] as usize), m.positions.get(t[2] as usize)) else { continue };
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let n = if len > 0.0 && len.is_finite() { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0, 0.0, 1.0] };
            let _ = writeln!(out, "vn {} {} {}", n[0], n[1], n[2]);
            let _ = writeln!(out, "f {}//{normal} {}//{normal} {}//{normal}", vertex + t[0] as usize, vertex + t[1] as usize, vertex + t[2] as usize);
            normal += 1;
        }
        vertex += m.positions.len();
    }
    out
}

/// The MTL that goes with [`plate_to_obj`]: one `newmtl` per distinct part colour, its `Kd`
/// the colour in sRGB 0..1 and its `d` the opacity.
pub fn plate_to_mtl(plate: &Plate) -> String {
    let mut out = String::from("# Makepad Fab\n");
    for (i, [r, g, b, a]) in materials(plate).0.into_iter().enumerate() {
        let unit = |v: i32| v as f64 / 10_000.0;
        let _ = writeln!(out, "newmtl {}\nKa 0 0 0\nKd {} {} {}\nKs 0 0 0\nd {}\nillum 1", material_name(i), unit(r), unit(g), unit(b), unit(a));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_cube;

    fn part(name: &str, min: [f64; 3], color: [f32; 4]) -> Part {
        Part { object: format!("t/{name}"), name: name.into(), filament: 1, color, mesh: test_cube(min, 10.0), ..Default::default() }
    }

    /// The lines of `text` that start with the word `head`.
    fn lines<'a>(text: &'a str, head: &str) -> Vec<&'a str> {
        text.lines().filter(|l| l.split(' ').next() == Some(head)).collect()
    }

    /// A two-part plate as OBJ and MTL: two objects, the triangles and vertices of the plate,
    /// 1-based indices that run on from the first part into the second, a unit outward normal
    /// per facet, and a material per colour in sRGB that the OBJ names.
    #[test]
    fn plate_obj_mtl_multi_part_round_trip() {
        let plate = Plate {
            parts: vec![part("left cube", [0.0; 3], [1.0, 0.2, 0.0, 1.0]), part("right", [20.0, 0.0, 0.0], [0.0, 0.5, 1.0, 0.5])],
            excluded: Vec::new(), settings: Vec::new(),
        };
        let mtl_file = mtl_file_name(Path::new("out dir/two parts.obj"));
        assert_eq!(mtl_file, "two_parts.mtl", "the MTL's name is one token, the same on disk and in the OBJ");
        assert_eq!((mtl_file_name(Path::new("plain.obj")), mtl_file_name(Path::new(" .obj"))), ("plain.mtl".into(), "part.mtl".into()));
        let obj = plate_to_obj(&plate, Some(&mtl_file));
        let mtl = plate_to_mtl(&plate);
        let (obj, mtl) = (obj.as_str(), mtl.as_str());
        assert_eq!(lines(obj, "mtllib"), ["mtllib two_parts.mtl"]);
        assert_eq!(lines(obj, "o"), ["o left_cube", "o right"], "one object per part, each name one token");
        assert_eq!(lines(obj, "usemtl"), ["usemtl fab_colour_1", "usemtl fab_colour_2"]);
        assert_eq!((lines(obj, "v").len(), lines(obj, "vn").len(), lines(obj, "f").len()), (16, 24, plate.triangle_count()), "the plate's vertices, a normal per facet, its triangles");

        // read it back: positions, normals and faces by their running 1-based indices
        let numbers = |l: &str| l.split(' ').skip(1).map(|v| v.parse::<f64>().unwrap()).collect::<Vec<_>>();
        let positions: Vec<Vec<f64>> = lines(obj, "v").into_iter().map(numbers).collect();
        let normals: Vec<Vec<f64>> = lines(obj, "vn").into_iter().map(numbers).collect();
        let faces: Vec<Vec<(usize, usize)>> = lines(obj, "f").into_iter()
            .map(|l| l.split(' ').skip(1).map(|c| c.split_once("//").unwrap()).map(|(v, n)| (v.parse().unwrap(), n.parse().unwrap())).collect())
            .collect();
        for (k, face) in faces.iter().enumerate() {
            let second = k >= 12;
            let range = if second { 9..=16 } else { 1..=8 };
            assert!(face.len() == 3 && face.iter().all(|(v, n)| range.contains(v) && *n == k + 1), "facet {k} uses its part's vertices and its own normal: {face:?}");
            let source = &plate.parts[second as usize].mesh;
            let tri = source.triangles[k % 12];
            for (c, (v, _)) in face.iter().enumerate() {
                assert_eq!(positions[v - 1], source.positions[tri[c] as usize], "facet {k} corner {c} is the part's vertex");
            }
            // a cube about its centre: the facet's normal is a unit axis that points away from it
            let n = &normals[k];
            let centre = [if second { 25.0 } else { 5.0 }, 5.0, 5.0];
            let out: f64 = (0..3).map(|d| n[d] * (positions[face[0].0 - 1][d] - centre[d])).sum();
            assert!((n.iter().map(|x| x * x).sum::<f64>() - 1.0).abs() < 1e-12 && (out - 5.0).abs() < 1e-12, "facet {k}: a unit outward normal, {n:?}");
        }

        assert_eq!(lines(mtl, "newmtl"), ["newmtl fab_colour_1", "newmtl fab_colour_2"]);
        // linear 0.2 is sRGB 0.4845 and linear 0.5 is sRGB 0.7354
        assert_eq!(lines(mtl, "Kd"), ["Kd 1 0.4845 0", "Kd 0 0.7354 1"], "colours are written in sRGB");
        assert_eq!(lines(mtl, "d"), ["d 1", "d 0.5"]);

        // without a material file the OBJ names none, and equal colours share one material
        let bare = plate_to_obj(&plate, None);
        assert!(!bare.contains("mtllib") && !bare.contains("usemtl") && bare.lines().filter(|l| l.starts_with("f ")).count() == 24);
        let same = Plate { parts: vec![part("a", [0.0; 3], [0.5; 4]), part("a", [20.0, 0.0, 0.0], [0.5; 4])], excluded: Vec::new(), settings: Vec::new() };
        assert_eq!(plate_to_mtl(&same).matches("newmtl").count(), 1);
        let text = plate_to_obj(&same, Some("same.mtl"));
        assert!(text.contains("o a\n") && text.contains("o a_2\n") && text.matches("usemtl fab_colour_1").count() == 2, "same names are numbered, same colours share");

        // a triangle that names a vertex its part does not have is left out: no face points
        // into the next part or past the last vertex
        let mut broken = same;
        broken.parts[0].mesh.triangles.insert(5, [0, 1, 8]);
        broken.parts[1].mesh.triangles.push([7, 6, u32::MAX]);
        let text = plate_to_obj(&broken, None);
        assert_eq!((lines(&text, "f").len(), lines(&text, "vn").len()), (24, 24), "the 24 whole facets, a normal each");
        for (k, face) in lines(&text, "f").into_iter().enumerate() {
            let range = if k < 12 { 1..=8 } else { 9..=16 };
            assert!(face.split(' ').skip(1).all(|c| c.split_once("//").is_some_and(|(v, n)| range.contains(&v.parse::<usize>().unwrap()) && n.parse() == Ok(k + 1))), "facet {k} stays in its part: {face}");
        }
    }
}
