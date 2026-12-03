//! Planning a spline on a shaft and in its hub: the outlines of the shaft's teeth and of the hub's
//! opening from plain numbers, the numbers they come to, and what a caller needs of an outline
//! to cut it (the section of one tooth space, the outline as points, a spline as Bézier pieces,
//! the sections a cutter and a chamfer take, and which way a turned tool lies).
//!
//! A recipe of kernel calls (`solidcore::teeth`, which holds the tooth geometry and the checks of
//! its numbers): the record's numbers are converted by [`solidcore_convert::shaft_spline`], the
//! kernel plans, and the plan comes back as the record's. It computes no geometric quantity.
//!
//! Every function that can refuse returns its refusal as data: a [`SplineRefusal`] (the number of
//! the spline it is about, as a [`solidcore_record::shaft_spline::SplineQuantity`], and the
//! refusal's own numbers), a [`SeatRefusal`] or a [`ChamferRefusal`]. A client words a refusal
//! for its users and maps the quantity to its own parameter.

use solidcore::teeth as kernel;
use solidcore::teeth::shaft_spline as planner;
use solidcore_convert::shaft_spline as convert;
use solidcore_convert::{plane as to_frame, record_plane, record_vec3, vec3};
use solidcore_record::shaft_spline::{
    AxisGap, ChamferRefusal, ChamferSection, ChordGap, CutterSection, EndChamfer, OutlineLoop,
    RoundFace, SeatFrame, SeatRefusal, SpaceRegion, SpaceSection, SplineNumbers, SplinePlan,
    SplineRefusal, ToothOutline,
};
use solidcore_record::{Plane, Vec3};

pub use solidcore::teeth::shaft_spline::LEAST_LENGTH;
pub use solidcore::teeth::MAX_LENGTH;

/// What the numbers make: the shaft's outline and the hub's, the numbers they come to, the master
/// spline as placed, and the angles a caller turns its tools by (the seams, the spaced teeth).
///
/// # Errors
///
/// [`SplineRefusal::Refused`]: a number is refused (not finite, out of range, missing for this
/// kind of teeth), or the numbers together make no teeth; the refusal names the number to change.
pub fn plan(numbers: &SplineNumbers) -> Result<SplinePlan, SplineRefusal> {
    planner::plan(&convert::numbers(numbers))
        .map(|made| convert::record_plan(&made))
        .map_err(|e| convert::record_refusal(&e))
}

/// The numbers of a spline cut on a shaft that is there, whose radius is `radius`: the size left
/// out is the shaft's own, and a size given that is the shaft's own but for its last places is
/// the shaft's own too. Any other size given stays. The size is the module of involute teeth and
/// the major diameter of straight-sided teeth and serrations; no other number changes. The
/// numbers given are left as they are; the fitted ones are returned.
#[must_use]
pub fn fit_to_shaft_within(numbers: &SplineNumbers, radius: f64) -> SplineNumbers {
    let fitted = planner::fit_to_shaft_within(&convert::numbers(numbers), radius);
    SplineNumbers {
        module: fitted.module,
        major_diameter: fitted.major_diameter,
        ..numbers.clone()
    }
}

/// The module that puts the tips of involute teeth on the circle of radius `radius` (mm), with
/// the addendum and the profile shift in modules. None where no positive finite module does.
#[must_use]
pub fn module_for_major_radius(
    teeth: f64,
    addendum: f64,
    profile_shift: f64,
    radius: f64,
) -> Option<f64> {
    planner::module_for_major_radius(teeth, addendum, profile_shift, radius)
}

/// How far a radius of the spline may be from a picked face's own and still be taken as the same
/// (mm).
#[must_use]
pub fn same_size(radius: f64) -> f64 {
    planner::same_size(radius)
}

/// How far the tools that cut a spline reach past the faces they would otherwise only touch, for
/// teeth `depth` deep (mm).
#[must_use]
pub fn tool_margin(depth: f64) -> f64 {
    planner::tool_margin(depth)
}

/// The radius of the cutter of diameter `diameter` that ends the tooth spaces of a shaft, whose
/// section runs from the radius `root` out to `out_to` with `margin` to spare.
///
/// # Errors
///
/// [`SplineRefusal::Refused`] naming the cutter's diameter: it is not a number the kernel takes,
/// or the cutter does not reach past the depth it cuts.
pub fn cutter_radius(
    diameter: f64,
    root: f64,
    out_to: f64,
    margin: f64,
) -> Result<f64, SplineRefusal> {
    planner::cutter_radius(diameter, root, out_to, margin).map_err(|e| convert::record_refusal(&e))
}

/// The section of the tooth space of the shaft `outline` after the tooth whose top lies nearest
/// the angle `tooth_at` (radians), closed above by the circle of radius `out_to` about the axis,
/// with the outline's tolerance.
///
/// # Errors
///
/// The kernel's refusal: the angle is not a number, the radius is not above the outline's largest,
/// or no top of a tooth lies near the angle.
pub fn space_section(
    outline: &ToothOutline,
    tooth_at: f64,
    out_to: f64,
) -> Result<SpaceSection, SplineRefusal> {
    kernel::outline::space_section_of(
        outline.teeth,
        &convert::tooth(&outline.tooth),
        outline.most_radius,
        tooth_at,
        out_to,
    )
    .map(|section| convert::record_section(&section, outline.tolerance))
    .map_err(|e| convert::record_refusal(&e))
}

/// The whole `outline` as a closed chain of points, counter-clockwise, without repeating the
/// first point, with chords within the outline's tolerance of each curve, turned about the axis
/// by `turn` (radians).
///
/// # Errors
///
/// The kernel's refusal: the outline or the turn is not finite, or the outline would need more
/// points than the kernel makes.
pub fn outline_points(outline: &ToothOutline, turn: f64) -> Result<Vec<[f64; 2]>, SplineRefusal> {
    kernel::outline::points_of(
        outline.teeth,
        &convert::tooth(&outline.tooth),
        outline.tolerance,
        turn,
    )
    .map_err(|e| convert::record_refusal(&e))
}

/// A B-spline as its polynomial pieces between knots, in order, each as `degree + 1` control
/// points of a Bézier segment. A piece starts at the very point the piece before it ends at.
///
/// # Errors
///
/// The kernel's refusal: the knots and control points do not describe a spline.
pub fn bezier_pieces(
    degree: usize,
    knots: &[f64],
    control: &[[f64; 2]],
) -> Result<Vec<Vec<[f64; 2]>>, SplineRefusal> {
    kernel::fit::bezier_pieces(degree, knots, control).map_err(|e| convert::record_refusal(&e))
}

/// How far `p` is from the cylinder of the round face: the distance of `p` from the axis line,
/// less the radius, as an absolute value (not the distance past the face's ends).
#[must_use]
pub fn off_cylinder(face: &RoundFace, p: Vec3) -> f64 {
    kernel::seat::off_cylinder(&convert::round_face(face), vec3(p))
}

/// Whether `p` lies nearer along the axis to the face's `start` end than to its `end` (a tie is
/// the start's).
#[must_use]
pub fn nearer_start(face: &RoundFace, p: Vec3) -> bool {
    kernel::seat::nearer_start(&convert::round_face(face), vec3(p))
}

/// The seat of a spline on `face`: the free end is the end nearest along the axis to `start`, or
/// with none the end nearest `pick`; the plane square to the axis there, angle 0 from the world
/// axes; and the pick brought onto the face's cylinder.
///
/// # Errors
///
/// [`SeatRefusal`]: the axis has no direction, no plane square to it can be made, or the face has
/// no length or no radius.
pub fn seat_frame(
    face: &RoundFace,
    pick: Vec3,
    start: Option<Vec3>,
) -> Result<SeatFrame, SeatRefusal> {
    kernel::seat::seat_frame(&convert::round_face(face), vec3(pick), start.map(vec3))
        .map(|seat| convert::record_seat_frame(&seat))
        .map_err(convert::record_seat_refusal)
}

/// The points a spline's start is looked for at: in the plane of the end of the face nearest
/// `pick`, along angle 0, half, a quarter and a tenth of the radius off the rim (inside the rim of
/// a shaft, outside the rim of a `bore`), then the point on the axis. None where the axis has no
/// angle 0.
#[must_use]
pub fn start_candidates(face: &RoundFace, pick: Vec3, bore: bool) -> Option<[Vec3; 4]> {
    kernel::seat::start_candidates(&convert::round_face(face), vec3(pick), bore)
        .map(|points| points.map(record_vec3))
}

/// `at` moved `by` straight out from the axis (the line through the plane's origin along its
/// normal); `at` itself where it lies on the axis.
#[must_use]
pub fn moved_out(plane: &Plane, at: Vec3, by: f64) -> Vec3 {
    record_vec3(kernel::seat::moved_out(&to_frame(plane), vec3(at), by))
}

/// The map that takes world coordinates into the plane's frame (x, y, normal; the origin to
/// zero), as the matrix [`crate::Body::transform`] takes. None where the kernel proves no inverse
/// of the plane's placement.
#[must_use]
pub fn into_frame(plane: &Plane) -> Option<[[f64; 4]; 4]> {
    kernel::seat::into_frame(&to_frame(plane))
}

/// How the line through `point` along `dir` lies to the axis through `axis_point` along `axis`
/// (unit vectors).
#[must_use]
pub fn axis_gap(axis_point: Vec3, axis: Vec3, point: Vec3, dir: Vec3) -> AxisGap {
    convert::record_axis_gap(kernel::seat::axis_gap(
        vec3(axis_point),
        vec3(axis),
        vec3(point),
        vec3(dir),
    ))
}

/// The chord from `a` to `b` against the direction `axis` (a unit vector).
#[must_use]
pub fn chord_gap(axis: Vec3, a: Vec3, b: Vec3) -> ChordGap {
    convert::record_chord_gap(kernel::seat::chord_gap(vec3(axis), vec3(a), vec3(b)))
}

/// The angle about the plane's normal, from its x towards its y, of the middle of the box
/// `min`..`max`.
#[must_use]
pub fn centre_angle(plane: &Plane, min: Vec3, max: Vec3) -> f64 {
    kernel::seat::centre_angle(&to_frame(plane), vec3(min), vec3(max))
}

/// The angle a tool made about the middle line at the angle `from` is turned by about the axis to
/// lie about the middle line at `to` (radians), the other way where `back`.
#[must_use]
pub fn copy_turn(from: f64, to: f64, back: bool) -> f64 {
    kernel::seat::copy_turn(from, to, back)
}

/// Whether a copy turned from the middle line at `from` to the one at `to` tells the two senses of
/// turning apart by where it lies.
#[must_use]
pub fn turn_tells_sense(from: f64, to: f64) -> bool {
    kernel::seat::turn_tells_sense(from, to)
}

/// Whether a copy turned by [`copy_turn`] from `from` to `to` (not back), whose box is
/// `min`..`max`, lies about the mirror of `to` instead, so that the turns go the other way.
#[must_use]
pub fn lies_turned_back(plane: &Plane, min: Vec3, max: Vec3, from: f64, to: f64) -> bool {
    kernel::seat::lies_turned_back(&to_frame(plane), vec3(min), vec3(max), from, to)
}

/// The quarter turn that takes a section on the plane into the shaft (radians), the other way
/// where `back`.
#[must_use]
pub fn quarter_turn_in(inward: f64, back: bool) -> f64 {
    kernel::seat::quarter_turn_in(inward, back)
}

/// Whether the box `min`..`max` of a turned tool lies past the plane into the shaft, along the
/// plane's normal times `inward`.
#[must_use]
pub fn lies_inward(plane: &Plane, inward: f64, min: Vec3, max: Vec3) -> bool {
    kernel::seat::lies_inward(&to_frame(plane), inward, vec3(min), vec3(max))
}

/// The distance between two points of an outline.
#[must_use]
pub fn points_apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    kernel::seat::points_apart(a, b)
}

/// The whole `outline` as one closed loop of profile segments, every tooth turned to its place
/// and the whole turned by `turn` (radians), with where two segments of one curve meet and each
/// piece as it lies in the loop. A spline of a degree higher than a profile segment holds becomes
/// pieces within the outline's tolerance.
///
/// # Errors
///
/// The kernel's refusal: [`solidcore_record::shaft_spline::PlanRefusal::NotAProfile`] for a curve
/// that is not fitted or not a spline.
pub fn outline_loop(outline: &ToothOutline, turn: f64) -> Result<OutlineLoop, SplineRefusal> {
    kernel::section::outline_loop(
        outline.teeth,
        outline.pitch_angle,
        &convert::tooth(&outline.tooth),
        outline.most_radius,
        turn,
        outline.tolerance,
    )
    .map(|made| convert::record_outline_loop(&made))
    .map_err(|e| convert::record_refusal(&e))
}

/// The number of the tooth whose top is nearest the angle `at` (radians), for the names of an
/// outline loop's pieces ([`outline_loop`]): `teeth` teeth spaced evenly round the axis, tooth
/// 0's top at the angle `zero`. Tooth 0 where there are no teeth or the angles are not numbers.
#[must_use]
pub fn tooth_at(teeth: u32, zero: f64, at: f64) -> u32 {
    kernel::section::tooth_at(teeth, zero, at)
}

/// The section a cutter of radius `cutter_radius` takes out of the tooth space `space` where it
/// leaves the shaft, out to `out_to` from the axis; with the corners as they lie with the space's
/// middle line on angle 0 and the cutter's axis at the root radius `root` plus the cutter's
/// radius. None where one cutter's section does not reach round a space this wide: that space
/// ends square ([`space_region`]).
///
/// # Errors
///
/// The kernel's refusal: the space's corners give no width, or its floor cannot be made into a
/// profile.
pub fn cutter_section(
    space: &SpaceSection,
    root: f64,
    cutter_radius: f64,
    out_to: f64,
) -> Result<Option<CutterSection>, SplineRefusal> {
    kernel::section::cutter_section(
        &convert::tooth(&space.floor),
        space.start,
        space.end,
        root,
        cutter_radius,
        out_to,
        space.tolerance,
    )
    .map(|made| made.map(|section| convert::record_cutter_section(&section)))
    .map_err(|e| convert::record_refusal(&e))
}

/// The whole cross-section of the tooth space `space` out to the circle of radius `out_to` about
/// the axis, for a space of any width: its floor, the lines out from its corners and the circle's
/// arc between them, counter-clockwise.
///
/// # Errors
///
/// The kernel's refusal: the space's corners give no width, the circle does not lie outside both
/// corners, or the floor cannot be made into a profile.
pub fn space_region(space: &SpaceSection, out_to: f64) -> Result<SpaceRegion, SplineRefusal> {
    kernel::section::space_region(
        &convert::tooth(&space.floor),
        space.start,
        space.end,
        out_to,
        space.tolerance,
    )
    .map(|made| convert::record_space_region(&made))
    .map_err(|e| convert::record_refusal(&e))
}

/// The section of a chamfer's tool in a plane through the axis, counter-clockwise, and which of
/// its sides is the slope; it reaches `margin` past the end and the face.
///
/// # Errors
///
/// [`ChamferRefusal`]: which number rules a section out (not finite, no size, no corner at a
/// step, a section that would reach the axis).
pub fn chamfer_section(
    chamfer: &EndChamfer,
    margin: f64,
    outside: bool,
) -> Result<ChamferSection, ChamferRefusal> {
    kernel::section::chamfer_section(&convert::end_chamfer(chamfer), margin, outside)
        .map(|section| convert::record_chamfer_section(&section))
        .map_err(convert::record_chamfer_refusal)
}

/// The plane through the axis a chamfer's section is drawn in: the origin of `plane`, x across
/// the shaft at the angle `seam`, y along the axis into the face (the plane's normal times
/// `inward`).
#[must_use]
pub fn chamfer_plane(plane: &Plane, inward: f64, seam: f64) -> Plane {
    record_plane(&kernel::section::chamfer_plane(
        &to_frame(plane),
        inward,
        seam,
    ))
}

#[cfg(test)]
#[path = "shaft_spline_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
