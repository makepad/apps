//! Not upstream (tangency-labs/solidcore#3466, T-6921): a convex blend refused because its
//! contact line on a flat face runs off that face across a concave edge into the wall standing
//! on it ([`RoomReason::RunsIntoMaterial`](crate::RoomReason::RunsIntoMaterial)), or because
//! that face narrows to a point where the wall's foot touches the blended edge
//! ([`Error::FaceClosesToPoint`]), built as the part is drawn: the blend on the part without
//! the wall's solid, the part's material within the wall carried on through the face given
//! back.
//!
//! The kernel plans it ([`solidcore::blend::round_into_wall`]: each wall loop the blend runs
//! into, as a column square to the face); here the steps are built with the booleans: each
//! column below the face cut from the part, the blend on what is left, and the part's material
//! within each whole column joined back on. Inside a column the result is the part as it was;
//! outside, the blend on the part without the walls: the blend keeps its size and stops on the
//! walls carried on.
//!
//! (tangency-labs/solidcraft#18424) A wall's foot left open, ending at both ends on the picked
//! edge where the face narrows to a point between them (a pocket's wall crossing a ledge's rim
//! a few degrees off tangent), is planned too: its column is the wall's own cylinder carried
//! on whole (a wall standing outside its circle only, the picked edges within it: the kernel
//! plans no post's). The picked edges past the foot's ends lie between other faces than the
//! part without the walls has there, so they are no edges of the first blend: they are blended
//! next, on what the first blend left with the walls given back, and each ends at the foot's
//! end as a blend ends alone (the kernel's End there: cut square to the edge at the vertex, or
//! run on until it runs out on the wall). The result is a step at each end of the foot: the
//! blend of the narrowing face stops on the wall carried on and dies out at the foot's end,
//! and the blend past it ends there.
//!
//! Such a column is the part's material outside the wall's circle, all round, and its box
//! below is the one over the whole part. So the kernel names the order
//! ([`solidcore::blend::round_into_wall::turns`]): only the picked edges of the planned faces,
//! with those they meet in corners, are blended on the part without the walls, each such set
//! as a blend of its own, its faces marked as its own; every other picked edge is blended
//! next, with those past a foot's end (the cut takes away an edge on the walls' side of the
//! face, and the column gives back what a blend took off an edge within it). Each first blend
//! must leave a face once the walls are given back: one the walls take back whole is too
//! large, whatever the others left.
//!
//! A size at which the step is not built (a blend refused, or one of the first blends with
//! nothing left, all of it under the walls) is refused as too large, no size named
//! ([`IntoWalls::TooLarge`]): smaller sizes build, so a search for the largest that fits has
//! its answer. A step that fails with an error of its own (a sweep, a boolean, the check of
//! the body built) is no refusal of the size: its error is the answer
//! ([`IntoWalls::Failed`]).
//!
//! (T-7242) An open run of planar walls with one leaning over the face (an overhang) is
//! planned too, each wall carried on through the face along its own slope: its column is the
//! slab below the face cut to the walls' half-spaces, their common part or their union. As a
//! caller's last try (`square_runs`, [`super::BlendOptions::square_wall_runs`]), so is an open
//! run of walls all square to the face that a straight picked edge runs into at its end (a
//! window's sides): then the edges the first blends find must run no further than the picked
//! edges' ends ([`run_no_further`]), and where that gives nothing the outlines are drawn in
//! close beside the walls ([`WallColumn::drawn_in`]) once more.
//!
//! Both kinds are columns of feet that close no loop ([`WallColumn::open`]), and two things
//! hold for both. A blend refused as having no room on its face is built here only beside a wall
//! that leaves none at any size ([`WallColumn::leaves_no_room`]: a wall leaning over the
//! face, a wall whose foot ends on the picked edge). And where the build with such columns
//! gives nothing, the blend is built again with the columns of the faces whose every foot
//! closes into a loop, alone: the plan as it was before feet that close no loop were planned,
//! so a blend that built then is not refused because of them.

//!
//! A wall standing on a sphere is planned apart ([`plan_on_spheres`]) and has no column: its
//! solid (the part within a box round its foot, less the ball) is cut from the part, and carried
//! on by moving its faces on the sphere into the ball ([`crate::offset::offset_faces`]).

use solidcore::blend::round_into_wall::{
    end_points, on_feet, plan, plan_on_spheres, run_no_further, sphere_faces, turns, SphereWall,
    WallColumn, WallPiece,
};
use solidcore::geom::attribute::{ids, Attribute, AttributeHandle, AttributeHandlers, Behavior};
use solidcore::topology::edge;
use solidcore::{EntityRef, Vec3};

use super::{
    blend_expect, blend_impl_in, done, edge_point, Blend, BlendOptions, Corners, InTurn, SplitEnds,
};
use crate::body::Expect;
use crate::session::with_body;
use crate::sweep::Curve;
use crate::{Body, BooleanOp, Error, Result, RoomReason};

/// The attribute id of the faces the blends made ([`IntoWallMade`]), carried through the join
/// that gives the walls back; below [`super::past_opening`]'s.
const INTO_WALL_MADE_ID: u64 = ids::USER_1 - 9;

/// What [`blend_into_walls`] made of a blend the kernel plans.
pub(super) enum IntoWalls {
    /// Built: the faces the blend made, by index in the result's face list.
    Made(Vec<usize>),
    /// (tangency-labs/solidcraft#18424) Not built at this size, where a wall's foot is left
    /// open, and a smaller size is the answer (the step is built from the blend of the
    /// narrowing face on the part without its walls, which builds below some size): one of
    /// the step's blends is refused as too large (the kernel's reason, where it gives one),
    /// the walls carried on take back all that one of the blends on the part without them
    /// made, so none of it is left ([`RoomReason::RunsIntoMaterial`]), or a step of the
    /// construction gives nothing (no reason). No size is named: none was built.
    TooLarge {
        /// The middle of a picked edge of the blend refused or taken back; of the first
        /// blend's first edge where a step gives nothing.
        at: [f64; 3],
        /// Why there is no room.
        why: Option<RoomReason>,
    },
    /// (tangency-labs/solidcraft#18424) Not built, where a wall's foot is left open: a step of
    /// the construction failed with this error (a sweep's or a boolean's, or the check of the
    /// body built refusing it). No refusal of the size: the error is the blend's.
    Failed(Error),
}

/// What [`blend_through`] made of a blend.
enum Through {
    /// Built.
    Made,
    /// Refused as too large for the faces beside its edges: the kernel's reason and the
    /// middle of the edge it was found for, where it gives them.
    TooLarge {
        /// Why there is no room.
        why: Option<RoomReason>,
        /// The middle of the edge of `on` the refusal was found for.
        at: Option<[f64; 3]>,
    },
    /// No edge through one of the points, or refused for another reason.
    Refused,
}

/// The mark of [`INTO_WALL_MADE_ID`]: a face one of [`build`]'s blends made.
#[derive(Debug, Clone, PartialEq)]
struct IntoWallMade {
    /// Which blend: its place among the blends on the part without the walls, or their
    /// count for the blend after the walls are given back.
    blend: usize,
}

impl AttributeHandlers for IntoWallMade {}

fn a3(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

/// A planned piece as the sweep's curve.
fn curve(piece: &WallPiece) -> Curve {
    match piece {
        WallPiece::Line { a, b } => Curve::Line {
            start: a3(*a),
            end: a3(*b),
        },
        WallPiece::Arc {
            center,
            axis,
            reference,
            radius,
            sweep,
        } => Curve::Arc {
            center: a3(*center),
            axis: a3(*axis),
            reference: a3(*reference),
            radius: *radius,
            start: 0.0,
            end: *sweep,
        },
        WallPiece::Nurbs {
            degree,
            points,
            knots,
        } => Curve::Nurbs {
            degree: *degree,
            points: points.clone(),
            knots: knots.clone(),
        },
    }
}

/// `profile` swept `distance` along `up`, capped.
fn swept(profile: &[Curve], up: Vec3, distance: f64) -> Result<Body> {
    crate::sweep::extrude(
        profile,
        a3(up),
        distance,
        0.0,
        crate::sweep::DraftCorner::default(),
        true,
    )
}

/// The blend of `steps` on the edges of `on` through the points `mids` (within
/// `tolerance`), built in place, the faces it made marked as blend `blend`'s
/// ([`IntoWallMade`]): whether it was built. Not [`Through::Made`], `on` is as it was.
/// `columns`: on the part without the walls of these columns, where the edges found must run
/// no further than the picked edges' end points ([`Steps::ends`], [`run_no_further`]), where
/// those are asked; [`Through::Refused`] where one does.
///
/// # Errors
/// The blend's cancellation and the session running out of fuel.
fn blend_through(
    on: &Body,
    mids: &[[f64; 3]],
    blend: usize,
    tolerance: f64,
    steps: Steps<'_>,
    columns: Option<&[WallColumn]>,
) -> Result<Through> {
    let Steps {
        ends,
        kind,
        size,
        options,
        split,
        ..
    } = steps;
    let found = with_body("blend_into_walls", on, |k, b| {
        let native = b.edge_list().to_vec();
        let mut at = Vec::new();
        let mut found = Vec::new();
        for m in mids {
            let through = solidcore::blend::past_opening::edges_through(
                k,
                b,
                Vec3::new(m[0], m[1], m[2]),
                tolerance,
            )?;
            if through.is_empty() {
                return Ok(Ok::<_, Error>(None));
            }
            for e in through {
                if let Some(i) = native.iter().position(|&n| n == e) {
                    if !at.contains(&i) {
                        at.push(i);
                        found.push(e);
                    }
                }
            }
        }
        // (an open run of square walls) an edge found that runs on past the picked edges'
        // ends, but not within the columns, is joined to an edge not picked where the walls
        // between them were taken away (the next window's), whose blend would stay
        if let (Some(ends), Some(columns)) = (ends, columns) {
            if !run_no_further(b, &found, columns, ends)? {
                return Ok(Ok(None));
            }
        }
        Ok(Ok(Some(at)))
    })??;
    let Some(at) = found else {
        return Ok(Through::Refused);
    };
    let sizes = vec![size; at.len()];
    let blended = match blend_impl_in(
        on,
        None,
        kind,
        &at,
        &sizes,
        &[],
        &[],
        Corners::Filled,
        options,
        InTurn::Yes,
        split,
    ) {
        Ok(made) => made.made,
        Err(e @ (Error::Cancelled | Error::OutOfFuel { .. })) => return Err(e),
        Err(Error::TooLarge { why, at, .. }) => return Ok(Through::TooLarge { why, at }),
        Err(Error::NoRoom) => {
            return Ok(Through::TooLarge {
                why: None,
                at: None,
            })
        }
        Err(_) => return Ok(Through::Refused),
    };
    with_body("blend_into_walls", on, |_, b| {
        let faces = b.face_list().to_vec();
        for i in &blended {
            if let Some(&f) = faces.get(*i) {
                b.add_attribute(
                    EntityRef::Face(f),
                    Attribute::application(
                        INTO_WALL_MADE_ID,
                        Behavior::Copy,
                        IntoWallMade { blend },
                    ),
                )?;
            }
        }
        Ok(Ok::<_, Error>(()))
    })??;
    Ok(Through::Made)
}

/// The convex blend `kind` of `each` (one size) on the edges at `edges` of `body` (through
/// `order`), refused as running into a wall standing on a face beside it, built as the module
/// says. `body` takes the result ([`IntoWalls::Made`]). [`IntoWalls::TooLarge`], `body`
/// untouched, where a wall's foot is left open on its cylinder and the step is not built at
/// this size; [`IntoWalls::Failed`], `body` untouched, where a step of it failed with an error
/// of its own. `None`, `body` untouched, where the kernel plans no wall, or, no foot left open
/// on a cylinder, a sweep or a boolean gives nothing or fails, the edges are not found again
/// without the walls, or the blend there is refused.
///
/// `no_room`: the blend was refused as having no room on its face. It is built only where a
/// planned wall leaves none at any size ([`WallColumn::leaves_no_room`]: one leaning over its
/// face, T-7242, or one whose foot is left open, ending on the picked edge,
/// tangency-labs/solidcraft#18424), and not with the loops' columns alone: a refusal beside
/// walls square to the face on feet that close into loops stands. `split`: the End split along
/// a notch's line the blends are built with ([`SplitEnds`]). `square_runs`: the last answer to
/// the refusal, with the open runs of walls all square to the face planned too; `None` where
/// none is planned (the build without them was tried first).
///
/// # Errors
/// The blend's cancellation, the session running out of fuel, and [`Error::ChangedMeanwhile`]
/// where `body` changed while this was built.
pub(super) fn blend_into_walls(
    body: &Body,
    order: Option<&crate::Order>,
    kind: Blend,
    edges: &[usize],
    each: &[f64],
    options: BlendOptions,
    no_room: bool,
    split: SplitEnds,
    square_runs: bool,
) -> Result<Option<IntoWalls>> {
    let Some(&size) = each.first() else {
        return Ok(None);
    };
    if each.iter().any(|&r| r != size) || !matches!(kind, Blend::Round | Blend::Chamfer) {
        return Ok(None);
    }
    let (snapshot, copied_order, seen) = if let Some(o) = order {
        let (copy, mapped, seen) = body.copy_counted_with_order(o)?;
        (copy, Some(mapped), seen)
    } else {
        let (copy, seen) = body.copy_counted()?;
        (copy, None, seen)
    };
    let planned = with_body("blend_into_walls", &snapshot, |k, b| {
        let edge_order = copied_order
            .as_ref()
            .map_or_else(|| b.edge_list().to_vec(), |o| o.edges.clone());
        let mut picked = Vec::with_capacity(edges.len());
        for &i in edges {
            match edge_order.get(i) {
                Some(&e) if b.edge_list().contains(&e) => picked.push(e),
                _ => return Ok(Ok(None)),
            }
        }
        // convex edges only: a blend that adds material is the overflow's, not this
        for &e in &picked {
            if solidcore::blend::fillet_solver::p5::is_concave_edge(k, b, e)? {
                return Ok(Ok(None));
            }
        }
        let columns = plan(k, b, &picked, size, square_runs)?;
        // walls on a sphere: a round's only, and not where there was no room on a flat face. Not
        // in the last answer either: the call before it tried them
        let spheres = if kind == Blend::Round && !no_room && !square_runs {
            plan_on_spheres(k, b, &picked, size)?
        } else {
            Vec::new()
        };
        if columns.is_empty() && spheres.is_empty() {
            return Ok(Ok(None));
        }
        // the last answer only where it plans an open run of square walls, which the first
        // did not
        if square_runs
            && !columns
                .iter()
                .any(|c| !c.half_spaces.is_empty() && !c.leans())
        {
            return Ok(Ok(None));
        }
        // material given back in one face's column must not undo the blend of another's edge
        if square_runs {
            for column in &columns {
                if column.holds_another(k, b, &picked, size)? {
                    return Ok(Ok(None));
                }
            }
        }
        // a blend refused for no room on its face is built here only where a planned wall
        // leaves none at any size: one leaning over that face (T-7242), or one whose foot is
        // left open, ending on the picked edge where the face narrows to a point (SolidCraft
        // #18424). A refusal beside walls square to the face on closed loops stands
        if no_room && !columns.iter().any(WallColumn::leaves_no_room) {
            return Ok(Ok(None));
        }
        // (SolidCraft #18424) the order: the picked edges of the planned faces first, on
        // the part without the walls (each set that meets in corners a blend of its own),
        // and, where a wall's foot is left open, every other picked edge next, on what
        // those left. `None` where no order builds them all
        let order = turns(b, &picked, &columns)?;
        let mut mids = Vec::with_capacity(picked.len());
        for &e in &picked {
            match edge_point(k, b, e)? {
                Some(p) => mids.push(p),
                None => return Ok(Ok(None)),
            }
        }
        let ends = if square_runs {
            Some(end_points(b, &picked)?)
        } else {
            None
        };
        let expect = blend_expect(k, b, options.contract)?.judged_by(options.judge);
        Ok(Ok::<_, Error>(Some((
            columns, spheres, mids, order, ends, expect,
        ))))
    })??;
    let Some((columns, spheres, mids, order, ends, expect)) = planned else {
        return Ok(None);
    };
    let ends = ends.as_deref();
    let take = |out: &Body, made: Vec<usize>| {
        if body.take_from_unchanged(out, seen) {
            Ok(Some(IntoWalls::Made(made)))
        } else {
            Err(Error::ChangedMeanwhile)
        }
    };
    // (SolidCraft #18424) whether a wall's foot is left open on its cylinder: the step is
    // built from the blend of the narrowing face on the part without its walls, which builds
    // below some size, so a size at which it is not built is too large
    let stepped = columns.iter().any(|c| c.open_ends.is_some());
    // what stands where nothing is built: the kernel's refusal (`None`), too large, or the
    // error of a step that failed
    let mut refusal = None;
    // the picked edges again, through their middles: those of each first blend, and those
    // blended next
    let through = |places: &[usize]| -> Vec<[f64; 3]> {
        places
            .iter()
            .filter_map(|&i| mids.get(i).copied())
            .collect()
    };
    let steps = Steps {
        ends,
        expect,
        kind,
        size,
        options,
        split,
    };
    // (#36232) with walls on a sphere alone the flat faces' columns are not tried
    if let Some(order) = order.as_ref().filter(|_| !columns.is_empty()) {
        let first: Vec<Vec<[f64; 3]>> = order.first.iter().map(|set| through(set)).collect();
        let second = through(&order.second);
        if let Some(&at) = first.iter().flatten().next() {
            let built = build(&snapshot, &columns, &[], &first, &second, steps);
            // another opening within the columns' outlines (the next window, a thin wall
            // away): once more with the outlines close beside the walls, where the first gave
            // nothing
            if square_runs
                && columns.iter().any(|c| c.beside.is_some())
                && matches!(built, Ok(None) | Err(_))
                && !matches!(built, Err(Error::Cancelled | Error::OutOfFuel { .. }))
            {
                let near: Vec<WallColumn> = columns
                    .iter()
                    .map(|c| c.drawn_in().unwrap_or_else(|| c.clone()))
                    .collect();
                match build(&snapshot, &near, &[], &first, &second, steps) {
                    Err(e @ (Error::Cancelled | Error::OutOfFuel { .. })) => return Err(e),
                    Ok(Some(Built::Made(out, made))) => return take(&out, made),
                    Ok(Some(Built::TooLarge { .. }) | None) | Err(_) => {}
                }
            }
            match built {
                Err(e @ (Error::Cancelled | Error::OutOfFuel { .. })) => return Err(e),
                Ok(Some(Built::Made(out, made))) => return take(&out, made),
                // a blend too large, or none of a first blend left with the walls
                Ok(Some(Built::TooLarge { at, why })) => {
                    refusal = Some(IntoWalls::TooLarge { at, why });
                }
                // (SolidCraft #18424) a foot left open, and a step gives nothing at this
                // size: too large, as smaller sizes build there
                Ok(None) if stepped => {
                    refusal = Some(IntoWalls::TooLarge { at, why: None });
                }
                // and a step that failed (a sweep, a boolean, the check of the body built):
                // no refusal of the size, so its own error
                Err(e) if stepped => refusal = Some(IntoWalls::Failed(e)),
                // a foot closing into a loop and an open run of planes keep the kernel's
                // refusal
                Ok(None) | Err(_) => {}
            }
        }
    }
    // the columns of feet that close no loop are new (T-7242's open runs of planes, SolidCraft
    // #18424's cylinders carried on): where the build with them gives nothing (a boolean, the
    // blend on the part without the walls, no order for the two turns), the plan as it was
    // before them, alone: the loops' columns on the faces whose every foot closes into a loop
    // (a face with a foot left open on a cylinder had no plan), every picked edge in the one
    // blend. The refusal stands only where those refuse too. A blend refused for no room was
    // not built before them, and is built with them only
    if !no_room && columns.iter().any(WallColumn::open) {
        let closed: Vec<WallColumn> = columns
            .iter()
            .filter(|c| {
                !c.open()
                    && !columns
                        .iter()
                        .any(|o| o.open_ends.is_some() && o.face == c.face)
            })
            .cloned()
            .collect();
        if !closed.is_empty() {
            let all = [mids.clone()];
            match build(&snapshot, &closed, &[], &all, &[], steps) {
                Err(e @ (Error::Cancelled | Error::OutOfFuel { .. })) => return Err(e),
                Ok(Some(Built::Made(out, made))) => return take(&out, made),
                Ok(Some(Built::TooLarge { .. }) | None) | Err(_) => {}
            }
        }
    }
    // (#36232) walls on a sphere, with the flat faces' columns: only where those alone do not
    // build. The blends in the order above; where no order builds the picked edges beside a
    // foot left open, every picked edge in the one blend, beside the faces whose feet that
    // order does not concern (a face with a foot left open on a cylinder had no plan before)
    if !spheres.is_empty() {
        let (flat, first, second) = match &order {
            Some(order) => (
                columns.clone(),
                order.first.iter().map(|set| through(set)).collect(),
                through(&order.second),
            ),
            None => (
                columns
                    .iter()
                    .filter(|c| {
                        !columns
                            .iter()
                            .any(|o| o.open_ends.is_some() && o.face == c.face)
                    })
                    .cloned()
                    .collect(),
                vec![mids.clone()],
                Vec::new(),
            ),
        };
        match build(&snapshot, &flat, &spheres, &first, &second, steps) {
            Err(e @ (Error::Cancelled | Error::OutOfFuel { .. })) => return Err(e),
            Ok(Some(Built::Made(out, made))) => return take(&out, made),
            // as on `main`: the error stands where the kernel's refusal would
            Err(e) if refusal.is_none() => return Err(e),
            Ok(Some(Built::TooLarge { .. }) | None) | Err(_) => {}
        }
    }
    Ok(refusal)
}

/// Which run of joined edges each of `edges` of `body` (through `order`) is in, as the place in
/// `edges` of the run's first, where a blend of `size` on them runs into an open run of walls
/// square to its face and they are more than one run: a window's top and bottom edges. `None`
/// where no such walls are planned, an edge is concave or not found, or all are one run.
///
/// Such edges are built a run at a time ([`super::square_walls`]): [`build`] gives a
/// column's material back as it was before the blend, and the column of one run's walls holds
/// the edges of another (the box below a window's ceiling holds its sill), whose blend the
/// material given back would undo.
///
/// # Errors
/// The kernel's errors reading the edges and planning the walls.
pub(super) fn separate_square_runs(
    body: &Body,
    order: Option<&crate::Order>,
    edges: &[usize],
    size: f64,
) -> Result<Option<Vec<usize>>> {
    with_body("separate_square_runs", body, |k, b| {
        let edge_order = order.map_or_else(|| b.edge_list().to_vec(), |o| o.edges.clone());
        let mut picked = Vec::with_capacity(edges.len());
        for &i in edges {
            match edge_order.get(i) {
                Some(&e) if b.edge_list().contains(&e) => picked.push(e),
                _ => return Ok(Ok(None)),
            }
        }
        let mut ends = Vec::with_capacity(picked.len());
        for &e in &picked {
            if solidcore::blend::fillet_solver::p5::is_concave_edge(k, b, e)? {
                return Ok(Ok(None));
            }
            ends.push([edge::start_vertex(b, e)?, edge::end_vertex(b, e)?]);
        }
        let mut run: Vec<usize> = (0..picked.len()).collect();
        for (i, at) in ends.iter().enumerate() {
            for (j, other) in ends.iter().enumerate().skip(i + 1) {
                if !at.iter().flatten().any(|v| other.contains(&Some(*v))) {
                    continue;
                }
                if let (Some(&a), Some(&c)) = (run.get(i), run.get(j)) {
                    let (first, second) = (a.min(c), a.max(c));
                    for r in run.iter_mut().filter(|r| **r == second) {
                        *r = first;
                    }
                }
            }
        }
        if run.iter().all(|&r| r == 0) {
            return Ok(Ok(None));
        }
        let square = plan(k, b, &picked, size, true)?
            .iter()
            .any(|c| !c.half_spaces.is_empty() && !c.leans());
        Ok(Ok::<_, Error>(square.then_some(run)))
    })?
}

// whether the tests force the build with the columns of feet that close no loop to fail, to
// check the fallback to the closed loops' columns
#[cfg(test)]
thread_local! {
    static FAIL_OPEN_RUNS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // how many builds FAIL_OPEN_RUNS failed
    static FAILED_OPEN_RUNS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    // the test the tests have the check of the body built fail, to check what a step's error
    // becomes
    static FAIL_CHECK: std::cell::Cell<Option<crate::SolidTest>> =
        const { std::cell::Cell::new(None) };
}

/// How [`build`] blends, the same for each of its blends.
#[derive(Clone, Copy)]
struct Steps<'a> {
    /// The picked edges' end points, where the edges a first blend finds on the part without
    /// the walls must run no further ([`run_no_further`]): asked only for the last answer
    /// with open runs of square walls; `None` elsewhere.
    ends: Option<&'a [Vec3]>,
    /// What the body built must pass.
    expect: Expect,
    /// The blend.
    kind: Blend,
    /// Its one size.
    size: f64,
    /// Its options.
    options: BlendOptions,
    /// The End split along a notch's line ([`SplitEnds`]).
    split: SplitEnds,
}

/// What [`build`] made of the planned columns.
enum Built {
    /// The body built, and the faces the blend made, by index in its face list.
    Made(Box<Body>, Vec<usize>),
    /// (tangency-labs/solidcraft#18424) Not built, a wall's foot left open on its cylinder:
    /// one of the blends is refused as too large (the kernel's reason, where it gives one),
    /// or the walls carried on take back all that one of the blends on the part without them
    /// made ([`RoomReason::RunsIntoMaterial`]).
    TooLarge {
        /// The middle of a picked edge of that blend.
        at: [f64; 3],
        /// Why there is no room.
        why: Option<RoomReason>,
    },
}

/// The rectangle through `corners` as a sweep's profile.
fn rectangle([c0, c1, c2, c3]: [Vec3; 4]) -> Vec<Curve> {
    [(c0, c1), (c1, c2), (c2, c3), (c3, c0)]
        .into_iter()
        .map(|(a, b)| Curve::Line {
            start: a3(a),
            end: a3(b),
        })
        .collect()
}

/// The solid of the wall `wall` standing on a sphere of `snapshot`, outside the ball, and the
/// same solid carried on into the ball. `None` where that solid is not the wall's alone (another
/// piece of the part, or an outline on the sphere off the wall's feet), or the offset that
/// carries it on is refused, as one whose walls have no certified extension is.
fn carried_into_ball(snapshot: &Body, wall: &SphereWall) -> Result<Option<(Body, Body)>> {
    let boxed = swept(&rectangle(wall.box_corners), wall.up, wall.height)?;
    let Some(near) = crate::boolean::boolean(snapshot.copy()?, boxed, BooleanOp::Intersect)? else {
        return Ok(None);
    };
    let ball = crate::make_sphere(a3(wall.center), wall.radius)?;
    let Some(stump) = crate::boolean::boolean(near, ball, BooleanOp::Subtract)? else {
        return Ok(None);
    };
    if stump.solid_count()? != 1 {
        return Ok(None);
    }
    let (_, order) = stump.to_record()?;
    let (faces, outline) = with_body("blend_into_walls", &stump, |k, b| {
        let (on, outline) = sphere_faces(k, b, wall)?;
        let at: Vec<usize> = order
            .faces
            .iter()
            .enumerate()
            .filter(|(_, f)| on.contains(f))
            .map(|(i, _)| i)
            .collect();
        Ok(Ok::<_, Error>((at, outline)))
    })??;
    if faces.is_empty() || outline.is_empty() {
        return Ok(None);
    }
    let alone = with_body("blend_into_walls", snapshot, |k, b| {
        Ok(Ok::<_, Error>(on_feet(k, b, wall, &outline)?))
    })??;
    if !alone {
        return Ok(None);
    }
    let carried = stump.copy()?;
    let (_, order) = carried.to_record()?;
    match crate::offset::offset_faces(&carried, &order, &faces, wall.depth) {
        Ok(()) => Ok(Some((stump, carried))),
        Err(e @ (Error::Cancelled | Error::OutOfFuel { .. })) => Err(e),
        Err(_) => Ok(None),
    }
}

/// [`blend_into_walls`]'s steps for the planned `columns` and the walls on `spheres`, on a copy
/// of `snapshot`: the part without the walls, the blends there, each through the edges at one
/// of `first`, the walls given back, and (tangency-labs/solidcraft#18424) the blend through
/// the edges at `second` on that. `None` where a sweep or a boolean gives nothing, a wall on a
/// sphere is not carried on, the edges are not found again, a blend is refused, or an edge of
/// a first blend runs on past [`Steps::ends`], the picked edges' end points
/// ([`run_no_further`]; not asked where `None`).
///
/// # Errors
/// Those of the sweeps, the booleans and the blends, and the check of the body built
/// refusing it.
fn build(
    snapshot: &Body,
    columns: &[WallColumn],
    spheres: &[SphereWall],
    first: &[Vec<[f64; 3]>],
    second: &[[f64; 3]],
    steps: Steps<'_>,
) -> Result<Option<Built>> {
    let Steps {
        expect, options, ..
    } = steps;
    #[cfg(test)]
    if FAIL_OPEN_RUNS.with(std::cell::Cell::get) && columns.iter().any(WallColumn::open) {
        FAILED_OPEN_RUNS.with(|n| n.set(n.get() + 1));
        return Ok(None);
    }
    // (SolidCraft #18424) whether a wall's foot is left open on its cylinder
    let open = columns.iter().any(|c| c.open_ends.is_some());
    // the part without the walls' solids: each column's box below the face cut away (all of
    // the part on that side within it, the walls' solids and anything else, given back whole at
    // the end: no side of the box lies on a wall, so the cut meets no wall along a face); and
    // what the part has within each column above the face
    let mut without = snapshot.copy()?;
    let mut back = Vec::new();
    // (T-7242) the pieces of the leaning walls' columns, joined to one another as they come
    // (small bodies) and joined to the part once at the end: one boolean with the whole part
    // in place of one per piece
    let mut leaning: Option<Body> = None;
    for column in columns {
        let [c0, c1, c2, c3] = column.box_corners;
        let rect: Vec<Curve> = [(c0, c1), (c1, c2), (c2, c3), (c3, c0)]
            .into_iter()
            .map(|(a, b)| Curve::Line {
                start: a3(a),
                end: a3(b),
            })
            .collect();
        let boxed = swept(&rect, column.up, column.below)?;
        if let Some(under) =
            crate::boolean::boolean(snapshot.copy()?, boxed.copy()?, BooleanOp::Intersect)?
        {
            if column.half_spaces.is_empty() {
                back.push(under);
            } else {
                leaning = match leaning {
                    None => Some(under),
                    Some(acc) => {
                        let Some(joined) = crate::boolean::boolean(acc, under, BooleanOp::Union)?
                        else {
                            return Ok(None);
                        };
                        Some(joined)
                    }
                };
            }
        }
        let Some(cut) = crate::boolean::boolean(without, boxed, BooleanOp::Subtract)? else {
            return Ok(None);
        };
        without = cut;
        let profile: Vec<Curve> = column.pieces.iter().map(curve).collect();
        // (T-7242) an open run of planar walls at any slope, each carried on along its own
        // slope: the box's slab below the face, cut to every wall's half-space on its material
        // side, so the column has the outline of the box cut above
        let mut above = if column.half_spaces.is_empty() {
            swept(&profile, column.up, column.above)?
        } else {
            let down: Vec<Curve> = [(c0, c1), (c1, c2), (c2, c3), (c3, c0)]
                .into_iter()
                .map(|(a, b)| Curve::Line {
                    start: a3(a - column.up * column.above),
                    end: a3(b - column.up * column.above),
                })
                .collect();
            let slab = swept(&down, column.up, column.above)?;
            // the walls' material: the common part of their half-spaces where they bound a
            // convex piece, their union where the run wraps round a gap
            let mut walls: Option<Body> = None;
            for h in &column.half_spaces {
                let pieces: Vec<Curve> = h.pieces.iter().map(curve).collect();
                let half = swept(&pieces, h.slope, h.length)?;
                walls = match walls {
                    None => Some(half),
                    Some(acc) => {
                        let op = if column.convex {
                            BooleanOp::Intersect
                        } else {
                            BooleanOp::Union
                        };
                        let Some(joined) = crate::boolean::boolean(acc, half, op)? else {
                            return Ok(None);
                        };
                        Some(joined)
                    }
                };
            }
            let Some(walls) = walls else {
                return Ok(None);
            };
            let Some(col) = crate::boolean::boolean(slab, walls, BooleanOp::Intersect)? else {
                return Ok(None);
            };
            col
        };
        if column.outside {
            // (T-7366) a cavity's walls stand outside its floor's outline: the column is the
            // material outside the loop, the box's outline less the loop, through the face
            let below_face = column.up * column.above;
            let moved: Vec<Curve> = [(c0, c1), (c1, c2), (c2, c3), (c3, c0)]
                .into_iter()
                .map(|(a, b)| Curve::Line {
                    start: a3(a - below_face),
                    end: a3(b - below_face),
                })
                .collect();
            let whole = swept(&moved, column.up, column.above)?;
            let Some(ring) = crate::boolean::boolean(whole, above, BooleanOp::Subtract)? else {
                return Ok(None);
            };
            above = ring;
        }
        if let Some(over) = crate::boolean::boolean(snapshot.copy()?, above, BooleanOp::Intersect)?
        {
            if column.half_spaces.is_empty() {
                back.push(over);
            } else {
                leaning = match leaning {
                    None => Some(over),
                    Some(acc) => {
                        let Some(joined) = crate::boolean::boolean(acc, over, BooleanOp::Union)?
                        else {
                            return Ok(None);
                        };
                        Some(joined)
                    }
                };
            }
        }
    }
    // a wall on a sphere: its solid outside the ball cut away, so the sphere runs on across its
    // foot, and what the part has within that solid carried on into the ball
    for wall in spheres {
        let Some((stump, carried)) = carried_into_ball(snapshot, wall)? else {
            return Ok(None);
        };
        let Some(kept) = crate::boolean::boolean(snapshot.copy()?, carried, BooleanOp::Intersect)?
        else {
            return Ok(None);
        };
        back.push(kept);
        let Some(cut) = crate::boolean::boolean(without, stump, BooleanOp::Subtract)? else {
            return Ok(None);
        };
        without = cut;
    }
    // the picked edges again, through their middles
    let tolerance = columns
        .iter()
        .map(|c| c.tolerance)
        .chain(spheres.iter().map(|w| w.tolerance))
        .fold(0.0_f64, f64::max);
    // the caller's judge is asked of the body it keeps, the walls given back ([`done`] below)
    let inner = Steps {
        options: BlendOptions {
            judge: None,
            ..options
        },
        ..steps
    };
    for (blend, set) in first.iter().enumerate() {
        let Some(&at) = set.first() else {
            return Ok(None);
        };
        match blend_through(&without, set, blend, tolerance, inner, Some(columns))? {
            Through::Made => {}
            // (SolidCraft #18424) too large without the walls, so too large with them: the
            // kernel's reason kept
            Through::TooLarge { why, .. } if open => {
                return Ok(Some(Built::TooLarge { at, why }));
            }
            Through::TooLarge { .. } | Through::Refused => return Ok(None),
        }
    }
    // the part's material within each column given back
    let mut out = without;
    for kept in back.into_iter().chain(leaning) {
        let Some(joined) = crate::boolean::boolean(out, kept, BooleanOp::Union)? else {
            return Ok(None);
        };
        out = joined;
    }
    // (SolidCraft #18424) a foot left open, and the walls carried on have taken back all that
    // one of the first blends made (its whole face lay under them): too large for the face it
    // runs into the walls on, whatever is left of the others
    if open {
        let left = with_body("blend_into_walls", &out, |_, b| {
            let mut left = Vec::new();
            for &f in b.face_list() {
                for (_, a) in b.entity_attributes(EntityRef::Face(f)) {
                    if a.attribute_id() != INTO_WALL_MADE_ID {
                        continue;
                    }
                    if let Some(mark) = a.application_value::<IntoWallMade>() {
                        if !left.contains(&mark.blend) {
                            left.push(mark.blend);
                        }
                    }
                }
            }
            Ok(Ok::<_, Error>(left))
        })??;
        for (blend, set) in first.iter().enumerate() {
            if left.contains(&blend) {
                continue;
            }
            let Some(&at) = set.first() else {
                return Ok(None);
            };
            return Ok(Some(Built::TooLarge {
                at,
                why: Some(RoomReason::RunsIntoMaterial),
            }));
        }
    }
    // (SolidCraft #18424) the picked edges blended next, on what the first blends left, the
    // walls given back: those past a foot's end, each ending there as a blend ends alone,
    // and those that meet no edge of a planned face
    if let Some(&at) = second.first() {
        match blend_through(&out, second, first.len(), tolerance, inner, None)? {
            Through::Made => {}
            // too large on the body with its walls: the kernel's reason kept, and its edge
            Through::TooLarge { why, at: found } => {
                return Ok(Some(Built::TooLarge {
                    at: found.unwrap_or(at),
                    why,
                }));
            }
            Through::Refused => return Ok(None),
        }
    }
    let made = with_body("blend_into_walls", &out, |k, b| {
        #[cfg(test)]
        if let Some(test) = FAIL_CHECK.with(std::cell::Cell::get) {
            return Ok(Err(Error::NotSolidBecause(test)));
        }
        if let Err(e) = done(k, b, expect, options.contract)? {
            return Ok(Err(e));
        }
        let mut made = Vec::new();
        for (i, f) in b.face_list().to_vec().into_iter().enumerate() {
            let marks: Vec<AttributeHandle> = b
                .entity_attributes(EntityRef::Face(f))
                .iter()
                .filter(|(_, a)| a.attribute_id() == INTO_WALL_MADE_ID)
                .map(|&(h, _)| h)
                .collect();
            if !marks.is_empty() {
                made.push(i);
            }
            for h in marks {
                b.remove_attribute(EntityRef::Face(f), h)?;
            }
        }
        if made.is_empty() {
            return Ok(Ok(None));
        }
        Ok(Ok(Some(made)))
    })??;
    Ok(made.map(|made| Built::Made(Box::new(out), made)))
}

#[cfg(test)]
#[allow(clippy::disallowed_methods)] // the test's closed-form oracle, not ops geometry
#[path = "round_into_wall_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
