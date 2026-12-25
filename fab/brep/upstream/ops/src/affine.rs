//! Affine maps from an application's numbers, as the matrices [`crate::Body::transform`] and
//! [`crate::curve::transform`] take: rows 0-2 the images of x, y and z, row 3 the translation
//! (`p' = p·A + t`), the fourth column `(0, 0, 0, 1)`. A move, a turn about a line, a scale
//! about a point, a mirror in a plane, one map after another, and the map that undoes one. The maps are the kernel's
//! ([`solidcore::Transform::translation`], [`solidcore::Transform::rotation`],
//! [`solidcore::Transform::uniform_scaling`], [`solidcore::Transform::reflection`],
//! [`solidcore::Transform::concat`], [`solidcore::Transform::inverse`]); ops checks the
//! numbers and passes them on. Beside them, how far a point or a box reaches along a direction
//! ([`distance_along`], [`span_along`]), as the kernel measures it, a placed body's box along a
//! direction ([`extent_along`], [`along_own_axes`]), a placed flat face's offset
//! ([`square_plane_offset`]), whether a forward ray meets a padded box ([`ray_meets_box`]), a
//! point under a map ([`apply_point`]), parallelograms on a plane ([`rect_of_aspect`],
//! [`fit_aspect`], [`offset_quad`], [`parallelogram_point`]), and a direction turned to the
//! sense of another ([`same_sense`]).

use solidcore::geom::affine_fit;
use solidcore::geom::certified::Verdict;
use solidcore::geom::extent3d::Extent3d;
use solidcore::math::AxisRefusal;
use solidcore::{Transform, Vec3};
use solidcore_convert::{record_vec3, vec3 as kernel_vec3};
use solidcore_record::Vec3 as RecordVec3;

use crate::body::REGULAR_RATIO;
use crate::{Error, Result};

/// An affine map in the row-vector convention of [`crate::Body::transform`].
pub type Matrix = [[f64; 4]; 4];

/// Whether every number of `v` is finite.
fn finite(v: &[f64]) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// `v` as the kernel's vector.
fn vec3([x, y, z]: [f64; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}

/// The kernel's map, or [`Error::Argument`] for the numbers it refused.
fn taken(map: solidcore::Result<Transform>) -> Result<Matrix> {
    map.map(|t| t.m).map_err(|_| Error::Argument)
}

/// Signed volume scale, ignoring translation.
pub fn linear_determinant(matrix: &Matrix) -> f64 {
    cad_geom::affine::linear_determinant(matrix)
}

/// Unit direction with the input's sense, even for very large or very small axes.
pub fn directed_unit(axis: [f64; 3]) -> Option<[f64; 3]> {
    cad_geom::affine::directed_unit(axis)
}

/// Point carried by a displacement in the same frame.
pub fn translated_point(point: [f64; 3], by: [f64; 3]) -> [f64; 3] {
    cad_geom::affine::translated_point(point, by)
}

/// Compose the two axis-angle turns in application order.
pub fn compose_turn(
    first: [f64; 3],
    radians: f64,
    world: [f64; 3],
    turn: f64,
) -> Option<([f64; 3], f64)> {
    solidcore::math::compose_turn(vec3(first), radians, vec3(world), turn)
        .map(|(axis, angle)| (axis.to_array(), angle))
}

/// The move by `by`.
///
/// # Errors
/// [`Error::Argument`] for a number not finite.
pub fn translation(by: [f64; 3]) -> Result<Matrix> {
    cad_geom::affine::translation(by).map_err(|_| Error::Argument)
}

/// The turn by `angle` radians, right-handed about `axis`, about the line through `point`
/// along `axis` (any length but none).
///
/// # Errors
/// [`Error::Argument`] for a point, axis or angle not finite, or an axis of no length.
pub fn rotation(point: [f64; 3], axis: [f64; 3], angle: f64) -> Result<Matrix> {
    cad_geom::affine::rotation(point, axis, angle).map_err(|_| Error::Argument)
}

/// Whether a map is a rotation or reflection and a translation, with the caller's
/// axis and homogeneous-entry tolerances. Non-finite maps or invalid tolerances are false.
pub fn is_rigid(matrix: &Matrix, axis_tol: f64, affine_tol: f64) -> bool {
    Transform { m: *matrix }.is_rigid(axis_tol, affine_tol)
}

/// The change between two source placements in a sketch's orthonormal plane frame.
/// Returns none for an unchanged map, a singular source frame, a tilt or an in-plane
/// reflection. A normal translation does not change the projected shape.
pub fn projection_motion(
    seen: &Matrix,
    now: &Matrix,
    origin: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
) -> Option<([[f64; 2]; 2], [f64; 2])> {
    let inverse = Transform { m: *seen }.inverse().ok()?;
    let moved = inverse.concat(&Transform { m: *now });
    let (a, b) = moved.plane_motion(vec3(origin), vec3(x), vec3(y), 1e-9, 1e-12)?;
    Some((a, b.to_array()))
}

/// The orthonormal axes along `x` and in the plane of `x` and `y` (on `y`'s side),
/// using the kernel's [`Transform::orthonormal_frame`]. If `y` is parallel to `x` or has
/// no length, the kernel chooses a perpendicular direction. This restores a unit frame after
/// carrying its axes through a rigid motion.
///
/// # Errors
/// [`Error::Argument`] for non-finite axes or an axis the kernel refuses.
pub fn orthonormal_axes(x: [f64; 3], y: [f64; 3]) -> Result<[[f64; 3]; 2]> {
    if !finite(&x) || !finite(&y) {
        return Err(Error::Argument);
    }
    let [x, y] = Transform::orthonormal_frame(vec3(x), vec3(y)).map_err(|_| Error::Argument)?;
    Ok([[x.x, x.y, x.z], [y.x, y.y, y.z]])
}

/// The axes `x` and `y` of a frame whose normal runs along `d`, through the kernel's
/// [`Transform::frame_axes`]: `x` is the unit cross product of `v`'s part square to `d` with `d`
/// and `y = d × x`, so both are unit and square to `d` within a few ulps, `x × y` runs along `d`,
/// and `y` along `v`'s part square to `d`. Any finite lengths are taken.
///
/// # Errors
/// [`Error::Argument`] for a number not finite, a `d` or `v` of no length, or a `v` whose part
/// square to `d` is no longer than its own rounding ([`solidcore::math::FRAME_LEAN`], 16 ulps):
/// `y` would follow the rounding and not `v`. Past that, `y`'s direction is off `v`'s part square
/// to `d` by about `4ε / sin`; a caller that needs it closer compares that sine itself.
pub fn frame_axes(d: [f64; 3], v: [f64; 3]) -> Result<[[f64; 3]; 2]> {
    cad_geom::affine::frame_axes(d, v).ok_or(Error::Argument)
}

/// A plane's axes `x` and `y` with the coordinates smaller than `noise` dropped, each unit
/// again, through [`Transform::axis_squared_frame`]: a flat face's plane, tilted only by
/// rounding, made exactly square to the world axes it lies along. `None` when the kernel finds
/// nothing sound to give (axes not finite, of no length or parallel once cleaned, or a bad
/// `noise`); the caller keeps its own axes then.
pub fn axis_squared_axes(x: [f64; 3], y: [f64; 3], noise: f64) -> Option<[[f64; 3]; 2]> {
    let [x, y] = Transform::axis_squared_frame(vec3(x), vec3(y), noise)?;
    Some([[x.x, x.y, x.z], [y.x, y.y, y.z]])
}

/// Signed angle about unit `normal`, from unit `start` to unit `end`, in radians.
/// Calls [`Vec3::signed_unit_angle`], including its positive choice for a half turn.
///
/// # Errors
/// [`Error::Refused`] for non-finite, non-unit or non-perpendicular directions,
/// retaining the kernel routine and reason.
pub fn signed_unit_angle(normal: [f64; 3], start: [f64; 3], end: [f64; 3]) -> Result<f64> {
    vec3(normal)
        .signed_unit_angle(vec3(start), vec3(end))
        .map_err(crate::error::status)
}

/// Carry planar axes by a rigid `matrix`, keeping UV scales and keeping square source
/// axes square, through [`Transform::rigid_plane_axes`]. The caller establishes that the
/// matrix is a rigid motion; skew source axes retain their parametrisation.
///
/// # Errors
/// [`Error::Argument`] for axes or a map the kernel refuses.
pub fn rigid_plane_axes(matrix: &Matrix, u: [f64; 3], v: [f64; 3]) -> Result<[[f64; 3]; 2]> {
    let [u, v] = Transform { m: *matrix }
        .rigid_plane_axes(vec3(u), vec3(v))
        .map_err(|_| Error::Argument)?;
    Ok([[u.x, u.y, u.z], [v.x, v.y, v.z]])
}

/// Carry a plane given by its origin and two points through a rigid motion, as an origin
/// and axes, through [`Transform::rigid_plane_through`]. The caller establishes a rigid map.
///
/// # Errors
/// [`Error::Argument`] for coordinates or a map the kernel refuses.
pub fn rigid_plane_through(
    matrix: &Matrix,
    origin: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
) -> Result<([f64; 3], [[f64; 3]; 2])> {
    let (o, [u, v]) = Transform { m: *matrix }
        .rigid_plane_through(vec3(origin), vec3(u), vec3(v))
        .map_err(|_| Error::Argument)?;
    Ok(([o.x, o.y, o.z], [[u.x, u.y, u.z], [v.x, v.y, v.z]]))
}

/// The plane through `origin` with the unit, square axes `x` and `y` brought onto the line
/// through `at` along the unit direction `dir`, through [`solidcore::math::plane_onto_line`]:
/// tilted by the least turn that makes it parallel to the line, then moved along its normal until
/// it holds the line; a plane that already holds it comes back unchanged. The new origin and axes;
/// `None` for a number not finite or a line square to the plane (within
/// [`solidcore::math::PLANE_ONTO_LINE_SQUARE_SIN`] of its normal).
pub fn plane_onto_line(
    origin: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
    at: [f64; 3],
    dir: [f64; 3],
) -> Option<([f64; 3], [[f64; 3]; 2])> {
    let (o, x, y) =
        solidcore::math::plane_onto_line(vec3(origin), vec3(x), vec3(y), vec3(at), vec3(dir))?;
    Some(([o.x, o.y, o.z], [[x.x, x.y, x.z], [y.x, y.y, y.z]]))
}

/// The scale by `factor` in every direction about `centre`, which it keeps.
///
/// # Errors
/// [`Error::Argument`] for a centre not finite, or a factor not finite and positive (a mirror
/// is [`reflection`]).
pub fn scaling(centre: [f64; 3], factor: f64) -> Result<Matrix> {
    if factor.is_nan() || factor <= 0.0 {
        return Err(Error::Argument);
    }
    taken(Transform::uniform_scaling(vec3(centre), factor))
}

/// The mirror in the plane through `origin` square to `normal` (any length but none).
///
/// # Errors
/// [`Error::Argument`] for an origin or normal not finite, or a normal of no length.
pub fn reflection(origin: [f64; 3], normal: [f64; 3]) -> Result<Matrix> {
    taken(Transform::reflection(vec3(origin), vec3(normal)))
}

/// `first`, then `second` (`p·A1 + t1`, then that `·A2 + t2`): steps stacked into one map.
///
/// # Errors
/// [`Error::Argument`] for a map with a number not finite, given or made.
pub fn then(first: &Matrix, second: &Matrix) -> Result<Matrix> {
    cad_geom::affine::then(first, second).map_err(|_| Error::Argument)
}

/// The map that undoes `matrix` (same convention): `then(matrix, inverse(matrix))` is the
/// identity to rounding.
///
/// # Errors
/// [`Error::Argument`] for a matrix [`solidcore::Transform::is_regular`] does not prove regular at
/// [`REGULAR_RATIO`] (as [`crate::Body::transform`] refuses it).
pub fn inverse(matrix: &Matrix) -> Result<Matrix> {
    let map = Transform { m: *matrix };
    if map.is_regular(REGULAR_RATIO) != Verdict::Yes {
        return Err(Error::Argument);
    }
    taken(map.inverse())
}

/// The kernel's inverse of `matrix`, without [`inverse`]'s check that the map is regular first.
pub fn inverse_unchecked(matrix: &Matrix) -> Result<Matrix> {
    taken(Transform { m: *matrix }.inverse())
}

/// The rigid or affine map that takes every source point to its supplied target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// A translation or rotation preserves all pair distances.
    Rigid(Matrix),
    /// A proper affine map includes a non-rigid stretch.
    Affine(Matrix),
}

/// Match ordered points to a proper rigid or affine map, when one fits all the pairs.
pub fn fit_between(from: &[RecordVec3], to: &[RecordVec3]) -> Option<Fit> {
    if from.len() != to.len() {
        return None;
    }
    let pairs = from
        .iter()
        .zip(to)
        .map(|(&p, &q)| (kernel_vec3(p), kernel_vec3(q)));
    Some(match affine_fit::between(pairs)? {
        affine_fit::Fit::Rigid(map) => Fit::Rigid(map.m),
        affine_fit::Fit::Affine(map) => Fit::Affine(map.m),
    })
}

/// Rotate about the line through `origin`, then translate, with editor axis tolerances.
pub fn rigid_motion(
    translation: RecordVec3,
    origin: RecordVec3,
    axis: RecordVec3,
    angle: f64,
) -> Result<Matrix> {
    affine_fit::rigid_motion(
        kernel_vec3(translation),
        kernel_vec3(origin),
        kernel_vec3(axis),
        angle,
        1e-12,
    )
    .map(|map| map.m)
    .ok_or(Error::Argument)
}

/// Check the axes of a proper orthonormal frame at a caller's tolerance.
pub fn proper_axes(axes: [RecordVec3; 3], tolerance: f64) -> bool {
    affine_fit::proper_axes(axes.map(kernel_vec3), tolerance)
}

/// Orthonormalise the first two directions of an affine image of a frame.
pub fn mapped_axes(matrix: &Matrix, axes: [RecordVec3; 3]) -> Option<[RecordVec3; 3]> {
    affine_fit::mapped_axes(&Transform { m: *matrix }, axes.map(kernel_vec3))
        .map(|axes| axes.map(record_vec3))
}

/// Build a frame's matrix from its supplied axes and origin.
pub fn from_frame(origin: RecordVec3, axes: [RecordVec3; 3]) -> Matrix {
    affine_fit::from_frame(kernel_vec3(origin), axes.map(kernel_vec3)).m
}

/// Map a point using a qualified affine matrix.
pub fn point(matrix: &Matrix, point: RecordVec3) -> RecordVec3 {
    let map = Transform { m: *matrix };
    record_vec3(affine_fit::point(&map, kernel_vec3(point)))
}

/// Map a displacement using a qualified affine matrix.
pub fn vector(matrix: &Matrix, vector: RecordVec3) -> RecordVec3 {
    record_vec3(affine_fit::vector(
        &Transform { m: *matrix },
        kernel_vec3(vector),
    ))
}

/// Resolve a vector's components in a qualified orthonormal frame.
pub fn frame_vector(axes: [RecordVec3; 3], vector: RecordVec3) -> RecordVec3 {
    record_vec3(affine_fit::frame_vector(
        axes.map(kernel_vec3),
        kernel_vec3(vector),
    ))
}

/// Resolve a point relative to a qualified orthonormal frame and its origin.
pub fn frame_point(origin: RecordVec3, axes: [RecordVec3; 3], point: RecordVec3) -> RecordVec3 {
    record_vec3(affine_fit::frame_point(
        kernel_vec3(origin),
        axes.map(kernel_vec3),
        kernel_vec3(point),
    ))
}

/// Express a line's point and direction in the local coordinates of a frame that maps
/// local coordinates to world coordinates. The kernel applies translation only to the point.
/// # Errors
/// Returns an argument error for an invalid frame or a non-finite mapped coordinate.
pub fn line_in_frame(
    frame: &Matrix,
    origin: [f64; 3],
    direction: [f64; 3],
) -> Result<([f64; 3], [f64; 3])> {
    let map = Transform { m: inverse(frame)? };
    let (origin, direction) = map.transform_line(vec3(origin), vec3(direction));
    let origin = [origin.x, origin.y, origin.z];
    let direction = [direction.x, direction.y, direction.z];
    if !finite(&origin) || !finite(&direction) {
        return Err(Error::Argument);
    }
    Ok((origin, direction))
}

/// Orient an undirected axis by its largest component.
pub fn canonical_axis_direction(direction: [f64; 3]) -> [f64; 3] {
    vec3(direction).canonical_axis_direction().to_array()
}

/// The unit direction of an undirected axis, oriented by its largest component as
/// [`canonical_axis_direction`] orients it. `None` for a direction no longer than
/// `min_length` or one that is not finite.
#[must_use]
pub fn unit_axis_direction(direction: [f64; 3], min_length: f64) -> Option<[f64; 3]> {
    vec3(direction)
        .unit_axis_direction(min_length)
        .map(Vec3::to_array)
}

/// Carry a definition's axis into world coordinates, orient it there, and express it in the
/// authoring frame using the supplied world-to-author map.
/// # Errors
/// Returns an argument error for coordinates or a direction the kernel refuses.
pub fn placed_axis(
    definition_to_world: &Matrix,
    world_to_author: &Matrix,
    origin: [f64; 3],
    direction: [f64; 3],
) -> Result<([f64; 3], [f64; 3])> {
    let (origin, direction) = (Transform {
        m: *definition_to_world,
    })
    .transform_canonical_axis(vec3(origin), vec3(direction))
    .map_err(|_| Error::Argument)?;
    let (origin, direction) = (Transform {
        m: *world_to_author,
    })
    .transform_line(origin, direction);
    let (origin, direction) = (origin.to_array(), direction.to_array());
    if !finite(&origin) || !finite(&direction) {
        return Err(Error::Argument);
    }
    Ok((origin, direction))
}

/// How far `point` stands from `origin` along `direction`: the dot product of `point - origin`
/// with `direction`, which is as many lengths as `direction` is long (a unit direction gives
/// the distance itself). Negative behind `origin`.
pub fn distance_along(origin: [f64; 3], direction: [f64; 3], point: [f64; 3]) -> f64 {
    cad_geom::affine::distance_along(origin, direction, point)
}

/// `point` under `matrix` (the row-vector convention above: `p·A + t`), through
/// [`Transform::transform_points`].
pub fn apply_point(matrix: &Matrix, point: [f64; 3]) -> [f64; 3] {
    cad_geom::affine::apply_point(matrix, point)
}

/// The translation that brings `from` to `to`.
///
/// # Errors
/// [`Error::Argument`] for a displacement that is not finite.
pub fn translation_between(from: [f64; 3], to: [f64; 3]) -> Result<Matrix> {
    cad_geom::affine::translation_between(from, to).map_err(|_| Error::Argument)
}

/// The corners of a parallelogram on a plane, in that plane's coordinates, through
/// [`solidcore::math::rect_of_aspect`]: its bottom edge from `bl` to `br`, its top-left corner
/// `top_left` when it may stretch, else `aspect` (height over width) times as high as wide with
/// its top on the left of the bottom edge. Bottom-left, bottom-right, top-right, top-left;
/// `None` for corners that give no area.
pub fn rect_of_aspect(
    bl: [f64; 2],
    br: [f64; 2],
    top_left: Option<[f64; 2]>,
    aspect: f64,
) -> Option<[[f64; 2]; 4]> {
    let on = |[x, y]: [f64; 2]| Vec3::new(x, y, 0.0);
    let corners = solidcore::math::rect_of_aspect(
        on(bl),
        on(br),
        top_left.map(on),
        Vec3::new(0.0, 0.0, 1.0),
        aspect,
    )?;
    Some(corners.map(|p| [p.x, p.y]))
}

/// An axis-aligned rectangle corner from the kernel's [`solidcore::math::rectangle_corner`].
/// Sizes are full side lengths; a single size defines a square, and two sizes override it.
/// Normal rectangles may have a collapsed extent during placement. Returns `None` for invalid
/// sizes, non-finite or overflowing numbers, or a collapsed square.
pub fn rectangle_corner(
    a: [f64; 2],
    h: [f64; 2],
    centered: bool,
    square: bool,
    width: Option<f64>,
    height: Option<f64>,
) -> Option<[f64; 2]> {
    solidcore::math::rectangle_corner(a, h, centered, square, width, height)
}

/// A rectangle's base length and signed perpendicular cursor height, through
/// [`solidcore::math::rectangle_three_point_dimensions`]. A zero height is valid; a zero base,
/// non-finite input or overflowing arithmetic returns `None`.
pub fn rectangle_three_point_dimensions(
    a: [f64; 2],
    b: [f64; 2],
    h: [f64; 2],
) -> Option<(f64, f64)> {
    solidcore::math::rectangle_three_point_dimensions(a, b, h)
}

/// The four corners on an edge and the cursor's side, through
/// [`solidcore::math::rectangle_three_point`]. A square keeps the first edge's length;
/// otherwise the cursor sets the perpendicular height. `None` for collapsed or bad geometry.
pub fn rectangle_three_point(
    a: [f64; 2],
    b: [f64; 2],
    h: [f64; 2],
    square: bool,
) -> Option<[[f64; 2]; 4]> {
    solidcore::math::rectangle_three_point(a, b, h, square)
}

/// How a rectangle `aspect` (height over width) times as high as wide fits a frame pinned at `bl`,
/// `br` and `tl`, through [`solidcore::math::fit_aspect`]: its width, and whether the frame
/// stretches it. `None` for a frame with no area.
pub fn fit_aspect(bl: [f64; 3], br: [f64; 3], tl: [f64; 3], aspect: f64) -> Option<(f64, bool)> {
    solidcore::math::fit_aspect(vec3(bl), vec3(br), vec3(tl), aspect)
}

/// A quad's unit normal, its corners moved along that normal and its corners moved against it,
/// as [`offset_quad`] returns them.
pub type OffsetQuad = ([f64; 3], [[f64; 3]; 4], [[f64; 3]; 4]);

/// A quad offset `lift` from its own plane on both sides, through
/// [`solidcore::math::offset_quad`]: the quad's unit normal (bottom edge cross left edge), its
/// corners moved `lift` along that normal and its corners moved `lift` against it. `None` for
/// numbers not finite or corners with no area.
pub fn offset_quad(corners: [[f64; 3]; 4], lift: f64) -> Option<OffsetQuad> {
    let (n, front, back) = solidcore::math::offset_quad(corners.map(vec3), lift)?;
    let arr = |p: Vec3| [p.x, p.y, p.z];
    Some((arr(n), front.map(arr), back.map(arr)))
}

/// The point `s` along the edge `u` and `t` along the edge `v` of the parallelogram with a
/// corner at `corner`, through [`solidcore::math::parallelogram_point`].
pub fn parallelogram_point(corner: [f64; 3], u: [f64; 3], v: [f64; 3], s: f64, t: f64) -> [f64; 3] {
    let p = solidcore::math::parallelogram_point(vec3(corner), vec3(u), vec3(v), s, t);
    [p.x, p.y, p.z]
}

/// How far the box from `min` to `max` (a body's box, say) reaches from `origin` along
/// `direction`, `[low, high]`: the least and the greatest [`distance_along`] of its points,
/// through [`Extent3d::span_along`].
///
/// # Errors
/// [`Error::Argument`] for a number not finite, or a reach not.
pub fn span_along(
    min: [f64; 3],
    max: [f64; 3],
    origin: [f64; 3],
    direction: [f64; 3],
) -> Result<[f64; 2]> {
    if !finite(&min) || !finite(&max) || !finite(&origin) || !finite(&direction) {
        return Err(Error::Argument);
    }
    let span = Extent3d::from_bounds(min[0], min[1], min[2], max[0], max[1], max[2])
        .span_along(vec3(origin), vec3(direction));
    if !finite(&span) {
        return Err(Error::Argument);
    }
    Ok(span)
}

/// The operation name of the refusals of [`extent_along`], [`along_own_axes`] and
/// [`square_plane_offset`].
const OP_AXIS: &str = "affine";

/// The reason of [`Error::Refused`] for a number not finite.
pub const REFUSED_NOT_FINITE: &str = "a number is not finite";
/// The reason of [`Error::Refused`] for an axis with no direction.
pub const REFUSED_ZERO_AXIS: &str = "the axis is zero";
/// The reason of [`Error::Refused`] for a placement that flattens space.
pub const REFUSED_FLAT_MAP: &str = "the placement flattens space";

/// The refusal as ops states it.
fn refused(why: AxisRefusal) -> Error {
    let reason = match why {
        AxisRefusal::NotFinite => REFUSED_NOT_FINITE,
        AxisRefusal::ZeroAxis => REFUSED_ZERO_AXIS,
        AxisRefusal::FlatMap => REFUSED_FLAT_MAP,
    };
    Error::Refused {
        operation: OP_AXIS,
        reason,
    }
}

/// How far the box from `min` to `max` (a body's own box) reaches along `axis`, a direction of
/// the outer frame (any length), once the body is placed by `placement`: the kernel's
/// [`solidcore::math::box_extent_along`]. Tight when `axis` runs along one of the body's own
/// axes ([`along_own_axes`]).
///
/// # Errors
/// [`Error::Refused`] with [`REFUSED_NOT_FINITE`] for a number not finite, [`REFUSED_ZERO_AXIS`]
/// for a zero `axis`, [`REFUSED_FLAT_MAP`] for a `placement` that flattens space.
pub fn extent_along(
    min: [f64; 3],
    max: [f64; 3],
    placement: &Matrix,
    axis: [f64; 3],
) -> Result<f64> {
    solidcore::math::box_extent_along(
        vec3(min),
        vec3(max),
        &Transform { m: *placement },
        vec3(axis),
    )
    .map_err(refused)
}

/// Whether `axis`, a direction of the outer frame, runs along one of the own axes of a body placed
/// by `placement`, through [`solidcore::math::axis_along_own_axes`].
///
/// # Errors
/// As [`extent_along`].
pub fn along_own_axes(placement: &Matrix, axis: [f64; 3]) -> Result<bool> {
    solidcore::math::axis_along_own_axes(&Transform { m: *placement }, vec3(axis)).map_err(refused)
}

/// Where a flat face (through `origin`, normal `normal`, in a body's own frame) of a body placed
/// by `placement` cuts `axis`, if square to it: `Some` of its offset along the unit `axis` from
/// the outer origin, `None` when it is not square to `axis` (or `origin` or `normal` is not
/// finite or the placed normal has no direction), through
/// [`solidcore::math::plane_offset_square_to`].
///
/// # Errors
/// As [`extent_along`], less the flat placement (it is not inverted).
pub fn square_plane_offset(
    placement: &Matrix,
    origin: [f64; 3],
    normal: [f64; 3],
    axis: [f64; 3],
) -> Result<Option<f64>> {
    solidcore::math::plane_offset_square_to(
        &Transform { m: *placement },
        vec3(origin),
        vec3(normal),
        vec3(axis),
    )
    .map_err(refused)
}

/// Whether the forward ray from `origin` along `direction` (`t >= 0`) meets the box from `min` to
/// `max` inflated by a conservative margin derived from its size and `tolerance`, through
/// [`Extent3d::meets_ray`]. Conservative on non-finite inputs (returns `true`).
#[must_use]
pub fn ray_meets_box(
    min: [f64; 3],
    max: [f64; 3],
    origin: [f64; 3],
    direction: [f64; 3],
    tolerance: f64,
) -> bool {
    let [min_x, min_y, min_z] = min;
    let [max_x, max_y, max_z] = max;
    Extent3d::from_bounds(min_x, min_y, min_z, max_x, max_y, max_z).meets_ray(
        vec3(origin),
        vec3(direction),
        tolerance,
    )
}

/// Whether `point` may lie within `reach` of a point the box from `min` to `max` holds up to the
/// rounding of working it out, through [`Extent3d::may_reach_point`]: `false` only when it lies
/// farther than that, with a margin for rounding, on some axis. Conservative (`true`) on an empty
/// box, numbers that are not finite, a negative `reach` and huge coordinates.
#[must_use]
pub fn point_may_reach_box(min: [f64; 3], max: [f64; 3], point: [f64; 3], reach: f64) -> bool {
    let [min_x, min_y, min_z] = min;
    let [max_x, max_y, max_z] = max;
    Extent3d::from_bounds(min_x, min_y, min_z, max_x, max_y, max_z)
        .may_reach_point(vec3(point), reach)
}

/// Where the forward ray from `origin` along `direction` enters the box from `min` to `max`,
/// inflated as [`ray_meets_box`] inflates it, through [`Extent3d::ray_entry`]: the distance
/// along the ray (whatever the length of `direction`), 0 from inside, `None` exactly where
/// [`ray_meets_box`] is `false`. No hit on what the box bounds is nearer, so a caller can fire
/// at boxes nearest entry first and stop at one that starts beyond its nearest hit.
/// Conservative on non-finite inputs (`Some(0.0)`).
#[must_use]
pub fn ray_box_entry(
    min: [f64; 3],
    max: [f64; 3],
    origin: [f64; 3],
    direction: [f64; 3],
    tolerance: f64,
) -> Option<f64> {
    let [min_x, min_y, min_z] = min;
    let [max_x, max_y, max_z] = max;
    Extent3d::from_bounds(min_x, min_y, min_z, max_x, max_y, max_z).ray_entry(
        vec3(origin),
        vec3(direction),
        tolerance,
    )
}

/// The axis-aligned box around the corners of the box `lo`..`hi` moved by `matrix`, through
/// [`Transform::transformed_box`]: it holds the moved box, a little larger for a turn. An empty box
/// (`lo` above `hi` on an axis) comes back as it is.
///
/// # Errors
/// [`Error::Argument`] for a matrix with a number not finite, a NaN bound (an empty box's
/// too), or a corner of a non-empty box that is not finite or does not map to finite numbers.
pub fn transformed_box(
    matrix: &Matrix,
    lo: [f64; 3],
    hi: [f64; 3],
) -> Result<([f64; 3], [f64; 3])> {
    if !finite(matrix.as_flattened()) || lo.iter().chain(&hi).any(|v| v.is_nan()) {
        return Err(Error::Argument);
    }
    if lo.iter().zip(&hi).any(|(l, h)| l > h) {
        return Ok((lo, hi));
    }
    if !finite(&lo) || !finite(&hi) {
        return Err(Error::Argument);
    }
    let (a, b) = Transform { m: *matrix }.transformed_box(vec3(lo), vec3(hi));
    let (a, b) = ([a.x, a.y, a.z], [b.x, b.y, b.z]);
    if !finite(&a) || !finite(&b) {
        return Err(Error::Argument);
    }
    Ok((a, b))
}

/// How far the turn in `matrix` (its rows 0 to 2; a translation in it is ignored) moves the
/// point `pivot` that it is about, as the move to add to the turn about the origin to make it
/// the turn about `pivot`, through [`Transform::pivot_displacement`].
///
/// # Errors
/// [`Error::Argument`] for a matrix or pivot with a number not finite, or a displacement not.
pub fn pivot_displacement(matrix: &Matrix, pivot: [f64; 3]) -> Result<[f64; 3]> {
    if !finite(matrix.as_flattened()) || !finite(&pivot) {
        return Err(Error::Argument);
    }
    let d = Transform { m: *matrix }.pivot_displacement(vec3(pivot));
    let d = [d.x, d.y, d.z];
    if !finite(&d) {
        return Err(Error::Argument);
    }
    Ok(d)
}

/// Cosine of the angle between two directions ([`cad_geom::affine::direction_cosine`]).
pub fn direction_cosine(a: [f64; 3], b: [f64; 3]) -> Option<f64> {
    cad_geom::affine::direction_cosine(a, b)
}

/// `direction`, reversed when it points more than a right angle away from `like`, through
/// [`Vec3::with_sense_of`]: a line's direction given the sense of another (a turn about an edge
/// found again keeps the sense it was picked with). `None` when either has no length or a
/// number not finite.
pub fn same_sense(direction: [f64; 3], like: [f64; 3]) -> Option<[f64; 3]> {
    let d = vec3(direction).with_sense_of(vec3(like))?;
    Some([d.x, d.y, d.z])
}

/// The least turn taking direction `from` onto `to`: the unit axis it turns about, along `from` ×
/// `to`, and its angle, 0 to pi. Where they are parallel or opposite (the cross product no longer
/// than 1e-9) the axis is one square to `from`, so a half turn about it reverses `from`. `None`
/// when either has no length or a number not finite.
pub fn turn_between(from: [f64; 3], to: [f64; 3]) -> Option<([f64; 3], f64)> {
    let (axis, angle) = vec3(from).least_turn_to(vec3(to))?;
    Some(([axis.x, axis.y, axis.z], angle))
}

/// Express a planar point in units of an axis-aligned chord, with its nose at x = 0, through the
/// kernel's [`solidcore::prism::transform::chord_coordinates`].
///
/// # Errors
/// [`crate::Error::Refused`] for a non-finite input, invalid chord or non-finite result.
pub fn chord_coordinates(
    point: solidcore_record::Vec2,
    leading_x: f64,
    trailing_x: f64,
) -> Result<solidcore_record::Vec2> {
    solidcore::prism::transform::chord_coordinates(
        solidcore_convert::vec2(point),
        leading_x,
        trailing_x,
    )
    .map(solidcore_convert::record_vec2)
    .map_err(crate::error::status)
}

#[cfg(test)]
#[path = "affine_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
