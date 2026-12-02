//! The world outside the office's windows: the generator's own sky and ground (an `Env` baked without its key, so the
//! sun is drawn once, as the sun's own light), and in front of it the street: a row of street trees and the building
//! across the street.
//!
//! - The building is a facade plane `FACADE_Z` metres out from the window wall: five storeys of concrete bands and
//!   window bays with piers, a shop front on the ground floor and a parapet. Its glass shows a dark room behind a
//!   little of the sky it mirrors; some bays have their blinds down. It is lit by the sky that faces it.
//! - The trees are leaf canopies (foliage.rs, the gobos' trees: limbs forking into twigs that carry leaves in clumps,
//!   sky between them) cut to round crowns, on trunks, in a plane `TREES_Z` out; their leaves lit by the sky above
//!   them, a little light coming through.
//! - A view ray through a window is traced from the glass to the trees and the facade (each a plane, so the parallax
//!   between the windows is exact); what it misses is the sky and ground.
//! - The windows' light on the room reads the same street, blurred: it is composited once from the middle of the
//!   window wall into a small map of the outside, so the room's light falls by what the street hides of the sky.
use makepad_draw::*;
use makepad_render_material::ibl::EnvMap;
use std::f32::consts::PI;

use crate::foliage::Foliage;
use crate::patterns::{edge, fbm, gl, h01};
use crate::EnvSun;

/// How far out from the window wall the trees and the facade stand (m; the wall is z 0, out is -z).
const TREES_Z: f32 = -9.0;
const FACADE_Z: f32 = -23.0;

/// The sun as the office receives it: its direction (toward it), its disc's radiance and the cosine of its radius.
#[derive(Clone, Copy, Debug)]
pub struct Sun {
    pub dir: Vec3f,
    pub radiance: Vec3f,
    pub cos_radius: f32,
}

/// A street tree: its trunk's foot (x along the street), its crown's middle height and half sizes, its canopy.
struct Tree {
    x: f32,
    crown: Vec2f,
    half: Vec2f,
    leaves: Foliage,
    seed: u32,
}

/// The street in front of the office.
pub struct Street {
    trees: Vec<Tree>,
    /// The irradiance on the facade (facing the office) and on a crown's leaves, from the sky.
    on_facade: Vec3f,
    on_leaves: Vec3f,
    seed: u32,
}

pub fn lum(c: Vec3f) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

fn equirect(d: Vec3f, w: usize, h: usize) -> (f32, f32) {
    let u = 0.5 + d.x.atan2(-d.z) / (2.0 * PI);
    let v = d.y.clamp(-1.0, 1.0).acos() / PI;
    (u.rem_euclid(1.0) * w as f32 - 0.5, v * h as f32 - 0.5)
}

fn bilinear(map: &[Vec3f], w: usize, h: usize, d: Vec3f) -> Vec3f {
    let (x, y) = equirect(d, w, h);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |i: i32, j: i32| map[j.clamp(0, h as i32 - 1) as usize * w + i.rem_euclid(w as i32) as usize];
    let (i, j) = (x0 as i32, y0 as i32);
    let top = at(i, j) * (1.0 - fx) + at(i + 1, j) * fx;
    let bottom = at(i, j + 1) * (1.0 - fx) + at(i + 1, j + 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

/// The direction at texel (i, j) of a w x h equirect.
fn texel_dir(i: usize, j: usize, w: usize, h: usize) -> Vec3f {
    let (phi, theta) = (((i as f32 + 0.5) / w as f32 - 0.5) * 2.0 * PI, (j as f32 + 0.5) / h as f32 * PI);
    vec3f(theta.sin() * phi.sin(), theta.cos(), -theta.sin() * phi.cos())
}

/// The irradiance of `map` on a surface facing `n`.
fn irradiance(map: &[Vec3f], w: usize, h: usize, n: Vec3f) -> Vec3f {
    let mut e = Vec3f::default();
    for j in 0..h {
        let theta = PI * (j as f32 + 0.5) / h as f32;
        let dw = (2.0 * PI / w as f32) * (PI / h as f32) * theta.sin();
        for i in 0..w {
            let c = texel_dir(i, j, w, h).dot(n);
            if c > 0.0 {
                e += map[j * w + i] * (c * dw);
            }
        }
    }
    e
}

impl Street {
    fn new(sky: &[Vec3f], w: usize, h: usize, seed: u32, span: f32) -> Street {
        // the building across faces the office (+z); the office's own block hides some of its sky
        let on_facade = irradiance(sky, w, h, vec3f(0.0, 0.0, 1.0)) * 0.5;
        let on_leaves = (irradiance(sky, w, h, vec3f(0.0, 1.0, 0.0)) + on_facade) * 0.5;
        let mut trees = Vec::new();
        // a tree about every 8 m along the street, from beyond one end of the window wall to beyond the other
        let n = ((span + 8.0) / 8.0).ceil() as usize + 1;
        for (k, x) in (0..n).map(|k| -4.0 + k as f32 * (span + 8.0) / (n - 1) as f32).enumerate() {
            let s = seed.wrapping_add(k as u32 * 977);
            let half = vec2f(3.0 + 0.7 * h01(s, 1), 2.7 + 0.5 * h01(s, 2));
            let crown = vec2f(x + 0.6 * (h01(s, 3) - 0.5), 2.4 + 0.9 * half.y + 0.6 * h01(s, 4));
            // a canopy over the crown's box, 1 s-unit a metre, leaves about 8 cm
            let leaves = Foliage::leaves(half, 0.85, 0.23, s, 0.012);
            trees.push(Tree { x: x + 0.3 * (h01(s, 5) - 0.5), crown, half, leaves, seed: s });
        }
        Street { trees, on_facade, on_leaves, seed }
    }

    /// The facade at a point (x along the street, y up; m) seen at footprint `foot`, and the sky it mirrors
    /// (`sky_up`): its radiance. Concrete bands, piers, glass with a dark room behind, blinds in some bays, a shop
    /// front below, a parapet.
    fn facade(&self, x: f32, y: f32, foot: f32, sky_up: Vec3f) -> Vec3f {
        let concrete = vec3f(0.24, 0.228, 0.212) * (1.0 + 0.08 * fbm(x, y, 2.0, 4, foot, self.seed) + 0.04 * gl(x, y, 0.05, foot, self.seed ^ 3));
        let lit = |a: Vec3f| a * (self.on_facade / PI);
        let top = 17.6;
        if y > top {
            return Vec3f::default();
        }
        if y > top - 0.9 {
            return lit(concrete * 0.95);
        }
        let ground = 4.2;
        let (storey, bay) = (3.35, 1.8);
        // where in its storey and bay the point lies
        let (fy, sy) = if y < ground { (y / ground, -1.0) } else { (((y - ground) / storey).fract(), ((y - ground) / storey).floor()) };
        let bx = (x / bay).floor();
        let fx = x / bay - bx;
        let hb = crate::noise::hash3_u32(bx as i32, sy as i32, 5, self.seed);
        // glass: a window's opening in its bay and storey
        let (gx0, gx1, gy0, gy1) = if sy < 0.0 { (0.04, 0.96, 0.08, 0.86) } else { (0.08, 0.92, 0.3, 0.9) };
        let ex = (fx - gx0).min(gx1 - fx) * bay;
        let ey = (fy - gy0).min(gy1 - fy) * if sy < 0.0 { ground } else { storey };
        let inside = 1.0 - edge(ex.min(ey), foot, bay, 0.3);
        // a mullion down the middle of each window, a transom in the shop front
        let mull = edge((fx - 0.5).abs() * bay - 0.03, foot, bay, 0.03);
        let glass = {
            let room = vec3f(0.018, 0.017, 0.016) * (self.on_facade / PI) * (1.0 + 2.0 * h01(hb, 1));
            let blind = h01(hb, 2) < 0.3;
            let down = gy1 - (gy1 - gy0) * h01(hb, 3);
            if blind && fy > down {
                lit(vec3f(0.45, 0.44, 0.40) * (0.6 + 0.2 * h01(hb, 4)))
            } else {
                room + sky_up * 0.09
            }
        };
        let frame = lit(vec3f(0.12, 0.12, 0.13));
        let wall = lit(concrete);
        let g = glass * (1.0 - mull) + frame * mull;
        wall * (1.0 - inside) + g * inside
    }

    /// The light along `d` from `o` (a point of the window's glass, or of the window wall), at angular footprint
    /// `pix`; `sky` is the generator's outside along a direction.
    pub fn view(&self, o: Vec3f, d: Vec3f, pix: f32, sky: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        if d.z >= -1.0e-4 {
            return sky(d);
        }
        // what lies behind the trees: the facade or the sky and ground
        let behind = {
            let t = (FACADE_Z - o.z) / d.z;
            let p = o + d * t;
            let ground_t = if d.y < 0.0 { -o.y / d.y } else { f32::INFINITY };
            if ground_t < t || p.y > 17.6 || p.y < 0.0 {
                sky(d)
            } else {
                let up = vec3f(d.x, -d.y, -d.z).normalize();
                self.facade(p.x, p.y, t * pix, sky(up))
            }
        };
        let t = (TREES_Z - o.z) / d.z;
        let p = o + d * t;
        if d.y < 0.0 && -o.y / d.y < t {
            return behind;
        }
        let mut through = 1.0f32;
        for tree in &self.trees {
            // the trunk, then the crown
            let foot = t * pix;
            if p.y < tree.crown.y && (p.x - tree.x).abs() < 0.13 + foot && p.y > 0.0 {
                let k = 1.0 - edge((p.x - tree.x).abs() - 0.11 - 0.02 * (p.y * 0.7).sin(), foot, 1.0, 0.0);
                through *= 1.0 - k;
                continue;
            }
            let q = vec2f(p.x - tree.crown.x, p.y - tree.crown.y);
            let r = vec2f(q.x / tree.half.x, q.y / tree.half.y);
            let rr = (r.x * r.x + r.y * r.y).sqrt();
            // a round crown, its edge broken by clumps
            let rim = 1.0 + 0.18 * gl(q.x, q.y, 1.1, foot, tree.seed) + 0.1 * gl(q.x, q.y, 0.45, foot, tree.seed ^ 9);
            if rr < rim {
                let mask = ((rim - rr) / 0.12).clamp(0.0, 1.0);
                let tr = tree.leaves.transmission(q);
                through *= 1.0 - mask * (1.0 - tr);
            }
        }
        if through >= 1.0 {
            return behind;
        }
        // the leaves: dark green lit by the sky above, clumps lighter and darker, a little sky through them
        let shade = 1.0 + 0.35 * fbm(p.x, p.y, 1.5, 3, t * pix, self.seed ^ 77);
        let leaf = vec3f(0.055, 0.075, 0.035) * shade;
        let lr = leaf * (self.on_leaves / PI) + sky(d) * vec3f(0.02, 0.03, 0.01);
        behind * through + lr * (1.0 - through)
    }
}

/// The world outside the windows as the office's camera sees it (`super::camera_white`): the generator's sky and ground
/// without the sun's disc (an equirect, bilinear), the street in front of it, the same composited from the window wall
/// and blurred to about 11 degrees for the windows' light, the sun, and the unit its radiance is in.
pub struct Outside {
    w: usize,
    h: usize,
    sky: Vec<Vec3f>,
    bw: usize,
    bh: usize,
    blur: Vec<Vec3f>,
    pub street: Option<Street>,
    /// The near buildings (buildings/mod.rs) and where the room's frame lies in theirs: what a view ray meets
    /// before the sky and ground, in place of the street. None: the street, or the sky.
    pub near: Option<(crate::buildings::Buildings, Vec3f)>,
    pub sun: Option<Sun>,
    /// The outside's radiance per cd/m²: its sky (no sun) gives a horizontal illuminance of `sky_lux`.
    pub per_nit: f32,
}

impl Outside {
    /// The outside from a baked map without its key (`Env::bake_keyless_par`), its key `sun`, and the horizontal
    /// illuminance its sky stands for (lux: an overcast or a clear day's sky without the sun gives about 15 000); with
    /// a street (`street_seed`) along a window wall `span` long, or none. `view_from` is where the windows' blurred
    /// light is composited from.
    pub fn new(map: &EnvMap, sun: Option<EnvSun>, sky_lux: f32, street_seed: Option<u32>, span: f32, view_from: Vec3f) -> Outside {
        let (w, h) = (map.width, map.height);
        // the sky and the sun as the office's camera sees them (`super::camera_white`), balanced for lamps until the
        // office is built (`Outside::balance`)
        let cam = super::camera_white(crate::studio::kelvin_to_rgb(super::BALANCE_K));
        let sky: Vec<Vec3f> = map.data.iter().map(|c| vec3f(c[0], c[1], c[2]) * cam).collect();
        // the sky's horizontal illuminance in its own units
        let e = lum(irradiance(&sky, w, h, vec3f(0.0, 1.0, 0.0)));
        let per_nit = (e / sky_lux).max(1.0e-12);
        let street = street_seed.map(|s| Street::new(&sky, w, h, s, span));
        let sun = sun.map(|s| Sun { dir: s.dir.normalize(), radiance: s.radiance * cam, cos_radius: s.cos_radius });
        let s = (w / 32).max(1);
        let mut out = Outside { w, h, sky, bw: w / s, bh: (h / s).max(1), blur: Vec::new(), street, near: None, sun, per_nit };
        out.blur = out.blurred(view_from);
        out
    }

    /// The outside with the near buildings `kit` in it, the room's frame at `offset` in the kit's (x east, y up
    /// from the street, z south), its blurred light seen again from `view_from`.
    pub fn with_buildings(mut self, kit: crate::buildings::Buildings, offset: Vec3f, view_from: Vec3f) -> Outside {
        self.near = Some((kit, offset));
        self.blur = self.blurred(view_from);
        self
    }

    /// The blur: box means of 32 x 32 texels of the outside seen from the window wall, read bilinearly.
    fn blurred(&self, view_from: Vec3f) -> Vec<Vec3f> {
        let (w, h, bw, bh) = (self.w, self.h, self.bw, self.bh);
        let s = (w / 32).max(1);
        let mut blur = vec![Vec3f::default(); bw * bh];
        let step = 4;
        for bj in 0..bh {
            for bi in 0..bw {
                let mut sum = Vec3f::default();
                let mut n = 0;
                for j in (bj * s..((bj + 1) * s).min(h)).step_by(step) {
                    for i in (bi * s..(bi + 1) * s).step_by(step) {
                        let d = texel_dir(i, j, w, h);
                        sum += if self.street.is_some() || self.near.is_some() { self.view(view_from, d, 0.05) } else { self.sky[j * w + i] };
                        n += 1;
                    }
                }
                blur[bj * bw + bi] = sum / n.max(1) as f32;
            }
        }
        blur
    }

    /// The outside as a camera whose white is `gain` times this one's sees it: every light of it (the sky, its blur,
    /// the street's light, the sun) is the sky's times something, so each takes the gain; the unit follows, so the sky
    /// still gives the same lux (`per_nit`). Gives the unit's ratio, after over before.
    pub fn balance(&mut self, gain: Vec3f) -> f32 {
        let before = lum(irradiance(&self.sky, self.w, self.h, vec3f(0.0, 1.0, 0.0)));
        for c in self.sky.iter_mut().chain(self.blur.iter_mut()) {
            *c *= gain;
        }
        if let Some(st) = &mut self.street {
            st.on_facade *= gain;
            st.on_leaves *= gain;
        }
        if let Some(sun) = &mut self.sun {
            sun.radiance *= gain;
        }
        let ratio = lum(irradiance(&self.sky, self.w, self.h, vec3f(0.0, 1.0, 0.0))) / before.max(1.0e-12);
        self.per_nit *= ratio;
        ratio
    }

    /// The generator's sky and ground along `d`.
    pub fn sky(&self, d: Vec3f) -> Vec3f {
        bilinear(&self.sky, self.w, self.h, d)
    }

    /// What a view ray through the glass at `o` sees along `d`: the near buildings, or the street, then the sky.
    pub fn view(&self, o: Vec3f, d: Vec3f, pix: f32) -> Vec3f {
        if let Some((kit, offset)) = &self.near {
            return kit.view(o + *offset, d, pix, &|d| self.sky(d));
        }
        match &self.street {
            Some(st) => st.view(o, d, pix, &|d| self.sky(d)),
            None => self.sky(d),
        }
    }

    /// The radiance of a diffuser facing out along `n` lit by the outside (a blind's fabric before it passes its
    /// share): the blurred outside's irradiance on it over pi.
    pub fn diffused(&self, n: Vec3f) -> Vec3f {
        irradiance(&self.blur, self.bw, self.bh, n) / PI
    }

    /// The outside seen from the window wall, blurred: the windows' light.
    pub fn soft_sky(&self, d: Vec3f) -> Vec3f {
        bilinear(&self.blur, self.bw, self.bh, d)
    }
}
