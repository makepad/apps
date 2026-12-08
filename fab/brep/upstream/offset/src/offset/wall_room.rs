//! Not upstream (SolidCraft's `leaves_cavity`, from the fork's `capi/src/smlib_ops.cpp`): the
//! room test before an inward shell or a face offset inward.
//!
//! | Rust | SolidCraft |
//! |------|-----------|
//! | [`shell_wall_room`] | `leaves_cavity` |
//! | [`WallRoom`] | `leaves_cavity`'s `bool`, as a certified witness or none |
//! | `FaceSet` (private) | `FaceSet` (`add`, `nearest`) |
//!
//! An inward offset of `wall` from the faces of a solid leaves a cavity when some point inside
//! the solid lies farther than `wall` (and a margin) from every offset face. A point counts
//! only as the centre of a ball inside the solid, so that it is reached through material: the
//! balls start at face samples and step inward along the normal, then climb from ball to ball
//! away from the nearest offset face. A step of `h` from a sample ends at a ball's centre when
//! no face is nearer to it than `h`. The test is a witness search on the closest-point
//! solves, then the witness certified on lower bounds of its distances
//! ([`face_distance_lower_bound`]): [`WallRoom::Room`] names a point that is there,
//! [`WallRoom::NotShown`] claims nothing (the capi refuses the shell then; C++ SMLib corrupts
//! memory on a wall with no room, solidcore#380).

use crate::geom::certified::above;
use crate::geom::object::Shape;
use crate::intersect::point_class::PointClassType;
use crate::kernel::Kernel;
use crate::math::{Point3, Vec3};
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::knots::Side;
use crate::nurbs::math::gamma;
use crate::query::api_queries::{face_bounding_box, face_classify_uv, face_closest_point_in_shape};
use crate::query::brep::{BrepQuery, LiveBrepObjects};
use crate::query::distance_bound::face_distance_lower_bound;
use crate::query::distance_bound::measurable;
use crate::query::distance_bound::{plane_distance_lower_bound, sphere_distance_lower_bound};
use crate::surface::implicit::AnalyticSupport;
use crate::surface::surface::SurfaceKind;
use crate::topology::brep::is_outward_solid;
use crate::topology::brep::p1 as brep_p1;
use crate::topology::brep::p2::is_manifold_solid;
use crate::topology::face::p2::outer_faceuse;
use crate::topology::{Brep, BrepId, FaceId};
use crate::{Result, SolidError};

const OP: &str = "offset::wall_room::shell_wall_room";

/// The B-rep id every shape and face key here names the one body by.
const ONE: BrepId = BrepId::from_index(0);

/// Face samples per side of a face's domain.
const GRID: usize = 5;

/// The finest grid a face with no sample inside its trims is sampled on (sides double from
/// [`GRID`]).
const FINEST: usize = 40;

/// The most face samples taken.
const MAX_SAMPLES: usize = 2048;

/// The most climbing steps from one sample that take the point deeper.
const STEPS: usize = 48;

/// The most times one climb halves its stride (a step that would not take the point deeper);
/// a climb also ends once its stride is under a tenth of the tolerance.
const HALVINGS: usize = 64;

/// The thinnest cavity a shell keeps, in multiples of the body's tolerance (`ZONE_TOL_3D`, so
/// 1e-4 mm): the same for every part and every wall. A witness is certified more than half of
/// it beyond the wall, so the points farther than the wall hold a ball at least this wide
/// about it. The margin was the larger of this and a thousandth of the wall, so a
/// 60 x 40 x 25 block refused a wall of 12.49 that leaves a 0.02 cavity, and the block 100
/// times larger one that leaves 2 (solidcraft#27213).
const RESOLUTION: f64 = 10.0;

/// What the search asks of a witness beyond the wall.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Margin {
    /// The direct step's length inward from a sample.
    step: f64,
    /// How far from the offset faces a point the search reaches must be for it to be
    /// certified; the bound is asked to reach it.
    found: f64,
    /// What the certificate claims: a clearance above this.
    claim: f64,
}

impl Margin {
    /// A shell's: a cavity at least [`RESOLUTION`] tolerances across, whatever the part's
    /// size or the wall. A witness is found and certified more than half of it beyond the
    /// wall; the direct step goes the whole of it, so it lands past that by half of it.
    fn resolution(wall: f64, tol: f64) -> Self {
        let half = 0.5 * RESOLUTION * tol;
        Self {
            step: wall + 2.0 * half,
            found: wall + half,
            claim: wall + half,
        }
    }

    /// Whether a feature is one the wall fills ([`feature_wall_room`]): the margin the room
    /// test had before solidcraft#27213, the larger of [`RESOLUTION`] tolerances and a
    /// thousandth of the wall, searched for in full, the claim the wall's alone. A pad a few
    /// micrometres wider than two walls stays one the wall fills, as it was.
    fn wall_fraction(wall: f64, tol: f64) -> Self {
        let step = wall + (RESOLUTION * tol).max(1e-3 * wall);
        Self {
            step,
            found: step,
            claim: wall,
        }
    }
}

/// Faces with their loose bounding boxes, for nearest-face queries.
struct FaceSet {
    faces: Vec<FaceId>,
    boxes: Vec<(Point3, Point3)>,
    /// Each face's shape (`SmApiFaceClosestPoint` makes one per query; it depends only on
    /// the face, so it is made once).
    shapes: Vec<Shape>,
}

impl FaceSet {
    const fn new() -> Self {
        Self {
            faces: Vec::new(),
            boxes: Vec::new(),
            shapes: Vec::new(),
        }
    }

    /// `add`: `false` when the face's box or shape cannot be made (an operation failure,
    /// `SolidError::is_operation_failure`); any other error is passed on.
    fn add(&mut self, k: &mut Kernel, b: &Brep, f: FaceId) -> Result<bool> {
        let bx = match face_bounding_box(k, b, f, false) {
            Ok(bx) => bx,
            Err(e) if e.is_operation_failure() => return Ok(false),
            Err(e) => return Err(e),
        };
        let shape = match Shape::new(k, &(ONE, b), &[], &[(ONE, f)], &[], &[]) {
            Ok(s) => s,
            Err(e) if e.is_operation_failure() => return Ok(false),
            Err(e) => return Err(e),
        };
        self.faces.push(f);
        self.boxes.push((bx.min(), bx.max()));
        self.shapes.push(shape);
        Ok(true)
    }

    /// `nearest`: the distance from `p` to the nearest face, with the nearest point; infinite
    /// when none answers (a face whose solve ends in an operation failure is skipped). A face
    /// whose box is farther than the nearest face so far is skipped.
    fn nearest(
        &self,
        k: &Kernel,
        live: &LiveBrepObjects<'_, '_>,
        p: Point3,
    ) -> Result<(f64, Option<Point3>)> {
        let (mut best, mut at) = (f64::INFINITY, None);
        for ((&f, bx), shape) in self.faces.iter().zip(&self.boxes).zip(&self.shapes) {
            if box_distance(bx, p) >= best {
                continue;
            }
            let c = match face_closest_point_in_shape(k, shape, live, (ONE, f), p) {
                Ok(c) => c,
                Err(e) if e.is_operation_failure() => continue,
                Err(e) => return Err(e),
            };
            if c.distance.is_finite() && c.distance < best {
                best = c.distance;
                at = Some(c.point);
            }
        }
        Ok((best, at))
    }

    /// Whether `nearest(p)` is finite and at least `h`, without solving for a face whose box
    /// is `h` or farther from `p` (its distance is at least its box's, so it cannot be under
    /// `h`): the faces whose boxes are nearer are solved, the face at index `first` (the one
    /// the ball was stepped in from, where a face curving tighter than `h` comes back under
    /// it) before the rest, then nearest box first, and the first one found under `h` ends it.
    /// Where none of them answers, `nearest` is asked in full (a far face's answer decides
    /// whether any face answers). The same verdict as `nearest`'s, whatever the order.
    fn clear_of(
        &self,
        k: &Kernel,
        live: &LiveBrepObjects<'_, '_>,
        p: Point3,
        h: f64,
        first: usize,
    ) -> Result<bool> {
        let mut near: Vec<(f64, usize)> = self
            .boxes
            .iter()
            .enumerate()
            .map(|(i, bx)| (box_distance(bx, p), i))
            .filter(|&(d, _)| d < h)
            .collect();
        // (many boxes can hold `p`, all at box distance 0: the face the step left from is the
        // likeliest under `h`, and nearest-box order could solve every other one first)
        near.sort_by(|a, b| {
            (a.1 != first)
                .cmp(&(b.1 != first))
                .then(a.0.total_cmp(&b.0))
                .then(a.1.cmp(&b.1))
        });
        let mut answered = false;
        for (_, i) in near {
            let (Some(&f), Some(shape)) = (self.faces.get(i), self.shapes.get(i)) else {
                continue;
            };
            let c = match face_closest_point_in_shape(k, shape, live, (ONE, f), p) {
                Ok(c) => c,
                Err(e) if e.is_operation_failure() => continue,
                Err(e) => return Err(e),
            };
            if c.distance.is_finite() {
                if c.distance < h {
                    return Ok(false);
                }
                answered = true;
            }
        }
        if answered {
            return Ok(true);
        }
        let (r, _) = self.nearest(k, live, p)?;
        Ok(r.is_finite() && r >= h)
    }
}

/// The distance from `p` to the box `(lo, hi)`: 0 inside it.
fn box_distance((lo, hi): &(Point3, Point3), p: Point3) -> f64 {
    let mut bx = 0.0;
    for (l, (h, x)) in [lo.x, lo.y, lo.z]
        .into_iter()
        .zip([hi.x, hi.y, hi.z].into_iter().zip([p.x, p.y, p.z]))
    {
        let out = (l - x).max((x - h).max(0.0));
        bx += out * out;
    }
    f64::sqrt(bx)
}

/// What [`shell_wall_room`] shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WallRoom {
    /// Room, with its witness: `centre` is at least `clearance` (a certified lower bound,
    /// above the wall and half the thinnest cavity kept, `5 tol`, for [`shell_wall_room`])
    /// from every offset face. It is reached from a face sample, a step along
    /// the inward normal of the face's outer faceuse (so into the closed solid's material)
    /// and then balls proved free of the boundary: the whole path is proved free of the
    /// boundary but its first `gap` (rounded up) at the sample, where the first ball touches
    /// the sample's face. So `centre` is inside the solid unless the boundary comes back
    /// within `gap` of the sample along its normal.
    Room {
        /// The witness.
        centre: Point3,
        /// Its certified distance from the offset faces.
        clearance: f64,
        /// The length of its path from the sample not proved free of the boundary.
        gap: f64,
    },
    /// No witness was found or proved: no claim either way. What the search asked for and what
    /// it reached, for the refusal's words: neither is a proof.
    NotShown {
        /// How far in from every offset face a witness had to be shown to be (more than this):
        /// for [`shell_wall_room`] the wall and half the thinnest cavity kept (five times the
        /// body's tolerance), so a cavity at least ten tolerances across.
        needs: f64,
        /// The farthest from the offset faces any point the search reached inside the body was
        /// (by the closest-point solves, not certified); `None` where the search did not run or
        /// reached no point.
        deepest: Option<f64>,
        /// The search reached a point at least `needs` in, but its certificate fell short
        /// (a bound that does not close in on a curved face, or a path not proved free of the
        /// boundary): not a body shown too thin.
        unproved: bool,
    },
    /// Every face is open: nothing is offset, so no point is near an offset face.
    NoWalls,
    /// The kernel cannot bound the distance to `face` (a surface kind without a NURBS form:
    /// an offset, STEP, curve-bounded or in-volume surface): no search, as any face may be
    /// the nearest to a witness, so the call refuses as a whole.
    Unmeasurable {
        /// The first such face, in the body's face order.
        face: FaceId,
    },
}

/// Whether an inward offset of `wall` (> 0) from every face of the solid `b` but `open`
/// leaves a cavity at least the kernel's resolution across: a point inside `b` farther than
/// `wall` and `5 tol` (`tol` the body's; half of [`RESOLUTION`] tolerances) from every face
/// that is offset, whatever the part's size or the wall. Samples: a 5 × 5 grid over each
/// offset face's domain, the points inside its trims, each with the inward unit normal there
/// (a face with none: the same on 10 × 10, then 20 × 20, then 40 × 40 grids until one lands;
/// at most 2048 in all); first the direct step of `wall + 10 tol` inward from each, then
/// climbing from a small ball at each: up to 48 steps that take the point deeper, a step that
/// would not being tried again at half its length (up to 64 times, and not below a tenth of
/// the tolerance), so a climb that overshoots the middle of a slab or a ball closes in on it.
/// A point the search reaches is certified once it is farther than `wall + 5 tol` from the
/// offset faces (the direct step lands `10 tol` past the wall, so a ball's rounding does not
/// decide it). Every face open is [`WallRoom::NoWalls`]; a face of a kind the bound cannot
/// measure is [`WallRoom::Unmeasurable`], before any search; a face whose box or shape cannot
/// be made is [`WallRoom::NotShown`], as is a search that finds no witness, with the depth it
/// asked for, the deepest it reached, and whether a point that deep was found but not proved.
/// The search runs on the closest-point solves; a witness it finds is then certified
/// ([`face_distance_lower_bound`], and for a face on a plane or a sphere its exact distance
/// from the whole plane or sphere, [`plane_distance_lower_bound`],
/// [`sphere_distance_lower_bound`]): its clearance from the offset faces above
/// `wall + 5 tol`, each ball of its path proved free of the boundary farther than the step to
/// the next, and the first ball's gap at its sample. A witness that does not certify is passed
/// over; a climb that passed one goes on, and the deepest point it ends on is certified once
/// more. The search is not a proof that there is no room: the deepest point it reports can be
/// short of the body's (a climb stalls on a ridge between two faces, where a sample's normal
/// does not lead to the deepest region).
/// Samples and faces whose evaluations or solves end in an operation failure
/// (`SolidError::is_operation_failure`) are skipped; the face classifications may make UV
/// trims on `b`.
///
/// # Errors
///
/// `InvalidInput` for a wall not finite and positive, a body that is not a closed manifold
/// solid, or one that is not a valid solid facing out ([`is_outward_solid`]: a body with every
/// face flipped is refused by the validity check's pointer check); the other errors of the
/// face boxes, shapes, classifications, evaluations, closest-point solves and distance bounds.
pub fn shell_wall_room(
    k: &mut Kernel,
    b: &mut Brep,
    open: &[FaceId],
    wall: f64,
) -> Result<WallRoom> {
    wall_room(k, b, open, wall, false, Margin::resolution)
}

/// [`shell_wall_room`] asking whether a feature is one the wall fills (taken off a shell
/// solid, `thin_features`): a witness has to be farther than the wall and the larger of
/// [`RESOLUTION`] tolerances and a thousandth of the wall (the room test's margin before
/// solidcraft#27213), and its certificate claims only the wall. So the features taken off are
/// those they were: a pad a few micrometres wider than two walls is filled, not kept with a
/// slit of a cavity inside it.
///
/// # Errors
/// As [`shell_wall_room`].
pub(crate) fn feature_wall_room(
    k: &mut Kernel,
    b: &mut Brep,
    open: &[FaceId],
    wall: f64,
) -> Result<WallRoom> {
    wall_room(k, b, open, wall, false, Margin::wall_fraction)
}

/// [`shell_wall_room`] for a body its caller has proved a valid solid facing out
/// ([`is_outward_solid`] answered true, or a proof that stands in for it) and not changed
/// since: the proof is not made a second time. Everything else, and every answer, is
/// [`shell_wall_room`]'s.
///
/// # Errors
/// As [`shell_wall_room`], but for the solid test's.
pub fn shell_wall_room_of_proved(
    k: &mut Kernel,
    b: &mut Brep,
    open: &[FaceId],
    wall: f64,
) -> Result<WallRoom> {
    wall_room(k, b, open, wall, true, Margin::resolution)
}

/// [`shell_wall_room`]; `proved`: the caller has proved `b` a valid solid facing out;
/// `margin`: what a witness must show beyond the wall, from the wall and the body's tolerance.
fn wall_room(
    k: &mut Kernel,
    b: &mut Brep,
    open: &[FaceId],
    wall: f64,
    proved: bool,
    margin: fn(f64, f64) -> Margin,
) -> Result<WallRoom> {
    if !(wall.is_finite() && wall > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a wall is finite and positive",
        ));
    }
    if !is_manifold_solid(b)? {
        return Err(SolidError::invalid_input(
            OP,
            "a wall is offset inside a closed solid",
        ));
    }
    let list = brep_p1::faces(b, None)?;
    for &f in &list {
        let measurable = match b.face(f)?.surface.as_ref() {
            Some(s) => measurable(k, s)?,
            None => false,
        };
        if !measurable {
            return Ok(WallRoom::Unmeasurable { face: f });
        }
    }
    // the inward direction is read off the outer faceuses: they must face out of the
    // material, which manifold topology alone does not say (a body with every face flipped
    // is still manifold, and its volume still positive: the validity check's pointer check
    // is what refuses it)
    if !proved && !is_outward_solid(k, b)? {
        return Err(SolidError::invalid_input(
            OP,
            "a valid closed solid facing out",
        ));
    }
    let tol = b.tolerance();
    let m = margin(wall, tol);
    let not_shown = |deepest: Option<f64>, unproved: bool| WallRoom::NotShown {
        needs: m.found,
        deepest,
        unproved,
    };
    let (mut all, mut walls) = (FaceSet::new(), FaceSet::new());
    for &f in &list {
        if !all.add(k, b, f)? {
            return Ok(not_shown(None, false));
        }
        if !open.contains(&f) && !walls.add(k, b, f)? {
            return Ok(not_shown(None, false));
        }
    }
    if walls.faces.is_empty() {
        return Ok(WallRoom::NoWalls);
    }
    // each sample with its face's index in `all`
    let mut samples: Vec<(Point3, Vec3, usize)> = Vec::new();
    for &f in &walls.faces {
        // (every offset face is in `all`: none first otherwise)
        let own = all.faces.iter().position(|&g| g == f).unwrap_or(usize::MAX);
        let Some(fu) = outer_faceuse(b, f)? else {
            continue;
        };
        let inward = if b.faceuse(fu)?.orientation == OrientType::Same {
            -1.0
        } else {
            1.0
        };
        let dom = b.face(f)?.uv_domain;
        // a narrow face (the rim of a shelled cup) can fall between the points of a grid:
        // a face that gets none is sampled again on a grid twice as fine
        let first = samples.len();
        let mut side = GRID;
        'grids: while samples.len() == first && side <= FINEST {
            for i in 0..side {
                for j in 0..side {
                    if samples.len() >= MAX_SAMPLES {
                        break 'grids;
                    }
                    let uv = dom.evaluate(
                        (i as f64 + 0.5) / side as f64,
                        (j as f64 + 0.5) / side as f64,
                    );
                    match face_classify_uv(k, b, f, uv) {
                        Ok(PointClassType::Face) => {}
                        Ok(_) => continue,
                        Err(e) if e.is_operation_failure() => continue,
                        Err(e) => return Err(e),
                    }
                    let Some(surf) = b.face(f)?.surface.as_ref() else {
                        break 'grids;
                    };
                    let at = surf.evaluate_point(k, uv);
                    let n = surf.evaluate_normal(k, uv, Side::Left, Side::Left);
                    let (at, n) = match (at, n) {
                        (Ok(at), Ok(n)) => (at, n),
                        (Err(e), _) | (_, Err(e)) if !e.is_operation_failure() => return Err(e),
                        _ => continue,
                    };
                    let len = n.length();
                    if !above(len, 0.0) || !len.is_finite() {
                        continue;
                    }
                    samples.push((at, n * (inward / len), own));
                }
            }
            side *= 2;
        }
    }
    let query = BrepQuery::of_brep(b);
    let identity = query.effective_identity();
    let objects = LiveBrepObjects::new(b, &identity, None)?;
    let k: &Kernel = k;
    // A step of `h` inward from a sample ends at a ball's centre when no face is nearer to it
    // than `h` (the step crossed none, and the ball touches only the sample's face).
    let ball = |s: Point3, n: Vec3, h: f64| -> Result<(bool, Point3, f64)> {
        let c = s + n * h;
        let (r, _) = all.nearest(k, &objects, c)?;
        Ok((r.is_finite() && r >= h * (1.0 - 1e-9), c, r))
    };
    // A point certified, or the note that one deep enough was found and not proved.
    let mut unproved = false;
    let mut certify = |s: Point3, chain: &[Point3]| -> Result<Option<WallRoom>> {
        let room = objects.with_brep(|b| certified(k, b, &all.faces, &walls.faces, s, chain, m))?;
        unproved |= room.is_none();
        Ok(room)
    };
    // the farthest from the offset faces a point reached inside the body was, for the refusal
    let mut deepest: Option<f64> = None;
    let mut reached = |d: f64| {
        if d.is_finite() {
            deepest = Some(deepest.map_or(d, |x| x.max(d)));
        }
    };
    // First the direct step from each sample.
    let h = m.step * (1.0 - 1e-9);
    for &(s, n, own) in &samples {
        let c = s + n * m.step;
        // A sample is a point on a face: one nearer than `h` to `c` (its distance computed
        // below `h` by more than its rounding) shows the ball is not clear without a solve,
        // the nearest face being no farther. On T-5017's vase the samples across each flute
        // do, for nearly every sample: a closest-point solve per sample otherwise.
        let under = |q: &(Point3, Vec3, usize)| (q.0 - c).length() < h * (1.0 - 1e-12);
        if samples.iter().filter(|q| q.2 == own).any(under) || samples.iter().any(under) {
            continue;
        }
        // (the ball's verdict alone: `clear_of` solves only the faces whose boxes are nearer
        // than the step and stops at the first one under it, where most samples of a fluted
        // or ribbed face end, T-5017's vase: 3.5 s of nearest-face solves)
        if !all.clear_of(k, &objects, c, h, own)? {
            continue;
        }
        let d = walls.nearest(k, &objects, c)?.0;
        reached(d);
        if d >= m.found {
            if let Some(room) = certify(s, &[c])? {
                return Ok(room);
            }
        }
    }
    // Then climbing, from a small ball at each sample: step away from the nearest offset face
    // by most of the ball's radius (staying inside the ball, so inside the body) while the
    // distance from the offset faces grows; a step that does not make it grow (past the middle
    // of a slab or a ball) is tried again at half the length.
    // A step counts as deeper when it gains more than rounding: a billionth of the depth, but
    // never more than a hundredth of the tolerance, so a large part still closes in on its
    // middle to well within the tolerance.
    let creep = |d: f64| (1e-9 * d).min(0.01 * tol);
    for &(s, n, _) in &samples {
        let (inside, mut c, mut r) = ball(s, n, (m.step - wall).max(1e3 * tol))?;
        if !inside {
            continue;
        }
        let mut chain = vec![c];
        let (mut d, mut q) = walls.nearest(k, &objects, c)?;
        let mut stride = 0.9;
        let (mut steps, mut halvings) = (0, 0);
        // the chain's length when it was last certified: once at the first point past the
        // wall, and once more at the deepest point the climb ends on, where a curved face's
        // bound, which closes in on its surface only so far, has the most room to prove it
        let mut tried = 0;
        while steps < STEPS {
            reached(d);
            if d >= m.found && tried == 0 {
                tried = chain.len();
                if let Some(room) = certify(s, &chain)? {
                    return Ok(room);
                }
            }
            let Some(at) = q.filter(|_| d > 0.0 && d.is_finite()) else {
                break;
            };
            // a step this short moves the point by less than the claim can tell
            if stride * r < 0.1 * tol {
                break;
            }
            let next = c + (c - at) * (stride * r / d);
            let (rn, _) = all.nearest(k, &objects, next)?;
            if !above(rn, 0.0) || !rn.is_finite() {
                break;
            }
            let (dn, qn) = walls.nearest(k, &objects, next)?;
            if dn <= d + creep(d) {
                halvings += 1;
                if halvings > HALVINGS {
                    break;
                }
                stride *= 0.5;
                continue;
            }
            steps += 1;
            (c, r, d, q) = (next, rn, dn, qn);
            chain.push(c);
        }
        reached(d);
        if d >= m.found && tried != chain.len() {
            if let Some(room) = certify(s, &chain)? {
                return Ok(room);
            }
        }
    }
    Ok(not_shown(deepest, unproved))
}

/// The part of a step of computed length `step` from the sample not proved free of the
/// boundary, the step's end proved `lower` from every face: the step's length rounded up
/// (within `gamma_4` of exact), less `lower`, the difference rounded up; never below 0. A
/// step whose computed length equals `lower` still has a positive gap.
fn gap_of(step: f64, lower: f64) -> f64 {
    ((step * (1.0 + gamma(4)) - lower) * (1.0 + gamma(1))).max(0.0)
}

/// The certified lower bound of the distance from `p` to the nearest of `faces`, asked to
/// reach `want`.
fn least(k: &Kernel, b: &Brep, faces: &[FaceId], p: Point3, want: f64) -> Result<f64> {
    let mut best = f64::INFINITY;
    for &f in faces {
        best = best.min(face_least(k, b, f, p, want)?);
    }
    Ok(best)
}

/// The certified lower bound of the distance from `p` to face `f`, asked to reach `want`: a
/// face on a plane or a sphere is bounded by its distance from the whole plane or sphere
/// ([`plane_distance_lower_bound`], [`sphere_distance_lower_bound`], exact to their rounding)
/// where that reaches `want`, else by the larger of that and its NURBS form's bound
/// ([`face_distance_lower_bound`], which from a ball's centre closes in only to about a
/// thousandth of its radius, and on a plane only to about a billionth of the part's size, so
/// short of the tolerance on a part 25 m across, solidcraft#27213).
fn face_least(k: &Kernel, b: &Brep, f: FaceId, p: Point3, want: f64) -> Result<f64> {
    let exact = match b.face(f)?.surface.as_ref() {
        Some(s) => match (s.kind(), AnalyticSupport::of(s)) {
            (SurfaceKind::Plane(plane), _) => plane_distance_lower_bound(plane, p),
            (_, Some(AnalyticSupport::Sphere { placement, radius })) => {
                sphere_distance_lower_bound(placement.origin(), radius, p)
            }
            _ => None,
        },
        None => None,
    };
    Ok(match exact {
        Some(lo) if lo >= want => lo,
        lo => face_distance_lower_bound(k, b, f, p, want)?.max(lo.unwrap_or(0.0)),
    })
}

/// The witness at the end of `chain`, reached from the sample `s`, certified: each ball's
/// centre farther from every face than the step to the next (the step stays in a ball free
/// of the boundary), the last one farther than `m.claim` from the offset faces (the bound
/// asked to reach `m.found`, the depth the search found it at); `None` where a bound falls
/// short.
fn certified(
    k: &Kernel,
    b: &Brep,
    all: &[FaceId],
    walls: &[FaceId],
    s: Point3,
    chain: &[Point3],
    m: Margin,
) -> Result<Option<WallRoom>> {
    let (Some(&first), Some(&last)) = (chain.first(), chain.last()) else {
        return Ok(None);
    };
    let step = (first - s).length();
    let gap = gap_of(step, least(k, b, all, first, step * (1.0 + gamma(4)))?);
    for (a, z) in chain.iter().zip(chain.iter().skip(1)) {
        // the step's length within gamma_4 of exact: rounded up, as the first one
        let step = (*z - *a).length() * (1.0 + gamma(4));
        if !above(least(k, b, all, *a, step * (1.0 + 1e-6))?, step) {
            return Ok(None);
        }
    }
    let clearance = least(k, b, walls, last, m.found)?;
    Ok((clearance > m.claim).then_some(WallRoom::Room {
        centre: last,
        clearance,
        gap,
    }))
}

#[cfg(test)]
#[path = "wall_room_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
