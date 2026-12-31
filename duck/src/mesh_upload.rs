//! The duck's printable parts as GPU geometry, made once when the app starts.
use fab_microduck::cad::{Duck, Material, PartMesh};
use makepad_widgets::*;

/// Faces meeting at less than this (its cosine) are shaded as one round surface.
const SMOOTH_COS: f32 = 0.8;

pub struct DrawnPart {
    /// The place of its pose in `DuckSnapshot::link_poses`.
    pub pose: usize,
    pub color: Vec4f,
    /// 0 for matt plastic to 1 for a glossy eye.
    pub gloss: f32,
    pub geometry: Geometry,
}

pub fn upload(cx: &mut Cx, duck: &Duck) -> Vec<DrawnPart> {
    duck.parts.iter().map(|part| {
        let (color, gloss) = match part.mesh.material {
            // The body is yellow; the legs and the neck between it and the head are pale.
            Material::Shell if part.pose == 0 || part.pose >= 13 => (vec4(0.96, 0.74, 0.22, 1.), 0.15),
            Material::Shell => (vec4(0.86, 0.84, 0.78, 1.), 0.15),
            Material::Beak => (vec4(0.94, 0.42, 0.12, 1.), 0.3),
            Material::Eye => (vec4(0.03, 0.03, 0.04, 1.), 1.),
            Material::Rubber => (vec4(0.13, 0.14, 0.15, 1.), 0.),
        };
        let (indices, vertices) = triangles(&part.mesh);
        let geometry = Geometry::new(cx);
        geometry.update(cx, indices, vertices);
        DrawnPart { pose: part.pose, color, gloss, geometry }
    }).collect()
}

/// The mesh in metres with a normal at every corner: position and normal, four floats each.
fn triangles(mesh: &PartMesh) -> (Vec<u32>, Vec<f32>) {
    let corner = |i: u32| { let [x, y, z] = mesh.vertices[i as usize]; vec3(x, y, z) * 1e-3 };
    // Not normalised, so that a large face counts more where several meet.
    let faces: Vec<Vec3f> = mesh.triangles.iter().map(|t| { let [a, b, c] = t.map(corner); Vec3f::cross(b - a, c - a) }).collect();
    let mut around = vec![Vec::new(); mesh.vertices.len()];
    for (face, triangle) in mesh.triangles.iter().enumerate() {
        triangle.iter().for_each(|&i| around[i as usize].push(face));
    }
    let mut vertices = Vec::with_capacity(mesh.triangles.len() * 24);
    for (triangle, face) in mesh.triangles.iter().zip(&faces) {
        let own = face.normalize();
        for &i in triangle {
            let sum = around[i as usize].iter().map(|&f| faces[f]).filter(|f| f.normalize().dot(own) > SMOOTH_COS).fold(vec3(0., 0., 0.), |sum, f| sum + f);
            let (p, n) = (corner(i), sum.normalize());
            vertices.extend_from_slice(&[p.x, p.y, p.z, 1., n.x, n.y, n.z, 0.]);
        }
    }
    ((0..mesh.triangles.len() as u32 * 3).collect(), vertices)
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

    #[test]
    fn every_part_gets_outward_unit_normals() {
        for part in DuckDimensions::default().build().unwrap().parts {
            let (indices, vertices) = triangles(&part.mesh);
            assert_eq!((indices.len(), vertices.len()), (part.mesh.triangles.len() * 3, indices.len() * 8));
            for corners in vertices.chunks(24) {
                let at = |i: usize| vec3(corners[i], corners[i + 1], corners[i + 2]);
                let face = Vec3f::cross(at(8) - at(0), at(16) - at(0)).normalize();
                for normal in [at(4), at(12), at(20)] {
                    assert!((normal.length() - 1.).abs() < 1e-3 && normal.dot(face) > 0.6, "{}: {normal:?} on {face:?}", part.mesh.name);
                }
            }
        }
    }
}
