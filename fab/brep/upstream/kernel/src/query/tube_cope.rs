//! Round-tube copes: a tube's straight end cut to fit the outside cylinders of mating tubes.
//! How a mate fits the end (the distance of its axis from the endpoint, the joint's sine, how far
//! the cut reaches into the tube and where it lies along the mate), and the cut unwrapped onto the
//! tube's outside as a 1:1 template with a bounded interpolation error.
//!
//! The cut is where each mate's outside cylinder leaves the tube. At section angle `theta` the
//! tube's outside point is `radial = r * (x*cos(theta) + y*sin(theta))`. For a mate of radius `R`
//! whose axis `m` meets the tube's at the endpoint, with `c = axis . m`, `w = radial . m` and
//! `a = 1 - c^2`, the point `radial + t*axis` leaves the cylinder at the larger root
//! `t = (c*w + sqrt(w^2 + a*(R^2 - r^2))) / a`. The stock beyond the largest such `t` over the
//! mates survives.
//!
//! Upstream: none (not in SMLib).
//!
//! | Rust              | Upstream |
//! |-------------------|----------|
//! | [`terminal_at`]   | (none)   |
//! | [`fit`]           | (none)   |
//! | [`template`]      | (none)   |
//! | [`ends_cross`]    | (none)   |
//! | [`line_box`]      | (none)   |
//! | [`arc_box`]       | (none)   |
//!
//! Deviations: no upstream counterpart.

use crate::error::{Result, SolidError};
use crate::geom::vector3d::sqrt;
use crate::math::det;
use crate::math::Vec3;

const OP: &str = "query::tube_cope";

/// Sketch roundoff (mm) by which a mate's axis may miss the endpoint and still be snapped to it.
pub const AXIS_SNAP: f64 = 1e-7;
/// The smallest joint sine a cope takes: below it the cut runs too far along the tube.
pub const MIN_SINE: f64 = 1e-3;
/// Clearance (mm) a cut keeps from a mate's ends and from the tube's other end or bend.
const CLEAR: f64 = 1e-5;
/// Fewest template segments, however loose the tolerance.
const MIN_SEGMENTS: f64 = 16.0;

fn invalid(reason: &'static str) -> SolidError {
    SolidError::invalid_input(OP, reason)
}

/// A tube's straight end: the original path endpoint, the unit direction into the stock, the
/// section's unit `x` and `y` there (`y = axis × x`), and the straight length from the endpoint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Terminal {
    /// The original path endpoint.
    pub origin: Vec3,
    /// Unit direction from the endpoint into the stock.
    pub axis: Vec3,
    /// The section's unit x.
    pub x: Vec3,
    /// The section's unit y, `axis × x`.
    pub y: Vec3,
    /// The straight length from the endpoint (mm).
    pub length: f64,
}

/// A mate's outside cylinder: its start, the unit direction from it, radius and length, and how
/// far the mate's own copes reach in from its start and its end (0 where an end is not coped).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mate {
    /// The cylinder's start, on its axis.
    pub origin: Vec3,
    /// Unit direction from the start.
    pub axis: Vec3,
    /// Outside radius (mm).
    pub radius: f64,
    /// Length (mm).
    pub length: f64,
    /// How far the mate's copes reach in from its start (mm).
    pub coped_start: f64,
    /// How far the mate's copes reach in from its end (mm).
    pub coped_end: f64,
}

/// An axis-aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box3 {
    /// The smallest corner.
    pub min: Vec3,
    /// The largest corner.
    pub max: Vec3,
}

impl Box3 {
    fn meets(&self, o: &Box3) -> bool {
        self.min.x <= o.max.x
            && o.min.x <= self.max.x
            && self.min.y <= o.max.y
            && o.min.y <= self.max.y
            && self.min.z <= o.max.z
            && o.min.z <= self.max.z
    }
}

fn padded(min: Vec3, max: Vec3, pad: f64) -> Box3 {
    let p = Vec3::new(pad, pad, pad);
    Box3 {
        min: min - p,
        max: max + p,
    }
}

fn lower(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))
}

fn upper(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))
}

/// A box holding a straight swept piece from `a` to `b` whose section reaches `pad` from its
/// centreline.
#[must_use]
pub fn line_box(a: Vec3, b: Vec3, pad: f64) -> Box3 {
    padded(lower(a, b), upper(a, b), pad)
}

/// A box holding a circular bend through `a` about `center` whose section reaches `pad` from its
/// centreline: the ball of the bend's radius plus `pad` about its centre.
#[must_use]
pub fn arc_box(a: Vec3, center: Vec3, pad: f64) -> Box3 {
    padded(center, center, a.distance(center) + pad)
}

fn unit(v: Vec3) -> bool {
    v.is_finite_vec() && (v.length() - 1.0).abs() <= 1e-8
}

/// `t` with its axes rescaled to exactly unit length. [`terminal_ok`] accepts axes up to 1e-8 off
/// unit length, but the cut's formulas assume unit axes, and near [`MIN_SINE`] the sine taken from
/// `1 - cosine^2` magnifies that error.
fn unit_axes(t: &Terminal) -> Result<Terminal> {
    Ok(Terminal {
        axis: t.axis.unitize()?,
        x: t.x.unitize()?,
        y: t.y.unitize()?,
        ..*t
    })
}

trait Finite {
    fn is_finite_vec(&self) -> bool;
}

impl Finite for Vec3 {
    fn is_finite_vec(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.length() <= 2e9
    }
}

/// Whether `t` is a usable end: finite, unit and orthonormal axes with `axis = x × y`, and a
/// straight length in (1e-6, 2e9] mm.
#[must_use]
pub fn terminal_ok(t: &Terminal) -> bool {
    t.origin.is_finite_vec()
        && unit(t.axis)
        && unit(t.x)
        && unit(t.y)
        && t.x.cross(t.y).distance(t.axis) <= 1e-8
        && t.x.dot(t.y).abs() <= 1e-8
        && t.length.is_finite()
        && t.length > 1e-6
        && t.length <= 2e9
}

/// Whether `m` is a usable mate cylinder: finite, a unit axis, radius in [0.005, 5000] mm, length
/// in [1e-6, 2e9] mm and copes reaching no less than 0 and no further than its length.
#[must_use]
pub fn mate_ok(m: &Mate) -> bool {
    m.origin.is_finite_vec()
        && unit(m.axis)
        && m.radius.is_finite()
        && (0.005..=5000.0).contains(&m.radius)
        && m.length.is_finite()
        && (1e-6..=2e9).contains(&m.length)
        && (0.0..=m.length).contains(&m.coped_start)
        && (0.0..=m.length).contains(&m.coped_end)
}

/// The end of a swept path as a [`Terminal`], from the section plane there (`origin`, unit `x`
/// and `y`, its normal `x × y` along the path) and the straight length from it. At the path's
/// start the stock lies along the normal; at its end (`at_end`) it lies against it, and `y`
/// turns over so that `y = axis × x` still.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a plane whose axes are not unit and orthogonal, or a length
/// out of range.
pub fn terminal_at(origin: Vec3, x: Vec3, y: Vec3, length: f64, at_end: bool) -> Result<Terminal> {
    let normal = x.cross(y);
    let t = if at_end {
        Terminal {
            origin,
            axis: -normal,
            x,
            y: -y,
            length,
        }
    } else {
        Terminal {
            origin,
            axis: normal,
            x,
            y,
            length,
        }
    };
    if terminal_ok(&t) {
        Ok(t)
    } else {
        Err(invalid(
            "the section plane at a tube's end is not orthonormal or its length is out of range",
        ))
    }
}

/// Why a mate cannot cut a tube's end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    /// The mate's axis passes this far (mm) from the endpoint.
    OffAxis {
        /// The distance from the endpoint to the mate's axis (mm).
        distance: f64,
    },
    /// The mate is smaller than the tube.
    Smaller {
        /// The mate's outside diameter (mm).
        mate_diameter: f64,
        /// The tube's outside diameter (mm).
        tube_diameter: f64,
    },
    /// The mate runs almost parallel to the tube.
    Parallel {
        /// The joint's sine.
        sine: f64,
    },
    /// The cut may reach the tube's other end or its next bend.
    PastTerminal,
    /// The cut may meet one of the mate's end caps.
    MateEnd,
    /// The joint reaches one of the mate's own copes.
    MateCope,
    /// The mate's cylinder may also meet a bend or another portion of the tube.
    MeetsOther,
}

/// A mate fitted to a tube's end: its cylinder start moved onto the line through the endpoint
/// square to its axis (removing only sketch roundoff), and how far into the tube the cut can
/// reach, over every point of the tube's section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// The cylinder's start, snapped so its axis passes through the endpoint.
    pub origin: Vec3,
    /// How far from the endpoint into the tube the cut can reach (mm).
    pub depth: f64,
}

/// Fit mate `m` to end `t` of a tube of outside radius `radius`, whose other swept pieces lie in
/// the boxes `others`. A mate the cut cannot use is answered as a [`Refusal`].
///
/// The cut covers the whole end disk only when the mate's axis meets the endpoint, the mate is at
/// least as large as the tube and the joint is not nearly parallel; then its removed part joins
/// the end. Over the tube's section it reaches at most `(R + |c|*r)/sine` into the tube, and spans
/// `along + min(0, c*depth) - r*sine .. along + max(0, c*depth) + r*sine` along the mate, where
/// `along` is the endpoint's station on the mate's axis.
///
/// # Errors
/// [`SolidError::InvalidInput`] for an end, mate or radius out of range.
pub fn fit(
    t: &Terminal,
    radius: f64,
    m: &Mate,
    others: &[Box3],
) -> Result<core::result::Result<Fit, Refusal>> {
    if !terminal_ok(t) || !mate_ok(m) || !radius.is_finite() || !(0.005..=5000.0).contains(&radius)
    {
        return Err(invalid(
            "a tube end, mate cylinder or tube radius is out of range",
        ));
    }
    let t = &unit_axes(t)?;
    let axis = m.axis.unitize()?;
    let q = t.origin - m.origin;
    let along = q.dot(axis);
    let distance = (q - axis * along).length();
    let cosine = t.axis.dot(axis);
    let sine = sqrt(1.0 - cosine * cosine);
    if distance > AXIS_SNAP {
        return Ok(Err(Refusal::OffAxis { distance }));
    }
    if m.radius < radius {
        return Ok(Err(Refusal::Smaller {
            mate_diameter: m.radius * 2.0,
            tube_diameter: radius * 2.0,
        }));
    }
    if sine < MIN_SINE {
        return Ok(Err(Refusal::Parallel { sine }));
    }
    let origin = t.origin - axis * along;
    let depth = (m.radius + cosine.abs() * radius) / sine;
    if depth >= t.length - CLEAR {
        return Ok(Err(Refusal::PastTerminal));
    }
    let lo = along + (cosine * depth).min(0.0) - radius * sine;
    let hi = along + (cosine * depth).max(0.0) + radius * sine;
    if lo <= CLEAR || hi >= m.length - CLEAR {
        return Ok(Err(Refusal::MateEnd));
    }
    if lo <= m.coped_start + CLEAR || hi >= m.length - m.coped_end - CLEAR {
        return Ok(Err(Refusal::MateCope));
    }
    let tool = line_box(origin, origin + axis * m.length, m.radius);
    if others.iter().any(|b| b.meets(&tool)) {
        return Ok(Err(Refusal::MeetsOther));
    }
    Ok(Ok(Fit { origin, depth }))
}

/// A cope unwrapped onto a tube's outside.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    /// `[arc length on the outside from the seam, station into the stock]`, both mm, from the
    /// seam once round to the seam again (both seam copies).
    pub points: Vec<[f64; 2]>,
    /// The unit radial direction of the seam.
    pub seam_direction: Vec3,
    /// The tube's outside circumference (mm).
    pub circumference: f64,
    /// The tube's outside diameter (mm).
    pub outer_diameter: f64,
}

/// Why a cope cannot be unwrapped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TemplateRefusal {
    /// The sampling bound needs more than the allowed segments.
    TooManySegments,
    /// A station left the cut's retained depth: the record does not describe this cut.
    OutsideDepth,
    /// The caller stopped it.
    Cancelled,
}

/// A retained cope: the tube's end and outside radius, its mates (each a unit axis and outside
/// radius, every axis through the endpoint) and how far the cut reaches into the tube.
#[derive(Clone, Copy, Debug)]
pub struct Cope<'a> {
    /// The coped end.
    pub end: &'a Terminal,
    /// The tube's outside radius (mm).
    pub radius: f64,
    /// Each mate's unit axis and outside radius.
    pub mates: &'a [(Vec3, f64)],
    /// How far the cut reaches into the tube from the endpoint (mm).
    pub depth: f64,
}

/// `cope` unwrapped from `seam` (radians from the end's `x`, right-handed about its axis) with at
/// most `tolerance` mm between the drawn and the true cut, in at most `max_segments` segments.
/// `cancelled` is asked every 128 points.
///
/// Each exit station has the derivative bound `L = r*(1 + |c|)/sine`, and their maximum the
/// largest of those, even at cusps and where one mate takes over from another. With angular step
/// `h` the axial interpolation error is at most `L*h/2` and the wrapped radial sag at most
/// `r*h^2/8`; each gets half the tolerance.
///
/// # Errors
/// [`SolidError::InvalidInput`] for an end, radius, mate, seam or tolerance out of range.
pub fn template(
    cope: &Cope<'_>,
    seam: f64,
    tolerance: f64,
    max_segments: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<core::result::Result<Template, TemplateRefusal>> {
    use core::f64::consts::TAU;
    let Cope {
        end: t,
        radius,
        mates,
        depth,
    } = *cope;
    if !terminal_ok(t)
        || !radius.is_finite()
        || !(0.005..=5000.0).contains(&radius)
        || mates.is_empty()
        || !seam.is_finite()
        || seam.abs() > 1e6
        || !tolerance.is_finite()
        || tolerance <= 0.0
        || !depth.is_finite()
        || depth <= 0.0
    {
        return Err(invalid(
            "a cope template's end, radius, mates, seam, tolerance or depth is out of range",
        ));
    }
    let t = &unit_axes(t)?;
    let mut lipschitz = 0.0_f64;
    for &(axis, r) in mates {
        if !unit(axis) {
            return Err(invalid(
                "a cope template's mate is not a unit axis at least the tube's size, off parallel",
            ));
        }
        let cosine = t.axis.dot(axis.unitize()?).clamp(-1.0, 1.0);
        let sine = sqrt(1.0 - cosine * cosine);
        if !r.is_finite() || sine < MIN_SINE || r < radius {
            return Err(invalid(
                "a cope template's mate is not a unit axis at least the tube's size, off parallel",
            ));
        }
        lipschitz = lipschitz.max(radius * (1.0 + cosine.abs()) / sine);
    }
    let step = (tolerance / lipschitz).min(sqrt(4.0 * tolerance / radius));
    let count = (TAU / step).ceil().max(MIN_SEGMENTS);
    if !count.is_finite() || count > max_segments as f64 {
        return Ok(Err(TemplateRefusal::TooManySegments));
    }
    #[allow(clippy::cast_sign_loss)] // finite and at least MIN_SEGMENTS
    let n = count as usize;
    let mut points = Vec::new();
    for i in 0..=n {
        if i % 128 == 0 && cancelled() {
            return Ok(Err(TemplateRefusal::Cancelled));
        }
        let theta = seam + TAU * (if i == n { 0.0 } else { i as f64 / n as f64 });
        let radial = (t.x * det::cos(theta) + t.y * det::sin(theta)) * radius;
        let mut station = 0.0_f64;
        for &(axis, r) in mates {
            let axis = axis.unitize()?;
            let cosine = t.axis.dot(axis);
            let a = 1.0 - cosine * cosine;
            let w = radial.dot(axis);
            let d = w * w + a * (r * r - radius * radius);
            station = station.max((cosine * w + sqrt(d)) / a);
        }
        if !station.is_finite() || station < 0.0 || station > depth + CLEAR {
            return Ok(Err(TemplateRefusal::OutsideDepth));
        }
        points.push([radius * TAU * i as f64 / n as f64, station]);
    }
    Ok(Ok(Template {
        points,
        seam_direction: t.x * det::cos(seam) + t.y * det::sin(seam),
        circumference: TAU * radius,
        outer_diameter: 2.0 * radius,
    }))
}

/// Whether the two end cuts of one straight tube, reaching `start` and `end` mm in from its two
/// ends, may cross: within its straight `length` they must stay [`CLEAR`] apart. Anything not
/// finite counts as crossing.
#[must_use]
pub fn ends_cross(start: f64, end: f64, length: f64) -> bool {
    !(start.is_finite() && end.is_finite() && length.is_finite()) || start + end >= length - CLEAR
}

#[cfg(test)]
#[path = "tube_cope_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
