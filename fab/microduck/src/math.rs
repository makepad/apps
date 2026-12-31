//! Vectors and rotations in f64.

pub type Vec3 = [f64; 3];
/// Rows.
pub type Mat3 = [[f64; 3]; 3];

pub const IDENTITY: Mat3 = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub fn rotate(m: &Mat3, v: Vec3) -> Vec3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

pub fn transpose(m: &Mat3) -> Mat3 {
    std::array::from_fn(|r| std::array::from_fn(|c| m[c][r]))
}

pub fn multiply(a: &Mat3, b: &Mat3) -> Mat3 {
    let columns = transpose(b);
    std::array::from_fn(|r| std::array::from_fn(|c| dot(a[r], columns[c])))
}

/// The rotation by `angle` about the unit vector `axis`.
pub fn axis_angle(axis: Vec3, angle: f64) -> Mat3 {
    let (s, c) = angle.sin_cos();
    let [x, y, z] = axis;
    let t = 1. - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

/// The rotation of a unit quaternion, w first.
pub fn quat_matrix([w, x, y, z]: [f64; 4]) -> Mat3 {
    [
        [1. - 2. * (y * y + z * z), 2. * (x * y - w * z), 2. * (x * z + w * y)],
        [2. * (x * y + w * z), 1. - 2. * (x * x + z * z), 2. * (y * z - w * x)],
        [2. * (x * z - w * y), 2. * (y * z + w * x), 1. - 2. * (x * x + y * y)],
    ]
}

/// The rotation `b`, then `a`.
pub fn quat_multiply([c, a, b, d]: [f64; 4], [w, x, y, z]: [f64; 4]) -> [f64; 4] {
    [c * w - a * x - b * y - d * z, c * x + a * w + b * z - d * y, c * y - a * z + b * w + d * x, c * z + a * y - b * x + d * w]
}

/// The rotation by `angle` about the unit vector `axis`.
pub fn axis_quat(axis: Vec3, angle: f64) -> [f64; 4] {
    let (s, c) = (angle / 2.).sin_cos();
    [c, s * axis[0], s * axis[1], s * axis[2]]
}

/// `quat` turned further by the world-frame rotation vector `turn`.
pub fn quat_turn(quat: [f64; 4], turn: Vec3) -> [f64; 4] {
    let angle = norm(turn);
    let (s, c) = (angle / 2.).sin_cos();
    let [a, b, d] = scale(turn, if angle > 1e-12 { s / angle } else { 0.5 });
    let q = quat_multiply([c, a, b, d], quat);
    let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    q.map(|v| v / length)
}
