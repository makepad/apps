//! Meshes that are not sculpted: the drawn duck's printable parts, the simulated world's blocks, and
//! the plain shapes that the markers are made of.
use crate::duck_model::{vec, xyz, Mesh, Role};
use fab_microduck::cad::{Duck, Material};
use makepad_widgets::*;
use std::collections::BTreeMap;

/// Faces meeting at less than this (its cosine) are shaded as one round surface.
const SMOOTH_COS: f32 = 0.8;
/// More faces than this at one point are taken together by their direction.
const MANY_FACES: usize = 64;

/// The drawn duck's parts: the place of its pose in `DuckSnapshot::link_poses`, and what it is made of.
pub fn cad_parts(duck: &Duck) -> Vec<(usize, Role, Mesh)> {
    duck.parts.iter().map(|part| {
        let role = match part.mesh.material {
            // The legs and the neck between the body and the head are pale.
            Material::Shell if part.pose == 0 || part.pose >= 13 => Role::Shell,
            Material::Shell => Role::Accent,
            Material::Beak => Role::Beak,
            Material::Eye => Role::Glass,
            Material::Rubber => Role::Rubber,
        };
        (part.pose, role, smoothed(&part.mesh.vertices, &part.mesh.triangles))
    }).collect()
}

/// A mesh in mm with a normal at every corner, its edges kept.
pub fn smoothed(points: &[[f32; 3]], triangles: &[[u32; 3]]) -> Mesh {
    let corner = |i: u32| vec(points[i as usize]) * 1e-3;
    // Not normalised, so that a large face counts more where several meet.
    let mut faces: Vec<Vec3f> = triangles.iter().map(|t| { let [a, b, c] = t.map(corner); Vec3f::cross(b - a, c - a) }).collect();
    let mut around = vec![Vec::new(); points.len()];
    for (face, triangle) in triangles.iter().enumerate() {
        triangle.iter().for_each(|&i| around[i as usize].push(face));
    }
    // Every corner goes through all faces at its point. Where very many meet, those that look nearly the
    // same way become one, so that the work grows with the triangles and not with their square.
    for list in around.iter_mut().filter(|list| list.len() > MANY_FACES) {
        let mut ways = BTreeMap::new();
        for face in list.drain(..).map(|f| faces[f]).filter(|face| face.length() > 1e-14) {
            let way = xyz(face.normalize()).map(|v| (v * 4.).round() as i8);
            let sum = ways.entry(way).or_insert(vec3(0., 0., 0.));
            *sum = *sum + face;
        }
        list.extend(faces.len()..faces.len() + ways.len());
        faces.extend(ways.into_values());
    }
    let mut mesh = Mesh::default();
    for (triangle, face) in triangles.iter().zip(&faces) {
        if face.length() < 1e-14 {
            continue;
        }
        let own = face.normalize();
        for &i in triangle {
            let sum = around[i as usize].iter().map(|&f| faces[f]).filter(|f| f.length() > 1e-14 && f.normalize().dot(own) > SMOOTH_COS).fold(vec3(0., 0., 0.), |sum, f| sum + f);
            mesh.push(corner(i), sum.normalize());
        }
    }
    mesh.indices = (0..mesh.positions.len() as u32).collect();
    mesh
}

/// A box about the origin with round edges, in m.
pub fn rounded_box(half: Vec3f, round: f32) -> Mesh {
    /// Points across a side: half of them on either round edge, the flat part between.
    const ACROSS: usize = 12;
    let half = xyz(half);
    let at = |axis: usize, i: usize| {
        let (sign, i) = if i < ACROSS / 2 { (-1., i) } else { (1., ACROSS - 1 - i) };
        // Even steps of the angle, from the side's middle line to its edge.
        let angle = std::f32::consts::FRAC_PI_4 * (1. - i as f32 / (ACROSS / 2 - 1) as f32);
        sign * (half[axis] - round * (1. - angle.tan()))
    };
    let mut mesh = Mesh::default();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for sign in [-1f32, 1.] {
            let first = mesh.positions.len() as u32;
            for i in 0..ACROSS {
                for j in 0..ACROSS {
                    let mut p = [0.; 3];
                    (p[axis], p[u], p[v]) = (sign * half[axis], at(u, i), at(v, j));
                    let core = vec(std::array::from_fn(|k| p[k].clamp(round - half[k], half[k] - round)));
                    let normal = (vec(p) - core).normalize();
                    mesh.push(core + normal * round, normal);
                    if i + 1 < ACROSS && j + 1 < ACROSS {
                        let a = first + (i * ACROSS + j) as u32;
                        let [b, c, d] = [a + ACROSS as u32, a + ACROSS as u32 + 1, a + 1];
                        mesh.indices.extend(if sign > 0. { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] });
                    }
                }
            }
        }
    }
    mesh
}

/// A cube of side 1 about the origin.
pub fn cube(cx: &mut Cx) -> Geometry {
    let (mut indices, mut vertices) = (Vec::new(), Vec::new());
    for axis in 0..3 {
        for sign in [-1f32, 1.] {
            let mut n = [0.; 3];
            n[axis] = sign;
            let first = (vertices.len() / 8) as u32;
            for (a, b) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                let mut p = [0.; 3];
                (p[axis], p[(axis + 1) % 3], p[(axis + 2) % 3]) = (sign * 0.5, a, b * sign);
                vertices.extend_from_slice(&[p[0], p[1], p[2], 1., n[0], n[1], n[2], 0.]);
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
        }
    }
    let geometry = Geometry::new(cx);
    geometry.update(cx, indices, vertices);
    geometry
}

/// A sphere of diameter 1 about the origin.
pub fn sphere(cx: &mut Cx) -> Geometry {
    const RINGS: u32 = 12;
    const SIDES: u32 = 24;
    let (mut indices, mut vertices) = (Vec::new(), Vec::new());
    for ring in 0..=RINGS {
        let (rs, rc) = (std::f32::consts::PI * ring as f32 / RINGS as f32).sin_cos();
        for side in 0..=SIDES {
            let (s, c) = (std::f32::consts::TAU * side as f32 / SIDES as f32).sin_cos();
            let n = [rs * c, rs * s, rc];
            vertices.extend_from_slice(&[n[0] * 0.5, n[1] * 0.5, n[2] * 0.5, 1., n[0], n[1], n[2], 0.]);
            if ring < RINGS && side < SIDES {
                let a = ring * (SIDES + 1) + side;
                let b = a + SIDES + 1;
                indices.extend([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
    }
    let geometry = Geometry::new(cx);
    geometry.update(cx, indices, vertices);
    geometry
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_microduck::cad::DuckDimensions;

    fn faces_outwards(name: &str, mesh: &Mesh) {
        assert!(!mesh.indices.is_empty() && mesh.positions.len() == mesh.normals.len());
        for t in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| vec(mesh.positions[i as usize]));
            let face = Vec3f::cross(b - a, c - a);
            for &i in t {
                let normal = vec(mesh.normals[i as usize]);
                assert!((normal.length() - 1.).abs() < 1e-3 && (face.length() < 1e-10 || normal.dot(face.normalize()) > 0.6), "{name}: {normal:?} on {face:?}");
            }
        }
    }

    #[test]
    fn every_part_gets_outward_unit_normals() {
        let duck = DuckDimensions::default().build().unwrap();
        for ((_, _, mesh), part) in cad_parts(&duck).iter().zip(&duck.parts) {
            assert_eq!(mesh.indices.len(), part.mesh.triangles.len() * 3);
            faces_outwards(&part.mesh.name, mesh);
        }
    }

    /// A cone's tip, where all of its faces meet.
    #[test]
    fn a_point_of_very_many_faces_is_shaded_like_one_of_few() {
        const SIDES: u32 = 100_000;
        let ring = (0..SIDES).map(|i| (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos());
        let points: Vec<_> = [[0., 0., 10.], [0., 0., 0.]].into_iter().chain(ring.map(|(s, c)| [50. * c, 50. * s, 0.])).collect();
        let sides: Vec<_> = (0..SIDES).flat_map(|i| { let (a, b) = (2 + i, 2 + (i + 1) % SIDES); [[0, a, b], [1, b, a]] }).collect();
        let mesh = smoothed(&points, &sides);
        faces_outwards("cone", &mesh);
        for (p, n) in mesh.positions.iter().zip(&mesh.normals).filter(|(p, _)| p[0] == 0. && p[1] == 0.) {
            assert!(n[2].abs() > 0.995 && (n[2] > 0.) == (p[2] > 0.), "{n:?} at {p:?}");
        }
    }

    #[test]
    fn a_rounded_box_is_closed_and_fills_most_of_its_size() {
        let mesh = rounded_box(vec3(0.03, 0.05, 0.02), 0.004);
        faces_outwards("box", &mesh);
        let volume: f32 = mesh.indices.as_chunks::<3>().0.iter().map(|t| {
            let [a, b, c] = t.map(|i| vec(mesh.positions[i as usize]));
            a.dot(Vec3f::cross(b, c)) / 6. * 1e9
        }).sum();
        assert!((0.95 * 240e3..240e3).contains(&volume), "{volume} mm^3");
    }
}
