//! Sewing and merging: a body's faces sewn along the vertices and edges that coincide within a
//! tolerance, then oriented; several bodies gathered into one and sewn ([`gather`], [`sew`]);
//! the edges one face uses ([`open_edges`]); and faces merged across the edges between them
//! ([`merge_faces`], [`merge_faces_with`]).
//!
//! A stitch is `SmBrep::StitchFaces` at the caller's tolerance, once, then
//! `SmBrep::OrientTrimmedSurfaces`: outward where the faces close into a solid, else only made to
//! agree across their shared edges. `StitchAndOrient` is not used: it caps the tolerance and
//! stitches a second time, so the caller's tolerance would not be the one that decides.
//!
//! `StitchFaces` glues an edge only to an edge one face uses: a sheet laid on edges two faces of
//! a solid already share (a cover over a box's top) is left beside the solid. Edges still lamina
//! after that pass are glued at the same tolerance to the edges they lie on whatever uses those
//! (`bAllowSpineEdges`), on a copy ([`close_onto_shared_edges`]), and the faces that gluing put
//! inside the material are removed. A face that was between two material regions before the
//! gluing (a partition the body came with) stays, and so do the edges of more than two faces
//! the body came with.
//!
//! **Closing a space.** Any space the gluing closes off from the outside becomes material: a cap
//! grows the solid, a lid fills a pocket. The kernel decides which closed spaces are material
//! (`StitchFaces` sets the void flags by nesting, alternating from the infinite region), and a
//! space reached from the outside through the sheet is material; the faces left between it and
//! the solid (the cube's top under a cap, a pocket's walls and floor under a lid) become
//! partitions the gluing made and are removed. The other reading, an enclosed cavity, would
//! leave the sheet void on both sides, a sheet face and not a solid. A space closed only
//! through material (a sheet inside a cavity) comes out void by the same parity: no new
//! material, so the manifold stitch's result is kept, reported not closed. A body that comes
//! in already closed but with no material region (a union of sheets glues them into a closed
//! shell and leaves every region void) gets the same nesting: the space it encloses is material.
//!
//! [`stitch`], [`merge_faces`] and [`merge_faces_with`] take their body by value and give the result: an application
//! that keeps its input copies it first ([`Body::copy`]); [`gather`] and [`sew`] copy their
//! bodies themselves and leave them unchanged. While a failure callback is installed, the body
//! is written before the call, so a failure reports it as it came in.

use solidcore::kernel::Kernel;
use solidcore::mass::integrator::properties::region_material;
use solidcore::query::brep::BrepQuery;
use solidcore::topology::brep::p1 as bl;
use solidcore::topology::brep::p1::SetRegionVoidType;
use solidcore::topology::brep::p2::{cover_widest_tolerance, is_manifold_solid, ArenaNotifyState};
use solidcore::topology::brep::p3::{
    brep_copy, delete_face, merge_brep, notify_serial, orient_trimmed_surfaces, topology_ref,
    with_kernel_callbacks, DeleteFaceOptions,
};
use solidcore::topology::brep::p4::{stitch_faces, stitch_faces_at_requested_tolerance};
use solidcore::topology::brep::p5::{
    find_and_set_infinite_region, remove_topological_edges_and_vertices,
    remove_topological_joins_between_curves,
};
use solidcore::topology::brep::validation::{validate_and_update_tolerances, CheckLevel};
use solidcore::topology::edgeuse::p1::edge_is_lamina;
use solidcore::topology::face::p2::{self as face_p2, face_side_regions};
use solidcore::topology::topology_traverser::Marks;
use solidcore::topology::{edge, Brep, EdgeId, FaceId, FaceuseId, RegionId, VertexId};

use crate::body::{finish, finish_under, Body, Contract, Expect, Proof};
use crate::error::status;
use crate::history::{self, History, Made};
use crate::order::{self, Order};
use crate::pick::{self, Miss};
use crate::session::{run_on, run_taking, with_body};
use crate::{Error, Result};

type Out<T> = std::result::Result<T, Error>;

/// `body`'s faces sewn along the vertices and edges that coincide within `tolerance` (finite,
/// positive), then oriented; with whether the result is a closed solid (no lamina edge left and
/// a manifold solid). Where a sewn item's tolerance reaches 1000 times the body's, the body's
/// is raised to cover it ([`cover_widest_tolerance`]).
///
/// # Errors
/// [`Error::Argument`] for a tolerance that is not finite and positive; [`Error::Unsupported`]
/// where gluing the lamina edges onto shared edges would open the solid or leave a new edge
/// with more than two faces ([`close_onto_shared_edges`]); [`Error::UnsureRegion`] for a region
/// the kernel is unsure is material, where the second pass judges the gluing; the kernel's
/// status.
// The body is consumed: its B-rep is taken out under the kernel's lock.
#[allow(clippy::needless_pass_by_value)]
pub fn stitch(body: Body, tolerance: f64) -> Result<(Body, bool)> {
    stitch_with(body, tolerance, true, false)
}

/// Sew a body with the requested tolerance as a hard pairing distance.
///
/// # Errors
/// Those of [`stitch`].
pub fn stitch_at_requested_tolerance(body: Body, tolerance: f64) -> Result<(Body, bool)> {
    stitch_with(body, tolerance, true, true)
}

/// [`stitch`] without raising the body's tolerance to cover the widest sewn item
/// ([`cover_widest_tolerance`]): the body keeps the tolerances SMLib's own stitch gives it, as
/// Repair Part needs, which sews parts whose check already fails the tolerance-bound tests.
///
/// # Errors
/// Those of [`stitch`].
#[allow(clippy::needless_pass_by_value)]
pub fn stitch_uncovered(body: Body, tolerance: f64) -> Result<(Body, bool)> {
    stitch_with(body, tolerance, false, false)
}

/// [`stitch`], raising the body's tolerance over its widest item when `cover`.
/// Explicit Sew (`requested`) uses the gap limit rather than entity uncertainty in both passes.
#[allow(clippy::needless_pass_by_value)]
fn stitch_with(body: Body, tolerance: f64, cover: bool, requested: bool) -> Result<(Body, bool)> {
    if !positive(tolerance) {
        return Err(Error::Argument);
    }
    if body.is_poisoned() {
        return Err(Error::Internal(
            "SmBrep::StitchFaces: the body was left unfinished by an earlier panic".into(),
        ));
    }
    run_taking("SmBrep::StitchFaces", &[("body", &body)], |k| {
        let mut b = std::mem::replace(&mut *body.lock(), Brep::new());
        let outcome = if requested {
            stitch_faces_at_requested_tolerance(k, &mut b, tolerance, false)
        } else {
            stitch_faces(k, &mut b, tolerance, None, false)
        };
        let mut lamina = match outcome {
            Ok(o) => o.lamina_edges,
            Err(e) => return Ok(Err(status(e))),
        };
        if lamina != 0 {
            b = match close_onto_shared_edges(k, b, tolerance, &mut lamina, requested)? {
                Ok(b) => b,
                Err(e) => return Ok(Err(e)),
            };
        } else if let Err(e) = fill_closed_shell(k, &mut b) {
            return Ok(Err(status(e)));
        }
        let oriented = with_kernel_callbacks(k, &mut b, |k, b, env| {
            let mut marks = Marks::default();
            orient_trimmed_surfaces(k, b, env, &mut marks, true, lamina != 0, None)
        });
        if let Err(e) = oriented {
            return Ok(Err(status(e)));
        }
        if cover {
            if let Err(e) = cover_widest_tolerance(k, &mut b) {
                return Ok(Err(status(e)));
            }
        }
        b.refresh_cached_topology();
        let closed = lamina == 0 && is_manifold_solid(&b)?;
        Ok(Ok((Body::new(b), closed)))
    })?
}

/// Copies of `bodies` put in one body, unsewn: the first copied, the others merged into it
/// ([`merge_brep`]). The bodies are unchanged; a body given twice is taken once. The body's own
/// tolerance is the smallest of theirs, whichever comes first (#31023): taking the first's, a
/// loose first body (a trimmed sheet's 0.01) left a tight one's items far under it, and the
/// check refused them; their items keep their own tolerances either way.
///
/// # Errors
/// [`Error::Argument`] for no body; [`Error::Empty`]; the kernel's.
pub fn gather(bodies: &[&Body]) -> Result<Body> {
    let inputs: Vec<(&'static str, &Body)> = bodies.iter().map(|b| ("brep", *b)).collect();
    let made = run_on("stitch::gather", &inputs, |k| {
        let Some((first, rest)) = bodies.split_first() else {
            return Ok(Err(Error::Argument));
        };
        let mut gathered = {
            let g = first.lock();
            brep_copy(k, &g)?
        };
        let mut tightest = gathered.tolerance();
        let mut taken: Vec<&Body> = vec![*first];
        for body in rest {
            if taken.iter().any(|t| std::ptr::eq(*t, *body)) {
                continue;
            }
            taken.push(*body);
            let mut copy = {
                let g = body.lock();
                brep_copy(k, &g)?
            };
            tightest = tightest.min(copy.tolerance());
            let serial = notify_serial(&mut k.context, &mut copy)?;
            let source_key = move |e| topology_ref(serial, e);
            with_kernel_callbacks(k, &mut gathered, |k, g, env| {
                merge_brep(k, env, g, &copy, &source_key, None, None, true)
            })?;
        }
        // The body's own value alone: every item keeps its tolerance in either order, and none
        // is under the tightest body's (a body's items are not under its own).
        if tightest.is_finite() && tightest > 0. && tightest < gathered.tolerance() {
            gathered.set_tolerance(tightest);
        }
        gathered.refresh_cached_topology();
        finish(k, gathered, Expect::FACES)
    })??;
    Ok(Body::new(made))
}

/// Several bodies sewn into one ([`sew`]).
#[derive(Debug)]
pub struct Sewn {
    /// The sewn body.
    pub body: Body,
    /// Whether it closed into a solid ([`stitch`]).
    pub closed: bool,
    /// Its edges still used by one face, as record edge indices of `body` ([`open_edges`]).
    pub open_edges: Vec<usize>,
}

/// Copies of `bodies` gathered into one body ([`gather`]) and sewn at `tolerance` ([`stitch`]),
/// with the edges left open. The bodies are unchanged.
///
/// # Errors
/// Those of [`gather`], [`stitch`] and [`open_edges`].
pub fn sew(bodies: &[&Body], tolerance: f64) -> Result<Sewn> {
    if !positive(tolerance) {
        return Err(Error::Argument);
    }
    let (body, closed) = stitch(gather(bodies)?, tolerance)?;
    let open_edges = open_edges(&body)?;
    Ok(Sewn {
        body,
        closed,
        open_edges,
    })
}

/// The record edge indices (in [`Body::to_record`]'s order) of `body`'s edges used by one face
/// once (`SmEdge::IsLamina`), ascending: the edges a sewing leaves open. An edge a face uses
/// twice (a seam) and an edge of two or more faces are not open. The order and the edges are
/// read in one call; the body is edited as [`Body::to_record`] edits it (each use given its UV
/// trim), its shape unchanged.
///
/// # Errors
/// Those of [`Body::to_record`]; the kernel's.
pub fn open_edges(body: &Body) -> Result<Vec<usize>> {
    body.with_record("stitch::open_edges", |b, _, order| {
        let mut open = Vec::new();
        for (i, &e) in order.edges.iter().enumerate() {
            if edge_is_lamina(b, e)? {
                open.push(i);
            }
        }
        Ok(open)
    })
}

/// A body with no lamina edge that is a manifold solid but has no material region (a closed
/// shell that came in already glued, such as a union of sheets) gets its void flags set by
/// nesting from the infinite region, as a stitch that closes the shell itself would: the space
/// the shell encloses becomes material. A body with a material region is left as it is.
fn fill_closed_shell(k: &mut Kernel, b: &mut Brep) -> solidcore::Result<()> {
    b.refresh_cached_topology();
    if !is_manifold_solid(b)? {
        return Ok(());
    }
    for r in bl::regions(b, None)? {
        if region_material(b, r)? {
            return Ok(());
        }
    }
    let old = b.editing_enabled();
    b.set_editing_enabled(false);
    let query = BrepQuery::of_brep(b);
    let r = find_and_set_infinite_region(k, b, &query, None, SetRegionVoidType::NestedSolid, None);
    b.set_editing_enabled(old);
    r
}

/// Whether `tolerance` is one a stitch takes: finite and positive.
fn positive(tolerance: f64) -> bool {
    tolerance.is_finite() && tolerance.partial_cmp(&0.0) == Some(std::cmp::Ordering::Greater)
}

/// Whether region `r` (a side's, `None` for a side with no region: void) is material
/// (`region_material`: a region the kernel is unsure of is refused).
fn material(b: &Brep, r: Option<RegionId>) -> solidcore::Result<bool> {
    r.map_or(Ok(false), |r| region_material(b, r))
}

/// The faces of `b` lying between two material regions.
fn faces_between_material(b: &Brep) -> solidcore::Result<Vec<FaceId>> {
    let mut inside = Vec::new();
    for f in bl::faces(b, None)? {
        if let [Some(r1), Some(r2)] = face_side_regions(b, f)? {
            if r1 != r2 && material(b, Some(r1))? && material(b, Some(r2))? {
                inside.push(f);
            }
        }
    }
    Ok(inside)
}

/// Each face use of `b` with whether the region on its side is material: a material region
/// is the union of the sides of the faces that bound it.
fn material_sides(b: &Brep) -> solidcore::Result<Vec<(FaceuseId, bool)>> {
    let mut sides = Vec::new();
    for f in bl::faces(b, None)? {
        let (x, y) = face_p2::faceuses(b, f)?;
        let [rx, ry] = face_side_regions(b, f)?;
        for (u, r) in [(x, rx), (y, ry)] {
            if let Some(u) = u {
                sides.push((u, material(b, r)?));
            }
        }
    }
    Ok(sides)
}

/// What a gluing did to the material, side by side against `before` ([`material_sides`]):
/// whether a side that was material is not now (a material region opened to the outside, or
/// a face use the gluing did not keep), and whether a side that was not material is now (a
/// space closed into a material region).
fn material_change(before: &[(FaceuseId, bool)], after: &Brep) -> solidcore::Result<(bool, bool)> {
    let now: std::collections::BTreeMap<FaceuseId, bool> =
        material_sides(after)?.into_iter().collect();
    let (mut opened, mut closed) = (false, false);
    for &(u, was) in before {
        match now.get(&u) {
            Some(&is) => {
                opened |= was && !is;
                closed |= !was && is;
            }
            None => opened |= was,
        }
    }
    Ok((opened, closed))
}

/// The edges of `b` with more than two faces (`edge::is_spine`).
fn spine_edges(b: &Brep) -> solidcore::Result<Vec<EdgeId>> {
    let mut spines = Vec::new();
    for e in bl::edges(b, None)? {
        if edge::is_spine(b, e)? {
            spines.push(e);
        }
    }
    Ok(spines)
}

/// The faces `inside` of `b` are inside the part and removed (`DeleteFace(f, TRUE, TRUE)` with
/// the B-rep open for editing): their regions are joined, and their edges and vertices nothing
/// else uses go with them.
fn remove_faces(k: &mut Kernel, b: &mut Brep, inside: Vec<FaceId>) -> Out<()> {
    let editing = b.editing_enabled();
    b.set_editing_enabled(true);
    let mut deleted = Ok(());
    {
        let mut state = ArenaNotifyState::new(b);
        let mut env = state.env(None);
        let mut marks = Marks::default();
        for f in inside {
            let options = DeleteFaceOptions {
                delete_edges_vertices: true,
                do_region_nesting: true,
                ..DeleteFaceOptions::default()
            };
            if let Err(e) = delete_face(k, b, &mut env, &mut marks, f, options) {
                deleted = Err(e);
                break;
            }
        }
    }
    b.set_editing_enabled(editing);
    b.refresh_cached_topology();
    deleted.map_err(status)
}

/// `b`, stitched as a manifold with `lamina` edges left free, those glued at `tolerance` to the
/// edges they lie on whatever uses those (`StitchFaces` with `bAllowSpineEdges`), on a copy,
/// judged side by side: each face use's side material or not, before the gluing and after
/// ([`material_change`]):
/// - nothing glued: `b` as it is;
/// - a side that was material is not after (the gluing opens a material region to the
///   outside: a sheet with no sector between the faces at its rim), whatever else it closed:
///   refused, [`Error::Unsupported`];
/// - no side that was not material is after (the sheet bounds nothing with the solid's
///   faces): `b` as the manifold stitch left it, its sheet's edges lamina, so the stitch reports
///   it not closed. Gluing onto shared edges is for closing a space; this is the contract, not a
///   fallback: nothing of the gluing is kept that the result does not say;
/// - otherwise the faces the gluing put between two material regions (those that were not
///   between two before it: a partition the body came with stays) are removed; an edge with
///   more than two faces that the body did not have before (one it came with, where a
///   partition meets the boundary, stays) is refused, [`Error::Unsupported`]; else the copy
///   is the result, with its count of lamina edges.
fn close_onto_shared_edges(
    k: &mut Kernel,
    b: Brep,
    tolerance: f64,
    lamina: &mut u32,
    requested: bool,
) -> solidcore::Result<Out<Brep>> {
    let mut c = brep_copy(k, &b)?;
    let sides = material_sides(&c)?;
    let partitions = faces_between_material(&c)?;
    let spines = spine_edges(&c)?;
    let stitched = if requested {
        stitch_faces_at_requested_tolerance(k, &mut c, tolerance, true)
    } else {
        stitch_faces(k, &mut c, tolerance, None, true)
    };
    let outcome = match stitched {
        Ok(o) => o,
        Err(e) => return Ok(Err(status(e))),
    };
    if outcome.stitched_edges == 0 {
        return Ok(Ok(b));
    }
    let (opened, closed) = material_change(&sides, &c)?;
    if opened {
        return Ok(Err(Error::Unsupported(
            "gluing a sheet onto shared edges would open the solid",
        )));
    }
    if !closed {
        return Ok(Ok(b));
    }
    let inside = faces_between_material(&c)?
        .into_iter()
        .filter(|f| !partitions.contains(f))
        .collect();
    if let Err(e) = remove_faces(k, &mut c, inside) {
        return Ok(Err(e));
    }
    if spine_edges(&c)?.iter().any(|e| !spines.contains(e)) {
        return Ok(Err(Error::Unsupported(
            "gluing a sheet onto shared edges leaves a new edge of more than two faces",
        )));
    }
    *lamina = outcome.lamina_edges;
    Ok(Ok(c))
}

/// `body`'s faces merged across their edges (`SmBrep::RemoveTopologicalEdgesAndVertices`),
/// keeping record edges `keep` (`order`; none: the kernel decides every edge); then the result
/// contract: faces left, and a solid in gives a solid proved valid and facing out.
///
/// This is [`merge_faces_with`] keeping [`KeptEdges::Record`] under [`Contract::Proved`], its
/// tolerances as the merge leaves them. Unlike most families' plain calls, the plain merge
/// proves: it is the one SolidCraft's Offset Faces clean-up has always run.
///
/// # Errors
/// [`Error::Argument`] for an index past the edges; [`Error::Empty`], [`Error::NotSolidBecause`];
/// the kernel's status.
pub fn merge_faces(body: Body, order: &Order, keep: &[usize]) -> Result<Body> {
    let options = MergeOptions {
        contract: Contract::Proved,
        grow_tolerances: false,
    };
    match merge_faces_with(body, KeptEdges::Record { order, edges: keep }, options)? {
        Ok(b) => Ok(b),
        // a record index never misses: only a pick by points does
        Err(_) => Err(Error::Argument),
    }
}

/// Which edges [`merge_faces_with`] keeps. Every other edge between two faces the kernel may
/// merge across; an edge named twice is kept once, and naming none leaves every edge to the
/// kernel.
#[derive(Clone, Copy, Debug)]
pub enum KeptEdges<'a> {
    /// The edges at these indices in the body's record, through `order` (the conversion's).
    Record {
        /// The record's entities as the kernel's.
        order: &'a Order,
        /// Indices into the record's edges.
        edges: &'a [usize],
    },
    /// The edges at these indices in the body's native edge list, the order [`pick::edges`]
    /// answers in.
    Native(&'a [usize]),
    /// Per point, the edge nearest it within `tolerance`, by [`crate::pick`]'s rule, picked on
    /// the body as it comes in. The first point that picks no edge, or is ambiguous, ends the
    /// call with its [`Miss`] and nothing merged.
    Nearest {
        /// The points, each near the edge it keeps.
        points: &'a [[f64; 3]],
        /// How far a point may be from its edge: finite, positive and below
        /// [`pick::MAX_TOLERANCE`].
        tolerance: f64,
    },
}

/// How [`merge_faces_with`] tests its body and what it requires of its result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MergeOptions {
    /// What a solid body must give ([`Contract`]). [`Contract::Closed`] (the default): a
    /// closed manifold body gives a closed manifold body, by the topology test alone
    /// ([`Error::NotSolid`] if not). [`Contract::Proved`]: a body proved valid and facing out
    /// gives one ([`Error::NotSolidBecause`] naming the test the result fails if not).
    pub contract: Contract,
    /// Grow the result's tolerances to cover marginal edge/vertex, vertex/face and edge/face
    /// gaps before the contract tests it (`SmBrep::ValidateAndUpdateTolerances` at check level
    /// 2, which never shrinks one). A body that already passes is unchanged. A failure of the
    /// update is no refusal: the result goes on to the contract's test as the update left it.
    pub grow_tolerances: bool,
}

/// `body`'s faces merged across their edges (`SmBrep::RemoveTopologicalEdgesAndVertices`),
/// keeping the edges `keep` names; the result's tolerances grown if `options` asks; then the
/// result contract `options` chooses: faces left ([`Error::Empty`] if not), and a solid in
/// gives a solid. A pick by points that chooses no edge comes back as its [`Miss`]
/// (`Ok(Err(..))`).
///
/// # Errors
/// [`Error::Argument`] for an index past the edges, or for a point not finite or a pick
/// tolerance out of range ([`KeptEdges::Nearest`]); [`Error::Empty`]; [`Error::NotSolid`] or
/// [`Error::NotSolidBecause`] by the contract; [`Error::Internal`] for a body a panic left
/// unfinished; the kernel's status.
///
/// # Examples
///
/// Two boxes side by side, united, have their shared wall's faces merged back into one box:
///
/// ```
/// use solidcore_ops::boolean::{boolean, BooleanOp};
/// use solidcore_ops::stitch::{merge_faces_with, KeptEdges, MergeOptions};
/// use solidcore_ops::make_box;
///
/// let a = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
/// let b = make_box([1.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
/// let joined = boolean(a, b, BooleanOp::Union).unwrap().unwrap();
/// let merged = merge_faces_with(joined, KeptEdges::Native(&[]), MergeOptions::default())
///     .unwrap()
///     .unwrap();
/// assert_eq!(merged.counts().unwrap(), [6, 12, 8]);
/// ```
// The body is consumed: its B-rep is taken out under the kernel's lock.
#[allow(clippy::needless_pass_by_value)]
pub fn merge_faces_with(
    body: Body,
    keep: KeptEdges<'_>,
    options: MergeOptions,
) -> Result<std::result::Result<Body, Miss>> {
    let recorded = match keep {
        KeptEdges::Record { order, edges } => Some(
            edges
                .iter()
                .map(|&i| order::edge(order, i))
                .collect::<Result<Vec<_>>>()?,
        ),
        KeptEdges::Native(_) | KeptEdges::Nearest { .. } => None,
    };
    let near = match keep {
        KeptEdges::Nearest { points, tolerance } => {
            Some((pick::checked(points, tolerance)?, tolerance))
        }
        KeptEdges::Record { .. } | KeptEdges::Native(_) => None,
    };
    if body.is_poisoned() {
        return Err(Error::Internal(
            "SmBrep::RemoveTopologicalEdgesAndVertices: the body was left unfinished by an earlier panic"
                .into(),
        ));
    }
    run_taking(
        "SmBrep::RemoveTopologicalEdgesAndVertices",
        &[("body", &body)],
        |k| {
            let mut b = std::mem::replace(&mut *body.lock(), Brep::new());
            let kept = match (keep, recorded, near) {
                (_, Some(edges), _) => edges,
                (KeptEdges::Native(indices), _, _) => match native_edges(&b, indices) {
                    Some(kept) => kept,
                    None => return Ok(Err(Error::Argument)),
                },
                (_, _, Some((points, tolerance))) => {
                    match pick::edges_of(k, &b, &points, tolerance)? {
                        // a picked index is always in the list
                        Ok(each) => native_edges(&b, &each).unwrap_or_default(),
                        Err(m) => return Ok(Ok(Err(m))),
                    }
                }
                _ => Vec::new(),
            };
            let expect = match options.contract {
                Contract::Proved => Expect::of(k, &mut b)?,
                Contract::Closed => Expect::under(k, &mut b, Proof::default(), Contract::Closed)?,
            };
            let keep_edges = (!kept.is_empty()).then_some(kept.as_slice());
            if let Err(e) = remove_topological_edges_and_vertices(k, &mut b, keep_edges, None) {
                return Ok(Err(status(e)));
            }
            b.refresh_cached_topology();
            if options.grow_tolerances {
                // tolerances only grow; a failed update leaves the test below to judge
                let _ = validate_and_update_tolerances(
                    k,
                    &mut b,
                    false,
                    None,
                    CheckLevel::Level2 as u8,
                );
            }
            let made = match options.contract {
                Contract::Proved => finish(k, b, expect)?,
                Contract::Closed => finish_under(k, b, expect, Contract::Closed)?.map(|(b, _)| b),
            };
            Ok(made.map(|b| Ok(Body::new(b))))
        },
    )?
}

/// Most vertices one [`join_edges_at`] takes.
pub const MAX_JOINS: usize = 4096;

/// A copy of `body` with the two edges at each record vertex `vertices` names (`order`: the
/// record's) joined into one edge and the vertex taken out, with the result's history in its
/// record order: each face the one it was, a joined edge from both edges. Every other face,
/// edge and vertex stays as it is, and so does `body`.
///
/// What joins (the kernel's `remove_topological_joins_between_curves`, upstream's
/// `IsTopologicalVertex` and `RemoveTopologicalEdgesAndVertices` on those vertices alone, but
/// for the test that two curved edges meet at one parameter of their curves):
/// - only those two edges meet at the vertex, and it marks no pole or seam;
/// - they leave it in one direction, to the kernel's angle tolerance (`tol::ANG_TOL_DEG`);
/// - two straight edges lie in one line; two edges that are not both straight are pieces of
///   one curve, split at a point or sewn from two sheets with each curve held its own way (two
///   pieces of one arc): at any parameters they must agree to second order there, to within
///   the joined edge's tolerance over the shorter edge, so a line running tangent into an arc
///   stays two edges;
/// - each is the vertex of exactly two edges (a vertex that only marks a point on a face, a
///   vertex loop, is none);
/// - joining them grows no tolerance, nor does writing the result out (its history's export
///   builds the UV trims a use lacks, as [`Body::to_record`] does, which may raise an edge):
///   every edge and vertex keeps its tolerance.
///
/// For an application that sews a face along part of a longer edge: Surface Extend's side
/// lengthened along part of the edge of the face next to it (tangency-labs/solidcraft#30988)
/// joins that face's two edges where the side used to end, before the side is sewn to it again.
///
/// # Errors
/// [`Error::Argument`] for no vertices, more than [`MAX_JOINS`] or an index past the vertices;
/// [`Error::Unsupported`] where a vertex is not joined (any of the above does not hold); the
/// kernel's.
pub fn join_edges_at(body: &Body, order: &Order, vertices: &[usize]) -> Result<(Body, History)> {
    if vertices.is_empty() || vertices.len() > MAX_JOINS {
        return Err(Error::Argument);
    }
    let (result, mapped) = body.copy_with_order(order)?;
    let mut picked: Vec<VertexId> = Vec::with_capacity(vertices.len());
    for &i in vertices {
        let v = order::vertex(&mapped, i)?;
        if !picked.contains(&v) {
            picked.push(v);
        }
    }
    let before = with_body("join_edges_at", &result, |_, b| Ok(Some(tolerances(b))))?;
    let history = history::recorded(&result, &mapped, Made::Plain, || {
        let joined = with_body("join_edges_at", &result, |k, b| joined_at(k, b, &picked))?;
        if joined {
            Ok(())
        } else {
            Err(Error::Unsupported(
                "joining two edges at a vertex where they turn, or where more than two edges meet",
            ))
        }
    })?;
    // the history's export builds the UV trims a use lacks, which may raise its edge: checked
    // after it, on every edge and vertex the join kept
    let widened = with_body("join_edges_at", &result, |_, b| {
        Ok(before.as_ref().is_some_and(|before| widened(b, before)))
    })?;
    if widened {
        return Err(Error::Unsupported(
            "joining edges of a body whose written-out result widens an edge or a vertex",
        ));
    }
    Ok((result, history))
}

/// [`join_edges_at`]'s edit: the edges at each of `vertices` joined; whether every one was.
/// Each must be the vertex of exactly two edges, and each join takes one edge out: a vertex
/// that only marks a point on a face (a vertex loop), which the kernel's join deletes with its
/// loop, is no join.
fn joined_at(k: &mut Kernel, b: &mut Brep, vertices: &[VertexId]) -> solidcore::Result<bool> {
    b.refresh_cached_topology();
    for &v in vertices {
        if solidcore::topology::vertex::edges(b, v, None)?.len() != 2 {
            return Ok(false);
        }
    }
    let edges = b.edge_list().len();
    remove_topological_joins_between_curves(k, b, vertices)?;
    b.refresh_cached_topology();
    Ok(vertices.iter().all(|&v| b.vertex(v).is_err())
        && b.edge_list().len() + vertices.len() == edges)
}

/// The tolerances of a B-rep's edges and vertices, by id.
struct Tolerances {
    edges: Vec<(EdgeId, f64)>,
    vertices: Vec<(VertexId, f64)>,
}

/// The tolerances of `b`'s edges and vertices.
fn tolerances(b: &Brep) -> Tolerances {
    Tolerances {
        edges: b.edges().iter().map(|(e, r)| (e, r.tolerance)).collect(),
        vertices: b.vertices().iter().map(|(v, r)| (v, r.tolerance)).collect(),
    }
}

/// Whether an edge or vertex of `b` that `before` holds has a larger tolerance now.
fn widened(b: &Brep, before: &Tolerances) -> bool {
    before
        .edges
        .iter()
        .any(|&(e, t)| b.edge(e).is_ok_and(|r| r.tolerance > t))
        || before
            .vertices
            .iter()
            .any(|&(v, t)| b.vertex(v).is_ok_and(|r| r.tolerance > t))
}

/// The edges at `indices` in `b`'s native edge list, each once, in the order first named;
/// `None` for an index past the list.
fn native_edges(b: &Brep, indices: &[usize]) -> Option<Vec<EdgeId>> {
    let all = b.edge_list();
    let mut seen = vec![false; all.len()];
    let mut kept = Vec::with_capacity(indices.len());
    for &i in indices {
        let e = *all.get(i)?;
        if let Some(flag) = seen.get_mut(i) {
            if !*flag {
                *flag = true;
                kept.push(e);
            }
        }
    }
    Some(kept)
}

#[cfg(test)]
// The tests build their sheets and pick split points (an edge's middle); ops itself computes none.
#[allow(clippy::disallowed_methods)]
#[path = "stitch_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
