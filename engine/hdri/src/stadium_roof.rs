//! A stand's roof as the top of a hangar (plan hdri-stadium stage 3; his words: "Zo'n dak lijkt op de bovenkant van
//! een grote hangar, dus wellicht kunnen we onze hangar gebruiken?"): the hangar's arched section (arch.rs
//! `ArchSection`) swept along the stand, the arc from the front edge (s = 0) to the back springing, its chord tilted;
//! lattice ribs (arch.rs `Truss`) in planes across the stand every bay, a lattice girder along the front edge on
//! columns, the sheet's underside corrugated (room_material.rs `profile_sum`) with its purlins painted on it. What the
//! hangar's section does not have is added here: springings at different heights with no walls (`Section`, the arc in
//! a tilted chord's frame), and a rib whose depth runs from one value at the front to another at the back (the truss
//! asked with the depth at the point).
//!
//! Every member is drawn the hangar's way (arch.rs `member_cover`): where the ray crosses a rib's plane, the nearest
//! member as wide as the ray sees it through its thickness, covering its share of the texel's footprint, as one layer;
//! nothing is a mesh.

use crate::arch::{stripe, ArchSection, Truss};
use crate::room_material::profile_sum;
use makepad_draw::vec2f;

/// The arc of a stand's roof in the stand's (w, y) plane: the hangar's section (`arch`, with no walls) on the chord
/// from the front springing (w_e, y_e) to the back one (w_b, y_b), `rise` over the chord's middle. The arch's own
/// frame is the chord's: x from the chord's middle toward the back, y up off it.
#[derive(Clone, Debug)]
pub(crate) struct Section {
    pub w_e: f32,
    pub y_e: f32,
    /// The chord's unit in (w, y).
    pub ca: f32,
    pub sa: f32,
    pub arch: ArchSection,
}

impl Section {
    pub fn new(w_e: f32, y_e: f32, w_b: f32, y_b: f32, rise: f32) -> Section {
        let (dw, dy) = (w_b - w_e, y_b - y_e);
        let c = (dw * dw + dy * dy).sqrt().max(1.0e-3);
        let half = 0.5 * c;
        // (the rise held first, so the arch puts no walls under it)
        let rise = rise.clamp(1.0e-3 * half, half);
        Section { w_e, y_e, ca: dw / c, sa: dy / c, arch: ArchSection::new(c, 0.0, rise) }
    }

    /// The arc's length round from the front springing to the back one.
    pub fn length(&self) -> f32 {
        self.arch.length()
    }

    /// The chord frame (x from the middle toward the back, y up off the chord) to (w, y).
    pub fn to_world(&self, xc: f32, yc: f32) -> (f32, f32) {
        let a = xc + self.arch.half;
        (self.w_e + a * self.ca - yc * self.sa, self.y_e + a * self.sa + yc * self.ca)
    }

    /// (w, y) to the chord frame.
    pub fn local(&self, w: f32, y: f32) -> (f32, f32) {
        let a = (w - self.w_e) * self.ca + (y - self.y_e) * self.sa;
        let b = -(w - self.w_e) * self.sa + (y - self.y_e) * self.ca;
        (a - self.arch.half, b)
    }

    /// A direction in the chord frame to (w, y).
    pub fn dir(&self, vx: f32, vy: f32) -> (f32, f32) {
        (vx * self.ca - vy * self.sa, vx * self.sa + vy * self.ca)
    }

    /// The arc's point at s round from the front springing, `inset` in from it (toward the circle's centre).
    pub fn point(&self, s: f32, inset: f32) -> (f32, f32) {
        let p = self.arch.point_in(s, inset);
        self.to_world(p.x, p.y)
    }

    /// The arc's s at a point of the chord frame (its angle round the centre, held to the arc).
    pub fn s_at(&self, xc: f32, yc: f32) -> f32 {
        self.arch.s_at(vec2f(xc, yc))
    }

    /// The sheet's height over w (held to the span; w grows with s along the arc, so s is found by halving). Made at
    /// a bake's start only.
    pub fn y_at(&self, w: f32) -> f32 {
        let (mut lo, mut hi) = (0.0f32, self.length());
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if self.point(mid, 0.0).0 < w {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        self.point(0.5 * (lo + hi), 0.0).1
    }

    /// Where a ray (o, d in (w, y), any length) meets the arc first after t0 and before t1: its t and s. The circle's
    /// two roots, each kept only inside the arc's angle.
    pub fn hit(&self, ow: f32, oy: f32, dw: f32, dy: f32, t0: f32, t1: f32) -> Option<(f32, f32)> {
        let ArchSection { radius, centre, angle, .. } = self.arch;
        let (cw, cy) = self.to_world(0.0, centre);
        let (pw, py) = (ow - cw, oy - cy);
        let a = dw * dw + dy * dy;
        if !(a > 1.0e-12) {
            return None;
        }
        let b = pw * dw + py * dy;
        let c = pw * pw + py * py - radius * radius;
        let disc = b * b - a * c;
        if !(disc >= 0.0) {
            return None;
        }
        let q = disc.sqrt();
        for t in [(-b - q) / a, (-b + q) / a] {
            if t > t0 && t < t1 {
                let (xc, yc) = self.local(ow + dw * t, oy + dy * t);
                let th = xc.atan2(yc - centre);
                if th.abs() <= angle {
                    return Some((t, radius * (th + angle)));
                }
            }
        }
        None
    }

    /// The arc's normal into the section (down, toward the centre) at s, in (w, y).
    pub fn normal_in(&self, s: f32) -> (f32, f32) {
        let n = self.arch.normal(s);
        self.dir(n.x, n.y)
    }
}

/// A lattice rib, girder or purlin of a stand's roof or the vault (arch.rs `Truss`, no posts, panels from 0) asked for
/// its member nearest a point `inset` in from its outline at `along` round it, with the truss `depth` deep there;
/// `grow` is the in-plane unit inward, `run` the unit along. (The gap from the member's middle line, its in-plane
/// normal, its half width.)
#[allow(clippy::too_many_arguments)]
pub(crate) fn lattice(inset: f32, grow: (f32, f32), along: f32, run: (f32, f32), top: f32, depth: f32, chord: f32, web: f32, pitch: f32) -> (f32, (f32, f32), f32) {
    let truss = Truss { top, depth, chord, web, pitch, phase: 0.0, posts: false };
    let m = truss.nearest((inset, vec2f(grow.0, grow.1)), (along, vec2f(run.0, run.1)), true);
    (m.gap, (m.normal.x, m.normal.y), m.half)
}

/// The stand's sheet's profile across one 0.2 m period (its own numbers in room_material.rs `profile_sum`'s table):
/// crest, web, valley, web, as (where each face ends, its shade).
const PROFILE: [(f32, f32); 4] = [(0.04, 1.15), (0.065, 0.55), (0.175, 1.0), (0.2, 1.3)];

/// room_material.rs `corrugated` on the sheet's underside: the albedo factor at u across the profile and v along its
/// ribs (round the arc), box-filtered across over the footprint; 1 x 6 m sheets with laps, a few replaced. (factor,
/// replaced.)
pub(crate) fn corrugated(u: f32, v: f32, foot: f32, seed: u32) -> (f32, bool) {
    let mean = profile_sum(0.2, &PROFILE) / 0.2;
    let f = foot.max(1.0e-4);
    let relief = (profile_sum(u + 0.5 * f, &PROFILE) - profile_sum(u - 0.5 * f, &PROFILE)) / (f * mean);
    let si = u.floor() as i32;
    let from = super::noise::hash01(si, 0, 0, seed) * 6.0;
    let sj = ((v - from) / 6.0).floor() as i32;
    let sh = super::noise::hash01(si, sj, 1, seed);
    let k = ((1.0 / foot.max(1.0e-6) - 1.5) / 2.0).clamp(0.0, 1.0);
    let k = k * k * (3.0 - 2.0 * k);
    let replaced = sh < 0.06;
    let tone = 1.0 + k * (0.06 * (((sh * 7.13).fract()) - 0.5) + if replaced { 0.1 } else { 0.0 });
    let lap_at = v - from - sj as f32 * 6.0;
    let lap = stripe(lap_at.min(6.0 - lap_at), 0.008, foot);
    (tone * relief * (1.0 - 0.25 * lap), replaced)
}
