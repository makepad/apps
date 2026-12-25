//! The topology events a rigid move of planar faces causes, and when, before anything is
//! built: step L2 of the local operation design (solidcore #3608, §3.2 to §3.4).
//!
//! Upstream: none (solidcore's own; the design is on solidcore #3608).
//!
//! | Rust | Literature |
//! |------|------------|
//! | `vertex_track` (tests) | a vertex of three planes as a ratio of determinants (Cramer) |
//! | `Wave` | a coefficient held exactly: Shewchuk, "Adaptive Precision Floating-Point Arithmetic and Fast Robust Geometric Predicates" (1997), through [`crate::geom::expansion`] |
//!
//! A motion is taken at a fraction `t` of itself: a turn by `t` times its angle about its axis,
//! or a move by `t` times its translation. Every quantity of a vertex of three planes is then
//! `c0 + c1 g1 + c2 g2`, with `(g1, g2) = (t, 0)` for a translation and
//! `(cos(t angle), sin(t angle))` for a turn, and the coefficients are held exactly.
//!
//! Deviations: none.

use crate::blend::fillet_section::interval::{sin_cos_certified, Ivl};
use crate::geom::expansion as ex;
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::Vec3;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::surface::plane::Plane;
use crate::surface::surface::SurfaceKind;
use crate::topology::brep::local_operation::FaceMotion;
use crate::topology::edgeuse::p1 as eu;
use crate::topology::face::p2 as face_ops;
use crate::topology::face::p4 as face4;
use crate::topology::{edge, vertex, Brep, EdgeId, FaceId, VertexId};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};

/// How a motion's fraction `t` enters a quantity: the basis `(g1, g2)` of its waves.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Basis {
    /// `(t, 0)`.
    Translation,
    /// `(cos(t angle), sin(t angle))`.
    Turn { angle: f64 },
}

/// A motion of the faces at a fraction of itself, with the parts each basis needs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Path {
    basis: Basis,
    translate: Vec3,
    origin: Vec3,
    axis: Vec3,
}

impl Path {
    /// The path of `motion`, or `None` for a turn and a move together (their vertex paths
    /// are not of the closed form here).
    pub(crate) fn of(motion: &FaceMotion) -> Option<Self> {
        let (translate, origin, axis, angle) = motion.parts();
        let basis = if angle == 0.0 {
            Basis::Translation
        } else if translate == Vec3::ZERO {
            Basis::Turn { angle }
        } else {
            return None;
        };
        Some(Self {
            basis,
            translate,
            origin,
            axis,
        })
    }
}

/// An exact value: a non-overlapping expansion of doubles ([`crate::geom::expansion`]).
type Exp = Vec<f64>;

/// The exact product of two expansions; `None` where a product leaves the range in which it
/// is exact.
fn mul(a: &[f64], b: &[f64]) -> Option<Exp> {
    let mut out = Exp::new();
    for &bi in b {
        out = ex::add(&out, &ex::scale(a, bi)?);
    }
    Some(out)
}

/// A certified enclosure of an expansion's value.
fn enclose(e: &[f64]) -> Ivl {
    e.iter().fold(Ivl::from(0.0), |sum, &c| sum + Ivl::from(c))
}

/// `c0 + c1 g1 + c2 g2`, every coefficient exact.
#[derive(Debug, Clone, Default, PartialEq)]
struct Wave([Exp; 3]);

impl Wave {
    fn constant(c: Exp) -> Self {
        Self([c, Exp::new(), Exp::new()])
    }

    fn is_constant(&self) -> bool {
        ex::is_zero(&self.0[1]) && ex::is_zero(&self.0[2])
    }

    fn add(&self, o: &Self) -> Self {
        let ([a0, a1, a2], [b0, b1, b2]) = (&self.0, &o.0);
        Self([ex::add(a0, b0), ex::add(a1, b1), ex::add(a2, b2)])
    }

    fn sub(&self, o: &Self) -> Self {
        let ([a0, a1, a2], [b0, b1, b2]) = (&self.0, &o.0);
        Self([ex::sub(a0, b0), ex::sub(a1, b1), ex::sub(a2, b2)])
    }

    /// The product, where one factor is constant: `None` otherwise (the product leaves the
    /// basis) or where an exact product leaves its range.
    fn mul(&self, o: &Self) -> Option<Self> {
        let (c, w) = if self.is_constant() {
            (&self.0[0], o)
        } else if o.is_constant() {
            (&o.0[0], self)
        } else {
            return None;
        };
        Some(Self([mul(c, &w.0[0])?, mul(c, &w.0[1])?, mul(c, &w.0[2])?]))
    }

    /// The three coefficients enclosed.
    fn coefficients(&self) -> [Ivl; 3] {
        let [c0, c1, c2] = &self.0;
        [enclose(c0), enclose(c1), enclose(c2)]
    }

    /// The value at fraction `t` of `basis`, enclosed.
    fn at(&self, basis: Basis, t: Ivl) -> Ivl {
        let [c0, c1, c2] = self.coefficients();
        match basis {
            Basis::Translation => c0 + c1 * t,
            Basis::Turn { angle } => {
                let (s, c) = sin_cos_certified(t.mul_f64(angle));
                c0 + c1 * c + c2 * s
            }
        }
    }
}

/// A vector of waves.
type WVec = [Wave; 3];

fn constant_vec(v: Vec3) -> WVec {
    [v.x, v.y, v.z].map(|c| Wave::constant(vec![c]))
}

fn dot(a: &WVec, b: &WVec) -> Option<Wave> {
    let ([a0, a1, a2], [b0, b1, b2]) = (a, b);
    Some(a0.mul(b0)?.add(&a1.mul(b1)?).add(&a2.mul(b2)?))
}

fn cross(a: &WVec, b: &WVec) -> Option<WVec> {
    let ([a0, a1, a2], [b0, b1, b2]) = (a, b);
    let c = |p: &Wave, q: &Wave, r: &Wave, s: &Wave| -> Option<Wave> {
        Some(p.mul(q)?.sub(&r.mul(s)?))
    };
    Some([c(a1, b2, a2, b1)?, c(a2, b0, a0, b2)?, c(a0, b1, a1, b0)?])
}

fn scaled(v: &WVec, s: &Wave) -> Option<WVec> {
    let [v0, v1, v2] = v;
    Some([v0.mul(s)?, v1.mul(s)?, v2.mul(s)?])
}

fn sum(a: &WVec, b: &WVec) -> WVec {
    let ([a0, a1, a2], [b0, b1, b2]) = (a, b);
    [a0.add(b0), a1.add(b1), a2.add(b2)]
}

/// A plane along a path: `normal(t) . x = offset(t)`.
#[derive(Debug, Clone)]
struct PlaneWave {
    normal: WVec,
    offset: Wave,
}

impl PlaneWave {
    /// A plane that stays.
    fn fixed(n: Vec3, q: Vec3) -> Option<Self> {
        Some(Self {
            normal: constant_vec(n),
            offset: Wave::constant(ex::dot(n, q)?),
        })
    }

    /// The plane with unit normal `n` through `q`, moved along `path`.
    fn moved(n: Vec3, q: Vec3, path: &Path) -> Option<Self> {
        match path.basis {
            Basis::Translation => Some(Self {
                normal: constant_vec(n),
                offset: Wave([ex::dot(n, q)?, ex::dot(n, path.translate)?, Exp::new()]),
            }),
            Basis::Turn { .. } => {
                // n(phi) = a (a.n) + (n - a (a.n)) cos phi + (a x n) sin phi
                let a = path.axis;
                let an = ex::dot(a, n)?;
                let [along_x, along_y, along_z] = [
                    ex::scale(&an, a.x)?,
                    ex::scale(&an, a.y)?,
                    ex::scale(&an, a.z)?,
                ];
                let [turn_x, turn_y, turn_z] = ex::cross(a, n)?;
                let normal: WVec = [
                    Wave([along_x.clone(), ex::sub(&[n.x], &along_x), turn_x]),
                    Wave([along_y.clone(), ex::sub(&[n.y], &along_y), turn_y]),
                    Wave([along_z.clone(), ex::sub(&[n.z], &along_z), turn_z]),
                ];
                // offset(phi) = n.q - n.o + n(phi).o: the plane turns about the axis through o
                let o = constant_vec(path.origin);
                let at_origin = dot(&normal, &o)?;
                let rest = ex::sub(&ex::dot(n, q)?, &ex::dot(n, path.origin)?);
                Some(Self {
                    normal,
                    offset: at_origin.add(&Wave::constant(rest)),
                })
            }
        }
    }
}

/// The point where three planes meet along a path: `numerator(t) / denominator(t)`, Cramer's
/// rule with the coefficients kept exact.
#[derive(Debug, Clone)]
pub(crate) struct PlaneTrack {
    numerator: WVec,
    denominator: Wave,
}

impl PlaneTrack {
    /// The meeting point of three plane waves; `None` where it is not of this form (two
    /// planes turning at one vertex) or an exact product leaves its range.
    fn of(planes: [&PlaneWave; 3]) -> Option<Self> {
        let [p1, p2, p3] = planes;
        let n23 = cross(&p2.normal, &p3.normal)?;
        let n31 = cross(&p3.normal, &p1.normal)?;
        let n12 = cross(&p1.normal, &p2.normal)?;
        let numerator = sum(
            &sum(&scaled(&n23, &p1.offset)?, &scaled(&n31, &p2.offset)?),
            &scaled(&n12, &p3.offset)?,
        );
        let denominator = dot(&p1.normal, &n23)?;
        Some(Self {
            numerator,
            denominator,
        })
    }

    /// The point at fraction `t`, enclosed; `None` where the denominator's enclosure holds 0.
    fn at(&self, basis: Basis, t: Ivl) -> Option<[Ivl; 3]> {
        let d = self.denominator.at(basis, t);
        if d.lo.is_nan() || d.hi.is_nan() || (d.lo <= 0.0 && 0.0 <= d.hi) {
            return None;
        }
        Some(self.numerator.clone().map(|w| w.at(basis, t) / d))
    }
}

/// The unit normal and the origin of a plane.
fn plane_parts(p: &Plane) -> (Vec3, Vec3) {
    (p.evaluate_normal(), p.position().origin())
}

/// The vertex where the moved plane `moved` meets the two planes `fixed`, as a function of the
/// fraction of `motion`, with the basis it is in; `None` for a turn and a move together, or
/// where an exact product leaves its range. The classifier builds its tracks from its own
/// plane waves; this is the same construction for one vertex.
#[cfg(test)]
fn vertex_track(
    moved: &Plane,
    fixed: [&Plane; 2],
    motion: &FaceMotion,
) -> Option<(PlaneTrack, Basis)> {
    let path = Path::of(motion)?;
    let (n, q) = plane_parts(moved);
    let m = PlaneWave::moved(n, q, &path)?;
    let [(na, qa), (nb, qb)] = fixed.map(plane_parts);
    let (a, b) = (PlaneWave::fixed(na, qa)?, PlaneWave::fixed(nb, qb)?);
    Some((PlaneTrack::of([&m, &a, &b])?, path.basis))
}

/// What a move of faces does to the topology, as far as L2 can tell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventReport {
    /// The events in `(0, 1]`, in order of their fraction of the move.
    pub events: Vec<LocalEvent>,
    /// What the classifier could not decide, each once.
    pub unclassified: Vec<Unclassified>,
}

/// One topology event and the fraction of the move at which it occurs.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalEvent {
    /// What happens.
    pub kind: EventKind,
    /// The fraction of the move, enclosed.
    pub at: Ivl,
    /// How the event was decided.
    pub decided: Decision,
}

/// The events of solidcore #3608 §3.2 that L2 reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// E1: an edge shrinks to a point (and, past it, E2: it would turn inside out).
    EdgeVanishes {
        /// The edge.
        edge: EdgeId,
    },
    /// E3: a face closes to an edge.
    FaceToEdge {
        /// The face.
        face: FaceId,
    },
    /// E4: a face closes to a point.
    FaceToPoint {
        /// The face.
        face: FaceId,
    },
    /// E7: two faces come to lie on one plane.
    Cosurface {
        /// The faces: the moved one, then the neighbour.
        faces: [FaceId; 2],
    },
}

/// How an event was decided (§3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// By exact signs.
    Exact,
    /// By a certified enclosure of a single root.
    Certified,
    /// Its enclosure still straddles the threshold: the construction treats it as an event.
    Ambiguous,
}

/// What the classifier could not decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unclassified {
    /// A face of a moved vertex is not a plane.
    NotPlanar {
        /// The face.
        face: FaceId,
    },
    /// A moved vertex where other than three faces meet: its path is not one closed form.
    VertexDegree {
        /// The vertex.
        vertex: VertexId,
        /// The number of faces there.
        degree: usize,
    },
    /// The planes at a moved vertex become parallel during the move, so it leaves for
    /// infinity.
    Degenerate {
        /// The vertex.
        vertex: VertexId,
    },
    /// An edge whose length is not of the closed form here (its line turns, or both its ends
    /// move under a turn).
    NotClosedForm {
        /// The edge.
        edge: EdgeId,
    },
    /// A turn and a move together, or a turn of more than a full turn.
    Motion,
    /// A moved vertex whose exact coefficients leave the range of doubles.
    OutOfRange {
        /// The vertex.
        vertex: VertexId,
    },
    /// A moved plane and a neighbour's plane whose exact coefficients leave the range of
    /// doubles, so whether they become one plane is not decided.
    OutOfRangeFaces {
        /// The moved face and the neighbour.
        faces: [FaceId; 2],
    },
    /// A face of other than one loop that loses edges: whether it closes is not followed.
    Loops {
        /// The face.
        face: FaceId,
    },
    /// A face whose use has no known side, so which way it faces is not known.
    Orientation {
        /// The face.
        face: FaceId,
    },
}

/// A vertex's path: where it is at each fraction of the move.
enum VertexPath {
    /// It moves along a track; `all_moved` when every face there moves, so it moves rigidly.
    Moving {
        track: Box<PlaneTrack>,
        all_moved: bool,
    },
    /// It moves, but the classifier has reported why it cannot follow it.
    Unknown,
}

/// The unit normal and origin of `f`'s plane, or `None` for a face that is not a plane.
fn face_plane(b: &Brep, f: FaceId) -> Result<Option<(Vec3, Vec3)>> {
    let Some(s) = face_ops::surface(b, f)? else {
        return Ok(None);
    };
    Ok(match s.kind() {
        SurfaceKind::Plane(p) => Some(plane_parts(p)),
        _ => None,
    })
}

/// The fractions in `(0, 1]` at which `w` changes sign, with how each was decided.
fn sign_changes(w: &Wave, basis: Basis) -> Vec<(Ivl, Decision)> {
    match basis {
        Basis::Translation => {
            let start = ex::sign(&w.0[0]);
            let end = ex::sign(&ex::add(&w.0[0], &w.0[1]));
            if start == 0 {
                Vec::new()
            } else if end == 0 {
                vec![(Ivl::from(1.0), Decision::Exact)]
            } else if end == -start {
                let t = Ivl::from(0.0) - enclose(&w.0[0]) / enclose(&w.0[1]);
                vec![(Ivl::new(t.lo.max(0.0), t.hi.min(1.0)), Decision::Exact)]
            } else {
                Vec::new()
            }
        }
        Basis::Turn { angle } => {
            if ex::sign(&ex::add(&w.0[0], &w.0[1])) == 0 {
                return Vec::new();
            }
            trig_roots(w.coefficients(), angle)
        }
    }
}

/// The half width, in the turned angle, of the first bracket that certifies a root of a turn's
/// wave. A bracket that does not certify is widened by [`BRACKET_GROWTH`], at most
/// [`BRACKET_TRIES`] times in all.
const BRACKET: f64 = 1e-13;
const BRACKET_GROWTH: f64 = 100.0;
const BRACKET_TRIES: i32 = 4;

/// The largest turn the classifier follows: one full turn. A larger one is reported as
/// [`Unclassified::Motion`] (its roots would be many, and its candidates' integer turns
/// would leave the doubles' exact integers).
const FULL_TURN: f64 = std::f64::consts::TAU;

/// The fractions `t` in `(0, 1]` at which `c0 + c1 cos(t angle) + c2 sin(t angle)` changes sign,
/// in order, for a turn of at most [`FULL_TURN`] (none for a larger one). A candidate root comes
/// from the closed form `R cos(phi - psi) = -c0`; it is [`Decision::Certified`] when the
/// certified enclosures at the ends of a bracket around it have opposite signs, the bracket
/// [`BRACKET`] wide in the angle and widened while it does not certify, and
/// [`Decision::Ambiguous`] otherwise when an end's enclosure holds zero (a touching root, or one
/// the enclosures cannot tell from zero). An ambiguous bracket is the narrowest one tried.
fn trig_roots(c: [Ivl; 3], angle: f64) -> Vec<(Ivl, Decision)> {
    let [e0, e1, e2] = c;
    let at = |t: f64| -> Ivl {
        let (s, co) = sin_cos_certified(Ivl::from(t).mul_f64(angle));
        e0 + e1 * co + e2 * s
    };
    let [c0, c1, c2] = c.map(Ivl::mid);
    let r = det::hypot(c1, c2);
    if r.is_nan() || r <= 0.0 || !angle.is_finite() || angle == 0.0 || angle.abs() > FULL_TURN {
        return Vec::new();
    }
    let ratio = -c0 / r;
    if ratio.is_nan() || ratio.abs() > 1.0 + 1e-9 {
        return Vec::new();
    }
    let psi = det::atan2(c2, c1);
    let half = det::acos(ratio.clamp(-1.0, 1.0));
    let tau = std::f64::consts::TAU;
    let step = BRACKET / angle.abs();
    let (lo_phi, hi_phi) = if angle > 0.0 {
        (0.0, angle)
    } else {
        (angle, 0.0)
    };
    let mut candidates: Vec<f64> = Vec::new();
    for base in [psi + half, psi - half] {
        // the integer turns k with base + k tau in [lo_phi, hi_phi], one either side spare;
        // |angle| <= tau and |base| <= 2 pi keep this to a handful
        let mut k = ((lo_phi - base) / tau).floor() - 1.0;
        let last = ((hi_phi - base) / tau).ceil() + 1.0;
        while k <= last {
            let t = (base + k * tau) / angle;
            if t > 0.0
                && t <= 1.0 + step
                && !candidates.iter().any(|&u| (u - t).abs() <= 2.0 * step)
            {
                candidates.push(t);
            }
            k += 1.0;
        }
    }
    candidates.sort_by(f64::total_cmp);
    let mut out = Vec::new();
    for t in candidates {
        let mut ambiguous = None;
        let mut certified = None;
        let mut width = step;
        for _ in 0..BRACKET_TRIES {
            let (lo, hi) = ((t - width).max(0.0), (t + width).min(1.0));
            let (a, b) = (at(lo), at(hi));
            if (a.hi < 0.0 && b.lo > 0.0) || (a.lo > 0.0 && b.hi < 0.0) {
                certified = Some(Ivl::new(lo, hi));
                break;
            }
            if ambiguous.is_none() && (a.lo <= 0.0 && 0.0 <= a.hi || b.lo <= 0.0 && 0.0 <= b.hi) {
                ambiguous = Some(Ivl::new(lo, hi));
            }
            width *= BRACKET_GROWTH;
        }
        if let Some(at) = certified {
            out.push((at, Decision::Certified));
        } else if let Some(at) = ambiguous {
            out.push((at, Decision::Ambiguous));
        }
    }
    out
}

/// The topology events of moving the planar faces `faces` of `b` by `motion`, without
/// building anything: each edge at a moved vertex whose length reaches zero in `(0, 1]` of
/// the move (E1), each face whose edges vanish together, so it closes to an edge or a point
/// (E3, E4), each moved plane that comes to lie on a neighbour's plane (E7), and what could
/// not be decided.
///
/// # Errors
///
/// Those of the face, edge and vertex reads; a cancellation.
pub fn classify_planar(
    k: &Kernel,
    b: &Brep,
    faces: &[FaceId],
    motion: &FaceMotion,
) -> Result<EventReport> {
    const OP: &str = "topology::brep::local_events::classify_planar";
    let mut report = EventReport::default();
    let Some(path) = Path::of(motion) else {
        report.unclassified.push(Unclassified::Motion);
        return Ok(report);
    };
    if let Basis::Turn { angle } = path.basis {
        if angle.abs() > FULL_TURN {
            report.unclassified.push(Unclassified::Motion);
            return Ok(report);
        }
    }
    let moved: BTreeSet<FaceId> = faces.iter().copied().collect();
    let mut planes: BTreeMap<FaceId, Option<PlaneWave>> = BTreeMap::new();
    let mut plane_wave = |f: FaceId, report: &mut EventReport| -> Result<Option<PlaneWave>> {
        if let Some(p) = planes.get(&f) {
            return Ok(p.clone());
        }
        let wave = match face_plane(b, f)? {
            None => {
                report
                    .unclassified
                    .push(Unclassified::NotPlanar { face: f });
                None
            }
            Some((n, q)) if moved.contains(&f) => PlaneWave::moved(n, q, &path),
            Some((n, q)) => PlaneWave::fixed(n, q),
        };
        planes.insert(f, wave.clone());
        Ok(wave)
    };

    // every vertex of a moved face, with its path
    let mut paths: BTreeMap<VertexId, VertexPath> = BTreeMap::new();
    for &f in &moved {
        for v in face4::vertices(b, f, None, false, None)? {
            if paths.contains_key(&v) {
                continue;
            }
            k.check_cancelled(OP)?;
            let around = vertex::faces(b, v)?;
            let [f1, f2, f3] = around[..] else {
                report.unclassified.push(Unclassified::VertexDegree {
                    vertex: v,
                    degree: around.len(),
                });
                paths.insert(v, VertexPath::Unknown);
                continue;
            };
            let waves = [
                plane_wave(f1, &mut report)?,
                plane_wave(f2, &mut report)?,
                plane_wave(f3, &mut report)?,
            ];
            let [Some(w1), Some(w2), Some(w3)] = waves else {
                let mut planar = true;
                for &f in &around {
                    planar &= face_plane(b, f)?.is_some();
                }
                if planar {
                    report
                        .unclassified
                        .push(Unclassified::OutOfRange { vertex: v });
                }
                paths.insert(v, VertexPath::Unknown);
                continue;
            };
            let all_moved = around.iter().all(|f| moved.contains(f));
            let track = PlaneTrack::of([&w1, &w2, &w3]);
            let Some(track) = track else {
                report
                    .unclassified
                    .push(Unclassified::OutOfRange { vertex: v });
                paths.insert(v, VertexPath::Unknown);
                continue;
            };
            if !track.denominator.is_constant()
                && !sign_changes(&track.denominator, path.basis).is_empty()
            {
                report
                    .unclassified
                    .push(Unclassified::Degenerate { vertex: v });
            }
            let path_of_v = VertexPath::Moving {
                track: Box::new(track),
                all_moved,
            };
            paths.insert(v, path_of_v);
        }
    }

    // every edge at a moved vertex; those whose length is not followed are kept apart, as a
    // face's closure cannot rest on them
    let mut edges: BTreeSet<EdgeId> = BTreeSet::new();
    let mut unmeasured: BTreeSet<EdgeId> = BTreeSet::new();
    for (&v, p) in &paths {
        if matches!(p, VertexPath::Unknown) {
            unmeasured.extend(vertex::edges(b, v, None)?);
        } else {
            edges.extend(vertex::edges(b, v, None)?);
        }
    }
    // the scaled length of each edge event, beside it: how a face's edges are proven to vanish
    // at one fraction
    let mut roots: Vec<Option<Wave>> = Vec::new();
    for e in edges {
        k.check_cancelled(OP)?;
        let ends = edge::vertices(b, e, None)?;
        let [Some(v1), Some(v2)] = ends[..] else {
            unmeasured.insert(e);
            continue;
        };
        let end = |v: VertexId| -> Result<Option<(WVec, Wave, bool)>> {
            Ok(match paths.get(&v) {
                Some(VertexPath::Moving { track, all_moved }) => Some((
                    track.numerator.clone(),
                    track.denominator.clone(),
                    *all_moved,
                )),
                Some(VertexPath::Unknown) => None,
                None => {
                    let p = vertex::point(b, v)?;
                    Some((constant_vec(p), Wave::constant(vec![1.0]), false))
                }
            })
        };
        let (Some((x1, d1, rigid1)), Some((x2, d2, rigid2))) = (end(v1)?, end(v2)?) else {
            unmeasured.insert(e);
            continue;
        };
        let sides = edge::faces(b, e, None)?;
        let [g1, g2] = sides[..] else {
            unmeasured.insert(e);
            continue;
        };
        if rigid1 && rigid2 && moved.contains(&g1) && moved.contains(&g2) {
            continue;
        }
        let (Some(p1), Some(p2)) = (plane_wave(g1, &mut report)?, plane_wave(g2, &mut report)?)
        else {
            unmeasured.insert(e);
            continue;
        };
        // the signed length along the edge's direction, times the two denominators
        let dir = cross(&p1.normal, &p2.normal);
        let length = dir
            .as_ref()
            .and_then(|dir| Some(dot(&x1, dir)?.mul(&d2)?.sub(&dot(&x2, dir)?.mul(&d1)?)));
        let (Some(dir), Some(length)) = (dir, length) else {
            report
                .unclassified
                .push(Unclassified::NotClosedForm { edge: e });
            unmeasured.insert(e);
            continue;
        };
        let found = report.events.len();
        for (at, decided) in sign_changes(&length, path.basis) {
            // a zero where an end leaves for infinity is not a length's zero: that vertex is
            // reported as degenerate
            if [&d1, &d2].iter().any(|d| {
                let v = d.at(path.basis, at);
                v.lo <= 0.0 && 0.0 <= v.hi
            }) {
                continue;
            }
            report.events.push(LocalEvent {
                kind: EventKind::EdgeVanishes { edge: e },
                at,
                decided,
            });
            roots.push(Some(length.clone()));
        }
        // a length that ends within tolerance of zero is decided as zero (§3.4): the exact
        // signs above are those of the rounded planes and points
        if report.events.len() == found {
            let tol = vertex::tolerance(b, v1)?
                .max(vertex::tolerance(b, v2)?)
                .max(k.tolerances.zone_tol_3d);
            if ends_within(&length, &dir, [&d1, &d2], path.basis, tol) {
                report.events.push(LocalEvent {
                    kind: EventKind::EdgeVanishes { edge: e },
                    at: Ivl::from(1.0),
                    decided: Decision::Ambiguous,
                });
                roots.push(None);
            }
        }
    }

    // E3 and E4: a face whose edges vanish at one fraction of the move; a face of other than
    // one loop that loses edges is named, not followed
    let mut losing = BTreeSet::new();
    for e in &report.events {
        if let EventKind::EdgeVanishes { edge } = e.kind {
            losing.extend(edge::faces(b, edge, None)?);
        }
    }
    for f in losing {
        if face4::upward_loopuses(b, f, false, None)?.len() != 1 {
            report.unclassified.push(Unclassified::Loops { face: f });
        }
    }
    let closures = face_closures(b, &report.events, &roots, path.basis, &unmeasured)?;
    report.events.extend(closures);

    // E7: a moved plane that comes to lie on a neighbour's plane, the neighbours counted
    // across a face that closes between them
    let closed: BTreeSet<FaceId> = report
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::FaceToEdge { face } | EventKind::FaceToPoint { face } => Some(face),
            _ => None,
        })
        .collect();
    for &m in &moved {
        // a moved face that is not a plane is named at its vertices already
        let (nm, qm) = match outward_plane(b, m)? {
            Facing::Plane(n, q) => (n, q),
            Facing::NotPlane => continue,
            Facing::Unknown => {
                report
                    .unclassified
                    .push(Unclassified::Orientation { face: m });
                continue;
            }
        };
        let Some(wave) = PlaneWave::moved(nm, qm, &path) else {
            continue;
        };
        // the moved face's corners at the start and at the end of the move, where it follows
        // every one of them
        let mut start = Vec::new();
        let mut end = Vec::new();
        let mut tol = k.tolerances.zone_tol_3d;
        for v in face4::vertices(b, m, None, false, None)? {
            tol = tol.max(vertex::tolerance(b, v)?);
            let p = vertex::point(b, v)?;
            start.push([p.x, p.y, p.z].map(Ivl::from));
            match paths.get(&v) {
                Some(VertexPath::Moving { track, .. }) => {
                    if let Some(at) = track.at(path.basis, Ivl::from(1.0)) {
                        end.push(at);
                    }
                }
                Some(VertexPath::Unknown) => {}
                None => end.push([p.x, p.y, p.z].map(Ivl::from)),
            }
        }
        let followed = end.len() == start.len();
        let near = neighbours(b, m)?;
        let mut candidates = near.clone();
        for &c in near.intersection(&closed) {
            candidates.extend(neighbours(b, c)?);
        }
        for g in candidates {
            if moved.contains(&g) {
                continue;
            }
            k.check_cancelled(OP)?;
            let (n, q) = match outward_plane(b, g)? {
                Facing::Plane(n, q) => (n, q),
                Facing::NotPlane => continue,
                Facing::Unknown => {
                    // a neighbour of several moved faces is named once
                    let item = Unclassified::Orientation { face: g };
                    if !report.unclassified.contains(&item) {
                        report.unclassified.push(item);
                    }
                    continue;
                }
            };
            let Some(mut found) = coplanar(&wave, n, q, path.basis) else {
                report
                    .unclassified
                    .push(Unclassified::OutOfRangeFaces { faces: [m, g] });
                continue;
            };
            // a face that ends within tolerance of the neighbour's plane, facing its way, and
            // did not start there, is one plane with it at the end (§3.4)
            if found.is_empty()
                && followed
                && on_plane(&end, n, q, tol)
                && !on_plane(&start, n, q, tol)
                && facing_same_way(&wave, n, path.basis)
            {
                found.push((Ivl::from(1.0), Decision::Ambiguous));
            }
            for (at, decided) in found {
                report.events.push(LocalEvent {
                    kind: EventKind::Cosurface { faces: [m, g] },
                    at,
                    decided,
                });
            }
        }
    }
    report.events.sort_by(|a, b| {
        a.at.lo
            .total_cmp(&b.at.lo)
            .then_with(|| event_key(&a.kind).cmp(&event_key(&b.kind)))
    });
    Ok(report)
}

/// The plane of a face as the face sees it: its outward normal and a point.
enum Facing {
    Plane(Vec3, Vec3),
    NotPlane,
    /// A plane whose face use has no known side.
    Unknown,
}

/// The outward unit normal of `f`'s plane (the surface's normal turned by the face's use) and
/// its origin.
///
/// # Errors
///
/// Those of the face and face use reads.
fn outward_plane(b: &Brep, f: FaceId) -> Result<Facing> {
    let Some((n, q)) = face_plane(b, f)? else {
        return Ok(Facing::NotPlane);
    };
    let Some(fu) = face_ops::outer_faceuse(b, f)? else {
        return Ok(Facing::Unknown);
    };
    Ok(match eu::faceuse_orientation(b, fu)? {
        OrientType::Same => Facing::Plane(n, q),
        OrientType::Opposite => Facing::Plane(-n, q),
        OrientType::Unknown => Facing::Unknown,
    })
}

/// Whether every one of `points` may lie within `tol` of the plane with normal `n` through
/// `q`.
fn on_plane(points: &[[Ivl; 3]], n: Vec3, q: Vec3, tol: f64) -> bool {
    let [nx, ny, nz] = [n.x, n.y, n.z].map(Ivl::from);
    let length = (nx * nx + ny * ny + nz * nz).sqrt();
    if length.lo <= 0.0 || length.lo.is_nan() {
        return false;
    }
    points.iter().all(|[x, y, z]| {
        let d =
            ((*x - Ivl::from(q.x)) * nx + (*y - Ivl::from(q.y)) * ny + (*z - Ivl::from(q.z)) * nz)
                / length;
        d.lo <= tol && -tol <= d.hi
    })
}

/// Whether the moved plane's normal at the end of the move points the way of `n`, certified.
fn facing_same_way(moved: &PlaneWave, n: Vec3, basis: Basis) -> bool {
    let end = Ivl::from(1.0);
    let [x, y, z] = moved.normal.clone().map(|w| w.at(basis, end));
    let along = x * Ivl::from(n.x) + y * Ivl::from(n.y) + z * Ivl::from(n.z);
    along.lo > 0.0
}

/// How two edge events stand in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Together {
    /// Their scaled lengths are exactly proportional, so their zeros are the same.
    Proven,
    /// Their enclosures overlap, and nothing proves them equal.
    Maybe,
    /// Apart.
    Apart,
}

/// Whether events `a` and `b`, with the scaled lengths whose zeros they are (where they have
/// them), are at one fraction of the move. Lengths exactly proportional have the same zeros;
/// under a translation a length is `c0 + c1 t`, so lengths that are not have different ones.
fn together(
    a: (&LocalEvent, &Option<Wave>),
    b: (&LocalEvent, &Option<Wave>),
    basis: Basis,
) -> Together {
    let (x, y) = (a.0.at, b.0.at);
    let overlap = x.lo <= y.hi && y.lo <= x.hi;
    if !overlap {
        return Together::Apart;
    }
    if let (Some(w), Some(v)) = (a.1, b.1) {
        let minor = |i: usize, j: usize| -> Option<bool> {
            let [wi, wj, vi, vj] = [w.0.get(i)?, w.0.get(j)?, v.0.get(i)?, v.0.get(j)?];
            Some(ex::is_zero(&ex::sub(&mul(wi, vj)?, &mul(wj, vi)?)))
        };
        match [minor(0, 1), minor(0, 2), minor(1, 2)] {
            [Some(true), Some(true), Some(true)] => return Together::Proven,
            [Some(_), Some(_), Some(_)] if basis == Basis::Translation => return Together::Apart,
            _ => {}
        }
    }
    Together::Maybe
}

/// The weaker of two decisions.
fn weaker(a: Decision, b: Decision) -> Decision {
    let rank = |d: Decision| match d {
        Decision::Exact => 0,
        Decision::Certified => 1,
        Decision::Ambiguous => 2,
    };
    if rank(a) >= rank(b) {
        a
    } else {
        b
    }
}

/// The faces across an edge from `f`.
fn neighbours(b: &Brep, f: FaceId) -> Result<BTreeSet<FaceId>> {
    let mut out = BTreeSet::new();
    for e in face4::edges(b, f, None, false, None)? {
        out.extend(edge::faces(b, e, None)?.into_iter().filter(|&g| g != f));
    }
    Ok(out)
}

/// The faces of one loop that close at one fraction of the move (§3.2): to a point (E4)
/// when every edge of the loop vanishes there, and to an edge (E3) when every edge but two
/// that share no vertex does, so that those two meet. A closure is decided as the weakest of
/// its edges' events when their fractions are proven equal (their scaled lengths are exactly
/// proportional), and [`Decision::Ambiguous`] when only their enclosures overlap or an edge
/// of the loop is in `unmeasured` (its length is not followed).
///
/// # Errors
///
/// Those of the face and edge reads.
fn face_closures(
    b: &Brep,
    events: &[LocalEvent],
    roots: &[Option<Wave>],
    basis: Basis,
    unmeasured: &BTreeSet<EdgeId>,
) -> Result<Vec<LocalEvent>> {
    let vanishing = |i: usize| match events.get(i).map(|e| e.kind) {
        Some(EventKind::EdgeVanishes { edge }) => Some(edge),
        _ => None,
    };
    let mut faces = BTreeSet::new();
    for i in 0..events.len() {
        if let Some(e) = vanishing(i) {
            faces.extend(edge::faces(b, e, None)?);
        }
    }
    let mut out = Vec::new();
    for f in faces {
        if face4::upward_loopuses(b, f, false, None)?.len() != 1 {
            continue;
        }
        let loop_edges: BTreeSet<EdgeId> =
            face4::edges(b, f, None, false, None)?.into_iter().collect();
        let mine: Vec<usize> = (0..events.len())
            .filter(|&i| vanishing(i).is_some_and(|e| loop_edges.contains(&e)))
            .collect();
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for &i in &mine {
            let (Some(anchor), Some(anchor_root)) = (events.get(i), roots.get(i)) else {
                continue;
            };
            if used.contains(&i) {
                continue;
            }
            let mut members = vec![i];
            let mut proven = true;
            for &j in &mine {
                let (Some(other), Some(other_root)) = (events.get(j), roots.get(j)) else {
                    continue;
                };
                if j == i {
                    continue;
                }
                match together((anchor, anchor_root), (other, other_root), basis) {
                    Together::Proven => members.push(j),
                    Together::Maybe => {
                        members.push(j);
                        proven = false;
                    }
                    Together::Apart => {}
                }
            }
            let covered: BTreeSet<EdgeId> = members.iter().filter_map(|&j| vanishing(j)).collect();
            let rest: Vec<EdgeId> = loop_edges.difference(&covered).copied().collect();
            let kind = match rest[..] {
                [] => EventKind::FaceToPoint { face: f },
                [e1, e2] => {
                    let ends1 = edge::vertices(b, e1, None)?;
                    let ends2 = edge::vertices(b, e2, None)?;
                    if ends1.iter().flatten().any(|v| ends2.contains(&Some(*v))) {
                        continue;
                    }
                    EventKind::FaceToEdge { face: f }
                }
                _ => continue,
            };
            let mut at = anchor.at;
            let mut decided = anchor.decided;
            for e in members.iter().filter_map(|&j| events.get(j)) {
                at = Ivl::new(at.lo.min(e.at.lo), at.hi.max(e.at.hi));
                decided = weaker(decided, e.decided);
            }
            // a closure that rests on an edge whose length is not followed is not decided
            if !proven || loop_edges.iter().any(|e| unmeasured.contains(e)) {
                decided = Decision::Ambiguous;
            }
            used.extend(members);
            out.push(LocalEvent { kind, at, decided });
        }
    }
    Ok(out)
}

/// The fractions at which the moved plane `moved` and the fixed plane with normal `n` through
/// `q` become one plane, normals the same way (E7): exact under a translation, where the
/// normals stay and are parallel by exact signs or never; [`Decision::Ambiguous`] under a turn,
/// where a zero of the gap between them is kept when the normals' cross product's enclosures
/// all hold zero there (two conditions at once, which one sign change cannot certify). None
/// where an exact product leaves its range.
fn coplanar(moved: &PlaneWave, n: Vec3, q: Vec3, basis: Basis) -> Option<Vec<(Ivl, Decision)>> {
    let fixed = constant_vec(n);
    let nn = Wave::constant(ex::dot(n, n)?);
    let d = Wave::constant(ex::dot(n, q)?);
    let across = cross(&moved.normal, &fixed)?;
    let along = dot(&moved.normal, &fixed)?;
    // N = s n and O = s d for one s > 0 exactly when N x n = 0, N.n > 0 and O (n.n) = d (N.n)
    let gap = moved.offset.mul(&nn)?.sub(&along.mul(&d)?);
    if gap.is_constant() {
        return Some(Vec::new());
    }
    Some(match basis {
        Basis::Translation => {
            if !across
                .iter()
                .all(|w| w.is_constant() && ex::is_zero(&w.0[0]))
                || ex::sign(&along.0[0]) <= 0
            {
                return Some(Vec::new());
            }
            sign_changes(&gap, basis)
        }
        Basis::Turn { .. } => sign_changes(&gap, basis)
            .into_iter()
            .filter(|&(at, _)| {
                across.iter().all(|w| {
                    let v = w.at(basis, at);
                    v.lo <= 0.0 && 0.0 <= v.hi
                }) && along.at(basis, at).hi > 0.0
            })
            .map(|(at, _)| (at, Decision::Ambiguous))
            .collect(),
    })
}

/// Whether the edge's true length at the end of the move, `length / (D1 D2 |dir|)`, may be
/// within `tol` of zero; never where a denominator's enclosure holds zero.
fn ends_within(length: &Wave, dir: &WVec, ds: [&Wave; 2], basis: Basis, tol: f64) -> bool {
    let end = Ivl::from(1.0);
    let [dx, dy, dz] = dir.clone().map(|w| w.at(basis, end));
    let across = (dx * dx + dy * dy + dz * dz).sqrt();
    let scale = ds[0].at(basis, end) * ds[1].at(basis, end) * across;
    if scale.lo.is_nan() || scale.hi.is_nan() || (scale.lo <= 0.0 && 0.0 <= scale.hi) {
        return false;
    }
    let true_length = length.at(basis, end) / scale;
    true_length.lo <= tol && -tol <= true_length.hi
}

/// A total order of event kinds, for a deterministic report.
fn event_key(kind: &EventKind) -> (u8, u32) {
    match *kind {
        EventKind::EdgeVanishes { edge } => (0, edge.index()),
        EventKind::FaceToEdge { face } => (1, face.index()),
        EventKind::FaceToPoint { face } => (2, face.index()),
        EventKind::Cosurface { faces } => (3, faces[0].index()),
    }
}

#[cfg(test)]
#[path = "local_events_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
