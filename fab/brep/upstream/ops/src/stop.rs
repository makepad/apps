//! Walls stopped where they first run into bodies (a surface extrude To Next): the bodies in
//! the walls' way imprinted on them one by one, the pieces joined to the walls' start kept, and
//! each kept piece checked to lie on the start side of every edge a body cut.
//!
//! Each face and edge of the walls, and each edge of a body, is tagged before the imprints
//! ([`crate::provenance`]), and the kernel's edits carry the tags through: so after the imprints
//! each face says which face of the walls it is a piece of, and each edge whether a body cut it
//! (an edge new where the faces met, or a body's own edge). Ops sequences the kernel's calls (the
//! imprint, the record, the side of each cut edge a kept face lies on, proved by the kernel along
//! the whole edge, the faces taken out) and compares what they
//! return; it computes nothing itself.
//!
//! An extension of a surface up to a whole body ([`stop_extension`]) stops the same way: its start
//! is the surface it extends, and on past a cut edge is away from that surface.
//!
//! Upstream: none (a SolidCraft workflow over `SmApiBooleanWithOptions(SM_BO_IMPRINT)`,
//! `SmEdgeuse::EvaluateBinormal` and `SmBrep::RemoveFaces`).
//!
//! Deviations: none.

use std::collections::BTreeSet;

use solidcore::nurbs::b_spline_surface_n_lib::p2::OrientType;
use solidcore::query::api_queries::{
    edgeuse_binormal_away_from, unit_direction, vertex_match_tolerance,
};
use solidcore::query::tangent_edge::{side_along, SideAlong};
use solidcore::topology::edgeuse::p1 as eu1;
use solidcore::topology::{edge, face, EdgeId};
use solidcore::{EntityRef, Point3, Vec3};
use solidcore_record::brep::Brep as Record;

use crate::body::Body;
use crate::boolean::{boolean, imprint, imprint_edges, intersect_copies, union_all, BooleanOp};
use crate::measure::{box_max_distance_to_point, points_meet};
use crate::order::{self, Order};
use crate::pick::{self, Miss};
use crate::provenance::{self, Carrier, Provenance, FIRST_ID};
use crate::session::with_body;
use crate::trim::remove_faces;
use crate::{Error, Result};

/// The most bodies one [`stop_at_bodies`] cuts with.
pub const MAX_BODIES: usize = 10_000;

/// The most start points one [`stop_at_bodies`] takes.
pub const MAX_STARTS: usize = 100_000;

/// Where along each cut edge an extension's check ([`stop_extension`]) looks at the side a
/// kept piece lies on, as fractions of the edge's interval. To Next's check ([`stop_at_bodies`])
/// proves it over the whole edge instead.
const SIDE_SAMPLES: [f64; 7] = [0.125, 0.25, 0.375, 0.5, 0.625, 0.75, 0.875];

/// How far a kept piece may run on along the walls' direction across a cut edge: the cosine of
/// the binormal into it with that direction.
const ON_PAST: f64 = 1e-6;

/// [`ON_PAST`] the other way: a piece leads back toward the original surface across a cut edge
/// where the binormal into it has a part toward the surface below this ([`facing_back`]).
const BACK_PAST: f64 = -1e-6;

/// What a face or edge stands for through the imprints: for a face, the record faces of the
/// walls it is a piece of; for an edge, whether it is a body's own edge. An edge carrying none
/// is new: where a body's face met the walls. `far`: the edge is (a piece of) the far end of an
/// extension ([`far_edges`]).
#[derive(Clone, Debug, Default, PartialEq)]
struct Piece {
    faces: BTreeSet<usize>,
    body: bool,
    far: bool,
}

impl Piece {
    fn joined(&self, other: &Piece) -> Piece {
        Piece {
            faces: self.faces.union(&other.faces).copied().collect(),
            body: self.body || other.body,
            far: self.far || other.far,
        }
    }

    fn join(&self, with: Option<&Piece>) -> Piece {
        with.map_or_else(|| self.clone(), |w| self.joined(w))
    }
}

/// A split child, a merge's result and the entity a coincidence lands on each take the origins
/// of both: so an edge of the walls that a body's edge lies on is cut, as the body's edge is.
impl Provenance for Piece {
    const ID: u64 = FIRST_ID + 20;
    fn split(&self, child: Option<&Self>) -> Option<Self> {
        Some(self.join(child))
    }
    fn merge(&self, result: Option<&Self>) -> Option<Self> {
        Some(self.join(result))
    }
    fn coincident(&self, onto: Option<&Self>) -> Option<Self> {
        Some(self.join(onto))
    }
}

/// The walls [`stop_at_bodies`] kept: their record, and for each of its faces (in record order)
/// the record face of the walls it is a piece of.
#[derive(Clone, Debug)]
pub struct Stopped {
    /// The kept walls.
    pub record: Record,
    /// For each face of `record`, the face of the walls it is a piece of.
    pub from: Vec<usize>,
}

/// The walls of a surface extrude (`walls`, its record order `order`, swept along the
/// direction `along`, of any length) cut where they first run into `bodies`: each body's faces
/// exactly as they are, bounded where they end and never extended (the kernel's imprint of each body in turn).
/// The pieces kept are those joined to the walls' start without crossing an edge a body cut:
/// `starts` are corners of the walls at their start, one on each chain, matched to the vertices
/// within ten times the largest tolerance (the record's, an edge's, or 1e-9 of the walls' size).
///
/// Each kept piece must lie on the start side of every cut edge bounding it: the kernel's
/// binormal of the edge use, into the piece, never runs on with `along`, proved over the whole
/// edge (the kernel's `side_along`, never at sample points). A piece that runs on past a body beside it (a body covering only part of a wall, the
/// wall running past its side) is refused: keeping it would keep wall above that body.
///
/// `None` when no body cut the walls. The bodies and the walls are unchanged.
///
/// # Errors
/// - [`Error::Argument`]: no start, more than [`MAX_STARTS`] starts or [`MAX_BODIES`] bodies, a
///   coordinate that is not finite, or an `along` of no length;
/// - [`Error::Unsupported`]: a kept piece that runs on past the side of a body in its way, or one
///   whose side of a cut edge is not proved;
/// - [`Error::Internal`]: a piece that comes from no face of the walls, or no piece holding a
///   start;
/// - the kernel's errors (those of [`imprint`] and [`remove_faces`] too).
pub fn stop_at_bodies(
    walls: &Body,
    order: &Order,
    bodies: &[&Body],
    starts: &[[f64; 3]],
    along: [f64; 3],
) -> Result<Option<Stopped>> {
    let finite = |p: &[f64; 3]| p.iter().all(|x| x.is_finite());
    if starts.is_empty()
        || starts.len() > MAX_STARTS
        || bodies.len() > MAX_BODIES
        || !starts.iter().all(finite)
        || !finite(&along)
    {
        return Err(Error::Argument);
    }
    let along =
        unit_direction(Vec3::new(along[0], along[1], along[2])).map_err(|_| Error::Argument)?;
    provenance::take::<Piece>()?;
    let (cur, mapped) = walls.copy_with_order(order)?;
    tag(&cur, &mapped, &[])?;
    let Some(cur) = imprinted(cur, bodies)? else {
        return Ok(None);
    };
    let (record, rorder) = cur.to_record()?;
    let Edges { cut, .. } = Edges::of(&cur, &rorder);
    // The kernel edges a body cut.
    let cut_edges: Vec<EdgeId> = rorder
        .edges
        .iter()
        .zip(&cut)
        .filter(|(_, c)| **c)
        .map(|(e, _)| *e)
        .collect();
    let kept = kept_regions(&cur, &record, &cut, starts)?;
    runs_on_past(&cur, &rorder, &listed(&kept, true), &cut_edges, along)?;
    taken(cur, &rorder, &kept).map(Some)
}

/// A surface's extension `long` (its record order `order`), which runs on past the edges it was
/// extended across, cut where it first runs into `body`: the body's faces exactly as they are,
/// bounded where they end and never extended (the kernel's imprint). `original` is the surface
/// before it was extended, and `inside` points inside its faces: the pieces kept are those
/// joined to them without crossing an edge the body cut.
///
/// `None` when part of the extension never meets the body: its far end (a boundary edge of
/// `long` that continues none of `original`'s) is joined to the surface, or the body cuts
/// nothing.
///
/// Each kept piece must lie on the surface's side of every cut edge bounding it: the kernel's
/// binormal of the edge use, into the piece, never leads away from the original surface's point
/// nearest the edge there (sampled along the edge). A piece that runs on past a side of the body
/// is refused, as [`stop_at_bodies`] refuses it, and so is a body that cuts the original surface
/// itself. The bodies are unchanged.
///
/// # Errors
/// - [`Error::Argument`]: no point inside, more than [`MAX_STARTS`] of them, or a coordinate that
///   is not finite;
/// - [`Error::Unsupported`]: a kept piece that runs on past the side of the body, a body that
///   cuts the original surface, or a point equally near two pieces;
/// - [`Error::Internal`]: a piece that comes from no face of the extension, or a point inside
///   that is on no piece;
/// - the kernel's errors (those of [`imprint`] and [`remove_faces`] too).
pub fn stop_extension(
    long: &Body,
    order: &Order,
    original: &Body,
    inside: &[[f64; 3]],
    body: &Body,
) -> Result<Option<Stopped>> {
    if inside.is_empty()
        || inside.len() > MAX_STARTS
        || !inside.iter().flatten().all(|x| x.is_finite())
    {
        return Err(Error::Argument);
    }
    let (before, border) = original.to_record()?;
    let (lo, hi) = original.bounds()?;
    let accept = vertex_match_tolerance(
        largest_tolerance(&before),
        box_max_distance_to_point(lo, hi, lo)?,
    );
    provenance::take::<Piece>()?;
    let (cur, mapped) = long.copy_with_order(order)?;
    let far = far_edges(&cur, original, &before, &border, accept)?;
    tag(&cur, &mapped, &far)?;
    let Some(cur) = imprinted(cur, &[body])? else {
        return Ok(None);
    };
    let (record, rorder) = cur.to_record()?;
    let Edges { cut, far } = Edges::of(&cur, &rorder);
    let feet = cut_feet(&cur, &record, &rorder, &cut, original, &border, accept)?;
    let kept = regions_at(&cur, &record, &rorder, &cut, inside, accept)?;
    let reached = record.edges.iter().zip(&far).any(|(edge, far)| {
        *far && edge
            .uses
            .iter()
            .any(|u| kept.get(u.face as usize).copied().unwrap_or(false))
    });
    if reached {
        return Ok(None);
    }
    runs_away(&cur, &rorder, &listed(&kept, true), &feet)?;
    taken(cur, &rorder, &kept).map(Some)
}

/// The most faces of a body [`faces_met_first`] reports.
pub const MAX_MET_FACES: usize = 1_000;

/// How many points along each edge met first [`faces_met_first`] gives.
const MET_POINTS: usize = SIDE_SAMPLES.len();

/// A face of a body that an extension meets first ([`faces_met_first`]).
#[derive(Clone, Debug, PartialEq)]
pub struct MetFirst {
    /// The face, in the body's record order.
    pub face: usize,
    /// Points along the edges where the extension meets it first ([`MET_POINTS`] on each, inside
    /// the edge): where a cut that stops the extension on this face must end.
    pub points: Vec<[f64; 3]>,
}

/// The record faces of `body` (in its record order `body_order`) that the extension `long` (its
/// record order `order`) of the surface `original` first meets: the body imprinted on the
/// extension (the kernel's imprint, every edge it places counted, so a sheet that ends inside the
/// extension and cuts it only along a slit is met too: [`imprint_edges`]), the pieces joined to
/// `inside` kept, and of the edges the body placed that bound a kept piece, those the piece lies
/// before somewhere: the kernel's binormal of an edge use on the piece, into it, leads back toward
/// the original surface's point nearest the edge by more than [`ON_PAST`] at a sample
/// ([`facing_back`]). Each such edge lies on a face of the body (the kernel's classification of
/// its middle, [`Body::face_at`]): those faces, least first, each with points along its edges.
///
/// A side of the body the extension runs along (the binormal square to the way back) and its far
/// side (the piece runs on past it) are not met first; a closed edge round a post is, by its near
/// half. Where the body is smaller than the extension, so that [`stop_extension`] finds part of
/// it that never meets the body, these are the faces whose surfaces, extended, may stop the rest;
/// the caller cuts with them and checks that the cut ends on the points given.
///
/// Empty where the body places nothing on the extension, or nothing it meets from in front.
///
/// # Errors
/// - [`Error::Argument`]: no point inside, more than [`MAX_STARTS`] of them, or a coordinate that
///   is not finite;
/// - [`Error::Unsupported`]: a body that cuts the original surface itself, a point inside equally
///   near two pieces, or more than [`MAX_MET_FACES`] faces met first;
/// - [`Error::Internal`]: a point inside that is on no piece;
/// - the kernel's errors (those of [`imprint_edges`] too).
pub fn faces_met_first(
    long: &Body,
    order: &Order,
    original: &Body,
    inside: &[[f64; 3]],
    body: &Body,
    body_order: &Order,
) -> Result<Vec<MetFirst>> {
    if inside.is_empty()
        || inside.len() > MAX_STARTS
        || !inside.iter().flatten().all(|x| x.is_finite())
    {
        return Err(Error::Argument);
    }
    let (before, border) = original.to_record()?;
    let (lo, hi) = original.bounds()?;
    let accept = vertex_match_tolerance(
        largest_tolerance(&before),
        box_max_distance_to_point(lo, hi, lo)?,
    );
    provenance::take::<Piece>()?;
    let (cur, mapped) = long.copy_with_order(order)?;
    let far = far_edges(&cur, original, &before, &border, accept)?;
    tag(&cur, &mapped, &far)?;
    let Some(cur) = imprinted_by(cur, &[body], imprint_edges)? else {
        return Ok(Vec::new());
    };
    let (record, rorder) = cur.to_record()?;
    let Edges { cut, .. } = Edges::of(&cur, &rorder);
    let feet = cut_feet(&cur, &record, &rorder, &cut, original, &border, accept)?;
    let kept = regions_at(&cur, &record, &rorder, &cut, inside, accept)?;
    let front = facing_back(&cur, &rorder, &listed(&kept, true), &feet)?;
    // An imprinted edge lies on the body's face within its own tolerance.
    let (clo, chi) = cur.bounds()?;
    let reach = vertex_match_tolerance(
        largest_tolerance(&record),
        box_max_distance_to_point(clo, chi, clo)?,
    );
    let mut met: Vec<MetFirst> = Vec::new();
    for e in front {
        let Some(i) = rorder.edges.iter().position(|x| *x == e) else {
            continue;
        };
        let middle = cur.edge_middle(&rorder, i)?;
        let Some(face) = body.face_at(body_order, middle, reach)? else {
            continue;
        };
        let points = cur.edge_points(&rorder, i, MET_POINTS)?;
        if let Some(m) = met.iter_mut().find(|m| m.face == face) {
            m.points.extend(points);
        } else if met.len() >= MAX_MET_FACES {
            return Err(Error::Unsupported(
                "the extension meets too many faces of the body first",
            ));
        } else {
            met.push(MetFirst { face, points });
        }
    }
    met.sort_by_key(|m| m.face);
    Ok(met)
}

/// The edges the body cut (`feet`, each with the original surface's points nearest it) that
/// bound a kept face (record faces `kept` of `cur`, order `order`) from in front somewhere: the
/// kernel's binormal of an edge use on the face, pointing into it, leads back toward the original
/// surface by more than [`ON_PAST`] at a sample ([`faces_met_first`]). Each use on the face is
/// looked at (a slit has one on either side), the same-oriented ones where the face has any,
/// else every one.
///
/// # Errors
/// The kernel's, for a sample it cannot evaluate.
fn facing_back(cur: &Body, order: &Order, kept: &[usize], feet: &[Feet]) -> Result<Vec<EdgeId>> {
    let faces = kept
        .iter()
        .map(|&f| order::face(order, f))
        .collect::<Result<Vec<_>>>()?;
    with_body("faces_met_first", cur, |k, b| {
        let mut out: Vec<EdgeId> = Vec::new();
        for &f in &faces {
            for e in face::edges(b, f, None, false, None)? {
                if out.contains(&e) {
                    continue;
                }
                let Some((_, at)) = feet.iter().find(|(c, _)| *c == e) else {
                    continue;
                };
                let mut on_face = Vec::new();
                for eu in edge::edgeuses(b, e, None, None)? {
                    if eu1::face(b, eu)? == Some(f) {
                        on_face.push((eu, eu1::orientation(b, eu)? == OrientType::Same));
                    }
                }
                let any_same = on_face.iter().any(|(_, same)| *same);
                let mut back = false;
                for (eu, same) in on_face {
                    if any_same && !same {
                        continue;
                    }
                    for (s, foot) in SIDE_SAMPLES.into_iter().zip(at) {
                        let Some([x, y, z]) = *foot else {
                            continue;
                        };
                        let Some(part) =
                            edgeuse_binormal_away_from(k, b, eu, s, Point3::new(x, y, z))?
                        else {
                            continue;
                        };
                        back |= part < BACK_PAST;
                    }
                }
                if back {
                    out.push(e);
                }
            }
        }
        Ok(Ok(out))
    })?
}

/// The largest tolerance in `record`: its own or an edge's.
fn largest_tolerance(record: &Record) -> f64 {
    record
        .edges
        .iter()
        .map(|e| e.tolerance)
        .fold(record.tolerance, f64::max)
}

/// The positions in `flags` that hold `want`.
fn listed(flags: &[bool], want: bool) -> Vec<usize> {
    flags
        .iter()
        .enumerate()
        .filter(|(_, f)| **f == want)
        .map(|(i, _)| i)
        .collect()
}

/// The far end of an extension `long` of `original` (record `before`, order `border`): the
/// boundary edges of `long` that the middle of no boundary edge of `original` lies on (within
/// `accept`), less the sides. An edge `original` keeps, lengthened or not, holds that middle.
///
/// A side runs out from a corner of `original`'s boundary to the far end: a law strip's end
/// ruling, or a natural extension's side run square to its edge, neither holding a middle. So an
/// edge through a corner is a side when one of its ends is a vertex of an edge that is plainly
/// far, through no middle and no corner. Elsewhere it stays far: the far meridian of a sphere's
/// lune runs from pole to pole, and a cone patch's far ruling leaves its apex for the continued
/// rim, which holds a middle.
fn far_edges(
    long: &Body,
    original: &Body,
    before: &Record,
    border: &Order,
    accept: f64,
) -> Result<Vec<EdgeId>> {
    let mut middles = Vec::new();
    let mut corners: Vec<[f64; 3]> = Vec::new();
    for (i, e) in before.edges.iter().enumerate() {
        if e.uses.len() == 1 {
            middles.push(original.edge_middle(border, i)?);
            for v in e.vertices {
                if let Some(p) = before.vertices.get(v as usize).map(|x| x.point) {
                    if !corners.contains(&p) {
                        corners.push(p);
                    }
                }
            }
        }
    }
    let (record, order) = long.to_record()?;
    let on = |i: usize, points: &[[f64; 3]]| -> Result<bool> {
        for &m in points {
            let nearest = long.edge_closest_point(&order, i, m)?;
            if nearest.is_some_and(|n| n.distance <= accept) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    // The boundary edges holding no middle, each with whether it passes through a corner.
    let mut open = Vec::new();
    for (i, e) in record.edges.iter().enumerate() {
        if e.uses.len() == 1 && !on(i, &middles)? {
            open.push((i, e.vertices, on(i, &corners)?));
        }
    }
    let plainly: Vec<u32> = open
        .iter()
        .filter(|(_, _, corner)| !corner)
        .flat_map(|(_, v, _)| *v)
        .collect();
    let mut far = Vec::new();
    for (i, vertices, corner) in open {
        let side = corner && vertices.iter().any(|v| plainly.contains(v));
        if !side {
            far.push(order::edge(&order, i)?);
        }
    }
    Ok(far)
}

/// Tags the faces and edges of `cur` (in the record order `mapped`) before the imprints, the
/// edges `far` as the far end.
fn tag(cur: &Body, mapped: &Order, far: &[EdgeId]) -> Result<()> {
    let mut b = cur.lock();
    for (i, &f) in mapped.faces.iter().enumerate() {
        let piece = Piece {
            faces: BTreeSet::from([i]),
            ..Piece::default()
        };
        provenance::attach(&mut b, EntityRef::Face(f), piece)?;
    }
    for &e in &mapped.edges {
        let piece = Piece {
            far: far.contains(&e),
            ..Piece::default()
        };
        provenance::attach(&mut b, EntityRef::Edge(e), piece)?;
    }
    Ok(())
}

/// `cur` with each of `bodies` imprinted on it in turn, or `None` when none cut it.
fn imprinted(cur: Body, bodies: &[&Body]) -> Result<Option<Body>> {
    imprinted_by(cur, bodies, imprint)
}

/// [`imprinted`] by `how` (an imprint and whether it changed `cur`), or `None` when it changed
/// nothing.
fn imprinted_by(
    mut cur: Body,
    bodies: &[&Body],
    how: fn(Body, Body) -> Result<(Body, bool)>,
) -> Result<Option<Body>> {
    let mut met = false;
    for body in bodies {
        let tool = body.copy()?;
        {
            let mut t = tool.lock();
            for e in t.edge_list().to_vec() {
                let piece = Piece {
                    body: true,
                    ..Piece::default()
                };
                provenance::attach(&mut t, EntityRef::Edge(e), piece)?;
            }
        }
        let (next, changed) = how(cur, tool)?;
        cur = next;
        met |= changed;
    }
    Ok(met.then_some(cur))
}

/// What the record edges of the imprinted walls are, by their tags.
struct Edges {
    /// A body cut it.
    cut: Vec<bool>,
    /// It is (a piece of) the far end.
    far: Vec<bool>,
}

impl Edges {
    fn of(cur: &Body, rorder: &Order) -> Edges {
        let b = cur.lock();
        let (cut, far) = rorder
            .edges
            .iter()
            .map(
                |&e| match provenance::read::<Piece>(&b, EntityRef::Edge(e)) {
                    Some(p) => (p.body, p.far),
                    None => (true, false),
                },
            )
            .unzip();
        Edges { cut, far }
    }
}

/// The pieces `kept` of the imprinted walls `cur` (order `rorder`) alone, each with the face of
/// the walls it is a piece of.
fn taken(cur: Body, rorder: &Order, kept: &[bool]) -> Result<Stopped> {
    let dropped = listed(kept, false);
    let left = if dropped.is_empty() {
        cur
    } else {
        remove_faces(&cur, rorder, &dropped)?
    };
    let (record, lorder) = left.to_record()?;
    let from = {
        let b = left.lock();
        lorder
            .faces
            .iter()
            .map(|&f| {
                provenance::read::<Piece>(&b, EntityRef::Face(f))
                    .and_then(|p| p.faces.first().copied())
            })
            .collect::<Option<Vec<usize>>>()
    };
    let from = from.ok_or_else(|| {
        Error::Internal("stop_at_bodies: a piece comes from no face of the walls".into())
    })?;
    Ok(Stopped { record, from })
}

/// The region face `i` belongs to: the root of its chain in `parent` (union-find).
fn root(parent: &[usize], mut i: usize) -> usize {
    while let Some(&p) = parent.get(i).filter(|p| **p != i) {
        i = p;
    }
    i
}

/// Which record faces of the imprinted walls `cur` (record `record`, the edges a body cut
/// `cut`) are kept: the regions, faces joined across edges no body cut, that hold a vertex at
/// one of `starts`.
fn kept_regions(
    cur: &Body,
    record: &Record,
    cut: &[bool],
    starts: &[[f64; 3]],
) -> Result<Vec<bool>> {
    let parent = joined(record, cut);
    let (lo, hi) = cur.bounds()?;
    let size = box_max_distance_to_point(lo, hi, lo)?;
    let accept = vertex_match_tolerance(largest_tolerance(record), size);
    let mut at_start = Vec::new();
    for v in &record.vertices {
        let mut at = false;
        for s in starts {
            if points_meet(v.point, *s, accept)? {
                at = true;
                break;
            }
        }
        at_start.push(at);
    }
    let mut wanted = BTreeSet::new();
    for edge in &record.edges {
        if edge
            .vertices
            .iter()
            .any(|v| at_start.get(*v as usize).copied().unwrap_or(false))
        {
            wanted.extend(edge.uses.iter().map(|u| root(&parent, u.face as usize)));
        }
    }
    if wanted.is_empty() {
        return Err(Error::Internal(
            "stop_at_bodies: no piece of the walls holds their start".into(),
        ));
    }
    Ok((0..parent.len())
        .map(|f| wanted.contains(&root(&parent, f)))
        .collect())
}

/// The regions of a record's faces, joined across the edges no body cut (`cut`), as chains for
/// [`root`].
fn joined(record: &Record, cut: &[bool]) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..record.faces.len()).collect();
    for (e, edge) in record.edges.iter().enumerate() {
        if cut.get(e).copied().unwrap_or(true) {
            continue;
        }
        let faces: Vec<usize> = edge.uses.iter().map(|u| u.face as usize).collect();
        for pair in faces.windows(2) {
            let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let (a, b) = (root(&parent, a), root(&parent, b));
            if let Some(slot) = parent.get_mut(a.max(b)) {
                *slot = a.min(b);
            }
        }
    }
    parent
}

/// Which record faces of the imprinted extension `cur` (record `record`, order `rorder`, the edges
/// the body cut `cut`) are kept: the regions that hold a face one of the points `inside` lies on,
/// within `accept`.
fn regions_at(
    cur: &Body,
    record: &Record,
    rorder: &Order,
    cut: &[bool],
    inside: &[[f64; 3]],
    accept: f64,
) -> Result<Vec<bool>> {
    let picked = pick::faces(cur, inside, accept)?.map_err(|m| match m {
        Miss::None(_) => Error::Internal(
            "stop_extension: a point inside the surface is on no piece of its extension".into(),
        ),
        Miss::Ambiguous(_) => Error::Unsupported(
            "a point inside the surface is as near one piece of its extension as another",
        ),
    })?;
    let native = cur.lock().face_list().to_vec();
    let parent = joined(record, cut);
    let mut wanted = BTreeSet::new();
    for i in picked {
        let at = native
            .get(i)
            .and_then(|f| rorder.faces.iter().position(|r| r == f))
            .ok_or_else(|| {
                Error::Internal("stop_extension: a picked piece is not in the record".into())
            })?;
        wanted.insert(root(&parent, at));
    }
    Ok((0..parent.len())
        .map(|f| wanted.contains(&root(&parent, f)))
        .collect())
}

/// A cut edge and the original surface's points nearest it ([`cut_feet`]).
type Feet = (EdgeId, Vec<Option<[f64; 3]>>);

/// For each kernel edge the body cut (`cut`, of the imprinted extension `cur`), the point of the
/// original surface nearest it at each of [`SIDE_SAMPLES`]; `None` at a sample on the original
/// surface's own boundary, where the body only touches its start. A cut that runs through the
/// original surface is refused: the surface already meets the body there.
fn cut_feet(
    cur: &Body,
    record: &Record,
    rorder: &Order,
    cut: &[bool],
    original: &Body,
    border: &Order,
    accept: f64,
) -> Result<Vec<Feet>> {
    let faces: Vec<usize> = (0..border.faces.len()).collect();
    let mut out = Vec::new();
    for (i, edge) in record.edges.iter().enumerate() {
        if !cut.get(i).copied().unwrap_or(true) {
            continue;
        }
        let mut feet = Vec::with_capacity(SIDE_SAMPLES.len());
        for p in cur.edge_points(rorder, i, SIDE_SAMPLES.len())? {
            let nearest = original.closest_to_point(border, &faces, &[], p)?;
            let Some(nearest) = nearest else {
                return Err(Error::Internal(
                    "stop_extension: no point of the surface is nearest its extension's cut".into(),
                ));
            };
            let on = nearest.distance <= accept;
            if on && edge.uses.len() > 1 {
                return Err(Error::Unsupported(
                    "the surface already meets the body it would extend up to",
                ));
            }
            feet.push((!on).then_some(nearest.to));
        }
        out.push((order::edge(rorder, i)?, feet));
    }
    Ok(out)
}

/// Refuses a kept face (record faces `kept` of `cur`, order `order`) that runs on away from the
/// original surface across one of the edges the body cut (`feet`, each edge's nearest points of
/// that surface): there the kernel's binormal of the face's edge use, pointing into the face,
/// leads away from it. A sample at the nearest point itself decides nothing.
///
/// # Errors
/// The kernel's, for a sample it cannot evaluate: the side there is not known.
fn runs_away(cur: &Body, order: &Order, kept: &[usize], feet: &[Feet]) -> Result<()> {
    let faces = kept
        .iter()
        .map(|&f| order::face(order, f))
        .collect::<Result<Vec<_>>>()?;
    with_body("stop_extension", cur, |k, b| {
        for &f in &faces {
            for e in face::edges(b, f, None, false, None)? {
                let Some((_, at)) = feet.iter().find(|(c, _)| *c == e) else {
                    continue;
                };
                let Some(eu) = edge::edgeuse_of_face(b, e, Some(f))? else {
                    continue;
                };
                for (s, foot) in SIDE_SAMPLES.into_iter().zip(at) {
                    let Some([x, y, z]) = *foot else {
                        continue;
                    };
                    let foot = Point3::new(x, y, z);
                    let Some(part) = edgeuse_binormal_away_from(k, b, eu, s, foot)? else {
                        continue;
                    };
                    if part > ON_PAST {
                        return Ok(Err(Error::Unsupported(
                            "part of the extension runs on past the side of the body it would stop at",
                        )));
                    }
                }
            }
        }
        Ok(Ok(()))
    })?
}

/// Refuses a kept face (record faces `kept` of `cur`, order `order`) that runs on with `along`
/// across one of the edges a body cut (`cut`): the kernel's binormal of the face's edge use,
/// pointing into the face, has a part along `along` over [`ON_PAST`] somewhere on the edge. That
/// is proved over the whole edge, never sampled (the kernel's `side_along`): an edge it cannot
/// place on either side is refused too, as not proved.
fn runs_on_past(
    cur: &Body,
    order: &Order,
    kept: &[usize],
    cut: &[EdgeId],
    along: Vec3,
) -> Result<()> {
    let faces = kept
        .iter()
        .map(|&f| order::face(order, f))
        .collect::<Result<Vec<_>>>()?;
    with_body("stop_at_bodies", cur, |k, b| {
        for &f in &faces {
            for e in face::edges(b, f, None, false, None)? {
                if !cut.contains(&e) {
                    continue;
                }
                let Some(eu) = edge::edgeuse_of_face(b, e, Some(f))? else {
                    continue;
                };
                match side_along(k, b, eu, along, ON_PAST)? {
                    SideAlong::Within => {}
                    SideAlong::RunsOn { .. } => {
                        return Ok(Err(Error::Unsupported(
                            "part of a wall runs on past the side of a body in its way (the body covers only part of the wall)",
                        )));
                    }
                    SideAlong::Undecided { .. } => {
                        return Ok(Err(Error::Unsupported(
                            "which side of a body part of a wall lies on is not proved along the edge where they meet",
                        )));
                    }
                }
            }
        }
        Ok(Ok(()))
    })?
}

/// How far a face's outward normal may be off the extrude's direction, or square to it, and
/// still count as square or along (radians): a prism's cap is a plane whose normal the kernel
/// gives to rounding.
const CAP_ANGLE: f64 = 1e-7;

/// The least normal angle a face may have and still face back along the extrude (a start cap).
const START_CAP_ANGLE: f64 = std::f64::consts::PI - CAP_ANGLE;

/// The largest normal angle a face may have and still turn the extrude back, not let it past.
const BLOCKING_ANGLE: f64 = std::f64::consts::FRAC_PI_2 + CAP_ANGLE;

/// What a face of a To Next prism ([`extrude_to_next`]) stands for through the booleans: the
/// record faces of the prism it is a piece of, whether one of them is the start or the far cap,
/// and the faces of the bodies in its way (`(body, record face)`) it is a piece of.
#[derive(Clone, Debug, Default, PartialEq)]
struct Origin {
    prism: BTreeSet<usize>,
    start: bool,
    far: bool,
    body: BTreeSet<(usize, usize)>,
}

impl Origin {
    fn joined(&self, other: &Origin) -> Origin {
        Origin {
            prism: self.prism.union(&other.prism).copied().collect(),
            start: self.start || other.start,
            far: self.far || other.far,
            body: self.body.union(&other.body).copied().collect(),
        }
    }

    fn join(&self, with: Option<&Origin>) -> Origin {
        with.map_or_else(|| self.clone(), |w| self.joined(w))
    }
}

/// As [`Piece`]: every piece, result and survivor takes the origins of both.
impl Provenance for Origin {
    const ID: u64 = FIRST_ID + 21;
    fn split(&self, child: Option<&Self>) -> Option<Self> {
        Some(self.join(child))
    }
    fn merge(&self, result: Option<&Self>) -> Option<Self> {
        Some(self.join(result))
    }
    fn coincident(&self, onto: Option<&Self>) -> Option<Self> {
        Some(self.join(onto))
    }
}

/// What a face of an extrude To Next ([`Next`]) is a piece of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextFace {
    /// Record face `.0` of the prism: a wall or the start cap.
    Prism(usize),
    /// Record face `face` of body `body` (its position in the bodies given): where the
    /// extrude ends.
    Body {
        /// The body's position in the bodies given.
        body: usize,
        /// Its record face.
        face: usize,
    },
}

/// The solid an extrude To Next keeps ([`extrude_to_next`]).
#[derive(Clone, Debug)]
pub struct Next {
    /// The kept solid.
    pub record: Record,
    /// For each face of `record`, what it is a piece of.
    pub from: Vec<NextFace>,
    /// The bodies (positions in the bodies given) the ends lie on, least first.
    pub hit: Vec<usize>,
    /// The profile starts inside the bodies' material and runs on to where it leaves it.
    pub inside: bool,
}

/// What [`extrude_to_next`] found.
#[derive(Clone, Debug)]
pub enum ToNext {
    /// Every part of the profile ends at the first face it meets.
    Stopped(Next),
    /// Part of the profile meets no body: `near` is a point of the prism's far cap on that part.
    Missed {
        /// A point on the far cap of the part that meets nothing.
        near: [f64; 3],
    },
    /// Part of the profile runs on past the side of a body in its way: the kept solid would
    /// hold material above (or beyond) record face `face` of body `body`, which faces away
    /// from the start somewhere. Refused, never kept.
    RunsOnPast {
        /// The body's position in the bodies given.
        body: usize,
        /// Its record face.
        face: usize,
    },
    /// Whether record face `face` of body `body` faces the start everywhere is not proved.
    Unproved {
        /// The body's position in the bodies given.
        body: usize,
        /// Its record face.
        face: usize,
    },
    /// Part of the profile starts inside a body and part outside.
    Mixed,
}

/// A solid extrude To Next: the straight prism `prism` (record order `order`, run along
/// `along` from its start cap past every body) cut where each part of it first meets the
/// material of `bodies` (solids, each with its record order). Each line of the prism along
/// `along` keeps what lies before the first face of a body it crosses; where the profile starts
/// inside the bodies' material it keeps what lies before the face it leaves by instead.
///
/// The prism's caps are told by the kernel's proved normal angle with `along`: the start cap
/// faces against it, the far cap with it. The bodies are united, the prism less them (the
/// profile in air) and the prism within them (the profile inside) are the kernel's booleans,
/// and of each the lumps holding a piece of the start cap are kept. Every face of a kept lump
/// that is a piece of a body must face away from the start all over (the kernel's proved
/// interval of its outward normal's angle with `along` within a right angle): then the only
/// faces facing back are the start cap's, so each line along `along` runs through the lump in
/// one stretch from the start to the first face it meets. A lump that fails that is refused
/// ([`ToNext::RunsOnPast`], [`ToNext::Unproved`]), never kept; one holding a piece of the far
/// cap met no body ([`ToNext::Missed`]).
///
/// The prism and the bodies are unchanged.
///
/// # Errors
/// - [`Error::Argument`]: no body, more than [`MAX_BODIES`], or an `along` of no length or not
///   finite;
/// - [`Error::Internal`]: a face that comes from neither the prism nor a body, or no piece of
///   the start cap in either boolean;
/// - the kernel's errors (those of [`union_all`], [`boolean`] and [`intersect_copies`] too).
pub fn extrude_to_next(
    prism: &Body,
    order: &Order,
    bodies: &[(&Body, &Order)],
    along: [f64; 3],
) -> Result<ToNext> {
    if bodies.is_empty() || bodies.len() > MAX_BODIES || !along.iter().all(|x| x.is_finite()) {
        return Err(Error::Argument);
    }
    unit_direction(Vec3::new(along[0], along[1], along[2])).map_err(|_| Error::Argument)?;
    provenance::take::<Origin>()?;
    let (cur, mapped) = prism.copy_with_order(order)?;
    let mut tags = Vec::with_capacity(mapped.faces.len());
    for i in 0..mapped.faces.len() {
        let angle = prism.face_normal_angle_interval(order, i, along)?;
        tags.push((
            Carrier::Face(i),
            Origin {
                prism: BTreeSet::from([i]),
                start: angle.is_some_and(|[lo, _]| lo >= START_CAP_ANGLE),
                far: angle.is_some_and(|[_, hi]| hi <= CAP_ANGLE),
                ..Origin::default()
            },
        ));
    }
    cur.attach(&mapped, tags)?;
    let mut tools = Vec::with_capacity(bodies.len());
    for (j, (body, border)) in bodies.iter().enumerate() {
        let (tool, tmapped) = body.copy_with_order(border)?;
        let tags = (0..tmapped.faces.len())
            .map(|fi| {
                let origin = Origin {
                    body: BTreeSet::from([(j, fi)]),
                    ..Origin::default()
                };
                (Carrier::Face(fi), origin)
            })
            .collect();
        tool.attach(&tmapped, tags)?;
        tools.push(tool);
    }
    let material = union_all(tools)?;
    let air = boolean(cur.copy()?, material.copy()?, BooleanOp::Subtract)?;
    let inside = intersect_copies(&cur, &material)?;
    let air = air.map(starting).transpose()?.flatten();
    let inside = inside.map(starting).transpose()?.flatten();
    let (kept, is_inside) =
        match (air, inside) {
            (Some(_), Some(_)) => return Ok(ToNext::Mixed),
            (Some(k), None) => (k, false),
            (None, Some(k)) => (k, true),
            (None, None) => return Err(Error::Internal(
                "extrude_to_next: no piece of the prism's start cap is left in air or in material"
                    .into(),
            )),
        };
    let Kept {
        body,
        record,
        rorder,
        origins,
        regions,
        faces,
    } = kept;
    // A part that runs on to the far cap met nothing: told first, as the plainest reason.
    for &f in &faces {
        if origins.get(f).is_some_and(|o| o.far && !o.start) {
            let edge = record
                .edges
                .iter()
                .position(|e| e.uses.iter().any(|u| u.face as usize == f))
                .ok_or_else(|| Error::Internal("extrude_to_next: a far cap with no edge".into()))?;
            return Ok(ToNext::Missed {
                near: body.edge_middle(&rorder, edge)?,
            });
        }
    }
    let mut hit = BTreeSet::new();
    for &f in &faces {
        let origin = origins.get(f).ok_or_else(|| {
            Error::Internal(
                "extrude_to_next: a face comes from neither the prism nor a body".into(),
            )
        })?;
        if origin.start || (!origin.prism.is_empty() && origin.body.is_empty()) {
            continue;
        }
        let Some(&(b, bf)) = origin.body.first() else {
            return Err(Error::Internal(
                "extrude_to_next: a face comes from neither the prism nor a body".into(),
            ));
        };
        match body.face_normal_angle_interval_on_arcs(&rorder, f, along)? {
            None => return Ok(ToNext::Unproved { body: b, face: bf }),
            Some([_, hi]) if hi > BLOCKING_ANGLE => {
                return Ok(ToNext::RunsOnPast { body: b, face: bf });
            }
            Some(_) => {}
        }
        // A body face a prism wall lies on bounds the side, not the end.
        if origin.prism.is_empty() {
            hit.extend(origin.body.iter().map(|(b, _)| *b));
        }
    }
    let part = record
        .part(&regions)
        .map_err(|e| Error::Internal(format!("extrude_to_next: the kept lumps: {e}")))?;
    let from = part
        .faces
        .iter()
        .map(|&f| {
            let o = origins.get(f as usize)?;
            match (o.prism.first(), o.body.first()) {
                (Some(&p), _) => Some(NextFace::Prism(p)),
                (None, Some(&(body, face))) => Some(NextFace::Body { body, face }),
                (None, None) => None,
            }
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            Error::Internal(
                "extrude_to_next: a face comes from neither the prism nor a body".into(),
            )
        })?;
    Ok(ToNext::Stopped(Next {
        record: part.brep,
        from,
        hit: hit.into_iter().collect(),
        inside: is_inside,
    }))
}

/// The lumps of a boolean's result that hold a piece of a To Next prism's start cap
/// ([`starting`]), with what each face of the result stands for.
struct Kept {
    body: Body,
    record: Record,
    rorder: Order,
    /// Per record face of `body`.
    origins: Vec<Origin>,
    /// The material regions of `record` kept.
    regions: Vec<usize>,
    /// The record faces of the kept regions.
    faces: Vec<usize>,
}

/// The lumps of `body` (a To Next prism less the bodies, or within them) that hold a piece of
/// the start cap; `None` when none does.
fn starting(body: Body) -> Result<Option<Kept>> {
    let (record, rorder) = body.to_record()?;
    let origins = body
        .carried::<Origin>(&rorder)?
        .faces
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect::<Vec<_>>();
    let mut regions = Vec::new();
    let mut faces = Vec::new();
    for r in record.material_regions() {
        let part = record
            .part(&[r])
            .map_err(|e| Error::Internal(format!("extrude_to_next: a lump: {e}")))?;
        let starts = part
            .faces
            .iter()
            .any(|&f| origins.get(f as usize).is_some_and(|o| o.start));
        if starts {
            regions.push(r);
            faces.extend(part.faces.iter().map(|&f| f as usize));
        }
    }
    if regions.is_empty() {
        return Ok(None);
    }
    Ok(Some(Kept {
        body,
        record,
        rorder,
        origins,
        regions,
        faces,
    }))
}

#[cfg(test)]
#[path = "stop_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
