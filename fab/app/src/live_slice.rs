//! The live slice: what the headset, the desktop's Slice render mode and the Print path get from Fab's
//! slicing engine ([`makepad_fab_slice::live`]). A grab sends each part's transform here
//! every headset frame ([`LiveSlice::set_transform`], coalescing: only the newest one per
//! part is ever worked on) and the views draw the newest progressive result
//! ([`LiveSlice::latest`], never blocking) at their own frame rate. A release asks for the
//! refined result ([`LiveSlice::release`]); the committed edit then reslices the plate.
//!
//! One engine slices for every view: the Print editor's Slice asks it for the exact result
//! ([`settle`]) and the live views share its contours and toolpaths (a plate and settings
//! already sliced live settle without slicing again). A second engine answers the model
//! worker's printability checks, so a check never cancels the user's slice.
//!
//! What streams in (each part kept by content, so a part that only moves costs nothing):
//! - `Contours`: every part's layer contours;
//! - then, released: final model layers (`Refined` with `preview`, `layers_done` of
//!   `layers_total`), followed by support additions, plate checks and the merged plan;
//! - sliced printability layer by layer (`checking`: done, total) stays last.
//! The desktop settles that same input only when Print, Export or Slice asks for it.
//!
//! [`cancel`]: nothing to slice any more (no view wants one, a plate that cannot print): idle, zero CPU.
//!
//! Main-loop cost: `set_transform` stores the transform in the engine's state under a mutex
//! held for the store; `latest` clones an `Arc` under a `try_lock`. Every result is built on
//! the engine's jobs. Every lock here is held for a pointer move or a few field updates, and
//! none is taken while another is held ([`Leaf`], [`Shot`]).

use crate::print::{CheckSetup, PrintEvent};
use fab::print::{issue_markers, Bead, Contours, LiveChunk, PreviewBlock, PreviewLayer, PrintPreview, PREVIEW_SLOTS};
use fab_model::eval::Evaluated;
use fab_plate::Plate;
use makepad_fab_gcode::record::MoveRecord;
use makepad_fab_slice::gcode_text::SliceCache;
use makepad_fab_slice::live_paths::LivePaths;
use makepad_fab_slice::live::{Affine, CutLayers, Estimate, Frame, LiveEngine, LiveEvent, LiveInput, PartField, RecordTaker, Sink, Spawn, TreeShape, Urgency};
use makepad_fab_gcode::record::MoveKind;
use makepad_fab_slicer::geom::{ExPolygon, Pt};
use makepad_fab_toolpath::par::Crew;
use makepad_widgets::makepad_platform::retained_instances::{InstanceSegment, RetainedInstances};
use makepad_widgets::makepad_platform::thread::{checkpoint, without_permit, worker_wanted, Class, TaskPool, TaskScope, Ticket, Version};
use makepad_widgets::*;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Row-major affine in printer mm (Z up): `p' = m * p`.
pub type PartTransform = Affine;

pub const IDENTITY: PartTransform = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// How far a result has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LiveStage {
    /// Contours plus the moved plate's printability, during the grab.
    Issues,
    /// Released: the toolpaths (`preview`, as far as they are) and the printability.
    Refined,
}

/// One progressive result.
pub struct LiveResult {
    /// The engine's input revision; a result of an older one is never newer.
    pub revision: u64,
    pub stage: LiveStage,
    /// One bead per contour edge, [`PREVIEW_SLOTS`] floats each, on its layer: per
    /// part and layer, shared with the slots (and their GPU buffers) while unchanged.
    pub contours: Contours,
    pub layer_height: f32,
    /// The plate's report so far and its markers.
    pub report: Option<Arc<fab_printability::Report>>,
    pub markers: Option<RetainedInstances>,
    /// `Refined`: the toolpaths as print preview beads (draw with `draw_print_placed`).
    pub preview: Option<Arc<PrintPreview>>,
    /// Toolpath layers complete, of all (the preview's progress).
    pub layers_done: u32,
    pub layers_total: u32,
    /// All parts' layers and supports have reached the assembled plate.
    pub complete: bool,
    /// Printability on the toolpaths: layers checked, of all (`done == total`: checked).
    #[allow(dead_code)] // FABUI's "checking… N/total"
    pub checking: (u32, u32),
}

impl std::fmt::Debug for LiveResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveResult").field("revision", &self.revision).field("stage", &self.stage).field("cuts", &self.contours.all.count()).field("preview", &self.preview.is_some()).field("layers", &(self.layers_done, self.layers_total)).finish()
    }
}

/// What a settle for the Print editor needs to turn the slice into its result.
pub struct PrintJob {
    pub head_envelope: std::path::PathBuf,
    pub gen: u64,
    pub settings: fab::print::PrintSettings,
    /// Print-side spool colours, independent of the viewport.
    pub colours: Vec<[f32; 4]>,
    pub model_colours: Vec<[f32; 4]>,
    pub shared_tools: Vec<usize>,
    pub machine: fab_plate::machine::Machine,
    pub name: String,
    /// The plate's printed objects, the beads' part indices.
    pub objects: Arc<[String]>,
    /// `Some(id)`: the model worker's printability check (answered as `Checked`).
    pub check: Option<u64>,
    /// The check's report when the plate cannot be sliced.
    pub fallback: Option<Arc<dyn Fn() -> Arc<fab_printability::Report> + Send + Sync>>,
    /// The installed profiles when the job slices with them (the safety check reads the
    /// printer's system preset and templates from them); None: Fab defaults.
    pub catalog: Option<Arc<crate::print::Catalog>>,
    /// A test plate's input: its pieces say whose each of the slice's moves are.
    pub tests: Option<makepad_fab_slice::live::MakeInput>,
    /// The plate's heat-set inserts to melt in after the print ([`crate::print::melt_steps`]),
    /// each with the job tool (0-based) its part prints in: the iron takes that filament's print
    /// temperature.
    pub melts: Vec<(fab::print::PreviewMelt, usize)>,
}

impl PrintJob {
    pub fn palettes(&self) -> fab::print::ToolColours {
        fab::print::ToolColours { material: self.colours.clone(), model: self.model_colours.clone(), shared_tools: self.shared_tools.clone() }
    }
}

/// A part slot as the views know it: its content's contours and planned layers.
#[derive(Default)]
struct Slot {
    key: u64,
    cut: Option<Arc<CutLayers>>,
    /// Layers of `cut` that are the previous content's until they are traced (end exclusive).
    stale: Vec<(u32, u32)>,
    /// Its plan's region streams (0: not known yet) and layers.
    regions: u32,
    total: u32,
    /// (layer index, region) → its plan's paths, complete: their records (times from 0) are
    /// made only as a tile is built from them.
    layers: BTreeMap<(u32, u32), Arc<LivePaths>>,
    /// Who planned each of `layers`.
    by: BTreeMap<(u32, u32), PlannedBy>,
    /// The newest engine revision whose plan this slot (its content) has.
    revision: u64,
    /// Support islands by model layer, with support-only indices after `total`.
    supports: BTreeMap<u32, Arc<LivePaths>>,
    supports_done: bool,
    /// The trees of its supports' plan, in its frame (none while they are planned anew), and
    /// which of the trees the engine sent they are ([`TREES_SENT`]; 0: none).
    trees: (u64, Arc<[TreeShape]>),
    /// The last complete content, its beads shown where neither this content nor a `newer` ghost
    /// has a layer yet (it goes once this content is complete).
    good: Option<Box<Slot>>,
    /// The superseded incomplete contents with a layer, newest first, each holding only the
    /// layers no newer one has: their beads are the last drawn of those layers, so they are shown
    /// where this content has no layer yet (they go with `good`). Keeping only the newest one
    /// showed a layer an older content's plan again once two such contents were superseded.
    newer: Vec<Slot>,
    /// Eight-layer bead blocks (their layers' beads by reference) and their runs, kept while
    /// their layer identities stay the same.
    tiles: BTreeMap<u32, (u64, RetainedInstances, Arc<[PreviewBlock]>)>,
    /// Each shown layer's toolpath beads, the identity they were built for and the identity of
    /// the layers either side their walls' steps were taken from, and its runs
    /// ([`PreviewBlock::of_layer`]): a block whose identity changed builds only its changed
    /// layers, and a layer whose neighbours changed only takes new steps.
    layer_tiles: BTreeMap<u32, (u64, u64, RetainedInstances, Arc<[PreviewBlock]>)>,
    /// The contour beads of each layer of `cut` at `beads_at` (None: not built, a layer still
    /// to trace): a cut of the same content keeps them, only its newly traced layers are built.
    beads: Vec<Option<RetainedInstances>>,
    beads_at: Option<Pt>,
    /// The contours this slot shows (its stale layers left out) and their top layer, until
    /// its cut, stale layers or place change.
    contours: Option<(Arc<[Option<RetainedInstances>]>, u32)>,
}

impl Slot {
    /// Keep the last complete content across any number of partial revisions.
    fn renew(&mut self, key: u64) {
        if self.key != key {
            let mut was = std::mem::take(self);
            let revision = was.revision;
            was.beads = Vec::new();
            was.contours = None;
            let tiles = std::mem::take(&mut was.tiles);
            let layer_tiles = std::mem::take(&mut was.layer_tiles);
            // A content shown again while a ghost of it is still kept: those layers are its plan.
            let back = if was.good.as_ref().is_some_and(|g| g.key == key) {
                was.good.take().map(|g| *g)
            } else {
                was.newer.iter().position(|g| g.key == key).map(|k| was.newer.remove(k))
            };
            let (good, newer) = if was.complete() {
                was.good = None;
                was.newer.clear();
                (Some(Box::new(was)), Vec::new())
            } else {
                let good = was.good.take();
                let mut newer = std::mem::take(&mut was.newer);
                if was.top() > 0 {
                    Slot::supersede(&mut newer, was);
                }
                (good, newer)
            };
            *self = match back {
                Some(back) => Slot { revision, good, newer, tiles, layer_tiles, ..back },
                None => Slot { key, revision, good, newer, tiles, layer_tiles, ..Default::default() },
            };
        }
    }

    /// `ghost`, the newest superseded content, goes first in `newer`: the older ghosts keep only
    /// the layers it has not, and one left with none goes.
    fn supersede(newer: &mut Vec<Slot>, ghost: Slot) {
        for old in newer.iter_mut() {
            old.layers.retain(|&(i, _), _| !ghost.has(i));
            old.by.retain(|&(i, _), _| !ghost.has(i));
        }
        newer.retain(|g| g.top() > 0);
        newer.insert(0, ghost);
    }

    /// The contours of `cut` at offset `d` (the slot's part `part`): only layers not built for
    /// this content and place yet are built, the stale ones are left out.
    fn build_contours(&mut self, part: usize, d: Pt) -> usize {
        let cut = self.cut.clone().expect("a slot with contours has a cut");
        if self.beads_at != Some(d) || self.beads.len() != cut.len() {
            self.beads = vec![None; cut.len()];
            self.beads_at = Some(d);
        }
        let (mut top, mut built) = (0u32, 0usize);
        let mut shown = Vec::with_capacity(cut.len());
        for (li, (z, h, layer)) in cut.iter().enumerate() {
            let regions = &layer.regions;
            // A layer still to trace has no contours of the edited part yet.
            if self.stale.iter().any(|&(a, b)| (a..b).contains(&(li as u32))) {
                shown.push(None);
                continue;
            }
            if !regions.is_empty() {
                top = top.max(li as u32);
            }
            let beads = self.beads[li].get_or_insert_with(|| {
                built += 1;
                contour_layer_beads(part, li as u32, *z, *h, regions, d)
            });
            shown.push(Some(beads.clone()));
        }
        self.contours = Some((shown.into(), top));
        built
    }

    /// One past this content's highest complete layer (0: none).
    fn top(&self) -> u32 {
        self.layers.keys().rev().map(|&(i, _)| i).find(|&i| self.has(i)).map_or(0, |i| i + 1)
    }

    /// Every model region and the support pass are complete.
    fn complete(&self) -> bool {
        self.supports_done && self.regions > 0 && (0..self.total).all(|i| self.has(i))
    }

    /// A model layer is complete in every region; a support-only layer stands alone.
    fn has(&self, i: u32) -> bool {
        if i >= self.total { return self.supports.contains_key(&i); }
        self.regions > 0 && (0..self.regions).all(|r| self.layers.contains_key(&(i, r)))
    }

    /// The layer count shown: the plan's, else the last complete content's and the newer
    /// incomplete contents' layers above it.
    fn shown_total(&self) -> u32 {
        let own = self.supports.last_key_value().map_or(self.total, |(&i, _)| self.total.max(i + 1));
        if self.regions != 0 {
            return own;
        }
        let newer = self.newer.iter().map(Slot::top).max().unwrap_or(0);
        self.good.as_ref().map_or(own, |o| o.shown_total()).max(newer)
    }

    /// This content's layer when all regions have it, else the one drawn last before it: the
    /// newest superseded incomplete content's that has it, else the last complete content's.
    fn shown(&self, i: u32) -> Option<&Slot> {
        if self.has(i) {
            return Some(self);
        }
        self.newer.iter().find(|o| o.has(i)).or_else(|| self.good.as_deref().filter(|o| o.has(i)))
    }

    /// The layers of this content's stack: its cut's and those shown above them.
    fn stack_len(&self) -> u32 {
        self.shown_total().max(self.cut.as_ref().map_or(0, |c| c.len() as u32))
    }

    /// The print z of layer `i` of this content's stack: its cut's (traced or not), else the
    /// shown layer's (a support-only layer, a ghost above the cut).
    fn stack_z(&self, i: u32) -> Option<f32> {
        self.cut.as_ref().and_then(|c| c.get(i as usize)).map(|c| c.0 as f32).or_else(|| self.layer_z(i))
    }

    /// The print z of shown layer `i` (its records', else its cut's).
    fn layer_z(&self, i: u32) -> Option<f32> {
        let slot = self.shown(i)?;
        let paths = (0..slot.regions).filter_map(|r| slot.layers.get(&(i, r))).chain(slot.supports.get(&i));
        paths.filter_map(|p| p.z()).next().or_else(|| slot.cut.as_ref().and_then(|c| c.get(i as usize)).map(|c| c.0 as f32))
    }

    /// The plate's `blocks` eight-layer blocks of this part: a block whose shown layers or plate
    /// layer numbers changed is joined anew from its layers' beads, building only the layers
    /// that changed; the others keep theirs (and their GPU buffers). A block with no layer shown
    /// is empty but keeps its place, so the blocks after it keep theirs. A tile's beads are in
    /// the part's own frame (the preview's `part_offsets` place them, so a part that only moves
    /// rebuilds nothing) and carry the plate's layer number (by print z, as the settled slice
    /// numbers them), so the slider cuts every part at the same height.
    fn rebuild_tiles(&mut self, machine: &fab_plate::machine::Machine, part: usize, plate_layer: &dyn Fn(f32) -> u32, blocks: u32, built: &mut usize) -> Vec<ShownTile> {
        let total = self.shown_total();
        self.tiles.retain(|&block, _| block < blocks);
        let mut shown = Vec::new();
        let mut lines = BTreeMap::new();
        for block in 0..blocks {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            let first = shown.len();
            for i in block * TILE_BLOCK..((block + 1) * TILE_BLOCK).min(total) {
                let Some(tile) = self.tile_at(part, i, plate_layer) else { continue };
                (i, tile.hash, tile.stack).hash(&mut hash);
                shown.push(tile);
            }
            let hash = hash.finish();
            if self.tiles.get(&block).is_some_and(|t| t.0 == hash) {
                continue;
            }
            let (mut segments, mut runs, mut at) = (Vec::new(), Vec::new(), 0);
            for tile in &shown[first..] {
                let (beads, layer_runs) = match self.layer_tiles.get(&tile.layer).filter(|t| t.0 == tile.hash) {
                    Some((_, stack, beads, layer_runs)) if *stack == tile.stack => (beads.clone(), layer_runs.clone()),
                    // Only the layers either side changed: the same beads (and runs) take their
                    // new steps.
                    Some((_, _, beads, layer_runs)) => {
                        let mut data = beads.data().to_vec();
                        let layer_runs = layer_runs.clone();
                        self.stack_tile(&mut data, tile.layer, &mut lines);
                        let beads = RetainedInstances::new(PREVIEW_SLOTS, data.into()).expect("whole layer instances");
                        self.layer_tiles.insert(tile.layer, (tile.hash, tile.stack, beads.clone(), layer_runs.clone()));
                        (beads, layer_runs)
                    }
                    None => {
                        let (beads, layer_runs) = self.tile_beads(machine, tile, &mut lines);
                        self.layer_tiles.insert(tile.layer, (tile.hash, tile.stack, beads.clone(), layer_runs.clone()));
                        *built += 1;
                        (beads, layer_runs)
                    }
                };
                runs.extend(layer_runs.iter().map(|b| PreviewBlock { first: b.first + at, end: b.end + at, ..*b }));
                at += beads.count() as u32;
                segments.extend(beads.segments().iter().cloned());
            }
            self.tiles.insert(block, (hash, RetainedInstances::from_segments(PREVIEW_SLOTS, segments).expect("whole tile instances"), runs.into()));
        }
        // Beads of layers no longer shown (or shown otherwise) go.
        self.layer_tiles.retain(|i, (id, _, _, _)| shown.binary_search_by_key(i, |t| t.layer).is_ok_and(|k| shown[k].hash == *id));
        shown
    }

    /// Layer `i` as it shows now (none: no content has it yet): which content shows it, its
    /// identity (the part, that content, its paths and its plate layer) and its steps' (the
    /// walls either side).
    fn tile_at(&self, part: usize, i: u32, plate_layer: &dyn Fn(f32) -> u32) -> Option<ShownTile> {
        let slot = self.shown(i)?;
        let ghost = !std::ptr::eq(slot, self);
        let mut identity = std::collections::hash_map::DefaultHasher::new();
        (part, slot.key).hash(&mut identity);
        let z = self.layer_z(i).unwrap_or(0.0);
        for paths in (0..slot.regions).filter_map(|r| slot.layers.get(&(i, r))).chain(slot.supports.get(&i)) {
            paths.identity(&mut identity);
        }
        let global = plate_layer(z);
        global.hash(&mut identity);
        let hash = identity.finish();
        let mut stack = std::collections::hash_map::DefaultHasher::new();
        for n in [i.checked_sub(1), i.checked_add(1)] {
            for paths in n.into_iter().flat_map(|n| self.wall_paths(n)) {
                paths.identity(&mut stack);
            }
            0u8.hash(&mut stack);
        }
        let stack = stack.finish();
        let revision = (0..slot.regions).filter_map(|r| slot.by.get(&(i, r))).map(|b| b.revision).max().unwrap_or(slot.revision);
        Some(ShownTile { part, layer: i, global, hash, stack, z, ghost, revision })
    }

    /// A settled slice's beads of this part (by plate layer, in the part's frame, `beads`) as the
    /// tiles of its layers this content shows, in place of their plan's: one set of beads for
    /// the slice shown, the headset's view while a part is held and the next edit's unchanged
    /// layers (their identity stays, so no tile is built for them). A layer goes on with its
    /// plan's beads where the slice's plate layer of that number is at another height
    /// (`layer_z`, the slice's layers) or where two of the part's layers share it. How many
    /// layers took the slice's beads. `beads`: per part and plate layer, its segments and runs.
    fn adopt(&mut self, part: usize, plate_layer: &dyn Fn(f32) -> u32, beads: &BTreeMap<(usize, u32), (Vec<InstanceSegment>, Arc<[PreviewBlock]>)>, layer_z: &BTreeMap<u32, f32>) -> usize {
        let tiles: Vec<ShownTile> = (0..self.shown_total()).filter_map(|i| self.tile_at(part, i, plate_layer)).filter(|t| !t.ghost).collect();
        let mut per_layer: BTreeMap<u32, usize> = BTreeMap::new();
        for t in &tiles {
            *per_layer.entry(t.global).or_default() += 1;
        }
        let um = |z: f32| (z * 1000.0).round() as i64;
        let (mut adopted, mut elsewhere) = (0, Vec::new());
        for t in tiles {
            let Some((segments, runs)) = beads.get(&(part, t.global)) else { continue };
            if per_layer[&t.global] > 1 || layer_z.get(&t.global).is_none_or(|&z| um(z) != um(t.z)) {
                elsewhere.push(t.layer);
                continue;
            }
            let instances = RetainedInstances::from_segments(PREVIEW_SLOTS, segments.clone()).expect("whole layer instances");
            self.layer_tiles.insert(t.layer, (t.hash, t.stack, instances, runs.clone()));
            // Its block is made again of the layer beads it holds.
            self.tiles.remove(&(t.layer / TILE_BLOCK));
            adopted += 1;
        }
        if !elsewhere.is_empty() {
            fab::diag!("fab live tiles: part {part}: {} layers keep their plans' beads, the slice numbers them otherwise (first {})", elsewhere.len(), elsewhere[0]);
        }
        adopted
    }

    /// The beads of one shown layer, in the part's frame, numbered with the plate's layer, and
    /// their runs.
    fn tile_beads(&self, machine: &fab_plate::machine::Machine, tile: &ShownTile, lines: &mut BTreeMap<u32, crate::print::WallLines>) -> (RetainedInstances, Arc<[PreviewBlock]>) {
        let slot = self.shown(tile.layer).expect("shown layer");
        let records = (0..slot.regions).filter_map(|region| slot.layers.get(&(tile.layer, region)))
            .chain(slot.supports.get(&tile.layer)).map(|paths| crate::print::StreamRecords {
                moves: paths.records(),
                shift: [0.0, 0.0],
                object: tile.part as u16,
            }).collect();
        let (mut beads, counts) = crate::print::layer_beads(machine, records);
        for bead in beads.chunks_mut(PREVIEW_SLOTS) {
            fab::print::bead::set_layer(bead, tile.global as f32);
        }
        self.stack_tile(&mut beads, tile.layer, lines);
        let runs = PreviewBlock::of_layer(beads.chunks_exact(PREVIEW_SLOTS), counts);
        (RetainedInstances::new(PREVIEW_SLOTS, beads.into()).expect("whole layer instances"), runs.into())
    }

    /// The toolpaths of shown layer `i` that print its walls (its regions', no supports).
    fn wall_paths(&self, i: u32) -> impl Iterator<Item = &Arc<LivePaths>> {
        self.shown(i).into_iter().flat_map(move |slot| (0..slot.regions).filter_map(move |r| slot.layers.get(&(i, r))))
    }

    /// One shown layer's wall beads take their steps to the walls of the shown layers either
    /// side, as they are now: a layer not shown yet has none, and the step comes when it is.
    /// `lines` holds the walls of the layers this pass gridded: the tiles come up the stack, so
    /// a layer's are gridded once for the tiles below and above it and go past them.
    fn stack_tile(&self, beads: &mut [f32], layer: u32, lines: &mut BTreeMap<u32, crate::print::WallLines>) {
        lines.retain(|&n, _| n + 1 >= layer);
        let (below, above) = (layer.checked_sub(1), layer.checked_add(1));
        for n in [below, above].into_iter().flatten() {
            lines.entry(n).or_insert_with(|| {
                let records: Vec<MoveRecord> = self.wall_paths(n).flat_map(|p| p.records()).collect();
                crate::print::WallLines::of_moves(records.iter())
            });
        }
        let side = |n: Option<u32>| n.and_then(|n| lines.get(&n));
        crate::print::stack_walls(beads.chunks_exact_mut(PREVIEW_SLOTS), side(below), side(above));
    }
}

/// The pass and engine revision that planned a slot layer.
#[derive(Clone, Copy, Debug)]
struct PlannedBy {
    revision: u64,
    pass: &'static str,
}

/// A layer of one content planned twice with different geometry: both plans, as they came.
#[derive(Clone)]
pub(crate) struct Replan {
    pub part: usize,
    pub layer: u32,
    pub region: u32,
    pub key: u64,
    pub before: (u64, &'static str, Arc<LivePaths>),
    pub after: (u64, &'static str, Arc<LivePaths>),
}

/// The last few replans with different geometry (`makepad inspect <fab> eval
/// in=makepad_fab::live_slice 'replans()'` summarises them, `REPLANS` has their records).
pub(crate) static REPLANS: Leaf<std::collections::VecDeque<Replan>> = Leaf::new(std::collections::VecDeque::new());
const REPLANS_KEPT: usize = 8;

/// The geometry of a layer's moves: where material goes, in which role and bead.
fn same_geometry(a: &[MoveRecord], b: &[MoveRecord]) -> bool {
    let laid = |r: &&MoveRecord| r.kind == MoveKind::Extrude;
    a.iter().filter(laid).map(|r| (r.role, r.p0, r.p1, r.width, r.height)).eq(b.iter().filter(laid).map(|r| (r.role, r.p0, r.p1, r.width, r.height)))
}

/// A layer's extrusions per role and their XY bounds (one log field).
fn plan_summary(records: &[MoveRecord]) -> String {
    let mut roles: BTreeMap<&'static str, usize> = BTreeMap::new();
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for r in records.iter().filter(|r| r.kind == MoveKind::Extrude) {
        *roles.entry(r.role.name()).or_default() += 1;
        for p in [r.p0, r.p1] {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
    }
    let roles: Vec<String> = roles.iter().map(|(n, c)| format!("{n} {c}")).collect();
    format!("{} [{:.2} {:.2} .. {:.2} {:.2}]", roles.join(", "), lo[0], lo[1], hi[0], hi[1])
}

/// Every plan of one content's layer is the same geometry, whichever pass or revision made it:
/// a layer that already has one (this slot's, or a ghost's of the same content) and gets a
/// different one is logged with both, marked in the flight recording and kept in [`REPLANS`].
fn check_replan(slot: &Slot, part: usize, layer: u32, region: u32, paths: &Arc<LivePaths>, by: PlannedBy) {
    let at = (layer, region);
    let before = [Some(slot), slot.good.as_deref()].into_iter().flatten().chain(&slot.newer)
        .filter(|s| s.key == slot.key)
        .find_map(|s| Some((s.layers.get(&at)?.clone(), s.by.get(&at).copied()?)));
    let Some((old, was)) = before else { return };
    // The same paths make the same records: only other paths need theirs compared.
    if old.same_paths(paths) {
        return;
    }
    let (old_records, records) = (old.records(), paths.records());
    if same_geometry(&old_records, &records) {
        return;
    }
    let text = format!("layer {layer} of part {part} replanned at revision {} with different geometry ({} r{} -> {} r{})", by.revision, was.pass, was.revision, by.pass, by.revision);
    log!("fab live: {text}: before {} | after {}", plan_summary(&old_records), plan_summary(&records));
    makepad_error_log::flight::mark_ab("fab.replan", &text, part as u64, layer as u64);
    let mut kept = REPLANS.lock();
    if kept.len() == REPLANS_KEPT {
        kept.pop_front();
    }
    kept.push_back(Replan { part, layer, region, key: slot.key, before: (was.revision, was.pass, old), after: (by.revision, by.pass, paths.clone()) });
}

/// The kept replans, one line each.
#[allow(dead_code)] // called by `makepad inspect .. eval`
pub(crate) fn replans() -> Vec<String> {
    let kept: Vec<Replan> = REPLANS.lock().iter().cloned().collect();
    kept.iter().map(|r| format!("part {} layer {} region {} key {:x}: {} r{} {} | {} r{} {}", r.part, r.layer, r.region, r.key,
        r.before.1, r.before.0, plan_summary(&r.before.2.records()), r.after.1, r.after.0, plan_summary(&r.after.2.records()))).collect()
}

/// Layers per tile block: a block is one draw (and one GPU buffer) of the live preview.
const TILE_BLOCK: u32 = 8;

struct ShownTile {
    part: usize,
    /// The part's own layer index, and the plate's layer number (by print z).
    layer: u32,
    global: u32,
    hash: u64,
    /// The identity of the layers either side, whose walls' steps the layer's beads take.
    stack: u64,
    z: f32,
    /// An older content's beads, until this content draws the layer.
    ghost: bool,
    /// The newest revision that planned the layer (its slot's, for a layer with no plan of its own).
    revision: u64,
}

/// The live state: what the engine's events built, as the views get it. Only its owner works on
/// it ([`LiveOwner`]), with no lock held.
#[derive(Default)]
struct LiveState {
    slots: Vec<Slot>,
    /// (content key, offset) per slot, newest revision.
    placement: Vec<(u64, Pt)>,
    /// The object per slot, the same revision.
    objects: Arc<[String]>,
    revision: u64,
    /// Every slot's contours as last joined (by reference, see [`refresh_contours`]).
    contours: Option<Contours>,
    /// What `contours` shows: (content key or 0, offset) per slot.
    contours_of: Vec<(u64, Pt)>,
    report: Option<(Arc<fab_printability::Report>, RetainedInstances)>,
    checking: (u32, u32),
    preview: Option<Arc<PrintPreview>>,
    /// Layer identities in the last publication.
    shown: BTreeMap<(usize, u32), u64>,
    layers: (u32, u32),
    complete: bool,
    /// What the Sliced view's trees were made of: per slot, which trees and its place.
    trees_of: Vec<(u64, Pt)>,
    /// What the events applied since the last publication ask it to show ([`publish_applied`]).
    unpublished: Unpublished,
    /// The Print editor's newest settled slice whose preview it has: (engine revision, slice
    /// generation). Its printability streams in after it as `Issues` of that revision.
    settled: Option<(u64, u64)>,
    /// The Print editor's settled slice whose preview is still being made: (engine revision, slice
    /// generation, the newest of its printability that came meanwhile). The Print editor takes a
    /// slice's checks only once it has its preview, so they go after it ([`Msg::Sliced`]).
    settling: Option<(u64, u64, Option<(Arc<fab_printability::Report>, u32, u32)>)>,
    /// Insert findings for the settled revision, added to each fresh streamed report once.
    insert_issues: Option<(u64, Vec<fab_printability::Issue>)>,
    /// The Print editor's slice in flight: its generation, printer and
    /// filament colours ([`Msg::PrintJob`]), until it is answered.
    print_job: Option<(u64, fab_plate::machine::Machine, fab::print::ToolColours)>,
    /// What the estimate's preview was last told of the plate ([`Hub::plate`]).
    plate: Option<Arc<PlateShot>>,
    /// The publications' tiles, logged per two-second window ([`publish_tiles`]).
    tile_stats: BeadWindow,
    /// The contour joins, logged per two-second window ([`refresh_contours`]).
    bead_stats: BeadWindow,
}

/// What applied events ask the next publication to show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Unpublished {
    /// The tiles, and with them the joined contours (any event that may have changed the shown
    /// layers, and every contours event).
    tiles: bool,
    /// Any event: the trees ([`post_trees`] posts them when they changed).
    trees: bool,
}

/// What the live state's owner is asked to do ([`LiveOwner`]), handled in the order it was asked.
enum Msg {
    /// One of the engine's events for the live state (a part's cut, regions, layers, supports or
    /// trees, the plate's contours): applied, and shown by the next publication that is due.
    Part(LiveEvent),
    /// The slice's checks of `revision` so far.
    Issues { revision: u64, report: Arc<fab_printability::Report>, done: u32, total: u32 },
    /// The plate's toolpaths of `revision` are whole: where each part is.
    Toolpaths { revision: u64, parts: Vec<(u64, Pt)> },
    /// The slice of `revision` failed.
    Failed { revision: u64, error: String },
    /// The Print editor asked for the slice `gen` on `machine` with these filament colours: the live
    /// tiles stream to it until it is answered.
    PrintJob { gen: u64, machine: fab_plate::machine::Machine, colours: fab::print::ToolColours },
    /// The Print editor's slice settled ([`settle`]).
    Settled { revision: u64, job: PrintJob, result: Result<Arc<makepad_fab_slice::live::Settled>, String>, seconds: f64 },
    /// Its preview is made ([`Msg::Settled`]), and its beads for the live tiles.
    Sliced { revision: u64, gen: u64, sliced: Result<crate::print::Sliced, String>, beads: Option<SliceBeads>, insert_issues: Vec<fab_printability::Issue>, seconds: f64 },
    /// The beads of the estimate's preview of `revision`, for the live tiles.
    Adopt { revision: u64, beads: SliceBeads },
    /// A view started: what the state holds is published.
    StartView,
    /// The preview goes, unless a view or a Print editor slice wants it.
    Release,
    /// A view took the newest publication: what is held goes out.
    Took,
    /// A test's panic in the owner.
    #[cfg(test)]
    Panic,
}

impl Msg {
    /// The owner handles it as soon as it is free. The others (part events, and a view's take)
    /// wait for a publication to be due: they go out together in it.
    fn now(&self) -> bool {
        !matches!(self, Msg::Part(_) | Msg::Took)
    }
}

/// The live state's one owner. The state is parked in the inbox while nobody works on it: whoever
/// takes it out is the owner (an engine worker that posted a message, or a pool job a UI post
/// started), works on it with no lock held, and parks it again. Messages are handled strictly in
/// the order they were posted. A shown slice publishes at the pace its views take the publications
/// ([`LiveSlice::latest`]): the part events that come meanwhile wait in the inbox and go out
/// together in the next. Before it, each part event took the live state's lock and published the
/// Sliced view's tiles (about 2 ms each, 4700 an edit of a figure), and 13 planners slept on that
/// lock: 90 s of their time an edit, the lock held 9 of the edit's 10 s. Then it was a lock that
/// anyone could take to read the state, and a reader that waited on it while holding another was
/// how the UI hung (#3610, #3620): nothing takes the state now but its owner.
struct LiveOwner {
    inbox: Mutex<Inbox>,
    /// A view took the newest publication, or none waits for one: the next may go.
    taken: AtomicBool,
    /// Events waiting or applied and not published yet: the view that takes the newest
    /// publication asks for the next.
    held: AtomicBool,
}

struct Inbox {
    msgs: Vec<Msg>,
    /// The live state while no owner works on it.
    state: Option<Box<LiveState>>,
    /// An owner job is on the pool and has not begun ([`LiveOwner::post`]).
    submitted: bool,
}

/// What an owner does: the app's handlers, or a test's.
struct Work<'a> {
    handle: &'a (dyn Fn(&mut LiveState, Msg) + Sync),
    publish: &'a (dyn Fn(&mut LiveState) + Sync),
    /// The state was lost to a panic (why): its slice fails, so the next sends every part again.
    lost: &'a (dyn Fn(String) + Sync),
}

/// The app's owner work.
static WORK: Work<'static> = Work { handle: &handle, publish: &publish_applied, lost: &state_lost };

impl LiveOwner {
    fn new() -> Self {
        LiveOwner {
            inbox: Mutex::new(Inbox { msgs: Vec::new(), state: Some(Box::default()), submitted: false }),
            taken: AtomicBool::new(true),
            held: AtomicBool::new(false),
        }
    }

    /// `msg` posted. When it asks for the owner now or a publication is due (`paced`: only once a
    /// view took the newest), and the state is parked, this thread takes it and is the owner until
    /// nothing more is due; otherwise it returns at once. For the engine's workers.
    fn post_run(&self, msg: Msg, paced: bool, work: &Work) {
        holds_no_lock("posts to the live state's owner");
        let claimed = {
            let _depth = shot_depth::enter();
            let mut inbox = self.inbox.lock().unwrap();
            let due = self.due(&msg, paced);
            inbox.msgs.push(msg);
            match inbox.state.take() {
                Some(state) if due => Some((state, std::mem::take(&mut inbox.msgs))),
                state => {
                    inbox.state = state;
                    None
                }
            }
        };
        if let Some((state, msgs)) = claimed {
            self.run(state, msgs, paced, work);
        }
    }

    /// `msg` posted, from a thread that never works on the state (the UI): when it asks for the
    /// owner now or a publication is due and nobody owns the state, an owner job goes on the pool.
    fn post(&'static self, msg: Msg) {
        let submit = {
            let _depth = shot_depth::enter();
            let mut inbox = self.inbox.lock().unwrap();
            let due = self.due(&msg, live_views());
            inbox.msgs.push(msg);
            let submit = due && inbox.state.is_some() && !inbox.submitted;
            inbox.submitted |= submit;
            submit
        };
        if submit {
            let submitted = Submitted(Some(self));
            run_slice_work(Class::Visible, "fab live owner", move || {
                if let Some((state, msgs)) = submitted.begin() {
                    self.run(state, msgs, live_views(), &WORK);
                }
            });
        }
    }

    /// Whether `msg` has the owner run: it asks for it now, or a publication is due. A message
    /// that waits holds a publication for the view's next take.
    fn due(&self, msg: &Msg, paced: bool) -> bool {
        if msg.now() || !paced || self.taken.load(Ordering::Acquire) {
            return true;
        }
        #[cfg(test)]
        gates::reach("producer holds");
        // Hold, then look again ([`LiveOwner::took`] takes, then looks): a take that came after
        // the look above found nothing held and asked for nothing, so this message is due itself.
        self.held.store(true, Ordering::SeqCst);
        self.taken.load(Ordering::SeqCst)
    }

    /// The owner's loop: `msgs` handled in order, then what they applied published when a
    /// publication is due; again while more came that are due. It ends with the state parked and
    /// what waits for a publication held for the next.
    fn run(&self, mut state: Box<LiveState>, mut msgs: Vec<Msg>, paced: bool, work: &Work) {
        holds_no_lock("owns the live state");
        loop {
            for msg in msgs.drain(..) {
                guarded(&mut state, work, |l| (work.handle)(l, msg));
            }
            if state.unpublished != Unpublished::default() {
                if !paced || self.taken.load(Ordering::Acquire) {
                    self.held.store(false, Ordering::Release);
                    guarded(&mut state, work, work.publish);
                } else {
                    #[cfg(test)]
                    gates::reach("owner holds");
                    self.held.store(true, Ordering::SeqCst);
                }
            }
            let _depth = shot_depth::enter();
            let mut inbox = self.inbox.lock().unwrap();
            let due = !paced || self.taken.load(Ordering::SeqCst);
            // A view that took the newest publication while this owner was holding what it
            // applied found nothing held and asked for nothing: what is held is due now.
            let unpublished = state.unpublished != Unpublished::default();
            if inbox.msgs.iter().any(Msg::now) || (due && (unpublished || !inbox.msgs.is_empty())) {
                msgs = std::mem::take(&mut inbox.msgs);
                continue;
            }
            if !inbox.msgs.is_empty() {
                #[cfg(test)]
                gates::reach("owner parks");
                // Hold, then look again, as [`LiveOwner::due`] does: a take since the look above
                // asked for nothing, so what came meanwhile is due now.
                self.held.store(true, Ordering::SeqCst);
                if self.taken.load(Ordering::SeqCst) {
                    msgs = std::mem::take(&mut inbox.msgs);
                    continue;
                }
            }
            inbox.state = Some(state);
            return;
        }
    }

    /// A view took the newest publication: true when one is held for it (its caller posts
    /// [`Msg::Took`]).
    fn took(&self) -> bool {
        !self.taken.swap(true, Ordering::SeqCst) && self.held.load(Ordering::SeqCst)
    }
}

/// `f` on the state. A panic in it loses the state: a fresh one takes its place and its slice
/// fails ([`Work::lost`]), so the engine's next sends every part again.
fn guarded(state: &mut Box<LiveState>, work: &Work, f: impl FnOnce(&mut LiveState)) {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(state)));
    if let Err(p) = r {
        let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "a panic".into());
        log!("fab live: the live state was lost to a panic ({why}): its slice fails, and the next sends every part again");
        *state = Box::default();
        (work.lost)(why);
    }
}

/// The thread that posts to the live state's owner (and may become it) or owns it holds no lock: the
/// owner's work takes the app's leaf locks, and a lock held around it would order those after it.
/// Under the JIT, which counts each thread's held locks, this checks that none is: a test fails,
/// a run says so once.
fn holds_no_lock(what: &str) {
    #[cfg(relax)]
    {
        let (held, at) = std::relax::held_lock();
        if held == 0 {
            return;
        }
        let at = at.map_or(String::new(), |l| format!(", the newest taken at {}:{}", l.file(), l.line()));
        #[cfg(test)]
        panic!("a thread {what} holding {held} lock(s){at}");
        #[cfg(not(test))]
        {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                log!("fab live: a thread {what} holding {held} lock(s){at}");
            }
        }
    }
    #[cfg(not(relax))]
    let _ = what;
}

/// An owner job submitted and not begun: it lets the next be submitted when it begins, or when
/// the pool drops it unrun.
struct Submitted(Option<&'static LiveOwner>);

impl Submitted {
    /// The job begins: the state and the messages, unless an owner has them.
    fn begin(mut self) -> Option<(Box<LiveState>, Vec<Msg>)> {
        let owner = self.0.take()?;
        let _depth = shot_depth::enter();
        let mut inbox = owner.inbox.lock().unwrap();
        inbox.submitted = false;
        let state = inbox.state.take()?;
        Some((state, std::mem::take(&mut inbox.msgs)))
    }
}

impl Drop for Submitted {
    fn drop(&mut self) {
        if let Some(owner) = self.0 {
            let _depth = shot_depth::enter();
            owner.inbox.lock().unwrap().submitted = false;
        }
    }
}

/// The state was lost to a panic in its owner: the engine fails its newest revision as it does
/// for a panic of its own, and its next slice sends every part again.
fn state_lost(why: String) {
    hub().engine.fail(format!("the live view's state was lost: {why}"));
}

/// A queued event applied: [`apply`], and what it asks the next publication to show.
fn apply_queued(l: &mut LiveState, e: LiveEvent) {
    let contours = matches!(e, LiveEvent::Contours { .. });
    let shown = apply(l, e);
    l.unpublished.tiles |= shown || contours;
    l.unpublished.trees = true;
}

/// What the applied events ask for, published: the tiles, in one publication with the joined
/// contours, and the trees. Contours never go out ahead of their tiles: the toolpaths' events
/// complete the slice, and a view that took its contours alone would show it whole with only
/// the layers it had.
fn publish_applied(l: &mut LiveState) {
    #[cfg(test)]
    gates::reach("publication");
    let t = std::time::Instant::now();
    let u = std::mem::take(&mut l.unpublished);
    if u.tiles {
        publish_tiles(l);
    }
    post_trees(l);
    if u != Unpublished::default() {
        SINK[3].fetch_add(1, Ordering::Relaxed);
        SINK[2].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// `msg` to the live state's owner from an engine worker, which is the owner when it is free and
/// the message is due ([`LiveOwner::post_run`]).
fn post_live(msg: Msg) {
    let part = matches!(msg, Msg::Part(_));
    let t = std::time::Instant::now();
    hub().owner.post_run(msg, live_views(), &WORK);
    if part {
        SINK[0].fetch_add(1, Ordering::Relaxed);
        SINK[1].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// A view took the newest publication ([`LiveSlice::latest`]): one held for it goes out.
fn took_publication() {
    let owner = &hub().owner;
    if owner.took() {
        owner.post(Msg::Took);
    }
}

/// What the estimate's preview reads of the plate ([`records_taker`]): the owner shares it
/// whenever the revision, the parts' places or their objects change.
struct PlateShot {
    revision: u64,
    /// Where each part's frame sits on the plate (mm).
    offsets: Arc<[[f32; 2]]>,
    objects: Arc<[String]>,
}

/// The evaluated plate behind a live input, with its insert indices (no mesh copies).
/// Replacing it forgets the old plate; an already settling worker keeps its own reference.
struct InsertPlate {
    id: u64,
    evaluated: Arc<Evaluated>,
    inserts: Vec<usize>,
}

/// The plate as the state has it, shared when it changed ([`PlateShot`]).
fn share_plate(l: &mut LiveState) {
    let offsets = offsets(l);
    let same = l.plate.as_ref().is_some_and(|p| p.revision == l.revision && p.offsets == offsets && Arc::ptr_eq(&p.objects, &l.objects));
    if same {
        return;
    }
    let plate = Arc::new(PlateShot { revision: l.revision, offsets, objects: l.objects.clone() });
    l.plate = Some(plate.clone());
    drop(hub().plate.set(plate));
}

/// Where each part sits on the plate (mm): a slice's preview holds its parts' beads in their own
/// frames at these, as the live tiles do.
fn offsets(l: &LiveState) -> Arc<[[f32; 2]]> {
    l.placement.iter().map(|(_, d)| [d.x_mm() as f32, d.y_mm() as f32]).collect()
}

/// What the views set, as a whole ([`Hub::view`]): the UI stores a new one, the live state's owner
/// and the estimate preview read the newest.
#[derive(Default)]
struct ViewSettings {
    layer_height: f64,
    machine: Option<fab_plate::machine::Machine>,
    colours: fab::print::ToolColours,
    /// A test plate's input: its pieces say whose each of the slice's moves are.
    tests: Option<makepad_fab_slice::live::MakeInput>,
    /// The heat-set inserts the job melts in after the print ([`PrintJob::melts`]).
    melts: Vec<(fab::print::PreviewMelt, usize)>,
}

/// A value threads share whole: [`Shot::set`] puts a new one in, [`Shot::get`] hands out the
/// newest. Its lock is held for one pointer move and never leaves these methods, so nothing is
/// ever taken while it is held and nobody waits on work behind it.
pub(crate) struct Shot<T>(Mutex<Option<Arc<T>>>);

impl<T> Shot<T> {
    pub(crate) const fn new() -> Self {
        Shot(Mutex::new(None))
    }

    /// `value` is the newest; the one it replaces comes back, for the caller to let go of.
    pub(crate) fn set(&self, value: Arc<T>) -> Option<Arc<T>> {
        let _depth = shot_depth::enter();
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(value)
    }

    /// Empty the shot; its value comes back, for the caller to let go of.
    pub(crate) fn take(&self) -> Option<Arc<T>> {
        let _depth = shot_depth::enter();
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    /// The newest value.
    pub(crate) fn get(&self) -> Option<Arc<T>> {
        let _depth = shot_depth::enter();
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The newest value for a view's frame, unless the lock is held this instant.
    pub(crate) fn try_get(&self) -> Option<Arc<T>> {
        let _depth = shot_depth::enter();
        match self.0.try_lock() {
            Ok(value) => value.clone(),
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().clone(),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }
}

/// A lock of the live slice held for a few field updates, a push or a take, never for work, and
/// never taken while another of its locks (a [`Leaf`], a [`Shot`] or the owner's inbox) is held:
/// in tests, taking one inside another fails ([`shot_depth`]).
pub(crate) struct Leaf<T>(Mutex<T>);

impl<T> Leaf<T> {
    pub(crate) const fn new(value: T) -> Self {
        Leaf(Mutex::new(value))
    }

    pub(crate) fn lock(&self) -> LeafGuard<'_, T> {
        let depth = shot_depth::enter();
        LeafGuard { guard: self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner), _depth: depth }
    }
}

impl<T: Default> Default for Leaf<T> {
    fn default() -> Self {
        Leaf::new(T::default())
    }
}

/// A held [`Leaf`]: let go of before its depth (fields drop in order).
pub(crate) struct LeafGuard<'a, T> {
    guard: std::sync::MutexGuard<'a, T>,
    _depth: shot_depth::Depth,
}

impl<'a, T> LeafGuard<'a, T> {
    /// Sleeps on `cv` with the lock let go, for at most `timeout`; held again after.
    fn wait_timeout(self, cv: &Condvar, timeout: std::time::Duration) -> Self {
        let LeafGuard { guard, _depth } = self;
        let guard = cv.wait_timeout(guard, timeout).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        LeafGuard { guard, _depth }
    }
}

impl<T> std::ops::Deref for LeafGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> std::ops::DerefMut for LeafGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

/// Test check: none of the live slice's locks (a [`Leaf`], a [`Shot`], the live state's inbox
/// [`LiveOwner`]) is taken inside another: each is held for a pointer move or a few field updates.
mod shot_depth {
    #[cfg(test)]
    thread_local! {
        static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    pub(super) struct Depth(());

    pub(super) fn enter() -> Depth {
        #[cfg(test)]
        DEPTH.with(|d| {
            assert_eq!(d.get(), 0, "one of the live slice's locks is taken while another is held");
            d.set(d.get() + 1);
        });
        Depth(())
    }

    impl Drop for Depth {
        fn drop(&mut self) {
            #[cfg(test)]
            DEPTH.with(|d| d.set(d.get() - 1));
        }
    }
}

struct Hub {
    main_version: Arc<EngineVersion>,
    check_version: Arc<EngineVersion>,
    engine: LiveEngine,
    checks: LiveEngine,
    /// The live state's owner: every event and call that changes the live state is a message to
    /// it ([`LiveOwner`]).
    owner: LiveOwner,
    /// What the views set: the UI stores a whole new one, readers take the newest.
    view: Shot<ViewSettings>,
    /// The plate as the live state has it, for the estimate's preview ([`PlateShot`]).
    plate: Shot<PlateShot>,
    /// Inserts excluded from the slicer's input, keyed by that input's plate id.
    insert_plate: Shot<InsertPlate>,
    /// Live views exist (a headset, the desktop's Slice render mode): build their results.
    on: std::sync::atomic::AtomicU32,
    /// The plate's toolpaths are waited for where no view shows them ([`ToolpathsWanted`]).
    waits: std::sync::atomic::AtomicU32,
    /// Print editor slices asked and not answered yet ([`settle`]), for [`streaming`].
    print_jobs: std::sync::atomic::AtomicU32,
    /// Model workers waiting for the committed plate's live slice ([`AiSlices`]).
    ai_waits: std::sync::atomic::AtomicU32,
    /// No part is held by the hands.
    released: std::sync::atomic::AtomicBool,
    /// The newest publication, set by the live state's owner; views take it with `try_get`.
    latest: Shot<LiveResult>,
    jobs: Leaf<HashMap<u64, PrintJob>>,
    /// Check jobs settled but waiting for their sliced report (it streams
    /// after the settle): (revision, check id, the report so far).
    pending_checks: Leaf<Vec<(u64, u64, Arc<fab_printability::Report>)>>,
    /// The newest complete merged plan, its revision, when it was first made (Unix seconds: a
    /// later revision that reuses it whole keeps the time) and the input it was made from
    /// (plate and settings ids; none when a newer input superseded it as it came).
    toolpaths: Shot<Sliced>,
    /// What those waits hear besides the toolpaths; its lock also orders their checks with the
    /// toolpaths' publication ([`Hub::slice_ready`]).
    ai: Leaf<AiWaits>,
    slice_ready: Condvar,
    /// The Print editor's settings, for live inputs.
    setup: Leaf<Option<(u64, CheckSetup)>>,
}

static HUB: OnceLock<Hub> = OnceLock::new();
static POOL: OnceLock<TaskPool> = OnceLock::new();
/// A slice's jobs submitted and not ended yet: none means no slice's work runs or waits.
static SLICE_JOBS: AtomicUsize = AtomicUsize::new(0);

/// One of a slice's jobs, counted from its submission until it ends or is dropped unrun.
struct SliceJob(());

impl SliceJob {
    fn begin() -> SliceJob {
        SLICE_JOBS.fetch_add(1, Ordering::AcqRel);
        SliceJob(())
    }
}

impl Drop for SliceJob {
    fn drop(&mut self) {
        SLICE_JOBS.fetch_sub(1, Ordering::AcqRel);
        trim_when_quiet();
    }
}

/// `work` as a slice's job at `class`, counted until it ends ([`quiet`]).
fn run_slice_work(class: Class, name: &'static str, work: impl FnOnce() + Send + 'static) {
    let job = SliceJob::begin();
    run_while_open(POOL.get().expect("slice runtime initialized"), class, name, move || {
        let _job = job;
        work();
    });
}

/// Slicer layer workers inherit the engine job's class.
struct PoolFanOut;

impl makepad_fab_toolpath::par::FanOut for PoolFanOut {
    fn run(&self, len: usize, f: &(dyn Fn(usize) + Sync)) {
        POOL.get().expect("slice runtime initialized").fan_out(len, |i| {
            let _ = checkpoint();
            f(i);
        });
    }
    /// Each helper is a job of the caller's class, in the caller's scope: it holds a worker and
    /// a permit only while it runs. The lead works on its own worker and waits for the helpers
    /// without its permit.
    fn crew(&self, lead: &(dyn Fn(&dyn Crew) + Sync), helper: &(dyn Fn(&dyn Crew) + Sync)) {
        POOL.get().expect("slice runtime initialized").scope(|scope| lead(&PoolCrew { scope, helper }));
    }
}

struct PoolCrew<'s, 'e> {
    scope: &'s TaskScope<'s, 'e>,
    helper: &'s (dyn Fn(&dyn Crew) + Sync),
}

impl Crew for PoolCrew<'_, '_> {
    fn recruit(&self) {
        let (scope, helper) = (self.scope, self.helper);
        scope.spawn(move || {
            let _ = checkpoint();
            helper(&PoolCrew { scope, helper });
        });
    }
    fn wait(&self, f: &mut dyn FnMut()) {
        without_permit(f)
    }
    fn leave(&self) -> bool {
        worker_wanted()
    }
}

/// The process's memory budget (0, no stop, until [`init`] arms it).
static MEMORY_BUDGET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Evaluating a model stops at the process's memory budget, with the reason.
pub fn model_memory_guard() -> fab_model::eval::MemoryGuard {
    Arc::new(|| {
        let budget = MEMORY_BUDGET.load(Ordering::Relaxed);
        let used = process_footprint_bytes()?;
        (budget > 0 && used > budget).then(|| format!("building this model reached the {:.0} GB memory limit and stopped: simplify it or lower its resolution", budget as f64 / (1u64 << 30) as f64))
    })
}

/// Tests: the slice runtime as the app starts it, once per process, on a pool no test closes (a
/// test runtime's Cx closes its own pool when it quits, and [`POOL`] is the first one set), with
/// no memory stop ([`start`]).
#[cfg(test)]
pub(crate) fn init_for_tests() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| start(&Cx::new(Box::new(|_, _| {}))));
}

/// Start the engines on the runtime's task pool (once, at startup), and arm the process's memory
/// stops at its budget ([`arm_memory_stops`]).
pub fn init(cx: &Cx) {
    start(cx);
    arm_memory_stops(cx.memory_budget() as u64);
}

/// The engines on the runtime's task pool, without the process's memory stops. A test process
/// starts them so: there the footprint the stops read is every test's that runs at once, and a
/// bare Cx's budget is the platform's 1.5 GB placeholder, not the process envelope its startup
/// reads. `init_for_tests` armed the stops at that, and a plate picture's build stopped "at the
/// 2 GB memory limit" while 150 sibling tests held 8 GB (11-18).
pub(crate) fn start(cx: &Cx) {
    fab::print::set_drawn_hook(drawn);
    let pool = cx.task_pool();
    makepad_fab_toolpath::par::set_threads(pool.worker_count());
    // The pool first: the fan-out is global, so a slice already running on another thread can
    // use it as soon as it is set. One pool for the process, the first Cx's: another Cx's init
    // keeps it.
    let pool = POOL.get_or_init(|| pool).clone();
    makepad_fab_toolpath::par::set_fan_out(Arc::new(PoolFanOut));
    set_resume(&hub().engine, hub().main_version.clone(), pool.clone(), true);
    set_resume(&hub().checks, hub().check_version.clone(), pool, false);
}

/// A model's build and a slice stop at the process's memory budget, whatever the model or plate,
/// with the reason.
fn arm_memory_stops(budget: u64) {
    MEMORY_BUDGET.store(budget, Ordering::Relaxed);
    let guard: makepad_fab_slice::live::MemoryGuard = Arc::new(move || {
        let used = process_footprint_bytes()?;
        (used > budget).then(|| format!("slicing this plate reached the {:.0} GB memory limit and stopped: make the parts smaller or simpler", budget as f64 / 1e9))
    });
    hub().engine.set_memory_guard(guard.clone());
    hub().checks.set_memory_guard(guard);
}

/// A heavy job ended since the last trim: freed pages wait to go back to the system.
static TRIM_PENDING: AtomicBool = AtomicBool::new(false);
/// A trim is queued and has not started.
static TRIM_QUEUED: AtomicBool = AtomicBool::new(false);
/// Runs of pictures painting ([`Painting`]).
static PICTURES: AtomicUsize = AtomicUsize::new(0);

/// A heavy job ended: a replan once every part's plan is complete, a settle (cancelled ones too),
/// a run of pictures. What it freed goes back to the system off the UI thread once no slice's work
/// and no run of pictures goes on, so a burst of them is trimmed once, at its end.
pub(crate) fn after_heavy_job() {
    TRIM_PENDING.store(true, Ordering::Release);
    trim_when_quiet();
}

/// No slice's work runs or waits, and no run of pictures goes on.
fn quiet() -> bool {
    SLICE_JOBS.load(Ordering::Acquire) == 0 && PICTURES.load(Ordering::Acquire) == 0
}

/// Queues the one trim when one is pending and all is quiet. It trims if all is still quiet when it
/// starts; else the end of what started meanwhile asks again.
fn trim_when_quiet() {
    if !TRIM_PENDING.load(Ordering::Acquire) || !quiet() || TRIM_QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(pool) = POOL.get() else {
        TRIM_QUEUED.store(false, Ordering::Release);
        log!("fab: cannot return freed memory: slice pool is not initialized");
        return;
    };
    let trim = || {
        TRIM_QUEUED.store(false, Ordering::Release);
        if quiet() && TRIM_PENDING.swap(false, Ordering::AcqRel) {
            makepad_fab_slicer::clip::release_scratch();
            release_free_memory();
        }
    };
    match pool.submit_named(Class::Background, "fab-trim", trim) {
        Ok(handle) => handle.detach(),
        Err(error) => {
            TRIM_QUEUED.store(false, Ordering::Release);
            log!("fab: cannot return freed memory: {error}");
        }
    }
}

/// Pictures paint, one after another, until this drops: its end is a heavy job's.
pub(crate) struct Painting(());

impl Painting {
    pub(crate) fn begin() -> Painting {
        PICTURES.fetch_add(1, Ordering::AcqRel);
        Painting(())
    }
}

impl Drop for Painting {
    fn drop(&mut self) {
        PICTURES.fetch_sub(1, Ordering::AcqRel);
        after_heavy_job();
    }
}

/// One pool Version per engine; its checkpoints travel with the input snapshot.
#[derive(Default)]
pub(crate) struct EngineVersion {
    tickets: Leaf<Vec<(makepad_fab_slice::live::Checkpoint, Ticket)>>,
    version: Version,
    current: Leaf<Option<Ticket>>,
    changed: Leaf<Option<std::time::Instant>>,
}

impl EngineVersion {
    pub(crate) fn ticket(&self, checkpoint: &makepad_fab_slice::live::Checkpoint) -> Ticket {
        self.tickets.lock().iter().find(|(c, _)| Arc::ptr_eq(c, checkpoint)).expect("input ticket retained by checkpoint").1.clone()
    }
    pub(crate) fn next(self: &Arc<Self>) -> makepad_fab_slice::live::Next {
        let this = self.clone();
        Arc::new(move || {
            let ticket = this.version.next();
            *this.current.lock() = Some(ticket.clone());
            let check = ticket.clone();
            let checkpoint: makepad_fab_slice::live::Checkpoint = Arc::new(move || check.is_stale() || checkpoint().is_err());
            let mut tickets = this.tickets.lock();
            tickets.retain(|(check, _)| Arc::strong_count(check) > 1);
            tickets.push((checkpoint.clone(), ticket));
            checkpoint
        })
    }

    fn bump(&self) {
        self.version.bump();
        self.changed.lock().get_or_insert_with(std::time::Instant::now);
    }

    fn stale(&self) -> bool {
        self.current.lock().as_ref().is_some_and(Ticket::is_stale)
    }
}

/// A shown slice's viewed layers (and the start of each revision) are Interactive, the rest of
/// it Visible; checks and unseen slices are Background, and so is every slice while another
/// document is on its way to the bed ([`loading`]): the person waits on that one, and the slice
/// is of the document it replaces.
pub(crate) fn class_of(main: bool, urgency: Urgency) -> Class {
    if main && streaming() && LOADING.load(Ordering::Acquire) == 0 { shown_class(urgency) } else { Class::Background }
}

/// The call of the load the person waits on (0: none).
static LOADING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Load `call` puts another document on the bed in place of the one there (queued now, it
/// takes over from one still on its way): until it is in ([`load_over`]), what slices is of the
/// document it replaces.
pub fn loading(call: u64) {
    LOADING.store(call, Ordering::Release);
}

/// Call `call` came back (the app took its answer, after the document it loaded is on the bed,
/// or as its failure or cancel): when it is the load the person waits on, slices are what the
/// person looks at again. An older load's answer leaves the newer one waited on.
pub fn load_over(call: u64) {
    let _ = LOADING.compare_exchange(call, 0, Ordering::AcqRel, Ordering::Acquire);
}

/// The class of a shown slice's work (a live view or a Print editor slice in flight).
pub(crate) fn shown_class(urgency: Urgency) -> Class {
    match urgency {
        Urgency::Rest => Class::Visible,
        Urgency::Viewed | Urgency::Focus => Class::Interactive,
    }
}

fn spawn(main: bool, version: Arc<EngineVersion>) -> Spawn {
    Arc::new(move |urgency, job: Box<dyn FnOnce() + Send>| {
        let class = class_of(main, urgency);
        let version = version.clone();
        run_slice_work(class, "fab slice", move || {
            job();
            let changed = version.changed.lock().take();
            if let Some(t) = changed {
                on_event(!main, LiveEvent::Stopped { ms: t.elapsed().as_secs_f64() * 1e3 });
            }
        });
    })
}

/// `work` on `pool`, dropped once the pool closed (the app ends): nobody wants its answer then.
fn run_while_open(pool: &TaskPool, class: Class, name: &'static str, work: impl FnOnce() + Send + 'static) {
    if let Ok(handle) = pool.submit_named(class, name, work) {
        handle.detach();
    }
}

/// A view lets go of a live result ([`LiveSlice::latest`]). One holding the last reference to its
/// tiles preview, whose beads the settled slice's replaced ([`adopt`]), frees it on the
/// slicing pool: hundreds of MB, which took a headset frame 13 to 37 ms on the UI thread. Any other
/// result only lets go of what newer ones share, here.
pub fn let_go(result: Arc<LiveResult>) {
    if POOL.get().is_some() && Arc::strong_count(&result) == 1 && result.preview.as_ref().is_some_and(|p| Arc::strong_count(p) == 1) {
        run_slice_work(Class::Visible, "fab live tiles freed", move || drop(result));
    }
}

/// Work nobody waits for (weighing other nozzles for a plate's colours), on the slicing pool
/// below every slice. Nothing runs when the pool is not up (tests run such work themselves).
pub fn run_background(name: &'static str, work: impl FnOnce() + Send + 'static) {
    if POOL.get().is_some() {
        run_slice_work(Class::Background, name, work);
    }
}

/// Fab's slice cache ([`SliceCache`]), opened when the app starts ([`open_slice_cache`]).
static SLICE_CACHE: OnceLock<SliceCache> = OnceLock::new();

/// Opens the slice cache under `root` (once, as the app starts), removing what the processes
/// that ended left in it. Without one a settled slice keeps its G-code in memory.
pub fn open_slice_cache(root: &std::path::Path) {
    match SliceCache::open(root) {
        Ok(cache) => {
            let _ = SLICE_CACHE.set(cache);
        }
        Err(e) => log!("fab slice cache: {e}: settled slices keep their G-code in memory"),
    }
}

/// A shown settled slice's G-code goes to the slice cache, on a worker below every slice: once
/// its hash and the print safety check have read it, only a package reads it again. A slice
/// that goes before its turn needs no file.
fn spill_gcode(settled: &Arc<makepad_fab_slice::live::Settled>) {
    if SLICE_CACHE.get().is_none() {
        return;
    }
    let settled = Arc::downgrade(settled);
    run_background("fab slice G-code to disk", move || {
        let (Some(cache), Some(settled)) = (SLICE_CACHE.get(), settled.upgrade()) else { return };
        match settled.gcode.spill(cache) {
            // What it held goes back to the system once all is quiet.
            Ok(()) => after_heavy_job(),
            Err(e) => log!("fab slice cache: {e}: the slice keeps its G-code in memory"),
        }
    });
}

/// Work the person waits for besides a slice (a printer package for a send or an export), on
/// the slicing pool in a shown slice's class.
pub fn run_shown(name: &'static str, work: impl FnOnce() + Send + 'static) {
    run_while_open(POOL.get().expect("slice runtime initialized"), Class::Visible, name, work);
}

type Job = Arc<Leaf<Option<Box<dyn FnOnce() + Send>>>>;
struct PendingJob { pool: TaskPool, class: Class, ticket: Ticket, job: Job }
/// Continuations the pool refused, resubmitted by [`SliceHost::event`].
static JOBS: Leaf<VecDeque<PendingJob>> = Leaf::new(VecDeque::new());

fn submit(job: PendingJob, wake: bool) {
    let pending = job.job.clone();
    let counted = SliceJob::begin();
    match job.pool.submit_at(job.class, "sdf plan continuation", job.ticket.clone(), move || {
        let _counted = counted;
        // Taken out first: the work runs with the cell let go (it calls the sink, and a pool
        // checkpoint yields only a thread that holds no lock).
        let job = pending.lock().take();
        if let Some(job) = job { job(); }
    }) {
        Ok(handle) => handle.detach(),
        Err(e) => {
            log!("sdf plan continuation queued: {:?}", e);
            JOBS.lock().push_back(job);
            if wake { SignalToUI::set_ui_signal(); }
        }
    }
}

/// Each run's polls go to the pool with its input's ticket, so a newer input skips them; an
/// edited part's viewed layer continues even once a newer input came. A poll the pool refuses
/// waits in [`JOBS`] for the next signal.
pub(crate) fn set_resume(engine: &LiveEngine, version: Arc<EngineVersion>, pool: TaskPool, main: bool) {
    engine.set_resume(Arc::new(move |checkpoint: makepad_fab_slice::live::Checkpoint| {
        let ticket = version.ticket(&checkpoint);
        let pool = pool.clone();
        #[cfg(test)]
        let version = version.clone();
        Arc::new(move |urgency: Urgency, job| {
            let ticket = if urgency == Urgency::Viewed { Ticket::none() } else { ticket.clone() };
            let job = PendingJob { pool: pool.clone(), class: class_of(main, urgency), ticket, job: Arc::new(Leaf::new(Some(job))) };
            #[cfg(test)]
            let Some(job) = (if HUB.get().is_some_and(|h| Arc::ptr_eq(&version, &h.main_version)) { gates::pace(job) } else { Some(job) }) else { return };
            submit(job, true);
        }) as Spawn
    }));
}

/// The live slicer's side of the app's events: it resubmits the continuations the pool refused,
/// and follows the live patches the app takes in.
#[derive(Default)]
pub struct SliceHost {
    /// The live patches taken in when last asked ([`Cx::live_patches`]).
    patches: u64,
}

impl SliceHost {
    /// One call site in App::handle_event. True when a live patch just taken in changed the
    /// slicing code: the shown slice is made again by it ([`code_patched`]).
    pub fn event(&mut self, cx: &Cx, event: &Event) -> bool {
        if matches!(event, Event::Draw(_) | Event::NextFrame(_) | Event::Signal) {
            // Pool completions wake Signal. A failed retry stays queued until that wake, rather
            // than spinning or asking for paint.
            let jobs = std::mem::take(&mut *JOBS.lock());
            for job in jobs { submit(job, false); }
        }
        let patches = cx.live_patches();
        if patches == self.patches {
            return false;
        }
        self.patches = patches;
        code_patched()
    }
}

/// A live patch landed. True when it changed code the shown slice comes from: that slice runs its
/// input again and makes anew only what that code makes (the support code: the supports alone),
/// and a slice settled before it is the old code's. The checks' engine answers each check once,
/// by the code loaded when it runs.
pub fn code_patched() -> bool {
    let Some(h) = HUB.get() else { return false };
    let again = h.engine.code_patched();
    if again {
        log!("fab live: a live patch changed the slicing code ({:?}): the slice runs again by it", makepad_fab_slice::live::loaded_code());
    }
    again
}

fn hub() -> &'static Hub {
    HUB.get_or_init(|| {
        let sink: Sink = Arc::new(|e| on_event(false, e));
        let check_sink: Sink = Arc::new(|e| on_event(true, e));
        // The engines run on worker threads and never block the UI: the main one at the
        // priority of whoever waits for it, the checks' in the background.
        let main_version = Arc::new(EngineVersion::default());
        let check_version = Arc::new(EngineVersion::default());
        let engine = LiveEngine::new(spawn(true, main_version.clone()), sink, main_version.next());
        let checks = LiveEngine::new(spawn(false, check_version.clone()), check_sink, check_version.next());
        // Estimates share the pool, but only a slice driver reports cancel latency.
        engine.set_background(Arc::new(|_, job| {
            run_slice_work(Class::Background, "fab estimate", job);
        }));
        // The estimate's records build its preview on the estimate's own thread.
        engine.set_records(Arc::new(records_taker));
        Hub {
            main_version, check_version,
            engine,
            checks,
            owner: LiveOwner::new(),
            view: Shot::new(),
            plate: Shot::new(),
            insert_plate: Shot::new(),
            on: std::sync::atomic::AtomicU32::new(0),
            waits: std::sync::atomic::AtomicU32::new(0),
            print_jobs: std::sync::atomic::AtomicU32::new(0),
            ai_waits: std::sync::atomic::AtomicU32::new(0),
            released: std::sync::atomic::AtomicBool::new(true),
            latest: Shot::new(),
            jobs: Leaf::new(HashMap::new()),
            pending_checks: Leaf::new(Vec::new()),
            toolpaths: Shot::new(),
            ai: Leaf::new(AiWaits::default()),
            slice_ready: Condvar::new(),
            setup: Leaf::new(None),
        }
    })
}

fn hash64(bytes: &[u8]) -> u64 {
    // FNV-1a: identities only, never security.
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The app shuts down: both engines finish their focus chunk and stop, taking no new work.
pub fn stop() {
    if let Some(h) = HUB.get() {
        h.engine.set_enabled(false);
        h.checks.set_enabled(false);
    }
}

/// A shape changed (an edit, a parameter's live value, an undo...): the slices of the old shape
/// stop at their next chunk, their cores go to the shape's update, and slicing waits for the new
/// shape ([`shape_published`], or the new plate's input).
pub fn shape_changed() {
    if let Some(h) = HUB.get() {
        h.main_version.bump();
        h.check_version.bump();
    }
}

/// The new shape is published (its plate reached the views): slicing resumes on it. A new input
/// resumed it already; this resumes it for an unchanged or failed plate.
pub fn shape_published() {
    if let Some(h) = HUB.get() {
        if h.main_version.stale() { h.engine.release(); }
        if h.check_version.stale() { h.checks.release(); }
    }
}

/// The shown slice's engine revisions: (its newest input's, the one its slice was served for).
pub fn revisions() -> Option<(u64, u64)> {
    HUB.get().map(|h| h.engine.revisions())
}

/// Tests: blocks until the shown slice's engine runs no driver, so its [`revisions`] rest. The
/// engine answers a settle before it marks the revision served. A wait on the engine's own change
/// notification, not on the clock.
#[cfg(test)]
pub(crate) fn wait_idle() {
    if let Some(h) = HUB.get() {
        h.engine.wait_idle();
    }
}

/// The whole live slice's print times once edits rest: the time model without G-code text,
/// in the background, answered as `PrintEvent::Estimated` (a preview that plays). A shape
/// change stops it.
pub fn estimate() {
    if let Some(h) = HUB.get() {
        h.engine.estimate();
    }
}

/// Whether the whole live slice's print time is kept: a step back to a slice made whole before,
/// which [`estimate`] answers at once.
pub fn estimate_kept() -> bool {
    HUB.get().is_some_and(|h| h.engine.estimate_kept())
}

/// Stop the slice in progress and forget its input: the engine idles at zero CPU until the
/// next slice asks.
pub fn cancel() {
    let h = hub();
    h.engine.cancel();
    drop(h.insert_plate.take());
    h.owner.post(Msg::Release);
}

/// Release the live preview when no view needs it. Slots keep their bead blocks for the
/// next edit, so untouched parts never rebuild them.
fn release_preview(l: &mut LiveState) {
    if live_views() || l.print_job.is_some() {
        return;
    }
    l.preview = None;
}

/// The Print editor's settings changed: live inputs slice with them from now on.
pub fn set_print_setup(setup: CheckSetup) {
    let id = setup.id();
    *hub().setup.lock() = Some((id, setup));
}

/// An input for `plate` with the Print editor's settings (Fab defaults until it has some).
pub fn input_for(plate_id: u64, setup: &CheckSetup, plate: Arc<Plate>, machine: fab_plate::machine::Machine, frames: Option<&[fab_model::eval::PartFrame]>, fields: Option<&[Option<fab_model::eval::PartField>]>) -> LiveInput {
    let resolve = setup.clone();
    let (p, m) = (plate.clone(), machine.clone());
    // A part that is one SDF solid slices from its field (its mesh is for display); its paint
    // is on the part (by position).
    let frames = frames.map(|f| {
        Arc::new(f.iter().enumerate().map(|(i, f)| {
            let field = fields.and_then(|fs| fs.get(i)).and_then(Option::as_ref).and_then(slicer_field);
            Frame { local: f.local.clone(), offset: f.offset, field }
        }).collect())
    });
    // Non-planar tops plan with the installed head, else the placeholder: they slice and
    // preview either way, and the print check refuses them until a measured head is installed.
    let np_head = Some(Arc::new(crate::head::boxes(&crate::head::for_slicing_from(setup.head_envelope()))));
    LiveInput { plate_id, settings_id: setup.id_for(&plate), setup: Arc::new(move |kept| resolve.job_setup_of(&p, &m, kept)), plate, overlaps: None, paint: Arc::new(Vec::new()), frames, machine, np_head, pieces: None }
}

/// `input` with `ev`'s overlap issues ([`Evaluated::overlaps`]), bound to `ev`'s own
/// plate id: an input built for an edit of it carries another id and checks its own.
pub fn with_overlaps_of(input: LiveInput, ev: &Evaluated) -> LiveInput {
    input.with_overlaps(ev.overlaps.clone(), plate_id(ev))
}

/// A model part's field as the slicer's, in the part's frame (its mesh before the plate
/// offset): its field as a distance and the map to the part (a uniform scale goes into the
/// shape, as a stretch already has), and the solid's box in that frame (what the layout placed
/// it by). Both are the layout's own, so a part that only moves keeps its content key.
fn slicer_field(pf: &fab_model::eval::PartField) -> Option<PartField> {
    let (shape, _, _, to_part) = pf.distance();
    PartField::placed(shape.clone(), *to_part).map(|f| f.with_bounds(pf.bounds.map(|b| (b.min, b.max))))
}

/// The plate id of an evaluated model plate: its sources, and what each part and paint colour
/// prints with (mapped onto the same sources without a rebuild).
pub fn plate_id(ev: &Evaluated) -> u64 {
    let tools: Vec<u32> = ev.plate.parts.iter().flat_map(|p| {
        let paint = p.paint.iter().flat_map(|sp| sp.colors.iter().map(|c| c.filament.map_or(0, |f| f + 1)));
        [p.filament, p.nozzle.map_or(0, |n| n as u32 + 1)].into_iter().chain(paint)
    }).collect();
    let tools = format!("{tools:?}");
    hash64(&ev.content) ^ hash64(&(ev.plate.parts.len() as u64).to_le_bytes()) ^ hash64(tools.as_bytes()).rotate_left(1)
}

/// A distance-field part's field at a dragged value: part `part` of the plate is sliced from
/// it in place of its committed field.
#[derive(Clone)]
pub struct FieldSwap {
    pub part: usize,
    pub sdf: fab::api::PartSdf,
}

/// The plate id of `ev` with `swaps` in place: the committed plate's when there are none.
pub fn edited_plate_id(ev: &Evaluated, swaps: &[FieldSwap]) -> u64 {
    swaps.iter().fold(plate_id(ev), |h, s| (h ^ hash64(&s.sdf.key) ^ s.part as u64).wrapping_mul(0x100_0000_01b3))
}

/// `ev`'s part fields with `swaps` in place: a dragged shape at its committed part's place,
/// over the box the model's evaluation finds for it there (the same search), so a live field
/// slices as its commit will and the commit's slice is the live one's (on the engine's thread).
pub fn edited_fields(ev: &Evaluated, swaps: &[FieldSwap]) -> Vec<Option<fab_model::eval::PartField>> {
    let mut fields = ev.fields.clone();
    for s in swaps {
        if let Some(Some(f)) = fields.get_mut(s.part) {
            f.shape = s.sdf.shape.clone();
            f.key = s.sdf.key;
            f.bounds = fab_model::eval::field_extent(&f.shape, f.key, &f.to_part);
        }
    }
    fields
}

pub(super) fn send_live_plate(ev: &Arc<Evaluated>, setup: CheckSetup) -> Result<(), &'static str> {
    if let Some(why) = setup.plate_waits(ev) { return Err(why); }
    let (id, settings, parts) = (plate_id(ev), setup.id_for(&ev.plate), ev.plate.parts.len());
    let inserts = ev.plate.excluded.iter().enumerate().filter_map(|(i, p)| p.insert.as_ref().map(|_| i)).collect();
    drop(hub().insert_plate.set(Arc::new(InsertPlate { id, evaluated: ev.clone(), inserts })));
    let ev = ev.clone();
    hub().engine.set_input_with(id, settings, parts, Arc::new(move || {
        with_overlaps_of(input_for(id, &setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields)), &ev)
    }));
    Ok(())
}

/// A live edit or settle's input: its identity, part count, and how to build it (on the
/// engine's thread).
pub struct SliceInput {
    pub plate_id: u64,
    pub settings_id: u64,
    pub parts: usize,
    pub make: makepad_fab_slice::live::MakeInput,
}

/// Another view may have sent the same plate; a different input or a grab supersedes it.
pub fn input_revision(input: &SliceInput) -> Option<u64> {
    hub().engine.input_revision(input.plate_id, input.settings_id)
}

/// What the live view reads a job's slices with.
fn view_job(job: &PrintJob) {
    let view = ViewSettings { layer_height: job.settings.layer_height, machine: Some(job.machine.clone()), colours: job.palettes(), tests: job.tests.clone(), melts: job.melts.clone() };
    drop(hub().view.set(Arc::new(view)));
}

/// The view settings now (none stored yet: no machine, no colours).
fn view() -> Arc<ViewSettings> {
    hub().view.get().unwrap_or_default()
}

/// A slice made earlier stands again: `input` is the engine's newest with these toolpaths of it,
/// and nothing slices. Its revision.
pub fn hold_input(input: &SliceInput, job: &PrintJob, mut toolpaths: Sliced) -> u64 {
    view_job(job);
    let h = hub();
    let revision = h.engine.hold_input(input.plate_id, input.settings_id, input.parts, input.make.clone());
    toolpaths.revision = revision;
    drop(h.toolpaths.set(Arc::new(toolpaths)));
    fab::diag!("fab live input: revision={revision} plate={} brought back", input.plate_id);
    revision
}

/// Send an edit without requesting G-code. Keep its input until Print, Export or Slice asks to settle.
pub fn set_input(input: &SliceInput, job: &PrintJob, edited: std::time::Instant) -> u64 {
    view_job(job);
    let h = hub();
    h.released.store(true, Ordering::Relaxed);
    // Include the model's work in both the viewed-layer and full-reslice clocks.
    {
        let mut ledger = LEDGER.lock();
        let edited = ledger.edit_of(input.plate_id).unwrap_or(edited);
        ledger.newest_edit = Some(edited);
    }
    fab::diag!("fab live edit: plate {}", input.plate_id);
    h.engine.stop_settle();
    let revision = h.engine.set_input_with(input.plate_id, input.settings_id, input.parts, input.make.clone());
    LEDGER.lock().sent(revision, input.plate_id);
    fab::diag!("fab live input: revision={revision} plate={}", input.plate_id);
    revision
}

/// The Print editor's Slice: the exact slice of `input`, answered as `PrintEvent::Sliced`
/// (or `Checked` for a check job).
pub fn settle(job: PrintJob, input: SliceInput) {
    let h = hub();
    let tag = if let Some(id) = job.check { id } else { job.gen };
    let engine = if job.check.is_some() { &h.checks } else { &h.engine };
    // Check tags and slice generations live in separate engines.
    let key = if job.check.is_some() { tag | 1 << 63 } else { tag };
    let print = job.check.is_none();
    if print {
        drop(SLICED.take());
        h.owner.post(Msg::PrintJob { gen: job.gen, machine: job.machine.clone(), colours: job.palettes() });
    }
    let new = h.jobs.lock().insert(key, job).is_none();
    if print && new {
        h.print_jobs.fetch_add(1, Ordering::Relaxed);
    }
    engine.settle_with(tag, input.plate_id, input.settings_id, input.parts, input.make);
}

#[derive(Clone)]
struct EditTiming {
    asked: std::time::Instant,
    model_ms: f64,
}
static DRAG_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn drag_live() -> bool { DRAG_LIVE.load(Ordering::Relaxed) }

pub fn set_drag_live(on: bool) {
    let was = DRAG_LIVE.swap(on, Ordering::Relaxed);
    if on && !was { LEDGER.lock().models.clear(); }
}

pub fn model_built(plate: u64, asked: std::time::Instant, model_ms: f64) {
    LEDGER.lock().model_built(plate, asked, model_ms);
}

struct ViewedTiming {
    revision: u64,
    part: usize,
    layer: u32,
    edit: EditTiming,
    field_ms: f64,
    slice_ms: f64,
    plan_ms: f64,
    published: std::time::Instant,
    preview: Option<u64>,
    /// The tile that showed it first: a later preview, or the settled slice, that shows the same
    /// tile there shows it too.
    tile: Option<u64>,
}

struct DrawnPreview {
    edited: Option<std::time::Instant>,
    tiles: Vec<ShownTile>,
    focus: Vec<(u64, usize, u32)>,
    /// The revision it shows; none for the Print editor's slice.
    revision: Option<u64>,
    /// That revision's slice is whole in it.
    whole: bool,
}

/// A tile a frame drew first.
#[derive(Clone)]
pub struct DrawnTile {
    pub part: usize,
    pub layer: u32,
    /// The newest revision that planned its layer.
    pub revision: u64,
    /// When, after the edit (ms).
    pub ms: f64,
}

/// What frames drew of one revision's previews: the one log line a run writes, and what the slice
/// tool tells of it on demand ([`drawn_runs`]).
#[derive(Clone, Default)]
pub struct DrawnRun {
    /// The frames that first drew one of its previews.
    pub frames: usize,
    /// An older content's tiles it drew, until this content draws those layers.
    pub ghosts: usize,
    /// How many of its own tiles were on screen before its whole slice was in.
    pub before_whole: usize,
    pub tiles: Vec<DrawnTile>,
    /// How many tiles its last line told.
    told: usize,
}

impl DrawnRun {
    /// Its line, once it has drawn a tile its last line did not tell.
    fn line(&mut self, revision: u64) -> Option<String> {
        let tiles = self.tiles.len() + self.ghosts;
        if tiles == self.told {
            return None;
        }
        self.told = tiles;
        let parts: std::collections::BTreeSet<usize> = self.tiles.iter().map(|t| t.part).collect();
        let at = |tile: Option<&DrawnTile>| tile.map_or(0.0, |t| t.ms);
        Some(format!("fab live drawn: revision={revision} {} new tiles in parts {parts:?}, {} ghost, {} frames, {} before the whole slice, {:.0}..{:.0} ms after the edit", self.tiles.len(), self.ghosts, self.frames, self.before_whole, at(self.tiles.first()), at(self.tiles.last())))
    }
}

/// The revisions whose runs are kept, newest last.
const DRAWN_RUNS: usize = 64;

/// The viewed-layer ledger: the edit each revision answers, the viewed layers the engine planned,
/// the previews that hold them and the frame that first draws each. Its lines are the latency of
/// an edit to its viewed layer on screen, and one for each revision, of what frames drew of it, once
/// its whole slice or a later revision's is in ([`DrawnRun`]). A viewed layer is
/// drawn by the first frame that shows its tile: a live preview of its revision, a later one that
/// kept the tile, or the Print editor's slice while the live view shows it.
struct Ledger {
    /// When the newest live input was sent, for the timeline of tiles actually drawn.
    newest_edit: Option<std::time::Instant>,
    /// Each plate's model, by plate id: when it was asked for and how long it took.
    models: BTreeMap<u64, EditTiming>,
    /// The edit each revision answers.
    inputs: BTreeMap<u64, EditTiming>,
    viewed: Vec<ViewedTiming>,
    previews: BTreeMap<u64, DrawnPreview>,
    runs: BTreeMap<u64, DrawnRun>,
    /// The newest revision a frame drew whole.
    whole: u64,
}

static LEDGER: Leaf<Ledger> = Leaf::new(Ledger::new());

impl Ledger {
    const fn new() -> Self {
        Ledger { newest_edit: None, models: BTreeMap::new(), inputs: BTreeMap::new(), viewed: Vec::new(), previews: BTreeMap::new(), runs: BTreeMap::new(), whole: 0 }
    }

    fn drawn_tiles(&self, revision: u64, from: usize) -> (Vec<DrawnTile>, usize) {
        let Some(tiles) = self.runs.get(&revision).and_then(|run| run.tiles.get(from..)) else {
            return (Vec::new(), 0);
        };
        let count = tiles.len().min(DRAWN_PAGE);
        (tiles[..count].to_vec(), tiles.len() - count)
    }

    fn model_built(&mut self, plate: u64, asked: std::time::Instant, model_ms: f64) {
        // The final model may finish after pointer release, and a step's input may go to the
        // engine after it: kept until the engine starts the revision that answers it.
        self.models.retain(|_, t| t.asked >= asked);
        self.models.insert(plate, EditTiming { asked, model_ms });
    }

    /// When the edit that built `plate`'s model asked for it.
    fn edit_of(&self, plate: u64) -> Option<std::time::Instant> {
        self.models.get(&plate).map(|t| t.asked)
    }

    /// `plate` went to the engine as `revision`: it answers the edit that built the plate's model.
    fn sent(&mut self, revision: u64, plate: u64) {
        if let Some(t) = self.models.get(&plate) {
            self.inputs.insert(revision, t.clone());
        }
    }

    /// The engine began `revision`, of `plate`: an older revision plans nothing more, and the
    /// model's timing is spent once this revision answers it (an input of the plate sent again
    /// without a new model answers no edit).
    fn started(&mut self, revision: u64, plate: u64) {
        self.inputs.retain(|r, _| *r >= revision);
        let asked = self.inputs.get(&revision).map(|t| t.asked);
        if let Some(asked) = asked.filter(|a| self.models.get(&plate).is_some_and(|m| m.asked == *a)) {
            self.models.remove(&plate);
            self.models.retain(|_, m| m.asked > asked);
        }
    }

    /// The engine planned `revision`'s viewed layer `layer` of `part` (kept when an edit times it:
    /// a plate sent with no edit, as the headset's view sends it, has no line).
    fn viewed(&mut self, revision: u64, part: usize, layer: u32, field_ms: f64, slice_ms: f64, plan_ms: f64) {
        if let Some(edit) = self.inputs.get(&revision).cloned() {
            self.viewed.push(ViewedTiming { revision, part, layer, edit, field_ms, slice_ms, plan_ms, published: std::time::Instant::now(), preview: None, tile: None });
        }
    }

    /// Live preview `id` of `revision` went to the views: the layers each part `has`, the tiles
    /// `shown` (part and layer to tile), the newest edit then and the tiles it `added`.
    fn published(&mut self, id: u64, revision: u64, has: impl Fn(usize, u32) -> bool, shown: &BTreeMap<(usize, u32), u64>, edited: Option<std::time::Instant>, added: Vec<ShownTile>) {
        let focus = self.viewed.iter_mut().filter_map(|v| {
            let at = shown.get(&(v.part, v.layer)).copied();
            // its revision's own layer, or a later revision's preview that kept its tile
            let kept = v.tile.is_some() && at == v.tile;
            if !kept && (v.revision != revision || !has(v.part, v.layer)) { return None; }
            v.preview.get_or_insert(id);
            v.tile = v.tile.or(at);
            Some((v.revision, v.part, v.layer))
        }).collect();
        self.previews.insert(id, DrawnPreview { edited, tiles: added, focus, revision: Some(revision), whole: false });
        while self.previews.len() > 64 {
            self.previews.pop_first();
        }
    }

    /// Live preview `id` holds its revision's whole slice.
    fn whole(&mut self, id: u64) {
        if let Some(p) = self.previews.get_mut(&id) {
            p.whole = true;
        }
    }

    /// The Print editor's slice went to the views as preview `id`, with the live tiles `shown`
    /// then.
    fn settled(&mut self, id: u64, shown: &BTreeMap<(usize, u32), u64>) {
        // The slice is of the content the live view shows: a viewed layer whose tile is on show
        // there is in it. Its frame draws no live tile.
        let focus = self.viewed.iter_mut().filter(|v| v.tile.is_some() && shown.get(&(v.part, v.layer)).copied() == v.tile).map(|v| {
            v.preview.get_or_insert(id);
            (v.revision, v.part, v.layer)
        }).collect();
        self.previews.insert(id, DrawnPreview { edited: None, tiles: Vec::new(), focus, revision: None, whole: false });
        while self.previews.len() > 64 {
            self.previews.pop_first();
        }
    }

    /// A frame drew preview `id` for the first time: the ledger's lines for it.
    fn drawn(&mut self, id: u64) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.previews.contains_key(&id) {
            return lines;
        }
        // Previews published since the last drawn one were never on screen: their new tiles
        // show first in this frame.
        let newer = self.previews.split_off(&(id + 1));
        let previews: Vec<DrawnPreview> = std::mem::replace(&mut self.previews, newer).into_values().collect();
        let (completed, pending): (Vec<_>, Vec<_>) = self.viewed.drain(..).partition(|v| v.preview.is_some_and(|p| p <= id));
        self.viewed = pending;
        for v in completed {
            if previews.last().is_some_and(|p| p.focus.contains(&(v.revision, v.part, v.layer))) {
                let total_ms = v.edit.asked.elapsed().as_secs_f64() * 1e3;
                let upload_draw_ms = v.published.elapsed().as_secs_f64() * 1e3;
                let wait_ms = (total_ms - v.edit.model_ms - v.field_ms - v.slice_ms - v.plan_ms - upload_draw_ms).max(0.0);
                lines.push(format!("fab: viewed layer revision={} part={} layer={} total_ms={total_ms:.1} model_ms={:.1} field_ms={:.1} slice_ms={:.1} plan_ms={:.1} upload_draw_ms={upload_draw_ms:.1} wait_ms={wait_ms:.1}",
                    v.revision, v.part, v.layer, v.edit.model_ms, v.field_ms, v.slice_ms, v.plan_ms));
            }
        }
        // The Print editor's slice follows every run: they are over.
        let Some(edited) = previews.last().and_then(|p| p.edited) else {
            lines.extend(self.runs.iter_mut().filter_map(|(r, run)| run.line(*r)));
            return lines;
        };
        let ms = edited.elapsed().as_secs_f64() * 1e3;
        self.whole = previews.iter().filter(|p| p.whole).filter_map(|p| p.revision).fold(self.whole, u64::max);
        let revisions: std::collections::BTreeSet<u64> = previews.iter().filter_map(|p| p.revision).collect();
        for r in revisions {
            self.runs.entry(r).or_default().frames += 1;
        }
        let mut seen = std::collections::BTreeSet::new();
        for p in &previews {
            let Some(revision) = p.revision else { continue };
            let run = self.runs.entry(revision).or_default();
            for tile in p.tiles.iter().filter(|t| seen.insert((t.part, t.layer))) {
                if tile.ghost {
                    run.ghosts += 1;
                    continue;
                }
                run.before_whole += usize::from(tile.revision == revision && self.whole < revision);
                run.tiles.push(DrawnTile { part: tile.part, layer: tile.layer, revision: tile.revision, ms });
            }
        }
        // A run is over once its whole slice or a later one's is on screen; what drops off the end
        // says what it drew all the same.
        lines.extend(self.runs.range_mut(..=self.whole).filter_map(|(r, run)| run.line(*r)));
        while self.runs.len() > DRAWN_RUNS {
            if let Some((r, mut run)) = self.runs.pop_first() {
                lines.extend(run.line(r));
            }
        }
        lines
    }
}

/// What frames drew of the last revisions, oldest first ([`DrawnRun`]).
pub fn drawn_runs() -> Vec<(u64, DrawnRun)> {
    LEDGER.lock().runs.iter().map(|(r, run)| (*r, run.clone())).collect()
}

/// How many tiles one reply of the slice tool tells: its reply is cut at 16 KiB.
pub const DRAWN_PAGE: usize = 256;

/// Revision `revision`'s tiles from the `from`th, a page of them, and how many are left after it.
pub fn drawn_tiles(revision: u64, from: usize) -> (Vec<DrawnTile>, usize) {
    LEDGER.lock().drawn_tiles(revision, from)
}

/// The newest Print slice answer the engine gave: (generation, result, seconds). The Print
/// editor's status is reconciled from it, so an answer is never lost on the way to the UI.
static SLICED: Shot<(u64, Result<Arc<crate::print::Sliced>, String>, f64, std::time::Instant)> = Shot::new();

/// The newest Print slice answer (see [`SLICED`]), once it is older than any action still on its
/// way to the UI.
pub fn latest_sliced() -> Option<(u64, Result<Arc<crate::print::Sliced>, String>, f64)> {
    let s = SLICED.get()?;
    let (gen, result, seconds, at) = &*s;
    (at.elapsed().as_secs_f64() > 0.5).then(|| (*gen, result.clone(), *seconds))
}

/// The first frame that draws a published preview, rather than its arrival at the sink.
fn drawn(id: u64) {
    let lines = LEDGER.lock().drawn(id);
    for line in lines {
        fab::diag!("{line}");
    }
}

/// The revision of the newest complete plate toolpaths, for consumers that judge the sliced
/// result ([`toolpaths_of`] has them).
pub fn latest_toolpaths_revision() -> Option<u64> {
    hub().toolpaths.get().map(|s| s.revision)
}

/// The complete toolpaths still belonging to the live input.
pub fn latest_toolpaths_key() -> Option<(u64, u64)> {
    let h = hub();
    let (key, revision) = h.toolpaths.get().and_then(|s| s.key.map(|key| (key, s.revision)))?;
    (h.engine.input_revision(key.0, key.1) == Some(revision)).then_some(key)
}

/// A plate's toolpaths as the hub keeps them.
#[derive(Clone)]
pub struct Sliced {
    pub revision: u64,
    pub at: i64,
    pub key: Option<(u64, u64)>,
    pub toolpaths: Arc<makepad_fab_slice::live::PlatePaths>,
}

/// The Print editor's settings (Fab defaults until it has some).
pub fn print_setup() -> CheckSetup {
    hub().setup.lock().as_ref().map(|(_, s)| s.clone()).unwrap_or_else(CheckSetup::fab_defaults)
}

/// The Print editor's settings by their id (none until it has some): a change is another input.
pub fn print_setup_id() -> Option<u64> {
    hub().setup.lock().as_ref().map(|(id, _)| *id)
}

/// What a live slice of `ev` at the Print editor's settings is made from: its plate id and
/// settings id (reads the settings' text: not every frame).
pub fn slice_key(ev: &Evaluated) -> (u64, u64) {
    (plate_id(ev), print_setup().id_for(&ev.plate))
}

/// The newest plan while it is the slice of the input `key` ([`slice_key`]).
pub fn toolpaths_of(key: (u64, u64)) -> Option<Sliced> {
    hub().toolpaths.get().filter(|s| s.key == Some(key)).map(|s| Sliced::clone(&s))
}

/// The AI session reads the same committed slice as the Slice view and Mechanics.
pub struct AiSlices {
    setup: CheckSetup,
}

impl AiSlices {
    pub fn new(setup: CheckSetup) -> AiSlices {
        AiSlices { setup }
    }
}

impl fab_ai::supports::SliceSource for AiSlices {
    fn input(&self, ev: &Evaluated) -> Result<(LiveInput, String), String> {
        if let Some(why) = self.setup.plate_waits(ev) { return Err(why.into()); }
        let input = with_overlaps_of(input_for(plate_id(ev), &self.setup, Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields)), ev);
        let name = format!("the app's print setup: {} / {}", self.setup.calibration_names().0, self.setup.process());
        Ok((input, name))
    }

    fn sliced(&self, input: &LiveInput, cancelled: Option<&dyn Fn() -> bool>) -> Result<Arc<makepad_fab_slice::live::PlatePaths>, String> {
        let key = (input.plate_id, input.settings_id);
        // The toolpaths, with what their supports tell (it follows them).
        let told = |s: &Sliced| s.toolpaths.plans().iter().all(|(plan, _)| plan.skeleton.told().is_some());
        if let Some(sliced) = toolpaths_of(key).filter(told) {
            return Ok(sliced.toolpaths);
        }
        let wait = AiWait::start();
        let h = hub();
        let cancelled = || cancelled.is_some_and(|cancelled| cancelled());
        // This waits on the model worker, and an edit queued there behind it holds the slice
        // (its shape changes): neither these toolpaths nor what their supports tell come before
        // the edit has run, so a hold ends the wait.
        let another = || "the app now slices another version of the plate (an edit or a drag came first): ask again".to_string();
        // Only the model worker waits, leaving its pool permit to the slice workers. Nothing it
        // runs moves on meanwhile, so the wait ends whenever these toolpaths cannot come: the main
        // loop slices nothing, slices another input, or holds for a shape change.
        // What the wait has seen (`AiWaits::ready`), read before it looks.
        let mut seen = h.ai.lock().ready;
        let sliced = without_permit(|| loop {
            if cancelled() {
                return Err("cancelled".to_string());
            }
            if h.main_version.stale() {
                return Err(another());
            }
            if let Some(sliced) = toolpaths_of(key) {
                return Ok(sliced);
            }
            let sliced_here = h.engine.input_revision(key.0, key.1).is_some();
            let ai = h.ai.lock();
            if let Some((_, error)) = ai.failure.as_ref().filter(|(failed, _)| *failed == key) {
                return Err(format!("the plate does not slice: {error}"));
            }
            if ai.answered >= wait.asked {
                if let Some(why) = &ai.refused {
                    return Err(format!("the plate is not sliced: {why}"));
                }
                if !sliced_here {
                    return Err(another());
                }
            }
            seen = if ai.ready == seen { ai.wait_timeout(&h.slice_ready, std::time::Duration::from_millis(100)).ready } else { ai.ready };
        })?;
        // What their supports tell: the live slice measures it once the toolpaths are out, and a
        // hold stops that measure. One it stopped is measured here (one measure at a time: this
        // waits for the slice's own to end), and stops at a hold too.
        let stop = || h.main_version.stale() || latest_toolpaths_key() != Some(key);
        for (plan, _) in sliced.toolpaths.plans() {
            if cancelled() {
                return Err("cancelled".to_string());
            }
            plan.skeleton.tell(makepad_fab_toolpath::par::Ctl { cancel: Some(&stop), ..Default::default() }).map_err(|_| another())?;
        }
        drop(wait);
        Ok(sliced.toolpaths)
    }

    fn made(&self, ev: &Evaluated) -> Option<Arc<makepad_fab_slice::live::PlatePaths>> {
        toolpaths_of((plate_id(ev), self.setup.id_for(&ev.plate))).map(|s| s.toolpaths)
    }
}

/// What the waits for the plate's toolpaths hear besides them.
#[derive(Default)]
struct AiWaits {
    /// A failed slice's key and why.
    failure: Option<((u64, u64), String)>,
    /// Waits started, and how many of them the main loop has seen: it slices (or refuses to)
    /// what each asked for by then.
    asked: u64,
    answered: u64,
    /// Why the main loop slices nothing now.
    refused: Option<String>,
    /// Counts what a wait may be waiting for: toolpaths kept, a failure, an answer. A wait reads it
    /// before it looks (with this lock let go) and sleeps only while it has not moved.
    ready: u64,
}

/// An AI wait asks the main loop to start and stop slicing just as Mechanics does.
struct AiWait {
    asked: u64,
}

impl AiWait {
    fn start() -> Self {
        let h = hub();
        h.ai_waits.fetch_add(1, Ordering::Relaxed);
        let asked = {
            let mut ai = h.ai.lock();
            ai.asked += 1;
            ai.asked
        };
        Cx::post_action(LiveAction::AiWait);
        AiWait { asked }
    }
}

/// The main loop has followed the AI waits so far: it slices the plate it holds, or says why not.
pub fn ai_answer(refused: Option<String>) {
    let h = hub();
    let mut ai = h.ai.lock();
    ai.answered = ai.asked;
    ai.refused = refused;
    ai.ready += 1;
    drop(ai);
    h.slice_ready.notify_all();
}

impl Drop for AiWait {
    fn drop(&mut self) {
        hub().ai_waits.fetch_sub(1, Ordering::Relaxed);
        Cx::post_action(LiveAction::AiWait);
    }
}

pub fn ai_waiting() -> bool {
    hub().ai_waits.load(Ordering::Relaxed) > 0
}

/// Focus: the layer height the viewer looks at slices first.
pub fn set_focus_z(z: Option<f64>) {
    hub().engine.set_focus_z(z);
}

/// Tests that drive the hub (its live state, view and engines are the process's) run one at a time.
#[cfg(test)]
pub(crate) static HUB_TESTS: Mutex<()> = Mutex::new(());

/// Test hook: places where a test stops a thread it marked, and lets it on.
#[cfg(test)]
#[path = "live_slice_gates_tests.rs"]
pub(crate) mod gates;

/// Test hook: every event the app's sink gets, with when it got it (and a streamed
/// preview, as the Print editor gets it).
#[cfg(test)]
pub(crate) static OBSERVE: Mutex<Option<std::sync::mpsc::Sender<(std::time::Instant, String, Option<Arc<PrintPreview>>, Option<Arc<LiveResult>>)>>> = Mutex::new(None);

/// Test counters: preview rebuilds and their summed time (ns).
#[cfg(test)]
pub(crate) static REBUILDS: [std::sync::atomic::AtomicU64; 2] = [std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0)];

fn on_event(check: bool, e: LiveEvent) {
    let h = hub();
    #[cfg(test)]
    if !check {
        let what = match &e {
            LiveEvent::Progress { progress, stage, .. } => format!("progress {progress} {stage}"),
            LiveEvent::Settled { result, seconds, .. } => format!("settled {} {seconds}", result.is_ok()),
            LiveEvent::PartLayers { layers, .. } => format!("layers {}", layers.len()),
            LiveEvent::PartCut { .. } => "cut".into(),
            LiveEvent::Failed { error, .. } => format!("failed {error}"),
            _ => String::new(),
        };
        if let Some(tx) = OBSERVE.lock().unwrap().as_ref() {
            let _ = tx.send((std::time::Instant::now(), what, None, None));
        }
    }
    match e {
        LiveEvent::Progress { tag, progress, stage } => {
            if !check {
                Cx::post_action(PrintEvent::Progress { gen: tag, progress: progress * 0.9, stage });
            }
        }
        LiveEvent::Running { revision, progress, stage } => {
            if !check {
                Cx::post_action(PrintEvent::Running { revision, progress, stage });
            }
        }
        LiveEvent::Settled { tag, revision, result, seconds } => {
            let key = if check { tag | 1 << 63 } else { tag };
            if check {
                // An older check whose report stream was cut short by this
                // one: answered with what it had.
                let cut_short = std::mem::take(&mut *h.pending_checks.lock());
                for (_, id, report) in cut_short {
                    Cx::post_action(PrintEvent::Checked { id, report, error: None });
                }
            }
            let job = h.jobs.lock().remove(&key);
            if job.as_ref().is_some_and(|j| j.check.is_none()) {
                h.print_jobs.fetch_sub(1, Ordering::Relaxed);
            }
            match job {
                None => drop(result),
                Some(job) => match job.check {
                    Some(id) => {
                        // A check's preview is not shown: its beads stay on the plate.
                        let sliced = result.map(|r| crate::print::finish_sliced(&job, &r, Arc::from([])));
                        observe_sliced(sliced.is_ok());
                        match sliced {
                            // The sliced report follows as `Issues`.
                            Ok(s) => h.pending_checks.lock().push((revision, id, s.preview.printability.clone())),
                            Err(e) => Cx::post_action(PrintEvent::Checked { id, report: job.fallback.as_ref().map(|f| f()).unwrap_or_default(), error: Some(e) }),
                        }
                    }
                    None => {
                        // The live state's owner answers the Print editor ([`settled`]). The answer
                        // to a settle an input call superseded comes on that call's thread (the
                        // UI's), which only posts.
                        let ok = result.is_ok();
                        let msg = Msg::Settled { revision, job, result, seconds };
                        if ok { post_live(msg) } else { h.owner.post(msg) }
                    }
                },
            }
            after_heavy_job();
        }
        LiveEvent::Estimated { revision, estimate, streamed } => {
            // The time model's run: its records made the preview as they came to their taker.
            if streamed {
                return;
            }
            // A kept print time: its records follow once the time model has run again.
            fab::diag!("fab live estimate: {:.0} s print time kept, its records follow", estimate.stats.total_time);
            let s = &estimate.stats;
            let totals = fab::print::EstimateTotals { seconds: s.total_time, prepare_seconds: s.prepare_time, grams: s.filament_g.iter().sum() };
            Cx::post_action(PrintEvent::Totals { revision, totals });
        }
        LiveEvent::Started { revision, plate_id } => {
            if !check {
                LEDGER.lock().started(revision, plate_id);
            }
        }
        LiveEvent::Viewed { revision, part, layer, field_ms, slice_ms, plan_ms } => {
            if !check {
                LEDGER.lock().viewed(revision, part, layer, field_ms, slice_ms, plan_ms);
            }
        }
        LiveEvent::Stopped { ms } => fab::diag!("fab live cancel: shape change to slice idle {ms:.1} ms ({})", if check { "checks" } else { "view" }),
        LiveEvent::Failed { revision, error } => {
            log!("fab: live slice: {error}");
            if check {
                let failed = {
                    let mut pending = h.pending_checks.lock();
                    pending.iter().position(|e| e.0 == revision).map(|k| pending.remove(k))
                };
                if let Some((_, id, report)) = failed {
                    Cx::post_action(PrintEvent::Checked { id, report, error: Some(error) });
                }
            } else {
                if let Some(key) = h.engine.key_of(revision) {
                    let mut ai = h.ai.lock();
                    ai.failure = Some((key, error.clone()));
                    ai.ready += 1;
                }
                h.slice_ready.notify_all();
                post_live(Msg::Failed { revision, error });
            }
        }
        LiveEvent::Issues { revision, report, done, total } if check => {
            if done == total {
                let checked = {
                    let mut pending = h.pending_checks.lock();
                    pending.iter().position(|e| e.0 == revision).map(|k| pending.remove(k))
                };
                if let Some((_, id, _)) = checked {
                    Cx::post_action(PrintEvent::Checked { id, report, error: None });
                }
            }
        }
        _ if check => {}
        LiveEvent::Contours { revision, parts, objects, age } => {
            stats("contours", age);
            post_live(Msg::Part(LiveEvent::Contours { revision, parts, objects, age }));
        }
        LiveEvent::Issues { revision, report, done, total } => post_live(Msg::Issues { revision, report, done, total }),
        LiveEvent::Toolpaths { revision, parts, age, toolpaths } => {
            // The replan is complete.
            after_heavy_job();
            let key = h.engine.key_of(revision);
            let at = h.toolpaths.get().filter(|s| Arc::ptr_eq(&s.toolpaths, &toolpaths)).map_or_else(makepad_civil_time::now_secs, |s| s.at);
            drop(h.toolpaths.set(Arc::new(Sliced { revision, at, key, toolpaths })));
            {
                // After the toolpaths are kept: a wait that looked before them sees `ready` move.
                let mut ai = h.ai.lock();
                if ai.failure.as_ref().is_some_and(|(failed, _)| Some(*failed) == key) {
                    ai.failure = None;
                }
                ai.ready += 1;
            }
            h.slice_ready.notify_all();
            Cx::post_action(LiveAction::Toolpaths { revision });
            // What each part cost since the last whole slice (an untouched part: nothing).
            static WORK: Leaf<Vec<(u64, u64, f64, u64)>> = Leaf::new(Vec::new());
            let kept = h.engine.part_kept();
            let now: Vec<(u64, u64, f64, u64)> = h.engine.part_work().into_iter().zip(h.engine.part_plan_ms()).zip(&kept).map(|(((t, p), ms), k)| (t, p, ms, k.0)).collect();
            let was = std::mem::replace(&mut *WORK.lock(), now.clone());
            for (i, w) in now.iter().enumerate().filter(|_| fab::diag::on()) {
                let (t, p, ms, k) = was.get(i).copied().unwrap_or_default();
                // an edit that planned layers again and kept none of the last plan's says why
                let none = kept.get(i).map(|k| k.1.as_str()).filter(|why| w.3 == k && w.1 > p && !why.is_empty()).map_or(String::new(), |why| format!(" (kept none: {why})"));
                log!("fab live work: part {i} traced {} planned {} kept {}{none} plan_ms={:.1} revision={revision}", w.0 - t, w.1 - p, w.3 - k, w.2 - ms);
            }
            let [events, sent, publishing, publications] = SINK.each_ref().map(|s| s.swap(0, Ordering::Relaxed));
            fab::diag!("fab live sink: {events} part events, {:.0} ms of their senders' time, {publications} publications in {:.0} ms, revision={revision}", sent as f64 / 1e6, publishing as f64 / 1e6);
            stats("toolpaths", age);
            post_live(Msg::Toolpaths { revision, parts });
        }
        e => post_live(Msg::Part(e)),
    }
}

/// Test hook: the Print editor's slice (or a check's) is answered, `ok` or not.
fn observe_sliced(ok: bool) {
    #[cfg(test)]
    if let Some(tx) = OBSERVE.lock().unwrap().as_ref() {
        let _ = tx.send((std::time::Instant::now(), format!("sliced {ok}"), None, None));
    }
    #[cfg(not(test))]
    let _ = ok;
}

/// A message on the live state, by its owner ([`LiveOwner`]).
fn handle(l: &mut LiveState, msg: Msg) {
    match msg {
        Msg::Part(e) => {
            let contours = matches!(e, LiveEvent::Contours { .. });
            apply_queued(l, e);
            if contours {
                share_plate(l);
            }
        }
        Msg::Issues { revision, report, done, total } => issues(l, revision, report, done, total),
        Msg::Toolpaths { revision, parts } => {
            if revision < l.revision {
                return;
            }
            l.placement = parts;
            l.revision = revision;
            l.complete = true;
            share_plate(l);
            // the whole plate's tiles, whatever a view took: with what was held for one
            l.unpublished.tiles = true;
            publish_applied(l);
        }
        Msg::Failed { revision, error } => {
            // A failure of an older revision is that run's: the newer one stands.
            if revision < l.revision {
                return;
            }
            // Part streams can have been published before a worker panicked. The retry may have
            // the same content keys, so discard their partial layers as well as the engine caches.
            *l = LiveState { revision, print_job: l.print_job.take(), ..Default::default() };
            // The views stay started: their joined contours (empty), which a view's start made
            // and every publication waits for, so the next revision's slice is shown.
            refresh_contours(l);
            share_plate(l);
            let h = hub();
            drop(h.latest.take());
            drop(h.toolpaths.take());
            Cx::post_action(LiveAction::Failed { revision, error });
        }
        Msg::PrintJob { gen, machine, colours } => l.print_job = Some((gen, machine, colours)),
        Msg::Settled { revision, job, result, seconds } => settled(l, revision, job, result, seconds),
        Msg::Sliced { revision, gen, sliced, beads, insert_issues, seconds } => {
            // A report may not have streamed yet. Deliver the insert findings after the
            // preview even then, with the ordinary checks still pending.
            let initial = sliced.as_ref().ok().filter(|_| !insert_issues.is_empty())
                .map(|s| (s.preview.printability.clone(), 0, s.preview.layers.len() as u32));
            if let Ok(s) = &sliced {
                // What the views showed when it came, for the drawn-layer timings.
                LEDGER.lock().settled(s.preview.id, &l.shown);
                let adopted = beads.as_ref().map_or(0, |beads| adopt(l, revision, beads));
                #[cfg(test)]
                if let Some(tx) = OBSERVE.lock().unwrap().as_ref() {
                    let _ = tx.send((std::time::Instant::now(), format!("beads adopted {adopted}"), None, None));
                }
                #[cfg(not(test))]
                let _ = adopted;
            }
            let made = sliced.is_ok();
            print_sliced(l, gen, sliced, seconds);
            // Its checks so far, after its preview: from here on they go to the Print editor as
            // they come.
            if let Some((revision, gen, held)) = l.settling.take_if(|s| s.0 == revision && s.1 == gen) {
                if made {
                    l.settled = Some((revision, gen));
                    l.insert_issues = Some((revision, insert_issues));
                    if let Some((report, done, total)) = held.or(initial) {
                        issues(l, revision, report, done, total);
                    }
                }
            }
        }
        Msg::Adopt { revision, beads } => {
            adopt(l, revision, &beads);
        }
        Msg::StartView => {
            refresh_contours(l);
            l.unpublished.tiles = true;
            publish_applied(l);
        }
        Msg::Release => release_preview(l),
        Msg::Took => {}
        #[cfg(test)]
        Msg::Panic => panic!("a test's panic in the live state's owner"),
    }
}

/// The slice's checks of `revision` so far: to the Print editor when they are its slice's, and
/// into the live state (published to the views) unless a newer revision stands.
fn issues(l: &mut LiveState, revision: u64, report: Arc<fab_printability::Report>, done: u32, total: u32) {
    // The Print editor's slice: its sliced checks, as they stream; the newest waits while its
    // preview is being made. Hold the unmerged report so replaying it cannot double-count.
    if let Some(s) = l.settling.as_mut().filter(|s| s.0 == revision) {
        s.2 = Some((report.clone(), done, total));
    }
    let report = if let Some((_, inserts)) = l.insert_issues.as_ref().filter(|s| s.0 == revision && !s.1.is_empty()) {
        let mut report = (*report).clone();
        report.issues.extend(inserts.iter().cloned());
        report.sort();
        Arc::new(report)
    } else {
        report
    };
    if let Some((_, gen)) = l.settled.filter(|s| s.0 == revision) {
        Cx::post_action(PrintEvent::Issues { gen, report: report.clone(), done, total });
    }
    if revision < l.revision {
        return;
    }
    // The sliced checks whole: they read what the supports tell, so it is in.
    if done == total && total > 0 {
        fab::diag!("fab live checked: revision={revision}");
    }
    log_kinds(&report);
    let markers = issue_markers(&report);
    l.report = Some((report, markers));
    l.checking = (done, total);
    // Kept for a view that starts later ([`LiveSlice::start`]).
    if !live_views() {
        return;
    }
    let stage = if hub().released.load(Ordering::Relaxed) { LiveStage::Refined } else { LiveStage::Issues };
    publish(l, stage);
}

/// The Print editor's slice settled. Its preview is made on the pool, its parts' beads in their
/// frames when the live state is at its revision, and comes back as [`Msg::Sliced`]: the owner
/// goes on meanwhile. Its printability streams in as `Issues` of its revision, and goes to the
/// Print editor after its preview ([`LiveState::settling`]).
fn settled(l: &mut LiveState, revision: u64, job: PrintJob, result: Result<Arc<makepad_fab_slice::live::Settled>, String>, seconds: f64) {
    if l.print_job.as_ref().is_some_and(|p| p.0 == job.gen) {
        l.print_job = None;
    }
    if result.is_ok() {
        l.settled = None;
        l.settling = Some((revision, job.gen, None));
        l.insert_issues = None;
    }
    // A slice of a plate that moved after the request is not the requested one (the move's
    // commit asks again); never hand it to Print or Export as that.
    let result = result.and_then(|r| if r.transformed { Err("a part moved while the plate was sliced".to_string()) } else { Ok(r) });
    let r = match result {
        Ok(r) => r,
        Err(e) => {
            observe_sliced(false);
            print_sliced(l, job.gen, Err(e), seconds);
            return;
        }
    };
    let offsets = if l.revision == revision { offsets(l) } else { Arc::from([]) };
    let insert_plate = hub().engine.key_of(revision)
        .and_then(|(id, _)| hub().insert_plate.get().filter(|p| p.id == id));
    run_slice_work(Class::Visible, "fab sliced", move || {
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // O(insert triangles + layers spanned x section edges + moves inside the inserts'
            // boxes), once per settled slice on the slice worker, never per frame or per edit.
            let insert_issues = if let Some(p) = insert_plate.as_ref().filter(|p| !p.inserts.is_empty()) {
                let inserts: Vec<_> = p.inserts.iter().filter_map(|&i| {
                    let excluded = &p.evaluated.plate.excluded[i];
                    let insert = excluded.insert.as_ref()?;
                    // As in Plate::inserts, only inserts with a printed host are checked.
                    p.evaluated.plate.parts.iter().any(|host| host.object == insert.into).then_some((&excluded.part, insert))
                }).collect();
                // The settled timeline's moves have been packed into its layer chunks.
                fab_printability::insert::bead_issues(&inserts, &mut r.layers.records())
            } else {
                Vec::new()
            };
            (crate::print::finish_sliced(&job, &r, offsets), insert_issues)
        }));
        let (sliced, insert_issues) = match made {
            Ok((sliced, inserts)) => (Ok(sliced), inserts),
            Err(p) => (Err(p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "its preview failed".into())), Vec::new()),
        };
        observe_sliced(sliced.is_ok());
        let beads = sliced.as_ref().ok().and_then(|s| slice_beads(&s.preview));
        post_live(Msg::Sliced { revision, gen: job.gen, sliced, beads, insert_issues, seconds });
    });
}

/// The Print editor's slice answered: kept as the newest ([`latest_sliced`]), its G-code to disk,
/// and the preview let go of when nothing shows it.
fn print_sliced(l: &mut LiveState, gen: u64, sliced: Result<crate::print::Sliced, String>, seconds: f64) {
    release_preview(l);
    let sliced = sliced.map(Arc::new);
    drop(SLICED.set(Arc::new((gen, sliced.clone(), seconds, std::time::Instant::now()))));
    if let Ok(s) = &sliced {
        // Its hash and the safety check have read its G-code: it goes to disk.
        spill_gcode(&s.settled);
    }
    Cx::post_action(PrintEvent::Sliced { gen, result: sliced, seconds });
}

/// What the engine's part events (a part's cut, regions, layers, supports, trees) and its
/// contours cost, since the last whole slice: the events queued, the time their senders spent in
/// the sink (ns: posting, and owning the state when it fell to them), the time publications took
/// (ns) and how many went out ([`LiveOwner`]).
static SINK: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// Counts the trees the engine sent ([`LiveEvent::PartTrees`]): each slot's are told apart by it.
static TREES_SENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The plate's trees to the Sliced view when a part's trees or place changed: each part's as
/// its slot has them, on the plate ([`fab::print::PlateTree`]).
fn post_trees(l: &mut LiveState) {
    let slot = |part: usize, key: u64| l.slots.get(part).filter(|s| s.key == key);
    let of: Vec<(u64, Pt)> = l.placement.iter().enumerate().map(|(part, &(key, d))| (slot(part, key).map_or(0, |s| s.trees.0), d)).collect();
    if l.trees_of == of {
        return;
    }
    let mut trees = Vec::new();
    for (part, &(key, d)) in l.placement.iter().enumerate() {
        let (Some(slot), Some(object)) = (slot(part, key), l.objects.get(part)) else { continue };
        let (dx, dy) = (d.x_mm() as f32, d.y_mm() as f32);
        trees.extend(slot.trees.1.iter().map(|t| {
            let discs = t.discs.iter().map(|c| [c.at[0] + dx, c.at[1] + dy, c.z, c.h, c.r]).collect();
            fab::print::PlateTree::new(object.clone(), t.tips.clone(), t.tip_discs.clone(), discs, &t.links)
        }));
    }
    l.trees_of = of;
    Cx::post_action(PrintEvent::Trees(trees.into()));
}

/// A part slot event of the engine on the live state (the engine sends them in order, from its
/// driver): true when the shown layers may have changed. The live view publishes them; the
/// parity guard drives this alone.
fn apply(l: &mut LiveState, e: LiveEvent) -> bool {
    match e {
        LiveEvent::Contours { revision, parts, objects, .. } => {
            l.slots.truncate(parts.len());
            l.placement = parts;
            l.objects = objects;
            if l.revision != revision { l.complete = false; }
            l.revision = revision;
        }
        LiveEvent::PartCut { part, key, layers, stale } => {
            if l.slots.len() <= part {
                l.slots.resize_with(part + 1, Slot::default);
            }
            if l.slots[part].key != key {
                l.slots[part].renew(key);
            }
            if let Some(p) = l.placement.get_mut(part) { p.0 = key; }
            let slot = &mut l.slots[part];
            slot.cut = Some(layers);
            slot.stale = stale;
            // The next publication shows this cut: its newly traced layers are built then.
            slot.contours = None;
        }
        LiveEvent::PartRegions { part, key, regions, total } => {
            if l.slots.len() <= part {
                l.slots.resize_with(part + 1, Slot::default);
            }
            let slot = &mut l.slots[part];
            if slot.key != key {
                slot.renew(key);
            }
            // A new stream of the content the slot holds (a cancelled revision resumed, or the
            // content back after another) with the same layers keeps them: they are its plan,
            // and the stream's same records keep them shown. Another inventory starts over.
            if (slot.regions, slot.total) != (regions, total) {
                if slot.complete() {
                    let mut was = std::mem::take(slot);
                    let cut = was.cut.clone();
                    let stale = was.stale.clone();
                    let tiles = std::mem::take(&mut was.tiles);
                    let layer_tiles = std::mem::take(&mut was.layer_tiles);
                    let beads = std::mem::take(&mut was.beads);
                    let beads_at = was.beads_at;
                    let contours = was.contours.take();
                    was.good = None;
                    was.newer.clear();
                    *slot = Slot { key, revision: was.revision, cut, stale, tiles, layer_tiles, beads, beads_at, contours, good: Some(Box::new(was)), ..Default::default() };
                } else if slot.top() > 0 {
                    // The layers this content's cancelled stream drew stay shown until the new
                    // stream draws them.
                    let layers = std::mem::take(&mut slot.layers);
                    let by = std::mem::take(&mut slot.by);
                    let ghost = Slot { key, revision: slot.revision, regions: slot.regions, total: slot.total, layers, by, cut: slot.cut.clone(), ..Default::default() };
                    Slot::supersede(&mut slot.newer, ghost);
                }
                slot.layers.clear();
                slot.by.clear();
                slot.supports.clear();
                slot.supports_done = false;
                slot.trees = Default::default();
            }
            slot.regions = regions;
            slot.total = total;
            if let Some(p) = l.placement.get_mut(part) { p.0 = key; }
        }
        LiveEvent::PartLayers { revision, pass, part, key, region, layers, total } => {
            if l.slots.len() <= part {
                l.slots.resize_with(part + 1, Slot::default);
            }
            if older(&l.slots[part], key, revision, part) { return false; }
            let slot = &mut l.slots[part];
            if slot.key != key {
                slot.renew(key);
            }
            slot.revision = slot.revision.max(revision);
            slot.total = total;
            let by = PlannedBy { revision, pass: pass.name() };
            for (index, mut paths) in layers {
                // This content's plan of the layer as shown already, path for path, stays the
                // shown one: a revision that plans it again draws and uploads nothing new. It
                // holds the newer plan's islands (the engine's), the older ones go.
                let at = (index, region);
                let by = match slot.layers.get(&at).filter(|old| old.same_paths(&paths)) {
                    Some(old) => {
                        paths.keep_identity(old);
                        slot.by.get(&at).copied().unwrap_or(by)
                    }
                    None => by,
                };
                let paths = Arc::new(paths);
                check_replan(slot, part, index, region, &paths, by);
                slot.layers.insert((index, region), paths);
                slot.by.insert((index, region), by);
            }
            if let Some(p) = l.placement.get_mut(part) { p.0 = key; }
        }
        LiveEvent::Settings => {
            // Other settings: other layers. Nothing of the old ones is shown for the new, so the
            // plate is no longer whole (this comes ahead of the new revision's contours).
            l.complete = false;
            for slot in &mut l.slots {
                slot.good = None;
                slot.newer.clear();
                slot.layers.clear();
                slot.by.clear();
                slot.supports.clear();
                slot.supports_done = false;
                slot.trees = Default::default();
                slot.regions = 0;
            }
        }
        LiveEvent::PartTrees { part, key, trees } => {
            let Some(slot) = l.slots.get_mut(part).filter(|s| s.key == key) else { return false };
            slot.trees = (TREES_SENT.fetch_add(1, Ordering::Relaxed) + 1, trees);
            return false;
        }
        LiveEvent::PartSupports { part, key, layers, done } => {
            let Some(slot) = l.slots.get_mut(part).filter(|s| s.key == key) else { return false };
            if done {
                slot.supports = layers.into_iter().map(|(i, paths)| (i, Arc::new(paths))).collect();
            } else if layers.is_empty() {
                // A plan of other supports begins on the part's layers as they are.
                slot.supports.clear();
            } else {
                slot.supports.extend(layers.into_iter().map(|(i, paths)| (i, Arc::new(paths))));
            }
            slot.supports_done = done;
        }
        _ => return false,
    }
    // A complete content shows no layer of the last one: its ghost goes now, not at the next
    // edit (until then it kept a second slice of the part's records).
    for slot in l.slots.iter_mut().filter(|s| (s.good.is_some() || !s.newer.is_empty()) && s.complete()) {
        slot.good = None;
        slot.newer.clear();
    }
    true
}

/// A plan of another content than the slot's, from a revision older than one the slot has
/// shown: it never takes the slot back (the engine sends in order, so this is a fault to see).
fn older(slot: &Slot, key: u64, revision: u64, part: usize) -> bool {
    let older = slot.key != key && revision < slot.revision;
    if older {
        log!("fab live: part {part} dropped revision {revision}'s plan: the slot shows revision {}", slot.revision);
    }
    older
}

fn live_views() -> bool {
    hub().on.load(Ordering::Relaxed) > 0
}

/// Whoever shows the stream or waits for it: a headset's live view, a Print editor slice in
/// flight, or a check of the plate's toolpaths.
fn streaming() -> bool {
    live_views() || hub().waits.load(Ordering::Relaxed) > 0 || hub().print_jobs.load(Ordering::Relaxed) > 0
}

/// Publish independently ready layers, sharing every unchanged bead block.
fn publish_tiles(l: &mut LiveState) {
    let job = l.print_job.clone();
    if !live_views() && job.is_none() {
        return;
    }
    let v = view();
    let machine = job.as_ref().map(|j| j.1.clone()).or_else(|| v.machine.clone());
    let Some(machine) = machine else { return };
    let colours = match &job {
        Some((_, _, c)) => c.clone(),
        None => v.colours.clone(),
    };
    #[cfg(test)]
    let _t = RebuildTimer(std::time::Instant::now());
    let mut layers = BTreeMap::new();
    let mut chunks = Vec::new();
    let mut shown = BTreeMap::new();
    let mut added = Vec::new();
    let (mut done, mut total) = (0, 0);
    let mut totals = vec![0u32; l.placement.len()];
    // Per part, its lowest and highest plate layer where all it shows is one content, whole: only
    // then is it closed in on every side, its core hidden.
    let mut part_layers = vec![[f32::INFINITY; 2]; l.placement.len()];
    let plate_zs = plate_zs(l);
    let plate_layer = |z: f32| plate_zs.partition_point(|&q| q < (z * 1000.0).round() as i64) as u32;
    // Seed the full plate layer stack while tiles stream in (e.g. after a settings change clears
    // old plans) so the slice pad keeps its layer count and height without jumping mid-stream.
    if !l.complete {
        for (i, &um) in plate_zs.iter().enumerate() {
            layers.insert(i as u32, PreviewLayer { layer: i as u32, z: um as f32 * 1e-3, t_start: 0.0, t_end: 0.0, starts: [0; 3] });
        }
    }
    // Every part has a block for each block of the plate's tallest part: a part whose layer
    // count changes moves no other part's blocks (each block keeps its draw and GPU buffer).
    let blocks = l.placement.iter().enumerate()
        .filter_map(|(part, &(key, _))| l.slots.get(part).filter(|s| s.key == key))
        .map(|s| s.shown_total().div_ceil(TILE_BLOCK)).max().unwrap_or(0);
    let started = std::time::Instant::now();
    let mut built = 0;
    for (part, &(key, _)) in l.placement.iter().enumerate() {
        let Some(slot) = l.slots.get_mut(part).filter(|s| s.key == key) else { continue };
        totals[part] = slot.shown_total();
        total += slot.total;
        done += (0..slot.total).filter(|&i| slot.has(i)).count() as u32;
        let whole = slot.complete();
        let mut reach = [f32::INFINITY, f32::NEG_INFINITY];
        for tile in slot.rebuild_tiles(&machine, part, &plate_layer, blocks, &mut built) {
            reach = [reach[0].min(tile.global as f32), reach[1].max(tile.global as f32)];
            layers.insert(tile.global, PreviewLayer { layer: tile.global, z: tile.z, t_start: 0.0, t_end: 0.0, starts: [0; 3] });
            let at = (part, tile.layer);
            shown.insert(at, tile.hash);
            if l.shown.get(&at) != Some(&tile.hash) {
                added.push(tile);
            }
        }
        if whole && reach[0] <= reach[1] {
            part_layers[part] = reach;
        }
        chunks.extend(slot.tiles.values().map(|t| LiveChunk { beads: t.1.clone(), part, runs: t.2.clone() }));
    }
    l.layers = (done, total);
    if live_views() {
        let beads = chunks.iter().map(|c| c.beads.count()).sum();
        if let Some(w) = l.tile_stats.add(started.elapsed().as_secs_f64(), built, beads) {
            fab::diag!("fab live tiles: {} publications (avg {:.2} ms, worst {:.2} ms), {} layers built, {} beads", w.n, w.avg_ms(), w.worst * 1e3, w.layers, w.beads);
        }
    }
    // Never blank: a layer shown before (new or ghost) stays shown while the part still has it.
    for &(part, layer) in l.shown.keys().filter(|at| !shown.contains_key(at)) {
        if layer < totals.get(part).copied().unwrap_or(0) {
            log!("fab live gap: part {part} layer {layer}");
        }
    }
    l.shown = shown;
    // Where each part's beads go on the plate (they are built in its frame).
    let offsets: Arc<[[f32; 2]]> = l.placement.iter().map(|(_, d)| [d.x_mm() as f32, d.y_mm() as f32]).collect();
    let mut preview = crate::print::live_preview(&machine, colours, layers.into_values().collect(), chunks, part_layers, offsets, l.objects.clone());
    if let (Some(pv), Some((report, markers))) = (Arc::get_mut(&mut preview), l.report.as_ref()) {
        pv.markers = markers.clone();
        pv.printability = report.clone();
    }
    let mut ledger = LEDGER.lock();
    let edited = ledger.newest_edit;
    ledger.published(preview.id, l.revision, |part, layer| l.slots.get(part).is_some_and(|s| s.has(layer)), &l.shown, edited, added);
    if l.complete {
        ledger.whole(preview.id);
    }
    drop(ledger);
    l.preview = Some(preview.clone());
    if let Some((gen, _, _)) = job {
        #[cfg(test)]
        if let Some(tx) = OBSERVE.lock().unwrap().as_ref() {
            let _ = tx.send((std::time::Instant::now(), format!("streamed {} {}", l.layers.0, preview.layers.len()), Some(preview.clone()), None));
        }
        Cx::post_action(PrintEvent::Streamed { gen, preview });
    }
    if live_views() {
        publish(l, LiveStage::Refined);
    }
}

/// The plate's layer heights (µm), in order: a layer's number is its height's place here. Every
/// part's layer stack is in, its cut's, shown or not, so the numbers stay put while its layers
/// stream in: a layer arriving below others renumbers none of them (each renumbered layer
/// rebuilt its block, a new GPU buffer). The settled slice numbers its layers by print z alike.
fn plate_zs(l: &LiveState) -> Vec<i64> {
    let mut zs = std::collections::BTreeSet::new();
    for (part, &(key, _)) in l.placement.iter().enumerate() {
        let Some(slot) = l.slots.get(part).filter(|s| s.key == key) else { continue };
        zs.extend((0..slot.stack_len()).filter_map(|i| slot.stack_z(i)).map(|z| (z * 1000.0).round() as i64));
    }
    zs.into_iter().collect()
}

/// The preview of revision `revision`'s print time, built as the time model makes its records
/// ([`RecordTaker`]) and played once the estimate is done. A kept print time (`kept`) plays it as
/// it grows: a growing preview goes to the view once it has taken the last ([`crate::print::TimedPreview::grown`]).
/// A newer input stops the estimate: its records end without it, and nothing more is made.
fn records_taker(revision: u64, kept: Option<Arc<Estimate>>) -> Option<RecordTaker> {
    use makepad_fab_slice::live::Streamed;
    let v = view();
    let (machine, tests, melts) = (v.machine.clone(), v.tests.clone(), v.melts.clone());
    let machine = machine?;
    // Where the parts of `revision` sit: none (the beads on the plate) once the plate is at
    // another. The estimate is asked for once a view took the whole slice of its revision, which
    // its owner published after it shared that revision's plate. A newer revision's parts come
    // with its Contours; this preview is then dropped as stale.
    let part_offsets = hub().plate.get().filter(|p| p.revision == revision).map_or_else(|| Arc::from([]), |p| p.offsets.clone());
    let mut timed = Some(crate::print::TimedPreview::new(&machine, tests.is_some(), part_offsets));
    let mut fed = std::time::Duration::ZERO;
    // The view's colours and the plate's objects, read once a preview is made.
    let mut shown: Option<(fab::print::ToolColours, Arc<[String]>)> = None;
    let taken = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut grew = 0;
    Some(Box::new(move |streamed| {
        let mut look = || {
            shown
                .get_or_insert_with(|| {
                    let colours = view().colours.clone();
                    #[cfg(test)]
                    gates::reach("estimate look");
                    (colours, hub().plate.get().map_or_else(|| Arc::from([]), |p| p.objects.clone()))
                })
                .clone()
        };
        match streamed {
            Streamed::Part { records: part, temps } => {
                let t = std::time::Instant::now();
                let timed = timed.as_mut().expect("the estimate is not done");
                let buffer = timed.feed(part, temps);
                if let Some(kept) = kept.as_ref().filter(|_| taken.load(Ordering::Acquire)) {
                    let (colours, objects) = look();
                    if let Some(preview) = timed.grown(kept, &colours, &objects) {
                        taken.store(false, Ordering::Release);
                        grew += 1;
                        Cx::post_action(PrintEvent::Growing { revision, preview, taken: taken.clone() });
                    }
                }
                fed += t.elapsed();
                buffer
            }
            Streamed::Done { estimate } => {
                let t0 = std::time::Instant::now();
                let (colours, objects) = look();
                let mut preview = timed.take().expect("the estimate is not done").preview(&estimate, colours, objects, tests.as_ref());
                // The heat-set inserts to melt in after the print, as the settled slice says them,
                // the iron at the print temperature of their part's filament.
                if let Some(pv) = Arc::get_mut(&mut preview).filter(|_| !melts.is_empty()) {
                    crate::print::add_melts(pv, &melts, |tool| estimate.tools.iter().position(|&t| t == tool).and_then(|k| estimate.filament_temps.get(k).copied()));
                }
                fab::diag!("fab live estimate: {:.0} s print time in {:.0} ms, its preview in {:.0} ms ({:.0} ms built as its records came, {grew} growing previews)", estimate.stats.total_time, estimate.seconds * 1e3, t0.elapsed().as_secs_f64() * 1e3, fed.as_secs_f64() * 1e3);
                Cx::post_action(PrintEvent::Estimated { revision, preview: preview.clone(), changes: estimate.changes.clone() });
                if let Some(beads) = slice_beads(&preview) {
                    post_live(Msg::Adopt { revision, beads });
                }
                None
            }
        }
    }))
}

/// A slice's beads for the live tiles ([`Slot::adopt`]): by part and plate layer, its segments
/// and their runs, and its layers' heights.
struct SliceBeads {
    beads: BTreeMap<(usize, u32), (Vec<InstanceSegment>, Arc<[PreviewBlock]>)>,
    layer_z: BTreeMap<u32, f32>,
}

/// The beads of a slice's preview for the live tiles, grouped where it was made: none when the
/// preview holds them on the plate (made while the live state was at another revision).
fn slice_beads(preview: &PrintPreview) -> Option<SliceBeads> {
    if preview.part_offsets.is_empty() {
        return None;
    }
    // Per part and layer, its segments (a segment is one part's on one layer), the surface's,
    // the lining's, then the core's, and how many beads are in each stream; then their runs.
    let mut layers: BTreeMap<(usize, u32), (Vec<InstanceSegment>, [u32; 3])> = BTreeMap::new();
    for (s, stream) in preview.beads.0.iter().enumerate() {
        for segment in stream.segments() {
            let Some(first) = segment.data().get(..PREVIEW_SLOTS) else { continue };
            let Some(part) = fab::print::bead_part(first) else { continue };
            let (segments, counts) = layers.entry((part, fab::print::bead::layer(first) as u32)).or_default();
            segments.push(segment.clone());
            counts[s] += (segment.data().len() / PREVIEW_SLOTS) as u32;
        }
    }
    let beads = layers.into_iter().map(|(at, (segments, counts))| {
        let runs = PreviewBlock::of_layer(segments.iter().flat_map(|s| s.data().chunks_exact(PREVIEW_SLOTS)), counts);
        (at, (segments, runs.into()))
    }).collect();
    let layer_z = preview.layers.iter().map(|l| (l.layer, l.z)).collect();
    Some(SliceBeads { beads, layer_z })
}

/// The beads of a slice of `revision` (its parts' in their frames) become the live tiles of the
/// layers they print unchanged, in place of their plans' beads ([`Slot::adopt`]): the preview
/// the desktop shows, the headset's view while a part is held and the next edit's untouched
/// layers then share one set of beads. Each block that changed is joined anew and published, so
/// the plan's beads go. Returns how many layers took them.
fn adopt(l: &mut LiveState, revision: u64, s: &SliceBeads) -> usize {
    if l.revision != revision {
        return 0;
    }
    let t = std::time::Instant::now();
    let plate_zs = plate_zs(l);
    let plate_layer = |z: f32| plate_zs.partition_point(|&q| q < (z * 1000.0).round() as i64) as u32;
    let LiveState { placement, slots, .. } = l;
    let mut adopted = 0;
    for (part, &(key, _)) in placement.iter().enumerate() {
        let Some(slot) = slots.get_mut(part).filter(|s| s.key == key) else { continue };
        adopted += slot.adopt(part, &plate_layer, &s.beads, &s.layer_z);
    }
    fab::diag!("fab live tiles: {adopted} layers took the slice's beads in {:.1} ms, revision {revision}", t.elapsed().as_secs_f64() * 1e3);
    if adopted > 0 {
        l.unpublished.tiles = true;
        publish_applied(l);
    }
    adopted
}

#[cfg(test)]
struct RebuildTimer(std::time::Instant);

#[cfg(test)]
impl Drop for RebuildTimer {
    fn drop(&mut self) {
        REBUILDS[0].fetch_add(1, Ordering::Relaxed);
        REBUILDS[1].fetch_add(self.0.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

/// Nothing is published before the engine's first contours; after them every publication
/// carries the slots' newest cuts (only their changed layers are built, see [`refresh_contours`]).
fn publish(l: &mut LiveState, stage: LiveStage) {
    if l.contours.is_none() {
        return;
    }
    refresh_contours(l);
    let Some(contours) = l.contours.clone() else { return };
    let r = LiveResult {
        revision: l.revision,
        stage,
        contours,
        layer_height: view().layer_height as f32,
        report: l.report.as_ref().map(|r| r.0.clone()),
        markers: l.report.as_ref().map(|r| r.1.clone()),
        preview: if stage == LiveStage::Refined {
            l.preview.as_ref().filter(|p| p.has_beads()).cloned()
        } else { None },
        layers_done: l.layers.0,
        layers_total: l.layers.1,
        complete: l.complete,
        checking: l.checking,
    };
    let r = Arc::new(r);
    // the next publication waits for a view to take this one (before it is out: a view that
    // takes it at once lets the next go)
    if live_views() {
        hub().owner.taken.store(false, Ordering::Release);
    }
    drop(hub().latest.set(r.clone()));
    #[cfg(test)]
    if let Some(tx) = OBSERVE.lock().unwrap().as_ref() {
        let _ = tx.send((std::time::Instant::now(), "live".into(), None, Some(r)));
    }
    Cx::post_action(LiveAction::Updated);
}

/// Posted when a newer live result exists (the views redraw).
#[derive(Clone, Debug)]
pub enum LiveAction {
    Updated,
    /// An AI started or finished waiting for the committed plate's slice.
    AiWait,
    Failed { revision: u64, error: String },
    /// The plate's toolpaths of `revision` are whole ([`toolpaths_of`] has them).
    Toolpaths { revision: u64 },
}

/// Bring the joined contours up to every slot's cut and place: a slot whose cut, stale layers
/// or place changed builds only the layers it has no beads for yet, and the join shares every
/// layer's beads by reference (the cost is the changed layers', not the plate's).
fn refresh_contours(l: &mut LiveState) {
    let started = std::time::Instant::now();
    let made_from: Vec<(u64, Pt)> = l.placement.iter().zip(&l.slots).map(|(p, s)| (if s.cut.is_some() && s.key == p.0 { p.0 } else { 0 }, p.1)).collect();
    let mut changed = l.contours.is_none() || l.contours_of != made_from;
    let mut built = 0;
    for (part, (slot, &(key, d))) in l.slots.iter_mut().zip(&l.placement).enumerate() {
        if key == slot.key && slot.cut.is_some() && (slot.contours.is_none() || slot.beads_at != Some(d)) {
            built += slot.build_contours(part, d);
            changed = true;
        }
    }
    if !changed {
        return;
    }
    let mut top = 0;
    let parts: Vec<Arc<[Option<RetainedInstances>]>> = l.slots.iter().zip(&made_from).map(|(slot, &(key, _))| {
        match slot.contours.as_ref().filter(|_| key != 0) {
            Some((layers, t)) => {
                top = top.max(*t);
                layers.clone()
            }
            None => Arc::from([]),
        }
    }).collect();
    let segments = parts.iter().flat_map(|p| p.iter().flatten()).flat_map(|b| b.segments().iter().cloned()).collect();
    let all = RetainedInstances::from_segments(PREVIEW_SLOTS, segments).expect("whole instances");
    if let Some(w) = l.bead_stats.add(started.elapsed().as_secs_f64(), built, all.count()) {
        fab::diag!("fab live beads: {} joins (avg {:.2} ms, worst {:.2} ms), {} layers built, {} beads", w.n, w.avg_ms(), w.worst * 1e3, w.layers, w.beads);
    }
    l.contours = Some(Contours { parts, all, top_layer: top });
    l.contours_of = made_from;
}

/// One layer's contours at offset `d`, one bead per edge in the print preview's format, at the
/// layer's middle, on the part's layer index `li`.
fn contour_layer_beads(part: usize, li: u32, z: f64, h: f64, regions: &[ExPolygon], d: Pt) -> RetainedInstances {
    let (dx, dy) = (d.x_mm() as f32, d.y_mm() as f32);
    let zc = (z - h / 2.0) as f32;
    let height = (h as f32 * 0.6).max(0.05);
    let mut data: Vec<f32> = Vec::with_capacity(regions.iter().flat_map(|e| e.rings()).map(|r| r.pts.len()).sum::<usize>() * PREVIEW_SLOTS);
    for e in regions {
        for r in e.rings() {
            let n = r.pts.len();
            for i in 0..n {
                let (a, b) = (r.pts[i], r.pts[(i + 1) % n]);
                data.extend_from_slice(&Bead {
                    a: [a.x_mm() as f32 + dx, a.y_mm() as f32 + dy, zc],
                    b: [b.x_mm() as f32 + dx, b.y_mm() as f32 + dy, zc],
                    width: 0.45,
                    height,
                    layer: li as f32,
                    role: 3.0,
                    tag: part as f32,
                    kind: 3.0,
                    ..Bead::default()
                }.pack());
            }
        }
    }
    RetainedInstances::new(PREVIEW_SLOTS, data.into()).expect("whole layer instances")
}

/// Two seconds of one kind of bead work: how often, how long, the layers it built and the
/// beads there were after the last.
struct BeadWindow {
    since: Option<std::time::Instant>,
    n: u32,
    layers: usize,
    sum: f64,
    worst: f64,
    beads: usize,
}

impl BeadWindow {
    const fn new() -> Self {
        BeadWindow { since: None, n: 0, layers: 0, sum: 0.0, worst: 0.0, beads: 0 }
    }

    /// One more; the window, once two seconds are full (and a new one starts).
    fn add(&mut self, secs: f64, built: usize, beads: usize) -> Option<BeadWindow> {
        let since = *self.since.get_or_insert_with(std::time::Instant::now);
        self.n += 1;
        self.layers += built;
        self.sum += secs;
        self.worst = self.worst.max(secs);
        self.beads = beads;
        (since.elapsed().as_secs_f64() >= 2.0).then(|| std::mem::replace(self, BeadWindow::new()))
    }

    fn avg_ms(&self) -> f64 {
        self.sum / self.n as f64 * 1e3
    }
}

impl Default for BeadWindow {
    fn default() -> Self {
        BeadWindow::new()
    }
}

/// One line every two seconds while live results flow: how many, and how old their
/// input was when each was ready (newest input to result).
fn stats(level: &'static str, age: f64) {
    struct S {
        since: Option<std::time::Instant>,
        n: [u32; 2],
        worst: [f64; 2],
        sum: [f64; 2],
    }
    static STATS: Leaf<S> = Leaf::new(S { since: None, n: [0; 2], worst: [0.0; 2], sum: [0.0; 2] });
    let k = if level == "contours" { 0 } else { 1 };
    // The window, once two seconds are full (and a new one starts).
    let full = {
        let mut s = STATS.lock();
        let since = *s.since.get_or_insert_with(std::time::Instant::now);
        s.n[k] += 1;
        s.worst[k] = s.worst[k].max(age);
        s.sum[k] += age;
        let t = since.elapsed().as_secs_f64();
        (t >= 2.0).then(|| (t, std::mem::replace(&mut *s, S { since: None, n: [0; 2], worst: [0.0; 2], sum: [0.0; 2] })))
    };
    if let Some((t, s)) = full {
        let avg = |i: usize| if s.n[i] > 0 { s.sum[i] / s.n[i] as f64 * 1e3 } else { 0.0 };
        fab::diag!("fab live: {:.1} s: contours {} (age avg {:.0} ms, worst {:.0} ms), toolpaths {} (age avg {:.0} ms, worst {:.0} ms)", t, s.n[0], avg(0), s.worst[0] * 1e3, s.n[1], avg(1), s.worst[1] * 1e3);
    }
}

/// One line whenever the set of live issue kinds changes.
fn log_kinds(report: &fab_printability::Report) {
    static LAST: Leaf<String> = Leaf::new(String::new());
    let mut kinds: Vec<&str> = report.issues.iter().map(|i| i.kind).collect();
    kinds.sort();
    kinds.dedup();
    let line = kinds.join(" ");
    let changed = {
        let mut last = LAST.lock();
        let changed = *last != line;
        if changed {
            last.clone_from(&line);
        }
        changed
    };
    if changed {
        log!("fab live issues: {line}");
    }
}

/// Test hook: an engine on std threads whose continuations skip a stale input's work, as the
/// app's pool tickets do: every part is cut on the cores. The first one of the process gives the
/// slicer's maps the machine's cores, or the run's CPU budget when it has one
/// ([`makepad_fab_toolpath::par::budget_threads`]), as the app's [`init`] does (at most 8: tests
/// run side by side); until then a map runs on its caller alone.
#[cfg(test)]
pub(crate) fn cpu_engine() -> (LiveEngine, std::sync::mpsc::Receiver<LiveEvent>) {
    static CORES: std::sync::Once = std::sync::Once::new();
    CORES.call_once(|| makepad_fab_toolpath::par::set_threads(makepad_fab_toolpath::par::budget_threads(std::thread::available_parallelism().map_or(4, |n| n.get())).min(8)));
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = Mutex::new(tx);
    let spawn: Spawn = Arc::new(|_, job| { std::thread::spawn(job); });
    let version = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let next: makepad_fab_slice::live::Next = Arc::new(move || {
        let mine = version.fetch_add(1, Ordering::AcqRel) + 1;
        let version = version.clone();
        Arc::new(move || version.load(Ordering::Acquire) != mine)
    });
    let engine = LiveEngine::new(spawn.clone(), Arc::new(move |e| { let _ = tx.lock().unwrap().send(e); }), next);
    engine.set_resume(Arc::new(move |checkpoint| {
        let spawn = spawn.clone();
        Arc::new(move |urgency, job| {
            let checkpoint = checkpoint.clone();
            spawn(urgency, Box::new(move || { if urgency == Urgency::Viewed || !checkpoint() { job(); } }));
        })
    }));
    (engine, rx)
}

/// Test hook: the whole toolpaths of `ev`'s plate at Fab's default settings, as a live slice
/// makes them (on a [`cpu_engine`]).
#[cfg(test)]
pub(crate) fn sliced(ev: &Evaluated) -> Arc<makepad_fab_slice::live::PlatePaths> {
    let (engine, rx) = cpu_engine();
    let input = input_for(plate_id(ev), &CheckSetup::fab_defaults(), Arc::new(ev.plate.printable()), ev.machine.clone(), Some(&ev.frames), Some(&ev.fields));
    engine.set_input(with_overlaps_of(input, ev));
    rx.iter().find_map(|e| match e {
        LiveEvent::Toolpaths { toolpaths, .. } => Some(toolpaths),
        LiveEvent::Failed { error, .. } => panic!("the plate does not slice: {error}"),
        _ => None,
    }).expect("the engine answers")
}

/// A wait for the plate's toolpaths where no view shows them (the Mechanics check of its
/// supports): while one is held the plate slices as shown work does, and builds no tiles.
pub struct ToolpathsWanted {
    _private: (),
}

impl Drop for ToolpathsWanted {
    fn drop(&mut self) {
        hub().waits.fetch_sub(1, Ordering::Relaxed);
    }
}

impl ToolpathsWanted {
    pub fn start() -> ToolpathsWanted {
        hub().waits.fetch_add(1, Ordering::Relaxed);
        ToolpathsWanted { _private: () }
    }
}

/// A live view's handle on the live slice (the headset, the desktop's Slice render mode).
pub struct LiveSlice {
    _private: (),
}

impl Drop for LiveSlice {
    fn drop(&mut self) {
        hub().on.fetch_sub(1, Ordering::Relaxed);
    }
}

impl LiveSlice {
    pub fn start() -> LiveSlice {
        hub().on.fetch_add(1, Ordering::Relaxed);
        // A view that starts late gets every part again, and at once what the live state holds
        // (a slice made while no view showed it): its contours and tiles are built on the
        // slicing pool.
        let h = hub();
        h.engine.resend_all();
        h.owner.post(Msg::StartView);
        LiveSlice { _private: () }
    }

    /// The plate edits start from (each rebuilt plate); transforms reset to none.
    pub fn set_plate(&self, plate: Arc<Evaluated>, layer_height: f64, _materials: fab_printability::Materials) {
        // The UI is the views' only writer: a test plate's input stays as the last job set it.
        let colours = crate::print::tool_colours(&plate, None);
        let view = ViewSettings { layer_height: layer_height.clamp(0.04, 1.0), machine: Some(plate.machine.clone()), colours, tests: view().tests.clone(), melts: crate::print::melt_steps(&plate.plate) };
        drop(hub().view.set(Arc::new(view)));
        hub().released.store(true, Ordering::Relaxed);
        if let Err(why) = send_live_plate(&plate, print_setup()) {
            log!("fab live: the plate waits: {why}");
        }
    }

    /// A part's transform now, on the part as the plate has it (coalescing).
    pub fn set_transform(&self, part: usize, xf: PartTransform) {
        hub().released.store(false, Ordering::Relaxed);
        hub().engine.set_transform(part, xf);
    }

    /// The hands let go: refine what is shown (the committed edit reslices after).
    pub fn release(&self) {
        hub().released.store(true, Ordering::Relaxed);
        hub().engine.release();
    }

    /// The newest result, if the engine is not publishing one this instant.
    /// Taking it lets the next publication go ([`LiveOwner`]).
    pub fn latest(&self) -> Option<Arc<LiveResult>> {
        let r = hub().latest.try_get();
        if r.is_some() {
            took_publication();
        }
        r
    }
}

#[cfg(test)]
#[path = "live_slice_tests.rs"]
mod tests;
