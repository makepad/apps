//! An arched cross-section and the strip its vault rolls out to (the arched room, `RoomParams::arch`; the stadium's
//! roofs, stadium_roof.rs `Section` and stadium_vault.rs, along their own paths), the lattice truss drawn in a plane
//! across it, and how a member of one covers a texel where a ray crosses that plane.
//!
//! The section stands on a floor: two straight side walls `wall` high and `2 half` apart, and over them a circular
//! arc through both wall tops (the springings) and the crown, `crown` over the floor. Its rise (crown less walls) is
//! at most half the span, so the arc is at most a half circle and the section is convex: a hangar's low arch on tall
//! walls, a Nissen hut's half circle from the floor, a tunnel's or a bridge's barrel. Section coordinates: `a` across
//! from the middle (toward the east), `y` up from the floor.
//!
//! The vault is the arc swept along a path, so it is a flat strip rolled up: its own coordinates are the distance
//! along the path and `s`, the distance round the arc from the west springing (0) to the east one (`length`).
//! Whatever lies on it (a material, a light grid, ribs, skylights) works in those flat metres. Nothing here knows the
//! path or the room: a straight hall sweeps it along z, and any other path can sweep it as well.

use makepad_draw::*;

/// The arc is drawn as a polygon (an open end's light, `ArchSection::outline`) of at most this many segments, each
/// spanning at most SEGMENT_DEG round the arc: a half circle's 24 lose 0.3 % of its area, a hangar's low arch's six
/// (its 44 degrees) 0.5 %. Each corner is an arctangent per lookup of the end's light.
pub const SEGMENTS_MAX: usize = 24;
const SEGMENT_DEG: f32 = 180.0 / SEGMENTS_MAX as f32;
/// The outline's corners at most: the two floor corners and the arc's points.
pub const CORNERS_MAX: usize = SEGMENTS_MAX + 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArchSection {
    /// Half the span (the walls' distance from the middle) and the walls' height, metres.
    pub half: f32,
    pub wall: f32,
    /// The crown's height over the floor.
    pub crown: f32,
    /// The arc's radius, its centre's height over the floor (below the floor for a low arch), and half the angle it
    /// spans round that centre, radians.
    pub radius: f32,
    pub centre: f32,
    pub angle: f32,
    /// The outline's polygon (`outline`), its first `count` corners, worked out once: an open end's light goes round
    /// it per lookup.
    corners: [Vec2f; CORNERS_MAX],
    count: usize,
}

impl ArchSection {
    /// The section `span` wide on walls `wall` high with its crown `crown` over the floor; its rise is held between
    /// a thousandth of the half span and the half span (a half circle).
    pub fn new(span: f32, wall: f32, crown: f32) -> ArchSection {
        let half = 0.5 * span.max(1.0e-3);
        let rise = (crown - wall).clamp(1.0e-3 * half, half);
        let wall = (crown - rise).max(0.0);
        let crown = wall + rise;
        // the circle through the springings (+-half, wall) and the crown (0, crown): room_window.rs' arched head
        let radius = (half * half + rise * rise) / (2.0 * rise);
        let centre = crown - radius;
        let angle = (half / radius).min(1.0).asin();
        let mut arch = ArchSection { half, wall, crown, radius, centre, angle, corners: [Vec2f::default(); CORNERS_MAX], count: 0 };
        // the floor's west and east corners, then the arc's points from the east springing over the crown to the west
        let n = arch.segments();
        arch.corners[0] = vec2f(-half, 0.0);
        arch.corners[1] = vec2f(half, 0.0);
        for i in 0..=n {
            arch.corners[2 + i] = arch.point(arch.length() * (1.0 - i as f32 / n as f32));
        }
        arch.count = n + 3;
        arch
    }

    /// The arc's length round from springing to springing: the vault strip's width.
    pub fn length(&self) -> f32 {
        2.0 * self.radius * self.angle
    }

    /// The section's area: the walls' rectangle and the arc's segment over it.
    pub fn area(&self) -> f32 {
        let r = self.radius;
        2.0 * self.half * self.wall + r * r * (self.angle - self.angle.sin() * self.angle.cos())
    }

    /// The soffit's height over the floor at `a` across (the walls' top beyond the springings).
    pub fn roof(&self, a: f32) -> f32 {
        let a = a.clamp(-self.half, self.half);
        let r = self.radius;
        (self.centre + (r * r - a * a).max(0.0).sqrt()).max(self.wall)
    }

    /// The section's half width at `y` over the floor: the span's half up to the springings, inside the arc above,
    /// 0 over the crown.
    pub fn half_width(&self, y: f32) -> f32 {
        if y <= self.wall {
            return self.half;
        }
        let h = y - self.centre;
        (self.radius * self.radius - h * h).max(0.0).sqrt().min(self.half)
    }

    /// How far along `d` (the ray's across and up parts; any length, the answer in its units) a ray from `o`
    /// inside the section leaves it through the arc; infinite where it leaves through a wall or the floor, or runs
    /// along the vault's length. One quadratic, in double precision: a low arch's circle is wide, and its centre far
    /// below the floor.
    pub fn exit(&self, o: Vec2f, d: Vec2f) -> f32 {
        let (ox, oy) = (o.x as f64, (o.y - self.centre) as f64);
        let (dx, dy) = (d.x as f64, d.y as f64);
        let qa = dx * dx + dy * dy;
        if !(qa > 1.0e-18) {
            return f32::INFINITY;
        }
        let r = self.radius as f64;
        let b = ox * dx + oy * dy;
        let c = ox * ox + oy * oy - r * r;
        let disc = b * b - qa * c;
        if !(disc >= 0.0) {
            return f32::INFINITY;
        }
        // the far root: where the ray leaves the circle
        let t = (-b + disc.sqrt()) / qa;
        if !(t > 0.0) || o.y as f64 + t * dy < self.wall as f64 {
            return f32::INFINITY;
        }
        t as f32
    }

    /// The strip's `s` of the arc's point in the direction of `p` from its centre: the distance round from the west
    /// springing, held to the arc.
    pub fn s_at(&self, p: Vec2f) -> f32 {
        let theta = p.x.atan2(p.y - self.centre).clamp(-self.angle, self.angle);
        self.radius * (theta + self.angle)
    }

    /// The arc's point at `s` round from the west springing.
    pub fn point(&self, s: f32) -> Vec2f {
        self.point_in(s, 0.0)
    }

    /// The point `inset` in from the arc (toward its centre) at `s` round from the west springing.
    pub fn point_in(&self, s: f32, inset: f32) -> Vec2f {
        let (sin, cos) = (s / self.radius - self.angle).sin_cos();
        let r = self.radius - inset;
        vec2f(r * sin, self.centre + r * cos)
    }

    /// The arc's normal into the section at `s`.
    pub fn normal(&self, s: f32) -> Vec2f {
        let (sin, cos) = (s / self.radius - self.angle).sin_cos();
        vec2f(-sin, -cos)
    }

    /// The arc's normal into the section where the direction of `p` from its centre meets it.
    pub fn normal_at(&self, p: Vec2f) -> Vec2f {
        let off = vec2f(p.x, p.y - self.centre);
        let len = off.length();
        if len > 1.0e-6 { vec2f(-off.x / len, -off.y / len) } else { vec2f(0.0, -1.0) }
    }

    /// How far `p` lies inside the arc's circle (negative outside): the distance to the vault along its normal.
    pub fn under(&self, p: Vec2f) -> f32 {
        self.radius - vec2f(p.x, p.y - self.centre).length()
    }

    /// The signed distance from `p` to the section's outline, negative inside: the floor, the walls and, over the
    /// springings, the arc (exact inside, near enough outside for an edge's filter).
    pub fn distance(&self, p: Vec2f) -> f32 {
        let sides = (-p.y).max(p.x.abs() - self.half);
        if p.y > self.wall {
            sides.max(-self.under(p))
        } else {
            sides
        }
    }

    /// How far `p` lies in from the section's sides and its vault, the nearer of the two (a wall's straight offset, the
    /// arc's concentric one: a line at one depth runs round the inside as a rib's chord does, its corner where the two
    /// meet), and the way that depth grows (unit).
    pub fn inside(&self, p: Vec2f) -> (f32, Vec2f) {
        let side = self.half - p.x.abs();
        let off = vec2f(p.x, p.y - self.centre);
        let rho = off.length().max(1.0e-6);
        let vault = self.radius - rho;
        if side < vault { (side, vec2f(-p.x.signum(), 0.0)) } else { (vault, vec2f(-off.x / rho, -off.y / rho)) }
    }

    /// The distance round the inside to `p`'s place (`round_length` in all): up the west wall from its foot, round
    /// the arc (its `s`, after the wall's height) and down the east wall; and the way it grows (unit, along the
    /// inside). A point nearer a wall than the vault (as `inside` takes its depth) has its height for its place, held
    /// to the wall's top; one nearer the vault, below the springings too, its direction from the arc's centre.
    pub fn round(&self, p: Vec2f) -> (f32, Vec2f) {
        if self.half - p.x.abs() < self.radius - vec2f(p.x, p.y - self.centre).length() {
            let y = p.y.min(self.wall);
            return if p.x < 0.0 { (y, vec2f(0.0, 1.0)) } else { (self.round_length() - y, vec2f(0.0, -1.0)) };
        }
        let off = vec2f(p.x, p.y - self.centre);
        let rho = off.length().max(1.0e-6);
        (self.wall + self.s_at(p), vec2f(off.y / rho, -off.x / rho))
    }

    /// The length round the inside from the west wall's foot to the east one's: the walls and the arc.
    pub fn round_length(&self) -> f32 {
        2.0 * self.wall + self.length()
    }

    /// The point `depth` in from the outline at `along` round it (`round`): on a wall, or on the arc's concentric
    /// circle (a rib's chord there).
    pub fn round_point(&self, along: f32, depth: f32) -> Vec2f {
        if along <= self.wall {
            return vec2f(-(self.half - depth), along);
        }
        if along >= self.wall + self.length() {
            return vec2f(self.half - depth, self.round_length() - along);
        }
        let q = self.point(along - self.wall);
        let n = self.normal(along - self.wall);
        vec2f(q.x + n.x * depth, q.y + n.y * depth)
    }

    /// The arc's segments in the outline (`outline`): one per SEGMENT_DEG of its angle, at least two.
    pub fn segments(&self) -> usize {
        ((2.0 * self.angle).to_degrees() / SEGMENT_DEG).ceil().clamp(2.0, SEGMENTS_MAX as f32) as usize
    }

    /// The outline's polygon round the section: the floor's west and east corners, then the arc's points from the east
    /// springing over the crown to the west one (`segments` of it).
    pub fn outline(&self) -> &[Vec2f] {
        &self.corners[..self.count]
    }
}

/// A lattice truss as its plane sees it (a rib round an arched section, a girder along a wall, a tie along a hall): two
/// chords at depths `top` and `top + depth` in from an outline, a Warren web of diagonals zig-zagging between them, one
/// every `pitch` round it from `phase`, with `posts` a post across at every node too, and each member `chord` or `web`
/// half wide in the plane. It knows nothing of the outline: a point is handed to it as its depth in and its place
/// round (`ArchSection::inside` and `round` for a rib). A truss of another depth in places (a rib's leg up a wall) is
/// asked with the depth there (`nearest_at`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Truss {
    pub top: f32,
    pub depth: f32,
    pub chord: f32,
    pub web: f32,
    pub pitch: f32,
    pub phase: f32,
    pub posts: bool,
}

/// The member of a truss nearest a point in its plane (`Truss::nearest`): the point's distance from its middle line
/// (signed, metres), that line's normal there (unit, in the plane) and the member's half width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Member {
    pub gap: f32,
    pub normal: Vec2f,
    pub half: f32,
}

impl Truss {
    /// The member nearest a point `depth` in from the outline (growing along `grow`) and `along` round it (growing
    /// along `run`), the web left out where `web` is false (where the chords turn a corner): the chords, and between
    /// them the diagonal of the panel the point lies in or of its neighbours and the posts at its ends. A diagonal runs
    /// from one chord at a panel's end to the other at its next, every other one turned the other way, so they meet in
    /// a zig-zag.
    pub fn nearest(&self, inside: (f32, Vec2f), round: (f32, Vec2f), web: bool) -> Member {
        self.nearest_at(inside, round, web, self.depth)
    }

    /// `nearest` with the truss `deep` deep at the point (its inner chord there; a rib's leg's).
    pub fn nearest_at(&self, (depth, grow): (f32, Vec2f), (along, run): (f32, Vec2f), web: bool, deep: f32) -> Member {
        let chord = |at: f32| Member { gap: depth - at, normal: grow, half: self.chord };
        let (outer, inner) = (chord(self.top), chord(self.top + deep));
        let mut best = if outer.gap.abs() < inner.gap.abs() { outer } else { inner };
        let inset = depth - self.top;
        if !web || !(inset > -self.web && inset < deep + self.web) {
            return best;
        }
        // (a diagonal's line in the plane: inset - deep t = 0 or inset - deep (1 - t) = 0, t the share of its panel)
        let u = (along - self.phase) / self.pitch;
        let k = u.floor();
        let slope = deep / self.pitch;
        let norm = 1.0 / (1.0 + slope * slope).sqrt();
        for i in [k - 1.0, k, k + 1.0] {
            // (a diagonal reaches a little past its panel's ends, into the chords it meets there)
            let t = u - i;
            if !(-0.15..=1.15).contains(&t) {
                continue;
            }
            let up = (i as i64).rem_euclid(2) == 0;
            let (line, turn) = if up { (inset - deep * t, -slope) } else { (inset - deep * (1.0 - t), slope) };
            let gap = line * norm;
            if gap.abs() - self.web < best.gap.abs() - best.half {
                let n = vec2f(grow.x + run.x * turn, grow.y + run.y * turn);
                let len = n.length().max(1.0e-6);
                best = Member { gap, normal: vec2f(n.x / len, n.y / len), half: self.web };
            }
        }
        if self.posts && inset > 0.0 && inset < deep {
            let gap = (u - u.round()) * self.pitch;
            if gap.abs() - self.web < best.gap.abs() - best.half {
                best = Member { gap, normal: run, half: self.web };
            }
        }
        best
    }
}

/// The share of the footprint `foot` wide round `gap` that lies inside the band |gap| < `half`: a member's edge
/// box-filtered over a texel (the footprint held to at least 10 microns).
pub fn stripe(gap: f32, half: f32, foot: f32) -> f32 {
    let f = foot.max(1.0e-5);
    let lo = (gap - 0.5 * f).max(-half);
    let hi = (gap + 0.5 * f).min(half);
    ((hi - lo) / f).clamp(0.0, 1.0)
}

/// A truss member at the crossing of a ray with its plane, seen through its thickness: its coverage of the texel's
/// footprint `foot` there (stretched as the plane turns away along the member's normal) and whether the member's face
/// along the plane (toward the eye) is what shows, else its side. `gap` and `half` are the member's (`Member`),
/// `slab` its half thickness across the plane, `kx` the ray's in-plane part along the member's normal, `dn` its part
/// through the plane (positive) and `flat` its whole in-plane part.
pub fn member_cover(gap: f32, half: f32, slab: f32, kx: f32, dn: f32, flat: f32, foot: f32) -> (f32, bool) {
    let through = kx.abs() * slab / dn;
    let c = if flat > 1.0e-6 { kx / flat } else { 0.0 };
    let stretch = (1.0 - c * c + c * c / (dn * dn)).max(0.0).sqrt();
    let cover = stripe(gap, half + through, foot * stretch);
    (cover, (gap - kx * slab / dn).abs() <= half)
}
