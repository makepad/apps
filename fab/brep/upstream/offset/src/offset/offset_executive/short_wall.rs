//! Not upstream: a short wall between a corner of the void and a corner of the material, whose
//! inset is empty (solidcraft#37004).
//!
//! Upstream: none (solidcore-native).
//!
//! **The event.** A wall P (a plane or a cylinder) stands between two walls N1 and N2, each a
//! plane or a cylinder, all three ruled along one direction, so that the section across it is
//! made of lines and circles. Inset by `d`, each moves into the material by `d` and P' runs
//! from N1' to N2'. Where one of its two corners is reentrant (the void's own corner, such as
//! that of a rectangular pocket) and the other is convex (such as where the pocket runs into a
//! round hole), the first corner carries P' on by the wall and the second takes it back, and
//! past one distance the second has overtaken the first: P' has shrunk to nothing, and N1' and
//! N2' meet each other. This is the edge event of the straight skeleton (`eliminated_strip`),
//! with one of the strip's corners reentrant.
//!
//! Trimmed all the same, P' runs backwards and N2' is cut where P' crosses it instead of where
//! N1' does. Unlike with two convex corners, the floor's outline does not cross itself then, so
//! `crossing_loops` has nothing to see, and the wall round N2 is left thinner than asked.
//!
//! **How it is decided**, in the section alone. The two corners are followed from the face's
//! own: two curves, each moving along its normals, cross at one point (two lines) or at two (a
//! circle and another curve), told apart by the sign of the turn from one normal to the other,
//! which cannot change while they stay transversal. The wall is out where the corners have
//! changed places along P'. N1' and N2' then meet on the branch they meet on at the distance
//! where the three curves pass through one point.
//!
//! **A hole that comes back out** (solidcraft#37123). With some of P' left, the hole's wall,
//! moved in, can still cross the line or circle of the side beyond P's reentrant corner twice
//! past that corner: a second piece of the hole's wall belongs to the outline there. Where the hole
//! and that side do not meet, no edge of the body leads to it, so it is not made and the offset is
//! refused. Where the side meets the hole's cylinder, if only with a piece of the hole's wall apart
//! from the one across P (a hole through two neighbouring sides, the corner between them left
//! standing), that edge leads to it.
//!
//! **Where that piece is wall already**, it is no part of the outline and leaving it out loses
//! nothing: its arc can lie past the inset of a side on the body's outside, within `d` of a flat
//! or round wall, inside a round hole grown by `d`, inside a pocket, or at a pocket's corner, or
//! in several of these together ([`covered`]). At a corner of the void between two flat sides the
//! moved sides meet in a point, so what lies between the ends of their two strips is wall up to
//! there: a kite, the `d` by `d` square where the corner is square ([`kite`]). At a rounded
//! corner the round wall's own strip lies between the two. At a corner of the material the two
//! strips overlap, and nothing is added.
//!
//! **Over which heights.** The piece stands between the caps of the hole's wall, moved: from
//! `d` above the underside of a closed plate, from the opening itself where that side is open,
//! and from `d` below its floor where the hole is blind. It is missing only as high as the side
//! beyond the corner stands, moved too: under the moved floor of a blind pocket the hole's circle
//! is whole. A wall covers it if it stands over those heights, and it goes on for `d` below its
//! own floor (or above its own ceiling), where the
//! moved floor is ([`stretches`]). Which end is up plays no part: a cap moves against its normal.
//!
//! Nor is the piece lost where a part of the arc that nothing holds ends where the hole meets another wall
//! in an edge: the offset reaches it from there. Only past a straight side of the pocket is this
//! judged; anything else stays refused.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use super::consumed::plane;
use super::eliminated_strip::neighbour;
use crate::curve::curve::{Curve, CurveKind};
use crate::error::{Result, SolidError};
use crate::kernel::Kernel;
use crate::math::{det, Point3, Vec3};
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::knots::Side;
use crate::surface::implicit::AnalyticSupport;
use crate::topology::edge;
use crate::topology::face::p2 as face2;
use crate::topology::topology_traverser::face_edges;
use crate::topology::vertex;
use crate::topology::{Brep, EdgeId, EdgeuseId, FaceId};

/// Steps of the bisection for the distance at which the wall shrinks to nothing: as many as
/// halve an interval of doubles down to its rounding.
const EVENT_STEPS: usize = 60;

type P2 = [f64; 2];

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// A wall's section: a line or a circle with its normal out of the material.
#[derive(Clone, Copy, Debug)]
enum Section {
    /// The points `x` with `n . x = c`.
    Line { n: P2, c: f64 },
    /// `out` is 1 for a boss (the material inside) and -1 for a hole.
    Circle { at: P2, r: f64, out: f64 },
}

impl Section {
    /// Whether both are the same line or circle within `tol`, the material on the same side: a
    /// line's direction within the sine `slack`.
    fn same(self, other: Self, tol: f64, slack: f64) -> bool {
        match (self, other) {
            (Self::Line { n: a, c: p }, Self::Line { n: b, c: q }) => {
                dot(a, b) > 0.0 && cross(a, b).abs() <= slack && (p - q).abs() <= tol
            }
            (
                Self::Circle { at, r, out },
                Self::Circle {
                    at: at2,
                    r: r2,
                    out: out2,
                },
            ) => {
                let apart = sub(at, at2);
                out * out2 > 0.0 && (r - r2).abs() <= tol && dot(apart, apart).sqrt() <= tol
            }
            _ => false,
        }
    }

    /// The section moved `d` into the material; `None` where a boss has shrunk to its axis.
    fn inset(self, d: f64, tol: f64) -> Option<Self> {
        match self {
            Self::Line { n, c } => Some(Self::Line { n, c: c - d }),
            Self::Circle { at, r, out } => {
                let r = r - out * d;
                (r > tol).then_some(Self::Circle { at, r, out })
            }
        }
    }

    fn normal(self, x: P2) -> P2 {
        match self {
            Self::Line { n, .. } => n,
            Self::Circle { at, r, out } => sub(x, at).map(|v| v * out / r),
        }
    }

    /// How far `x` lies past a side's line, out of the material, inside a hole's circle or
    /// outside a boss's: into the wall of a section already inset.
    fn past(self, x: P2) -> f64 {
        match self {
            Self::Line { n, c } => dot(n, x) - c,
            Self::Circle { at, r, out } => {
                let apart = sub(x, at);
                let inside = r - dot(apart, apart).sqrt();
                if out > 0.0 {
                    -inside
                } else {
                    inside
                }
            }
        }
    }

    /// Where `x` stands along it: the length along the line, a quarter turn on from its normal,
    /// or the angle round the circle.
    fn along(self, x: P2) -> f64 {
        match self {
            Self::Line { n, .. } => dot([-n[1], n[0]], x),
            Self::Circle { at, .. } => det::atan2(x[1] - at[1], x[0] - at[0]),
        }
    }

    /// The point of it at `along` ([`Self::along`]).
    fn point(self, along: f64) -> P2 {
        match self {
            Self::Line { n, c } => [c * n[0] - along * n[1], c * n[1] + along * n[0]],
            Self::Circle { at, r, .. } => {
                let (sin, cos) = det::sin_cos(along);
                [at[0] + r * cos, at[1] + r * sin]
            }
        }
    }

    /// The length `tol` as a step of [`Self::along`].
    fn step(self, tol: f64) -> f64 {
        match self {
            Self::Line { .. } => tol,
            Self::Circle { r, .. } => tol / r,
        }
    }

    /// Whether the span `[from, to]` of [`Self::along`], widened by `slack`, holds `along`: on a
    /// circle in any turn of it.
    fn spans(self, [from, to]: [f64; 2], along: f64, slack: f64) -> bool {
        match self {
            Self::Line { .. } => along >= from - slack && along <= to + slack,
            Self::Circle { .. } => {
                (along - (from - slack)).rem_euclid(2.0 * PI) <= to - from + 2.0 * slack
            }
        }
    }

    /// The span from the point `a` over `mid` to `b`, in either order; `None` where it is no
    /// longer than `tol`.
    fn span(self, a: P2, mid: P2, b: P2, tol: f64) -> Option<[f64; 2]> {
        let (from, to) = (self.along(a), self.along(b));
        let span = match self {
            Self::Line { .. } => [from.min(to), from.max(to)],
            Self::Circle { .. } => {
                let (ends, half) = (sub(a, b), sub(a, mid));
                if dot(ends, ends).sqrt() <= tol && dot(half, half).sqrt() > tol {
                    // all the way round
                    [from, from + 2.0 * PI]
                } else {
                    let sweep = (to - from).rem_euclid(2.0 * PI);
                    if (self.along(mid) - from).rem_euclid(2.0 * PI) < sweep {
                        [from, from + sweep]
                    } else {
                        [to, to + 2.0 * PI - sweep]
                    }
                }
            }
        };
        (span[1] - span[0] > self.step(tol)).then_some(span)
    }

    /// The middle of each piece the crossings with `others` cut it into; of a line, only of the
    /// pieces between two crossings, and of a circle that crosses nothing, one of its points.
    fn middles(self, others: &[Self]) -> Vec<P2> {
        let found = others
            .iter()
            .filter_map(|&o| self.crossings(o))
            .flatten()
            .filter(|x| x[0].is_finite() && x[1].is_finite());
        match self {
            Self::Line { n, c } => {
                let t = [-n[1], n[0]];
                let mut along: Vec<f64> = found.map(|x| dot(x, t)).collect();
                along.sort_by(f64::total_cmp);
                along
                    .iter()
                    .zip(along.iter().skip(1))
                    .map(|(a, b)| {
                        let s = 0.5 * (a + b);
                        [c * n[0] + s * t[0], c * n[1] + s * t[1]]
                    })
                    .collect()
            }
            Self::Circle { at, r, .. } => {
                let mut angles: Vec<f64> = found
                    .map(|x| det::atan2(x[1] - at[1], x[0] - at[0]))
                    .collect();
                angles.sort_by(f64::total_cmp);
                let Some(&first) = angles.first() else {
                    return vec![[at[0] + r, at[1]]];
                };
                let ends = angles.iter().skip(1).copied().chain([first + 2.0 * PI]);
                angles
                    .iter()
                    .zip(ends)
                    .map(|(&a, b)| {
                        let (sin, cos) = det::sin_cos(0.5 * (a + b));
                        [at[0] + r * cos, at[1] + r * sin]
                    })
                    .collect()
            }
        }
    }

    /// The points where it meets `other`, one of each turn from its normal to `other`'s (the
    /// same one twice for two lines); `None` where they do not cross.
    fn crossings(self, other: Self) -> Option<[P2; 2]> {
        Some(match (self, other) {
            (Self::Line { n: a, c: p }, Self::Line { n: b, c: q }) => {
                let det = cross(a, b);
                let x = [(p * b[1] - q * a[1]) / det, (a[0] * q - b[0] * p) / det];
                [x, x]
            }
            (Self::Line { n, c }, Self::Circle { at, r, .. })
            | (Self::Circle { at, r, .. }, Self::Line { n, c }) => {
                on_circle(at, r, n, c - dot(n, at))?
            }
            (Self::Circle { at, r, .. }, Self::Circle { at: at2, r: r2, .. }) => {
                let between = sub(at2, at);
                let apart = dot(between, between).sqrt();
                let n = between.map(|v| v / apart);
                on_circle(at, r, n, (apart + (r - r2) * (r + r2) / apart) / 2.0)?
            }
        })
    }

    /// The point where it meets `other` with the turn from its normal to `other`'s of sign
    /// `turn`; `None` where they do not cross.
    fn meet(self, other: Self, turn: f64) -> Option<P2> {
        self.crossings(other)?.into_iter().find(|&x| {
            let sine = cross(self.normal(x), other.normal(x));
            x[0].is_finite() && x[1].is_finite() && sine * turn > 0.0
        })
    }
}

/// Whether the shell loses nothing by leaving out the piece of the hole's circle (radius `r`
/// about `at`) beyond the line `n . x = c`, on the side `n . x <= c`. Each of `covers` is a
/// region of wall, the points past all its sections ([`Section::past`]); what is void in
/// `outline` already is held as well.
///
/// The arc is cut at every line and circle of the covers. A run of it that no cover holds has
/// to end at one of `leads`, where the offset builds the hole's wall from another wall. With no
/// such run, the whole piece between the arc and the line has to be held, alone or together:
/// what no cover holds would be bounded by pieces of the arc, of the line and of the covers' own
/// lines and circles, so each such piece has to lie more than `tol` inside a cover.
fn covered(
    at: P2,
    r: f64,
    n: P2,
    c: f64,
    covers: &[Vec<Section>],
    outline: Option<&Outline>,
    leads: &[P2],
    tol: f64,
) -> bool {
    let arc = Section::Circle { at, r, out: -1.0 };
    let chord = Section::Line { n, c };
    let Some([end, _]) = arc.crossings(chord) else {
        return false;
    };
    let holds = |m: P2| {
        covers
            .iter()
            .any(|cover| cover.iter().all(|s| s.past(m) > tol))
            || outline.is_some_and(|o| o.void(m, tol))
    };
    // where a wall stands the void ends, so the pieces are cut there too
    let walls = outline.map_or(&[][..], |o| o.walls.as_slice());
    let curves: Vec<Section> = [arc, chord]
        .into_iter()
        .chain(covers.iter().flatten().copied())
        .chain(
            walls
                .iter()
                .map(|w| w.section)
                .filter(|s| s.past(at).abs() < r),
        )
        .collect();

    // angles along the piece, from one of its ends on the line: it is even about `-n`
    let mid = det::atan2(-n[1], -n[0]);
    let from_mid = |x: P2| {
        let turn = det::atan2(x[1] - at[1], x[0] - at[0]) - mid;
        if turn > PI {
            turn - 2.0 * PI
        } else if turn < -PI {
            turn + 2.0 * PI
        } else {
            turn
        }
    };
    let half = from_mid(end).abs();
    let on_arc = |along: f64| {
        let (sin, cos) = det::sin_cos(mid - half + along);
        [at[0] + r * cos, at[1] + r * sin]
    };
    let led = |along: f64| {
        let x = on_arc(along);
        leads.iter().any(|&lead| {
            let apart = sub(x, lead);
            dot(apart, apart).sqrt() <= tol
        })
    };
    let mut cuts: Vec<f64> = curves
        .iter()
        .filter_map(|&s| arc.crossings(s))
        .flatten()
        .filter(|x| x[0].is_finite() && x[1].is_finite())
        .map(|x| from_mid(x) + half)
        .filter(|&along| along > 0.0 && along < 2.0 * half)
        .chain([0.0, 2.0 * half])
        .collect();
    cuts.sort_by(f64::total_cmp);

    // the run that nothing holds, from its start to as far as it has got
    let mut run: Option<[f64; 2]> = None;
    let mut open = false;
    for (&a, &b) in cuts.iter().zip(cuts.iter().skip(1)) {
        if (b - a) * r <= tol {
            continue;
        }
        if holds(on_arc(0.5 * (a + b))) {
            if run.take().is_some_and(|[from, to]| !led(from) && !led(to)) {
                return false;
            }
        } else {
            open = true;
            run = Some([run.map_or(a, |[from, _]| from), b]);
        }
    }
    if run.is_some_and(|[from, to]| !led(from) && !led(to)) {
        return false;
    }
    open || curves.iter().enumerate().all(|(i, &curve)| {
        curve.middles(&curves).into_iter().all(|m| {
            let apart = sub(m, at);
            let far = dot(apart, apart).sqrt();
            // whether this piece bounds the part, or lies inside it
            let bounds = match i {
                0 => dot(n, m) <= c + tol,
                1 => far <= r + tol,
                _ => far < r - tol && dot(n, m) < c - tol,
            };
            !bounds || holds(m)
        })
    })
}

/// The two points of the circle at the height `h` along the unit direction `n` from its centre.
fn on_circle(at: P2, r: f64, n: P2, h: f64) -> Option<[P2; 2]> {
    let half = ((r - h) * (r + h)).sqrt();
    if half.is_nan() || half <= 0.0 {
        return None;
    }
    let foot = [at[0] + h * n[0], at[1] + h * n[1]];
    Some([half, -half].map(|s| [foot[0] - s * n[1], foot[1] + s * n[0]]))
}

/// An edge of a wall on a flat cap across it: where the wall starts or ends in height.
#[derive(Clone, Copy, Debug)]
struct Rim {
    /// The part of the wall's section it runs over ([`Section::along`]).
    span: [f64; 2],
    height: f64,
    /// The height the cap is at once moved into the material.
    moved: f64,
}

/// An edge along the walls where one of them ends sideways.
#[derive(Clone, Copy, Debug)]
struct Corner {
    at: P2,
    /// The wall beyond it, as it is and moved; `None` where that is no plane or cylinder.
    beyond: Option<[Section; 2]>,
}

/// A wall of the body, all the connected faces on one plane or cylinder.
struct Standing {
    section: Section,
    rims: Vec<Rim>,
    corners: Vec<Corner>,
    /// The parts of its section over which it covers the piece ([`stretches`]).
    stretches: Vec<[f64; 2]>,
}

/// A part of a wall between two neighbouring ends of its rims, and the pairs of rims it stands
/// between there, from the lowest up: none in a gap of the wall, and `None` where the rims don't
/// pair up or two are at one height.
struct Storeys {
    part: [f64; 2],
    pairs: Option<Vec<[Rim; 2]>>,
}

/// The wall of `section` read along it: seen up the wall, its `rims` start it and end it in turn.
fn storeys(section: Section, rims: &[Rim], tol: f64) -> Vec<Storeys> {
    let step = section.step(tol);
    let round = matches!(section, Section::Circle { .. });
    let mut cuts: Vec<f64> = rims
        .iter()
        .flat_map(|rim| rim.span)
        .map(|u| if round { u.rem_euclid(2.0 * PI) } else { u })
        .collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|b, a| *b - *a <= step);
    let turn = cuts.first().filter(|_| round).map(|a| a + 2.0 * PI);
    let ends = cuts.iter().skip(1).copied().chain(turn);
    cuts.iter()
        .zip(ends)
        .filter(|&(&a, b)| b - a > step)
        .map(|(&a, b)| {
            let mid = 0.5 * (a + b);
            let mut here: Vec<Rim> = rims
                .iter()
                .copied()
                .filter(|rim| section.spans(rim.span, mid, 0.0))
                .collect();
            here.sort_by(|p, q| p.height.total_cmp(&q.height));
            let apart = here
                .iter()
                .zip(here.iter().skip(1))
                .all(|(p, q)| q.height - p.height > tol);
            let floors = here.iter().step_by(2);
            let tops = here.iter().skip(1).step_by(2);
            let pairs = (apart && floors.len() == tops.len())
                .then(|| floors.zip(tops).map(|(&low, &high)| [low, high]).collect());
            Storeys {
                part: [a, b],
                pairs,
            }
        })
        .collect()
}

/// The parts of the wall of `section` that are wall over all the heights `[from, to]`, once the
/// caps it ends at in `rims` are moved: past a floor or a ceiling it goes on as far as that
/// moves, and an edge at the underside or the top of the body is where it ends.
fn stretches(section: Section, rims: &[Rim], [from, to]: [f64; 2], tol: f64) -> Vec<[f64; 2]> {
    let step = section.step(tol);
    let mut out: Vec<[f64; 2]> = Vec::new();
    for Storeys { part, pairs } in storeys(section, rims, tol) {
        let [a, b] = part;
        if !pairs.iter().flatten().any(|[low, high]| {
            low.height.min(low.moved) <= from + tol && high.height.max(high.moved) >= to - tol
        }) {
            continue;
        }
        match out.last_mut() {
            Some(last) if a - last[1] <= step => last[1] = b,
            _ => out.push([a, b]),
        }
    }
    // the one that ends where the first starts, a turn on, is one with it
    if let (Section::Circle { .. }, [first, .., last]) = (section, out.as_slice()) {
        if first[0] + 2.0 * PI - last[1] <= step {
            let joined = [last[0], first[1] + 2.0 * PI];
            out.pop();
            if let Some(start) = out.first_mut() {
                *start = joined;
            }
        }
    }
    out
}

/// What lies within `d` of the part `[low, high]` of a flat wall, on either side of it.
fn strip(n: P2, c: f64, [low, high]: [f64; 2], d: f64) -> Vec<Section> {
    let t = [-n[1], n[0]];
    vec![
        Section::Line { n, c: c - d },
        Section::Line {
            n: n.map(|v| -v),
            c: -(c + d),
        },
        Section::Line { n: t, c: low },
        Section::Line {
            n: t.map(|v| -v),
            c: -high,
        },
    ]
}

/// What lies within `d` of the part `[from, to]` of a round wall, on either side of it, between
/// the rays from its axis through its ends. More than half a turn is given in three pieces that
/// overlap, since two rays only bound less.
fn bands(at: P2, r: f64, [from, to]: [f64; 2], d: f64, tol: f64) -> Vec<Vec<Section>> {
    let mut ring = vec![Section::Circle {
        at,
        r: r + d,
        out: -1.0,
    }];
    if r - d > tol {
        ring.push(Section::Circle {
            at,
            r: r - d,
            out: 1.0,
        });
    }
    let sweep = to - from;
    if sweep >= 2.0 * PI - tol / r {
        return vec![ring];
    }
    let parts = if sweep <= 0.9 * PI {
        vec![[from, to]]
    } else {
        [0.0, 0.25, 0.5]
            .map(|s| [from + s * sweep, from + (s + 0.5) * sweep])
            .to_vec()
    };
    parts
        .into_iter()
        .map(|[a, b]| {
            let ((sa, ca), (sb, cb)) = (det::sin_cos(a), det::sin_cos(b));
            let rays = [[-sa, ca], [sb, -cb]].map(|n| Section::Line { n, c: dot(n, at) });
            ring.iter().copied().chain(rays).collect()
        })
        .collect()
}

/// The end `q` of a flat wall on the line `n . x = c`, the unit direction `into` the wall from
/// there, and all the corners of that wall.
struct End<'a> {
    n: P2,
    c: f64,
    q: P2,
    into: P2,
    corners: &'a [Corner],
}

/// The wall beyond the strips of two flat sides at the corner of the void they share: the kite
/// between the ends of the strips and the moved sides, which meet in a point. `None` where they
/// share no such corner, or where one of the moved sides ends before it reaches that point.
fn kite(a: &End<'_>, b: &End<'_>, d: f64, tol: f64, parallel: f64) -> Option<Vec<Section>> {
    let apart = sub(a.q, b.q);
    if dot(apart, apart).sqrt() > tol
        || cross(a.n, b.n).abs() <= parallel
        || dot(a.n, b.into) <= 0.0
        || dot(b.n, a.into) <= 0.0
    {
        return None;
    }
    let [first, second] = [a, b].map(|e| Section::Line { n: e.n, c: e.c - d });
    let [tip, _] = first.crossings(second)?;
    for (end, line) in [(a, first), (b, second)] {
        for corner in end.corners {
            let away = sub(corner.at, end.q);
            if dot(away, away).sqrt() <= tol {
                continue;
            }
            let [beyond, moved] = corner.beyond?;
            let turn = cross(end.n, beyond.normal(corner.at));
            let reached = if turn.abs() <= parallel {
                // tangent there: that end moves along the normal
                corner.at
            } else {
                line.meet(moved, turn)?
            };
            let left = dot(sub(reached, tip), end.into);
            if left.is_nan() || left <= tol {
                return None;
            }
        }
    }
    let beyond = |e: &End<'_>| Section::Line {
        n: e.into.map(|v| -v),
        c: -dot(e.into, e.q),
    };
    Some(vec![first, second, beyond(a), beyond(b)])
}

/// Every wall of a body whose other faces are all flat and across the walls: its section at any
/// height is bounded by these walls alone.
struct Outline {
    walls: Vec<Standing>,
}

impl Outline {
    /// Whether `m` is void over all the heights of the piece: seen from it in some direction,
    /// the first wall stands over those heights and has its void on this side, or there is
    /// none. Nothing at any height crosses the way there.
    fn void(&self, m: P2, tol: f64) -> bool {
        (0..8).any(|i| {
            let (sin, cos) = det::sin_cos(0.3 + 0.25 * PI * f64::from(i));
            self.sees_void(m, [cos, sin], tol)
        })
    }

    /// [`Self::void`] along the unit direction `dir`; `false` where the way passes the end of a
    /// wall, or grazes a round one, so close that it isn't clear what it meets.
    fn sees_void(&self, m: P2, dir: P2, tol: f64) -> bool {
        let across = [-dir[1], dir[0]];
        let ray = Section::Line {
            n: across,
            c: dot(across, m),
        };
        // how far along the way an end is passed, and a wall met
        let mut passed = f64::INFINITY;
        let mut met: Vec<(f64, bool, bool)> = Vec::new();
        for wall in &self.walls {
            let s = wall.section;
            let step = s.step(tol);
            if let Section::Circle { at, r, .. } = s {
                if (ray.past(at).abs() - r).abs() <= tol {
                    return false;
                }
            }
            for x in wall.rims.iter().flat_map(|rim| rim.span) {
                let v = sub(s.point(x), m);
                let ahead = dot(v, dir);
                if cross(dir, v).abs() <= tol && ahead >= -tol {
                    passed = passed.min(ahead);
                }
            }
            for x in ray.crossings(s).into_iter().flatten() {
                let ahead = dot(sub(x, m), dir);
                if !ahead.is_finite() || ahead < -tol {
                    continue;
                }
                let u = s.along(x);
                if wall.rims.iter().any(|rim| s.spans(rim.span, u, step)) {
                    let stands = wall.stretches.iter().any(|&part| s.spans(part, u, 0.0));
                    met.push((ahead, dot(s.normal(x), dir) < 0.0, stands));
                }
            }
        }
        let first = met.iter().map(|w| w.0).fold(f64::INFINITY, f64::min);
        if first <= tol || (passed.is_finite() && passed <= first + tol) {
            return false;
        }
        met.retain(|w| w.0 <= first + tol);
        met.is_empty() || (met.iter().all(|w| w.1) && met.iter().any(|w| w.2))
    }
}

/// The wall's section between its two corners.
struct Wall {
    p: Section,
    beside: [Section; 2],
    /// The turns from the wall's normal to each neighbour's at their corner.
    turns: [f64; 2],
    /// Which corner is reentrant.
    reentrant: usize,
    /// The middle of the wall, and the direction there from the first corner to the second.
    middle: P2,
    along: P2,
}

impl Wall {
    /// Reads the wall between the corners `q`; `None` where the corners are not one reentrant
    /// and one convex, or one of them is no crossing beyond the sine `parallel`.
    fn new(p: Section, beside: [Section; 2], q: [P2; 2], parallel: f64) -> Option<Self> {
        let chord = sub(q[1], q[0]);
        let length = dot(chord, chord).sqrt();
        let middle = match p {
            Section::Line { .. } => [(q[0][0] + q[1][0]) / 2.0, (q[0][1] + q[1][1]) / 2.0],
            Section::Circle { at, r, .. } => {
                let m = sub([(q[0][0] + q[1][0]) / 2.0, (q[0][1] + q[1][1]) / 2.0], at);
                let far = dot(m, m).sqrt();
                [at[0] + m[0] * r / far, at[1] + m[1] * r / far]
            }
        };
        let along = chord.map(|v| v / length);
        if ![middle[0], middle[1], along[0], along[1]]
            .into_iter()
            .all(f64::is_finite)
        {
            return None;
        }
        let mut turns = [0.0; 2];
        let mut reentrant = [false; 2];
        for i in 0..2 {
            let (Some(&x), Some(side)) = (q.get(i), beside.get(i)) else {
                return None;
            };
            let (np, ns) = (p.normal(x), side.normal(x));
            let turn = cross(np, ns);
            if turn.is_nan() || turn.abs() <= parallel {
                return None;
            }
            // into the wall from this corner, along it
            let t = [-np[1], np[0]];
            let inward = if i == 0 { 1.0 } else { -1.0 };
            let sense = if dot(t, along) * inward > 0.0 {
                1.0
            } else {
                -1.0
            };
            if let (Some(slot), Some(flag)) = (turns.get_mut(i), reentrant.get_mut(i)) {
                *slot = turn;
                *flag = dot(ns, t) * sense > 0.0;
            }
        }
        (reentrant[0] != reentrant[1]).then_some(Self {
            p,
            beside,
            turns,
            reentrant: usize::from(reentrant[1]),
            middle,
            along,
        })
    }

    /// How far the second corner stands past the first along the wall inset by `d`, negative
    /// where they have changed places, and the first corner.
    fn length(&self, d: f64, tol: f64) -> Option<(f64, P2)> {
        let p = self.p.inset(d, tol)?;
        let a = p.meet(self.beside[0].inset(d, tol)?, self.turns[0])?;
        let b = p.meet(self.beside[1].inset(d, tol)?, self.turns[1])?;
        let length = match p {
            Section::Line { .. } => dot(sub(b, a), self.along),
            Section::Circle { at, r, .. } => {
                // angles from the middle of the wall, which stays on its ray
                let m = sub(self.middle, at);
                let sense = cross(m, self.along).signum();
                let angle = |x: P2| {
                    let y = sub(x, at);
                    sense * det::atan2(cross(m, y), dot(m, y))
                };
                (angle(b) - angle(a)) * r
            }
        };
        length.is_finite().then_some((length, a))
    }

    /// Whether, some of the wall left at the inset `d`, its neighbours' insets cross again past
    /// its reentrant corner: a hole whose wall comes back out beyond the pocket's next side.
    /// The hole's wall is trimmed where it meets this one, so that part of it is not made.
    fn comes_back_out(&self, d: f64, tol: f64) -> bool {
        let (Some(p), Some((length, first))) = (self.p.inset(d, tol), self.length(d, tol)) else {
            return false;
        };
        let (next, hole) = if self.reentrant == 0 {
            (self.beside[0], self.beside[1])
        } else {
            (self.beside[1], self.beside[0])
        };
        let (Some(next), Some(hole)) = (next.inset(d, tol), hole.inset(d, tol)) else {
            return false;
        };
        let corner = if self.reentrant == 0 {
            Some(first)
        } else {
            p.meet(next, self.turns[1])
        };
        let (true, Some(corner), Some(found)) = (length > 0.0, corner, next.crossings(hole)) else {
            return false;
        };
        // along the next side away from the corner: into the void side of this wall
        let (np, ns) = (p.normal(corner), next.normal(corner));
        let t = [-ns[1], ns[0]];
        let away = if dot(np, t) > 0.0 { 1.0 } else { -1.0 };
        found
            .into_iter()
            .all(|m| dot(sub(m, corner), t) * away > tol)
    }

    /// How far the hole inset by `d` reaches into the material past the line or circle of the
    /// side beyond the reentrant corner; `None` unless the other neighbour is a hole.
    fn passes(&self, d: f64, tol: f64) -> Option<f64> {
        let [first, second] = self.beside;
        let (next, hole) = if self.reentrant == 0 {
            (first, second)
        } else {
            (second, first)
        };
        let (next, Section::Circle { at, r, out }) = (next.inset(d, tol)?, hole.inset(d, tol)?)
        else {
            return None;
        };
        if out > 0.0 {
            return None;
        }
        Some(match next {
            Section::Line { n, c } => r + c - dot(n, at),
            // the material is inside a boss's circle and outside a hole's
            Section::Circle {
                at: centre,
                r: radius,
                out: side,
            } => {
                let apart = sub(at, centre);
                r + side * (radius - dot(apart, apart).sqrt())
            }
        })
    }

    /// Whether nothing of the wall is left at the inset `d` and its neighbours meet there.
    fn closes(&self, d: f64, tol: f64, parallel: f64) -> bool {
        let (Some((open, _)), Some((shut, _))) = (self.length(0.0, tol), self.length(d, tol))
        else {
            return false;
        };
        if open <= tol || shut > -tol {
            return false;
        }
        let (mut lo, mut hi) = (0.0, d);
        for _ in 0..EVENT_STEPS {
            let mid = 0.5 * (lo + hi);
            match self.length(mid, tol) {
                Some((l, _)) if l > 0.0 => lo = mid,
                Some(_) => hi = mid,
                None => return false,
            }
        }
        let Some((_, x)) = self.length(hi, tol) else {
            return false;
        };
        let at = |d| Some((self.beside[0].inset(d, tol)?, self.beside[1].inset(d, tol)?));
        let (Some((a, b)), Some((a1, b1))) = (at(hi), at(d)) else {
            return false;
        };
        let turn = cross(a.normal(x), b.normal(x));
        turn.abs() > parallel
            && a1.meet(b1, turn).is_some_and(|m| {
                let sine = cross(a1.normal(m), b1.normal(m));
                sine.abs() > parallel
            })
    }
}

/// The straight line of edge `e`: its first point, its unit direction and its length.
fn ruling(b: &Brep, e: EdgeId) -> Result<Option<(Point3, Vec3, f64)>> {
    let Some(CurveKind::Line(line)) = edge::curve(b, e)?.map(Curve::kind) else {
        return Ok(None);
    };
    let Some([(from, _), (to, _)]) = line.segment_over(&edge::interval(b, e)?) else {
        return Ok(None);
    };
    let length = from.distance(to);
    Ok((to - from).unitize().ok().map(|v| (from, v, length)))
}

/// The section of face `f` across the unit direction `v`, in the axes `x` and `y` from
/// `origin`; `None` where it is no plane or cylinder ruled along `v` within the sine `slack`.
fn section(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    [x, y, v]: [Vec3; 3],
    origin: Point3,
    slack: f64,
) -> Result<Option<Section>> {
    let flat = |w: Vec3| [w.dot(x), w.dot(y)];
    let (Some(surface), Some(fu)) = (face2::surface(b, f)?, face2::outer_faceuse(b, f)?) else {
        return Ok(None);
    };
    let sense = if b.faceuse(fu)?.orientation == OrientType::Same {
        1.0
    } else {
        -1.0
    };
    let uv = b.face(f)?.uv_domain.evaluate(0.5, 0.5);
    let at = surface.evaluate_point(k, uv)?;
    let normal = surface.evaluate_normal(k, uv, Side::Left, Side::Left)? * sense;
    Ok(match AnalyticSupport::of(surface) {
        Some(AnalyticSupport::Plane { .. }) if normal.dot(v).abs() <= slack => {
            let n = flat(normal);
            Some(Section::Line {
                n,
                c: dot(n, flat(at - origin)),
            })
        }
        Some(AnalyticSupport::Cylinder { placement, radius })
            if placement.z_axis().cross(v).length() <= slack =>
        {
            let centre = flat(placement.origin() - origin);
            let out = dot(flat(normal), sub(flat(at - origin), centre)).signum();
            Some(Section::Circle {
                at: centre,
                r: radius,
                out,
            })
        }
        _ => None,
    })
}

/// A wall with the two neighbours beyond a pair of its opposite edges, read in the section
/// across their shared direction.
struct Across {
    edges: [EdgeId; 2],
    faces: [FaceId; 2],
    wall: Wall,
    /// The section's axes `x`, `y` and the direction across it, from `origin`.
    axes: [Vec3; 3],
    origin: Point3,
    slack: f64,
}

/// Reads wall `p` between the neighbours beyond its edge uses `ua` and `ub`; `None` where the
/// three are not ruled along one direction with one reentrant and one convex corner.
fn across(
    k: &Kernel,
    b: &Brep,
    p: FaceId,
    [ua, ub]: [EdgeuseId; 2],
    parallel: f64,
) -> Result<Option<Across>> {
    let (Some((e1, f1)), Some((e2, f2))) = (neighbour(b, p, ua)?, neighbour(b, p, ub)?) else {
        return Ok(None);
    };
    let (Some((q1, v, l1)), Some((q2, v2, l2))) = (ruling(b, e1)?, ruling(b, e2)?) else {
        return Ok(None);
    };
    let tol = b.tolerance();
    // over the wall's own length the rulings drift apart by the tolerance at most
    let slack = tol / l1.max(l2);
    if !slack.is_finite() || v.cross(v2).length() > slack {
        return Ok(None);
    }
    let Ok(x) = (q2 - q1 - v * (q2 - q1).dot(v)).unitize() else {
        return Ok(None);
    };
    let axes = [x, v.cross(x), v];
    let of = |f| section(k, b, f, axes, q1, slack);
    let (Some(wall), Some(n1), Some(n2)) = (of(p)?, of(f1)?, of(f2)?) else {
        return Ok(None);
    };
    let second = [(q2 - q1).dot(axes[0]), (q2 - q1).dot(axes[1])];
    Ok(
        Wall::new(wall, [n1, n2], [[0.0, 0.0], second], parallel).map(|wall| Across {
            edges: [e1, e2],
            faces: [f1, f2],
            wall,
            axes,
            origin: q1,
            slack,
        }),
    )
}

/// The side beyond the reentrant corner of wall `p` that the hole across `p` comes back out
/// past, some of `p` left at the inset `d` (the module notes); `None` where there is none. A
/// hole that already meets that side has an edge with it, and its wall is trimmed there: an edge
/// of the piece of its wall across `p`, or of another piece on the same cylinder. Nor is there
/// one where the piece of the hole's circle past a straight side is wall already, or reached
/// from another wall the hole meets (the module notes); the faces of `unmoved` are the openings,
/// which are wall of nothing.
///
/// # Errors
///
/// Those of the topology queries and the surface evaluations.
pub(super) fn cut_open(
    k: &Kernel,
    b: &Brep,
    p: FaceId,
    uses: [EdgeuseId; 2],
    d: f64,
    parallel: f64,
    unmoved: &[FaceId],
) -> Result<Option<FaceId>> {
    let Some(Across {
        edges: [e1, e2],
        faces: [f1, f2],
        wall,
        axes,
        origin,
        slack,
    }) = across(k, b, p, uses, parallel)?
    else {
        return Ok(None);
    };
    let tol = b.tolerance();
    if !wall.comes_back_out(d, tol) || !wall.passes(d, tol).is_some_and(|past| past > tol) {
        return Ok(None);
    }
    let [first, second] = wall.beside;
    let (side, next, hole_edge, hole_face, hole) = if wall.reentrant == 0 {
        (f1, first, e2, f2, second)
    } else {
        (f2, second, e1, f1, first)
    };
    let of = |f| section(k, b, f, axes, origin, slack);
    let [_, _, v] = axes;
    for (_, _, face) in round_wall(k, b, hole_face, hole, &of, v, slack)? {
        if of(face)?.is_some_and(|s| s.same(next, tol, slack)) {
            return Ok(None);
        }
    }
    if meets_along(b, side, hole, &of, hole_edge, v, slack)? {
        return Ok(None);
    }
    // only a straight side is judged so far: past a round one the hole stays refused
    let (Some(Section::Line { n, c }), Some(Section::Circle { at, r, .. })) =
        (next.inset(d, tol), hole.inset(d, tol))
    else {
        return Ok(Some(side));
    };
    let Some((base, along, length)) = ruling(b, hole_edge)? else {
        return Ok(Some(side));
    };
    let end = along.dot(v) * length;
    let reach = [end.min(0.0), end.max(0.0)];
    let walls = Walls {
        k,
        b,
        of: &of,
        axes,
        origin,
        slack,
        unmoved,
        base,
        reach,
        d,
    };
    // Past the ends of the side, moved, the hole's circle is whole and nothing is missing there.
    let heights = match (walls.heights(hole_face, hole)?, walls.heights(side, next)?) {
        (Some([low, high]), Some([from, to])) if from.max(low) < to.min(high) - tol => {
            Some([from.max(low), to.min(high)])
        }
        (hole_heights, _) => hole_heights,
    };
    let Covers {
        mut regions,
        more,
        outline,
    } = walls.covers(hole, heights, at, r, parallel)?;
    let leads = walls.leads(hole, parallel)?;
    // By the walls' own strips first: a lead is where one of them ends, and a region that goes
    // on past it would leave the open part of the arc ending short of it.
    if covered(at, r, n, c, &regions, None, &leads, tol) {
        return Ok(None);
    }
    regions.extend(more);
    let whole = covered(at, r, n, c, &regions, outline.as_ref(), &leads, tol);
    Ok((!whole).then_some(side))
}

/// What is wall round a piece of a hole's circle once the body is inset, each region the points
/// past all its sections.
struct Covers {
    /// Past the body's outside, along its flat walls and in its round holes.
    regions: Vec<Vec<Section>>,
    /// Along its other round walls, at the walls' ends and at the pockets' corners.
    more: Vec<Vec<Section>>,
    /// What is void already, where the body's walls tell it.
    outline: Option<Outline>,
}

/// What it takes to read the walls round a piece of a hole's circle in a body inset by `d`. The
/// hole's edge beside the piece stands over the heights `reach` above `base`.
struct Walls<'a, F> {
    k: &'a Kernel,
    b: &'a Brep,
    of: &'a F,
    axes: [Vec3; 3],
    origin: Point3,
    slack: f64,
    unmoved: &'a [FaceId],
    base: Point3,
    reach: [f64; 2],
    d: f64,
}

impl<F: Fn(FaceId) -> Result<Option<Section>>> Walls<'_, F> {
    fn flat(&self, q: Point3) -> P2 {
        let [x, y, _] = self.axes;
        [(q - self.origin).dot(x), (q - self.origin).dot(y)]
    }

    /// The heights the wall `own` that face `f` is part of stands over beside the piece: between
    /// its caps, once moved, taken all along it. `None` where its other edges are not all on such
    /// caps, or don't tell its height.
    fn heights(&self, f: FaceId, own: Section) -> Result<Option<[f64; 2]>> {
        let tol = self.b.tolerance();
        let [low, high] = self.reach;
        let Some((wall, _)) = self.standing(f, own)? else {
            return Ok(None);
        };
        let Some(pairs) = storeys(own, &wall.rims, tol)
            .into_iter()
            .map(|s| s.pairs)
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(None);
        };
        let [from, to] = pairs
            .into_iter()
            .flatten()
            .filter(|[floor, top]| floor.height < high - tol && top.height > low + tol)
            .fold(
                [f64::INFINITY, f64::NEG_INFINITY],
                |[a, b], [floor, top]| [a.min(floor.moved), b.max(top.moved)],
            );
        Ok((from.is_finite() && to.is_finite()).then_some([from, to]))
    }

    /// The regions that are wall once the body is inset, of those that reach the disc of radius
    /// `r` about `at`, over the heights `heights`: what lies past a side on the body's outside
    /// or in a round hole other than `own`, grown, what is within `d` of a wall, and the kites
    /// at the pockets' corners. Without `heights` a wall has to stand, unmoved, over the whole
    /// edge beside the piece.
    fn covers(
        &self,
        own: Section,
        heights: Option<[f64; 2]>,
        at: P2,
        r: f64,
        parallel: f64,
    ) -> Result<Covers> {
        let (tol, d) = (self.b.tolerance(), self.d);
        let [_, _, v] = self.axes;
        let faces: Vec<FaceId> = self.b.faces().ids().collect();
        let mut sections = Vec::new();
        // a side is judged to be on the outside by planes and cylinders along `v` alone
        let mut prismatic = true;
        // and what is void by walls along `v` and caps across it alone
        let mut upright = true;
        for &f in &faces {
            self.k
                .check_cancelled("offset::offset_executive::short_wall")?;
            if let Some(s) = (self.of)(f)? {
                sections.push((f, s));
            } else {
                let cap = plane(self.b, f)?;
                prismatic &= cap.is_some();
                upright &= cap.is_some_and(|p| p.normal.cross(v).length() <= self.slack);
            }
        }
        let mut points = Vec::new();
        for id in self.b.vertices().ids() {
            points.push(self.flat(vertex::point(self.b, id)?));
        }
        let covers_nothing = |s: Section| {
            s.same(own, tol, self.slack)
                || sections
                    .iter()
                    .any(|&(g, t)| self.unmoved.contains(&g) && t.same(s, tol, self.slack))
        };

        let mut found = Vec::new();
        for &(_, s) in &sections {
            let Section::Line { n, c } = s else { continue };
            let outside = prismatic
                && points.iter().all(|&p| dot(n, p) <= c + tol)
                && sections.iter().all(|&(_, t)| match t {
                    Section::Line { .. } => true,
                    Section::Circle { at, r, .. } => dot(n, at) + r <= c + tol,
                });
            if outside && !covers_nothing(s) {
                found.push(vec![Section::Line { n, c: c - d }]);
            }
        }

        let mut walls = Vec::new();
        let mut seen: BTreeSet<FaceId> = BTreeSet::new();
        for &(f, s) in &sections {
            if seen.contains(&f) {
                continue;
            }
            if let Some((mut wall, faces)) = self.standing(f, s)? {
                seen.extend(faces);
                if heights.is_none() {
                    for rim in &mut wall.rims {
                        rim.moved = rim.height;
                    }
                }
                wall.stretches = stretches(s, &wall.rims, heights.unwrap_or(self.reach), tol);
                walls.push(wall);
            } else {
                upright = false;
            }
        }

        let mut more = Vec::new();
        let mut ends = Vec::new();
        for wall in &walls {
            let s = wall.section;
            if covers_nothing(s) {
                continue;
            }
            for &part in &wall.stretches {
                let [from, to] = part.map(|u| s.point(u));
                match s {
                    Section::Line { n, c } => {
                        found.push(strip(n, c, part, d));
                        let t = [-n[1], n[0]];
                        for (q, into) in [(from, t), (to, t.map(|v| -v))] {
                            ends.push(End {
                                n,
                                c,
                                q,
                                into,
                                corners: &wall.corners,
                            });
                        }
                    }
                    Section::Circle {
                        at: centre,
                        r: radius,
                        out,
                    } => {
                        more.extend(bands(centre, radius, part, d, tol));
                        // a post standing in the hole would have a vertex inside the circle
                        let empty = out < 0.0
                            && part[1] - part[0] >= 2.0 * PI - s.step(tol)
                            && points.iter().all(|&p| {
                                let apart = sub(p, centre);
                                dot(apart, apart).sqrt() >= radius - tol
                            });
                        if empty {
                            found.extend(s.inset(d, tol).map(|grown| vec![grown]));
                        }
                    }
                }
                // within `d` of its ends: the strips of two walls that go on from each other
                // there only touch, on the line between them
                for at in [from, to] {
                    more.push(vec![Section::Circle {
                        at,
                        r: d,
                        out: -1.0,
                    }]);
                }
            }
        }
        for (i, a) in ends.iter().enumerate() {
            self.k
                .check_cancelled("offset::offset_executive::short_wall")?;
            for b in ends.iter().skip(i + 1) {
                more.extend(kite(a, b, d, tol, parallel));
            }
        }
        let reaches = |cover: &Vec<Section>| cover.iter().all(|s| s.past(at) > -r);
        found.retain(reaches);
        more.retain(reaches);
        Ok(Covers {
            regions: found,
            more,
            outline: upright.then_some(Outline { walls }),
        })
    }

    /// The wall that face `f`, of section `section`, is part of, with its edges, and its faces;
    /// the stretches are left to the caller. `None` where an edge of it is neither along `v` nor
    /// on a flat cap across `v`, or lies on more than two faces.
    fn standing(&self, f: FaceId, section: Section) -> Result<Option<(Standing, Vec<FaceId>)>> {
        let (b, tol) = (self.b, self.b.tolerance());
        let [_, _, v] = self.axes;
        let mut faces = vec![f];
        let mut rims = Vec::new();
        let mut corners = Vec::new();
        let mut at = 0;
        while let Some(&face) = faces.get(at) {
            self.k
                .check_cancelled("offset::offset_executive::short_wall")?;
            at += 1;
            for e in face_edges(b, face)? {
                let on = edge::faces(b, e, None)?;
                if on.len() > 2 {
                    return Ok(None);
                }
                let Some(&other) = on.iter().find(|&&g| g != face) else {
                    continue;
                };
                if faces.contains(&other) {
                    continue;
                }
                let beyond = (self.of)(other)?;
                if beyond.is_some_and(|s| s.same(section, tol, self.slack)) {
                    faces.push(other);
                    continue;
                }
                let cap = plane(b, other)?.filter(|p| p.normal.cross(v).length() <= self.slack);
                if let Some(cap) = cap {
                    let Some([p, mid, q]) = self.three_points(e)? else {
                        return Ok(None);
                    };
                    let Some(span) = section.span(p, mid, q, tol) else {
                        continue;
                    };
                    let height = (cap.origin - self.base).dot(v);
                    let moves = if self.unmoved.contains(&other) {
                        0.0
                    } else {
                        self.d * cap.normal.dot(v).signum()
                    };
                    rims.push(Rim {
                        span,
                        height,
                        moved: height - moves,
                    });
                    continue;
                }
                match ruling(b, e)? {
                    Some((q, along, _)) if along.cross(v).length() <= self.slack => {
                        let still = self.unmoved.contains(&other);
                        corners.push(Corner {
                            at: self.flat(q),
                            beyond: beyond.and_then(|s| {
                                let moved = if still { s } else { s.inset(self.d, tol)? };
                                Some([s, moved])
                            }),
                        });
                    }
                    _ => return Ok(None),
                }
            }
        }
        let wall = Standing {
            section,
            rims,
            corners,
            stretches: Vec::new(),
        };
        Ok(Some((wall, faces)))
    }

    /// The start, the middle and the end of edge `e` in the section; `None` for an edge without
    /// a curve of its own.
    fn three_points(&self, e: EdgeId) -> Result<Option<[P2; 3]>> {
        let Some(curve) = edge::curve(self.b, e)? else {
            return Ok(None);
        };
        if matches!(curve.kind(), CurveKind::Composite(_)) {
            return Ok(None);
        }
        let over = edge::interval(self.b, e)?;
        let at = |t: f64| Ok::<P2, SolidError>(self.flat(curve.evaluate_point(self.k, t)?));
        let points = [at(over.min())?, at(over.mid())?, at(over.max())?];
        Ok(points
            .iter()
            .flatten()
            .all(|x| x.is_finite())
            .then_some(points))
    }

    /// The points where the offset of the hole `own` meets another moved wall it has an edge
    /// with, on any piece of its wall, the edges at that point reaching over `reach`.
    fn leads(&self, own: Section, parallel: f64) -> Result<Vec<P2>> {
        let (b, tol, d) = (self.b, self.b.tolerance(), self.d);
        let [_, _, v] = self.axes;
        let Some(grown) = own.inset(d, tol) else {
            return Ok(Vec::new());
        };
        let mut met: Vec<(P2, [f64; 2])> = Vec::new();
        for f in b.faces().ids() {
            self.k
                .check_cancelled("offset::offset_executive::short_wall")?;
            if !(self.of)(f)?.is_some_and(|s| s.same(own, tol, self.slack)) {
                continue;
            }
            for e in face_edges(b, f)? {
                let Some((q, along, length)) = ruling(b, e)? else {
                    continue;
                };
                if along.cross(v).length() > self.slack {
                    continue;
                }
                let on = edge::faces(b, e, None)?;
                let Some(&other) = on.iter().find(|&&g| g != f) else {
                    continue;
                };
                let Some(wall) = (self.of)(other)? else {
                    continue;
                };
                if wall.same(own, tol, self.slack) || self.unmoved.contains(&other) {
                    continue;
                }
                let x = self.flat(q);
                let turn = cross(own.normal(x), wall.normal(x));
                if turn.is_nan() || turn.abs() <= parallel {
                    continue;
                }
                let Some(m) = wall.inset(d, tol).and_then(|w| grown.meet(w, turn)) else {
                    continue;
                };
                let start = (q - self.base).dot(v);
                let end = start + along.dot(v) * length;
                met.push((m, [start.min(end), start.max(end)]));
            }
        }
        met.sort_by(|a, c| a.1[0].total_cmp(&c.1[0]));
        let [from, to] = self.reach;
        Ok(met
            .iter()
            .filter(|&&(m, _)| {
                let reached = met.iter().fold(from, |reached, &(other, [start, end])| {
                    let apart = sub(m, other);
                    if dot(apart, apart).sqrt() <= tol && start <= reached + tol {
                        reached.max(end)
                    } else {
                        reached
                    }
                });
                reached >= to - tol
            })
            .map(|&(m, _)| m)
            .collect())
    }
}

/// Whether face `f` has edges with faces of section `wall`, connected to each other or not, that
/// together reach over the whole length of edge `over` along `v`. A separate hole on the same
/// cylinder, further along `v`, does not.
fn meets_along(
    b: &Brep,
    f: FaceId,
    wall: Section,
    of: &impl Fn(FaceId) -> Result<Option<Section>>,
    over: EdgeId,
    v: Vec3,
    slack: f64,
) -> Result<bool> {
    let tol = b.tolerance();
    let Some((base, _, _)) = ruling(b, over)? else {
        return Ok(false);
    };
    // where an edge along `v` starts and ends, measured along it from `base`
    let heights = |e: EdgeId| -> Result<Option<[f64; 2]>> {
        Ok(ruling(b, e)?.map(|(from, along, length)| {
            let start = (from - base).dot(v);
            let end = start + along.dot(v) * length;
            [start.min(end), start.max(end)]
        }))
    };
    let Some([low, high]) = heights(over)? else {
        return Ok(false);
    };
    let mut met = Vec::new();
    for e in face_edges(b, f)? {
        let Some((_, other)) = beyond(b, f, e, v, slack)? else {
            continue;
        };
        if of(other)?.is_some_and(|s| s.same(wall, tol, slack)) {
            met.extend(heights(e)?);
        }
    }
    met.sort_by(|a, c| a[0].total_cmp(&c[0]));
    let reached = met.into_iter().fold(low, |reached, [from, to]| {
        if from <= reached + tol {
            reached.max(to)
        } else {
            reached
        }
    });
    Ok(reached >= high - tol)
}

/// Whether the inset by `d` of wall `p` is empty between the neighbours beyond its opposite
/// edge uses `ua` and `ub` (the module notes), `parallel` the sine of the tangency tolerance.
///
/// # Errors
///
/// Those of the topology queries and the surface evaluations.
pub(super) fn closes(
    k: &Kernel,
    b: &Brep,
    p: FaceId,
    uses: [EdgeuseId; 2],
    d: f64,
    parallel: f64,
) -> Result<bool> {
    let Some(Across {
        edges: [e1, e2],
        faces: [f1, f2],
        wall,
        axes,
        origin,
        slack,
    }) = across(k, b, p, uses, parallel)?
    else {
        return Ok(false);
    };
    let tol = b.tolerance();
    if !wall.closes(d, tol, parallel) {
        return Ok(false);
    }
    let [n1, n2] = wall.beside;
    let [_, _, v] = axes;
    let of = |f| section(k, b, f, axes, origin, slack);
    let flat = |q: Point3| [(q - origin).dot(axes[0]), (q - origin).dot(axes[1])];
    // The walls beyond the two neighbours: where one of them comes back out past the pocket's
    // other end, the outline is not made right with this wall left out either, so the offset is
    // left to the refusal it has.
    for (e, f, hole) in [(e1, f1, n1), (e2, f2, n2)] {
        if !matches!(hole, Section::Circle { .. }) {
            continue;
        }
        for (near, q, w) in round_wall(k, b, f, hole, &of, v, slack)? {
            if near == e {
                continue;
            }
            let Some(short) = of(w)? else { continue };
            for (next, r, n) in round_wall(k, b, w, short, &of, v, slack)? {
                if next == near {
                    continue;
                }
                let Some(side) = of(n)? else { continue };
                if Wall::new(short, [hole, side], [flat(q), flat(r)], parallel)
                    .is_some_and(|w| w.comes_back_out(d, tol))
                {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// The edges along `v` round the whole wall that face `f`, of section `wall`, is part of, each
/// with a point of it and the face beyond. One wall can be several faces: a round hole is cut in
/// two along its seam where the seam is on the part of it that is left.
fn round_wall(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    wall: Section,
    of: &impl Fn(FaceId) -> Result<Option<Section>>,
    v: Vec3,
    slack: f64,
) -> Result<Vec<(EdgeId, Point3, FaceId)>> {
    let tol = b.tolerance();
    let mut faces = vec![f];
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&face) = faces.get(at) {
        k.check_cancelled("offset::offset_executive::short_wall")?;
        at += 1;
        for e in face_edges(b, face)? {
            let Some((q, other)) = beyond(b, face, e, v, slack)? else {
                continue;
            };
            if faces.contains(&other) {
                continue;
            }
            if of(other)?.is_some_and(|s| s.same(wall, tol, slack)) {
                faces.push(other);
            } else {
                out.push((e, q, other));
            }
        }
    }
    Ok(out)
}

/// A point of edge `e` of face `f` and the face across it, where the edge runs along `v`
/// within the sine `slack` and lies on one other face.
fn beyond(b: &Brep, f: FaceId, e: EdgeId, v: Vec3, slack: f64) -> Result<Option<(Point3, FaceId)>> {
    let Some((q, along, _)) = ruling(b, e)? else {
        return Ok(None);
    };
    let faces = edge::faces(b, e, None)?;
    let [a, c] = faces.as_slice() else {
        return Ok(None);
    };
    let other = if *a == f { *c } else { *a };
    Ok((other != f && along.cross(v).length() <= slack).then_some((q, other)))
}

#[cfg(test)]
#[path = "short_wall_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
