//! A mid-sheet's plane geometry for an application ([`solidcore::surface::mid_sheet`]): whether
//! points lie inside a thin wall (a face no wider than the wall is its rim), a planar polygon's
//! area, a point dropped onto a plane, a point's coordinates in a plane frame and back, and what
//! is left of planar regions with their narrow parts worn away. Ops converts the arrays and
//! sequences the region booleans; the kernel computes.

use solidcore::surface::face_pair::OutwardPlane as KernelPlane;
use solidcore::surface::mid_sheet::{
    eroding_copies as kernel_eroding_copies, from_frame as kernel_from_frame,
    in_frame as kernel_in_frame, onto_plane as kernel_onto_plane,
    polygon_area as kernel_polygon_area, wall_holds as kernel_wall_holds, Frame as KernelFrame,
    Wall as KernelWall,
};
use solidcore::Vec3;

use solidcore_convert as convert;
use solidcore_record::Region2;

use crate::boolean::BooleanOp;
use crate::face_pair::OutwardPlane;
use crate::prism::planar_regions_boolean;
use crate::session::{run, Answer};
use crate::Result;

/// Plane coordinates are no refusal.
impl Answer for [f64; 2] {}

/// A thin wall, as two faces that face each other bound it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wall {
    /// The slab behind `face` (its outward normal points out of the wall), `thickness` deep.
    Flat {
        /// The wall's first face.
        face: OutwardPlane,
        /// The distance to the other face (positive).
        thickness: f64,
    },
    /// The wedge behind both faces of a drafted wall (each outward normal points out of it).
    Drafted {
        /// The wall's first face.
        first: OutwardPlane,
        /// The wall's second face.
        second: OutwardPlane,
    },
    /// The shell between two radii about one axis.
    Round {
        /// A point on the axis.
        axis_point: [f64; 3],
        /// The axis direction (any nonzero length).
        axis: [f64; 3],
        /// The inner face's radius.
        inner: f64,
        /// The outer face's radius.
        outer: f64,
    },
}

/// A plane frame: an origin and two unit axes at right angles in the plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The frame's origin.
    pub origin: [f64; 3],
    /// The first axis (unit length).
    pub x: [f64; 3],
    /// The second axis (unit length, at right angles to `x`).
    pub y: [f64; 3],
}

fn vec(a: [f64; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

fn array(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn plane(p: &OutwardPlane) -> KernelPlane {
    KernelPlane {
        point: vec(p.point),
        outward: vec(p.outward),
    }
}

fn frame(f: &Frame) -> KernelFrame {
    KernelFrame {
        origin: vec(f.origin),
        x: vec(f.x),
        y: vec(f.y),
    }
}

/// Whether every one of `points` lies in `wall`, within `slack`. True for no points.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a wall, point or slack that is not finite,
/// a negative slack, a thickness or radius that is not positive, radii in the wrong order, a
/// normal or axis of zero length, or too many points.
pub fn wall_holds(wall: &Wall, points: &[[f64; 3]], slack: f64) -> Result<bool> {
    let wall = match *wall {
        Wall::Flat { face, thickness } => KernelWall::Flat {
            face: plane(&face),
            thickness,
        },
        Wall::Drafted { first, second } => KernelWall::Drafted {
            first: plane(&first),
            second: plane(&second),
        },
        Wall::Round {
            axis_point,
            axis,
            inner,
            outer,
        } => KernelWall::Round {
            axis_point: vec(axis_point),
            axis: vec(axis),
            inner,
            outer,
        },
    };
    let points: Vec<Vec3> = points.iter().copied().map(vec).collect();
    run("mid_sheet::wall_holds", |_| {
        kernel_wall_holds(&wall, &points, slack)
    })
}

/// What is left of `regions` with their narrow parts worn away: what nine copies of them share,
/// the regions themselves and eight moved half of `width` (mm) in directions 45° apart
/// ([`solidcore::surface::mid_sheet::eroding_copies`]), by exact region booleans at `tolerance`
/// ([`planar_regions_boolean`]). Never empty when a part is wider than `width`; empty when every
/// part is a straight strip no wider than about 0.92 × `width`. A narrow part that bends or
/// branches may leave some area: the answer errs toward keeping. Empty for no regions.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a `width` that is not finite or not positive;
/// as [`planar_regions_boolean`] for the regions and `tolerance`.
pub fn eroded(regions: &[Region2], width: f64, tolerance: f64) -> Result<Vec<Region2>> {
    if regions.is_empty() {
        return Ok(Vec::new());
    }
    let kernel: Vec<_> = regions.iter().map(convert::region2).collect();
    let copies = run("mid_sheet::eroded", |_| {
        Ok(Copies(
            kernel_eroding_copies(&kernel, width)?
                .iter()
                .map(|c| c.iter().map(convert::record_region2).collect())
                .collect(),
        ))
    })?
    .0;
    let mut common: Option<Vec<Region2>> = None;
    for copy in copies {
        let next = match common {
            None => copy,
            Some(c) => planar_regions_boolean(&c, &copy, BooleanOp::Intersect, tolerance)?,
        };
        if next.is_empty() {
            return Ok(next);
        }
        common = Some(next);
    }
    Ok(common.unwrap_or_default())
}

/// The moved copies, as the kernel gives them.
struct Copies(Vec<Vec<Region2>>);
impl Answer for Copies {}

/// The area of the planar polygon through `corners` in order; zero for fewer than three.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a corner that is not finite, or too many.
pub fn polygon_area(corners: &[[f64; 3]]) -> Result<f64> {
    let corners: Vec<Vec3> = corners.iter().copied().map(vec).collect();
    run("mid_sheet::polygon_area", |_| kernel_polygon_area(&corners))
}

/// `point` dropped onto `plane` along its normal.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a point or plane that is not finite, or a
/// normal of zero length.
pub fn onto_plane(on: &OutwardPlane, point: [f64; 3]) -> Result<[f64; 3]> {
    run("mid_sheet::onto_plane", |_| {
        Ok(array(kernel_onto_plane(&plane(on), vec(point))?))
    })
}

/// `point`'s coordinates in `f`.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a point or frame that is not finite.
pub fn in_frame(f: &Frame, point: [f64; 3]) -> Result<[f64; 2]> {
    run("mid_sheet::in_frame", |_| {
        kernel_in_frame(&frame(f), vec(point))
    })
}

/// The point at coordinates `uv` of `f`.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of coordinates or a frame that are not finite.
pub fn from_frame(f: &Frame, uv: [f64; 2]) -> Result<[f64; 3]> {
    run("mid_sheet::from_frame", |_| {
        Ok(array(kernel_from_frame(&frame(f), uv)?))
    })
}

#[cfg(test)]
#[path = "mid_sheet_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
