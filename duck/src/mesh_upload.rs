//! The ducks' parts as GPU geometry, made once when the app starts: the drawn duck's printable ones, and
//! shapes for the stock robot, of whose body only the joints are known.
use fab_microduck::alpha;
use fab_microduck::cad::{Duck, Joint, Material, PartMesh, BEAK_LINK};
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
            Material::Shell if part.pose == 0 || part.pose >= 13 => (YELLOW, 0.15),
            Material::Shell => (PALE, 0.15),
            Material::Beak => (ORANGE, 0.3),
            Material::Eye => (BLACK, 1.),
            Material::Rubber => (DARK, 0.),
        };
        let (indices, vertices) = triangles(&part.mesh);
        let geometry = Geometry::new(cx);
        geometry.update(cx, indices, vertices);
        DrawnPart { pose: part.pose, color, gloss, geometry }
    }).collect()
}

const YELLOW: Vec4f = Vec4f { x: 0.96, y: 0.74, z: 0.22, w: 1. };
const PALE: Vec4f = Vec4f { x: 0.86, y: 0.84, z: 0.78, w: 1. };
const ORANGE: Vec4f = Vec4f { x: 0.94, y: 0.42, z: 0.12, w: 1. };
const DARK: Vec4f = Vec4f { x: 0.13, y: 0.14, z: 0.15, w: 1. };
const BLACK: Vec4f = Vec4f { x: 0.03, y: 0.03, z: 0.04, w: 1. };

/// A box with round edges, in mm in its link's frame.
struct Shape {
    pose: usize,
    color: Vec4f,
    gloss: f32,
    middle: Vec3f,
    /// The box's own x, y and z, unit length and at right angles.
    axes: [Vec3f; 3],
    half: Vec3f,
    /// How round its edges are. As much as two of its halves makes a bar, as all three a ball.
    round: f32,
}

impl Shape {
    fn new(pose: usize, color: Vec4f, gloss: f32, low: [f32; 3], high: [f32; 3], round: f32) -> Self {
        let (low, high) = (Vec3f { x: low[0], y: low[1], z: low[2] }, Vec3f { x: high[0], y: high[1], z: high[2] });
        Self { pose, color, gloss, middle: (low + high) * 0.5, axes: [vec3(1., 0., 0.), vec3(0., 1., 0.), vec3(0., 0., 1.)], half: (high - low) * 0.5, round }
    }

    /// A round bar about the line from `a` to `b`.
    fn bar(pose: usize, color: Vec4f, a: Vec3f, b: Vec3f, radius: f32) -> Self {
        let along = (b - a).normalize();
        let side = Vec3f::cross(if along.z.abs() > 0.9 { vec3(0., 1., 0.) } else { vec3(0., 0., 1.) }, along).normalize();
        let half = vec3((b - a).length() * 0.5 + radius, radius, radius);
        Self { pose, color, gloss: 0.15, middle: (a + b) * 0.5, axes: [along, side, Vec3f::cross(along, side)], half, round: radius }
    }

    /// In metres, with a normal at every corner: position and normal, four floats each.
    fn mesh(&self) -> (Vec<u32>, Vec<f32>) {
        /// Points across a side: half of them on either round edge, the flat part between.
        const ACROSS: usize = 12;
        let half = [self.half.x, self.half.y, self.half.z];
        let at = |axis: usize, i: usize| {
            let (sign, i) = if i < ACROSS / 2 { (-1., i) } else { (1., ACROSS - 1 - i) };
            // Even steps of the angle, from the side's middle line to its edge.
            let angle = std::f32::consts::FRAC_PI_4 * (1. - i as f32 / (ACROSS / 2 - 1) as f32);
            sign * (half[axis] - self.round * (1. - angle.tan()))
        };
        let (mut indices, mut vertices) = (Vec::new(), Vec::new());
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for sign in [-1f32, 1.] {
                let first = (vertices.len() / 8) as u32;
                for i in 0..ACROSS {
                    for j in 0..ACROSS {
                        let mut p = [0.; 3];
                        (p[axis], p[u], p[v]) = (sign * half[axis], at(u, i), at(v, j));
                        let core: [f32; 3] = std::array::from_fn(|k| p[k].clamp(self.round - half[k], half[k] - self.round));
                        let own = |v: [f32; 3]| self.axes[0] * v[0] + self.axes[1] * v[1] + self.axes[2] * v[2];
                        let normal = own([p[0] - core[0], p[1] - core[1], p[2] - core[2]]).normalize();
                        let p = (self.middle + own(core) + normal * self.round) * 1e-3;
                        vertices.extend_from_slice(&[p.x, p.y, p.z, 1., normal.x, normal.y, normal.z, 0.]);
                        if i + 1 < ACROSS && j + 1 < ACROSS {
                            let a = first + (i * ACROSS + j) as u32;
                            let [b, c, d] = [a + ACROSS as u32, a + ACROSS as u32 + 1, a + 1];
                            indices.extend(if sign > 0. { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] });
                        }
                    }
                }
            }
        }
        (indices, vertices)
    }
}

/// The stock robot. Its joints are where [`alpha::body`] has them and its outline is about that body's;
/// the rest is drawn from imagination.
fn stock_shapes() -> Vec<Shape> {
    let body = alpha::body();
    // From a joint to the next one on its limb, mm.
    let next = |joint: Joint| narrow_mm(body.joints[joint as usize + 1].origin_m);
    let pose = |joint: Joint| joint as usize + 1;
    let nothing = vec3(0., 0., 0.);
    let mut out = vec![
        Shape::new(0, YELLOW, 0.15, [-55., -32., -14.], [45., 32., 45.], 20.),
        // Its tail, and the plate that the hips hang on.
        Shape::bar(0, YELLOW, vec3(-46., 0., 30.), vec3(-62., 0., 46.), 9.),
        Shape::new(0, DARK, 0., [-12., -31., -20.], [36., 31., -8.], 4.),
    ];
    for (hip, side) in [(Joint::LeftHipYaw, 1f32), (Joint::RightHipYaw, -1.)] {
        let [yaw, roll, pitch, knee, ankle] = std::array::from_fn(|i| Joint::ALL[hip as usize + i]);
        for (joint, color, radius) in [(yaw, DARK, 7.5), (roll, DARK, 7.), (pitch, PALE, 8.)] {
            out.push(Shape::bar(pose(joint), color, nothing, next(joint), radius));
        }
        // The shin runs down beside the knee's servo, over the foot's middle line.
        let down = next(knee);
        let top = vec3(0., down.y * 0.45, 0.);
        out.push(Shape::bar(pose(knee), DARK, nothing, top, 9.));
        out.push(Shape::bar(pose(knee), PALE, top, down, 7.));
        out.push(Shape::bar(pose(ankle), DARK, vec3(0., -9., 0.), vec3(0., 9., 0.), 9.));
        out.push(Shape::bar(pose(ankle), ORANGE, nothing, vec3(4., 0., -11.), 7.));
        out.push(Shape::new(pose(ankle), ORANGE, 0.15, [-30., -18., -20.], [40., 18., -13.], 3.4));
        // Three toes.
        for toe in [-1., 0., 1.] {
            out.push(Shape::bar(pose(ankle), ORANGE, vec3(6., toe * 5., -14.), vec3(35., toe * 12.5, -15.), 4.5));
        }
        out.push(Shape::new(pose(ankle), DARK, 0., [-29., -17., -22.], [39., 17., -19.], 1.4));
        // An eye, and the white around it.
        out.push(Shape::new(pose(Joint::HeadRoll), PALE, 0.3, [18., side * 29. - 8., 4.], [40., side * 29. + 8., 26.], 8.));
        out.push(Shape::new(pose(Joint::HeadRoll), BLACK, 1., [23., side * 34. - 6., 9.], [37., side * 34. + 6., 23.], 6.));
    }
    // The neck's joints are beside its middle line.
    let beside = body.joints[Joint::NeckPitch as usize].origin_m[1] as f32 * -1e3;
    let middle = vec3(0., beside, 0.);
    out.push(Shape::bar(pose(Joint::NeckPitch), DARK, vec3(0., beside - 14., 0.), vec3(0., beside + 14., 0.), 9.));
    out.push(Shape::bar(pose(Joint::NeckPitch), YELLOW, middle, middle + next(Joint::NeckPitch), 11.));
    out.push(Shape::bar(pose(Joint::HeadPitch), DARK, vec3(0., beside - 13., 0.), vec3(0., beside + 13., 0.), 10.));
    out.push(Shape::bar(pose(Joint::HeadYaw), DARK, nothing, next(Joint::HeadYaw), 9.));
    let head = pose(Joint::HeadRoll);
    out.push(Shape::new(head, YELLOW, 0.15, [-17., -33., -19.], [52., 33., 34.], 22.));
    out.push(Shape::new(head, ORANGE, 0.3, [30., -17., -11.], [78., 17., -2.], 4.));
    // The camera's rim and its lens, where `scene` looks out.
    out.push(Shape::new(head, DARK, 0.2, [47., -8., 4.], [54., 8., 20.], 3.4));
    out.push(Shape::new(head, BLACK, 1., [50., -5., 7.], [56., 5., 17.], 2.9));
    out.push(Shape::new(BEAK_LINK, ORANGE, 0.3, [26., -15., -18.], [74., 15., -11.5], 3.));
    out
}

fn narrow_mm(p: [f64; 3]) -> Vec3f {
    vec3(p[0] as f32, p[1] as f32, p[2] as f32) * 1e3
}

pub fn upload_stock(cx: &mut Cx) -> Vec<DrawnPart> {
    stock_shapes().iter().map(|shape| {
        let (indices, vertices) = shape.mesh();
        let geometry = Geometry::new(cx);
        geometry.update(cx, indices, vertices);
        DrawnPart { pose: shape.pose, color: shape.color, gloss: shape.gloss, geometry }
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

    #[test]
    fn the_stock_robots_shapes_are_round_and_closed_and_near_its_hull() {
        let body = alpha::body();
        for shape in stock_shapes() {
            let (indices, vertices) = shape.mesh();
            let corner = |i: u32, from: usize| vec3(vertices[i as usize * 8 + from], vertices[i as usize * 8 + from + 1], vertices[i as usize * 8 + from + 2]);
            let mut volume = 0.;
            for t in indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| corner(i, 0));
                let face = Vec3f::cross(b - a, c - a);
                volume += a.dot(Vec3f::cross(b, c)) / 6. * 1e9;
                for &i in t {
                    let normal = corner(i, 4);
                    assert!((normal.length() - 1.).abs() < 1e-3 && (face.length() < 1e-10 || normal.dot(face.normalize()) > 0.6), "{normal:?} on {face:?}");
                }
            }
            // Closed and turned outwards, it fills most of its box.
            let whole = 8. * shape.half.x * shape.half.y * shape.half.z;
            assert!((0.5 * whole..whole).contains(&volume), "{volume} of {whole} mm^3 at {:?}", shape.middle);
            // What falls to the floor is the hull, so what is drawn must not reach far out of it.
            if matches!(shape.pose, 0 | 5 | 10 | 14 | BEAK_LINK) {
                let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
                for part in body.parts.iter().filter(|part| part.pose == shape.pose || shape.pose >= 14 && part.pose >= 14) {
                    let (min, max) = part.mesh.bounds();
                    (0..3).for_each(|i| (low[i], high[i]) = (low[i].min(min[i]), high[i].max(max[i])));
                }
                if matches!(shape.pose, 5 | 10) {
                    // The soles are where the floor is felt; the ankle above them has no hull.
                    assert!(vertices.as_chunks::<8>().0.iter().all(|vertex| vertex[2] * 1e3 > low[2] - 0.5), "{:?}", shape.middle);
                    high[2] = f32::MAX;
                }
                for vertex in vertices.as_chunks::<8>().0 {
                    assert!((0..3).all(|i| (low[i] - 17.0..high[i] + 17.0).contains(&(vertex[i] * 1e3))), "{vertex:?} in {low:?}..{high:?}");
                }
            }
        }
    }
}
