//! Plate contact: the pair-level decision of Tab and Slot for two plates, the tab plate meeting
//! a plane of the slot plate ([`solidcore::plate_contact::pair_at`]). Ops copies the bodies and
//! hands the plane and the tolerance on as the caller gives them; the kernel reads the faces and
//! decides, and ops does no float maths of its own.

use solidcore::math::Vec2;
use solidcore::plate_contact::{self as pc, FarSide, PairJoint};
pub use solidcore::plate_contact::{Contact, PairSkip, Plane};
use solidcore::prism::profile::{Loop2, Region2};
use solidcore::tab_slot as ts;
pub use solidcore::tab_slot::{stretch_seed, Layout, SlotSkip, StretchSkip, TabSkip};
pub use solidcore::{Point3, Vec3};

use crate::body::Body;
use crate::boolean::{boolean, union_all, BooleanOp};
use crate::contact::{copy_of, poisoned};
use crate::error::status;
use crate::session::{run, run_on, Answer};
use crate::{Error, Result};

/// A pair's answer: the joint, or why there is none.
pub type Pair = core::result::Result<PairJoint, PairSkip>;

impl Answer for Pair {}

/// A pair's answer over several candidate planes: the plane chosen and its joint, or why there
/// is none.
pub type NearPair = core::result::Result<(Plane, PairJoint), PairSkip>;

impl Answer for NearPair {}

/// The plane of a planar face's frame (its origin and in-plane axes, as a body's planar face
/// reads), its normal out of the material ([`Plane::spanned`]).
///
/// # Errors
/// [`crate::Error::Refused`], in the kernel's words, for a non-finite origin or axes that are
/// parallel or not finite.
pub fn face_plane(face: &solidcore_record::Plane) -> Result<Plane> {
    use solidcore_convert::vec3;
    Plane::spanned(vec3(face.origin), vec3(face.x), vec3(face.y)).map_err(status)
}

/// The distinct planes of the planar faces `faces` ([`face_plane`]), in face order
/// ([`pc::distinct_planes`]); a face [`face_plane`] refuses is skipped.
pub fn distinct_face_planes(
    faces: impl IntoIterator<Item = solidcore_record::Plane>,
    tol: f64,
) -> Vec<Plane> {
    pc::distinct_planes(faces.into_iter().filter_map(|f| face_plane(&f).ok()), tol)
}

/// What the Tab and Slot recipe is asked for (design 6, 7): the layout, the tab width `W`, the
/// end distance `e`, the slot clearance `c` and the least land `MIN_LAND`, all the caller's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabSlotSpec {
    /// How the tabs of each stretch are laid out.
    pub layout: Layout,
    /// The tab width `W`.
    pub width: f64,
    /// The end distance `e`.
    pub end_distance: f64,
    /// The slot clearance `c` at each end of a tab, along the edge.
    pub clearance: f64,
    /// The slot clearance `c_t` each side of a tab's faces, across the tab plate's thickness.
    pub thickness_clearance: f64,
    /// The least land of S beside a slot.
    pub min_land: f64,
    /// How far a tab reaches past S's far face (negative: short of it, design 6.1).
    pub protrusion: f64,
    /// The slot prism's overshoot `o_S` past each of S's faces (design 7.2).
    pub overshoot: f64,
    /// The seed of the tab width variation, per joint (the caller derives it from its own seed).
    pub seed: u64,
    /// The width variation, a `±` bound on each tab's width (0: every tab is `width` wide).
    pub width_jitter: f64,
    /// The chamfer on the two outer corners of each tab's free end (0: none). The slot is not
    /// chamfered.
    pub tip_chamfer: f64,
}

/// The recipe applied ([`Body::tab_slot_cut`]): T with its tabs joined, S with its slots cut,
/// and the plan they were made from.
#[derive(Debug)]
pub struct TabSlotCut {
    /// The tab plate T with every made tab joined.
    pub tab_plate: Body,
    /// The slot plate S with every made tab's slot cut.
    pub slot_plate: Body,
    /// The strip's run `d` in P's frame.
    pub d: Vec2,
    /// The stretches and tabs, made or skipped.
    pub plan: Vec<StretchPlan>,
}

/// One tab of a stretch: where it starts along the strip, its slot outline in P's frame, and
/// why the slot is not cut (`None`: it is).
#[derive(Clone, Debug, PartialEq)]
pub struct TabPlan {
    /// The tab's start `u_k` along the strip.
    pub start: f64,
    /// The tab's width, the spec's `width` unless varied ([`ts::vary`]).
    pub width: f64,
    /// The slot's laser outline in P's `(x, y)` frame.
    pub slot: Region2,
    /// The first failing check of design 7.4, if any.
    pub skip: Option<SlotSkip>,
    /// The tab's outline in T's `(u, z)` frame (design 7.1), or why it is not made.
    pub tab: core::result::Result<Region2, TabSkip>,
    /// The levels `(w_A, w_B)` of T's faces A and B across the strip, what the tab prism spans.
    pub faces: (f64, f64),
}

/// One stretch of the strip and its tabs, or why it gets none.
#[derive(Clone, Debug, PartialEq)]
pub struct StretchPlan {
    /// The stretch `[a, b]` along the strip.
    pub stretch: (f64, f64),
    /// Its tabs, or why there are none.
    pub tabs: core::result::Result<Vec<TabPlan>, StretchSkip>,
}

/// The recipe's answer for a pair: the strip's run `d` in P's frame and its stretches, or why
/// the pair has no joint.
pub type TabSlotPlan = core::result::Result<(Vec2, Vec<StretchPlan>), PairSkip>;
impl Answer for Vec<Region2> {}

impl Answer for FarSide {}

impl Body {
    /// This body as the tab plate T against `slot` (S) on `p`, a plane of one of S's outward
    /// planar faces, at `tol` (the caller's: ops invents none): a joint (how T meets `p` and its
    /// plate faces) or why there is none ([`solidcore::plate_contact::pair_at`]). Neither body
    /// changes.
    ///
    /// # Errors
    /// [`crate::Error::Refused`], in the kernel's words, for a `tol` not positive and finite, a
    /// bad plane, or a contact or overlap the kernel does not decide; those of the session.
    pub fn plate_pair(&self, slot: &Body, p: Plane, tol: f64) -> Result<Pair> {
        poisoned(&[self, slot])?;
        run_on("plate_contact::pair", &[("t", self), ("s", slot)], |k| {
            let t = copy_of(k, self)?;
            let s = copy_of(k, slot)?;
            pc::pair_at(k, &t, &s, p, tol)
        })
    }

    /// [`Body::plate_pair`] with the swap [m10] ([`solidcore::plate_contact::with_swap`]): when
    /// this body is skipped for want of plate faces or as lying face to face on `slot`, `slot` is
    /// tried as the tab plate on `q`, a plane of one of this body's outward planar faces, and a
    /// joint there makes the skip [`PairSkip::Swapped`].
    ///
    /// # Errors
    /// Those of [`Body::plate_pair`], for either way round.
    pub fn plate_pair_swapped(&self, slot: &Body, p: Plane, q: Plane, tol: f64) -> Result<Pair> {
        poisoned(&[self, slot])?;
        run_on(
            "plate_contact::pair_swapped",
            &[("t", self), ("s", slot)],
            |k| {
                let t = copy_of(k, self)?;
                let s = copy_of(k, slot)?;
                let forward = pc::pair_at(k, &t, &s, p, tol)?;
                pc::with_swap(|| Ok(forward), || pc::pair_at(k, &s, &t, q, tol))
            },
        )
    }

    /// [`Body::plate_pair`] over several candidate planes of `slot` (design v2 4.2, 5.3): each is
    /// asked in turn; one joint is taken as it is; of several, the face pick `near` chooses by
    /// [`solidcore::plate_contact::choose_contact`] over each joint's
    /// [`solidcore::plate_contact::contact_distance`], else the pair is skipped
    /// [`PairSkip::SeveralContacts`]. No joint: the first plane's skip. Bodies whose exact boxes
    /// are more than `tol` apart are `no_contact` before any plane is asked. Neither body changes.
    ///
    /// # Errors
    /// Those of [`Body::plate_pair`]; [`crate::Error::Argument`] for no planes.
    pub fn plate_pair_near(
        &self,
        slot: &Body,
        planes: &[Plane],
        near: Option<Point3>,
        tol: f64,
    ) -> Result<NearPair> {
        poisoned(&[self, slot])?;
        if planes.is_empty() {
            return Err(Error::Argument);
        }
        if let Some(gap) = boxes_gap(self, slot, tol)? {
            // Quick reject (design v2 5.2, [m18]): exact boxes more than tol apart never meet on
            // any plane, and a far pair's distance need not be decided to say so.
            let distance = self.boundary_distance(slot, tol).map_or(gap, |g| g.upper);
            return Ok(Err(PairSkip::Contact(Contact::NoContact { distance })));
        }
        run_on(
            "plate_contact::pair_near",
            &[("t", self), ("s", slot)],
            |k| {
                let t = copy_of(k, self)?;
                let s = copy_of(k, slot)?;
                let mut joints = Vec::new();
                let mut first = None;
                for &p in planes {
                    match pc::pair_at(k, &t, &s, p, tol)? {
                        Ok(j) => joints.push((p, j)),
                        Err(why) => {
                            first.get_or_insert(why);
                        }
                    }
                }
                match joints.as_slice() {
                    [] => Ok(Err(first.unwrap_or(PairSkip::SeveralContacts))),
                    [one] => Ok(Ok(*one)),
                    _ => {
                        let Some(q) = near else {
                            return Ok(Err(PairSkip::SeveralContacts));
                        };
                        let mut d = Vec::with_capacity(joints.len());
                        for &(p, _) in &joints {
                            d.push(
                                pc::contact_distance(k, &t, &s, p, q, tol)?
                                    .unwrap_or(f64::INFINITY),
                            );
                        }
                        Ok(match pc::choose_contact(&d, tol) {
                            Some(i) => joints.get(i).copied().ok_or(PairSkip::SeveralContacts),
                            None => Err(PairSkip::SeveralContacts),
                        })
                    }
                }
            },
        )
    }

    /// This body as the slot plate S: its face region in `p` ([`solidcore::plate_contact::slot_face`],
    /// in the `(u, w)` frame [`Body::plate_pair`] reads), what the slot checks of design 7.4
    /// test a slot outline against. Empty when the body has no face in `p`. It does not change.
    ///
    /// # Errors
    /// [`crate::Error::Refused`], in the kernel's words, for a `tol` not positive and finite or a
    /// bad plane; those of the session.
    pub fn slot_face(&self, p: Plane, tol: f64) -> Result<Vec<Region2>> {
        poisoned(&[self])?;
        run_on("plate_contact::slot_face", &[("s", self)], |k| {
            let s = copy_of(k, self)?;
            pc::slot_face(k, &s, p, tol)
        })
    }

    /// This body as the slot plate S: its thickness under `p`
    /// ([`solidcore::plate_contact::slot_thickness`]), `None` when it has no face below `p`. It
    /// does not change.
    ///
    /// # Errors
    /// [`crate::Error::Refused`], in the kernel's words, for a `tol` not positive and finite or a
    /// bad plane; those of the session.
    pub fn slot_thickness(&self, p: Plane, tol: f64) -> Result<Option<f64>> {
        poisoned(&[self])?;
        run_on("plate_contact::slot_thickness", &[("s", self)], |k| {
            let s = copy_of(k, self)?;
            pc::slot_thickness(k, &s, p, tol)
        })
    }

    /// This body as the slot plate S: its far side under one slot `outline` (in `p`'s frame,
    /// [`Body::slot_face`]'s `(u, w)` plane), the thickness `t_S,k` there or why the tab is
    /// skipped ([`solidcore::plate_contact::slot_thickness_under`], design 5.6). It does not
    /// change.
    ///
    /// # Errors
    /// [`crate::Error::Refused`], in the kernel's words, for a `tol` not positive and finite, a
    /// bad plane or loops the placement cannot decide; those of the session.
    pub fn slot_thickness_under(&self, p: Plane, outline: &Loop2, tol: f64) -> Result<FarSide> {
        poisoned(&[self])?;
        run_on("plate_contact::slot_thickness_under", &[("s", self)], |k| {
            let s = copy_of(k, self)?;
            pc::slot_thickness_under(k, &s, p, outline, tol)
        })
    }

    /// This body as the tab plate T against `slot` (S) on `p`: the strip Σ, T's region meeting
    /// S's face in `p` ([`solidcore::plate_contact::strip`], in [`Body::slot_face`]'s `(u, w)`
    /// frame), what the tabs are laid out along. `None` when T meets no area of S's face there.
    /// Neither body changes.
    ///
    /// # Errors
    /// [`crate::Error::Refused`], in the kernel's words, for a `tol` not positive and finite, a
    /// bad plane, or an overlap the kernel does not decide; those of the session.
    pub fn strip(&self, slot: &Body, p: Plane, tol: f64) -> Result<Option<Region2>> {
        poisoned(&[self, slot])?;
        run_on("plate_contact::strip", &[("t", self), ("s", slot)], |k| {
            let t = copy_of(k, self)?;
            let s = copy_of(k, slot)?;
            pc::strip(k, &t, &s, p, tol)
        })
    }

    /// The Tab and Slot recipe for this body as T against `slot` (S) on `p` (design 5 to 7.4):
    /// the pair ([`Body::plate_pair`]), the strip Σ ([`Body::strip`]) and its run
    /// ([`solidcore::plate_contact::strip_direction`] from the joint's face a), its band and
    /// defects, the stretches, the tabs of each ([`solidcore::tab_slot::place`] with the laser
    /// `g_min`), and each slot outline ([`solidcore::tab_slot::slot_outline_along`], across Σ's
    /// width) checked against S's face in `p` ([`Body::slot_face`]): cut when it passes on any
    /// region, else the first region's skip (`at_edge` when S has no face there). Every number
    /// is the kernel's; neither body changes.
    ///
    /// # Errors
    /// Those of the reads it makes and of the kernel's checks of `spec` and `tol`.
    pub fn tab_slot_plan(
        &self,
        slot: &Body,
        p: Plane,
        spec: TabSlotSpec,
        tol: f64,
    ) -> Result<TabSlotPlan> {
        match self.plate_pair(slot, p, tol)? {
            Ok(joint) => self.tab_slot_plan_for(slot, p, &joint, spec, tol).map(Ok),
            Err(skip) => Ok(Err(skip)),
        }
    }

    /// [`Body::tab_slot_plan`] for a `joint` already found ([`Body::plate_pair`] of this body
    /// against `slot` on `p`): the run and the stretches with their tabs. Stretch `i` draws its
    /// widths from [`ts::stretch_seed`]`(spec.seed, i)`, so a resize that keeps the stretches
    /// keeps every tab's width offset, while removing or reordering a stretch of this pair
    /// reshuffles the widths of the stretches after it.
    ///
    /// # Errors
    /// Those of [`Body::tab_slot_plan`].
    pub fn tab_slot_plan_for(
        &self,
        slot: &Body,
        p: Plane,
        joint: &PairJoint,
        spec: TabSlotSpec,
        tol: f64,
    ) -> Result<(Vec2, Vec<StretchPlan>)> {
        let d = pc::strip_direction(p, joint.faces.a).map_err(status)?;
        let Some(sigma) = self.strip(slot, p, tol)? else {
            return Ok((d, Vec::new()));
        };
        let (band, defects) = pc::strip_defects(&sigma, d, tol).map_err(status)?;
        let across = pc::strip_across(&sigma, d, tol).map_err(status)?;
        let face = slot.slot_face(p, tol)?;
        let t_s = slot.slot_thickness(p, tol)?;
        let level = match joint.contact {
            Contact::Touch { delta } => delta,
            _ => 0.0,
        };
        let g_min = ts::laser_g_min(spec.clearance, spec.min_land).map_err(status)?;
        let mut out = Vec::new();
        for (index, stretch) in pc::stretches(band, &defects, tol)
            .map_err(status)?
            .into_iter()
            .enumerate()
        {
            let starts = ts::place(stretch, spec.layout, spec.width, spec.end_distance, g_min)
                .map_err(status)?;
            let tabs = match starts {
                Err(skip) => Err(skip),
                Ok(starts) => {
                    let sized = ts::vary(
                        stretch,
                        &starts,
                        spec.width,
                        spec.end_distance,
                        g_min,
                        stretch_seed(spec.seed, index),
                        spec.width_jitter,
                    )
                    .map_err(status)?;
                    let mut tabs = Vec::with_capacity(sized.len());
                    for (start, width) in sized {
                        let outline = ts::slot_outline_along(
                            start,
                            width,
                            across,
                            spec.clearance,
                            spec.thickness_clearance,
                            d,
                        )
                        .map_err(status)?;
                        let mut skip = Some(SlotSkip::AtEdge);
                        for (i, region) in face.iter().enumerate() {
                            let s = ts::check_slot(&outline, region, spec.min_land, tol)
                                .map_err(status)?;
                            if s.is_none() || i == 0 {
                                skip = s;
                            }
                            if s.is_none() {
                                break;
                            }
                        }
                        let t_k = match slot.slot_thickness_under(p, &outline.outer, tol)? {
                            FarSide::Thickness(t) => Some(t),
                            far => {
                                if skip.is_none() {
                                    skip = Some(if far == FarSide::Uneven {
                                        SlotSkip::UnevenFarSide
                                    } else {
                                        SlotSkip::NoFarSide
                                    });
                                }
                                t_s
                            }
                        };
                        let tab = ts::tab_outline_for(
                            start,
                            width,
                            t_k,
                            spec.protrusion,
                            level,
                            spec.tip_chamfer,
                        )
                        .map_err(status)?;
                        tabs.push(TabPlan {
                            start,
                            width,
                            slot: outline,
                            skip,
                            tab,
                            faces: across,
                        });
                    }
                    Ok(tabs)
                }
            };
            out.push(StretchPlan { stretch, tabs });
        }
        Ok((d, out))
    }

    /// [`Body::tab_slot_plan`] applied (design 7): every tab whose slot passes 7.4 and whose
    /// outline is made is extruded across T ([`tab_prism`]) and joined to a copy of this body,
    /// and its slot ([`slot_prism`], S's thickness under `p`, `spec.overshoot` past each face)
    /// cut from a copy of `slot`. A skipped slot makes no tab. The tab-plate cuts of 7.3 (root
    /// dogbones, T-slot cut-outs) belong to router dogbones and bolts; a laser joint has none.
    /// Neither body changes.
    ///
    /// # Errors
    /// Those of [`Body::tab_slot_plan`], of the prisms and of the booleans.
    pub fn tab_slot_cut(
        &self,
        slot: &Body,
        p: Plane,
        spec: TabSlotSpec,
        tol: f64,
    ) -> Result<core::result::Result<TabSlotCut, PairSkip>> {
        let joint = match self.plate_pair(slot, p, tol)? {
            Ok(joint) => joint,
            Err(skip) => return Ok(Err(skip)),
        };
        let (d, plan) = self.tab_slot_plan_for(slot, p, &joint, spec, tol)?;
        // An overlap joint (T sunk into S) is planned as T trimmed to P [M2]; the tabs are joined
        // to that trimmed plate, so T keeps no material on S's side of P but its tabs.
        let base = if joint.contact == Contact::Overlap {
            trim_to(self, p)?
        } else {
            self.copy()?
        };
        let mut tabs = vec![base];
        let mut slots = Vec::new();
        for t in plan.iter().filter_map(|st| st.tabs.as_ref().ok()).flatten() {
            let (Ok(outline), None) = (&t.tab, t.skip) else {
                continue;
            };
            let FarSide::Thickness(t_k) = slot.slot_thickness_under(p, &t.slot.outer, tol)? else {
                continue;
            };
            tabs.push(tab_prism(p, d, outline, t.faces)?);
            slots.push(slot_prism(p, &t.slot, t_k, spec.overshoot)?);
        }
        let tab_plate = union_all(tabs)?;
        let slot_plate = if slots.is_empty() {
            slot.copy()?
        } else {
            boolean(slot.copy()?, union_all(slots)?, BooleanOp::Subtract)?.ok_or(Error::Empty)?
        };
        Ok(Ok(TabSlotCut {
            tab_plate,
            slot_plate,
            d,
            plan,
        }))
    }
}

/// The tool faces one pair's cuts bring to each plate's boolean (design v2 6.4, counted against
/// `MAX_TOOL_FACES` and `SLOW_TOOL_FACES` per plate): `(T's, S's)`, over the tabs that
/// [`Body::tab_slot_cut`] makes (tab outline made and slot not skipped). A prism of a region has
/// one face per segment of each of its loops and two caps.
#[must_use]
pub fn tool_faces(plan: &[StretchPlan]) -> (usize, usize) {
    let prism = |r: &Region2| {
        r.holes
            .iter()
            .fold(r.outer.segs.len(), |n, h| n + h.segs.len())
            + 2
    };
    plan.iter()
        .filter_map(|st| st.tabs.as_ref().ok())
        .flatten()
        .filter(|t| t.skip.is_none())
        .filter_map(|t| t.tab.as_ref().ok().map(|tab| (prism(tab), prism(&t.slot))))
        .fold((0, 0), |(a, b), (t, s)| (a + t, b + s))
}

/// `t` trimmed to `p`: a copy with everything on the back of `p` (against its normal) cut away
/// by a slab ([`slot_prism`] of a square in `p`'s frame) that holds all of `t` behind `p`.
///
/// # Errors
/// Those of [`Body::bounds`], of the slab and of the boolean; [`crate::Error::Empty`] when
/// nothing of `t` lies in front of `p`.
#[allow(
    clippy::float_arithmetic,
    reason = "the slab's size: a bound on the body's reach from p's frame origin"
)]
fn trim_to(t: &Body, p: Plane) -> Result<Body> {
    let (lo, hi) = t.bounds()?;
    let reach = lo.iter().chain(&hi).fold(0.0_f64, |m, v| m.max(v.abs()));
    // Every point of t is within sqrt(3) * reach of the world origin, so within that plus
    // |offset| of p's frame origin: a half side and depth of 4 * (reach + |offset| + 1) hold it.
    let r = 4.0 * (reach + p.offset.abs() + 1.0);
    let square = ts::slot_outline(-r, 2.0 * r, (-r, r), 0.0).map_err(status)?;
    let slab = slot_prism(p, &square, 2.0 * r, 0.0)?;
    boolean(t.copy()?, slab, BooleanOp::Subtract)?.ok_or(Error::Empty)
}

/// Tab `k`'s prism ([`solidcore::plate_contact::tab_prism`]): `outline` (a [`TabPlan`]'s tab,
/// in T's `(u, z)` frame on `p`, `u` along `d`) extruded across T from `faces.0` to `faces.1`.
///
/// # Errors
/// [`crate::Error::Refused`], in the kernel's words, for a bad plane, direction or faces; those of
/// the session.
pub fn tab_prism(p: Plane, d: Vec2, outline: &Region2, faces: (f64, f64)) -> Result<Body> {
    run("plate_contact::tab_prism", |k| {
        pc::tab_prism(k, p, d, outline, faces)
    })
    .map(Body::new)
}

/// Slot `k`'s prism ([`solidcore::plate_contact::slot_prism`]): `outline` (a [`TabPlan`]'s
/// slot, in `p`'s frame) extruded along `p`'s normal from `−t_s − over` to `over`.
///
/// # Errors
/// [`crate::Error::Refused`], in the kernel's words, for a bad plane, thickness or overshoot;
/// those of the session.
pub fn slot_prism(p: Plane, outline: &Region2, t_s: f64, over: f64) -> Result<Body> {
    run("plate_contact::slot_prism", |k| {
        pc::slot_prism(k, p, outline, t_s, over)
    })
    .map(Body::new)
}

/// `r` with every y turned (`y -> -y`), loops reversed to keep the outer counter-clockwise: a
/// region in the frame of a plane read in the frame of the plane with the opposite normal
/// (whose x is the same and whose y is turned).
#[allow(
    clippy::float_arithmetic,
    reason = "a reflection: negation only, exact"
)]
fn flip_y(r: &Region2) -> Region2 {
    use solidcore::prism::profile::{Loop2, Seg2};
    let pt = |q: solidcore::math::Point2| solidcore::math::Point2::new(q.x, -q.y);
    let flip = |l: &Loop2| {
        Loop2 {
            segs: l
                .segs
                .iter()
                .map(|g| match *g {
                    Seg2::Line { a, b } => Seg2::Line { a: pt(a), b: pt(b) },
                    Seg2::Arc {
                        center,
                        radius,
                        start,
                        sweep,
                    } => Seg2::Arc {
                        center: pt(center),
                        radius,
                        start: -start,
                        sweep: -sweep,
                    },
                    Seg2::Cubic { p0, p1, p2, p3 } => Seg2::Cubic {
                        p0: pt(p0),
                        p1: pt(p1),
                        p2: pt(p2),
                        p3: pt(p3),
                    },
                    Seg2::Conic { a, apex, b, w } => Seg2::Conic {
                        a: pt(a),
                        apex: pt(apex),
                        b: pt(b),
                        w,
                    },
                    Seg2::Bezier { n, p } => Seg2::Bezier { n, p: p.map(pt) },
                })
                .collect(),
        }
        .reversed()
    };
    Region2 {
        outer: flip(&r.outer),
        holes: r.holes.iter().map(flip).collect(),
    }
}

/// Why a joint of one feature ([`tab_slot_joints`]) is not made.
#[derive(Clone, Debug, PartialEq)]
pub enum JointSkip {
    /// The pair itself has no joint ([`Body::tab_slot_plan`]).
    Pair(PairSkip),
    /// Its slots meet those of the earlier joint at this index on the same slot plate (design
    /// 5.7 `meets_other_joint`).
    MeetsOtherJoint(usize),
    /// One of its plates already takes the earlier joint at this index in another direction
    /// (design 5.7 `other_direction`): a slot plate's is its `n`, a tab plate's its `m`.
    OtherDirection(usize),
}

impl JointSkip {
    /// The skip's reason id of design v2 11.3: the pair's ([`PairSkip::reason_id`]),
    /// `meets_other_plate_joint` or `other_direction`.
    #[must_use]
    pub const fn reason_id(&self) -> &'static str {
        match self {
            Self::Pair(p) => p.reason_id(),
            Self::MeetsOtherJoint(_) => "meets_other_plate_joint",
            Self::OtherDirection(_) => "other_direction",
        }
    }
}

/// One feature's joints in pick order (design 5.7): each `(t, s, p)` names the tab plate and
/// the slot plate by index into `plates` and the plane P of S. Each joint is planned
/// ([`Body::tab_slot_plan`]); a later joint whose slot outlines meet (by
/// [`solidcore::tab_slot::apart`], `spec.min_land`) a slot of an earlier made joint on the same S
/// and P is skipped, naming that joint; before that, a joint asking a plate for another
/// direction (up to sign, [`solidcore::plate_contact::bearing`]) than an earlier made joint
/// gave it is skipped `other_direction`, naming that joint. The answer has one entry per joint, `None` for a joint
/// that is made. No plate changes. Slots on S's planes of one direction (both faces of S) are
/// compared in one frame; tab-plate cuts are not compared (a laser joint has none).
///
/// # Errors
/// [`crate::Error::Argument`] for a plate index out of range; those of
/// [`Body::tab_slot_plan`] and of the kernel's checks.
pub fn tab_slot_joints(
    plates: &[Body],
    joints: &[(usize, usize, Plane)],
    spec: TabSlotSpec,
    tol: f64,
) -> Result<Vec<Option<JointSkip>>> {
    Ok(plan_joints(plates, joints, &vec![spec; joints.len()], tol)?
        .into_iter()
        .map(|(skip, _)| skip)
        .collect())
}

/// The gap between two bodies' exact boxes ([`Body::bounds`]) when it is more than `tol`
/// ([`solidcore::plate_contact::boxes_gap`]), else `None`.
fn boxes_gap(a: &Body, b: &Body, tol: f64) -> Result<Option<f64>> {
    Ok(pc::boxes_gap(a.bounds()?, b.bounds()?, tol))
}

/// [`tab_slot_joints`] with each made joint's plan (empty for a skipped joint), joint `j` laid
/// out by `specs[j]`.
fn plan_joints(
    plates: &[Body],
    joints: &[(usize, usize, Plane)],
    specs: &[TabSlotSpec],
    tol: f64,
) -> Result<Vec<(Option<JointSkip>, Vec<StretchPlan>)>> {
    if specs.len() != joints.len() {
        return Err(Error::Argument);
    }
    // (joint, slot plate, P, slot outline) of every made joint's slots.
    let mut cuts: Vec<(usize, usize, Plane, Region2)> = Vec::new();
    // The direction each plate takes and the joint that gave it.
    let mut dirs: Vec<Option<(Vec3, usize)>> = vec![None; plates.len()];
    let mut out = Vec::with_capacity(joints.len());
    for (j, (&(t, s, p), &spec)) in joints.iter().zip(specs).enumerate() {
        let (Some(tab), Some(slot)) = (plates.get(t), plates.get(s)) else {
            return Err(Error::Argument);
        };
        if let Some(gap) = boxes_gap(tab, slot, tol)? {
            // Quick reject (design v2 5.2, [m18]): exact boxes more than tol apart.
            let distance = tab.boundary_distance(slot, tol).map_or(gap, |g| g.upper);
            let skip = PairSkip::Contact(Contact::NoContact { distance });
            out.push((Some(JointSkip::Pair(skip)), Vec::new()));
            continue;
        }
        let joint = match tab.plate_pair(slot, p, tol)? {
            Ok(joint) => joint,
            Err(skip) => {
                out.push((Some(JointSkip::Pair(skip)), Vec::new()));
                continue;
            }
        };
        let m = joint.faces.b.normal;
        let (_, plan) = tab.tab_slot_plan_for(slot, p, &joint, spec, tol)?;
        let mut other_direction = None;
        for (plate, dir) in [(s, p.normal), (t, m)] {
            if let Some(Some((had, by))) = dirs.get(plate) {
                if !matches!(
                    pc::bearing(*had, dir).map_err(status)?,
                    pc::Bearing::Same | pc::Bearing::Opposite
                ) {
                    other_direction = Some(*by);
                    break;
                }
            }
        }
        if let Some(by) = other_direction {
            out.push((Some(JointSkip::OtherDirection(by)), Vec::new()));
            continue;
        }
        let mine: Vec<Region2> = plan
            .iter()
            .filter_map(|st| st.tabs.as_ref().ok())
            .flatten()
            .filter(|tp| tp.skip.is_none() && tp.tab.is_ok())
            .map(|tp| tp.slot.clone())
            .collect();
        let mut meets = None;
        'earlier: for (other, _, q, cut) in cuts.iter().filter(|c| c.1 == s) {
            // A cut on the other face of S (opposite normal, same frame x) is read in p's frame
            // with its y turned; a cut on a face in another direction is not compared.
            let cut = if *q == p {
                cut.clone()
            } else {
                match pc::bearing(q.normal, p.normal).map_err(status)? {
                    pc::Bearing::Same => cut.clone(),
                    pc::Bearing::Opposite => flip_y(cut),
                    _ => continue,
                }
            };
            for o in &mine {
                if ts::apart(&[cut.clone(), o.clone()], spec.min_land, tol)
                    .map_err(status)?
                    .is_some()
                {
                    meets = Some(*other);
                    break 'earlier;
                }
            }
        }
        if let Some(other) = meets {
            out.push((Some(JointSkip::MeetsOtherJoint(other)), Vec::new()));
            continue;
        }
        // A joint that cuts nothing (every tab refused) holds no direction on its plates.
        let cuts_something = !mine.is_empty();
        cuts.extend(mine.into_iter().map(|o| (j, s, p, o)));
        for (plate, dir) in [(s, p.normal), (t, m)]
            .into_iter()
            .filter(|_| cuts_something)
        {
            if let Some(d @ None) = dirs.get_mut(plate) {
                *d = Some((dir, j));
            }
        }
        out.push((None, plan));
    }
    Ok(out)
}

/// The most tool faces one plate's boolean takes (design v2 6.4): past it a feature is refused
/// `too_many_tool_faces`. A starting value, measured outside the repository.
pub const MAX_TOOL_FACES: usize = 2_000;

/// Past this many tool faces on one plate the feature warns `slow` (design v2 6.4). A starting
/// value, measured outside the repository.
pub const SLOW_TOOL_FACES: usize = 800;

/// [`tab_slot_joints`] and the tool faces each plate's boolean takes over the feature's made
/// joints ([`tool_faces`]: a joint's tab faces go to its tab plate, its slot faces to its slot
/// plate), one count per entry of `plates`.
///
/// # Errors
/// Those of [`tab_slot_joints`].
pub fn tab_slot_tool_faces(
    plates: &[Body],
    joints: &[(usize, usize, Plane)],
    spec: TabSlotSpec,
    tol: f64,
) -> Result<(Vec<Option<JointSkip>>, Vec<usize>)> {
    tab_slot_tool_faces_each(plates, joints, &vec![spec; joints.len()], tol)
}

/// [`tab_slot_tool_faces`] with a spec per joint (`specs[j]` lays out joint `j`): plate pairs of
/// one feature differ in thickness, so in their default tab width and overshoot, and the skips
/// are decided on the tabs each joint will cut.
///
/// # Errors
/// [`crate::Error::Argument`] when `specs` and `joints` differ in length; those of
/// [`tab_slot_joints`].
pub fn tab_slot_tool_faces_each(
    plates: &[Body],
    joints: &[(usize, usize, Plane)],
    specs: &[TabSlotSpec],
    tol: f64,
) -> Result<(Vec<Option<JointSkip>>, Vec<usize>)> {
    let planned = plan_joints(plates, joints, specs, tol)?;
    let mut faces = vec![0_usize; plates.len()];
    for (&(t, s, _), (_, plan)) in joints.iter().zip(&planned) {
        let (on_t, on_s) = tool_faces(plan);
        for (plate, n) in [(t, on_t), (s, on_s)] {
            if let Some(f) = faces.get_mut(plate) {
                *f = f.saturating_add(n);
            }
        }
    }
    Ok((planned.into_iter().map(|(skip, _)| skip).collect(), faces))
}

/// A plate whose boolean takes too many tool faces (design v2 6.4), from [`check_tool_faces`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolFaceCap {
    /// More than the most: the feature is refused.
    TooMany {
        /// The plate's index.
        plate: usize,
        /// Its tool faces.
        faces: usize,
    },
    /// More than the slow count: the feature is made, with a warning.
    Slow {
        /// The plate's index.
        plate: usize,
        /// Its tool faces.
        faces: usize,
    },
}

impl ToolFaceCap {
    /// The reason id of design v2 11: `too_many_tool_faces` or `slow`.
    #[must_use]
    pub const fn reason_id(&self) -> &'static str {
        match self {
            Self::TooMany { .. } => "too_many_tool_faces",
            Self::Slow { .. } => "slow",
        }
    }
}

/// The plate with the most tool faces (the first of equals) checked against `max` (refused past
/// it) and `slow` (a warning past it), the caller's ([`MAX_TOOL_FACES`], [`SLOW_TOOL_FACES`]):
/// `None` when no plate passes `slow`.
#[must_use]
pub fn check_tool_faces(per_plate: &[usize], max: usize, slow: usize) -> Option<ToolFaceCap> {
    let (plate, faces) = per_plate.iter().copied().enumerate().fold(
        None,
        |best: Option<(usize, usize)>, (i, n)| match best {
            Some((_, m)) if m >= n => best,
            _ => Some((i, n)),
        },
    )?;
    if faces > max {
        Some(ToolFaceCap::TooMany { plate, faces })
    } else if faces > slow {
        Some(ToolFaceCap::Slow { plate, faces })
    } else {
        None
    }
}

#[cfg(test)]
#[path = "plate_contact_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
