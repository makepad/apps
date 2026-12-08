//! Geometry, colour, and solid-angle integration shared by the studio bakers.
use crate::{dir_from_az_el, Blend, StudioLightShape, KELVIN_RANGE};
use makepad_draw::*;
use makepad_render::sky::{luminance, xyz_to_linear_rgb};

/// Strength of a full ±1 tint: at +1 green is cut to about a third of red and blue.
const TINT_STRENGTH: f32 = 0.4;

/// Clamps into [lo, hi]. A NaN becomes `lo`, because `f32::max` ignores NaN; this
/// is unlike `f32::clamp`, which passes NaN through.
pub fn sane(x: f32, lo: f32, hi: f32) -> f32 {
    x.max(lo).min(hi)
}

/// Linear Rec.709 colour of a blackbody at `kelvin` (1000..=20000), scaled to luminance 1.
///
/// **Source of the fit.** The chromaticity comes from Krystek's rational fit of the
/// Planckian locus in CIE 1960 (u, v): M. Krystek, "An algorithm to calculate
/// correlated colour temperature", Color Research & Application 10(1), 1985. The
/// coefficients are as reproduced in Wikipedia's "Planckian locus" article.
///
/// **Accuracy.** The fit is within about 1e-4 in (u, v) from 1000 K to 15000 K.
/// Extrapolated to 20000 K it drifts by about 5e-4 (measured against the Robertson
/// 1968 isotemperature table and a cubic-spline locus), which cannot be seen at that
/// blue end.
///
/// **Conversion.** (u, v) goes to (x, y), then to XYZ with Y = 1, then to linear
/// Rec.709 through the same XYZ matrix sky.rs uses.
///
/// **Below about 1900 K** the locus leaves the Rec.709 gamut and blue goes
/// negative. Blue is clipped to 0 and the colour rescaled, so the luminance stays 1.
pub fn kelvin_to_rgb(kelvin: f32) -> Vec3f {
    let t = sane(kelvin, KELVIN_RANGE.0, KELVIN_RANGE.1);
    let t2 = t * t;
    let u = (0.860_117_73 + 1.541_182_6e-4 * t + 1.286_412_2e-7 * t2)
        / (1.0 + 8.424_202e-4 * t + 7.081_451_4e-7 * t2);
    let v = (0.317_398_73 + 4.228_062_6e-5 * t + 4.204_816_8e-8 * t2)
        / (1.0 - 2.897_418_2e-5 * t + 1.614_560_6e-7 * t2);
    let d = 2.0 * u - 8.0 * v + 4.0;
    let x = 3.0 * u / d;
    let y = 2.0 * v / d;
    let big_x = x / y;
    let big_z = (1.0 - x - y) / y;
    let rgb = xyz_to_linear_rgb([big_x, 1.0, big_z]);
    rgb / luminance(rgb).max(1.0e-6)
}

/// A green/magenta correction as an RGB multiplier.
/// - -1 is a strong plus-green, +1 a strong minus-green (magenta), 0 is neutral.
/// - It is scaled to luminance 1, so it shifts the hue of a white light without
///   changing its brightness.
pub fn tint_rgb(tint: f32) -> Vec3f {
    let t = sane(tint, -1.0, 1.0) * TINT_STRENGTH;
    let m = vec3f(1.0 + t, 1.0 - t, 1.0 + t);
    m / luminance(m)
}

pub fn studio_light_white(kelvin: f32, tint: f32) -> Vec3f {
    tint_white(kelvin_to_rgb(kelvin), tint)
}

pub fn tint_white(white: Vec3f, tint: f32) -> Vec3f {
    let c = white * tint_rgb(tint);
    c / luminance(c).max(1.0e-6)
}

pub fn studio_light_color(rgb: Option<[f32; 3]>, kelvin: f32, tint: f32, intensity_ev: f32) -> Vec3f {
    rgb.map(crate::vec).unwrap_or_else(|| studio_light_white(kelvin, tint)) * 2.0f32.powf(intensity_ev)
}

/// What a camera balanced at `kelvin` makes of the display's white (the generator's sky and sun, D65): the inverse of
/// that colour temperature's white (`kelvin_to_rgb`, on the Planckian locus), at luminance 1, so a light at
/// `kelvin` reads white, as a camera's kelvin setting makes it, and the rest of the map keeps its brightness. 6500 K
/// is therefore not the display's white: the locus there lies a little under D65 (Duv about -0.003), so a camera
/// balanced at 6500 K turns the map about 5 % greener (r/g 0.94, b/g 0.95); only None keeps the display's white.
pub fn camera_white(kelvin: f32) -> Vec3f {
    let k = kelvin_to_rgb(kelvin);
    let t = vec3f(1.0 / k.x.max(1.0e-3), 1.0 / k.y.max(1.0e-3), 1.0 / k.z.max(1.0e-3));
    t / luminance(t)
}

/// `c` through the camera's white (`Env::white`), channel by channel.
pub fn tinted(c: Vec3f, white: Vec3f) -> Vec3f {
    vec3f(c.x * white.x, c.y * white.y, c.z * white.z)
}
/// A light's angular bound: every direction the light can touch lies within
/// the cone. One dot product rejects the rest of the sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CullCone {
    pub axis: Vec3f,
    /// cos of the cone's half angle; below -1 lets every direction through.
    pub cos_max: f32,
}

impl CullCone {
    /// Lets every direction through.
    pub const ALL: CullCone = CullCone { axis: Vec3f { x: 0.0, y: 1.0, z: 0.0 }, cos_max: -2.0 };

    /// Every direction within `radius` radians of `axis`.
    pub fn new(axis: Vec3f, radius: f32) -> CullCone {
        // Written negated so a NaN radius lets everything through.
        if !(radius < std::f32::consts::PI) || axis.length_squared() < 1.0e-12 {
            return CullCone::ALL;
        }
        // A hair of slack: the cone must never cut a pixel the shape reaches.
        CullCone { axis: axis.normalize(), cos_max: (radius.max(0.0) + 1.0e-4).cos() }
    }

    /// The cone round the mean of `dirs` that holds all of them, widened by
    /// `margin` radians. Directions spread all round the sphere have no
    /// useful mean, and give `ALL`.
    pub fn around(dirs: &[Vec3f], margin: f32) -> CullCone {
        let mut sum = Vec3f::default();
        for d in dirs {
            sum += *d;
        }
        if dirs.is_empty() || sum.length() < 1.0e-3 * dirs.len() as f32 {
            return CullCone::ALL;
        }
        let axis = sum.normalize();
        let widest = dirs.iter().fold(0.0f32, |w, d| w.max(angle_between(axis, *d)));
        CullCone::new(axis, widest + margin)
    }

    #[inline]
    pub fn contains(&self, dir: Vec3f) -> bool {
        dir.dot(self.axis) >= self.cos_max
    }
}

/// The angle between two unit vectors, as atan2 of its sine and cosine:
/// accurate for tiny angles, where acos of the dot product is not.
#[inline]
pub fn angle_between(a: Vec3f, b: Vec3f) -> f32 {
    Vec3f::cross(a, b).length().atan2(a.dot(b))
}
/// A light's angular frame. `center` points at the light. `right` and `up` span the
/// tangent plane its shape is drawn in; both are unit length and perpendicular to
/// `center`, and `right x up = center`.
///
/// Plan P1: a light placed in 3D (`space::space_frame`) has a `face`: the
/// normal of its own plane, out of its back (`right x up`), with `right` and
/// `up` its own axes in that plane, which passes through `center` (its real
/// place over its distance). Its points are still `center + right x + up y`,
/// but a direction's (x, y) is where it meets that plane (`project`). None:
/// the tangent plane at `center`, every 2D light's.
#[derive(Clone, Copy, Debug)]
pub struct LightFrame {
    pub center: Vec3f,
    pub right: Vec3f,
    pub up: Vec3f,
    pub face: Option<Vec3f>,
}

impl LightFrame {
    /// The way the face's front looks: back at the camera for a 2D light
    /// (`-center`), the face's own front for a 3D one.
    pub fn front(&self) -> Vec3f {
        -self.face.unwrap_or(self.center)
    }

    /// The cosine of the cone round `center` that holds the box of half
    /// extents `half` in this frame's plane. In a tangent plane its corner,
    /// 1 / sqrt(1 + hx² + hy²). On a 3D face the farthest of its four corners
    /// (the directions within an angle under 90 degrees of `center` are a
    /// convex cone, so it holds the box when it holds the corners), or -1 (all
    /// round) when a corner lies 90 degrees or more out.
    pub fn cover_cos(&self, half: Vec2f) -> f32 {
        if self.face.is_none() {
            return 1.0 / (1.0 + half.x * half.x + half.y * half.y).sqrt();
        }
        let mut worst = 1.0f32;
        for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let q = self.center + self.right * (sx * half.x) + self.up * (sy * half.y);
            let c = q.dot(self.center) / q.length().max(1.0e-12);
            if !(c > 0.0) {
                return -1.0;
            }
            worst = worst.min(c);
        }
        worst
    }

    /// The angle round `center` that holds everything within `r` of the
    /// middle in this frame's plane: atan(r) in a tangent plane, the cone of
    /// the box round that disc on a 3D face (`cover_cos`).
    pub fn cone_radius(&self, r: f32) -> f32 {
        match self.face {
            None => r.atan(),
            Some(_) => self.cover_cos(vec2f(r, r)).max(-1.0).min(1.0).acos(),
        }
    }
}

/// The frame of a light at (azimuth, elevation), turned by `roll_deg`.
///
/// **Unrolled** it is `ibl::softbox`'s basis: `right = normalize(cross(+Y, center))`,
/// `up = cross(center, right)`. `right` is the horizontal direction of decreasing
/// azimuth, which is the viewer's left when facing the light; `up` tilts back over
/// the viewer's head as the light climbs.
///
/// **At the poles** `cross(+Y, center)` vanishes and any perpendicular will do. The
/// azimuth's own horizontal direction is used, which is the limit of the basis as
/// the light climbs, so the frame stays continuous up to the zenith.
///
/// **Roll.** Positive roll turns the shape counter-clockwise as the viewer sees it.
/// Because `right` points to the viewer's left, that turn carries `right` toward
/// `-up`.
pub fn light_frame(azimuth_deg: f32, elevation_deg: f32, roll_deg: f32) -> LightFrame {
    let center = dir_from_az_el(azimuth_deg, elevation_deg);
    let mut right = Vec3f::cross(vec3f(0.0, 1.0, 0.0), center);
    if right.length_squared() < 1.0e-8 {
        let (sin_az, cos_az) = azimuth_deg.to_radians().sin_cos();
        right = vec3f(-cos_az, 0.0, -sin_az);
    }
    let right = right.normalize();
    let up = Vec3f::cross(center, right);
    let (sin_r, cos_r) = roll_deg.to_radians().sin_cos();
    LightFrame {
        center,
        right: right * cos_r - up * sin_r,
        up: up * cos_r + right * sin_r,
        face: None,
    }
}

/// Gnomonic tangent-plane coordinates of `dir` in `frame`: `dir`'s right and up
/// components divided by its component along the centre. Great circles through the
/// frame map to straight lines, so a rect keeps straight sides.
///
/// Returns None when `dir` is more than about 87 degrees from the centre (dot <
/// [`PROJECT_MIN_COS`]), where the projection runs off to infinity.
///
/// Plan P1: on a 3D face (`LightFrame::face`) the coordinates are where the
/// ray along `dir` meets the face's plane, its offset from `center` along
/// `right` and `up` (the plane's own coordinates, orthonormal in it). None
/// where the ray does not meet it in front of the camera: the plane runs
/// through the camera (edge-on) or lies the other way. A 2D frame's is the
/// same thing for the plane facing the camera.
pub fn project(frame: &LightFrame, dir: Vec3f) -> Option<Vec2f> {
    if let Some(n) = frame.face {
        let t = frame.center.dot(n) / dir.dot(n);
        // Written negated so a NaN (edge-on, or a NaN direction) is rejected too.
        if !(t > 0.0 && t < f32::INFINITY) {
            return None;
        }
        let at = dir * t - frame.center;
        return Some(vec2f(at.dot(frame.right), at.dot(frame.up)));
    }
    let c = dir.dot(frame.center);
    // Written negated so a NaN direction is rejected too.
    if !(c >= PROJECT_MIN_COS) {
        return None;
    }
    Some(vec2f(dir.dot(frame.right) / c, dir.dot(frame.up) / c))
}

/// [`project`]'s limit: the smallest dot with the centre it places, about 87
/// degrees out, where the tangent plane is already 20 units from the centre.
pub const PROJECT_MIN_COS: f32 = 0.05;

/// [`project`], held at its limit: a direction further out than the plane
/// reaches comes back on the limit's circle, along its own bearing round the
/// centre, so what is laid in the plane goes on continuously past it. Only a
/// stroke draws that far from its middle (D3, L:180: a grid or a window there
/// stepped to fully bright where the plane ended). None only straight behind
/// the centre, where there is no bearing, and for NaN.
pub fn project_held(frame: &LightFrame, dir: Vec3f) -> Option<Vec2f> {
    if let Some(t) = project(frame, dir) {
        return Some(t);
    }
    // A 3D face has no limit to hold at: a ray that misses its plane is off it.
    if frame.face.is_some() {
        return None;
    }
    let (x, y) = (dir.dot(frame.right), dir.dot(frame.up));
    let bearing = (x * x + y * y).sqrt();
    if !(bearing > 1.0e-6) {
        return None;
    }
    let c = PROJECT_MIN_COS;
    let limit = (1.0 - c * c).sqrt() / c;
    Some(vec2f(x, y) * (limit / bearing))
}

/// Narrowest soft edge, in tangent units (about 0.006 degrees). A "hard" edge still
/// gets this much, so the step is resolved below a pixel and never becomes a
/// stair-step in an 8K bake.
pub const MIN_EDGE: f32 = 1.0e-4;
/// P2: how deep, as a share of a long disc's depth (its short half axis),
/// its soft edge's ramp starts (Softness / 2 + Penumbra) when the edge
/// begins to read the exact ellipse distance, and by when it reads it
/// alone (`PreparedLight::deep`). The first-order distance's levels have
/// no waist down to half the depth (in the limit of a needle they are
/// convex to exactly half) and are waisted deeper; blending from 0.5 to
/// 0.6 leaves no waist at any depth for aspects from 1.25:1 to 100:1
/// (review round 1 of P2, measured just below the peak). A ramp starting no
/// deeper than half the depth draws as before P2, bit for bit: so does
/// every disc without a picture, whose Softness reaches half the depth at
/// most; only a picture's Penumbra reaches deeper. (At Softness 0 the
/// narrowest edge, `MIN_EDGE`, starts a Penumbra 0.5 ramp a hair past half:
/// a disc whose short side is a degree or more reads a blend under 1 %.)
const DISC_EXACT_FROM: f32 = 0.5;
const DISC_EXACT_BY: f32 = 0.6;
/// With hotspot 1 the edge of the shape is e^-4 (about 2%) of its centre.
pub const HOTSPOT_FALLOFF: f32 = 4.0;
/// Grid points per axis of the key light's integral over its reach box
/// ([`integrate_box_key`]). A grid four times finer moves the built-in keys by under
/// 0.01 % and the worst case in the tests, a hard ring a twentieth of its radius thick,
/// by 0.09 %.
pub const KEY_GRID: usize = 256;

/// D2: the widest a stroke or a ring may spread round its middle and still be
/// the key, in degrees: the widest key cone a rect or a disc gets (half their
/// 170 degree limit). A stroke round the whole horizon has no middle to light
/// from, and a ring round the sky lies far out all round its middle: the
/// engine's light would come from straight up, lighting little and no
/// vertical surface, while all of the light left the map's lighting.
pub const KEY_MAX_SPREAD_DEG: f32 = 85.0;

/// Steps across a Ring light's band, soft edge included, and round a
/// quarter of it, of [`ring_facing`]'s polar sum (a ring is
/// mirrored across both its axes). A circle needs one step round (its light
/// depends on the radius alone).
const RING_FACING_STEPS: usize = 256;
const RING_FACING_TURNS: usize = 32;
/// An even disc of half-angle r, `cos_r` its cosine: a surface facing it
/// receives π sin²r / 2π(1 - cos r) = (1 + cos r) / 2 of its light.
pub fn even_disc_facing(cos_r: f32) -> f32 {
    0.5 * (1.0 + cos_r)
}
/// Signed distance to a rect with half extents `half` and corner radius `radius`
/// (iq's rounded box, the knob's `rect_d`). Everything is in tangent-plane units.
pub fn sd_round_rect(p: Vec2f, half: Vec2f, radius: f32) -> f32 {
    let qx = p.x.abs() - half.x + radius;
    let qy = p.y.abs() - half.y + radius;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - radius
}

/// Two values for point `p` and an ellipse with half axes `half`:
/// - the normalised elliptical radius k0, which is 1 on the ellipse;
/// - the tangent-plane length of one unit of k0 near `p`, k0 / |grad k0|.
///
/// This is iq's first-order ellipse distance. It is exact for a circle and close
/// near the edge, which is where the soft edge reads it. Deep inside a long
/// ellipse it is not: the centre is as deep as the half axis along the way
/// in, so a disc holds it at its inradius and a ramp that reaches deep reads
/// the exact distance (`PreparedLight::mask`, P2).
pub fn ellipse_metric(p: Vec2f, half: Vec2f) -> (f32, f32) {
    let nx = p.x / half.x;
    let ny = p.y / half.y;
    let k0 = (nx * nx + ny * ny).sqrt();
    let gx = nx / half.x;
    let gy = ny / half.y;
    let k1 = (gx * gx + gy * gy).sqrt();
    let scale = if k1 > 1.0e-12 { k0 / k1 } else { half.x.min(half.y) };
    (k0, scale)
}

/// Whether an ellipse with half axes `half` is a circle, as far as its
/// distance goes: its first-order distance is then exact (`ellipse_metric`)
/// and its exact one is its radius's (`ellipse_distance`).
pub fn is_circle(half: Vec2f) -> bool {
    let (ax, ay) = (half.x as f64, half.y as f64);
    (ax - ay).abs() <= 1.0e-6 * ax.max(ay)
}

/// The exact signed distance from `p` to the ellipse with half axes `half`,
/// negative inside (iq's closed-form ellipse distance, worked in f64: it
/// solves a quartic for the nearest point). A circle, where the quartic
/// degenerates, is its radius's distance. P2: a disc whose ramp reaches
/// deep reads it (`PreparedLight::mask`).
pub fn ellipse_distance(p: Vec2f, half: Vec2f) -> f32 {
    let (mut px, mut py) = ((p.x as f64).abs(), (p.y as f64).abs());
    let (mut ax, mut ay) = (half.x as f64, half.y as f64);
    if is_circle(half) {
        return ((px * px + py * py).sqrt() - 0.5 * (ax + ay)) as f32;
    }
    if px > py {
        std::mem::swap(&mut px, &mut py);
        std::mem::swap(&mut ax, &mut ay);
    }
    let l = ay * ay - ax * ax;
    let m = ax * px / l;
    let m2 = m * m;
    let n = ay * py / l;
    let n2 = n * n;
    let c = (m2 + n2 - 1.0) / 3.0;
    let c3 = c * c * c;
    let q = c3 + m2 * n2 * 2.0;
    let d = c3 + m2 * n2;
    let g = m + m * n2;
    let co = if d < 0.0 {
        let h = (q / c3).clamp(-1.0, 1.0).acos() / 3.0;
        let s = h.cos();
        let t = h.sin() * 3f64.sqrt();
        let rx = (-c * (s + t + 2.0) + m2).max(0.0).sqrt();
        let ry = (-c * (s - t + 2.0) + m2).max(0.0).sqrt();
        (ry + l.signum() * rx + g.abs() / (rx * ry).max(1.0e-300) - m) / 2.0
    } else {
        let h = 2.0 * m * n * d.sqrt();
        let s = (q + h).signum() * (q + h).abs().cbrt();
        let u = (q - h).signum() * (q - h).abs().cbrt();
        let rx = -s - u - c * 4.0 + 2.0 * m2;
        let ry = (s - u) * 3f64.sqrt();
        let rm = (rx * rx + ry * ry).sqrt();
        (ry / (rm - rx).max(1.0e-300).sqrt() + 2.0 * g / rm.max(1.0e-300) - m) / 2.0
    };
    let co = co.clamp(0.0, 1.0);
    let (rx, ry) = (ax * co, ay * (1.0 - co * co).sqrt());
    let length = ((rx - px) * (rx - px) + (ry - py) * (ry - py)).sqrt();
    let inside = (px / ax) * (px / ax) + (py / ay) * (py / ay) < 1.0;
    (if inside { -length } else { length }) as f32
}

pub fn backdrop_gradient(top: Vec3f, horizon: Vec3f, floor: Vec3f, soft_deg: f32, dir: Vec3f) -> Vec3f {
    let elevation = sane(dir.y, -1.0, 1.0).asin().to_degrees();
    if elevation >= 0.0 {
        horizon + (top - horizon) * smoothstep(0.0, soft_deg, elevation)
    } else {
        horizon + (floor - horizon) * smoothstep(0.0, soft_deg, -elevation)
    }
}

/// Tangent-plane coverage and reach of an analytic light.
#[derive(Clone, Copy, Debug)]
pub struct AnalyticMask {
    pub half: Vec2f,
    pub corner: f32,
    pub ring_mid: f32,
    pub ring_half: f32,
    pub band: f32,
    pub long_disc_depth: f32,
    pub reach: Vec2f,
    pub hotspot: f32,
}

impl AnalyticMask {
    pub fn new(shape: StudioLightShape, half: Vec2f, corner: f32, inner: f32, softness: f32, hotspot: f32) -> (Self, f32) {
        let short = half.x.min(half.y);
        let ring_half = 0.5 * (1.0 - inner);
        let inradius = if shape == StudioLightShape::Ring { ring_half * short } else { short };
        let band = (softness * inradius).max(MIN_EDGE);
        let mask = Self {
            half, corner: corner * short, ring_mid: 0.5 * (1.0 + inner), ring_half, band,
            long_disc_depth: if shape == StudioLightShape::Disc && !is_circle(half) { short } else { 0.0 },
            reach: vec2f(half.x + band, half.y + band), hotspot: HOTSPOT_FALLOFF * hotspot,
        };
        (mask, inradius)
    }

    /// The cone that holds this light's reach box, corners and soft edge
    /// included: 1 / sqrt(1 + rx² + ry²), no smaller than `project`'s limit
    /// (`PROJECT_MIN_COS`), past which nothing is drawn.
    ///
    /// Plan P1: a 3D face's is the cone round its middle that holds its
    /// reach box on the face (`LightFrame::cover_cos`), all round when it
    /// reaches 90 degrees out; no plane limit holds it.
    pub fn box_cover(&self, frame: &LightFrame) -> f32 {
        if frame.face.is_some() {
            return frame.cover_cos(self.reach);
        }
        (1.0 / (1.0 + self.reach.x * self.reach.x + self.reach.y * self.reach.y).sqrt()).max(PROJECT_MIN_COS)
    }
    /// How far a disc's edge, its ramp widened inward by `inset`, reads the
    /// exact ellipse distance in place of the first-order one (P2, `mask`):
    /// 0 while the ramp starts no deeper than `DISC_EXACT_FROM` of the
    /// disc's depth, rising smoothly to 1 by `DISC_EXACT_BY` of it and
    /// staying 1 deeper. 0 for a circle and every other shape.
    pub fn deep(&self, inset: f32) -> f32 {
        if self.long_disc_depth > 0.0 {
            smoothstep(DISC_EXACT_FROM, DISC_EXACT_BY, (0.5 * self.band + inset) / self.long_disc_depth)
        } else {
            0.0
        }
    }

    /// Coverage 0..=1 at tangent-plane point `p`: the soft edge times the
    /// hotspot falloff. `inset` widens the edge inward (P1, a picture's
    /// Penumbra): one smoothstep from half the band plus `inset` inside the
    /// outline to half the band outside it, so the light's reach stays.
    pub fn mask(&self, shape: StudioLightShape, p: Vec2f, inset: f32) -> f32 {
        // Cheap box cull first. Most of the sphere is far from any light.
        if p.x.abs() > self.reach.x || p.y.abs() > self.reach.y {
            return 0.0;
        }
        // Signed distance to the edge (negative inside) and the squared radial
        // position used for the hotspot (0 at the centre, 1 at the edge).
        let (distance, r2) = match shape {
            StudioLightShape::Rect => {
                let nx = p.x / self.half.x;
                let ny = p.y / self.half.y;
                (sd_round_rect(p, self.half, self.corner), nx * nx + ny * ny)
            }
            StudioLightShape::Disc => {
                // The first-order distance (`ellipse_metric`) is (k0 - 1)
                // times the half axis along the way in, so a long disc's
                // centre reads as deep as its long half axis seen along it
                // and as its short one seen across it, and its levels
                // deeper than about half the disc's depth are waisted. P2:
                // a ramp that reached deeper than the disc (Softness / 2 +
                // Penumbra above 1) pinched the centre into a bow-tie, and
                // one that reached past half its depth had a core with a
                // waist. No point of the disc is deeper than its inradius
                // (the short half axis), so the first-order distance is
                // held there (every way into the centre ends at one value),
                // and as the ramp reaches deeper (`deep`) the edge reads the
                // exact distance instead, whose levels are the disc's inner
                // parallels: convex, no waist, the centre alone deepest. A
                // ramp near the edge has `deep` 0: it draws as before, bit
                // for bit. The ramp is this call's: the bare shape (`cover`,
                // no inset) reads the blend its own ramp gives.
                let (k0, scale) = ellipse_metric(p, self.half);
                let first = ((k0 - 1.0) * scale).max(-self.half.x.min(self.half.y));
                let deep = self.deep(inset);
                let distance = if deep > 0.0 { first + (ellipse_distance(p, self.half) - first) * deep } else { first };
                (distance, k0 * k0)
            }
            StudioLightShape::Ring => {
                // abs(r - R) - w, with the radius measured in the ellipse's own units.
                let (k0, scale) = ellipse_metric(p, self.half);
                let off = (k0 - self.ring_mid).abs();
                let across = off / self.ring_half;
                ((off - self.ring_half) * scale, across * across)
            }
            // Drawn by the shape core. Reaching here means its outline could not
            // be built (a stroke with fewer than two points): it covers nothing.
            StudioLightShape::Scrim => return 0.0,
        };
        let edge = 1.0 - smoothstep(-0.5 * self.band - inset, 0.5 * self.band, distance);
        if edge <= 0.0 {
            return 0.0;
        }
        if self.hotspot > 0.0 {
            edge * (-self.hotspot * r2).exp()
        } else {
            edge
        }
    }
}

/// Composite one non-occluding analytic emitter or flag.
pub fn blend_mask(blend: Blend, acc: Vec3f, color: Vec3f, mask: f32) -> Vec3f {
    if !(mask > 0.0) { return acc; }
    match blend {
        Blend::Add => acc + color * mask,
        Blend::Multiply => acc * (Vec3f::all(1.0) + (color - Vec3f::all(1.0)) * mask),
    }
}

pub fn ring_facing(frame: &LightFrame, analytic: &AnalyticMask, beam: impl Fn(Vec3f) -> f32) -> f32 {
    let short = analytic.half.x.min(analytic.half.y);
    let past = 0.5 * analytic.band / short;
    let (k_lo, k_hi) = ((1.0 - 2.0 * analytic.ring_half - past).max(0.0), 1.0 + past);
    let turns = if is_circle(analytic.half) { 1 } else { RING_FACING_TURNS };
    let (dk, dphi) = ((k_hi - k_lo) / RING_FACING_STEPS as f32, std::f32::consts::FRAC_PI_2 / turns as f32);
    let (mut sum, mut weighted) = (0.0f64, 0.0f64);
    for i in 0..RING_FACING_STEPS {
        let k = k_lo + (i as f32 + 0.5) * dk;
        for j in 0..turns {
            let (sin, cos) = ((j as f32 + 0.5) * dphi).sin_cos();
            let p = vec2f(analytic.half.x * k * cos, analytic.half.y * k * sin);
            if let Some(n) = frame.face {
                // Plan P1: on a 3D face dΩ = |n.c| dx dy / |q|³ and the
                // cosine from the axis is q.c / |q|, q the face's point;
                // its light is drawn through its beam, and the mask reads
                // p's squares only, so the quarter still holds it all.
                let quarter = [vec2f(p.x, p.y), vec2f(-p.x, p.y), vec2f(p.x, -p.y), vec2f(-p.x, -p.y)];
                for p in quarter {
                    let q = frame.center + frame.right * p.x + frame.up * p.y;
                    let len = q.length();
                    let m = analytic.mask(StudioLightShape::Ring, p, 0.0) * beam(q / len);
                    if !(m > 0.0) {
                        continue;
                    }
                    let solid = (m * k * n.dot(frame.center).abs() / (len * len * len)) as f64;
                    sum += solid;
                    // Past 90 degrees from the middle's direction a point faces nothing along the axis.
                    weighted += solid * (q.dot(frame.center) / len).max(0.0) as f64;
                }
                continue;
            }
            // `project`'s limit, as in `key_emission`.
            let r2 = 1.0 + p.x * p.x + p.y * p.y;
            if !(r2 <= 400.0) {
                continue;
            }
            let m = analytic.mask(StudioLightShape::Ring, p, 0.0);
            if !(m > 0.0) {
                continue;
            }
            let solid = (m * k / (r2 * r2.sqrt())) as f64;
            sum += solid;
            weighted += solid / (r2.sqrt() as f64);
        }
    }
    if sum > 0.0 { (weighted / sum) as f32 } else { 1.0 }
}

/// What one pass over the key light gives.
#[derive(Clone, Copy, Debug)]
pub struct KeyIntegral {
    /// The key's whole emission, ∫ L dΩ per channel.
    pub emission: Vec3f,
    /// ∫ L cosθ dΩ / ∫ L dΩ in luminance, θ measured from the key's centre: the
    /// share of the emission a surface facing the key receives. 1 for a key that
    /// draws nothing.
    pub facing: f32,
    /// The cosine of the half-angle of the cone around the key's centre that holds
    /// the whole reach box, corners and soft edge included.
    pub cos_cover: f32,
}

/// Integrate emitted radiance and its facing cosine over the light's box in solid angle.
pub fn integrate_box_key(
    frame: &LightFrame, reach: Vec2f, color: Vec3f, cos_cover: f32, n: usize,
    sample: impl Fn(f32, f32, &dyn Fn() -> Vec3f) -> (f32, Vec3f),
    dim: Option<&dyn Fn(Vec3f, Vec3f) -> Vec3f>,
) -> KeyIntegral {
    let n = n.max(1);
    let cell = vec2f(2.0 * reach.x / n as f32, 2.0 * reach.y / n as f32);
    // Plan P1: a 3D key's grid lies on its face, where dΩ = |n.c| dx dy / |q|³
    // (q the face's point, c its middle's direction) and the cosine from the
    // axis is q.c / |q|; its face reaches as far as it does, no plane limit.
    let face = frame.face.map(|normal| normal.dot(frame.center).abs());
    let mut sum = [0.0f64; 3];
    let mut weighted = [0.0f64; 3];
    for j in 0..n {
        let y = -reach.y + (j as f32 + 0.5) * cell.y;
        let mut row = Vec3f::default();
        let mut row_weighted = Vec3f::default();
        for i in 0..n {
            let x = -reach.x + (i as f32 + 0.5) * cell.x;
            // `project`'s limit: past a dot of 0.05 with the centre nothing is drawn,
            // and the dot here is 1 / sqrt(r2). A 3D face's r2 is |q|².
            let r2 = match face {
                None => 1.0 + x * x + y * y,
                Some(_) => (frame.center + frame.right * x + frame.up * y).length_squared(),
            };
            if face.is_none() && !(r2 <= 400.0) {
                continue;
            }
            let dir = || (frame.center + frame.right * x + frame.up * y).normalize();
            let (m, tint) = sample(x, y, &dir);
            if !(m > 0.0) {
                continue;
            }
            let (cos, w) = match face {
                None => {
                    let cos = 1.0 / r2.sqrt();
                    (cos, m * cos / r2)
                }
                Some(nc) => {
                    let len = r2.sqrt();
                    let q = frame.center + frame.right * x + frame.up * y;
                    // A turned face can reach past 90 degrees from its middle's
                    // direction; that part faces nothing along the axis (0, not less).
                    ((q.dot(frame.center) / len).max(0.0), m * nc / (r2 * len))
                }
            };
            let mut w = Vec3f::all(w) * tint;
            if let Some(dim) = dim {
                w = dim(dir(), w);
            }
            row += w;
            row_weighted += w * cos;
        }
        sum[0] += row.x as f64;
        sum[1] += row.y as f64;
        sum[2] += row.z as f64;
        weighted[0] += row_weighted.x as f64;
        weighted[1] += row_weighted.y as f64;
        weighted[2] += row_weighted.z as f64;
    }
    let area = (cell.x * cell.y) as f64;
    let scaled = |s: [f64; 3]| color * vec3f((s[0] * area) as f32, (s[1] * area) as f32, (s[2] * area) as f32);
    let emission = scaled(sum);
    // Luminance weighs the channels as the eye does: a coloured gel's key still
    // gets one share.
    let (total, cosine) = (luminance(emission), luminance(scaled(weighted)));
    let facing = if total > 0.0 { (cosine / total).clamp(0.0, 1.0) } else { 1.0 };
    KeyIntegral { emission, facing, cos_cover }
}
