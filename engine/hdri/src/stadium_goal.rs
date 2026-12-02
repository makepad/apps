//! The goals (plan hdri-stadium round 6), built from their measures (`GoalSpec`), no mesh: two goals at the goal
//! lines' middles, the posts and the crossbar round white tubes, the net's frame behind them (the top rods, the back
//! bar, the stanchions down to the ground and the ground bars), the net on its four faces (its roof, back and two
//! sides) as the share of the texel's footprint its cords cover. Lit by the floods (a light cube at the goal), and
//! casting their shadows on the turf: each cluster of floodlights is a disc of its own size seen from the ground point,
//! and a tube takes the share of it the tube's width covers there (a post's shadow is sharp at its foot and soft up
//! it, as a mast's headframe makes it); the net takes its cords' mean.
//!
//! In a goal's own frame: a along the goal line (the stadium's x), b back out of the pitch from the goal line's outer
//! edge, y up. The Laws of the Game: 7.32 m between the posts' inner faces, 2.44 m from the ground to the crossbar's
//! underside, posts and crossbar 12 cm round, their back edge on the goal line's outer edge.
use super::stadium::pulse;
use super::stadium_light::{cube_e, Cube, LightSet};
use super::arch::stripe;
use super::stadium_seats::Layers;

/// A goal's measures (metres): inside width and height, the posts' and crossbar's diameter, how far behind the goal
/// line the net's roof reaches (its top rods) and how far its foot reaches (the stanchions' and ground bars' feet),
/// the frame's tubes' diameter, the net's mesh and cord.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GoalSpec {
    pub width: f32,
    pub height: f32,
    pub post: f32,
    pub depth_top: f32,
    pub depth_foot: f32,
    pub frame: f32,
    pub mesh: f32,
    pub cord: f32,
}

/// A club ground's goals: the Laws' frame, a net 0.9 m deep at its roof and 2 m at its foot on 40 mm stanchions,
/// a 120 mm square mesh of 4.5 mm cord.
pub(crate) const GOAL: GoalSpec = GoalSpec { width: 7.32, height: 2.44, post: 0.12, depth_top: 0.9, depth_foot: 2.0, frame: 0.04, mesh: 0.12, cord: 0.0045 };

/// The posts' and crossbar's white paint, the frame's, the net's white cord.
const POST_WHITE: [f32; 3] = [0.80, 0.80, 0.78];
const FRAME_WHITE: [f32; 3] = [0.70, 0.70, 0.68];
const NET_WHITE: [f32; 3] = [0.74, 0.74, 0.72];

/// A round tube from `p` along the unit `e` for `len`, radius `r`.
#[derive(Clone, Copy, Debug)]
struct Tube {
    p: [f32; 3],
    e: [f32; 3],
    len: f32,
    r: f32,
    white: bool,
}

/// A face of the net: from `p` along the units `u` and `v` (lengths `lu`, `lv`), its normal `n`; a side face is cut
/// where the net's back slopes down (`slope`: at v = y its edge is at u = slope.0 + slope.1 y).
#[derive(Clone, Copy, Debug)]
struct Net {
    p: [f32; 3],
    u: [f32; 3],
    v: [f32; 3],
    n: [f32; 3],
    lu: f32,
    lv: f32,
    slope: Option<(f32, f32)>,
}

/// A cluster of floodlights as the goal's shadow sees it: its centre, its radius, its share of the floods' light on
/// the ground at the goal.
#[derive(Clone, Copy, Debug)]
struct Source {
    c: [f32; 3],
    r: f32,
    w: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Goal {
    tubes: Vec<Tube>,
    nets: Vec<Net>,
    /// Its bounds (stadium frame), grown by a margin for the footprint's band.
    lo: [f32; 3],
    hi: [f32; 3],
    /// The light on it, and the share of the light its net's cords stop.
    cube: Cube,
    net_mean: f32,
    sources: Vec<Source>,
    /// The ground its shadows can reach (x0, z0, x1, z1).
    shadow: [f32; 4],
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len3(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// The closest approach of the ray o + t d (d unit) and the tube's axis: t, the point's place along the axis, the
/// offset from the axis to the ray there and the sine between them; None when they run parallel.
fn approach(o: [f32; 3], d: [f32; 3], tb: &Tube) -> Option<(f32, f32, [f32; 3], f32)> {
    let w0 = sub(o, tb.p);
    let b = dot(d, tb.e);
    let den = 1.0 - b * b;
    if den < 1.0e-6 {
        return None;
    }
    let (dd, ee) = (dot(d, w0), dot(tb.e, w0));
    let t = (b * ee - dd) / den;
    let s = (ee - b * dd) / den;
    let off = [0, 1, 2].map(|k| w0[k] + d[k] * t - tb.e[k] * s);
    Some((t, s, off, den.sqrt()))
}

impl Goal {
    /// The goal on the goal line at z = `side` x `line` (stadium frame), measured by `spec`, lit by `cube`; its shadows
    /// from the clusters of `lights`.
    pub fn new(spec: &GoalSpec, side: f32, line: f32, cube: Cube, lights: &LightSet) -> Goal {
        let r = 0.5 * spec.post;
        let rf = 0.5 * spec.frame;
        let hw = 0.5 * spec.width + r;
        let yt = spec.height + r;
        let (dt, df) = (spec.depth_top, spec.depth_foot);
        // (goal frame to the stadium's: a, y, b)
        let at = |a: f32, y: f32, b: f32| [a, y, side * (line + b)];
        let dir = |a: f32, y: f32, b: f32| {
            let l = (a * a + y * y + b * b).sqrt();
            [a / l, y / l, side * b / l]
        };
        let tube = |p: [f32; 3], q: [f32; 3], r: f32, white: bool| {
            let v = sub(q, p);
            let len = len3(v);
            Tube { p, e: [v[0] / len, v[1] / len, v[2] / len], len, r, white }
        };
        let mut tubes = Vec::new();
        for sa in [-1.0f32, 1.0] {
            // the post, its back on the goal line's outer edge, up to the crossbar's top
            tubes.push(tube(at(sa * hw, 0.0, -r), at(sa * hw, yt + r, -r), r, true));
            // the net's frame: the top rod back from the post's top, the stanchion down to the ground, the ground bar
            tubes.push(tube(at(sa * hw, yt, 0.0), at(sa * hw, yt, dt), rf, false));
            tubes.push(tube(at(sa * hw, yt, dt), at(sa * hw, rf, df), rf, false));
            tubes.push(tube(at(sa * hw, rf, 0.0), at(sa * hw, rf, df), rf, false));
        }
        tubes.push(tube(at(-hw - r, yt, -r), at(hw + r, yt, -r), r, true));
        tubes.push(tube(at(-hw, yt, dt), at(hw, yt, dt), rf, false));
        tubes.push(tube(at(-hw, rf, df), at(hw, rf, df), rf, false));

        // the net: its roof from the crossbar back to the top rods, its back down to the ground bar, its sides
        let back = ((df - dt) * (df - dt) + yt * yt).sqrt();
        let back_n = dir(0.0, df - dt, yt);
        let mut nets = vec![
            Net { p: at(-hw, yt, 0.0), u: [1.0, 0.0, 0.0], v: [0.0, 0.0, side], n: [0.0, 1.0, 0.0], lu: 2.0 * hw, lv: dt, slope: None },
            Net { p: at(-hw, yt, dt), u: [1.0, 0.0, 0.0], v: dir(0.0, -yt, df - dt), n: back_n, lu: 2.0 * hw, lv: back, slope: None },
        ];
        for sa in [-1.0f32, 1.0] {
            nets.push(Net { p: at(sa * hw, 0.0, 0.0), u: [0.0, 0.0, side], v: [0.0, 1.0, 0.0], n: [1.0, 0.0, 0.0], lu: df, lv: yt, slope: Some((df, (dt - df) / yt)) });
        }

        let (b0, b1) = (line - 2.0 * r, line + df);
        let m = 0.3;
        let lo = [-hw - r - m, 0.0, side * if side > 0.0 { b0 } else { b1 } - m];
        let hi = [hw + r + m, yt + r + m, side * if side > 0.0 { b1 } else { b0 } + m];

        // the floods' clusters seen from the ground at the goal's mouth: each its centre and radius weighed by its
        // fittings' light there, its share of the light on level ground
        let g = at(0.0, 0.0, 0.5 * df);
        let ncl = lights.reps.len();
        let mut acc = vec![([0.0f32; 3], 0.0f32, 0.0f32); ncl];
        let mut e_of = Vec::with_capacity(lights.fittings.len());
        for f in &lights.fittings {
            let v = sub(f.pos, g);
            let d2 = dot(v, v);
            let d = d2.sqrt();
            let l = [v[0] / d, v[1] / d, v[2] / d];
            let e = if l[1] > 0.0 { (f.intensity([-l[0], -l[1], -l[2]]) * l[1] / d2).max(0.0) * (0.2126 * f.colour[0] + 0.7152 * f.colour[1] + 0.0722 * f.colour[2]) } else { 0.0 };
            e_of.push(e);
            let a = &mut acc[f.cluster as usize];
            for k in 0..3 {
                a.0[k] += e * f.pos[k];
            }
            a.1 += e;
        }
        for (f, e) in lights.fittings.iter().zip(&e_of) {
            let a = &mut acc[f.cluster as usize];
            if a.1 > 0.0 {
                let c = a.0.map(|v| v / a.1);
                let q = sub(f.pos, c);
                a.2 += e * dot(q, q);
            }
        }
        let total: f32 = acc.iter().map(|a| a.1).sum();
        let mut sources = Vec::new();
        let mut reach: f32 = 0.0;
        for a in &acc {
            if !(a.1 > 0.0 && total > 0.0) {
                continue;
            }
            let c = a.0.map(|v| v / a.1);
            let up = c[1] - (yt + r);
            if !(up > 0.0) {
                continue;
            }
            // (a disc of the fittings' spread: the rms distance from its centre, as a uniform disc's radius)
            let rr = (2.0 * a.2 / a.1).sqrt();
            let flat = ((c[0] - g[0]).powi(2) + (c[2] - g[2]).powi(2)).sqrt();
            reach = reach.max((yt + r) * flat / up);
            sources.push(Source { c, r: rr, w: a.1 / total });
        }
        let shadow = [lo[0] - reach, lo[2] - reach, hi[0] + reach, hi[2] + reach];
        let net_mean = 1.0 - (1.0 - spec.cord / spec.mesh).powi(2);
        Goal { tubes, nets, lo, hi, cube, net_mean, sources, shadow }
    }

    /// The goal along the ray (stadium frame, `d` unit) before `tmax`, into `layers`: every tube and the net's faces,
    /// each the share of the footprint (`foot` radians) it covers.
    pub fn layers(&self, o: [f32; 3], d: [f32; 3], tmax: f32, foot: f32, spec: &GoalSpec, layers: &mut Layers) {
        let pi = std::f32::consts::PI;
        // (the bounds first: most rays pass it by; grown by the widest footprint met in them, so a far goal's tubes keep
        // the whole band their coverage spreads over when a texel spans more than the bounds' margin)
        let c = [0, 1, 2].map(|k| 0.5 * (self.lo[k] + self.hi[k]));
        let half = len3([0, 1, 2].map(|k| 0.5 * (self.hi[k] - self.lo[k])));
        let grow = foot * (len3(sub(c, o)) + half);
        let (mut tn, mut tf) = (0.0f32, tmax);
        for k in 0..3 {
            let (lo, hi) = (self.lo[k] - grow, self.hi[k] + grow);
            if d[k].abs() < 1.0e-9 {
                if o[k] < lo || o[k] > hi {
                    return;
                }
                continue;
            }
            let (a, b) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
            tn = tn.max(a.min(b));
            tf = tf.min(a.max(b));
        }
        if tf < tn {
            return;
        }
        for tb in &self.tubes {
            let Some((t, s, off, sin)) = approach(o, d, tb) else { continue };
            if !(t > 1.0e-3 && t < tmax) {
                continue;
            }
            let fp = (foot * t).max(1.0e-5);
            let dist = len3(off);
            // (across the tube its width's share of the footprint; along it the ends', the footprint stretched along the
            // axis as the look runs along it)
            let cover = stripe(dist, tb.r, fp) * stripe(s - 0.5 * tb.len, 0.5 * tb.len, fp / sin.max(0.05));
            if !(cover > 0.002) {
                continue;
            }
            // (the normal where the ray meets the round tube: out toward the ray's side by its offset, the rest toward
            // the eye)
            let side = (dist / tb.r).min(1.0);
            let back = (1.0 - side * side).sqrt();
            let b = dot(d, tb.e);
            let dp = [d[0] - b * tb.e[0], d[1] - b * tb.e[1], d[2] - b * tb.e[2]];
            let lp = len3(dp).max(1.0e-6);
            let os = if dist > 1.0e-7 { [off[0] / dist, off[1] / dist, off[2] / dist] } else { [0.0; 3] };
            let n = [0, 1, 2].map(|k| os[k] * side - dp[k] / lp * back);
            let e = cube_e(&self.cube, n);
            let a = if tb.white { POST_WHITE } else { FRAME_WHITE };
            layers.push(t, [0, 1, 2].map(|k| a[k] * e[k] / pi), cover);
        }
        for net in &self.nets {
            let dn = dot(d, net.n);
            if dn.abs() < 1.0e-4 {
                continue;
            }
            let t = dot(sub(net.p, o), net.n) / dn;
            if !(t > 1.0e-3 && t < tmax) {
                continue;
            }
            let q = [o[0] + d[0] * t - net.p[0], o[1] + d[1] * t - net.p[1], o[2] + d[2] * t - net.p[2]];
            let (a, b) = (dot(q, net.u), dot(q, net.v));
            let fp = (foot * t).max(1.0e-5);
            let k = dn.abs().max(0.05);
            let (du, dv) = (dot(d, net.u) / k, dot(d, net.v) / k);
            let (fu, fv) = (fp * (1.0 + du * du).sqrt(), fp * (1.0 + dv * dv).sqrt());
            let mut cover = stripe(a - 0.5 * net.lu, 0.5 * net.lu, fu) * stripe(b - 0.5 * net.lv, 0.5 * net.lv, fv);
            if let Some((u0, k)) = net.slope {
                cover *= ((u0 + k * b - a) / fu + 0.5).clamp(0.0, 1.0);
            }
            if !(cover > 0.002) {
                continue;
            }
            // (the cords along both ways, each a periodic pulse box-filtered over the footprint: their mean far off)
            let cu = pulse(a + 0.5 * spec.cord, 0.0, spec.cord, spec.mesh, fu);
            let cv = pulse(b + 0.5 * spec.cord, 0.0, spec.cord, spec.mesh, fv);
            let cords = 1.0 - (1.0 - cu) * (1.0 - cv);
            // (a cord is lit all round: the light on both faces' mean)
            let (e0, e1) = (cube_e(&self.cube, net.n), cube_e(&self.cube, [-net.n[0], -net.n[1], -net.n[2]]));
            layers.push(t, [0, 1, 2].map(|k| NET_WHITE[k] * 0.5 * (e0[k] + e1[k]) / pi), cover * cords);
        }
    }

    /// The share of the floods' light on the ground at (x, z) (stadium frame) the goal leaves: 1 off its shadows.
    pub fn light_left(&self, x: f32, z: f32) -> f32 {
        let s = &self.shadow;
        if !(x > s[0] && x < s[2] && z > s[1] && z < s[3]) {
            return 1.0;
        }
        let p = [x, 0.0, z];
        let mut stopped = 0.0;
        for src in &self.sources {
            let v = sub(src.c, p);
            let dist = len3(v);
            let l = [v[0] / dist, v[1] / dist, v[2] / dist];
            // (the cluster's half angle seen from here)
            let a = (src.r / dist).max(1.0e-3);
            let mut pass = 1.0f32;
            for tb in &self.tubes {
                let Some((t, s, off, sin)) = approach(p, l, tb) else { continue };
                if !(t > 0.0 && t < dist) {
                    continue;
                }
                // (the tube's angular width against the disc's: the share of the disc it covers, the ends by the
                // penumbra's width there)
                let cover = stripe(len3(off) / t, tb.r / t, 2.0 * a) * stripe(s - 0.5 * tb.len, 0.5 * tb.len, 2.0 * a * t / sin.max(0.05));
                pass *= 1.0 - cover.min(1.0);
            }
            for net in &self.nets {
                let dn = dot(l, net.n);
                if dn.abs() < 1.0e-4 {
                    continue;
                }
                let t = dot(sub(net.p, p), net.n) / dn;
                if !(t > 0.0 && t < dist) {
                    continue;
                }
                let q = [p[0] + l[0] * t - net.p[0], p[1] + l[1] * t - net.p[1], p[2] + l[2] * t - net.p[2]];
                let (au, bv) = (dot(q, net.u), dot(q, net.v));
                let pen = 2.0 * a * t;
                let mut cover = stripe(au - 0.5 * net.lu, 0.5 * net.lu, pen) * stripe(bv - 0.5 * net.lv, 0.5 * net.lv, pen);
                if let Some((u0, k)) = net.slope {
                    cover *= ((u0 + k * bv - au) / pen + 0.5).clamp(0.0, 1.0);
                }
                pass *= 1.0 - self.net_mean * cover;
            }
            stopped += src.w * (1.0 - pass);
        }
        (1.0 - stopped).clamp(0.0, 1.0)
    }
}
