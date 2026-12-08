//! Where a plane touches a cylindrical wall, outside or a bore, and the frame a profile wraps
//! onto it in ([`solidcore::surface::cylinder_wall`]).

pub use solidcore::surface::cylinder_wall::WallFrame;

/// The frame of the plane with unit `normal`, through the point `w` from a point of the axis
/// (unit direction `axis`), on the wall of radius `radius` ([`solidcore::surface::cylinder_wall::wall_frame`]);
/// `None` unless the plane is parallel to the axis and touches the wall. An exterior wall needs
/// the normal pointing away from the axis; a bore takes either side.
#[must_use]
pub fn wall_frame(
    normal: [f64; 3],
    w: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    convex: bool,
    tol: f64,
) -> Option<WallFrame> {
    solidcore::surface::cylinder_wall::wall_frame(normal, w, axis, radius, convex, tol)
}

/// The height of `p` above `o` along the unit direction `axis` ([`solidcore::surface::cylinder_wall::height_along`]).
#[must_use]
pub fn height_along(p: [f64; 3], o: [f64; 3], axis: [f64; 3]) -> f64 {
    solidcore::surface::cylinder_wall::height_along(p, o, axis)
}

/// The angle of `p` about the axis through `o`, from `radial` towards `tangent`
/// ([`solidcore::surface::cylinder_wall::angle_about`]).
#[must_use]
pub fn angle_about(
    p: [f64; 3],
    o: [f64; 3],
    axis: [f64; 3],
    radial: [f64; 3],
    tangent: [f64; 3],
) -> f64 {
    solidcore::surface::cylinder_wall::angle_about(p, o, axis, radial, tangent)
}

/// Whether the line from `a` to `b` runs along `axis`, refused for an `axis` that is no direction
/// ([`solidcore::surface::cylinder_wall::line_along_axis`]).
///
/// # Errors
/// When `axis` is zero or not finite.
pub fn line_along_axis(
    a: [f64; 3],
    b: [f64; 3],
    axis: [f64; 3],
    tol: f64,
) -> Result<bool, &'static str> {
    solidcore::surface::cylinder_wall::line_along_axis(a, b, axis, tol)
}

/// Whether the circle of `radius` with this frame is the wall's circle of radius `r` round the axis
/// ([`solidcore::surface::cylinder_wall::circle_round_axis`]).
#[must_use]
pub fn circle_round_axis(
    origin: [f64; 3],
    x_axis: [f64; 3],
    y_axis: [f64; 3],
    radius: f64,
    o: [f64; 3],
    axis: [f64; 3],
    r: f64,
) -> bool {
    solidcore::surface::cylinder_wall::circle_round_axis(origin, x_axis, y_axis, radius, o, axis, r)
}

/// The cosine `[zc, p, q]` an ellipse across a wall unrolls to, `None` if it is not a plane's cut
/// across the wall ([`solidcore::surface::cylinder_wall::ellipse_on_wall`]).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn ellipse_on_wall(
    origin: [f64; 3],
    x_axis: [f64; 3],
    y_axis: [f64; 3],
    radii: [f64; 2],
    o: [f64; 3],
    axis: [f64; 3],
    radial: [f64; 3],
    tangent: [f64; 3],
    r: f64,
) -> Option<[f64; 3]> {
    solidcore::surface::cylinder_wall::ellipse_on_wall(
        origin, x_axis, y_axis, radii, o, axis, radial, tangent, r,
    )
}

/// The box `[x_low, x_high, y_low, y_high]` round an unrolled cosine
/// ([`solidcore::surface::cylinder_wall::wave_bounds`]).
#[must_use]
pub fn wave_bounds(xa: f64, xb: f64, r: f64, zc: f64, p: f64, q: f64) -> [f64; 4] {
    solidcore::surface::cylinder_wall::wave_bounds(xa, xb, r, zc, p, q)
}

#[cfg(test)]
#[path = "cylinder_wall_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
