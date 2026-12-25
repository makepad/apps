//! Which face of an edge a chamfer's first size is along: the outward normals of the edge's
//! two faces at its middle, as how far each leans along a direction, for an application that
//! chooses the face (a chamfer whose first distance is along the face facing up most).
//!
//! Not upstream (solidcore's). The normals are the faces' surfaces' at the binormal points of
//! the edge's blend edge use and its radial mate at the middle of the edge's interval, signed
//! by the face's outer face use (its side facing the body's outside). Evaluated, not
//! certified: the leans are for a preference between the two faces, not a decision at a
//! tolerance.
//!
//! [`wedge_at_middle`] is the angle between those two normals, evaluated the same way.
//!
//! [`sides_kept_along_chains`] keeps that choice on one side along a tangent chain of edges, so
//! a chamfer's sizes never change sides where one of its edges runs on into the next.
//!
//! [`widest_wedge_bound`] is enclosed, not evaluated: an upper bound on the wedge between an
//! edge's faces anywhere along it, by interval enclosures of the faces' normals along their
//! trim curves, branch and bound over the edge's parameter. No recursion: the pieces are a
//! list, at most [`MAX_WEDGE_PIECES`]. [`narrowest_wedge_station`] runs the same search for
//! the least wedge and gives the parameter where it was proved, for a chamfer measured where
//! its edge's wedge is narrowest (#25530).

use crate::math::det;
use std::collections::BinaryHeap;

use crate::blend::fillet_section::certificate::{
    curve_derivs_over, nurbs_partials_over_box_about, nurbs_partials_over_box_centred, NurbsCurve,
};
use crate::blend::fillet_section::interval::{round_up, Ivl};
use crate::blend::fillet_section::series::V3;
use crate::blend::fillet_section::station::{as_b_spline, Nurbs};
use crate::curve::curve::{Curve, CurveKind};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::query::brep::evaluate_surface_normal;
use crate::query::edge_turn::turn_at;
use crate::topology::edgeuse::p1 as eu1;
use crate::topology::edgeuse::p3::{evaluate_binormal, BinormalOptions};
use crate::topology::face::p2::outer_faceuse;
use crate::topology::{edge, EdgeId, EdgeuseId, FaceId, VertexId};
use crate::{Brep, Kernel, Result, SolidError, Vec3};

const OP: &str = "blend::chamfer_side::faces_along";

fn invalid(why: &'static str) -> SolidError {
    SolidError::invalid_input(OP, why)
}

/// The face edge use `u` bounds and its outward unit normal at parameter `t` of its edge.
pub(crate) fn outward(k: &Kernel, b: &mut Brep, u: EdgeuseId, t: f64) -> Result<(FaceId, Vec3)> {
    let face = match eu1::faceuse(b, u)? {
        Some(fu) => b.faceuse(fu)?.face,
        None => None,
    }
    .ok_or_else(|| invalid("an edge use of the edge bounds no face"))?;
    let fu =
        outer_faceuse(b, face)?.ok_or_else(|| invalid("a face of the edge has no face use"))?;
    let at = evaluate_binormal(k, b, u, t, false, &BinormalOptions::default())?;
    let normal = evaluate_surface_normal(k, b.face(face)?.surface.as_ref(), at.uv)?;
    let len = normal.length();
    if !(len > 0.0 && len.is_finite()) {
        return Err(invalid("a face's normal vanishes at the edge's middle"));
    }
    let sign = if b.faceuse(fu)?.orientation == OrientType::Same {
        1.0
    } else {
        -1.0
    };
    Ok((face, normal * (sign / len)))
}

/// The two faces of `e`, the face of its blend edge use first (a chamfer's support 1) and its
/// radial mate's second, each with how far its outward unit normal at the middle of the edge
/// leans along `dir` (the normal's dot with `dir`).
///
/// # Errors
/// [`SolidError::InvalidInput`] for a direction that is not finite, an edge without a blend
/// edge use or its mate (not between two faces), or a face whose normal vanishes there; the
/// evaluators' errors.
pub fn faces_along(k: &Kernel, b: &mut Brep, e: EdgeId, dir: Vec3) -> Result<[(FaceId, f64); 2]> {
    if !(dir.x.is_finite() && dir.y.is_finite() && dir.z.is_finite()) {
        return Err(invalid("the direction is finite"));
    }
    let u0 =
        edge::blend_edgeuse(k, b, e)?.ok_or_else(|| invalid("the edge has no blend edge use"))?;
    let u1 = eu1::radial(b, u0)?.ok_or_else(|| invalid("the edge lies on one face only"))?;
    let t = b.edge(e)?.interval.evaluate(0.5);
    let (f0, n0) = outward(k, b, u0, t)?;
    let (f1, n1) = outward(k, b, u1, t)?;
    Ok([(f0, n0.dot(dir)), (f1, n1.dot(dir))])
}

/// The wedge between the two faces of `e` at the middle of its interval: the angle, in radians
/// from 0 to pi, between their outward unit normals there (the normals [`faces_along`] leans,
/// at the binormal points of the edge's blend edge use and its radial mate). Evaluated, not
/// certified, as [`faces_along`]: for telling whether edges share a wedge, not for a decision
/// at a tolerance.
///
/// # Errors
/// [`SolidError::InvalidInput`] for an edge without a blend edge use or its mate (not between
/// two faces), or a face whose normal vanishes there; the evaluators' errors.
pub fn wedge_at_middle(k: &Kernel, b: &mut Brep, e: EdgeId) -> Result<f64> {
    let t = b.edge(e)?.interval.evaluate(0.5);
    wedge_at(k, b, e, t)
}

/// [`wedge_at_middle`] at parameter `t` of the edge.
///
/// # Errors
/// As [`wedge_at_middle`].
pub(crate) fn wedge_at(k: &Kernel, b: &mut Brep, e: EdgeId, t: f64) -> Result<f64> {
    let u0 =
        edge::blend_edgeuse(k, b, e)?.ok_or_else(|| invalid("the edge has no blend edge use"))?;
    let u1 = eu1::radial(b, u0)?.ok_or_else(|| invalid("the edge lies on one face only"))?;
    let (_, n0) = outward(k, b, u0, t)?;
    let (_, n1) = outward(k, b, u1, t)?;
    Ok(det::acos(n0.dot(n1).clamp(-1.0, 1.0)))
}

/// How far (radians) one of a chamfer's edges may turn from running straight on into another at
/// a vertex they share for [`sides_kept_along_chains`] to take it as running on from it: 2
/// degrees, the angle within which SolidCraft's tangent chain runs an edge on into the next.
pub const SIDES_CHAIN_TURN: f64 = crate::math::PI / 90.0;

/// How far apart an edge's two leans must be for [`sides_kept_along_chains`] to let that edge
/// set its chain's side: far above the rounding of a unit normal, so that the face that leans
/// more is the same on every copy of the body.
pub const SIDES_LEAN_APART: f64 = 1e-9;

/// [`faces_along`] for a direction that was carried from one frame to another, whose last digits
/// are not the same in every frame: the leans along `dir` as a unit vector, and where they differ
/// by no more than [`SIDES_LEAN_APART`] both the first face's. Rounding then never says which face
/// leans more: a near tie takes the edge's first face, as an exact one does.
///
/// # Errors
/// As [`faces_along`]; [`SolidError::InvalidInput`] for a direction with no length.
pub fn faces_along_steady(
    k: &Kernel,
    b: &mut Brep,
    e: EdgeId,
    dir: Vec3,
) -> Result<[(FaceId, f64); 2]> {
    // By its largest component first, so that no square overflows or vanishes.
    let largest = dir.x.abs().max(dir.y.abs()).max(dir.z.abs());
    if !(largest > 0.0 && largest.is_finite()) {
        return Err(invalid("the direction is finite and has a length"));
    }
    let scaled = Vec3::new(dir.x / largest, dir.y / largest, dir.z / largest);
    let [(f0, l0), (f1, l1)] = faces_along(k, b, e, scaled * (1.0 / scaled.length()))?;
    let apart = (l1 - l0).abs() > SIDES_LEAN_APART;
    Ok([(f0, l0), (f1, if apart { l1 } else { l0 })])
}

/// The face of each of `edges` a two-sided chamfer's first size is along, `leans` each edge's
/// two faces with how far each leans along the chooser's direction ([`faces_along`]), kept on
/// one side along every tangent chain the edges make.
///
/// Each edge on its own takes the face that leans more (the first where both lean alike). But
/// where an edge runs on into another (they share a vertex, one turns less than
/// [`SIDES_CHAIN_TURN`] from running straight on into the other there) and they share a face,
/// their chamfers are one chamfer, and its sizes cannot change sides at that vertex: the two
/// bevels would not meet there at any size. So along such a chain the side is set once, by its
/// first edge in `edges` whose leans differ by more than [`SIDES_LEAN_APART`] (its first edge
/// where none does), and carried on from edge to edge: an edge whose faces include the face the
/// previous one takes its first size on takes it on that face too, and one whose faces include
/// the face the previous one takes its second size on takes its first on its other face. A notch
/// cut through a rounded rim: its edge in the top face, on the round and down the side all share
/// the notch's wall, which keeps the second size all along, though on the side both faces are
/// vertical and lean alike (#24995).
///
/// # Errors
/// [`SolidError::InvalidInput`] for `leans` not one per edge; the topology's and the edge
/// directions' errors ([`crate::query::edge_turn::turn_at`]).
pub fn sides_kept_along_chains(
    k: &Kernel,
    b: &Brep,
    edges: &[EdgeId],
    leans: &[[(FaceId, f64); 2]],
) -> Result<Vec<FaceId>> {
    sides_kept_along_chains_tied(k, b, edges, leans).map(|(first, _)| first)
}

/// [`sides_kept_along_chains`], with whether each edge's face was set by a tie: no edge whose
/// leans differ by more than [`SIDES_LEAN_APART`] set it, through its tangent chain, so the
/// faces' order did (kept across the faces tied edges share, #25844).
///
/// # Errors
/// As [`sides_kept_along_chains`].
pub fn sides_kept_along_chains_tied(
    k: &Kernel,
    b: &Brep,
    edges: &[EdgeId],
    leans: &[[(FaceId, f64); 2]],
) -> Result<(Vec<FaceId>, Vec<bool>)> {
    if edges.len() != leans.len() {
        return Err(invalid("one pair of leaning faces per edge"));
    }
    let mut first: Vec<FaceId> = leans
        .iter()
        .map(|&[(f0, l0), (f1, l1)]| if l1 > l0 { f1 } else { f0 })
        .collect();
    let mut ends: Vec<[Option<VertexId>; 2]> = Vec::new();
    for &e in edges {
        ends.push([edge::start_vertex(b, e)?, edge::end_vertex(b, e)?]);
    }
    let apart = |i: &usize| {
        leans
            .get(*i)
            .is_some_and(|&[(_, l0), (_, l1)]| (l1 - l0).abs() > SIDES_LEAN_APART)
    };
    let roots = (0..edges.len())
        .filter(apart)
        .chain((0..edges.len()).filter(|i| !apart(i)));
    let mut set = vec![false; edges.len()];
    let mut from_apart = vec![false; edges.len()];
    for root in roots {
        match set.get_mut(root) {
            Some(s) if !*s => *s = true,
            _ => continue,
        }
        let rooted_apart = apart(&root);
        if let Some(slot) = from_apart.get_mut(root) {
            *slot = rooted_apart;
        }
        let mut queue = vec![root];
        let mut next = 0;
        while let Some(&i) = queue.get(next) {
            next += 1;
            let (Some(&e), Some(&[(f0, _), (f1, _)]), Some(&fi), Some(at)) =
                (edges.get(i), leans.get(i), first.get(i), ends.get(i))
            else {
                continue;
            };
            let second = if fi == f0 { f1 } else { f0 };
            for (j, (&g, other)) in edges.iter().zip(&ends).enumerate() {
                if j == i || set.get(j) != Some(&false) {
                    continue;
                }
                let Some(&[(g0, _), (g1, _)]) = leans.get(j) else {
                    continue;
                };
                let side = if g0 == fi || g1 == fi {
                    fi
                } else if g0 == second {
                    g1
                } else if g1 == second {
                    g0
                } else {
                    continue;
                };
                if !runs_on(k, b, e, g, at, other)? {
                    continue;
                }
                if let (Some(f), Some(s), Some(a)) =
                    (first.get_mut(j), set.get_mut(j), from_apart.get_mut(j))
                {
                    *f = side;
                    *s = true;
                    *a = rooted_apart;
                }
                queue.push(j);
            }
        }
    }
    // (#25844) Tied-lean edges not already placed by a leaning tangent chain keep a consistent
    // side across any face they share (for instance, the two vertical edges on either side of
    // an extruded lobe or box face, whose edgeuses otherwise orient the shared face oppositely).
    let mut tied_set = vec![false; edges.len()];
    for root in 0..edges.len() {
        if apart(&root) || from_apart.get(root) == Some(&true) || tied_set.get(root) != Some(&false)
        {
            continue;
        }
        if let Some(s) = tied_set.get_mut(root) {
            *s = true;
        }
        let mut queue = vec![root];
        let mut next = 0;
        while let Some(&i) = queue.get(next) {
            next += 1;
            let (Some(&[(f0, _), (f1, _)]), Some(&fi)) = (leans.get(i), first.get(i)) else {
                continue;
            };
            let second = if fi == f0 { f1 } else { f0 };
            for j in 0..edges.len() {
                if j == i
                    || apart(&j)
                    || from_apart.get(j) == Some(&true)
                    || tied_set.get(j) != Some(&false)
                {
                    continue;
                }
                let Some(&[(g0, _), (g1, _)]) = leans.get(j) else {
                    continue;
                };
                let side = if g0 == fi || g1 == fi {
                    fi
                } else if g0 == second {
                    g1
                } else if g1 == second {
                    g0
                } else {
                    continue;
                };
                if let (Some(f), Some(s)) = (first.get_mut(j), tied_set.get_mut(j)) {
                    *f = side;
                    *s = true;
                }
                queue.push(j);
            }
        }
    }
    let tied = from_apart.iter().map(|a| !a).collect();
    Ok((first, tied))
}

/// Whether edge `g` (ends `other`) runs on from edge `e` (ends `at`) at a vertex they share,
/// turning less than [`SIDES_CHAIN_TURN`] from straight on there.
fn runs_on(
    k: &Kernel,
    b: &Brep,
    e: EdgeId,
    g: EdgeId,
    at: &[Option<VertexId>; 2],
    other: &[Option<VertexId>; 2],
) -> Result<bool> {
    for &v in at.iter().flatten() {
        if other.contains(&Some(v)) && turn_at(k, b, e, g, v)?.is_some_and(|t| t < SIDES_CHAIN_TURN)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// An upper bound on the widest wedge along an edge ([`widest_wedge_bound`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WedgeBound {
    /// The bound, radians.
    pub wedge: f64,
    /// The pieces of the edge's parameter enclosed when the bound was taken.
    pub pieces: usize,
}

/// The most pieces [`widest_wedge_bound`] splits an edge into. A piece's enclosure narrows in
/// proportion to its length, so a bound that has not met its gap by then is taken as it is:
/// still proved, only less tight.
pub const MAX_WEDGE_PIECES: usize = 1 << 12;

/// The B-spline a trim curve is (a line, a conic and the like are B-splines with a kind);
/// `None` for one that is not.
fn trim_b_spline(c: &Curve) -> Option<&BSplineCurve> {
    match c.kind() {
        CurveKind::BSpline(b) => Some(b),
        CurveKind::Line(l) => Some(l.base()),
        CurveKind::Ellipse(e) => Some(e.base()),
        CurveKind::Hyperbola(h) => Some(h.base()),
        CurveKind::Parabola(p) => Some(p.base()),
        CurveKind::Hermite(_)
        | CurveKind::Projected(_)
        | CurveKind::Iso(_)
        | CurveKind::Offset(_)
        | CurveKind::Conic(_)
        | CurveKind::CrvInVolume(_)
        | CurveKind::CrvOnSurf(_)
        | CurveKind::TangentField(_)
        | CurveKind::Composite(_) => None,
    }
}

/// A piece `[a, z]` of an edge's parameter with the upper end `hi` of its normals' cosine,
/// ordered by `hi` (then by `a`) so the piece to halve next is the greatest.
#[derive(Debug, Clone, Copy)]
struct Piece {
    hi: f64,
    a: f64,
    z: f64,
}

impl PartialEq for Piece {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for Piece {}

impl PartialOrd for Piece {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Piece {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.hi
            .total_cmp(&other.hi)
            .then(other.a.total_cmp(&self.a))
    }
}

/// One face of an edge as [`widest_wedge_bound`] encloses it: its trim curve, its surface's
/// net, the range its uv is clamped to, the centre of the sphere its surface is (if it is
/// one) and the sign that turns its normal outward.
struct Side {
    trim: NurbsCurve,
    net: Nurbs,
    u: Ivl,
    v: Ivl,
    centre: Option<Vec3>,
    sign: f64,
}

fn cross(a: V3<Ivl>, b: V3<Ivl>) -> V3<Ivl> {
    V3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    }
}

fn dot(a: V3<Ivl>, b: V3<Ivl>) -> Ivl {
    a.x * b.x + a.y * b.y + a.z * b.z
}

/// `x` clamped to `[r.lo, r.hi]`, end by end: holds the clamp of every number in `x`.
fn clamped(x: Ivl, r: Ivl) -> Ivl {
    let c = |t: f64| t.max(r.lo).min(r.hi);
    Ivl::new(c(x.lo), c(x.hi))
}

impl Side {
    /// A normal of the face over the trim curve's points for every parameter in `t`,
    /// enclosed: `S - c` on a sphere of centre `c`, else `S_u x S_v`. A sphere's net is its
    /// definition exactly (a quadric's rational form), so `S - c` is its normal at every
    /// point, of length its radius; `S_u x S_v` vanishes at its poles, where a piece's
    /// cosine would be the whole line however far it is halved.
    fn normal_over(&self, t: Ivl) -> Result<V3<Ivl>> {
        let at = curve_derivs_over(&self.trim, t, 0, None)?;
        let p = at
            .first()
            .copied()
            .ok_or_else(|| invalid("a trim curve has no point"))?;
        let (u, v) = (clamped(p.x, self.u), clamped(p.y, self.v));
        let n = if let Some(c) = self.centre {
            // `S - c` taken about `c` before the rational quotient avoids coordinate
            // amplification on a sphere far from the origin.
            let partials = nurbs_partials_over_box_about(
                &self.net,
                u.lo,
                u.hi,
                v.lo,
                v.hi,
                0,
                0,
                [c.x, c.y, c.z],
            )?;
            partials.at(0, 0)
        } else {
            // Centre each rational piece about its own middle before the quotient so
            // `S_u` and `S_v` stay narrow far from the origin (#29954).
            let partials =
                nurbs_partials_over_box_centred(&self.net, u.lo, u.hi, v.lo, v.hi, 1, 0)?;
            cross(partials.at(1, 0), partials.at(0, 1))
        };
        let s = Ivl::from(self.sign);
        Ok(V3 {
            x: n.x * s,
            y: n.y * s,
            z: n.z * s,
        })
    }
}

/// The face of edge use `u` as [`widest_wedge_bound`] encloses it, its sign read against the
/// outward normal at parameter `t` of the edge.
fn side(k: &Kernel, b: &mut Brep, u: EdgeuseId, t: f64) -> Result<Side> {
    let (face, outward_n) = outward(k, b, u, t)?;
    let trim = eu1::uv_trim_curve(b, u)?
        .0
        .and_then(trim_b_spline)
        .ok_or_else(|| invalid("an edge use's trim curve is no B-spline"))?;
    let trim = NurbsCurve::of(trim)?;
    let rec = b.face(face)?;
    let surface = rec
        .surface
        .as_ref()
        .ok_or_else(|| invalid("a face of the edge has no surface"))?;
    // an offset surface's normal is its base's at the same (u, v) (an offset is built only
    // where it does not fold, so the direction is kept up to the sign the probe below reads):
    // its base's net encloses it
    let mut surface = surface;
    for _ in 0..=crate::surface::offset_surface::MAX_SURFACE_NESTING {
        match surface.kind() {
            crate::surface::surface::SurfaceKind::OffsetSurface(o) => surface = o.base_surface(),
            _ => break,
        }
    }
    let centre = match surface.kind() {
        crate::surface::surface::SurfaceKind::Sphere(s) => Some(s.base().position().origin()),
        _ => None,
    };
    let net = as_b_spline(k, surface)?.ok_or_else(|| invalid("a face of the edge has no net"))?;
    let net = Nurbs::of(&net)?;
    let domain = rec.uv_domain;
    let first = |knots: &[f64], deg: usize| knots.get(deg).copied().unwrap_or(f64::NAN);
    let last = |knots: &[f64], deg: usize| {
        knots
            .len()
            .checked_sub(deg + 1)
            .and_then(|i| knots.get(i))
            .copied()
            .unwrap_or(f64::NAN)
    };
    let u = Ivl::new(
        domain.min().x.max(first(&net.u, net.p)),
        domain.max().x.min(last(&net.u, net.p)),
    );
    let v = Ivl::new(
        domain.min().y.max(first(&net.v, net.q)),
        domain.max().y.min(last(&net.v, net.q)),
    );
    let mut probe = Side {
        trim,
        net,
        u,
        v,
        centre,
        sign: 1.0,
    };
    let n = probe.normal_over(Ivl::from(t))?;
    let lean = dot(n, V3::from_vec3(outward_n));
    probe.sign = if lean.lo > 0.0 {
        1.0
    } else if lean.hi < 0.0 {
        -1.0
    } else {
        return Err(invalid("a face's normal cannot be told from its net's"));
    };
    Ok(probe)
}

/// The squares of the numbers in `x`, enclosed: never below 0. `x * x` takes its two factors
/// as independent numbers, so where `x` holds 0 its lower end is the negative `x.lo x.hi`.
fn squared(x: Ivl) -> Ivl {
    let (least, most) = (x.mig(), x.mag());
    Ivl::checked(least * least, most * most)
}

/// The squared length of `a`, enclosed: the sum of its components' [`squared`].
fn length_squared(a: V3<Ivl>) -> Ivl {
    squared(a.x) + squared(a.y) + squared(a.z)
}

/// The cosine of the angle between the faces' outward normals, enclosed for every parameter
/// in `t`; the whole line where a normal's enclosure holds 0. The lengths are enclosed by
/// [`length_squared`]: `dot(n, n)` would let a component's enclosure that holds 0 (one wide
/// across a knot of the face's net) pull the length's lower end to 0 or below, and the cosine
/// to the whole line, though the normal is nowhere near 0 (#19691).
fn normals_cos_over(sides: &[Side; 2], t: Ivl) -> Result<Ivl> {
    let [a, b] = sides;
    let (na, nb) = (a.normal_over(t)?, b.normal_over(t)?);
    Ok(dot(na, nb) / (length_squared(na).sqrt() * length_squared(nb).sqrt()))
}

/// An upper bound on the wedge between the faces of edge `e` anywhere along it (radians, the
/// angle between the directions into the faces, as [`faces_along`]'s binormals give it), with
/// the enclosure of its cosine's least value within `gap` of its upper end where
/// [`MAX_WEDGE_PIECES`] allows.
///
/// The wedge is `pi` less the angle between the outward normals, so its widest is where their
/// cosine `c` is largest. Each piece of the edge's parameter encloses `c` by the faces' normals
/// `S_u x S_v` over the uv their trim curves reach there (interval and Bernstein enclosures,
/// `blend::fillet_section::certificate`); the piece with the highest upper end is halved until
/// that end is within `gap` of the largest `c` enclosed at a single parameter. The bound is that
/// upper end, so it holds wherever along the edge the widest wedge lies.
///
/// # Errors
/// [`SolidError::InvalidInput`] for an edge without a blend edge use or its mate, a trim curve
/// that is no B-spline, a face with no net or one whose normal's side cannot be told; those of
/// the enclosures.
pub fn widest_wedge_bound(k: &Kernel, b: &mut Brep, e: EdgeId, gap: f64) -> Result<WedgeBound> {
    let (sides, t0, t1, t_mid) = edge_sides(k, b, e)?;
    let (top, _, pieces) = cosine_search(&sides, (t0, t1), &[t_mid], 1.0, gap, MAX_WEDGE_PIECES)?;
    // the wedge is pi less the normals' angle: acos(-c), rounded up; a cosine enclosed at 1 or
    // above (or not at all) is clamped to -1, a wedge of pi
    Ok(WedgeBound {
        wedge: round_up(det::acos((-top).max(-1.0))).min(crate::math::PI),
        pieces,
    })
}

/// How many even points of each piece of an edge [`widest_wedge_at_points`] reads, the piece's
/// ends included.
const WEDGE_POINTS: usize = 17;

/// The widest wedge between the faces of edge `e` (radians, as [`widest_wedge_bound`] measures
/// it) among `WEDGE_POINTS` even points of each piece of the edge between the knots of its trim
/// curves, both ends of each piece included. Read at points, not enclosed: a wedge wider between
/// two of them is not seen. For an edge [`widest_wedge_bound`] cannot bound, where a reading is
/// better than none. A point where a face has no normal (a pole) is passed over.
///
/// # Errors
/// [`SolidError::InvalidInput`] for an edge without a blend edge use or its mate, or one that
/// can be read at none of the points; a cancellation.
pub fn widest_wedge_at_points(k: &Kernel, b: &mut Brep, e: EdgeId) -> Result<f64> {
    let u0 =
        edge::blend_edgeuse(k, b, e)?.ok_or_else(|| invalid("the edge has no blend edge use"))?;
    let u1 = eu1::radial(b, u0)?.ok_or_else(|| invalid("the edge lies on one face only"))?;
    let interval = b.edge(e)?.interval;
    let (t0, t1) = (interval.evaluate(0.0), interval.evaluate(1.0));
    let (t0, t1) = (t0.min(t1), t0.max(t1));
    let mut breaks = vec![t0, t1];
    for u in [u0, u1] {
        let trim = eu1::uv_trim_curve(b, u)?.0.and_then(trim_b_spline);
        if let Some(net) = trim.and_then(|c| c.nurb.as_ref()) {
            breaks.extend(net.knots().iter().copied().filter(|&t| t0 < t && t < t1));
        }
    }
    breaks.sort_by(f64::total_cmp);
    breaks.dedup();
    let mut widest: Option<f64> = None;
    for piece in breaks.windows(2) {
        let &[a, z] = piece else {
            continue;
        };
        k.check_cancelled(OP)?;
        for i in 0..WEDGE_POINTS {
            let f = i as f64 / (WEDGE_POINTS - 1) as f64;
            // the normals' angle is the supplement of the wedge
            match wedge_at(k, b, e, (a + (z - a) * f).min(z)) {
                Ok(normals) => {
                    let w = crate::math::PI - normals;
                    widest = Some(widest.map_or(w, |x| x.max(w)));
                }
                Err(e) if e.is_cancelled() => return Err(e),
                Err(_) => {}
            }
        }
    }
    widest.ok_or_else(|| invalid("the edge's wedge can be read at none of its points"))
}

/// The parameter of edge `e` at which its faces' wedge is narrowest, to within `gap` of the
/// least cosine of their outward normals along it where [`NARROWEST_PIECES`] allows: the
/// station at which the least cosine was proved at a single parameter (the edge's middle and
/// its ends among those tried). The search is [`widest_wedge_bound`]'s on the cosine's
/// negative. A station, not a bound: where a piece's enclosure is the whole line (a normal
/// that vanishes, a cone's apex) or the pieces run out, the station is still one the faces
/// have, so the wedge measured there is one the edge has. Where the search meets its gap, the
/// wedge there does not depend on where the edge's vertices lie, which a closed face's seam
/// places (#25530); where the pieces run out, only as far as the pieces do.
///
/// # Errors
/// As [`widest_wedge_bound`].
pub fn narrowest_wedge_station(k: &Kernel, b: &mut Brep, e: EdgeId, gap: f64) -> Result<f64> {
    let (sides, t0, t1, t_mid) = edge_sides(k, b, e)?;
    let (_, at, _) = cosine_search(
        &sides,
        (t0, t1),
        &[t_mid, t0, t1],
        -1.0,
        gap,
        NARROWEST_PIECES,
    )?;
    Ok(at)
}

/// The parameter of edge `e` at which its faces' wedge is widest: [`narrowest_wedge_station`]'s
/// search for the largest cosine. A station, not [`widest_wedge_bound`]'s bound, so the wedge
/// measured there is one the edge has.
///
/// # Errors
/// As [`widest_wedge_bound`].
pub fn widest_wedge_station(k: &Kernel, b: &mut Brep, e: EdgeId, gap: f64) -> Result<f64> {
    let (sides, t0, t1, t_mid) = edge_sides(k, b, e)?;
    let (_, at, _) = cosine_search(
        &sides,
        (t0, t1),
        &[t_mid, t0, t1],
        1.0,
        gap,
        NARROWEST_PIECES,
    )?;
    Ok(at)
}

/// The most pieces [`narrowest_wedge_station`] splits an edge into: fewer than a bound's, as
/// a station only measures the wedge, which is flat in the parameter at its least, and a
/// constant wedge on faces whose enclosures are loose (a rim on a tilted cylinder) would
/// otherwise halve to [`MAX_WEDGE_PIECES`] on every edge chamfered.
pub const NARROWEST_PIECES: usize = 1 << 8;

/// The two faces of `e` as [`widest_wedge_bound`] encloses them, and the ends and the middle
/// of its parameter interval.
fn edge_sides(k: &Kernel, b: &mut Brep, e: EdgeId) -> Result<([Side; 2], f64, f64, f64)> {
    let u0 =
        edge::blend_edgeuse(k, b, e)?.ok_or_else(|| invalid("the edge has no blend edge use"))?;
    let u1 = eu1::radial(b, u0)?.ok_or_else(|| invalid("the edge lies on one face only"))?;
    let interval = b.edge(e)?.interval;
    let t_mid = interval.evaluate(0.5);
    let sides = [side(k, b, u0, t_mid)?, side(k, b, u1, t_mid)?];
    let (t0, t1) = (interval.evaluate(0.0), interval.evaluate(1.0));
    Ok((sides, t0.min(t1), t0.max(t1), t_mid))
}

/// The branch and bound of [`widest_wedge_bound`] on `sign` times the normals' cosine over
/// `[t0, t1]`: the upper end of its enclosure, within `gap` of the largest value proved at a
/// single parameter where `max_pieces` allows; that parameter (the first of `seeds`
/// at the start, which are tried first); and the pieces enclosed.
fn cosine_search(
    sides: &[Side; 2],
    (t0, t1): (f64, f64),
    seeds: &[f64],
    sign: f64,
    gap: f64,
    max_pieces: usize,
) -> Result<(f64, f64, usize)> {
    let over = |t: Ivl| -> Result<Ivl> {
        let c = normals_cos_over(sides, t)?;
        Ok(if sign < 0.0 {
            Ivl::new(-c.hi, -c.lo)
        } else {
            c
        })
    };
    // the largest value proved at one parameter: a lower bound on the largest of all
    let mut least = f64::NEG_INFINITY;
    let mut at = seeds.first().copied().unwrap_or(t0);
    for &t in seeds {
        let lo = over(Ivl::from(t))?.lo;
        if lo > least {
            (least, at) = (lo, t);
        }
    }
    let mut pieces = BinaryHeap::new();
    pieces.push(Piece {
        hi: over(Ivl::new(t0, t1))?.hi,
        a: t0,
        z: t1,
    });
    while pieces.len() <= max_pieces {
        let Some(piece) = pieces.pop() else {
            break;
        };
        let Piece { hi, a, z } = piece;
        let m = 0.5 * (a + z);
        // halved while it is past the gap and its middle splits it
        let splits = hi - least > gap && a < m && m < z;
        if !splits {
            pieces.push(piece);
            break;
        }
        let lo = over(Ivl::from(m))?.lo;
        if lo > least {
            (least, at) = (lo, m);
        }
        for (a, z) in [(a, m), (m, z)] {
            let hi = over(Ivl::new(a, z))?.hi;
            pieces.push(Piece { hi, a, z });
        }
    }
    let top = pieces.iter().fold(f64::NEG_INFINITY, |t, p| t.max(p.hi));
    Ok((top, at, pieces.len()))
}

#[cfg(test)]
#[path = "chamfer_side_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
