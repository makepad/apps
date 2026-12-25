//! Surfaces through curve networks, each one face: the Gordon surface of u-curves crossed by
//! v-curves ([`gordon`]), as the kernel builds and certifies it (`solidcore::nurbs::gordon`),
//! and the boundary surface through curves in one or two directions ([`boundary_surface`]), the
//! kernel's curve-network surface (`solidcore::nurbs::network`). The curves are the record's
//! ([`Curve`]); a boundary curve may also be a curve through 3D points, a chain of a body's edges
//! with the faces beside them, or a point. Ops checks the counts, converts, hands the kernel its
//! tolerances and passes on its refusals.

pub use solidcore::nurbs::network::sources::SourceRefusal;
pub use solidcore::nurbs::network::{
    Continuity, CurveId, Family, Fitted, NetworkSides, NetworkSurfaceRefusal, MAX_STRENGTH,
    MIN_STRENGTH,
};

use solidcore::geom::tol::{context_zone_tol_3d, SmallTopoType};
use solidcore::kernel::Kernel;
use solidcore::math::Vec3;
use solidcore::nurbs::gordon::{gordon as kernel_gordon, NetworkRefusal, MAX_CURVES, MIN_CURVES};
use solidcore::nurbs::network::{self as net, sources};
use solidcore::surface::face_surface::spline_record;
use solidcore_convert::record_surface;
use solidcore_record::brep::{Brep as Record, Curve, Surface};

use crate::session::run;
use crate::surface::{record, sheet, splines, Out};
use crate::{Error, Result};

/// The refusal as ops names it.
fn refused(r: NetworkRefusal) -> Error {
    match r {
        NetworkRefusal::Rational => Error::Unsupported("a rational curve in a curve network"),
        NetworkRefusal::Crossings { u, v, count } => Error::NoCrossing { u, v, count },
        NetworkRefusal::Order => Error::Argument,
        NetworkRefusal::Gap { u, v, gap } => Error::NetworkGap { u, v, gap },
        NetworkRefusal::PastTolerance { bound } => Error::PastTolerance { bound },
    }
}

/// The Gordon surface through the u-curves `us` and the v-curves `vs`, one face, and the
/// certified bound within which every input curve lies on it.
///
/// Each family is given in order, its curves running one way, and each u-curve crosses every
/// v-curve once, within the model's zone tolerance; the first and last curves of each family
/// cross the other family at its curves' ends. The crossings need not be at common parameters
/// (two curves through the same stations at different heights): a family whose crossings are
/// not is refitted so they are, and each input curve is then proved within the bound of the
/// surface between its crossings (`solidcore::nurbs::gordon`); a network that already crosses
/// at common parameters is built as it is. The
/// surface's u runs along the u-curves, its v along the v-curves; across each family it is of
/// degree `min(3, count - 1)`. Each curve is taken over its natural range (a line from its
/// start to its end, a spline over its knots' domain).
///
/// # Errors
/// [`Error::Argument`] for fewer than two or more than 64 curves a family, a curve refused (a
/// circle, an ellipse, a traced intersection curve, numbers the kernel refuses), or a family
/// out of order; [`Error::Unsupported`] for a rational curve; [`Error::NoCrossing`] for a pair
/// that does not cross once; [`Error::NetworkGap`] for a first or last curve of a family
/// crossing a curve of the other short of its end (not proved within the zone tolerance at the
/// common parameters); [`Error::PastTolerance`] for a surface not proved within it of every
/// curve; the kernel's status.
pub fn gordon(us: &[Curve], vs: &[Curve]) -> Result<(Record, f64)> {
    let family = MIN_CURVES..=MAX_CURVES;
    if !family.contains(&us.len()) || !family.contains(&vs.len()) {
        return Err(Error::Argument);
    }
    let mut bound = None;
    let made = run("network::gordon", |k| {
        let us = match splines(k, us)? {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        };
        let vs = match splines(k, vs)? {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        };
        let tol = context_zone_tol_3d(k, None, SmallTopoType::NormalSize);
        match kernel_gordon(k, &us, &vs, tol)? {
            Ok(g) => {
                bound = Some(g.bound);
                sheet(k, g.surface)
            }
            Err(r) => Ok(Err(refused(r))),
        }
    });
    let sheet = record(made)?;
    Ok((sheet, bound.ok_or(Error::Exception)?))
}

/// A refusal inside a kernel call, or its value.
macro_rules! refused {
    ($e:expr) => {
        match $e {
            Ok(c) => c,
            Err(e) => return Ok(Err(e)),
        }
    };
}

/// Most curves in one direction of a boundary surface's network.
pub const MAX_BOUNDARY_CURVES: usize = net::MAX_NETWORK_CURVES;

/// The face beside an edge of a boundary curve: its surface over its domain, and whether its
/// loop runs the edge the way the chain does.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    /// The face's surface.
    pub surface: Surface,
    /// The face's domain, `[[u0, u1], [v0, v1]]`.
    pub domain: [[f64; 2]; 2],
    /// Whether the face's loop runs the edge the way the chain does.
    pub along: bool,
}

/// One edge of a boundary curve: its curve over its interval in the chain's direction (from
/// where the chain enters it to where it leaves), and the face beside it (for G1 and G2).
#[derive(Clone, Debug, PartialEq)]
pub struct EdgePiece {
    /// The edge's curve.
    pub curve: Curve,
    /// Its interval, in the chain's direction.
    pub interval: [f64; 2],
    /// The face beside it, for a curve with a condition.
    pub beside: Option<Beside>,
}

/// One curve of a boundary surface's network ([`boundary_surface`]).
#[derive(Clone, Debug, PartialEq)]
pub enum BoundaryCurve {
    /// Sketch curves meeting end to end, each over its interval.
    Sketch(Vec<(Curve, [f64; 2])>),
    /// The points of a 3D sketch curve, followed smoothly.
    Points(Vec<[f64; 3]>),
    /// A chain of a body's edges, with its continuity with the faces beside them.
    Edges {
        /// The edges in the chain's order.
        pieces: Vec<EdgePiece>,
        /// The continuity with the faces beside them.
        continuity: Continuity,
        /// The tangent strength with G1 or G2: a factor on the length of the surface's tangent
        /// across the chain, 1 for the kernel's own, from [`MIN_STRENGTH`] to [`MAX_STRENGTH`]
        /// (`solidcore::nurbs::network::Condition::strength`).
        strength: f64,
    },
    /// A side collapsed to a point (a three-sided patch).
    Point([f64; 3]),
}

/// The refusal of the source of the curve `at`.
fn source_refused(at: CurveId, problem: SourceRefusal) -> Error {
    Error::BoundarySource { curve: at, problem }
}

/// A record curve over a record interval, run the way `interval` runs, as the kernel's piece of
/// the curve `at` (`solidcore::nurbs::network::sources::Piece::of_record`).
fn piece(
    k: &Kernel,
    curve: &Curve,
    interval: [f64; 2],
    at: CurveId,
) -> solidcore::Result<Out<sources::Piece>> {
    let record = match solidcore_convert::curve(curve) {
        Ok(record) => record,
        Err(e) => return Ok(Err(source_refused(at, SourceRefusal::Refused(e.0)))),
    };
    Ok(sources::Piece::of_record(k, &record, interval)?.map_err(|p| source_refused(at, p)))
}

/// A refusal of the curve `at`'s source, or its value.
macro_rules! sourced {
    ($e:expr, $at:expr) => {
        match $e {
            Ok(x) => x,
            Err(problem) => return Ok(Err(source_refused($at, problem))),
        }
    };
}

/// The kernel's curve of a network for `c`.
fn net_curve<'k>(
    k: &'k Kernel,
    c: &BoundaryCurve,
    at: CurveId,
) -> solidcore::Result<Out<net::NetworkCurve<'k>>> {
    let mut condition = None;
    let curve: Box<dyn net::NetCurve + 'k> = match c {
        BoundaryCurve::Sketch(list) => {
            let mut pieces = Vec::new();
            for (curve, interval) in list {
                pieces.push(refused!(piece(k, curve, *interval, at)?));
            }
            Box::new(sourced!(
                sources::CurveChain::new(k, pieces, sources::Measure::Exact, true)?,
                at
            ))
        }
        BoundaryCurve::Points(pts) => {
            let pts: Vec<Vec3> = pts.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
            Box::new(sourced!(sources::Polyline::new(&pts)?, at))
        }
        BoundaryCurve::Edges {
            pieces,
            continuity,
            strength,
        } => {
            let mut chain = Vec::new();
            let mut sides = Vec::new();
            for e in pieces {
                let p = refused!(piece(k, &e.curve, e.interval, at)?);
                if *continuity != Continuity::G0 {
                    let Some(b) = &e.beside else {
                        return Ok(Err(Error::Argument));
                    };
                    let record = match solidcore_convert::surface(&b.surface) {
                        Ok(record) => record,
                        Err(e) => {
                            let problem = SourceRefusal::FaceRefused(e.0);
                            return Ok(Err(source_refused(at, problem)));
                        }
                    };
                    let edge = refused!(piece(k, &e.curve, e.interval, at)?);
                    let side = sources::EdgeSide::of_record(k, edge, &record, b.domain, b.along)?;
                    sides.push(refused!(side.map_err(|p| source_refused(at, p))));
                }
                chain.push(p);
            }
            if *continuity != Continuity::G0 {
                let faces = sourced!(sources::EdgeFaces::new(k, sides)?, at);
                condition = Some(net::Condition {
                    continuity: *continuity,
                    face: Box::new(faces) as Box<dyn net::CrossFace + 'k>,
                    strength: *strength,
                });
            }
            Box::new(sourced!(
                sources::CurveChain::new(k, chain, sources::Measure::Sampled, false)?,
                at
            ))
        }
        BoundaryCurve::Point(p) => Box::new(net::PointCurve(Vec3::new(p[0], p[1], p[2]))),
    };
    Ok(Ok(net::NetworkCurve { curve, condition }))
}

/// The surface Boundary Surface builds through the curves `u` and the cross curves `v` (possibly
/// none): the kernel's curve-network surface (`solidcore::nurbs::network`), curves crossing
/// within `cross` and fitted within `fit` (mm). Ops converts the curves and faces and passes on
/// the kernel's refusals.
///
/// # Errors
/// [`Error::Boundary`] for a network the kernel refuses ([`NetworkSurfaceRefusal`]);
/// [`Error::BoundarySource`] for a curve, an interval or a face it cannot make, naming the curve
/// ([`SourceRefusal`]); [`Error::Argument`] for a G1 or G2 edge with no face beside it; the
/// kernel's status.
pub fn boundary_surface(
    u: &[BoundaryCurve],
    v: &[BoundaryCurve],
    cross: f64,
    fit: f64,
) -> Result<Surface> {
    boundary_surface_with_sides(u, v, cross, fit).map(|(s, _)| s)
}

/// [`boundary_surface`] with the curves the kernel placed at the surface's sides, and whether it
/// is closed round ([`NetworkSides`]): the curves a caller proves the sides on, as the kernel
/// ordered them, so that caller and kernel agree on which curves are rings.
///
/// # Errors
/// As [`boundary_surface`].
pub fn boundary_surface_with_sides(
    u: &[BoundaryCurve],
    v: &[BoundaryCurve],
    cross: f64,
    fit: f64,
) -> Result<(Surface, NetworkSides)> {
    run("network::boundary_surface", |k| {
        let k: &Kernel = k;
        let mut nets = [Vec::new(), Vec::new()];
        for (slot, (family, list)) in nets.iter_mut().zip([(Family::U, u), (Family::V, v)]) {
            for (index, c) in list.iter().enumerate() {
                slot.push(refused!(net_curve(k, c, CurveId { family, index })?));
            }
        }
        let [nu, nv] = nets;
        match net::network_surface_with_sides(k, nu, nv, net::Tolerances { cross, fit })? {
            Ok((s, sides)) => Ok(record_surface(spline_record(&s)?)
                .map(|record| (record, sides))
                .map_err(|e| Error::Record(e.0.to_owned()))),
            Err(r) => Ok(Err(Error::Boundary(r))),
        }
    })?
}

#[cfg(test)]
// The tests check against closed forms; ops itself computes none.
#[allow(clippy::disallowed_methods)]
#[path = "network_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
