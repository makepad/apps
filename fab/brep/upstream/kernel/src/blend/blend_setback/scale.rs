//! The least scale of a corner's setbacks at which its G1 fill is certified convex (the
//! fork's `SmBlendSetback::CertifiedScale`, `sm_SbModelRounds`; tangency-labs/smlib
//! 250cb3f, f1d81f4; smlib#104; 20b1c01, smlib#106(a)).
//!
//! Upstream: `source/SMLib/src/SmBlendSetback.cpp`, `source/SMLib/inc/SmBlendSetback.h`.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`certified_scale`] | `SmBlendSetback::CertifiedScale` |
//! | `model_rounds` (private) | `sm_SbModelRounds` |
//!
//! The corner's rounds are made from its geometry: edge i's round, of radius r between its
//! faces f and g (normals n out of the material), has its ball's centre C at
//! `V + t a + s r (n_f + n_g) / (1 + n_f . n_g)` at t along the edge from the vertex V
//! (`s = -1` at a convex edge, the ball in the material; `+1` at a concave one), its section
//! the arc from `C - s r n_f` to `C - s r n_g` about C, the rational quadratic through the
//! edge's point with the weight cos of half the arc, `(1 + n_f . n_g) / 2` under the root. A
//! round runs from its end section away from the vertex, linear along.
//!
//! Deviations: the fork's status, `rdScale`, `*plSolves` and `*ppReason` are one return
//! value ([`CertifiedScale`]) or a [`Refusal`]; the solves of a refused search are not
//! returned.

use super::graph::faces_common_point;
use super::{el, fill_hole_probe, smax, smin, Edge, Face, FillStats, Probe, Refusal, Round};
use crate::error::Result;
use crate::geom::vector3d::sqrt;
use crate::kernel::Kernel;
use crate::math::{Point3, Vec3};
use crate::nurbs::b_spline_curve::KnotType;
use crate::nurbs::b_spline_surface::{
    BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData, SurfParamType,
};
use crate::surface::surface::Surface;
use core::cmp::Ordering;

/// What [`certified_scale`] finds.
#[derive(Debug, Clone, PartialEq)]
pub struct CertifiedScale {
    /// `rdScale`: the locally least certifying scale on a grid of `1e-3`, 1 where
    /// the setbacks themselves do; 0 where none up to 2 does.
    pub scale: f64,
    /// `*plSolves`: the quadratic programmes solved.
    pub solves: usize,
    /// `*plAttempts`: fills built by the search, at most 12.
    pub attempts: usize,
    /// Exact sector-row materialization attempts across every fill in the search.
    pub qp_rows_built: usize,
    /// Maximum constraint working-set size across the search's quadratic programmes.
    pub qp_peak_rows_held: usize,
    /// Dual active-set iterations across every fill in the search.
    pub qp_steps: usize,
    /// `*ppReason`: why none certifies, with a scale of 0.
    pub reason: Option<&'static str>,
}

/// The modeled round and its source edge index before ordering by geometry.
pub(crate) struct ModelRound {
    pub(crate) index: usize,
    pub(crate) surface: Surface,
    pub(crate) end: f64,
}

impl ModelRound {
    pub(crate) fn round(&self) -> Round<'_> {
        Round {
            surface: &self.surface,
            along: SurfParamType::U,
            end: self.end,
            corner_above: false,
        }
    }
}

fn compare_direction(a: Vec3, b: Vec3) -> Ordering {
    let compare = |a: f64, b: f64| {
        let canonical = |value: f64| if value == 0.0 { 0.0 } else { value };
        canonical(a).total_cmp(&canonical(b))
    };
    compare(a.x, b.x)
        .then_with(|| compare(a.y, b.y))
        .then_with(|| compare(a.z, b.z))
}

/// Whether the corner has distinct nominal radii.
pub(crate) fn unequal_radii(edges: &[Edge]) -> bool {
    edges.first().is_some_and(|first| {
        edges
            .iter()
            .any(|edge| edge.radius.to_bits() != first.radius.to_bits())
    })
}

/// `sm_SbModelRounds`: the corner's constant circular rounds, one per edge, each ending at
/// its setback (module docs).
pub(crate) fn model_rounds(
    faces: &[Face],
    edges: &[Edge],
    setbacks: &[f64],
) -> core::result::Result<Vec<ModelRound>, Refusal> {
    let n = edges.len();
    if n < 3 || faces.len() != n || setbacks.len() != n {
        return Err(Refusal::invalid(
            "SmBlendSetback: a corner needs three or more edges, as many faces and setbacks",
        ));
    }
    // the vertex: the faces' planes' common point (least squares)
    let v = faces_common_point(faces).ok_or_else(|| {
        Refusal::invalid("SmBlendSetback: the corner's faces meet in no one point")
    })?;
    let mut surfaces = Vec::with_capacity(n);
    // The graph starts on the first round and follows its section direction.
    // Neither should depend on the order in which edges were picked.
    let mut ordered: Vec<_> = edges.iter().enumerate().collect();
    let unequal = unequal_radii(edges);
    if unequal {
        ordered.sort_by(|(_, a), (_, b)| compare_direction(b.away, a.away));
    }
    for (i, edge) in ordered {
        let [mut f, mut g] = edge.faces;
        let setback = el(setbacks, i)?;
        if f >= n || g >= n || !(edge.radius > 0.0) || !(setback > 0.0) {
            return Err(Refusal::invalid(
                "SmBlendSetback: an edge needs a positive radius, a positive setback and two of the faces given",
            ));
        }
        if unequal && compare_direction(el(faces, f)?.normal, el(faces, g)?.normal).is_gt() {
            core::mem::swap(&mut f, &mut g);
        }
        let nf = el(faces, f)?.normal;
        let ng = el(faces, g)?.normal;
        // convex where the other edge on face g runs into face f's material
        let mut side = 0.0;
        for (j, other) in edges.iter().enumerate() {
            if j != i && (other.faces[0] == g || other.faces[1] == g) {
                side = other.away.dot(nf);
            }
        }
        if side == 0.0 {
            return Err(Refusal::invalid(
                "SmBlendSetback: an edge's face holds no other edge of the corner",
            ));
        }
        let s = if side < 0.0 { -1.0 } else { 1.0 };
        let r = edge.radius;
        let c = nf.dot(ng);
        if !(1.0 + c > 1.0e-9) {
            return Err(Refusal::invalid(
                "SmBlendSetback: an edge's faces fold onto each other",
            ));
        }
        let sw = (nf + ng) * (s * r / (1.0 + c));
        let w = sqrt(0.5 * (1.0 + c));
        let len = 2.0 * r;
        let mut pts: Vec<Point3> = Vec::with_capacity(6);
        let mut wts: Vec<f64> = Vec::with_capacity(6);
        for k in 0..2 {
            let se = v + edge.away * (setback + f64::from(k) * len);
            let sc = se + sw;
            pts.push(sc - nf * (s * r));
            pts.push(se);
            pts.push(sc - ng * (s * r));
            wts.push(1.0);
            wts.push(w);
            wts.push(1.0);
        }
        let um = [2, 2];
        let vm = [3, 3];
        let uk = [setback, setback + len];
        let vk = [0.0, 1.0];
        let surface = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 2,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &um,
            v_multiplicities: &vm,
            u_knots: &uk,
            v_knots: &vk,
            knot_type: KnotType::Unspecified,
            weights: Some(&wts),
            uv_domain: None,
        })?;
        surfaces.push(ModelRound {
            index: i,
            surface: Surface::from(surface),
            end: setback,
        });
    }
    Ok(surfaces)
}

/// The corner whose model is filled (`CertifiedScale`'s arguments, for its `at` and
/// `model`).
struct Model<'a> {
    kernel: &'a Kernel,
    faces: &'a [Face],
    edges: &'a [Edge],
    setbacks: &'a [f64],
    most: Option<&'a [f64]>,
    size: f64,
}

impl Model<'_> {
    /// `at`: the setbacks at scale k, each k times its own, held at its most.
    fn at(&self, k: f64) -> Result<Vec<f64>> {
        let mut out = self.setbacks.to_vec();
        for (i, x) in out.iter_mut().enumerate() {
            *x *= k;
            if let Some(m) = self.most {
                *x = smin(*x, el(m, i)?);
            }
        }
        Ok(out)
    }

    /// `model`: the model's fill at scale k, its probe at degree 9 (`probe`), or the fill
    /// itself (taken certified: `true`).
    fn run(
        &self,
        k: f64,
        probe: Option<&mut Probe>,
        work: &mut FillStats,
    ) -> core::result::Result<bool, Refusal> {
        let ks = self.at(k)?;
        let surfaces = model_rounds(self.faces, self.edges, &ks)?;
        let rounds: Vec<_> = surfaces.iter().map(ModelRound::round).collect();
        let tol = 1.0e-9 * (1.0 + k * self.size);
        let mut as_fill = Probe {
            fill: true,
            ..Probe::default()
        };
        let is_probe = probe.is_some();
        let mut stats = FillStats::default();
        let result = fill_hole_probe(
            self.kernel,
            self.faces,
            &rounds,
            tol,
            probe.unwrap_or(&mut as_fill),
            &mut stats,
        );
        work.solves = work.solves.saturating_add(stats.solves);
        work.qp_rows_built = work.qp_rows_built.saturating_add(stats.qp_rows_built);
        work.qp_peak_rows_held = work.qp_peak_rows_held.max(stats.qp_peak_rows_held);
        work.qp_steps = work.qp_steps.saturating_add(stats.qp_steps);
        match result {
            Err(_) if !is_probe && stats.uncertified => Ok(false),
            Err(refusal) => Err(refusal),
            Ok(_) => Ok(!is_probe),
        }
    }
}

/// `SmBlendSetback::CertifiedScale`: the smallest certifying scale on the grid whose neighbour below fails; monotonicity checked, not proved.
///
/// The grid is thousandths in `[1, 2]`. Each setback is multiplied by the scale before
/// being held at its `most`. The search returns 1 if the original fill certifies, 0 with
/// its reason if the fill at 2 does not, otherwise bisects integer grid indices. At most
/// 12 fills are built. Certification is of the QP's least-energy solution at fixed
/// subdivision depth; neither that verdict nor the room-limited feasible sets are proved
/// monotone. The result is certified at its own scale and its immediate predecessor fails.
///
/// # Errors
/// [`Refusal`] with `SM_ERR_INVALID_INPUT` and its reason where the corner is not one of
/// planes and straight edges, or `most` is not one per edge; a failing fill's refusal.
pub fn certified_scale(
    kernel: &Kernel,
    faces: &[Face],
    edges: &[Edge],
    setbacks: &[f64],
    most: Option<&[f64]>,
) -> core::result::Result<CertifiedScale, Refusal> {
    let mut work = FillStats::default();
    let mut size = 0.0;
    for &x in setbacks {
        size = smax(size, x.abs());
    }
    if most.is_some_and(|m| m.len() != setbacks.len()) {
        return Err(Refusal::invalid(
            "SmBlendSetback: one most setback per edge",
        ));
    }
    let ctx = Model {
        kernel,
        faces,
        edges,
        setbacks,
        most,
        size,
    };
    let mut attempts = 0;
    let mut certified = |i: i32| {
        attempts += 1;
        ctx.run(f64::from(i) / 1000.0, None, &mut work)
    };
    if certified(1000)? {
        return Ok(CertifiedScale {
            scale: 1.0,
            solves: work.solves,
            attempts,
            qp_rows_built: work.qp_rows_built,
            qp_peak_rows_held: work.qp_peak_rows_held,
            qp_steps: work.qp_steps,
            reason: None,
        });
    }
    if !certified(2000)? {
        return Ok(CertifiedScale {
            scale: 0.0,
            solves: work.solves,
            attempts,
            qp_rows_built: work.qp_rows_built,
            qp_peak_rows_held: work.qp_peak_rows_held,
            qp_steps: work.qp_steps,
            reason: Some(
                "SmBlendSetback: no G1 fill is certified convex at the corner's setbacks up to twice them",
            ),
        });
    }
    // The smallest certifying scale on the grid whose neighbour below fails;
    // monotonicity checked, not proved. Both ends of the final bracket were tested.
    let hi = bisect_thousandths(1000, 2000, &mut certified)?;
    Ok(CertifiedScale {
        scale: f64::from(hi) / 1000.0,
        solves: work.solves,
        attempts,
        qp_rows_built: work.qp_rows_built,
        qp_peak_rows_held: work.qp_peak_rows_held,
        qp_steps: work.qp_steps,
        reason: None,
    })
}

/// The bisection of [`certified_scale`]'s search on the grid of thousandths, shared by the
/// curved Setback's growth (`grow_curved`, solidcore#2343): from `lo`, an index known to
/// fail, and `hi`, one known to certify, the integer bracket is halved (`certified` asked at
/// each midpoint) until its ends are adjacent. Returns `hi`: the smallest certifying index on
/// the grid whose neighbour below fails; monotonicity checked, not proved. From 1000 and
/// 2000 it asks at most 10 times.
pub(crate) fn bisect_thousandths<E>(
    mut lo: i32,
    mut hi: i32,
    mut certified: impl FnMut(i32) -> core::result::Result<bool, E>,
) -> core::result::Result<i32, E> {
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if certified(mid)? {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Ok(hi)
}

#[cfg(test)]
#[path = "scale_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, T1.
