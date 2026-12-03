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

#[cfg(test)]
#[path = "cylinder_wall_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
