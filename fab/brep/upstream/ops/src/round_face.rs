//! What a body has on and past a round face of it: how far the body reaches in a seat's frame,
//! what lies past an end of the face, the largest radius it reaches over a stretch, whether the
//! stretch beside an end is empty, whether the face is a whole band, and the block a face grown on
//! its own stretch of the body is cut out with.
//!
//! A recipe of kernel calls (`solidcore::teeth::round_face`): the kernel gives the map into the
//! seat's frame and the size of every probe, and reads the answers; this module converts the seat
//! ([`solidcore_convert::round_face`]), makes each probe (a ring or a disc extruded over its
//! stretch, [`crate::prism::extrude_planar_regions`]), intersects it with a copy of the body
//! ([`crate::boolean::boolean`]), moves the piece into the seat's frame
//! ([`crate::Body::transform`]) and hands its exact box ([`crate::Body::bounds`]) back. It computes
//! no geometric quantity. The body is only read: every probe meets a copy.
//!
//! A seat is the record's [`SeatFrame`] with the round face's radius beside it.

use solidcore::teeth::round_face as kernel;
use solidcore::teeth::seat::SeatFrame as KernelSeat;
use solidcore_convert::record_plane;
use solidcore_convert::round_face as convert;
use solidcore_record::round_face::{End, Extent, GrowBlock, RoundFaceRefusal};
use solidcore_record::shaft_spline::SeatFrame;
use solidcore_record::{Loop2, Region2, Vec2};

use crate::boolean::{boolean, BooleanOp};
use crate::prism::extrude_planar_regions;
use crate::{Body, Result};

/// How many points along an edge held as a curve other than a circle or a line the band reading
/// takes.
pub const BAND_EDGE_POINTS: usize = 24;

/// The map into the seat's frame, as [`Body::transform`] takes it.
type Matrix = [[f64; 4]; 4];

/// The exact box of a copy of `body` moved by `into`.
fn moved_bounds(body: &Body, into: &Matrix) -> Result<([f64; 3], [f64; 3])> {
    let moved = body.copy()?;
    moved.transform(into)?;
    moved.bounds()
}

/// What of `body` lies within the probe's ring over its stretch, as the box of the piece in the
/// frame `into` maps to; `None` where nothing does.
fn piece(
    body: &Body,
    into: &Matrix,
    probe: &kernel::Probe,
) -> Result<Option<([f64; 3], [f64; 3])>> {
    let region = Region2 {
        outer: Loop2::circle(Vec2::ZERO, probe.outer),
        holes: probe
            .inner
            .map(|inner| Loop2::circle(Vec2::ZERO, inner))
            .into_iter()
            .collect(),
    };
    let tool =
        extrude_planar_regions(&record_plane(&probe.plane), &[region], probe.from, probe.to)?;
    let Some(part) = boolean(body.copy()?, tool, BooleanOp::Intersect)? else {
        return Ok(None);
    };
    part.transform(into)?;
    part.bounds().map(Some)
}

/// The kernel's probe answered on `body`.
fn met(body: &Body, into: &Matrix, probe: &kernel::Probe) -> kernel::Met {
    match piece(body, into, probe) {
        Ok(Some((min, max))) => kernel::Met::Piece { min, max },
        Ok(None) => kernel::Met::Nothing,
        Err(_) => kernel::Met::Unread,
    }
}

/// A seat as the kernel's, the map into its frame and a body's extent there.
type Seated = (KernelSeat, Matrix, kernel::Extent);

/// The seat as the kernel's, with the map into its frame and the body's extent there.
fn seated(body: &Body, seat: &SeatFrame) -> std::result::Result<Seated, RoundFaceRefusal> {
    let seat = convert::seat_frame(seat);
    let into = kernel::into_seat(&seat).map_err(convert::record_refusal)?;
    let (min, max) = moved_bounds(body, &into).map_err(|_| RoundFaceRefusal::Extent)?;
    let extent = kernel::extent(&seat, min, max).map_err(convert::record_refusal)?;
    Ok((seat, into, extent))
}

/// How far `body` reaches in the seat's frame, exactly: how far it reaches from the free end into
/// the face (the least, below zero where it runs on past the free end, and the most), and the
/// most it reaches from the axis along the frame's two cross directions (a round body's radius).
/// The body is moved into the frame first (a rigid motion, which keeps it exact), so a shaft that
/// lies askew to the world axes is measured as truly as one along them.
///
/// # Errors
///
/// [`RoundFaceRefusal::Seat`] for a seat with no frame; [`RoundFaceRefusal::Extent`] where the
/// body's box in the frame could not be read.
pub fn extent_in(body: &Body, seat: &SeatFrame) -> std::result::Result<Extent, RoundFaceRefusal> {
    seated(body, seat).map(|(_, _, extent)| convert::record_extent(&extent))
}

/// What lies past the seat's free end of a round face of radius `radius` of `body` (a `bore`'s
/// wall, else the outside of a shaft), read off the exact body; `reach` is the radius the cuts
/// reach (the bottoms of a shaft's tooth spaces, of a hub's in a bore). For the far end, the seat
/// seen from there ([`far_end`]). An end the body cannot be read past is shut: the cuts stop at it.
#[must_use]
pub fn past_end(body: &Body, seat: &SeatFrame, radius: f64, bore: bool, reach: f64) -> End {
    let (seat, into, extent) = match seated(body, seat) {
        Ok((seat, into, extent)) => (seat, Some(into), Some(extent)),
        Err(_) => (convert::seat_frame(seat), None, None),
    };
    let mut probe = |p: &kernel::Probe| match &into {
        Some(into) => met(body, into, p),
        None => kernel::Met::Unread,
    };
    convert::record_end(&kernel::past_end(
        &seat, radius, bore, reach, extent, &mut probe,
    ))
}

/// The largest radius `body` reaches in the stretch `from`..`to` (measured from the seat's free
/// end into a face of radius `radius`) outside the radius `above`; `above` itself where it has
/// nothing there. From the exact body: what a ring over the stretch meets, and that piece's exact
/// box.
///
/// # Errors
///
/// [`RoundFaceRefusal`]: the seat has no frame, a number is not one, or the body or what the ring
/// meets could not be read. A reading that could not be made is never taken as nothing standing
/// there.
pub fn stands_over(
    body: &Body,
    seat: &SeatFrame,
    radius: f64,
    above: f64,
    from: f64,
    to: f64,
) -> std::result::Result<f64, RoundFaceRefusal> {
    let (seat, into, extent) = seated(body, seat)?;
    let mut probe = |p: &kernel::Probe| met(body, &into, p);
    kernel::stands_over(&seat, radius, extent, above, from, to, &mut probe)
        .map_err(convert::record_refusal)
}

/// Whether `body` leaves the stretch just past the seat's end of a round face of radius `radius`
/// empty within `within` of the axis: a chamfer that wide at a bore's step cuts into no wall there.
///
/// # Errors
///
/// [`RoundFaceRefusal`]: the seat has no frame, a radius is not finite and above zero, or what
/// the disc over the stretch meets could not be read.
pub fn beside_clear(
    body: &Body,
    seat: &SeatFrame,
    radius: f64,
    within: f64,
) -> std::result::Result<bool, RoundFaceRefusal> {
    let seat = convert::seat_frame(seat);
    let into = kernel::into_seat(&seat).map_err(convert::record_refusal)?;
    let mut probe = |p: &kernel::Probe| met(body, &into, p);
    kernel::beside_clear(&seat, radius, within, &mut probe).map_err(convert::record_refusal)
}

/// Whether the round face of radius `radius` on the seat is a whole band of `body`: every face of
/// the body on the seat's cylinder is bounded only by circles across the axis on that cylinder
/// (its ends) and by straight lines along the axis (seams). A hole across a shaft, a flat, a
/// keyway or a set screw's hole in a hub that opens in the face leaves other edges in it. The
/// faces and edges are read off the body's record; an edge of a cylinder's face held as a curve
/// other than a circle or a line is read from [`BAND_EDGE_POINTS`] points along it.
///
/// # Errors
///
/// [`RoundFaceRefusal::Faces`] where the body's record or the points along an edge could not be
/// read; [`RoundFaceRefusal::NoBand`] where no face of the body lies on the seat's cylinder;
/// [`RoundFaceRefusal::Number`] and [`RoundFaceRefusal::Seat`] for a radius or a seat the kernel
/// refuses.
pub fn whole_band(
    body: &Body,
    seat: &SeatFrame,
    radius: f64,
) -> std::result::Result<bool, RoundFaceRefusal> {
    let (record, order) = body.to_record().map_err(|_| RoundFaceRefusal::Faces)?;
    let mut faces = convert::band_faces(&record);
    for face in faces.iter_mut().filter(|f| f.cylinder.is_some()) {
        for edge in face
            .edges
            .iter_mut()
            .filter(|e| e.circle.is_none() && !e.line)
        {
            edge.points = body
                .edge_points(&order, edge.index, BAND_EDGE_POINTS)
                .map_err(|_| RoundFaceRefusal::Faces)?
                .into_iter()
                .map(solidcore::Vec3::from_array)
                .collect();
        }
    }
    kernel::whole_band(&convert::seat_frame(seat), radius, &faces).map_err(convert::record_refusal)
}

/// The block that takes the stretch of `body` a round face of radius `radius` runs along out of
/// it, for the face to be grown by `by` there on its own: a round slab about the seat's axis,
/// wider than the body and than the grown face, from `before` past the free end to `after` past
/// the far end (with [`end_run_past`] of each end, where the body has its own end there).
///
/// # Errors
///
/// [`RoundFaceRefusal`]: the seat has no frame, the body's size could not be read, or a number
/// is not finite or comes to a stretch of no length.
pub fn grow_block(
    body: &Body,
    seat: &SeatFrame,
    radius: f64,
    by: f64,
    before: f64,
    after: f64,
) -> std::result::Result<GrowBlock, RoundFaceRefusal> {
    let (seat, _, extent) = seated(body, seat)?;
    kernel::grow_block(&seat, radius, extent, by, before, after)
        .map(|block| convert::record_grow_block(&block))
        .map_err(convert::record_refusal)
}

/// The seat seen from the other end of its round face: the far end as the free end, with angle 0
/// where it was.
#[must_use]
pub fn far_end(seat: &SeatFrame) -> SeatFrame {
    let far = kernel::far_end(&convert::seat_frame(seat));
    solidcore_convert::shaft_spline::record_seat_frame(&far)
}

/// An end nothing is known to be past, or that something stands in the way of, on a face of
/// radius `radius`: the cuts stop at it.
#[must_use]
pub fn shut_end(radius: f64) -> End {
    convert::record_end(&kernel::End::shut(radius))
}

/// How far past the end `end` the cuts run to come out of the body (zero where they do not come
/// out there).
#[must_use]
pub fn end_run_out(end: &End) -> f64 {
    convert::end(end).run_out()
}

/// How far a tool that takes the whole round face runs on past the end `end`, with `margin` to
/// spare: through what the body has on its end and the margin, the margin past an end the body
/// ends at, and not at all at a shoulder or a neck.
#[must_use]
pub fn end_run_past(end: &End, margin: f64) -> f64 {
    convert::end(end).run_past(margin)
}

/// How far into the round face, past the end's plane, a chamfer on the end `end` reaches once the
/// face has been moved from the radius `from` to the radius `to`: the chamfer goes with the face
/// along its own cone, which meets the new surface further in. Zero where the end has no chamfer
/// of its own.
#[must_use]
pub fn end_carried(end: &End, from: f64, to: f64) -> f64 {
    convert::end(end).carried(from, to)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_arithmetic)]
#[path = "round_face_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
