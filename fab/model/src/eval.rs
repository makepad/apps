//! Evaluating a Fab program: its solids built by the typed solid graph
//! (`makepad_csg_graph`: primitives, sketches, modifiers, booleans and SDF
//! fields, each node once per key, so an edit rebuilds only what it changed),
//! then every placed solid turned into the printer frame and laid out on the
//! plate.
//!
//! Host-generated requests resolve at `evaluate_unguarded`, before final mesh evaluation:
//! pass one + cached panel bases + cached generators + pass two. An unchanged request
//! never reruns its generator, and no resolution work runs per frame. A failed or
//! cancelled second pass leaves the last complete result in place; only the initial
//! build may show the empty placeholders and uncut bases, with a warning.
//!
//! Frames: the model frame is Y up, millimetres, the ground plane at Y = 0, +Z
//! towards the front. The printer frame is Z up with X to the right and Y to the
//! back, so `printer = (x, -z, y)`, a proper rotation (windings and normals
//! carry over unchanged).

use crate::mech::Mech;
use crate::program::{part_id, Compiled, Placed};
use makepad_model_script::lang::Program;
use fab_plate::machine::{self, Machine, PartReport, Rect};
use fab_plate::{Bounds, ExcludedPart, FieldFloor, Part, PartMesh, Plate};
pub use fab_plate::{PartHandles, RenderMesh};
pub use makepad_csg_sdf::Extent;
use makepad_core_util::sha256::Sha256;
use makepad_csg_graph::{BrepEngine, BrepMeasure, Graph, NodeId, SplitNoRoom, StepNote, TriMesh};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock};

/// A free spot on the bed for a new part of footprint `size` (mm), `height` tall, that prints
/// with `nozzles` ([`Evaluated::nozzles_for`]): right of everything, else the spot nearest the
/// bed's centre off every part, either one where all of them reach ([`Machine::reach`]) what
/// the job prints round it ([`Evaluated::rim`]), off every keep-out zone. None when no spot
/// there fits it.
pub fn free_spot(ev: &Evaluated, size: [f64; 2], height: f64, nozzles: &[usize]) -> Option<[f64; 2]> {
    let parts: Vec<Bounds> = ev.plate.placed_parts().map(|p| p.bounds()).collect();
    free_spot_off(ev, &parts, size, height, nozzles)
}

/// [`free_spot`] off the footprints `parts` (plate mm) instead of `ev`'s parts: for parts on
/// their way to the plate, the parts that stay and the new ones given a spot before this one.
pub fn free_spot_off(ev: &Evaluated, parts: &[Bounds], size: [f64; 2], height: f64, nozzles: &[usize]) -> Option<[f64; 2]> {
    let bed = &ev.machine.bed;
    let fits = |c: [f64; 2]| spot_reached(ev, c, size, height, nozzles);
    let right = parts.iter().map(|b| b.max[0]).fold(f64::MIN, f64::max);
    let beside = [right + 10.0 + size[0] * 0.5, (bed.min[1] + bed.max[1]) * 0.5];
    if right > f64::MIN && fits(beside) {
        return Some(beside);
    }
    // No room to the right: the spot nearest the bed's centre, off every part, in 10 mm steps.
    let centre = ev.machine.bed_center();
    let steps = ((bed.max[0] - bed.min[0]).max(bed.max[1] - bed.min[1]) / SPOT_GAP) as i32;
    let mut spots: Vec<[f64; 2]> = (-steps..=steps).flat_map(|i| (-steps..=steps).map(move |j| [i as f64 * SPOT_GAP, j as f64 * SPOT_GAP])).map(|d| [centre[0] + d[0], centre[1] + d[1]]).filter(|c| fits(*c)).collect();
    let dist = |c: &[f64; 2]| (c[0] - centre[0]).powi(2) + (c[1] - centre[1]).powi(2);
    spots.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
    spots.into_iter().find(|c| clear_of(parts.iter().copied(), *c, size, false))
}

/// The clearance [`free_spot`] keeps between a new part and every placed one (mm).
const SPOT_GAP: f64 = 10.0;

/// How far a new part's footprint keeps off the bed's edges at least (mm).
const BED_MARGIN: f64 = 5.0;

/// Whether a new part of footprint `size` (mm), `height` tall, centred at `c`, keeps what the
/// job prints round it ([`Evaluated::rim`]) where all of `nozzles` reach and off every
/// keep-out zone ([`Machine::keep_out`]), and its footprint that far (at least [`BED_MARGIN`])
/// inside the bed's edges.
pub fn spot_reached(ev: &Evaluated, c: [f64; 2], size: [f64; 2], height: f64, nozzles: &[usize]) -> bool {
    let rim = ev.rim.past(size, height);
    let (rx, ry) = (size[0] * 0.5, size[1] * 0.5);
    let footprint = Bounds { min: [c[0] - rx, c[1] - ry, 0.0], max: [c[0] + rx, c[1] + ry, 0.0] };
    on_bed(ev, c, size, rim.max(BED_MARGIN)) && inset_on(ev.machine.reach(nozzles), ev.machine.bed, rim).contains_footprint(&footprint, machine::EDGE_SLACK) && off_keep_out(ev, c, size, rim)
}

/// Whether a footprint of `size` (mm) centred at `c`, grown by `rim`, covers none of the
/// printer's keep-out zones.
fn off_keep_out(ev: &Evaluated, c: [f64; 2], size: [f64; 2], rim: f64) -> bool {
    let (rx, ry) = (size[0] * 0.5 + rim, size[1] * 0.5 + rim);
    let printed = Bounds { min: [c[0] - rx, c[1] - ry, 0.0], max: [c[0] + rx, c[1] + ry, 0.0] };
    !ev.machine.keep_out.iter().any(|r| r.overlaps_footprint(&printed))
}

/// Whether a footprint of `size` (mm) centred at `c` stays `margin` inside the bed's edges.
fn on_bed(ev: &Evaluated, c: [f64; 2], size: [f64; 2], margin: f64) -> bool {
    let bed = &ev.machine.bed;
    let (rx, ry) = (size[0] * 0.5, size[1] * 0.5);
    c[0] - rx >= bed.min[0] + margin && c[0] + rx <= bed.max[0] - margin && c[1] - ry >= bed.min[1] + margin && c[1] + ry <= bed.max[1] - margin
}

/// Whether a footprint of `size` (mm) centred at `c` keeps more than [`SPOT_GAP`] from every
/// placed part, or at least that with `at_gap` (the spot right of everything lies exactly there).
fn clear_of_parts(ev: &Evaluated, c: [f64; 2], size: [f64; 2], at_gap: bool) -> bool {
    clear_of(ev.plate.placed_parts().map(|p| p.bounds()), c, size, at_gap)
}

/// [`clear_of_parts`] of these footprints.
fn clear_of(mut parts: impl Iterator<Item = Bounds>, c: [f64; 2], size: [f64; 2], at_gap: bool) -> bool {
    let (rx, ry) = (size[0] * 0.5, size[1] * 0.5);
    let apart = |a: f64, b: f64| if at_gap { a <= b } else { a < b };
    parts.all(|b| {
        apart(c[0] + rx + SPOT_GAP, b.min[0]) || apart(b.max[0], c[0] - rx - SPOT_GAP) || apart(c[1] + ry + SPOT_GAP, b.min[1]) || apart(b.max[1], c[1] - ry - SPOT_GAP)
    })
}

/// Whether a spot [`free_spot`] gave for a footprint of `size` (mm) is still free: on the bed,
/// off every keep-out zone and clear of every placed part, so something placed there stays
/// where it is.
pub fn spot_still_free(ev: &Evaluated, c: [f64; 2], size: [f64; 2]) -> bool {
    on_bed(ev, c, size, BED_MARGIN) && off_keep_out(ev, c, size, 0.0) && clear_of_parts(ev, c, size, true)
}

/// Why a part of footprint `size` (mm) that prints with `nozzles` has no spot: no room on the
/// bed, or none where they all reach.
pub fn no_room(machine: &Machine, name: &str, size: [f64; 2], nozzles: &[usize]) -> String {
    let names: Vec<&str> = nozzles.iter().filter_map(|&n| machine.nozzles.get(n)).map(|z| z.name.as_str()).collect();
    let (w, d) = (size[0], size[1]);
    match names.as_slice() {
        _ if machine.reach(nozzles) == machine.bed => format!("no room on the bed for '{name}' ({w:.0} × {d:.0} mm)"),
        [one] => format!("no room for '{name}' ({w:.0} × {d:.0} mm) where the {one} nozzle reaches"),
        [rest @ .., last] => format!("no room for '{name}' ({w:.0} × {d:.0} mm) where the {} and {last} nozzles {} reach", rest.join(", "), if rest.len() == 1 { "both" } else { "all" }),
        [] => format!("no room on the bed for '{name}' ({w:.0} × {d:.0} mm)"),
    }
}

/// The implicit print colour of a part in a project without colours.
const FIRST_COLOUR: &str = "Colour 1";

/// Distinct default colours of print colours, by position (linear RGB).
const PALETTE: [[f32; 4]; 8] = [
    [0.80, 0.80, 0.78, 1.0],
    [0.70, 0.12, 0.05, 1.0],
    [0.05, 0.25, 0.70, 1.0],
    [0.85, 0.55, 0.02, 1.0],
    [0.08, 0.45, 0.12, 1.0],
    [0.02, 0.02, 0.02, 1.0],
    [0.45, 0.10, 0.55, 1.0],
    [0.95, 0.95, 0.95, 1.0],
];

/// The default colour of the `index`th print colour (0-based).
pub fn default_color(index: usize) -> [f32; 4] {
    PALETTE[index % PALETTE.len()]
}

/// The name an implicit print colour of a design colour gets: its hex.
/// The print colour a paint material prints as: the one the placement pairs it with, else the
/// one it names, else an implicit colour of its own design colour. A material names the colour
/// it asks for: its albedo picks the colour's tray (and shows until a tray reports one).
fn swatch_color(pairs: &[([f32; 3], String)], w: &crate::paint::Swatch, colors: &mut Vec<fab_plate::PrintColor>) -> String {
    let key = crate::program::color_srgb(w.rgb) | 0xff;
    let name = pairs.iter().find(|(c, _)| crate::program::color_srgb(*c) | 0xff == key).map(|(_, n)| n.clone()).or_else(|| w.name.clone()).unwrap_or_else(|| implicit_name(w.rgb));
    match colors.iter_mut().find(|c| c.name == name) {
        Some(c) if c.rgb.is_none() && c.design.is_none() => {
            c.design = Some(w.rgb);
            c.fallback = w.rgb;
        }
        Some(_) => {}
        None => colors.push(fab_plate::PrintColor { name: name.clone(), rgb: None, fallback: w.rgb, design: Some(w.rgb), at: Vec::new(), material: None, implicit: true }),
    }
    name
}

pub fn implicit_name(rgb: [f32; 3]) -> String {
    let c = crate::program::color_srgb(rgb);
    format!("#{:06x}", c >> 8)
}

/// The project's print colours for the plate (linear RGB).
pub fn print_colors(project: &crate::project::Project) -> Vec<fab_plate::PrintColor> {
    project.colors.iter().enumerate().map(|(i, c)| {
        let d = default_color(i);
        fab_plate::PrintColor {
            name: c.name.clone(),
            rgb: c.rgb.map(|v| { let l = crate::program::color_linear(v); [l[0], l[1], l[2]] }),
            fallback: [d[0], d[1], d[2]],
            design: None,
            at: c.at.clone(),
            material: c.material.clone(),
            implicit: false,
        }
    }).collect()
}

/// The job's print colours on the printer: the colour each one's material shows (linear RGB)
/// and the job tool (1-based) and nozzle it prints with. The app sets it from the colour
/// mapping; parts and paint take it without a rebuild ([`Evaluated::set_mapped`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mapped {
    pub inks: HashMap<String, [f32; 3]>,
    pub tools: HashMap<String, (u32, usize)>,
}

/// What the job prints round the parts on the first layer, past their footprints: a brim round
/// each part and the skirt round them all. The sliced check reads both as extrusions of the
/// part's nozzles, so the layout keeps them where those nozzles reach ([`arrange`] through
/// [`layout`], [`free_spot`]). The app sets it from the print setup; the default (no skirt, no
/// brim) keeps the footprints alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rim {
    /// How far the skirt's outer edge lies past the parts and their brims (mm): its distance and
    /// its loops' widths; 0 without a skirt.
    pub skirt: f64,
    pub brim: Brim,
}

/// The brim the job gives a part, outside its footprint.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Brim {
    /// None outside it (no brim, or an inner one).
    #[default]
    None,
    /// An outer brim reaching this far past the part (mm): its width and its gap to the part.
    Outer(f64),
    /// The slicer's automatic brim, by the part's height and footprint
    /// ([`makepad_fab_toolpath::brim::auto_brim_width`]), past this gap (mm).
    Auto(f64),
}

impl Rim {
    /// How far the job prints past a part's footprint of `size` (mm) that stands `height` tall.
    pub fn past(&self, size: [f64; 2], height: f64) -> f64 {
        let brim = match self.brim {
            Brim::None => 0.0,
            Brim::Outer(reach) => reach,
            Brim::Auto(gap) => {
                let outline = makepad_fab_slicer::ExPolygon::new(makepad_fab_slicer::Polygon::rect(makepad_fab_slicer::Pt::from_mm(0.0, 0.0), makepad_fab_slicer::Pt::from_mm(size[0], size[1])));
                let width = makepad_fab_toolpath::brim::auto_brim_width(&[outline], height);
                if width > 0.0 { width + gap } else { 0.0 }
            }
        };
        self.skirt + brim
    }
}

/// The part of `region` on `bed`, `inset` (mm) in from every edge.
fn inset_on(region: Rect, bed: Rect, inset: f64) -> Rect {
    Rect::new(region.min[0].max(bed.min[0]) + inset, region.min[1].max(bed.min[1]) + inset, region.max[0].min(bed.max[0]) - inset, region.max[1].min(bed.max[1]) - inset)
}

/// The job tool (1-based) and nozzle of each print colour the printed parts use: the app's
/// mapping, or, in a session without one (no printer view), the used colours in project
/// order on alternating nozzles.
pub fn job_tools(mapped: &Mapped, colors: &[fab_plate::PrintColor], parts: &[Part], part_colors: &[String]) -> HashMap<String, (u32, usize)> {
    used_tools(mapped, colors, used_colors(parts, part_colors))
}

/// The print colours the printed parts use: each one's own and its paint's.
fn used_colors<'a>(parts: &'a [Part], part_colors: &'a [String]) -> Vec<&'a str> {
    let mut used: Vec<&str> = part_colors.iter().take(parts.len()).map(String::as_str).collect();
    for p in parts {
        if let Some(sp) = &p.paint {
            used.extend(sp.colors.iter().skip(1).filter_map(|c| c.color.as_deref()));
        }
    }
    used
}

/// The job tool and nozzle of each of the print colours `used` ([`job_tools`]).
fn used_tools(mapped: &Mapped, colors: &[fab_plate::PrintColor], mut used: Vec<&str>) -> HashMap<String, (u32, usize)> {
    if !mapped.tools.is_empty() {
        return mapped.tools.clone();
    }
    let order = |n: &str| colors.iter().position(|c| c.name == n).unwrap_or(usize::MAX);
    used.sort_by_key(|n| (order(n), *n));
    used.dedup();
    used.into_iter().enumerate().map(|(k, n)| (n.to_string(), (k as u32 + 1, k % 2))).collect()
}

/// A placed part's paint over its own colour, made before the layout places the part: the
/// layout keeps the part where the nozzles of its colours reach ([`object_nozzles`]) and the
/// paint step paints with these colours, so the plate's check ([`machine::check_part`]) tests
/// the nozzles the layout placed it for.
struct PaintPlan {
    /// What its script paints (over a whole fill, what goes after it), with each picture's
    /// filaments added to its swatches after the script's own, in its layers' order.
    op: crate::paint::ObjectPaint,
    /// Per picture (its spec's key): the filament set it prints with and its filaments' slots.
    pictures: Vec<(u64, fab_colour::FilamentSet, Vec<u8>)>,
    /// Its colours: its own, then each swatch's print colour.
    colors: Vec<fab_plate::paint::PaintColor>,
}

/// The nozzles each object (`group[i]` is part i's) prints with, before the layout places it
/// ([`arrange`]): per part its own colour and its paint's ([`PaintPlan::colors`], a picture's
/// filaments among them), each on its colour's job tool ([`job_tools`], over the printed
/// parts). A colour no tool takes needs none.
fn object_nozzles(plans: &[Option<PaintPlan>], part_colors: &[String], printed: &[bool], attached: &[bool], group: &[String], colors: &[fab_plate::PrintColor], mapped: &Mapped) -> BTreeMap<String, Vec<usize>> {
    let colours = |i: usize| std::iter::once(part_colors[i].as_str()).chain(plans[i].iter().flat_map(|p| p.colors.iter().skip(1).filter_map(|c| c.color.as_deref())));
    let used = (0..plans.len()).filter(|&i| printed[i]).flat_map(colours).collect();
    let tools = used_tools(mapped, colors, used);
    let mut out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, g) in group.iter().enumerate() {
        let nozzles = out.entry(g.clone()).or_default();
        if attached[i] { continue; }
        nozzles.extend(colours(i).filter_map(|n| tools.get(n)).map(|t| t.1));
        nozzles.sort_unstable();
        nozzles.dedup();
    }
    out
}

/// Each paint colour's job tool and nozzle.
fn paint_tools(p: &mut Option<Arc<PartPaint>>, tools: &HashMap<String, (u32, usize)>) {
    if let Some(p) = p {
        let mut q = (**p).clone();
        for c in q.colors.iter_mut() {
            c.map(&|n| tools.get(n).copied());
        }
        *p = Arc::new(q);
    }
}

/// The colour a print colour prints with as far as Fab knows. Pictures and print metadata use it.
pub fn shown_color(colors: &[fab_plate::PrintColor], inks: &HashMap<String, [f32; 3]>, name: &str) -> [f32; 3] {
    match colors.iter().find(|c| c.name == name) {
        Some(c) => c.rgb.or_else(|| inks.get(name).copied()).unwrap_or(c.fallback),
        None => inks.get(name).copied().unwrap_or([0.8, 0.8, 0.78]),
    }
}

/// The model colour the person picked, falling back to the design colour and then its default.
pub fn design_color(colors: &[fab_plate::PrintColor], name: &str) -> [f32; 3] {
    match colors.iter().find(|c| c.name == name) {
        Some(c) => c.rgb.or(c.design).unwrap_or(c.fallback),
        None => [0.8, 0.8, 0.78],
    }
}

/// The colour the whole plate's selected view gives a print colour.
pub fn display_color(colors: &[fab_plate::PrintColor], inks: &HashMap<String, [f32; 3]>, mode: fab_plate::ColourMode, name: &str) -> [f32; 3] {
    match mode {
        fab_plate::ColourMode::Model => design_color(colors, name),
        fab_plate::ColourMode::Material => inks.get(name).copied().unwrap_or(fab_plate::UNMAPPED_RGB),
    }
}

/// A program that could not be built: where, which solid, why.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// The script (empty: the project).
    pub file: String,
    pub line: u32,
    pub col: u32,
    /// The solid (empty for a program error).
    pub id: String,
    pub op: String,
    /// The solid's B-rep step lost a selector: its place among the names the step selects by
    /// ([`Lost`]).
    pub lost: Option<usize>,
    pub message: String,
}

impl Failure {
    pub fn program(d: &makepad_model_script::lang::Diag) -> Failure {
        Failure { lost: None, file: String::new(), line: d.line, col: d.col, id: String::new(), op: String::new(), message: d.message.clone() }
    }

    /// The build stopped: its job was cancelled (or its memory ran over, which says so instead).
    fn cancelled() -> Failure {
        Failure { lost: None, file: String::new(), line: 1, col: 1, id: String::new(), op: String::new(), message: "cancelled".into() }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let file = if self.file.is_empty() { String::new() } else { format!("{}:", self.file) };
        if self.id.is_empty() {
            write!(f, "{file}{}:{}: {}", self.line, self.col, self.message)
        } else {
            write!(f, "{file}{}:{}: {} ({}): {}", self.line, self.col, self.id, self.op, self.message)
        }
    }
}

/// Static + moving plate-space render meshes for hardware-accelerated live dragging
/// of an additive subobject inside a unioned / composed part.
#[derive(Clone, Debug)]
pub struct SubobjectSplit {
    /// Placed part index in `ev.plate.parts` (printed) or `parts.len() + k` (excluded).
    pub part: usize,
    /// Placed part object id (`instance/root_solid`).
    pub object: String,
    /// Focused subobject id (`instance/feature_solid`).
    pub feature: String,
    /// Plate-space render mesh of all stationary sibling operands combined.
    pub static_mesh: RenderMesh,
    /// Plate-space render mesh of the moving subobject at its committed rest pose.
    pub moving_mesh: RenderMesh,
    /// Model-to-plate 3×4 affine frame of the parent part (mm).
    pub plate_frame: [[f64; 4]; 3],
    /// Parent solid's world 3×4 frame inside the instance's model frame (mm).
    pub parent_frame: [[f64; 4]; 3],
    /// The feature solid's committed `(at, rotate, scale)` in its parent's frame.
    pub own_place: ([f64; 3], [f64; 3], [f64; 3]),
}

/// Plate-space 3×4 delta transform (mm) mapping geometry in `plate_frame * parent_frame * T(from)`
/// to `plate_frame * parent_frame * T(to)`, where each placement is `(at_mm, rotate_deg, scale)`.
pub fn placement_delta_mm(
    plate_frame: &[[f64; 4]; 3],
    parent_frame: &[[f64; 4]; 3],
    from: ([f64; 3], [f64; 3], [f64; 3]),
    to: ([f64; 3], [f64; 3], [f64; 3]),
) -> Option<[[f64; 4]; 3]> {
    let base = affine_mul(plate_frame, parent_frame);
    let m0 = affine_mul(&base, &makepad_csg_graph::eval::transform_matrix(from.0, from.1, from.2));
    let inv_m0 = invert_affine(&m0)?;
    let m1 = affine_mul(&base, &makepad_csg_graph::eval::transform_matrix(to.0, to.1, to.2));
    Some(affine_mul(&m1, &inv_m0))
}

impl SubobjectSplit {
    /// Plate-space 3×4 delta transform (mm) taking `moving_mesh` from `self.own_place`
    /// to `(at, rotate, scale)`.
    pub fn delta_mm(&self, at: [f64; 3], rotate: [f64; 3], scale: [f64; 3]) -> Option<[[f64; 4]; 3]> {
        placement_delta_mm(&self.plate_frame, &self.parent_frame, self.own_place, (at, rotate, scale))
    }

    /// Plate-space 3×4 delta pose (Fab metres, Z-up) for `SceneState::nudge`.
    pub fn delta_pose_m(&self, at: [f64; 3], rotate: [f64; 3], scale: [f64; 3]) -> Option<[[f32; 4]; 3]> {
        let delta = self.delta_mm(at, rotate, scale)?;
        Some(std::array::from_fn(|r| [
            delta[r][0] as f32,
            delta[r][1] as f32,
            delta[r][2] as f32,
            (delta[r][3] * 0.001) as f32,
        ]))
    }
}

/// Decompose a unioned / composed solid graph (`root`) into `(moving, statics)` for `target`,
/// where `moving` is `(target_node, outer_model_xf)` and `statics` are all stationary sibling
/// subtrees `(sibling_node, outer_model_xf)`. Returns `None` unless `target` appears exactly once
/// along a pure-additive union path (with optional `Tag`, `Place`/`Transform`, and trailing
/// `Fillet`/`Chamfer` above the union) and there is at least one stationary sibling.
pub fn subobject_union_split(
    g: &Graph,
    root: NodeId,
    target: NodeId,
) -> Option<((NodeId, [[f64; 4]; 3]), Vec<(NodeId, [[f64; 4]; 3])>)> {
    use makepad_csg_graph::{BoolMode, BrepOp, Op};

    fn untag(g: &Graph, mut id: NodeId) -> NodeId {
        while let Op::Tag { source, .. } = &g.node(id).op {
            id = *source;
        }
        id
    }

    fn contains(g: &Graph, node: NodeId, target: NodeId, memo: &mut HashMap<NodeId, bool>) -> bool {
        let n = untag(g, node);
        if let Some(&hit) = memo.get(&n) {
            return hit;
        }
        let hit = if n == target {
            true
        } else {
            g.node(n).op.inputs().into_iter().any(|inp| contains(g, inp, target, memo))
        };
        memo.insert(n, hit);
        hit
    }

    fn walk(
        g: &Graph,
        node: NodeId,
        target: NodeId,
        xf: [[f64; 4]; 3],
        memo: &mut HashMap<NodeId, bool>,
        statics: &mut Vec<(NodeId, [[f64; 4]; 3])>,
        moving: &mut Option<(NodeId, [[f64; 4]; 3])>,
        saw_union: &mut bool,
    ) -> bool {
        let n = untag(g, node);
        if n == target {
            if moving.is_some() {
                return false;
            }
            *moving = Some((n, xf));
            return true;
        }
        match &g.node(n).op {
            Op::Transform { source, at, rotate, scale } => {
                let next = affine_mul(&xf, &makepad_csg_graph::eval::transform_matrix(*at, *rotate, *scale));
                walk(g, *source, target, next, memo, statics, moving, saw_union)
            }
            Op::Brep { op: BrepOp::Place { at, rotate, scale }, inputs } if inputs.len() == 1 => {
                let next = affine_mul(&xf, &makepad_csg_graph::eval::transform_matrix(*at, *rotate, *scale));
                walk(g, inputs[0], target, next, memo, statics, moving, saw_union)
            }
            Op::Boolean { mode: BoolMode::Union, a, b } => {
                *saw_union = true;
                let mut hit_count = 0usize;
                for child in std::iter::once(*a).chain(b.iter().copied()) {
                    if contains(g, child, target, memo) {
                        hit_count += 1;
                        if hit_count > 1 || !walk(g, child, target, xf, memo, statics, moving, saw_union) {
                            return false;
                        }
                    } else {
                        statics.push((untag(g, child), xf));
                    }
                }
                hit_count == 1
            }
            Op::Brep { op: BrepOp::Boolean { mode: BoolMode::Union }, inputs } if !inputs.is_empty() => {
                *saw_union = true;
                let mut hit_count = 0usize;
                for &child in inputs {
                    if contains(g, child, target, memo) {
                        hit_count += 1;
                        if hit_count > 1 || !walk(g, child, target, xf, memo, statics, moving, saw_union) {
                            return false;
                        }
                    } else {
                        statics.push((untag(g, child), xf));
                    }
                }
                hit_count == 1
            }
            // Allow unary fillets/chamfers (e.g. merged intersection seam bevels, including nested merges)
            // anywhere along the pure-additive path strictly above `target`.
            Op::Brep { op: BrepOp::Fillet { .. } | BrepOp::Chamfer { .. } | BrepOp::BevelVertex { .. }, inputs } if inputs.len() == 1 => {
                walk(g, inputs[0], target, xf, memo, statics, moving, saw_union)
            }
            Op::Fillet { source, .. } | Op::Chamfer { source, .. } => {
                walk(g, *source, target, xf, memo, statics, moving, saw_union)
            }
            _ => false,
        }
    }

    let root = untag(g, root);
    let target = untag(g, target);
    if root == target {
        return None;
    }
    let mut memo = HashMap::new();
    if !contains(g, root, target, &mut memo) {
        return None;
    }
    let mut statics = Vec::new();
    let mut moving = None;
    let mut saw_union = false;
    if !walk(g, root, target, IDENTITY3, &mut memo, &mut statics, &mut moving, &mut saw_union) {
        return None;
    }
    if !saw_union || statics.is_empty() {
        return None;
    }
    moving.map(|m| (m, statics))
}

/// Intersection seam curves of a merged B-rep solid (in the solid's model frame, mm).
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedSeam {
    /// Placed object id (`instance/solid`).
    pub object: String,
    /// Stitched 3D intersection seam polylines (model frame, mm).
    pub curves: Vec<Vec<[f64; 3]>>,
    /// Unit outward bisector normals parallel to `curves` (model frame).
    pub curve_normals: Vec<Vec<[f64; 3]>>,
    /// Default handle anchor point on the intersection seam (model frame, mm).
    pub anchor: [f64; 3],
    /// Unit outward bisector normal at `anchor` (model frame).
    pub normal: [f64; 3],
    /// Upper bound on bevel/chamfer size (mm) from the solid's span.
    pub max: f64,
}

/// What the exact engine knows of a body.
#[derive(Clone, Debug, PartialEq)]
pub struct ExactBody {
    pub measure: makepad_csg_graph::BrepMeasure,
    pub edges: Vec<makepad_csg_graph::BrepEntity>,
    pub faces: Vec<makepad_csg_graph::BrepEntity>,
    /// The script's name of each part a face name comes from, by the part's own step's key: `b`
    /// of `b.top`. Only the steps the script's names resolve to: a part's builder under its
    /// placement is no part's (two copies of one box share it).
    pub parts: HashMap<makepad_csg_graph::Key, String>,
    /// Side selectors the script can write for each generator, e.g. `section.base` at side 0.
    pub sides: HashMap<makepad_csg_graph::Key, Vec<Option<String>>>,
    /// The keys of `parts` from the object down: the outermost part first.
    pub order: Vec<makepad_csg_graph::Key>,
    /// The steps the body holds more than once (the same box twice, each placed): their faces
    /// share names, so a name of theirs picks every copy.
    pub repeated: Vec<makepad_csg_graph::Key>,
}

/// An exact part's measure, shared by copies of the build. A new body stays pending until
/// a host reads it on a background task.
#[derive(Clone)]
pub struct ExactMeasure {
    read: Arc<MeasureRead>,
}

type MeasureFn = Box<dyn FnOnce() -> Result<BrepMeasure, String> + Send + Sync>;

enum MeasureRead {
    Known(BrepMeasure),
    Pending(LazyLock<Result<BrepMeasure, String>, MeasureFn>),
}

impl ExactMeasure {
    fn for_node(graph: &Graph, id: NodeId, engine: Option<&Arc<dyn BrepEngine>>) -> Option<Self> {
        let node = graph.node(id);
        if !matches!(node.op, makepad_csg_graph::Op::Brep { .. }) {
            return None;
        }
        let read = match engine.and_then(|e| e.measured(node.key)) {
            Some(value) => MeasureRead::Known(value),
            None => {
                let engine = engine.cloned();
                let steps = makepad_csg_graph::eval::brep_steps(graph, id);
                MeasureRead::Pending(LazyLock::new(Box::new(move || {
                    let engine = engine.ok_or("this build has no B-rep engine")?;
                    engine.measure(steps).map_err(|f| f.message)
                })))
            }
        };
        Some(Self { read: Arc::new(read) })
    }

    /// The completed answer, including a failure. Never starts or waits for a measure.
    pub fn known(&self) -> Option<Result<BrepMeasure, String>> {
        match self.read.as_ref() {
            MeasureRead::Known(value) => Some(Ok(*value)),
            MeasureRead::Pending(read) => LazyLock::get(read).cloned(),
        }
    }

    /// Measure on this thread if pending. All readers share the one answer.
    pub fn read(&self) -> Result<BrepMeasure, String> {
        match self.read.as_ref() {
            MeasureRead::Known(value) => Ok(*value),
            MeasureRead::Pending(read) => LazyLock::force(read).clone(),
        }
    }
}

impl std::fmt::Debug for ExactMeasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ExactMeasure").field(&self.known()).finish()
    }
}

impl PartialEq for ExactMeasure {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.read, &other.read) || self.known().is_some_and(|value| other.known() == Some(value))
    }
}

/// One solid of the program after evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectInfo {
    /// The solid's id.
    pub name: String,
    pub printed: bool,
    /// Index into the plate's parts when printed.
    pub part: Option<usize>,
    pub triangles: usize,
    /// The frame its own geometry is written in, in the model frame (row-major): the
    /// placements (`at`, `rotate`, `scale`) of it and of every solid it is part of.
    pub world: [[f64; 4]; 4],
    /// Its mesh's bounds in the model frame (`None` when empty or not built).
    pub bounds: Option<([f64; 3], [f64; 3])>,
    /// An exact body's exact properties (not measured during a drag).
    pub exact: Option<ExactMeasure>,
    /// Its named frame (`frame: Frame{name at rotate}`) in the model frame, row-major: the frame
    /// as written with `world` applied, so it follows the part's placements.
    pub frame: Option<(String, [[f64; 4]; 3])>,
}

/// The plate's records of a solid's keepouts (kernel units, the board's frame), one for one.
pub fn plate_keepouts(keepouts: &[makepad_model_script::lang::Keepout]) -> Vec<fab_plate::Keepout> {
    keepouts.iter().map(|k| fab_plate::Keepout {
        board: k.board.clone(),
        name: k.name.clone(),
        feature: k.feature.clone(),
        room: k.room,
        area: k.area.clone(),
        side: match k.side {
            makepad_model_script::lang::KeepoutSide::Top => fab_plate::KeepoutSide::Top,
            makepad_model_script::lang::KeepoutSide::Bottom => fab_plate::KeepoutSide::Bottom,
        },
        z: k.z,
    }).collect()
}

/// A library call the evaluation leaves for its host to make again with arguments of its own.
#[derive(Clone, Debug)]
pub struct LibraryCall {
    /// The unit the call is about (a `Keepout`'s `board`).
    pub board: String,
    /// The name the library exports the function under.
    pub function: String,
    /// The arguments the script called it with, by parameter name: plain values.
    pub args: Vec<(String, makepad_model_script::lang::V)>,
}

/// The evaluated model: the plate, its render meshes and the bed check.
#[derive(Clone, Debug)]
pub struct Evaluated {
    pub modelling: crate::Modelling,
    /// The requested project gap in mm, before any object-by-object clearance.
    pub arrange_gap: Option<f64>,
    /// One per plate part, same order: how its `place(...)` call reads.
    pub handles: Vec<PartHandles>,
    pub printability: Arc<fab_printability::Report>,
    /// The overlap issues its build found on `plate`, judged with `fields`: every later check of this
    /// plate reuses them. None where nothing judged them. Code that edits `plate`'s parts in place
    /// (their meshes, boxes, names or objects) sets it to None.
    pub overlaps: Option<Arc<fab_printability::Overlaps>>,
    /// The hash of the sources the plate is made from: its scripts with their parameters and
    /// placements, the strokes files they read and the print colours.
    pub content: [u8; 32],
    pub plate: Plate,
    /// One per plate part, same order.
    pub render: Vec<RenderMesh>,
    pub objects: Vec<ObjectInfo>,
    pub reports: Vec<PartReport>,
    pub machine: Machine,
    /// What the job prints round the parts, as the layout kept it in reach ([`Rim`]).
    pub rim: Rim,
    pub warnings: Vec<String>,
    pub millis: f64,
    /// One per plate part: the model frame to the plate (printer mm, Z up, as laid out),
    /// row-major `p' = m * p`. Feature anchors go through it to the view.
    pub model_to_plate: Vec<[[f64; 4]; 3]>,
    /// Meshes built for this evaluation (the rest came from the cache).
    pub built: usize,
    /// One per plate part: its mesh as `local + offset`.
    pub frames: Vec<PartFrame>,
    /// One per plate part: what changed since this evaluator's previous evaluation (the
    /// slicer recuts only there).
    pub changes: Vec<PartChange>,
    /// Where the evaluation's time went: (phase, milliseconds), in order.
    pub phases: Vec<(&'static str, f64)>,
    /// One per plate part: its distance field, for a part that is one SDF solid (moved,
    /// turned or uniformly scaled, no mesh boolean after it). The slicer and the renderer
    /// use the field; the part's mesh is then for display and export.
    pub fields: Vec<Option<PartField>>,
    /// One per plate part: where its clay's anchor stands, for a part whose clay follows a
    /// B-rep face (`NeedsReanchor`: the face was split or is gone and the clay holds its pose).
    pub clay_anchors: Vec<Option<makepad_csg_sdf::clay::AnchorStatus>>,
    /// The partial replays the parts' clay still wants after a transfer: the model's host
    /// runs them in the background and installs each ([`Evaluator::install_tier3_clay`]); a
    /// view with the part's clay live also runs its own, to show it sooner.
    pub pending_clay_tier3: Vec<crate::clay_regen::PendingTier3>,
    /// One per plate part: its paint (`crate::paint`), for a part its script paints.
    pub paint: Vec<Option<Arc<PartPaint>>>,
    /// One per plate part: its named features (model frame), what the fill tool picks.
    pub features: Vec<Arc<Vec<crate::paint::Feature>>>,
    /// Paint and fill features in `plate.excluded` order, kept for editing those placements.
    excluded_paint: Vec<Option<Arc<PartPaint>>>,
    /// The fields in `plate.excluded` order: the views keep drawing them, and the volume a part
    /// has baked outlives its eye.
    excluded_fields: Vec<Option<PartField>>,
    excluded_features: Vec<Arc<Vec<crate::paint::Feature>>>,
    /// One per plate part: its object's force study (model frame), none without one.
    pub studies: Vec<Option<Arc<crate::study::Study>>>,
    excluded_studies: Vec<Option<Arc<crate::study::Study>>>,
    /// One per plate part: where hands hold it (model frame, mm), its script's anchors held by hand when
    /// those are all its script's joints ([`crate::mech::hands`]). Mechanics starts it in them.
    pub hands: Vec<Vec<[f64; 3]>>,
    /// Each instance's joints applied: its jointed parts, for the joint checks and the sim.
    pub mech: Vec<Arc<crate::mech::Mech>>,
    /// Each instance's `m.expect` statements judged against what it built ([`crate::expect`]), in
    /// instance and script order.
    pub expects: Vec<crate::expect::Judged>,
    /// The plate parts made of separate links (chains, chainmail), for their checks, the sim and the view.
    pub weaves: Vec<crate::weave::WeavePart>,
    /// The print profile it was built for (joints and links are sized from it).
    pub profile: makepad_csg_mech::Profile,
    /// The library calls the evaluation leaves for its host to make again, by instance and script order.
    pub calls: Vec<LibraryCall>,
    /// The print colours: the project's, then implicit ones (a design colour no colour names).
    pub colors: Vec<fab_plate::PrintColor>,
    /// Per placed part (printed, then excluded): the print colour it prints as.
    pub part_colors: Vec<String>,
    /// The material colours and job tools it was mapped with (`Evaluator::mapped`).
    pub mapped: Arc<Mapped>,
    pub colour_mode: fab_plate::ColourMode,
    /// An unlinked viewport can still have a saved loadout for print calculations.
    pub printer_linked: bool,
    /// How its parts' display meshes show ([`View`]).
    pub view: View,
    /// Per placed part (printed, then excluded): the body its display mesh follows the view
    /// from, if it does.
    shapes: Vec<Option<ViewShape>>,
    /// Per placed part: its display mesh is the view's own (not its plate mesh's, so it has its
    /// own overhang degrees).
    viewed: Vec<bool>,
    /// What the exact solids' written selections took at this build.
    pub taken: Vec<Taken>,
    /// The selector report: the selections that took another count or kind of edge or face
    /// than at the build before ([`selector_report`]), their lines also in `warnings`.
    pub drifted: Vec<Drift>,
    /// A draft's statements whose selector names nothing on its body any more: each built as
    /// its input ([`crate::FabModel::preview`]). Empty for a commit, which such a statement fails.
    pub lost: Vec<Lost>,
    /// Exact intersection seam curves of merged B-rep solids (`// Fab merge:`), in model frame.
    pub seams: Vec<EvaluatedSeam>,
}

/// A statement of a draft that lost its selector: built as if it were not there, and marked
/// where a person looks (its line, its tree row, the view) until a pick names its edge or face
/// again.
#[derive(Clone, Debug, PartialEq)]
pub struct Lost {
    pub file: String,
    /// The solid whose step lost it, and the selector's place among the names that step
    /// selects by ([`makepad_model_script::lang::Solid::selectors`]).
    pub id: String,
    pub index: usize,
    pub line: u32,
    /// What a pick must take to stand in for it: an edge or a face.
    pub kind: &'static str,
    /// The view's words: "`r`'s fillet lost its edge: pick the edge it should round".
    pub hint: String,
    /// What a commit of the draft says.
    pub message: String,
}

/// What statement `id` (a step of `proto`) lost, in words: "`bracket`'s fillet lost its edge".
pub fn lost_what(id: &str, proto: &str) -> String {
    let (op, kind, _) = lost_words(proto);
    format!("`{id}`'s {op} lost its {kind}")
}

/// A step that selects by names: what it is called, what it selects and what it does to it.
pub fn lost_words(proto: &str) -> (&'static str, &'static str, &'static str) {
    match proto {
        "BrepChamfer" => ("chamfer", "edge", "bevel"),
        "BrepShell" => ("shell", "face", "leave open"),
        "BrepPull" => ("pull", "face", "pull"),
        "BrepTransformFace" => ("transform face", "face", "transform"),
        "BrepHole" => ("hole", "face", "drill"),
        _ => ("fillet", "edge", "round"),
    }
}

/// A written selection that took another count or kind of edge or face than at the build before.
#[derive(Clone, Debug, PartialEq)]
pub struct Drift {
    /// Its solid, `instance/solid`.
    pub part: String,
    /// What its tree row says: `edge(top, front) took 2 lines, was 1 line`.
    pub short: String,
    /// The report's line, for the AI: where, which solid, what changed.
    pub line: String,
}

/// What the written selections of an exact solid (the edges a fillet or a chamfer names by their
/// faces, the faces a shell leaves open) took at a build, in the order written.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    /// `instance/solid`.
    pub part: String,
    pub file: String,
    pub line: u32,
    pub took: Vec<makepad_csg_graph::BrepTaken>,
}

/// The selector report between two builds of a document: each written selection that took
/// another count or kind of edge or face than at `before` (a bore split the edge it names, the
/// side it names is now an arc), by its solid. A selection written differently is a new one,
/// not drift. Never blocking: the build stands, the line says what to look at.
pub fn selector_report(before: &[Taken], after: &[Taken]) -> Vec<Drift> {
    fn words(kinds: &[&str]) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut i = 0;
        while i < kinds.len() {
            let n = kinds[i..].iter().take_while(|k| **k == kinds[i]).count();
            out.push(format!("{n} {}{}", kinds[i], if n == 1 { "" } else { "s" }));
            i += n;
        }
        if out.is_empty() { "nothing".into() } else { out.join(" and ") }
    }
    let mut out = Vec::new();
    for t in after {
        let Some(b) = before.iter().find(|b| b.part == t.part) else { continue };
        for (i, now) in t.took.iter().enumerate() {
            let Some(was) = b.took.get(i).filter(|was| was.named == now.named) else { continue };
            if was.kinds != now.kinds {
                let solid = t.part.rsplit_once('/').map_or(t.part.as_str(), |(_, s)| s);
                let short = format!("{} took {}, was {}", now.named, words(&now.kinds), words(&was.kinds));
                let line = format!("{}:{}: `{solid}`'s {} took {} at the build before, now {}: check it still names what was meant", t.file, t.line, now.named, words(&was.kinds), words(&now.kinds));
                out.push(Drift { part: t.part.clone(), short, line });
            }
        }
    }
    out
}

/// How the view shows the parts: none of it is what the model, its checks or its slice see.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The chord exact parts are shown at (mm).
    pub chord: f64,
    /// Field parts shown as meshes (the Mesh look); else they draw from their fields.
    pub meshes: bool,
}

/// The engine that builds a part's solid (the guide's three).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// A mesh (CSG): also a solid of another engine that a boolean took through the mesh.
    Mesh,
    /// An exact body (B-rep).
    Exact,
    /// A distance field (SDF).
    Field,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Engine::Mesh => "mesh",
            Engine::Exact => "exact",
            Engine::Field => "field",
        }
    }
}

/// A placed part's body that its display mesh follows the view from.
#[derive(Clone, Debug)]
enum ViewShape {
    /// An exact body: meshed at the view's chord.
    Exact(Arc<Graph>, NodeId),
    /// A distance field: meshed in the Mesh look.
    Field(Arc<Graph>, NodeId),
}

/// A plate part's paint: its script's program for the part's object (model frame, mm), the
/// colour each slot shows and prints in, and the frames between model and printer.
#[derive(Clone, Debug)]
pub struct PartPaint {
    pub program: Arc<fab_paint_field::Program>,
    /// Slot 0 is the part's own colour (its filament); the rest are the script's materials,
    /// with the project's colour-to-filament pairs applied.
    pub colors: Vec<fab_plate::paint::PaintColor>,
    /// The region settings its settings slots index (slot `i` is `settings[i - 1]`;
    /// `m.settings`).
    pub settings: Arc<Vec<crate::paint::RegionSettings>>,
    pub to_printer: [[f64; 4]; 3],
    pub from_printer: [[f64; 4]; 3],
    /// How far `from_printer` stretches a length ([`fab_plate::stretch`]).
    pub stretch: f64,
    /// What the views show where it differs from what prints: a picture's face in the colours
    /// its stacks show, not its filaments' (the program, and the colour of each of its slots).
    pub seen: Option<(Arc<fab_paint_field::Program>, Vec<[f32; 3]>)>,
    /// The part's sculpted clay where it holds colour: over the program wherever it covers.
    pub clay: Option<ClayPaint>,
}

/// Each part's clay anchor status: none for a part without clay, or with clay in its own frame.
fn clay_anchors(fields: &[Option<PartField>]) -> Vec<Option<makepad_csg_sdf::clay::AnchorStatus>> {
    fields
        .iter()
        .map(|f| match f.as_ref()?.shape.sculpt_root() {
            makepad_csg_graph::SdfNode::Clay { island, .. } if island.anchor != makepad_csg_sdf::clay::ClayAnchor::PartLocal => Some(island.anchor_status.clone()),
            _ => None,
        })
        .collect()
}

/// A clay island's colour as a part's paint reads it.
#[derive(Clone)]
pub struct ClayPaint {
    pub island: Arc<makepad_csg_sdf::clay::ClayIsland>,
    /// The placement's stretch of the model frame: the island lies before it.
    pub scale: [f64; 3],
    /// Each slot's colour in OKLab, as [`PartPaint::colors`] lists them.
    labs: Vec<[f32; 3]>,
}

fn srgb_to_linear(c: u8) -> f32 {
    let s = f32::from(c) / 255.0;
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

impl std::fmt::Debug for ClayPaint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ClayPaint({:016x}, {:?})", self.island.colors.signature(), self.scale)
    }
}

impl ClayPaint {
    /// What the clay paints and where: its colours, the island's move from where it was baked
    /// and the placement's stretch. A transported or transferred island keys anew.
    fn signature(&self) -> (u64, u64, [u64; 3]) {
        (self.island.colors.signature(), self.island.transport_hash(), self.scale.map(f64::to_bits))
    }

    /// The model box its colour lies in; none for an island with no coloured brick.
    fn model_box(&self) -> Option<([f64; 3], [f64; 3])> {
        let (lo, hi) = crate::clay_regen::color_bounds(&self.island)?;
        let corners = [0, 1, 2].map(|k| (lo[k] * self.scale[k], hi[k] * self.scale[k]));
        Some((corners.map(|(a, b)| a.min(b)), corners.map(|(a, b)| a.max(b))))
    }

    /// The clay of a part's field, when any of it is coloured.
    pub fn of(shape: &makepad_csg_graph::SdfShape, colors: &[fab_plate::paint::PaintColor]) -> Option<ClayPaint> {
        let makepad_csg_graph::SdfNode::Clay { island, .. } = shape.sculpt_root() else { return None };
        if island.colors.is_empty() {
            return None;
        }
        let scale = match &shape.root {
            makepad_csg_graph::SdfNode::Deform { deform: makepad_csg_sdf::SdfDeform::Stretch { scale }, .. } => *scale,
            _ => [1.0; 3],
        };
        Some(ClayPaint { island: island.clone(), scale, labs: colors.iter().map(|c| fab_colour::oklab::oklab(c.rgb)).collect() })
    }

    /// The colour (linear) the views show at model point `q`: the clay's own over `under` by
    /// its coverage.
    fn shown(&self, q: [f64; 3], under: [f32; 3]) -> [f32; 3] {
        let [r, g, b, a] = self.island.sample_color(std::array::from_fn(|k| q[k] / self.scale[k]));
        if a == 0 {
            return under;
        }
        let (clay, cover) = ([r, g, b].map(srgb_to_linear), f32::from(a) / 255.0);
        std::array::from_fn(|k| under[k] + (clay[k] - under[k]) * cover)
    }

    /// The clay's colour at model point `q` as a paint sample over the program's `under`, the
    /// distances in model mm: the slot whose colour is nearest in OKLab where the clay covers
    /// fully, a blend with what lies under where it covers in part, and always at distance 0
    /// (a thin painted stripe is never passed over). Off the clay's colour it is `under`, its
    /// distance held to the clay's nearest.
    fn over(&self, q: [f64; 3], under: fab_paint_field::program::Sample) -> fab_paint_field::program::Sample {
        let at = std::array::from_fn(|k| q[k] / self.scale[k]);
        let reach = self.scale.iter().fold(f64::MAX, |a, s| a.min(s.abs()));
        let [r, g, b, a] = self.island.sample_color(at);
        if a == 0 {
            return fab_paint_field::program::Sample { dist: under.dist.min(self.island.color_clearance(at) * reach), ..under };
        }
        let lab = fab_colour::oklab::oklab([r, g, b].map(srgb_to_linear));
        let nearest = (0..self.labs.len()).min_by(|&i, &j| fab_colour::oklab::delta_e(self.labs[i], lab).total_cmp(&fab_colour::oklab::delta_e(self.labs[j], lab))).unwrap_or(0) as u8;
        let cover = f32::from(a) / 255.0;
        if nearest == under.slot || (cover < 0.5 && under.mix.is_some()) || cover < 0.02 {
            fab_paint_field::program::Sample { dist: 0.0, ..under }
        } else if cover >= 0.98 {
            fab_paint_field::program::Sample { slot: nearest, dist: 0.0, mix: None }
        } else if cover >= 0.5 {
            fab_paint_field::program::Sample { slot: nearest, dist: 0.0, mix: Some((under.slot, 1.0 - cover)) }
        } else {
            fab_paint_field::program::Sample { slot: under.slot, dist: 0.0, mix: Some((nearest, cover)) }
        }
    }
}

impl PartPaint {
    /// The colour of each slot of what the views show (`seen`, else its own program), slot 0
    /// the part's own.
    pub fn palette(&self) -> Vec<[f32; 3]> {
        self.seen.as_ref().map_or_else(|| self.colors.iter().map(|c| c.rgb).collect(), |(_, colors)| colors.clone())
    }

    /// The program of what the views show (`seen`, else its own), whose slots [`Self::palette`]
    /// colours.
    pub fn shown(&self) -> &Arc<fab_paint_field::Program> {
        self.seen.as_ref().map_or(&self.program, |(program, _)| program)
    }

    /// The colour slot at a printer point (mm).
    pub fn slot_at(&self, p: [f64; 3]) -> u8 {
        self.sample_at(p).slot
    }
    /// The colours the views show at printer points (mm): a picture's stack colours where it has
    /// them ([`PartPaint::seen`]), else each slot's print colour as it shows. Read a few
    /// thousand points at a time, so a scripted region's kernel runs once for each batch.
    pub fn shown_at(&self, ps: &[[f64; 3]]) -> Vec<[f32; 3]> {
        let program = self.seen.as_ref().map_or(&self.program, |(p, _)| p);
        let colors = self.palette();
        let m = &self.from_printer;
        // a slot past the list is the part's own (slot 0)
        let own = colors[0];
        ps.chunks(4096)
            .flat_map(|chunk| {
                let qs: Vec<[f64; 3]> = chunk.iter().map(|p| std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])).collect();
                let shown = program.sample_near_many(fab_paint_field::Channel::Color, &qs, 0.0).into_iter().map(|s| colors.get(s.slot as usize).copied().unwrap_or(own));
                match &self.clay {
                    Some(clay) => shown.zip(&qs).map(|(under, q)| clay.shown(*q, under)).collect::<Vec<_>>(),
                    None => shown.collect::<Vec<_>>(),
                }
            })
            .collect()
    }

    /// What the colour paint holds at a printer point (mm): its slot, a lower bound of the
    /// distance (printer mm) to the nearest point whose slot differs, and a blend there.
    pub fn sample_at(&self, p: [f64; 3]) -> fab_plate::PaintSample {
        let m = &self.from_printer;
        let q = std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3]);
        let s = self.program.sample(fab_paint_field::Channel::Color, q);
        let s = self.clay.as_ref().map_or(s, |clay| clay.over(q, s));
        fab_plate::PaintSample { slot: s.slot, dist: s.dist / self.stretch, mix: s.mix }
    }
    /// What the paint is to the slice: equal keys paint the same (the slicer recuts a part whose
    /// key moved). The tools a job puts its colours on are not in it, as the slicer reads those
    /// off the colours: a paint built anew keys as it did when the job's tools came after its
    /// build. The no-trees areas are the supports' alone ([`PartPaint::no_trees_key`]): 0 for a
    /// paint of nothing else, as for none.
    pub fn key(&self) -> u64 {
        let cut: Vec<&fab_paint_field::Layer> = self.program.layers.iter().filter(|l| l.op.channel() != fab_paint_field::Channel::NoTrees).collect();
        if cut.is_empty() && self.clay.is_none() {
            return 0;
        }
        let colors: Vec<_> = self.colors.iter().map(|c| &c.color).collect();
        let mut text = format!("{:?}|{:?}|{:?}|{:?}", cut, colors, self.settings, self.to_printer);
        // The clay's colour, where it stands: a part without clay keys as it always did.
        if let Some(clay) = &self.clay {
            text.push_str(&format!("|clay{:?}", clay.signature()));
        }
        text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) | 1
    }
    /// What its support channels and regions' print settings are where they stand on the printer
    /// ([`fab_plate::SpatialPaint::regions_key`]): every layer but the colour's (which no other
    /// channel's sample reads), the settings its regions set and its frame; 0 for none.
    pub fn regions_key(&self) -> u64 {
        let layers: Vec<&fab_paint_field::Layer> = self.program.layers.iter().filter(|l| l.op.channel() != fab_paint_field::Channel::Color).collect();
        if layers.is_empty() {
            return 0;
        }
        let text = format!("{layers:?}|{:?}|{:?}", self.settings, self.to_printer);
        text.bytes().fold(0x7265_6769_6f6e_7321u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) | 1
    }
    /// What the views' paint volume of it is made of: the layers of the program they show
    /// ([`Self::shown`]), its no-trees areas aside. Equal keys bake the same volume wherever the
    /// part stands and whatever its colours and region settings (drawn or sliced, not baked);
    /// 0 for none.
    pub fn shown_key(&self) -> u64 {
        let layers: Vec<&fab_paint_field::Layer> = self.shown().layers.iter().filter(|l| l.op.channel() != fab_paint_field::Channel::NoTrees).collect();
        if layers.is_empty() && self.clay.is_none() {
            return 0;
        }
        let mut text = format!("{layers:?}");
        if let Some(clay) = &self.clay {
            let (colors, transport, _) = clay.signature();
            text.push_str(&format!("|clay{:?}", (colors, transport)));
        }
        text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) | 1
    }
    /// What its no-trees areas (`m.no_trees`) are as the part's supports meet them: equal keys
    /// keep the trees out of the same places of the part however far it moved over the bed; 0
    /// for none.
    pub fn no_trees_key(&self) -> u64 {
        let areas: Vec<&fab_paint_field::Layer> = self.program.layers.iter().filter(|l| l.op.channel() == fab_paint_field::Channel::NoTrees).collect();
        if areas.is_empty() {
            return 0;
        }
        // The frame less its move over the bed: the areas stand where they do on the part.
        let m = &self.to_printer;
        let frame = [m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1], m[2][2], m[2][3]];
        let text = format!("{areas:?}|{frame:?}");
        text.bytes().fold(0x6e6f_7472_6565_7321u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) | 1
    }
    /// The printer heights (mm) outside which [`PartPaint::sample_at`] answers as `old`'s does,
    /// slot and edge distance: none when the two paint alike, `None` anywhere. Each is a box's
    /// that may answer differently, grown by two bricks: a strokes layer's strokes past the two
    /// logs' common prefix (drawn, undone, redone), where a point's brick lists them; a feature's
    /// or a field's region whose field an edit moved, round where it moved
    /// ([`fab_paint_field::Program::layer_changed`]); any other change of a boxed layer (a
    /// pattern grown anew, another slot), all of its box, old and new; a layer added or taken
    /// away, all of its box. A box whose heights are held already is not searched.
    pub fn changed_since(&self, old: &PartPaint) -> Option<Vec<(f64, f64)>> {
        use fab_paint_field::strokes::BRICK;
        use fab_paint_field::Changes;
        let same_frame = (0..3).all(|r| (0..4).all(|c| self.to_printer[r][c].to_bits() == old.to_printer[r][c].to_bits()));
        fn assignments(c: &fab_plate::paint::PaintColor) -> (Option<&str>, Option<u32>, Option<usize>) {
            (c.color.as_deref(), c.filament, c.nozzle)
        }
        if !same_frame || !self.colors.iter().map(assignments).eq(old.colors.iter().map(assignments)) || self.settings != old.settings {
            return None;
        }
        let (now, was) = (&self.program, &old.program);
        let (a, b) = (&now.layers, &old.program.layers);
        // The layers read in order, so the two pair in order: layer for layer when as many, else
        // the leading and the trailing ones alike (the same op, kind of region and box), the
        // layers between them added or taken away.
        let (head, tail) = if a.len() == b.len() {
            (a.len(), 0)
        } else {
            let bits = |p: &fab_paint_field::Program, li: usize| p.layer_box(li).map(|(lo, hi)| (lo.map(f64::to_bits), hi.map(f64::to_bits)));
            let alike = |i: usize, j: usize| {
                std::mem::discriminant(&a[i].region) == std::mem::discriminant(&b[j].region) && bits(now, i) == bits(was, j) && format!("{:?}", a[i].op) == format!("{:?}", b[j].op)
            };
            let n = a.len().min(b.len());
            let head = (0..n).take_while(|&k| alike(k, k)).count();
            let tail = (0..n - head).take_while(|&k| alike(a.len() - 1 - k, b.len() - 1 - k)).count();
            (head, tail)
        };
        let mut heights = Heights { to_printer: self.to_printer, grow: 2.0 * BRICK, spans: Vec::new() };
        // Clay colour that came, went, moved with its face or was transferred: the heights of
        // where it was and where it is (anywhere, for clay whose colour has no box).
        if self.clay.as_ref().map(ClayPaint::signature) != old.clay.as_ref().map(ClayPaint::signature) {
            for clay in [&old.clay, &self.clay].into_iter().flatten() {
                heights.add(clay.model_box()?);
            }
        }
        for (li, oi) in (0..head).map(|k| (k, k)).chain((0..tail).map(|k| (a.len() - 1 - k, b.len() - 1 - k))) {
            match (&a[li].region, &b[oi].region) {
                (fab_paint_field::Region::Strokes { file: fa, strokes: sa, slots: la }, fab_paint_field::Region::Strokes { file: fb, strokes: sb, slots: lb })
                    if fa == fb && la == lb && format!("{:?}", a[li].op) == format!("{:?}", b[oi].op) =>
                {
                    sa.changed_boxes(sb, true).into_iter().for_each(|b| heights.add(b));
                }
                _ => {
                    if !now.layer_changed(li, was, oi, &mut heights) {
                        return None;
                    }
                }
            }
        }
        for (p, between) in [(now, head..a.len() - tail), (was, head..b.len() - tail)] {
            for li in between {
                heights.add(p.layer_box(li)?);
            }
        }
        Some(heights.spans)
    }
    /// The printer box (mm) a model box `(lo, hi)` lies in.
    fn printer_box(&self, (lo, hi): ([f64; 3], [f64; 3])) -> ([f64; 3], [f64; 3]) {
        let m = &self.to_printer;
        let (mut min, mut max) = ([f64::MAX; 3], [f64::MIN; 3]);
        for corner in 0..8 {
            let p: [f64; 3] = std::array::from_fn(|k| if corner & (1 << k) == 0 { lo[k] } else { hi[k] });
            for r in 0..3 {
                let v = m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3];
                min[r] = min[r].min(v);
                max[r] = max[r].max(v);
            }
        }
        (min, max)
    }
    /// Where `channel` holds, as the slicer reads it: negative inside, its size a lower bound of
    /// the distance (printer mm) to the edge.
    fn support_region(self: &Arc<Self>, channel: fab_paint_field::Channel) -> Option<fab_plate::SupportRegion> {
        if !self.program.has(channel) {
            return None;
        }
        let paint = self.clone();
        let at = Arc::new(move |p: [f64; 3]| {
            let s = paint.program.sample(channel, crate::weave::affine(&paint.from_printer, p));
            let d = s.dist / paint.stretch;
            if s.slot != 0 { -d } else { d }
        });
        Some(fab_plate::SupportRegion { at, bounds: self.program.channel_bounds(channel).map(|b| self.printer_box(b)) })
    }
    /// The regions with print settings of their own (`m.settings`) as the slicer reads them, in
    /// the script's order: each statement's own region, exact (the slicer cuts each layer by it),
    /// whatever a later one sets over it.
    fn settings_regions(self: &Arc<Self>) -> Vec<fab_plate::SettingsRegion> {
        use fab_paint_field::{Channel, Op};
        self.program.layers.iter().enumerate().filter_map(|(li, l)| match l.op {
            Op::Paint { channel: Channel::Settings, slot } => {
                let values = self.settings.get(usize::from(slot).checked_sub(1)?)?.clone();
                let paint = self.clone();
                let at = Arc::new(move |p: [f64; 3]| paint.program.region_distance(li, crate::weave::affine(&paint.from_printer, p)) / paint.stretch);
                let bounds = self.program.layer_box(li).map(|b| self.printer_box(b));
                Some(fab_plate::SettingsRegion { region: fab_plate::SupportRegion { at, bounds }, values })
            }
            _ => None,
        }).collect()
    }
}

/// A part's paint as the plate's samplers read it (the slicer's and the checks').
fn spatial_paint(p: &Arc<PartPaint>) -> fab_plate::SpatialPaint {
    let a = p.clone();
    fab_plate::SpatialPaint {
        sample_at: Arc::new(move |q| a.sample_at(q)),
        support_block: p.support_region(fab_paint_field::Channel::SupportBlock),
        support_enforce: p.support_region(fab_paint_field::Channel::SupportEnforce),
        no_trees: p.support_region(fab_paint_field::Channel::NoTrees),
        settings: p.settings_regions(),
        colors: p.colors.clone(),
        key: p.key(),
        no_trees_key: p.no_trees_key(),
        regions_key: p.regions_key(),
        source: p.clone(),
    }
}

impl fab_plate::PaintChange for PartPaint {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn changed(&self, old: &dyn fab_plate::PaintChange) -> Option<Vec<(f64, f64)>> {
        self.changed_since(old.as_any().downcast_ref()?)
    }
}

/// The printer heights a paint change search has found ([`PartPaint::changed_since`]): each
/// model box's, grown by `grow`, in order and merged where they meet.
struct Heights {
    to_printer: [[f64; 4]; 3],
    grow: f64,
    spans: Vec<(f64, f64)>,
}

impl Heights {
    /// The heights model box `(lo, hi)` spans on the printer, grown.
    fn of(&self, (lo, hi): &([f64; 3], [f64; 3])) -> (f64, f64) {
        let m = &self.to_printer[2];
        let (lo, hi) = (lo.map(|v| v - self.grow), hi.map(|v| v + self.grow));
        (0..8).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), c| {
            let q = [if c & 1 == 0 { lo[0] } else { hi[0] }, if c & 2 == 0 { lo[1] } else { hi[1] }, if c & 4 == 0 { lo[2] } else { hi[2] }];
            let z = m[0] * q[0] + m[1] * q[1] + m[2] * q[2] + m[3];
            (a.min(z), b.max(z))
        })
    }
}

impl fab_paint_field::Changes for Heights {
    fn holds(&self, b: &([f64; 3], [f64; 3])) -> bool {
        let (a, z) = self.of(b);
        self.spans.iter().any(|s| s.0 <= a && z <= s.1)
    }
    fn add(&mut self, b: ([f64; 3], [f64; 3])) {
        let (mut a, mut z) = self.of(&b);
        // the spans it meets join it
        self.spans.retain(|s| {
            let meets = s.0 <= z && a <= s.1;
            if meets {
                (a, z) = (a.min(s.0), z.max(s.1));
            }
            !meets
        });
        let at = self.spans.partition_point(|s| s.0 < a);
        self.spans.insert(at, (a, z));
    }
}

/// A flood from `seed` (model frame) over a part's surface, in the model frame: over its field
/// when it is one (nothing meshed; the gradient gives the normals), else over its mesh's
/// triangles. `None` when the seed is not on this part.
fn flood_on(part: &Part, field: Option<&PartField>, from_printer: &[[f64; 4]; 3], seed: [f64; 3], angle: f64) -> Option<fab_paint_field::Patch> {
    let apply = |m: &[[f64; 4]; 3], p: [f64; 3]| -> [f64; 3] { std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3]) };
    let near = crate::paint::FLOOD_SEED_REACH;
    match field {
        Some(f) => {
            // model -> shape, and the shape's distances in model millimetres
            let shape_from_model = crate::weave::compose(&invert_affine(&f.to_printer)?, &invert_affine(from_printer)?);
            let scale = (0..3).map(|r| shape_from_model[r][0].powi(2)).sum::<f64>().sqrt();
            if !(scale > 0.0) {
                return None;
            }
            let sdf = f.shape.field();
            let field: fab_paint_field::flood::Field = Arc::new(move |p| {
                let q = apply(&shape_from_model, p);
                makepad_csg_sdf::Sdf3::distance(&*sdf, makepad_csg_math::Vec3d::new(q[0], q[1], q[2])) / scale
            });
            fab_paint_field::Patch::flood_field(field, seed, angle, near, FLOOD_PITCH)
        }
        None => {
            let pos: Vec<[f64; 3]> = part.mesh.positions.iter().map(|p| apply(from_printer, *p)).collect();
            let tris: Vec<[[f64; 3]; 3]> = part.mesh.triangles.iter().map(|t| t.map(|i| pos[i as usize])).collect();
            let normals: Vec<[f64; 3]> = tris
                .iter()
                .map(|t| {
                    let (u, v) = (std::array::from_fn::<f64, 3, _>(|k| t[1][k] - t[0][k]), std::array::from_fn::<f64, 3, _>(|k| t[2][k] - t[0][k]));
                    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    if l > 0.0 { n.map(|x| x / l) } else { n }
                })
                .collect();
            fab_paint_field::Patch::flood(tris, &normals, seed, angle, near)
        }
    }
}

/// The lattice a field flood walks (mm): finer than the paint's own lattice.
const FLOOD_PITCH: f64 = 0.3;

fn apply_affine(m: &[[f64; 4]; 3], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

/// A mix's pattern grown on a part's shape in the model frame: a field part's own field, else
/// its mesh as built (`mesh`, model frame). Keyed by the shape alone, so a part moved or turned
/// on the plate keeps its pattern.
fn grow_on(field: Option<&PartField>, mesh: Option<&Arc<PartMesh>>, g: &fab_paint_field::pattern::Grown, part: &str, k: usize, wait: bool, stop: &dyn Fn() -> bool) -> fab_paint_field::pattern::Grown {
    use fab_paint_field::pattern::{band::Surface, live};
    let fan = |n: usize, f: &(dyn Fn(usize) + Sync)| makepad_fab_slicer::par::fan(n, f);
    // a field's distance at many points in one call
    let many = |field: Arc<dyn makepad_csg_sdf::Sdf3 + Send + Sync>| -> fab_paint_field::pattern::band::Many {
        Arc::new(move |ps: &[[f64; 3]], out: &mut [f64]| {
            let ps: Vec<makepad_csg_math::Vec3d> = ps.iter().map(|p| makepad_csg_math::Vec3d::new(p[0], p[1], p[2])).collect();
            makepad_csg_sdf::Sdf3::distance_many(&*field, &ps, out);
        })
    };
    let fnv = |h: u64, bytes: &[u8]| bytes.iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    // where it shows: the part's `k`-th pattern
    let slot = fnv(fnv(0xcbf2_9ce4_8422_2325, part.as_bytes()), &(k as u64).to_le_bytes());
    match (field, mesh) {
        (Some(f), _) => {
            let shape = f.shape.clone();
            let key = fnv(0xcbf2_9ce4_8422_2325, &shape.key());
            let surface = || {
                let sdf = shape.field();
                Some(Surface { distance: many(sdf), clearance: shape.clearance(), bounds: (shape.min, shape.max), key })
            };
            live::resolve(&g.spec, key, slot, &surface, wait, &fan, stop)
        }
        (None, Some(mesh)) => {
            let mut key = 0xcbf2_9ce4_8422_2325u64;
            for p in &mesh.positions {
                for v in p {
                    key = fnv(key, &v.to_bits().to_le_bytes());
                }
            }
            for t in &mesh.triangles {
                for v in t {
                    key = fnv(key, &v.to_le_bytes());
                }
            }
            let surface = || {
                let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
                for p in &mesh.positions {
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                let data = makepad_csg_sdf::mesh_field::MeshData { positions: mesh.positions.iter().map(|p| p.map(|v| v as f32)).collect(), triangles: mesh.triangles.clone() };
                let field = Arc::new(makepad_csg_sdf::mesh_field::MeshField::new(data));
                Some(Surface { distance: many(field), clearance: makepad_csg_sdf::Clearance::uniform(1.0), bounds: (lo, hi), key })
            };
            live::resolve(&g.spec, key, slot, &surface, wait, &fan, stop)
        }
        (None, None) => g.clone(),
    }
}

/// The inverse of a row-major 3x4 affine map.
fn invert_affine(m: &[[f64; 4]; 3]) -> Option<[[f64; 4]; 3]> {
    let a = |r: usize, c: usize| m[r][c];
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0)) + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if det.abs() < 1e-12 {
        return None;
    }
    let mut r = [[0.0; 4]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let (i1, i2, j1, j2) = ((j + 1) % 3, (j + 2) % 3, (i + 1) % 3, (i + 2) % 3);
            r[i][j] = (a(i1, j1) * a(i2, j2) - a(i1, j2) * a(i2, j1)) / det;
        }
    }
    for i in 0..3 {
        r[i][3] = -(r[i][0] * m[0][3] + r[i][1] * m[1][3] + r[i][2] * m[2][3]);
    }
    Some(r)
}

/// A plate part as `local + offset` (`Part::mesh` is `local` translated by
/// `offset`, computed the same way).
#[derive(Clone, Debug)]
pub struct PartFrame {
    pub local: Arc<PartMesh>,
    pub offset: [f64; 3],
}

/// A part's solid as a distance field: `shape` (the typed SDF shape, in
/// the model frame) and `to_printer` mapping it onto the plate as laid out.
/// Node bounds, culling and change regions: `makepad_csg_sdf::bounds (re-exported by makepad_csg_graph)`.
#[derive(Clone, Debug)]
pub struct PartField {
    /// The Field node in the compiled program, before its transforms.
    pub node: NodeId,
    pub shape: Arc<makepad_csg_graph::SdfShape>,
    /// Row-major, `p_printer = to_printer * p_shape`.
    pub to_printer: [[f64; 4]; 3],
    /// The same map before the plate offset ([`PartFrame::offset`]): `p_part = to_part * p_shape`,
    /// in the part's frame ([`PartFrame::local`]). Its bits never depend on where the part sits,
    /// so moving a part keeps the slicer's content key (taking the offset back off `to_printer`
    /// rounds differently at each position).
    pub to_part: [[f64; 4]; 3],
    /// The solid's box in the part's frame (printer mm before the plate offset): it holds the
    /// solid, and is the range the slicer slices. None: no solid found.
    pub bounds: Option<Bounds>,
    /// How far the box reaches below the lowest solid point its proof found (printer mm): solid
    /// the proof could not rule out, at most [`EXTENT_TOL`] where it closed. A dropped part rests
    /// on that point, so it may sit up to this far into the bed. None: no solid point found (it
    /// rests on its box).
    pub bottom_gap: Option<f64>,
    /// [`makepad_csg_graph::SdfShape::key`].
    pub key: [u8; 32],
    /// Its solid's volume (mm³, in the part's frame), read from its field at its cell: pending
    /// until read ([`FieldVolume`]). None in a drag's draft or a still picture's build.
    pub volume: Option<FieldVolume>,
    /// The field as a distance under a placement that stretches it (a part scaled by axis):
    /// see [`PartField::distance`]. None: its placement keeps it a distance as it is.
    pub stretched: Option<Arc<Stretched>>,
}

/// A field part under a placement that stretches it, as a distance: its shape with the stretch
/// along its own axes in it ([`makepad_csg_sdf::stretched`], a lower bound on the distance), that
/// shape's key, and the maps the stretch leaves (each a turn, a move and one uniform scale).
#[derive(Clone, Debug)]
pub struct Stretched {
    pub shape: Arc<makepad_csg_graph::SdfShape>,
    pub key: [u8; 32],
    pub to_printer: [[f64; 4]; 3],
    pub to_part: [[f64; 4]; 3],
}

impl Stretched {
    /// `shape` under `to_part` (and `to_printer`, the same map moved), when that map stretches it.
    fn of(shape: &makepad_csg_graph::SdfShape, to_printer: &[[f64; 4]; 3], to_part: &[[f64; 4]; 3]) -> Option<Arc<Stretched>> {
        let (Some(shape), rest) = makepad_csg_sdf::stretched(shape, to_part)? else { return None };
        let to_printer = std::array::from_fn(|r| [rest[r][0], rest[r][1], rest[r][2], to_printer[r][3]]);
        Some(Arc::new(Stretched { key: shape.key(), shape: Arc::new(shape), to_printer, to_part: rest }))
    }
}

/// A field part's solid volume (mm³, in the part's frame), read from its field at its cell
/// ([`crate::field_volume::field_volume`]). A shape read before is known at once; a new one is
/// pending until something reads it ([`FieldVolume::read`]: a host does, on a background task,
/// once the build is in), so no build and no answer waits for it, and every copy of the build
/// shares the one read. A pending volume shows as pending, never as a number
/// ([`FieldVolume::known`]).
#[derive(Clone)]
pub struct FieldVolume {
    read: Arc<VolumeRead>,
    /// The part's frame's volume over the field's.
    scale: f64,
}

struct VolumeRead {
    v: std::sync::OnceLock<f64>,
    read: Option<Box<dyn Fn() -> f64 + Send + Sync>>,
}

impl FieldVolume {
    fn known_at(v: f64) -> Self {
        FieldVolume { read: Arc::new(VolumeRead { v: std::sync::OnceLock::from(v), read: None }), scale: 1.0 }
    }

    fn pending(read: impl Fn() -> f64 + Send + Sync + 'static) -> Self {
        FieldVolume { read: Arc::new(VolumeRead { v: std::sync::OnceLock::new(), read: Some(Box::new(read)) }), scale: 1.0 }
    }

    /// Scaled by `k` (a frame's determinant).
    fn scaled(self, k: f64) -> Self {
        FieldVolume { scale: self.scale * k, ..self }
    }

    /// The volume, read first (on this thread) if it is pending.
    pub fn read(&self) -> f64 {
        let r = &self.read;
        *r.v.get_or_init(|| r.read.as_ref().map_or(0.0, |read| read())) * self.scale
    }

    /// The volume once it has been read: None while it is pending. Never reads.
    pub fn known(&self) -> Option<f64> {
        self.read.v.get().map(|v| v * self.scale)
    }
}

impl std::fmt::Debug for FieldVolume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.known() {
            Some(v) => write!(f, "FieldVolume({v})"),
            None => f.write_str("FieldVolume(pending)"),
        }
    }
}

/// Distance fields meshed in this process so far (an evaluation with
/// [`Evaluator::mesh_fields`], a ghost, an inspection tool: every one).
pub fn fields_meshed() -> u64 {
    makepad_csg_sdf::meshes_built()
}

impl PartField {
    /// The field as a distance on the plate: (shape, key, to_printer, to_part), each map a turn,
    /// a move and one uniform scale, under which the shape's value stays a distance (a lower
    /// bound when its placement stretches it: [`Stretched`]). What a reader of distances takes
    /// (the slicer, the views' tracer, clearance, supports); `shape` under `to_printer` is the
    /// model and its whole placement (the frame of its paint, sculpt strokes and studies, and
    /// of its extent proofs, which take any affine map).
    pub fn distance(&self) -> (&Arc<makepad_csg_graph::SdfShape>, &[u8; 32], &[[f64; 4]; 3], &[[f64; 4]; 3]) {
        match &self.stretched {
            Some(s) => (&s.shape, &s.key, &s.to_printer, &s.to_part),
            None => (&self.shape, &self.key, &self.to_printer, &self.to_part),
        }
    }

    /// Its solid's extent on the plate after `m` (plate mm): `m` after `to_printer`.
    pub fn extent_under(&self, m: &[[f64; 4]; 3]) -> Option<Extent> {
        extent_of(&self.shape, self.key, &affine_mul(m, &self.to_printer))
    }

    /// Its solid's distance field on the plate (mm, negative inside), from [`Self::distance`]:
    /// None if that map flattens it.
    pub fn on_plate(&self) -> Option<impl Fn(f64, f64, f64) -> f64 + Send + Sync> {
        let (shape, _, to_printer, _) = self.distance();
        let from = invert_affine(to_printer)?;
        let col = |c: usize| [from[0][c], from[1][c], from[2][c]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let k2 = dot(col(0), col(0));
        let even = (0..3).all(|i| (0..3).all(|j| (dot(col(i), col(j)) - if i == j { k2 } else { 0.0 }).abs() <= 1e-9 * k2));
        let (sdf, k) = (shape.field(), k2.sqrt());
        even.then(move || move |x: f64, y: f64, z: f64| {
            let q = apply_affine(&from, [x, y, z]);
            makepad_csg_sdf::Sdf3::distance(&*sdf, makepad_csg_math::Vec3d::new(q[0], q[1], q[2])) / k
        })
    }
}

/// The plate's printability as it prints: the parts of a glued group ([`Plate::groups`]) are
/// judged as one body, each field part of one by its field (`fields`, one per plate part), so a
/// facet inside another of its group's parts hints nothing; two objects whose bodies meet are an
/// error, a field part without a mesh judged by its field.
pub fn analyse_plate(machine: &Machine, plate: &Plate, fields: &[Option<PartField>], materials: &fab_printability::Materials) -> fab_printability::Report {
    analyse_plate_known(machine, plate, fields, materials, None).0
}

fn analyse_plate_known(machine: &Machine, plate: &Plate, fields: &[Option<PartField>], materials: &fab_printability::Materials, known: Option<&Arc<fab_printability::Overlaps>>) -> (fab_printability::Report, Arc<fab_printability::Overlaps>) {
    let grouped: Vec<usize> = plate.groups().into_iter().flatten().collect();
    // A field part with no mesh has no facets to judge by it either way: its field is its only
    // solid, for the overlap check.
    let solid = |i: usize| grouped.contains(&i) || plate.parts.get(i).is_some_and(|p| p.mesh.triangles.is_empty());
    let solids: Vec<_> = fields.iter().enumerate().map(|(i, f)| f.as_ref().filter(|_| solid(i)).and_then(PartField::on_plate)).collect();
    fab_printability::analyse_plate_known(machine, plate, materials, &|i| solids.get(i)?.as_ref().map(|f| f as fab_printability::PartField<'_>), known, &|| false).expect("nothing stops it")
}

/// What changed in one plate part since the previous evaluation, by object
/// name, in the part's own frame ([`PartFrame::local`]).
#[derive(Clone, Debug, PartialEq)]
pub enum PartChange {
    /// No part of this object was on the previous plate.
    New,
    /// The identical local mesh at the same offset.
    Same,
    /// The identical local mesh at another offset.
    Moved,
    /// The local mesh changed inside this region: the bounds of every
    /// triangle that is in one of the two meshes and not in the other.
    Reshaped(ChangedRegion),
}

/// A region of a part's local frame (printer millimetres, Z up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChangedRegion {
    pub z: (f64, f64),
    pub xy: Bounds2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds2 {
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl Evaluated {
    /// This plate's printability with `materials` ([`analyse_plate`]).
    pub fn analyse(&self, materials: &fab_printability::Materials) -> fab_printability::Report {
        analyse_plate_known(&self.machine, &self.plate, &self.fields, materials, self.overlaps.as_ref()).0
    }

    /// Update the printer mapping, including the tools that slice each named colour.
    pub fn set_mapped(&mut self, mapped: Arc<Mapped>) {
        self.mapped = mapped;
        let tools = job_tools(&self.mapped, &self.colors, &self.plate.parts, &self.part_colors);
        self.plate.map_colors(&self.part_colors, &|n| tools.get(n).copied());
        for paint in self.paint.iter_mut().chain(&mut self.excluded_paint).flatten() {
            for c in &mut Arc::make_mut(paint).colors {
                c.map(&|n| tools.get(n).copied());
            }
        }
        for p in self.plate.excluded.iter_mut().filter_map(|e| e.paint.as_mut()) {
            for c in &mut Arc::make_mut(p).colors {
                c.map(&|n| tools.get(n).copied());
            }
        }
        self.recolor();
    }

    pub fn set_colour_mode(&mut self, mode: fab_plate::ColourMode) {
        self.set_colour_view(mode, self.printer_linked);
    }

    pub fn set_colour_view(&mut self, mode: fab_plate::ColourMode, linked: bool) {
        if self.colour_mode != mode || self.printer_linked != linked {
            self.colour_mode = mode;
            self.printer_linked = linked;
            self.recolor();
        }
    }

    pub fn in_colours(&self, mode: fab_plate::ColourMode) -> Self {
        let mut ev = self.clone();
        ev.set_colour_mode(mode);
        ev
    }

    fn recolor(&mut self) {
        let empty = HashMap::new();
        let inks = if self.printer_linked { &self.mapped.inks } else { &empty };
        let shown = |name: &str| display_color(&self.colors, inks, self.colour_mode, name);
        let parts = self.plate.parts.iter_mut().map(|p| (p, None))
            .chain(self.plate.excluded.iter_mut().map(|e| (&mut e.part, e.paint.as_mut())));
        let paints = self.paint.iter_mut().chain(&mut self.excluded_paint);
        for (((part, excluded), paint), name) in parts.zip(paints).zip(&self.part_colors) {
            let own = shown(name);
            part.color[..3].copy_from_slice(&own);
            let recolor = |colors: &mut [fab_plate::paint::PaintColor]| {
                for c in colors {
                    c.rgb = c.color.as_deref().map_or(own, &shown);
                }
            };
            if let Some(p) = paint {
                let p = Arc::make_mut(p);
                recolor(&mut p.colors);
                if let Some((_, palette)) = &mut p.seen {
                    for (entry, c) in palette.iter_mut().zip(&p.colors) {
                        *entry = c.rgb;
                    }
                }
            }
            if let Some(sp) = &mut part.paint {
                recolor(&mut sp.colors);
            }
            if let Some(p) = excluded {
                recolor(&mut Arc::make_mut(p).colors);
            }
        }
    }

    /// The print colour of a placed part (printed, then excluded).
    pub fn part_color(&self, i: usize) -> Option<&str> {
        self.part_colors.get(i).map(String::as_str)
    }

    /// A placed part's field (printed, then excluded).
    pub fn placed_field(&self, i: usize) -> Option<&PartField> {
        if i < self.plate.parts.len() { self.fields.get(i) } else { self.excluded_fields.get(i - self.plate.parts.len()) }?.as_ref()
    }

    /// Placement handles in the editor's order (printed, then excluded).
    pub fn placed_handles(&self, i: usize) -> Option<&PartHandles> {
        if i < self.plate.parts.len() { self.handles.get(i) }
        else { self.plate.excluded.get(i - self.plate.parts.len()).map(|p| &p.handles) }
    }

    /// The engine that builds placed part `i` (printed, then excluded).
    pub fn engine(&self, i: usize) -> Engine {
        match self.shapes.get(i) {
            Some(Some(ViewShape::Exact(..))) => Engine::Exact,
            Some(Some(ViewShape::Field(..))) => Engine::Field,
            _ => Engine::Mesh,
        }
    }

    /// Placed part `i` (printed, then excluded).
    pub fn placed_part(&self, i: usize) -> &Part {
        match i.checked_sub(self.plate.parts.len()) {
            None => &self.plate.parts[i],
            Some(k) => &self.plate.excluded[k].part,
        }
    }

    /// Its display meshes as `view` shows them (placed index, mesh).
    fn show_as(&mut self, view: View, meshes: Vec<(usize, RenderMesh)>) {
        self.view = view;
        for (i, rm) in meshes {
            self.viewed[i] = true;
            match i.checked_sub(self.plate.parts.len()) {
                None => self.render[i] = rm,
                Some(k) => self.plate.excluded[k].render = rm,
            }
        }
    }

    /// Whether this part's display mesh was made for the view.
    pub fn is_viewed(&self, part: usize) -> bool {
        self.viewed.get(part) == Some(&true)
    }

    /// Plate part `i`'s overhang degree per triangle of its display mesh: its plate mesh's
    /// (the printability report's), or those of the mesh the view made (at `limit`, the report's
    /// overhang angle).
    pub fn shown_overhang(&self, i: usize) -> Option<std::borrow::Cow<'_, [u8]>> {
        if self.is_viewed(i) {
            return self.render.get(i).map(|rm| std::borrow::Cow::Owned(fab_printability::render_overhang(rm, self.printability.overhang_limit)));
        }
        self.printability.overhang.get(i).map(|d| std::borrow::Cow::Borrowed(d.as_slice()))
    }

    /// Plate part `i`'s wall thickness degree per triangle of its display mesh: its plate mesh's
    /// (the printability report's), or those of the mesh the view made, measured at the report's
    /// limits (a ray cast per facet: for a worker).
    pub fn shown_thickness(&self, i: usize) -> Option<std::borrow::Cow<'_, [u8]>> {
        if self.is_viewed(i) {
            return self.render.get(i).map(|rm| std::borrow::Cow::Owned(fab_printability::render_thickness(rm, self.printability.thickness_config)));
        }
        self.printability.thickness.get(i).map(|d| std::borrow::Cow::Borrowed(d.as_slice()))
    }

    /// Plate part `i`'s flimsy & stability degree per triangle of its display mesh.
    pub fn shown_flimsy(&self, i: usize) -> Option<std::borrow::Cow<'_, [u8]>> {
        if self.is_viewed(i) {
            let r = &self.printability;
            let lw = if r.line_width > 0.0 { r.line_width } else { 0.4 };
            let lh = if r.first_layer_height > 0.0 { r.first_layer_height } else { 0.2 };
            return self.render.get(i).map(|rm| {
                std::borrow::Cow::Owned(fab_printability::render_flimsy_for_display(rm, r.thickness_config, lw, lh, &r.filament_kind))
            });
        }
        self.printability.flimsy.get(i).map(|d| std::borrow::Cow::Borrowed(d.as_slice()))
    }

    /// Plate part `i`'s clearance, narrow-gap, small-hole, & mesh-defect degree per triangle.
    pub fn shown_clearance(&self, i: usize) -> Option<std::borrow::Cow<'_, [u8]>> {
        if self.is_viewed(i) {
            let lw = if self.printability.line_width > 0.0 { self.printability.line_width } else { 0.4 };
            return self.render.get(i).map(|rm| std::borrow::Cow::Owned(fab_printability::render_clearance(rm, lw)));
        }
        self.printability.clearance.get(i).map(|d| std::borrow::Cow::Borrowed(d.as_slice()))
    }

    /// Plate part `i`'s combined worst-case printability risk degree (`0..=5`) per triangle.
    pub fn shown_all_risk(&self, i: usize) -> Option<std::borrow::Cow<'_, [u8]>> {
        if self.is_viewed(i) {
            let r = &self.printability;
            let lw = if r.line_width > 0.0 { r.line_width } else { 0.4 };
            let lh = if r.first_layer_height > 0.0 { r.first_layer_height } else { 0.2 };
            return self.render.get(i).map(|rm| {
                std::borrow::Cow::Owned(fab_printability::render_all_risk(rm, r.overhang_limit, r.thickness_config, lw, lh, &r.filament_kind))
            });
        }
        self.printability.all_risk.get(i).map(|d| std::borrow::Cow::Borrowed(d.as_slice()))
    }

    pub fn placed_frame(&self, i: usize) -> Option<&[[f64; 4]; 3]> {
        if i < self.plate.parts.len() { self.model_to_plate.get(i) }
        else { self.plate.excluded.get(i - self.plate.parts.len()).map(|p| &p.model_to_plate) }
    }

    /// Placed part `i`'s print colours: its own, then its paint's.
    pub fn part_colours(&self, i: usize) -> Vec<&str> {
        let own = self.part_colors.get(i).map(String::as_str);
        let paint = self.plate.placed_part(i).and_then(|p| p.paint.as_ref()).into_iter().flat_map(|sp| sp.colors.iter().skip(1).filter_map(|c| c.color.as_deref()));
        own.into_iter().chain(paint).collect()
    }

    /// The nozzles the print colours `colours` print with on this plate's job ([`job_tools`])
    /// once a part in them is on it: where such a part may stand ([`free_spot`]). A colour no
    /// tool takes needs none.
    pub fn nozzles_for(&self, colours: &[&str]) -> Vec<usize> {
        let mut used = used_colors(&self.plate.parts, &self.part_colors);
        used.extend_from_slice(colours);
        let tools = used_tools(&self.mapped, &self.colors, used);
        let mut nozzles: Vec<usize> = colours.iter().filter_map(|c| tools.get(*c)).map(|t| t.1).collect();
        nozzles.sort_unstable();
        nozzles.dedup();
        nozzles
    }

    /// The print colour a new object prints in while it names none: the project's first, else
    /// the implicit first colour.
    pub fn new_object_colour(&self) -> &str {
        self.colors.first().filter(|c| !c.implicit).map_or(FIRST_COLOUR, |c| c.name.as_str())
    }

    /// Whether a part's grown pattern shows a state on its way, not the one that prints: a
    /// slice waits for it ([`fab_paint_field::pattern::live`]).
    pub fn patterns_pending(&self) -> bool {
        self.paint.iter().chain(&self.excluded_paint).flatten().any(|p| p.program.patterns_pending())
    }

    /// The plate with its grown patterns' printing states, once their simulations have grown
    /// every one it shows on its way; `None` while one still grows (or none does).
    pub fn with_patterns_grown(&self) -> Option<Evaluated> {
        if !self.patterns_pending() {
            return None;
        }
        let grown = |p: &Arc<PartPaint>| -> Option<Option<Arc<PartPaint>>> {
            if !p.program.patterns_pending() {
                return Some(None);
            }
            let mut all = true;
            let mut grow = |g: &fab_paint_field::pattern::Grown| {
                if g.done() {
                    return g.clone();
                }
                fab_paint_field::pattern::live::grown(g).unwrap_or_else(|| {
                    all = false;
                    g.clone()
                })
            };
            let program = p.program.resolve_patterns(&mut grow);
            let seen = p.seen.as_ref().map(|(s, colors)| (Arc::new(s.resolve_patterns(&mut grow)), colors.clone()));
            all.then(|| Some(Arc::new(PartPaint { program: Arc::new(program), seen, ..(**p).clone() })))
        };
        let mut ev = self.clone();
        for (i, p) in self.paint.iter().enumerate() {
            let Some(p) = p else { continue };
            if let Some(q) = grown(p)? {
                ev.plate.parts[i].paint = Some(spatial_paint(&q));
                ev.paint[i] = Some(q);
            }
        }
        for (i, p) in self.excluded_paint.iter().enumerate() {
            let Some(p) = p else { continue };
            if let Some(q) = grown(p)? {
                ev.excluded_paint[i] = Some(q);
            }
        }
        Some(ev)
    }

    /// Whether every pattern it shows on its way has grown the state it prints
    /// ([`Evaluated::with_patterns_grown`] has them all).
    pub fn patterns_ready(&self) -> bool {
        self.paint.iter().chain(&self.excluded_paint).flatten().all(|p| p.program.patterns().all(|g| g.done() || fab_paint_field::pattern::live::grown(g).is_some()))
    }

    /// How far the patterns still growing are toward the steps they print at: (steps, of), over
    /// them all.
    pub fn patterns_progress(&self) -> (u64, u64) {
        let pending = self.paint.iter().chain(&self.excluded_paint).flatten().flat_map(|p| p.program.patterns().filter(|g| !g.done()).map(fab_paint_field::pattern::live::progress).collect::<Vec<_>>());
        pending.fold((0, 0), |(a, b), (s, o)| (a + s as u64, b + o as u64))
    }

    pub fn placed_paint(&self, i: usize) -> Option<&Arc<PartPaint>> {
        let paint = if i < self.plate.parts.len() { self.paint.get(i) }
        else { self.excluded_paint.get(i - self.plate.parts.len()) };
        paint.and_then(Option::as_ref)
    }

    pub fn placed_features(&self, i: usize) -> Option<&Arc<Vec<crate::paint::Feature>>> {
        if i < self.plate.parts.len() { self.features.get(i) }
        else { self.excluded_features.get(i - self.plate.parts.len()) }
    }

    /// Placed part `i`'s force study (model frame), printed parts first, then excluded ones.
    pub fn placed_study(&self, i: usize) -> Option<&Arc<crate::study::Study>> {
        let s = if i < self.plate.parts.len() { self.studies.get(i) } else { self.excluded_studies.get(i - self.plate.parts.len()) };
        s.and_then(Option::as_ref)
    }

    pub fn blocking_issues(&self) -> usize {
        self.reports.iter().filter(|r| r.blocking()).count()
    }

    /// The plate's report with an error for each bond whose bends were measured and could not
    /// be ([`Mech::measure_flexes`], after the build): the failure's own text, at the flexible
    /// part. True when it changed.
    pub fn add_bend_issues(&mut self) -> bool {
        let mut report = (*self.printability).clone();
        let before = report.issues.len();
        for m in &self.mech {
            let Some(Err(f)) = m.flexes() else { continue };
            let message = f.to_string();
            if report.issues.iter().any(|i| i.kind == BAD_BOND && i.message == message) {
                continue;
            }
            // the flexible part of the bond that failed
            let to = m.bond_calls.iter().position(|(id, _)| *id == f.id).and_then(|b| m.plan.bonds.get(b)).map(|b| b.to);
            let part = to.and_then(|to| m.names.get(to)).and_then(|n| self.objects.iter().find(|o| o.name == *n)).and_then(|o| o.part).and_then(|p| self.plate.parts.get(p));
            let b = part.map(|p| p.bounds());
            let (min, max) = b.map_or(([0.0; 3], [0.0; 3]), |b| (b.min, b.max));
            report.issues.push(fab_printability::Issue {
                kind: BAD_BOND,
                severity: fab_printability::Severity::Error,
                object: part.map(|p| p.object.clone()),
                at_mm: std::array::from_fn(|k| 0.5 * (min[k] + max[k])),
                footprint: fab_printability::Footprint { min: [min[0], min[1]], max: [max[0], max[1]] },
                layer: None,
                layer_to: None,
                measure: 0.0,
                message,
                hint: "Print refuses the plate until the bond is fixed in its script.".into(),
                fix: None,
                area_mm2: 0.0,
                lowest_z: min[2],
                highest_z: max[2],
                flags: 0,
            });
        }
        if report.issues.len() == before {
            return false;
        }
        self.printability = Arc::new(report);
        true
    }
}

/// The report's kind for a bond whose bends cannot be measured ([`Evaluated::add_bend_issues`]).
pub const BAD_BOND: &str = "bad_bond";

#[derive(Clone, Debug)]
struct Placement {
    at: Option<[f64; 2]>,
    z: f64,
    /// Degrees about the printer's X, Y and Z (applied X, then Y, then Z) about the part's
    /// model origin.
    rotate: [f64; 3],
    /// Factors along the printer's X, Y and Z of the unturned part, about its model origin
    /// (before the turn).
    scale: [f64; 3],
    drop: bool,
}

/// What the last evaluation built for one instance, for the inspection tools.
#[derive(Clone)]
struct Last {
    graph: Arc<Graph>,
    nodes: Vec<NodeId>,
    /// Per solid: `instance/solid`.
    solids: Vec<String>,
    /// Per solid: its name in the script (`solid`).
    ids: Vec<String>,
    /// Writable segment references for direct Path profiles, by solid index.
    sides: HashMap<usize, Vec<Option<String>>>,
}

/// A field and its key, with the node it is lowered from.
type SolidField = (NodeId, Arc<makepad_csg_graph::SdfShape>, [u8; 32]);
/// A placed solid's mesh and its field; one of them may be missing.
type SolidMesh = (Option<Arc<TriMesh>>, Option<SolidField>);

/// The instance whose solids are being placed, as built.
#[derive(Clone, Copy)]
struct InstanceSite<'a> {
    c: &'a Compiled,
    /// The instance's index in `c`.
    ii: usize,
    inst: &'a crate::program::Instance,
    mapped: &'a Mapped,
    graph: &'a Arc<Graph>,
    /// Per solid.
    nodes: &'a [NodeId],
    emitted: &'a HashMap<&'a str, &'a crate::program::Emitted>,
    /// The solids the script fuses on purpose.
    fused_pairs: &'a [(usize, usize)],
    /// The index of its first solid's [`ObjectInfo`].
    base: usize,
}

/// The build failure of the solid `id`, told at the statement that made the failing node.
fn build_failure(p: &Program, file: &str, id: usize, f: makepad_csg_graph::Failure) -> Failure {
    // The failing node's solid (the innermost one that owns it), else the placed one.
    // (a placed body's step sits under its placement)
    let placed_on = |n: NodeId| matches!(&p.graph.node(n).op, makepad_csg_graph::Op::Brep { op: makepad_csg_graph::BrepOp::Place { .. }, inputs } if inputs.first() == Some(&f.node));
    let owner = p.solids.iter().position(|s| s.node == f.node || placed_on(s.node)).unwrap_or(id);
    let s = &p.solids[owner];
    let (line, col) = s.loc.unwrap_or((1, 1));
    // A lost selector says which statement and what it can do next.
    let message = match f.lost {
        Some(_) => {
            let (op, kind, verb) = lost_words(s.proto);
            let why = f.message.strip_prefix(&format!("{op}: ")).unwrap_or(&f.message);
            format!("`{}`'s {op} lost its {kind} ({why}): pick the {kind} it should {verb}, or name a new selector", s.id)
        }
        None => f.message,
    };
    Failure { lost: f.lost, file: file.to_string(), line, col, id: s.id.clone(), op: s.proto.to_string(), message }
}

/// Instance-wide results kept through placement and partitioning.
struct MeshBuild {
    objects: Vec<ObjectInfo>,
    built: Vec<Last>,
    mechs: Vec<Mech>,
    expects: Vec<crate::expect::Judged>,
    pending_clay_tier3: Vec<crate::clay_regen::PendingTier3>,
    warnings: Vec<String>,
    colors: Vec<fab_plate::PrintColor>,
}

/// These arrays stay in placement order until the printed/excluded split.
#[derive(Default)]
struct PlacementMeshes {
    parts: Vec<Part>,
    render: Vec<RenderMesh>,
    handles: Vec<PartHandles>,
    printed: Vec<bool>,
    visible: Vec<bool>,
    links: Vec<Option<String>>,
    named: Vec<Option<(String, [[f64; 4]; 3])>>,
    inserts: Vec<Option<fab_plate::Insert>>,
    /// Per plate part: its instance and solid.
    part_src: Vec<(usize, usize)>,
    /// Per plate part: the body its display mesh follows the view from.
    part_shapes: Vec<Option<ViewShape>>,
    part_colors: Vec<String>,
}

#[derive(Default)]
struct InstanceMeshes {
    meshes: PlacementMeshes,
    placements: BTreeMap<String, Placement>,
    /// Per plate part: its object (the group it moves and drops with).
    part_group: Vec<String>,
    attached: Vec<bool>,
    /// Per plate part: its distance field (a part that is one SDF solid), model frame.
    part_fields: Vec<Option<SolidField>>,
    /// Per plate part made from a field: its solid's volume in the field's frame, once the
    /// drag is over.
    part_volumes: Vec<Option<FieldVolume>>,
    part_rests: Vec<Option<(Arc<makepad_csg_graph::SdfShape>, [u8; 32])>>,
    part_solids: Vec<Option<Arc<makepad_csg_graph::SdfShape>>>,
    /// The parts that print, so far.
    printable_count: usize,
}

struct LaidOutPlate {
    meshes: PlacementMeshes,
    model_to_plate: Vec<[[f64; 4]; 3]>,
    frames: Vec<PartFrame>,
    fields: Vec<Option<PartField>>,
    paint: Vec<Option<Arc<PartPaint>>>,
    gap: f64,
    by_object: bool,
}

struct PartitionedPlate {
    plate: Plate,
    render: Vec<RenderMesh>,
    handles: Vec<PartHandles>,
    model_to_plate: Vec<[[f64; 4]; 3]>,
    frames: Vec<PartFrame>,
    fields: Vec<Option<PartField>>,
    paint: Vec<Option<Arc<PartPaint>>>,
    features: Vec<Arc<Vec<crate::paint::Feature>>>,
    studies: Vec<Option<Arc<crate::study::Study>>>,
    part_src: Vec<(usize, usize)>,
    kept_shapes: Vec<Option<ViewShape>>,
    excluded_fields: Vec<Option<PartField>>,
    excluded_paint: Vec<Option<Arc<PartPaint>>>,
    excluded_features: Vec<Arc<Vec<crate::paint::Feature>>>,
    excluded_studies: Vec<Option<Arc<crate::study::Study>>>,
    excluded_src: Vec<(usize, usize)>,
    excluded_shapes: Vec<Option<ViewShape>>,
    part_colors: Vec<String>,
    hands: Vec<Vec<[f64; 3]>>,
    weaves: Vec<crate::weave::WeavePart>,
    changes: Vec<PartChange>,
    last_parts: Vec<(String, PartFrame, Option<[u8; 32]>, u64)>,
    reports: Vec<PartReport>,
    gap: f64,
    by_object: bool,
}

/// Qualify direct Path children with the identifier written in the builder's sketch field.
fn written_sides(p: &Program) -> HashMap<usize, Vec<Option<String>>> {
    use makepad_model_script::lang::{edit, protos};
    use makepad_script::syntax::Kind;
    let syn = &p.names.syntax;
    p.solids.iter().enumerate().filter_map(|(index, solid)| {
        if !solid.sides.iter().any(Option::is_some) {
            return None;
        }
        let call = edit::part_call(p, solid).ok()?;
        let at = edit::call_fields(syn, &call, protos::proto(solid.proto)?).into_iter().find(|(k, _)| k == "sketch")?.1;
        let value = syn.node(at.loc())?;
        let profile = value.ident().filter(|id| !id.contains('.'))?;
        // A pick is written at the document level. A fn may read a document Path,
        // or a parameter with that same name supplied by a different caller.
        let mut loc = call;
        while let Some(parent) = loc.parent().filter(|l| !l.0.is_empty()) {
            let local = match &syn.node(&parent)?.kind {
                Kind::Fn { params, .. } => params.iter().any(|q| q.name == profile),
                Kind::For { binding, .. } => p.source()[binding.clone()].split(|c: char| !c.is_alphanumeric() && c != '_').any(|n| n == profile),
                Kind::Block(block) => block.stmts[..*loc.0.last()?].iter().any(|stmt| {
                    matches!(&stmt.kind, Kind::Let { names, .. } if names.iter().any(|n| n == profile))
                }),
                _ => false,
            };
            if local {
                return None;
            }
            loc = parent;
        }
        let names = (0..solid.sides.len()).map(|i| solid.side_name(i).map(|name| format!("{profile}.{name}"))).collect();
        Some((index, names))
    }).collect()
}

/// An [`Evaluator`]'s last build as its inspection tools see it ([`Evaluator::inspected`]).
pub struct Inspected(Option<Vec<Last>>);

/// Says why work must stop for memory (the app's budget), or nothing.
pub type MemoryGuard = std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>;

struct CachedPartMesh {
    src: std::sync::Weak<TriMesh>,
    print: PartMesh,
    render: RenderMesh,
    open_edges: usize,
}

pub struct Evaluator {
    modelling: crate::Modelling,
    /// True when `self.graph.brep` is the process's shared B-rep worker (`Evaluator::new`),
    /// enabling `draft_mesh_recipe` to bypass full hand-out checks during transient previews.
    uses_shared_brep: bool,
    committed: Vec<makepad_csg_graph::Key>,
    /// Says why an evaluation must stop for memory: a mesh in progress ends at its next check,
    /// and the evaluation fails with this reason.
    pub memory_guard: Option<MemoryGuard>,
    pub machine: Machine,
    /// What joints are sized for (nozzle, layer, material).
    pub profile: makepad_csg_mech::Profile,
    pub materials: fab_printability::Materials,
    /// The print colours on the printer (material colours, job tools), from the app's
    /// colour mapping.
    pub mapped: Arc<Mapped>,
    pub colour_mode: fab_plate::ColourMode,
    /// An unlinked viewport can still have a saved loadout for print calculations.
    pub printer_linked: bool,
    /// The calibrated filament sets kept ([`crate::colour_sets`]): what pictures print with.
    pub calibrated: Arc<crate::colour_sets::Sets>,
    /// A live drag's draft: that instance's SDF fields and shell cavities mesh at this many
    /// times their cell (2 is eight times fewer cells); every other instance, and every
    /// committed evaluation, at their cell (so their meshes stay cached).
    pub draft: Option<(String, f64)>,
    /// When true, even live drag drafts run full-plate printability/overhang analysis (needed
    /// only when the Overhangs overlay is active).
    pub draft_printability: bool,
    /// Mesh the parts made from a distance field too (Mesh shading, an export). Otherwise a
    /// field part is laid out, checked, sliced and drawn from its field alone: no mesh.
    pub mesh_fields: bool,
    /// Build for a still picture (the plates list's): every instance meshes at
    /// [`PICTURE_DRAFT`].
    pub picture: bool,
    /// A grown pattern's state at its steps before the build ends (a slice, a test, a picture);
    /// else the latest its simulation has, which runs on in [`fab_paint_field::pattern::live::work`]
    /// while the views follow it ([`Evaluated::patterns_pending`]).
    pub patterns_wait: bool,
    /// Evaluations run so far.
    pub evaluations: u64,
    /// A hold the job running the next build puts on it, taken by that build: a build for
    /// another job drops it unrun.
    pub gate: Option<BuildGate>,
    /// The tolerance a slice keeps to an exact part's surface (mm): the job's `resolution`.
    pub print_chord: f64,
    /// What the job prints round the parts: the layout keeps it where their nozzles reach.
    pub rim: Rim,
    /// How the view shows the parts ([`Self::set_view_chord`], [`Self::set_view_meshes`]).
    view: View,
    graph: makepad_csg_graph::Evaluator,
    last: Option<Vec<Last>>,
    generated: crate::generated::Cache,
    complete: bool,
    /// The program paired with the most recent successful evaluation.
    evaluated: Option<Compiled>,
    /// The previous evaluation's parts, by solid id: their frames and, a field part, its key.
    last_parts: Vec<(String, PartFrame, Option<[u8; 32]>, u64)>,
    /// Cached welded `(PartMesh, RenderMesh, open_edges)` keyed by `Arc<TriMesh>` address
    /// (verified with `Weak::upgrade` + `Arc::ptr_eq`), eliminating redundant welding and
    /// open-edge scans on unchanged parts across multi-part plates.
    part_cache: HashMap<usize, CachedPartMesh>,
    /// Cached model-space bounds of B-rep nodes by canonical step key, avoiding MPSC round-trips
    /// for unchanged sub-solids on multi-part plates.
    brep_bounds_cache: HashMap<makepad_csg_graph::Key, ([f64; 3], [f64; 3])>,
    /// Cached model-frame intersection seams of merged B-rep bodies by `(object, body_key)`.
    seam_cache: HashMap<(String, makepad_csg_graph::Key), Option<EvaluatedSeam>>,
    /// Whether unplaced (`at: None`) objects dynamically shelf-pack on every build (true in Print
    /// mode, CLI, and tests; false in Design mode where unplaced objects keep their frozen origin
    /// coordinates instead of shifting when other parts change size).
    auto_arrange: bool,
    /// Frozen model-origin XY coordinates for unplaced (`at: None`) object groups while
    /// `auto_arrange` is false, updated whenever `auto_arrange` packs them so toggling
    /// Print -> Design preserves exact positions without a jump.
    frozen_slots: BTreeMap<String, [f64; 2]>,
    /// The B-rep parts' clay as last built: an edit of the body moves it with its face
    /// instead of baking the strokes anew ([`crate::clay_regen::evaluate_brep_clay`]).
    clay_regen: crate::clay_regen::ClayRegenCache,
}

/// The draft a still picture's build meshes at ([`Evaluator::picture`]): twice the fields' and
/// shells' cells and the exact bodies' chord, still finer than a picture's pixel.
pub const PICTURE_DRAFT: f64 = 2.0;

/// How far past its solid a field part's box may reach where its proof closes (mm): it always
/// holds the solid.
pub const EXTENT_TOL: f64 = 0.01;

/// The extents proven so far ([`makepad_csg_sdf::shape_bounds`]), by shape key and linear map:
/// every evaluator's and the live slicer's ([`field_extent`]). A proof runs once per shape and
/// map, whoever asks first (a live drag's last value is its commit's shape); one asked while
/// it runs waits for it. The [`PROVEN_KEEP`] latest used are kept.
static PROVEN: std::sync::Mutex<Option<Proven>> = std::sync::Mutex::new(None);

/// Extents kept in [`PROVEN`] (each a few hundred bytes).
const PROVEN_KEEP: usize = 256;

type ProvenKey = ([u8; 32], [u64; 9]);

/// The field volumes read so far ([`crate::field_volume::field_volume`]), by shape key and cell,
/// with when each was last used: a field's volume is read once, whoever asks first. The
/// [`PROVEN_KEEP`] latest used are kept.
static VOLUMES: std::sync::Mutex<Option<(HashMap<([u8; 32], u64), (f64, u64)>, u64)>> = std::sync::Mutex::new(None);

/// The volume of the solid of the shape keyed `key` in its own frame, read at `cell`, if it has
/// been read.
fn volume_known(key: [u8; 32], cell: f64) -> Option<f64> {
    let mut guard = VOLUMES.lock().unwrap();
    let (map, tick) = guard.get_or_insert_with(Default::default);
    *tick += 1;
    let tick = *tick;
    map.get_mut(&(key, cell.to_bits())).map(|e| {
        e.1 = tick;
        e.0
    })
}

/// The volume of `shape`'s solid (key `key`) in its own frame, read at `cell`.
fn volume_of(shape: &makepad_csg_graph::SdfShape, key: [u8; 32], cell: f64) -> f64 {
    let k = (key, cell.to_bits());
    if let Some(volume) = volume_known(key, cell) {
        return volume;
    }
    let volume = crate::field_volume::field_volume(&Arc::new(makepad_csg_sdf::Chunks::of_shape(shape)), shape.min, shape.max, cell, shape.lipschitz());
    let mut guard = VOLUMES.lock().unwrap();
    let (map, tick) = guard.get_or_insert_with(Default::default);
    *tick += 1;
    if !map.contains_key(&k) && map.len() >= PROVEN_KEEP {
        if let Some(old) = map.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| *k) {
            map.remove(&old);
        }
    }
    map.insert(k, (volume, *tick));
    volume
}

#[derive(Default)]
struct Proven {
    map: HashMap<ProvenKey, (Arc<Proof>, u64)>,
    tick: u64,
}

#[derive(Default)]
struct Proof {
    extent: std::sync::OnceLock<Option<Extent>>,
    bottom: std::sync::OnceLock<Option<makepad_csg_sdf::Bottom>>,
    /// The lowest z of the shape's tree box under the map ([`tree_low`]).
    tree_low: std::sync::OnceLock<f64>,
}

/// The shared proof cells for a shape and linear map.
fn proof(key: [u8; 32], l: &[[f64; 4]; 3]) -> Arc<Proof> {
    let k: ProvenKey = (key, std::array::from_fn(|i| l[i / 3][i % 3].to_bits()));
    {
        let mut guard = PROVEN.lock().unwrap();
        let p = guard.get_or_insert_with(Proven::default);
        p.tick += 1;
        let tick = p.tick;
        if !p.map.contains_key(&k) && p.map.len() >= PROVEN_KEEP {
            if let Some(old) = p.map.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| *k) {
                p.map.remove(&old);
            }
        }
        let e = p.map.entry(k).or_insert_with(|| (Arc::new(Proof::default()), tick));
        e.1 = tick;
        e.0.clone()
    }
}

/// The shapes proven last ([`RECENT_KEEP`] of them), with their maps and extents: a new shape's
/// proof keeps each side of theirs that none of its differences reaches (an edit re-proves only
/// the sides it can move).
static RECENT: std::sync::Mutex<Vec<([u64; 9], Arc<makepad_csg_graph::SdfShape>, Extent)>> = std::sync::Mutex::new(Vec::new());

/// Shapes kept in [`RECENT`]: a part's last few edits and the plate's other parts.
const RECENT_KEEP: usize = 8;

/// The extent linear map `l` takes the solid of `shape` (key `key`) into, proven once, each side
/// an earlier shape's where no difference from it reaches the side
/// ([`makepad_csg_sdf::shape_bounds_after`]).
fn proven_extent(shape: &makepad_csg_graph::SdfShape, key: [u8; 32], l: &[[f64; 4]; 3]) -> Option<Extent> {
    proven(&proof(key, l).extent, || {
        let map: [u64; 9] = std::array::from_fn(|i| l[i / 3][i % 3].to_bits());
        let recent: Vec<(Arc<makepad_csg_graph::SdfShape>, Extent)> = RECENT.lock().unwrap().iter().filter(|(m, _, _)| *m == map).map(|(_, s, e)| (s.clone(), *e)).collect();
        let before: Vec<(&makepad_csg_graph::SdfShape, &Extent)> = recent.iter().rev().map(|(s, e)| (&**s, e)).collect();
        let e = makepad_csg_sdf::shape_bounds_after(shape, l, EXTENT_TOL, &before)?;
        if makepad_csg_math::thread_pool::cancelled() {
            return Some(e);
        }
        let mut kept = RECENT.lock().unwrap();
        if kept.len() >= RECENT_KEEP {
            kept.remove(0);
        }
        kept.push((map, Arc::new(shape.clone()), e));
        Some(e)
    })
}

/// A field proof kept in `cell`, proven under the cancel of the job this thread works for: a
/// cancel (its, or the worker's own) stops its search ([`makepad_csg_math::thread_pool::cancelled`])
/// with a looser answer, given to the build that stops with it and never kept.
fn proven<T: Copy>(cell: &std::sync::OnceLock<T>, prove: impl FnOnce() -> T) -> T {
    use makepad_csg_math::thread_pool::{cancelled, with_cancel, CancelToken};
    if let Some(known) = cell.get() {
        return *known;
    }
    let token = makepad_jobs::current().map(|job| CancelToken::of_flag(job.cancel_flag()));
    let answer = match &token {
        Some(token) => with_cancel(token, prove),
        None => prove(),
    };
    if cancelled() || token.is_some_and(|t| t.is_cancelled()) {
        return answer;
    }
    *cell.get_or_init(|| answer)
}

/// The extent `m` maps the solid of `shape` (key `key`) into, None when it holds nothing.
fn extent_of(shape: &makepad_csg_graph::SdfShape, key: [u8; 32], m: &[[f64; 4]; 3]) -> Option<Extent> {
    extent_by(m, &mut |l| proven_extent(shape, key, l))
}

/// Rest-only shapes do not use the other five extent sides. Keep the same canonical frame
/// and arithmetic as `extent_by`; a turn that maps another side to the bottom still uses
/// the full extent, whose witness for that side can depend on the other sides.
fn bottom_of(shape: &makepad_csg_graph::SdfShape, key: [u8; 32], m: &[[f64; 4]; 3]) -> Option<makepad_csg_sdf::Bottom> {
    let l = linear(m);
    let (l, scale) = if let Some(axes) = axis_map(&affine_mul(&l, &FROM_PRINTER)) {
        let (axis, scale) = axes[2];
        if axis != 2 || scale <= 0.0 {
            let e = extent_of(shape, key, m)?;
            return Some(makepad_csg_sdf::Bottom { bound: e.min[2], witness: e.found.map(|f| f.0[2]), work: e.work[0][2] });
        }
        (TO_PRINTER, scale)
    } else {
        (l, 1.0)
    };
    let cell = proof(key, &l);
    let bottom = if let Some(extent) = cell.extent.get() {
        extent.map(|e| makepad_csg_sdf::Bottom { bound: e.min[2], witness: e.found.map(|f| f.0[2]), work: e.work[0][2] })
    } else {
        proven(&cell.bottom, || makepad_csg_sdf::shape_bottom(shape, &l, EXTENT_TOL))
    }?;
    Some(makepad_csg_sdf::Bottom { bound: m[2][3] + scale * bottom.bound, witness: bottom.witness.map(|w| m[2][3] + scale * w), work: bottom.work })
}

/// The lowest z `m` maps `shape`'s tree box to ([`makepad_csg_sdf::tight_bounds`]; the shape's
/// box for a tree without one): no solid point of it lies below. No field read.
fn tree_low(shape: &makepad_csg_graph::SdfShape, key: [u8; 32], m: &[[f64; 4]; 3]) -> f64 {
    let l = linear(m);
    let low = *proof(key, &l).tree_low.get_or_init(|| {
        let (min, max) = makepad_csg_sdf::tight_bounds(&shape.root).unwrap_or((shape.min, shape.max));
        (0..3).map(|k| l[2][k] * if l[2][k] >= 0.0 { min[k] } else { max[k] }).sum()
    });
    low + m[2][3]
}

/// The box `m` maps the solid of `shape` (key `key`) into, None when it holds nothing: the box
/// the layout places a field part by and the slicer slices it over (`PartField::bounds` with `m`
/// its `to_part`), from the same proofs.
pub fn field_extent(shape: &makepad_csg_graph::SdfShape, key: [u8; 32], m: &[[f64; 4]; 3]) -> Option<Bounds> {
    extent_of(shape, key, m).map(|e| Bounds { min: e.min, max: e.max })
}

/// The extent `m` maps a solid into, from `search` (the extent under a linear map, no offset).
fn extent_by(m: &[[f64; 4]; 3], search: &mut dyn FnMut(&[[f64; 4]; 3]) -> Option<Extent>) -> Option<Extent> {
    let l = linear(m);
    // Axes swapped and flipped under one scale from the printer frame's (the model frame, quarter
    // turns): the printer-frame extent, its sides moved along, exactly. One search per shape,
    // and its bottom (proven first) the printer's.
    if let Some(axes) = axis_map(&affine_mul(&l, &FROM_PRINTER)) {
        let e = search(&TO_PRINTER)?;
        let map = |(lo, hi): ([f64; 3], [f64; 3])| -> ([f64; 3], [f64; 3]) {
            (
                std::array::from_fn(|i| { let (j, k) = axes[i]; m[i][3] + if k > 0.0 { k * lo[j] } else { k * hi[j] } }),
                std::array::from_fn(|i| { let (j, k) = axes[i]; m[i][3] + if k > 0.0 { k * hi[j] } else { k * lo[j] } }),
            )
        };
        let (min, max) = map((e.min, e.max));
        let work = std::array::from_fn(|side| std::array::from_fn(|i| {
            let (j, k) = axes[i];
            e.work[if k > 0.0 { side } else { 1 - side }][j]
        }));
        return Some(Extent { min, max, found: e.found.map(map), work, proofs: e.proofs });
    }
    let shift = |p: [f64; 3]| -> [f64; 3] { std::array::from_fn(|i| p[i] + m[i][3]) };
    search(&l).map(|e| Extent { min: shift(e.min), max: shift(e.max), found: e.found.map(|(a, b)| (shift(a), shift(b))), work: e.work, proofs: e.proofs })
}

/// `m`'s linear part (no offset).
fn linear(m: &[[f64; 4]; 3]) -> [[f64; 4]; 3] {
    [[m[0][0], m[0][1], m[0][2], 0.0], [m[1][0], m[1][1], m[1][2], 0.0], [m[2][0], m[2][1], m[2][2], 0.0]]
}

/// Per row of `m`'s linear part, the one axis it reads and its factor, when `m` swaps and flips
/// axes under one scale (entries a trillionth of the largest count as zero: a quarter turn's
/// cosine); None for any other map.
fn axis_map(m: &[[f64; 4]; 3]) -> Option<[(usize, f64); 3]> {
    let big = (0..9).map(|i| m[i / 3][i % 3].abs()).fold(0.0, f64::max);
    if big == 0.0 { return None; }
    let mut used = [false; 3];
    let mut axes = [(0, 0.0); 3];
    for (i, row) in m.iter().enumerate() {
        let mut found = None;
        for j in 0..3 {
            if row[j].abs() > big * 1e-12 {
                if found.is_some() || used[j] { return None; }
                found = Some((j, row[j]));
            }
        }
        let (j, k) = found?;
        if (k.abs() - big).abs() > big * 1e-12 { return None; }
        used[j] = true;
        axes[i] = (j, k.signum() * big);
    }
    Some(axes)
}

/// The model frame (Y up) to the printer frame (Z up): `printer = (x, -z, y)`.
const TO_PRINTER: [[f64; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.0]];

/// [`TO_PRINTER`]'s inverse: `model = (x, z, -y)`.
const FROM_PRINTER: [[f64; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0]];

/// An exact part's display mesh: `m` (model frame) placed by `frame` (model to plate), with its
/// per-corner normals turned along.
fn append_placed_render(rm: &mut RenderMesh, m: &TriMesh, frame: &[[f64; 4]; 3]) {
    let normals = match m.exact_normals() {
        Some(normals) => normals.iter().map(|n| [n.x, n.y, n.z]).collect(),
        None => corner_normals(m),
    };
    let a = [
        [frame[0][0], frame[0][1], frame[0][2]],
        [frame[1][0], frame[1][1], frame[1][2]],
        [frame[2][0], frame[2][1], frame[2][2]],
    ];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    let flip = det < 0.0;
    let cof = [
        [
            a[1][1] * a[2][2] - a[1][2] * a[2][1],
            a[1][2] * a[2][0] - a[1][0] * a[2][2],
            a[1][0] * a[2][1] - a[1][1] * a[2][0],
        ],
        [
            a[0][2] * a[2][1] - a[0][1] * a[2][2],
            a[0][0] * a[2][2] - a[0][2] * a[2][0],
            a[0][1] * a[2][0] - a[0][0] * a[2][1],
        ],
        [
            a[0][1] * a[1][2] - a[0][2] * a[1][1],
            a[0][2] * a[1][0] - a[0][0] * a[1][2],
            a[0][0] * a[1][1] - a[0][1] * a[1][0],
        ],
    ];
    let sign = if flip { -1.0 } else { 1.0 };
    let at = |v: [f64; 3]| -> [f32; 3] {
        std::array::from_fn(|r| (frame[r][0] * v[0] + frame[r][1] * v[1] + frame[r][2] * v[2] + frame[r][3]) as f32)
    };
    let turn = |n: [f64; 3]| -> [f32; 3] {
        let t: [f64; 3] = std::array::from_fn(|r| (cof[r][0] * n[0] + cof[r][1] * n[1] + cof[r][2] * n[2]) * sign);
        let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        std::array::from_fn(|r| if l > 0.0 { (t[r] / l) as f32 } else { 0.0 })
    };
    let order = if flip { [0usize, 2, 1] } else { [0, 1, 2] };
    for (i, t) in m.triangles.iter().enumerate() {
        for &k in &order {
            let v = m.vertices[t[k] as usize];
            rm.indices.push(rm.positions.len() as u32);
            rm.positions.push(at([v.x, v.y, v.z]));
            rm.normals.push(turn(normals[i * 3 + k]));
        }
    }
}

fn placed_render(m: &TriMesh, frame: &[[f64; 4]; 3]) -> RenderMesh {
    let mut rm = RenderMesh::default();
    append_placed_render(&mut rm, m, frame);
    rm
}

fn brep_has_tags(g: &Graph, id: NodeId) -> bool {
    let mut stack = vec![id];
    let mut seen = std::collections::HashSet::new();
    while let Some(n) = stack.pop() {
        if !seen.insert(n) {
            continue;
        }
        let op = &g.node(n).op;
        if matches!(op, makepad_csg_graph::Op::Tag { .. }) {
            return true;
        }
        stack.extend(op.inputs());
    }
    false
}

/// Fallback normals for meshes without exact normals.
/// Each corner averages the faces round its vertex that bend
/// less than 30 degrees from its own face (creases stay sharp), each weighted by its
/// angle at the vertex. A flat face keeps its own normal at a vertex where it spans at
/// least a half-plane round it (its straight edge along a fillet, a chamfer): the true
/// surface there is the plane, and the fillet's first chord would otherwise tilt the
/// face's big triangles in saw-tooth shading across it.
fn corner_normals(m: &TriMesh) -> Vec<[f64; 3]> {
    let unit = |n: makepad_csg_math::Vec3d| {
        let l = n.length();
        if l > 1e-30 { [n.x / l, n.y / l, n.z / l] } else { [0.0; 3] }
    };
    let face: Vec<[f64; 3]> = m
        .triangles
        .iter()
        .map(|t| {
            let (a, b, c) = (m.vertices[t[0] as usize], m.vertices[t[1] as usize], m.vertices[t[2] as usize]);
            unit((b - a).cross(c - a))
        })
        .collect();
    // the triangle's angle at its corner k
    let corner_angle = |t: &[u32; 3], k: usize| {
        let p = m.vertices[t[k] as usize];
        let (e1, e2) = (m.vertices[t[(k + 1) % 3] as usize] - p, m.vertices[t[(k + 2) % 3] as usize] - p);
        let d = e1.length() * e2.length();
        if d > 1e-30 { (e1.dot(e2) / d).clamp(-1.0, 1.0).acos() } else { 0.0 }
    };
    let mut around: Vec<Vec<(u32, u8)>> = vec![Vec::new(); m.vertices.len()];
    for (i, t) in m.triangles.iter().enumerate() {
        for (k, v) in t.iter().enumerate() {
            around[*v as usize].push((i as u32, k as u8));
        }
    }
    let cos = 30f64.to_radians().cos();
    let flat = 0.5f64.to_radians().cos();
    let half_plane = std::f64::consts::PI * 0.98;
    let mut out = Vec::with_capacity(m.triangles.len() * 3);
    for (i, t) in m.triangles.iter().enumerate() {
        let own = face[i];
        for v in t {
            let mut sum = [0.0; 3];
            let mut coplanar = 0.0;
            for &(j, k) in &around[*v as usize] {
                let n = face[j as usize];
                let c = own[0] * n[0] + own[1] * n[1] + own[2] * n[2];
                if c >= cos {
                    let w = corner_angle(&m.triangles[j as usize], k as usize);
                    sum = [sum[0] + n[0] * w, sum[1] + n[1] * w, sum[2] + n[2] * w];
                    if c >= flat {
                        coplanar += w;
                    }
                }
            }
            if coplanar >= half_plane {
                out.push(own);
                continue;
            }
            let l = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
            out.push(if l > 0.0 { [sum[0] / l, sum[1] / l, sum[2] / l] } else { own });
        }
    }
    out
}

fn mesh_bounds(m: &TriMesh) -> Option<([f64; 3], [f64; 3])> {
    if m.triangles.is_empty() {
        return None;
    }
    let b = m.bounding_box();
    Some(([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]))
}

/// Solid `i`'s own placement as built, its `at` (mm), `rotate` (degrees) and `scale`; none when
/// it has none (a mesh's or an exact body's alike).
pub fn own_placement(p: &Program, i: usize) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    use makepad_csg_graph::{BrepOp, Op};
    match &p.graph.node(p.solids[i].node).op {
        Op::Transform { at, rotate, scale, .. } | Op::Brep { op: BrepOp::Place { at, rotate, scale }, .. } => Some((*at, *rotate, *scale)),
        _ => None,
    }
}

fn mat4(a: &[[f64; 4]; 3]) -> [[f64; 4]; 4] {
    [a[0], a[1], a[2], [0.0, 0.0, 0.0, 1.0]]
}

/// The plate's layer height (mm): its own setting, else the `layer_height` option's default.
fn layer_height(settings: &[(String, String)]) -> f64 {
    let own = settings.iter().rev().find(|(k, _)| k == "layer_height").and_then(|(_, v)| v.trim().trim_end_matches("mm").trim().parse().ok());
    own.or_else(|| makepad_fab_settings::options::options().get("layer_height").and_then(|d| d.default.parse().ok())).filter(|h: &f64| *h > 0.0).expect("a positive layer height")
}

/// The tolerance a slice keeps to an exact part's surface (mm) when the job names none: the
/// `resolution` option's default.
pub fn default_print_chord() -> f64 {
    makepad_fab_settings::options::options().get("resolution").and_then(|d| d.default.parse().ok()).filter(|r: &f64| *r > 0.0).expect("the resolution option has a positive default")
}

/// The step keys of the exact bodies an evaluation of `c` reads, where `head` is the plate's build
/// as it is: the engine holding every one, the evaluation builds no body. None when that is not
/// known before it builds, or there is no body to ask for: a part that is not exact bodies alone
/// (or whose joints are sized from its meshes) and is changed from `head` builds meshes of its own.
/// An unchanged one reads what the head's build made.
pub fn exact_keys(c: &Compiled, head: &Compiled) -> Option<Vec<makepad_csg_graph::Key>> {
    let solids = |p: &Program| p.solids.iter().map(|s| p.graph.node(s.node).key).collect::<Vec<_>>();
    let mut keys = Vec::new();
    for inst in &c.instances {
        let p = &inst.script.program;
        if !crate::mech::jointed(p) && p.solids.iter().all(|s| matches!(p.graph.node(s.node).op, makepad_csg_graph::Op::Brep { .. })) {
            keys.extend(p.solids.iter().flat_map(|s| makepad_csg_graph::eval::brep_steps(&p.graph, s.node)).map(|step| step.key));
        } else if head.instance(&inst.name).is_none_or(|h| solids(&h.script.program) != solids(p)) {
            return None;
        }
    }
    (!keys.is_empty()).then_some(keys)
}

/// Give the worker the exact steps of the build on the bed. An empty bed releases its keys.
pub fn keep_exact_bodies(compiled: Option<&Compiled>, modelling: crate::Modelling) {
    let mut keys = std::collections::HashSet::new();
    for inst in compiled.into_iter().flat_map(|c| &c.instances) {
        let p = &inst.script.program;
        // Visit the results first. Their recipes already include the solids they were made from.
        for s in p.solids.iter().rev() {
            let node = p.graph.node(s.node);
            if matches!(node.op, makepad_csg_graph::Op::Brep { .. }) && !keys.contains(&node.key) {
                keys.extend(makepad_csg_graph::eval::brep_steps(&p.graph, s.node).into_iter().map(|step| step.key));
            }
        }
    }
    makepad_csg_brep_model::engine_for(modelling).keep(keys.into_iter().collect());
}

/// An exact part's slicer mesh at `chord` (mm), cut from the engine's body of the part when a
/// slice asks.
fn print_mesh(steps: Vec<makepad_csg_graph::BrepStep>, m: [[f64; 4]; 3], chord: f64, modelling: crate::Modelling) -> fab_plate::PrintMesh {
    fab_plate::PrintMesh(Arc::new(move || {
        let tri = makepad_csg_brep_model::engine_for(modelling).mesh(steps.clone(), chord, None).map_err(|f| f.message)?;
        let at = |v: &makepad_csg_math::Vec3d, r: &[f64; 4]| r[0] * v.x + r[1] * v.y + r[2] * v.z + r[3];
        Ok(PartMesh {
            positions: tri.vertices.iter().map(|v| [at(v, &m[0]), at(v, &m[1]), at(v, &m[2])]).collect(),
            triangles: tri.triangles.clone(),
        })
    }))
}

const IDENTITY3: [[f64; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// The frame a STEP export writes its parts in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportFrame {
    /// The model's frame (mm, Y up): each part where its script builds it.
    #[default]
    Model,
    /// The plate's frame (printer mm, Z up): each part as laid out, as STL and 3MF write it.
    Plate,
}

/// What [`Evaluator::export_step`] wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct StepExportResult {
    /// The exchange (ISO 10303-21).
    pub text: String,
    /// The parts written ([`Part::object`]), in plate order.
    pub exported_parts: Vec<String>,
    /// The parts left out because they are no exact B-rep body (a mesh or a distance field).
    pub skipped_non_brep: Vec<String>,
}

/// A row-major 3×4 `p' = m * p` as the column-major 4×4 a STEP placement takes: the images of
/// X, Y and Z, then the origin, each with its homogeneous entry last.
fn column_major(m: &[[f64; 4]; 3]) -> [[f64; 4]; 4] {
    std::array::from_fn(|col| [m[0][col], m[1][col], m[2][col], if col == 3 { 1.0 } else { 0.0 }])
}

impl Evaluator {
    /// The plate's exact B-rep parts as one STEP assembly, a product per part: every printed
    /// part, or the one `object` names (its object id, its bare object name or its display
    /// name). In [`ExportFrame::Plate`] each part is placed as the plate lays it out (a scale
    /// is written into the body); in [`ExportFrame::Model`] it stays where its script builds
    /// it. Colours are the ones the parts show in. A mesh or distance-field part is never
    /// written as facets: it is listed in `skipped_non_brep`, and an export with no exact part
    /// at all is refused with what to do about it. `cancelled` is polled.
    pub fn export_step(
        &mut self,
        _compiled: &Compiled,
        ev: &Evaluated,
        object: Option<&str>,
        frame: ExportFrame,
        schema: makepad_csg_graph::StepSchema,
        file_name: &str,
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Result<StepExportResult, String> {
        let Some(engine) = self.graph.brep.clone() else {
            return Err("STEP export needs the exact B-rep engine, and this session has none".into());
        };
        let named = |part: &Part| {
            object.is_none_or(|o| part.object == o || part.name == o || crate::program::split_id(&part.object).is_some_and(|(_, bare)| bare == o))
        };
        let (mut parts, mut exported_parts, mut skipped_non_brep) = (Vec::new(), Vec::new(), Vec::new());
        for (i, part) in ev.plate.parts.iter().enumerate().filter(|(_, part)| named(part)) {
            let steps = match ev.shapes.get(i) {
                Some(Some(ViewShape::Exact(graph, node))) => makepad_csg_graph::eval::brep_steps(graph, *node),
                _ => Vec::new(),
            };
            if steps.is_empty() {
                skipped_non_brep.push(part.object.clone());
                continue;
            }
            let transform = match frame {
                ExportFrame::Model => column_major(&IDENTITY3),
                ExportFrame::Plate => column_major(ev.model_to_plate.get(i).unwrap_or(&TO_PRINTER)),
            };
            let rgb = ev.part_colors.get(i).map_or([part.color[0], part.color[1], part.color[2]], |name| shown_color(&ev.colors, &ev.mapped.inks, name));
            parts.push(makepad_csg_graph::StepExportPart {
                name: if part.name.trim().is_empty() { part.object.clone() } else { part.name.clone() },
                steps,
                transform,
                color: Some([rgb[0], rgb[1], rgb[2], part.color[3]]),
                layer: String::new(),
            });
            exported_parts.push(part.object.clone());
        }
        if parts.is_empty() {
            let list = |names: &[String]| names.iter().map(|n| format!("'{n}'")).collect::<Vec<_>>().join(", ");
            return Err(match object {
                Some(o) if skipped_non_brep.is_empty() => {
                    let all: Vec<String> = ev.plate.parts.iter().map(|p| p.object.clone()).collect();
                    format!("no plate part is named '{o}': the plate has {}", if all.is_empty() { "no parts".to_string() } else { list(&all) })
                }
                _ if skipped_non_brep.is_empty() => "the plate has no parts to export".to_string(),
                _ => format!(
                    "STEP export writes exact B-rep bodies only, and {} a mesh or distance-field part. Build it with the exact builders (m.brep.box, m.brep.cylinder, m.brep.extrude, ...) to export STEP, or export format stl, 3mf or obj instead.",
                    match skipped_non_brep.as_slice() {
                        [one] => format!("'{one}' is"),
                        many => format!("each of {} is", list(many)),
                    }
                ),
            });
        }
        let text = engine.export_step(&parts, file_name, schema, cancelled).map_err(|f| f.message)?;
        Ok(StepExportResult { text, exported_parts, skipped_non_brep })
    }

    pub fn new(machine: Machine, modelling: crate::Modelling) -> Evaluator {
        let mut e = Self::with_brep(machine, modelling, makepad_csg_brep_model::engine_for(modelling));
        e.uses_shared_brep = true;
        e
    }

    pub(super) fn with_brep(machine: Machine, modelling: crate::Modelling, engine: Arc<dyn makepad_csg_graph::BrepEngine>) -> Evaluator {
        let graph = makepad_csg_graph::Evaluator::with_brep(engine);
        Evaluator {
            modelling,
            uses_shared_brep: false,
            committed: Vec::new(),
            memory_guard: None,
            machine,
            profile: Default::default(),
            materials: Default::default(),
            mapped: Default::default(),
            colour_mode: Default::default(),
            printer_linked: true,
            calibrated: Default::default(),
            draft: None,
            draft_printability: false,
            mesh_fields: false,
            picture: false,
            patterns_wait: true,
            evaluations: 0,
            gate: None,
            print_chord: default_print_chord(),
            rim: Rim::default(),
            view: View { chord: graph.brep_chord, meshes: false },
            graph,
            last: None,
            last_parts: Vec::new(),
            generated: Default::default(),
            complete: false,
            evaluated: None,
            part_cache: HashMap::new(),
            brep_bounds_cache: HashMap::new(),
            seam_cache: HashMap::new(),
            auto_arrange: true,
            frozen_slots: BTreeMap::new(),
            clay_regen: Default::default(),
        }
    }

    pub fn modelling(&self) -> crate::Modelling {
        self.modelling
    }

    pub fn auto_arrange(&self) -> bool {
        self.auto_arrange
    }

    /// Enable or disable dynamic shelf-packing of unplaced (`at: None`) objects. Returns `true`
    /// when the state changed. Turning it off keeps [`Self::frozen_slots`] from the most recent
    /// evaluation so parts stay put on Print -> Design transitions.
    pub fn set_auto_arrange(&mut self, on: bool) -> bool {
        if self.auto_arrange == on {
            return false;
        }
        self.auto_arrange = on;
        true
    }

    /// Swap out the frozen slot table (e.g. when switching documents on the bed).
    pub fn take_frozen_slots(&mut self) -> BTreeMap<String, [f64; 2]> {
        std::mem::take(&mut self.frozen_slots)
    }

    /// Restore a previously taken frozen slot table (e.g. if a document switch rolled back).
    pub fn restore_frozen_slots(&mut self, slots: BTreeMap<String, [f64; 2]>) {
        self.frozen_slots = slots;
    }

    /// Populate [`Self::frozen_slots`] from an existing [`Evaluated`] build's frames for all
    /// unplaced (`at: None`) object groups (used when reusing a cached build on document switch).
    pub fn seed_frozen_slots_from(&mut self, ev: &Evaluated) {
        self.frozen_slots.clear();
        for idx in 0..ev.plate.placed_parts().count() {
            let Some(h) = ev.placed_handles(idx) else { continue };
            if h.at.is_some() {
                continue;
            }
            let Some(group) = h.place.as_ref() else { continue };
            if self.frozen_slots.contains_key(group) {
                continue;
            }
            if let Some(frame) = ev.placed_frame(idx) {
                self.frozen_slots.insert(group.clone(), [frame[0][3], frame[1][3]]);
            }
        }
    }

    pub fn set_modelling(&mut self, modelling: crate::Modelling) {
        if self.modelling == modelling {
            return;
        }
        let mut graph = makepad_csg_graph::Evaluator::with_brep(makepad_csg_brep_model::engine_for(modelling));
        graph.brep_chord = self.graph.brep_chord;
        graph.tolerance = self.graph.tolerance;
        graph.finest_cell = self.graph.finest_cell;
        graph.draft = self.graph.draft;
        graph.keep(self.committed.iter().copied());
        self.graph = graph;
        self.modelling = modelling;
        self.uses_shared_brep = true;
        self.generated = Default::default();
        self.last_parts.clear();
        self.last = None;
        self.evaluated = None;
        self.complete = false;
        self.part_cache.clear();
        self.brep_bounds_cache.clear();
        self.seam_cache.clear();
    }

    fn brep_mode(&self) -> makepad_csg_brep_model::Modelling {
        match self.modelling {
            crate::Modelling::Fast => makepad_csg_brep_model::Modelling::Fast,
            crate::Modelling::Exact => makepad_csg_brep_model::Modelling::Exact,
        }
    }

    /// Mesh a graph node quickly for transient drag/preview feedback: for exact B-rep nodes on
    /// the shared engine, uses `draft_mesh_recipe` to skip full hand-out proof checks while
    /// reusing cached operand bodies.
    fn draft_node_mesh(
        &mut self,
        g: &Graph,
        node: NodeId,
        chord: f64,
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Result<Arc<TriMesh>, makepad_csg_graph::Failure> {
        if self.uses_shared_brep
            && matches!(g.node(node).op, makepad_csg_graph::Op::Brep { .. })
            && !brep_has_tags(g, node)
        {
            let steps = makepad_csg_graph::eval::brep_steps(g, node);
            return makepad_csg_brep_model::draft_mesh_recipe(steps, chord, self.brep_mode(), cancelled).map_err(|f| {
                let at = f.step.and_then(|k| g.nodes.iter().position(|n| n.key == k)).map_or(node, |i| NodeId(i as u32));
                makepad_csg_graph::Failure { node: at, op: g.node(at).op.name(), lost: f.lost, message: f.message }
            });
        }
        let prev = self.graph.draft;
        self.graph.draft = (chord / self.graph.brep_chord.max(1e-6)).max(1.0);
        let out = self.graph.mesh(g, node, cancelled);
        self.graph.draft = prev;
        out
    }

    /// Fast O(nodes) eligibility check for whether `feature` is a pure-additive subobject of
    /// `object` that can be split into stationary + moving meshes without running any B-rep boolean.
    pub fn can_subobject_union_split(c: &Compiled, ev: &Evaluated, object: &str, feature: &str) -> bool {
        let Some((obj_inst, obj_solid)) = crate::program::split_id(object) else { return false };
        let Some((feat_inst, feat_solid)) = crate::program::split_id(feature) else { return false };
        if obj_inst != feat_inst || obj_solid == feat_solid {
            return false;
        }
        let Some(inst) = c.instance(obj_inst) else { return false };
        if c.instances.iter().filter(|i| i.script.file == inst.script.file).count() != 1 {
            return false;
        }
        let p = &inst.script.program;
        if crate::mech::jointed(p) {
            return false;
        }
        let Some(part_idx) = ev.plate.placed_parts().position(|pt| pt.object == object) else {
            return false;
        };
        if ev.placed_field(part_idx).is_some() {
            return false;
        }
        let Some(root) = p.solids.iter().find(|s| s.id == obj_solid).map(|s| s.node) else {
            return false;
        };
        let Some(target) = p.solids.iter().find(|s| s.id == feat_solid).map(|s| s.node) else {
            return false;
        };
        subobject_union_split(&p.graph, root, target).is_some()
    }

    /// Extract plate-space stationary and moving render meshes for an additive subobject
    /// inside a unioned / composed part without running any B-rep boolean or seam fillet.
    /// Returns `None` when `feature` is not a pure-additive subobject of `object`, when the
    /// part is drawn as an SDF field, or when the script has mechanism joints.
    pub fn subobject_split_meshes(
        &mut self,
        c: &Compiled,
        ev: &Evaluated,
        object: &str,
        feature: &str,
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Option<SubobjectSplit> {
        let (obj_inst, obj_solid) = crate::program::split_id(object)?;
        let (feat_inst, feat_solid) = crate::program::split_id(feature)?;
        if obj_inst != feat_inst || obj_solid == feat_solid {
            return None;
        }
        let inst = c.instance(obj_inst)?;
        let p = &inst.script.program;
        if crate::mech::jointed(p) {
            return None;
        }
        let part_idx = ev.plate.placed_parts().position(|pt| pt.object == object)?;
        if ev.placed_field(part_idx).is_some() {
            return None;
        }
        let plate_frame = *ev.placed_frame(part_idx)?;
        let root_idx = p.solids.iter().position(|s| s.id == obj_solid)?;
        let feat_idx = p.solids.iter().position(|s| s.id == feat_solid)?;
        let (moving, statics) = subobject_union_split(&p.graph, p.solids[root_idx].node, p.solids[feat_idx].node)?;
        let preview_chord = (self.graph.brep_chord * 2.0).max(0.10);
        let moving_tri = self.draft_node_mesh(&p.graph, moving.0, preview_chord, cancelled).ok()?;
        let moving_frame = affine_mul(&plate_frame, &moving.1);
        let moving_mesh = placed_render(&moving_tri, &moving_frame);
        if moving_mesh.indices.is_empty() {
            return None;
        }
        let mut static_mesh = RenderMesh::default();
        for (s_node, s_xf) in statics {
            if cancelled.is_some_and(|stop| stop()) {
                return None;
            }
            let tri = self.draft_node_mesh(&p.graph, s_node, preview_chord, cancelled).ok()?;
            let frame = affine_mul(&plate_frame, &s_xf);
            append_placed_render(&mut static_mesh, &tri, &frame);
        }
        if static_mesh.indices.is_empty() {
            return None;
        }
        // `moving.1` is the exact accumulated graph transform above `target` inside the model
        // (matching `moving_frame` above), so `delta_mm` transforms `moving_mesh` accurately even
        // when the union itself is wrapped in a `place` / `transform`.
        let parent_frame = moving.1;
        let own_place = own_placement(p, feat_idx).unwrap_or(([0.0; 3], [0.0; 3], [1.0; 3]));
        Some(SubobjectSplit {
            part: part_idx,
            object: object.to_string(),
            feature: feature.to_string(),
            static_mesh,
            moving_mesh,
            plate_frame,
            parent_frame,
            own_place,
        })
    }

    /// `island` is `part_object`'s clay at the pitch the next build switches its log to
    /// (`strokes_key`: [`crate::clay_regen::pitch_log_key`]), baked off this evaluator over the
    /// part's body as it stands (the GPU's bulk replay): that build takes it in place of
    /// baking the log cold, and the slicer, the views, the mechanics and an export read it
    /// from the plate like any clay. A build that bakes the part for another log, pitch or
    /// anchor pose drops it and bakes. Clear what no build took with
    /// [`Self::clear_clay_pitch_seeds`]. O(1).
    pub fn seed_clay_pitch(&mut self, part_object: &str, strokes_key: u64, island: Arc<makepad_csg_sdf::clay::ClayIsland>) {
        self.clay_regen.seed_pitch(part_object, strokes_key, island);
    }

    /// Drop the islands [`Self::seed_clay_pitch`] gave that no build took.
    pub fn clear_clay_pitch_seeds(&mut self) {
        self.clay_regen.clear_pitch_seeds();
    }

    /// `prev` with `part_object`'s clay replaced by `refined`: the partial replay of the transfer
    /// whose field is keyed `tier2_shape_key` ([`crate::clay_regen::PendingTier3`]), run off
    /// this evaluator. The part's field (its shape, box and key), its paint's clay and its
    /// change read the refined island, the replay is no longer pending, and the next build
    /// starts from it; everything else is `prev`'s own, shared. `None`, with nothing changed,
    /// when the part's clay moved on since: `prev` holds another field for it, or the
    /// evaluator built again, or took this replay already.
    ///
    /// A part whose transfer left it no colour and whose replay brings some back keeps no
    /// paint here when it had none: its next build gives it one.
    /// O(parts) to copy the plate's lists; no geometry is built.
    pub fn install_tier3_clay(&mut self, prev: &Evaluated, part_object: &str, tier2_shape_key: [u8; 32], refined: Arc<makepad_csg_sdf::clay::ClayIsland>) -> Option<Evaluated> {
        use makepad_csg_graph::SdfNode;
        use makepad_csg_sdf::SdfDeform;
        // Printed parts first, then the excluded ones: the lists' own order.
        let printed = prev.plate.parts.iter().position(|p| p.object == part_object);
        let at = match printed {
            Some(i) => i,
            None => prev.plate.excluded.iter().position(|p| p.part.object == part_object)?,
        };
        let field = if printed.is_some() { prev.fields.get(at) } else { prev.excluded_fields.get(at) }?.as_ref()?;
        if field.key != tier2_shape_key || !matches!(field.shape.sculpt_root(), SdfNode::Clay { .. }) {
            return None;
        }
        if !self.clay_regen.install_tier3(part_object, tier2_shape_key, refined.clone()) {
            return None;
        }
        let mut shape = (*field.shape).clone();
        let scale = match &shape.root {
            SdfNode::Deform { deform: SdfDeform::Stretch { scale }, .. } => *scale,
            _ => [1.0; 3],
        };
        if let Some((lo, hi)) = refined.bounds {
            for k in 0..3 {
                let (a, z) = (lo[k] * scale[k], hi[k] * scale[k]);
                shape.min[k] = shape.min[k].min(a.min(z));
                shape.max[k] = shape.max[k].max(a.max(z));
            }
        }
        let root = match &mut shape.root {
            SdfNode::Deform { deform: SdfDeform::Stretch { .. }, of, .. } => of.as_mut(),
            root => root,
        };
        let SdfNode::Clay { island, .. } = root else { unreachable!("checked above") };
        *island = refined;
        let key = shape.key();
        let shape = Arc::new(shape);
        let next = PartField { key, stretched: Stretched::of(&shape, &field.to_printer, &field.to_part), shape, ..field.clone() };
        let mut ev = prev.clone();
        let paints = if printed.is_some() { &mut ev.paint } else { &mut ev.excluded_paint };
        if let Some(paint) = paints.get_mut(at).and_then(|p| p.as_mut()) {
            let clay = ClayPaint::of(&next.shape, &paint.colors);
            *paint = Arc::new(PartPaint { clay, ..(**paint).clone() });
        }
        if printed.is_some() {
            ev.plate.parts[at].paint = ev.paint.get(at).and_then(|p| p.as_ref()).map(spatial_paint);
            if let (Some(change), Some(frame)) = (ev.changes.get_mut(at), ev.frames.get(at)) {
                *change = PartChange::Reshaped(whole(&ev.plate.parts[at].bounds(), frame.offset));
            }
            ev.fields[at] = Some(next);
            ev.clay_anchors = clay_anchors(&ev.fields);
            // The next build is told apart from this field, not the transfer's.
            if let Some(last) = self.last_parts.iter_mut().find(|(o, ..)| o == part_object) {
                last.2 = Some(key);
            }
        } else {
            ev.excluded_fields[at] = Some(next);
        }
        ev.pending_clay_tier3.retain(|p| p.part_object != part_object);
        Some(ev)
    }

    /// A solid of the last evaluated project (`instance/solid`) as a model-frame mesh.
    pub fn object_mesh(&mut self, name: &str) -> Result<TriMesh, String> {
        let last = self.last.as_ref().ok_or("nothing is built yet")?;
        let Some((g, node)) = last.iter().enumerate().find_map(|(g, l)| l.solids.iter().position(|n| n == name).map(|k| (g, l.nodes[k]))) else {
            let names: Vec<&str> = last.iter().flat_map(|l| l.solids.iter().map(|n| n.as_str())).collect();
            return Err(format!("no solid '{name}' (solids: {})", names.join(", ")));
        };
        let last = self.last.as_ref().unwrap();
        self.graph.mesh(&last[g].graph, node, None).map(|m| (*m).clone()).map_err(|f| f.to_string())
    }

    /// The view's chord for exact parts (mm): their display meshes only. The model, its checks
    /// and its slice keep their own (the evaluator's chord, [`Self::print_chord`]): a zoom never
    /// changes what they see. True when it changed.
    pub fn set_view_chord(&mut self, chord: f64) -> bool {
        std::mem::replace(&mut self.view.chord, chord) != chord
    }

    /// Field parts shown as meshes (the Mesh look) or from their fields: their display meshes
    /// only (they are laid out, checked and sliced from their fields either way). True when it
    /// changed.
    pub fn set_view_meshes(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.view.meshes, on) != on
    }

    /// `ev` with its display meshes as the view shows them; `None` when they show so already.
    pub fn shown_at_view(&mut self, ev: &Evaluated) -> Result<Option<Evaluated>, String> {
        let meshes = self.view_meshes(ev)?;
        if meshes.is_empty() {
            return Ok(None);
        }
        let mut shown = ev.clone();
        shown.show_as(self.view, meshes);
        Ok(Some(shown))
    }

    /// The display meshes of `ev`'s parts (printed, then excluded) that the view shows otherwise
    /// than `ev` does, placed as `ev` places them. A drag's draft keeps the dragged instance's.
    fn view_meshes(&mut self, ev: &Evaluated) -> Result<Vec<(usize, RenderMesh)>, String> {
        let view = self.view;
        let mut out = Vec::new();
        for (i, shape) in ev.shapes.iter().enumerate() {
            let object = &ev.placed_part(i).object;
            let drafted = self.draft.as_ref().is_some_and(|(inst, _)| crate::program::split_id(object).is_some_and(|(name, _)| name == inst));
            let Some(frame) = ev.placed_frame(i).filter(|_| !drafted) else { continue };
            let mesh = match shape {
                Some(ViewShape::Exact(graph, node)) if ev.view.chord != view.chord => match self.graph.brep_mesh(graph, *node, view.chord, None) {
                    Some(m) => m.map_err(|f| format!("{object}: showing it at a {} mm chord: {}", view.chord, f.message))?,
                    None => continue,
                },
                Some(ViewShape::Field(graph, node)) if ev.view.meshes != view.meshes => {
                    if !view.meshes {
                        out.push((i, RenderMesh::default()));
                        continue;
                    }
                    self.graph.mesh(graph, *node, None).map_err(|f| format!("{object}: meshing its field to show it: {}", f.message))?
                }
                _ => continue,
            };
            out.push((i, placed_render(&mesh, frame)));
        }
        Ok(out)
    }

    /// The built graph solid `name` (`instance/solid`) is in, and its node there.
    fn solid_node(&self, name: &str) -> Result<(&Vec<Last>, usize, makepad_csg_graph::NodeId), String> {
        let last = self.last.as_ref().ok_or("nothing is built yet")?;
        let Some((g, node)) = last.iter().enumerate().find_map(|(g, l)| l.solids.iter().position(|n| n == name).map(|k| (g, l.nodes[k]))) else {
            return Err(format!("no solid '{name}'"));
        };
        Ok((last, g, node))
    }

    /// What of exact body `name` (`instance/solid`) is at model point `p`: the face there, and the
    /// sharp edge within `reach` mm with its tangent chain, by the ids of [`Self::object_exact`].
    /// `Ok(None)`: the solid is not an exact body.
    pub fn object_exact_at(&self, name: &str, p: [f64; 3], reach: f64) -> Result<Option<makepad_csg_graph::BrepAt>, String> {
        let (last, g, node) = self.solid_node(name)?;
        match self.graph.brep_point(&last[g].graph, node, p, reach) {
            None => Ok(None),
            Some(at) => at.map(Some).map_err(|f| f.message),
        }
    }

    /// Centre of mass (mm) of the named exact body (`instance/solid`).
    pub fn object_exact_centroid(&self, name: &str) -> Result<Option<[f64; 3]>, String> {
        let (last, g, node) = self.solid_node(name)?;
        self.graph.brep_centroid(&last[g].graph, node).transpose().map_err(|f| f.message)
    }

    /// Cached tessellation of exact body `name` (`instance/solid`) paired with each triangle's
    /// face id matching [`Self::object_exact`]. `Ok(None)`: not an exact body or unsupported.
    pub fn object_exact_face_mesh(&self, name: &str) -> Result<Option<(Arc<TriMesh>, Arc<Vec<u32>>)>, String> {
        let (last, g, node) = self.solid_node(name)?;
        match self.graph.brep_face_mesh(&last[g].graph, node) {
            None => Ok(None),
            Some(res) => res.map(Some).map_err(|f| f.message),
        }
    }

    /// An exact body's properties, edges and faces (`instance/solid`). `Ok(None)`: the solid is
    /// not an exact body, or a mesh operation made it one no longer.
    pub fn object_exact(&self, name: &str) -> Result<Option<ExactBody>, String> {
        self.object_exact_inner(name, true)
    }

    /// Lightweight variant of [`Self::object_exact`] for interactive picking and feature planning:
    /// reads exact bounds, edges, faces, and naming lineage without running 6-digit volumetric
    /// mass/area integration (`volume` and `area` are 0.0).
    pub fn object_exact_topology(&self, name: &str) -> Result<Option<ExactBody>, String> {
        self.object_exact_inner(name, false)
    }

    fn object_exact_inner(&self, name: &str, with_measure: bool) -> Result<Option<ExactBody>, String> {
        let (last, g, node) = self.solid_node(name)?;
        let graph = &last[g].graph;
        let (edges, faces, measure) = if with_measure {
            let Some(measure) = self.graph.brep_measure(graph, node) else { return Ok(None) };
            let measure = measure.map_err(|f| f.message)?;
            let (edges, faces) = self.graph.brep_entities(graph, node).ok_or("not an exact body")?.map_err(|f| f.message)?;
            (edges, faces, measure)
        } else {
            let Some(bounds) = self.graph.brep_bounds(graph, node) else { return Ok(None) };
            let (min, max) = bounds.map_err(|f| f.message)?;
            let (edges, faces) = self.graph.brep_entities(graph, node).ok_or("not an exact body")?.map_err(|f| f.message)?;
            let measure = makepad_csg_graph::BrepMeasure {
                volume: 0.0,
                area: 0.0,
                min,
                max,
                faces: faces.len(),
                edges: edges.len(),
            };
            (edges, faces, measure)
        };
        // Each part's own step (under its tags, its placement: every exact part has one), the
        // step its face names resolve to, named from the object down: a step two parts share
        // (two equal unplaced boxes) is named by the part this object reaches it through first.
        let mut by_node = HashMap::new();
        for (i, &solid) in last[g].nodes.iter().enumerate() {
            let mut at = solid;
            while let makepad_csg_graph::Op::Tag { source, .. } = &graph.node(at).op {
                at = *source;
            }
            by_node.entry(at).or_insert(i);
        }
        let mut parts = HashMap::new();
        let mut sides = HashMap::new();
        let mut outer = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut queue = std::collections::VecDeque::from([node]);
        while let Some(at) = queue.pop_front() {
            if !seen.insert(at) {
                continue;
            }
            queue.extend(graph.node(at).op.inputs());
            if let (Some(&i), makepad_csg_graph::Op::Brep { .. }) = (by_node.get(&at), &graph.node(at).op) {
                let key = graph.node(at).key;
                if !parts.contains_key(&key) {
                    parts.insert(key, last[g].ids[i].clone());
                    if let Some(names) = last[g].sides.get(&i) {
                        sides.insert(key, names.clone());
                    }
                    outer.push(key);
                }
            }
        }
        // How often the body holds each step: its paths from the object, summed by key (a node's
        // inputs come before it, so from the object down is by falling index).
        let mut paths: HashMap<makepad_csg_graph::NodeId, u64> = HashMap::from([(node, 1)]);
        let mut order: Vec<makepad_csg_graph::NodeId> = seen.into_iter().collect();
        order.sort_unstable_by(|a, b| b.cmp(a));
        let mut times: HashMap<makepad_csg_graph::Key, u64> = HashMap::new();
        for n in order {
            let here = paths.get(&n).copied().unwrap_or(0);
            *times.entry(graph.node(n).key).or_default() += here;
            for i in graph.node(n).op.inputs() {
                *paths.entry(i).or_default() += here;
            }
        }
        let mut repeated: Vec<_> = times.into_iter().filter(|(_, t)| *t > 1).map(|(k, _)| k).collect();
        repeated.sort_unstable();
        Ok(Some(ExactBody { measure, edges, faces, parts, sides, order: outer, repeated }))
    }

    /// Solids `names` of a compiled script as model-frame meshes (positions, triangles),
    /// built on this evaluator's cache without laying out a plate: a tool ghost at a live value.
    pub fn object_meshes(&mut self, script: &crate::program::Script, names: &[String], cancelled: Option<&dyn Fn() -> bool>) -> Result<Vec<(String, Vec<[f64; 3]>, Vec<[u32; 3]>)>, String> {
        self.graph.draft = 1.0;
        self.graph.begin();
        let mut out = Vec::new();
        for name in names {
            let Some(s) = script.program.solid(name) else { continue };
            let m = self.graph.mesh(&script.program.graph, s.node, cancelled).map_err(|f| f.to_string())?;
            out.push((name.clone(), m.vertices.iter().map(|v| [v.x, v.y, v.z]).collect(), m.triangles.clone()));
        }
        Ok(out)
    }

    /// Solid `solid` of a compiled script as the plate shows a part: its display mesh placed by
    /// `frame` (the part's model to plate frame), meshed on this evaluator's cache. An earlier
    /// step of a part whose later steps were built is mostly cached already. `cancelled`
    /// ends the build at its next check.
    pub fn step_render(&mut self, script: &crate::program::Script, solid: usize, frame: &[[f64; 4]; 3], cancelled: Option<&dyn Fn() -> bool>) -> Result<RenderMesh, String> {
        let s = script.program.solids.get(solid).ok_or_else(|| format!("no solid {solid}"))?;
        self.graph.draft = 1.0;
        self.graph.begin();
        let mesh = self.graph.mesh(&script.program.graph, s.node, cancelled).map_err(|f| f.to_string())?;
        Ok(placed_render(&mesh, frame))
    }

    /// The last project's solids (`instance/solid`).
    pub fn object_names(&self) -> Vec<String> {
        self.last.as_ref().map(|l| l.iter().flat_map(|l| l.solids.iter().cloned()).collect()).unwrap_or_default()
    }

    /// What the inspection tools see of the last build, to put back ([`Self::put_back`]) when
    /// a build after it does not come on the bed (its job was cancelled once it was built).
    pub fn inspected(&self) -> Inspected {
        Inspected(self.last.clone())
    }

    /// Keep the meshes of `compiled`, the build the person has, in this evaluator's cache however
    /// long a drag's drafts run, so letting go where it started shows it again at once.
    pub fn keep_meshes(&mut self, compiled: Option<&Compiled>) {
        self.committed.clear();
        self.committed.extend(compiled.into_iter().flat_map(|c| &c.instances).flat_map(|i| i.script.program.graph.nodes.iter().map(|n| n.key)));
        self.graph.keep(self.committed.iter().copied());
    }

    pub fn put_back(&mut self, was: Inspected) {
        self.last = was.0;
    }

    /// The frame a solid's own fields are written in: its placement after its parents'.
    fn frames(p: &Program) -> Vec<[[f64; 4]; 3]> {
        let own: Vec<[[f64; 4]; 3]> = (0..p.solids.len())
            .map(|i| own_placement(p, i).map_or(IDENTITY3, |(at, rotate, scale)| makepad_csg_graph::eval::transform_matrix(at, rotate, scale)))
            .collect();
        (0..p.solids.len())
            .map(|i| {
                let mut m = own[i];
                let mut at = p.solids[i].parent;
                while let Some(j) = at {
                    m = affine_mul(&own[j], &m);
                    at = p.solids[j].parent;
                }
                m
            })
            .collect()
    }

    /// Lay out compiled scripts with the default pack. A project build uses its saved gap
    /// through [`crate::FabModel::evaluate`].
    pub fn evaluate(&mut self, c: &Compiled, cancelled: Option<&dyn Fn() -> bool>) -> Result<Evaluated, Failure> {
        self.evaluate_with_gap(c, None, cancelled)
    }

    /// Evaluate with the spacing in bed mm from the project whose scripts were compiled.
    /// The job this thread works for (`makepad_jobs::current`) stops it too: a person's cancel
    /// in the status bar ends the build at its next check, and its steps report on that job.
    pub fn evaluate_with_gap(&mut self, c: &Compiled, arrange_gap: Option<f64>, cancelled: Option<&dyn Fn() -> bool>) -> Result<Evaluated, Failure> {
        if let Some(mm) = arrange_gap {
            crate::project::checked_arrange_gap(mm).map_err(|message| Failure::program(&makepad_model_script::lang::Diag { line: 1, col: 1, message }))?;
        }
        let job = makepad_jobs::current();
        let asked = || cancelled.is_some_and(|c| c()) || job.as_ref().is_some_and(|j| j.is_cancelled());
        let Some(guard) = self.memory_guard.clone() else { return self.evaluate_unguarded(c, arrange_gap, Some(&asked)) };
        let over: std::cell::RefCell<Option<String>> = Default::default();
        let last = std::cell::Cell::new(std::time::Instant::now());
        let stop = || {
            if asked() || over.borrow().is_some() {
                return true;
            }
            // reading the process's footprint is a syscall: a few times a second is plenty
            if last.get().elapsed().as_millis() < 100 {
                return false;
            }
            last.set(std::time::Instant::now());
            *over.borrow_mut() = guard();
            over.borrow().is_some()
        };
        self.evaluate_unguarded(c, arrange_gap, Some(&stop)).map_err(|mut f| {
            if let Some(why) = over.borrow().clone() {
                f.message = why;
            }
            f
        })
    }

    /// Keep the compiled scripts paired with the generated meshes for callers that
    /// publish both. Bare `evaluate` also resolves requests, for mesh-only callers.
    pub(crate) fn evaluate_compiled(&mut self, c: Compiled, arrange_gap: Option<f64>, cancelled: Option<&dyn Fn() -> bool>) -> Result<(Compiled, Evaluated), Failure> {
        let ev = self.evaluate_with_gap(&c, arrange_gap, cancelled)?;
        Ok((self.evaluated.take().unwrap_or(c), ev))
    }

    fn evaluate_unguarded(&mut self, c: &Compiled, arrange_gap: Option<f64>, cancelled: Option<&dyn Fn() -> bool>) -> Result<Evaluated, Failure> {
        if c.instances.iter().any(|i| i.script.context.modelling != self.modelling) {
            let mut next = c.clone();
            let mut scripts = std::collections::HashMap::new();
            for inst in &mut next.instances {
                let script = &inst.script;
                if script.context.modelling == self.modelling {
                    continue;
                }
                let key = Arc::as_ptr(script);
                let rebound = match scripts.entry(key) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        let context = crate::program::CompileContext { modelling: self.modelling, ..script.context };
                        let first = crate::program::compile_generated(&script.file, script.source(), Some(script.program.names.clone()),
                            &script.assets, &script.facets, &script.pictures, &context, &script.env, script.overrides.clone(),
                            &script.solved, &script.skip, &Default::default(), &|f| script.paint_files.get(f).cloned())
                            .map_err(|d| crate::first(&script.file, d))?;
                        e.insert(Arc::new(first))
                    }
                };
                inst.script = rebound.clone();
            }
            let ev = self.evaluate_unguarded(&next, arrange_gap, cancelled)?;
            self.evaluated.get_or_insert(next);
            return Ok(ev);
        }
        let started = std::time::Instant::now();
        self.evaluations += 1;
        self.evaluated = None;
        self.graph.begin();
        self.generated.begin();
        if c.instances.iter().all(|i| i.script.program.gen_requests.is_empty()) {
            let ev = self.evaluate_meshes(c, arrange_gap, cancelled)?;
            self.complete = true;
            return Ok(ev);
        }
        let pending = c.instances.iter().any(|i| !i.script.program.gen_requests.is_empty() && i.script.generated.is_empty());
        // An unknown kind is a located authoring error, including on the first build.
        for inst in &c.instances {
            for request in &inst.script.program.gen_requests {
                if !inst.script.env.generators.contains_key(&request.kind) {
                    return Err(crate::generated::failure(&inst.script, request, format!("no generator for '{}'", request.kind)));
                }
            }
        }
        // Never publish this intermediate build over a completed one. With no completed
        // result yet, keep a first-pass image ready if resolution fails or is cancelled.
        // Some operations cannot mesh an empty operand; that does not prevent the
        // completed program from building once its generators have answered.
        let fallback = if pending && !self.complete { self.evaluate_meshes(c, arrange_gap, cancelled).ok() } else { None };
        let inspected = self.last.clone();
        let last_parts = self.last_parts.clone();
        self.graph.draft = 1.0;
        let result = self.generated.resolve(c, &mut self.graph, cancelled).and_then(|resolved| {
            let ev = self.evaluate_meshes(&resolved, arrange_gap, cancelled)?;
            if cancelled.is_some_and(|stop| stop()) {
                if let Some((script, request)) = resolved.instances.iter().find_map(|i| i.script.program.gen_requests.first().map(|r| (&i.script, r))) {
                    return Err(crate::generated::failure(script, request, "cancelled".into()));
                }
            }
            Ok((resolved, ev))
        });
        match result {
            Ok((resolved, mut ev)) => {
                self.complete = true;
                self.evaluated = Some(resolved);
                ev.millis = started.elapsed().as_secs_f64() * 1000.0;
                Ok(ev)
            }
            Err(failure) => {
                self.last = inspected;
                self.last_parts = last_parts;
                match fallback {
                    Some(mut ev) => {
                        ev.warnings.push(format!("generated parts pending: {failure}"));
                        self.evaluated = Some(c.clone());
                        ev.millis = started.elapsed().as_secs_f64() * 1000.0;
                        Ok(ev)
                    }
                    // The caller's existing failed-build path keeps its complete view,
                    // marked stale; an open request never replaces that view.
                    None => Err(failure),
                }
            }
        }
    }

    fn evaluate_meshes(&mut self, c: &Compiled, arrange_gap: Option<f64>, cancelled: Option<&dyn Fn() -> bool>) -> Result<Evaluated, Failure> {
        let started = std::time::Instant::now();
        let mapped = self.mapped.clone();
        // The build's steps on the job it works for ([`Steps`]); deep code (the B-rep kernel)
        // reports inside the step it runs in.
        let mut steps = Steps::new(c, self.gate.take(), cancelled);
        let (mut build, instances) = self.mesh_instances(c, &mapped, &mut steps)?;
        let meshed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let plate_step = steps.next("laying out the plate", 1)?;
        let layout = self.plan_and_layout_plate(c, arrange_gap, instances, &mut build, &mapped, &steps, plate_step.as_ref())?;
        let plate = self.partition_printed_and_excluded(c, layout, &mut build, &mapped);
        self.hash_and_finish_evaluated(c, arrange_gap, build, plate, &steps, plate_step.as_ref(), started, meshed_ms)
    }

    fn mesh_instances(&mut self, c: &Compiled, mapped: &Mapped, steps: &mut Steps<'_>) -> Result<(MeshBuild, InstanceMeshes), Failure> {
        let mut build = MeshBuild {
            objects: Vec::new(), built: Vec::with_capacity(c.instances.len()), mechs: Vec::new(), expects: Vec::new(),
            pending_clay_tier3: Vec::new(), warnings: Vec::new(),
            // The print colours: the project's, and an implicit one for what names none.
            colors: c.colors.clone(),
        };
        let mut out = InstanceMeshes::default();
        for ii in 0..c.instances.len() {
            self.mesh_instance(c, ii, mapped, steps, &mut build, &mut out)?;
        }
        if out.meshes.parts.is_empty() && c.instances.iter().any(|i| !i.script.program.solids.is_empty()) {
            build.warnings.push("nothing is on the plate: a script emits its objects with object(name)".into());
        }
        Ok((build, out))
    }

    /// One instance's part of [`Self::mesh_instances`]: its joints, its placed solids, the solids
    /// inside them, its notes and its expects.
    fn mesh_instance(&mut self, c: &Compiled, ii: usize, mapped: &Mapped, steps: &mut Steps<'_>, build: &mut MeshBuild, out: &mut InstanceMeshes) -> Result<(), Failure> {
        let cancelled = steps.cancelled;
        let inst = &c.instances[ii];
        let emitted: HashMap<&str, &crate::program::Emitted> = inst.script.objects.iter().map(|o| (o.name.as_str(), o)).collect();
        self.graph.draft = self.draft.as_ref().filter(|(i, _)| *i == inst.name).map_or(if self.picture { PICTURE_DRAFT } else { 1.0 }, |(_, f)| *f);
        let p = &inst.script.program;
        let file = inst.script.file.as_str();
        build.warnings.extend(p.notes.iter().map(|n| format!("{file}:{}:{}: {}", n.line, n.col, n.message)));
        // Where the instance's bodies report their notes, once built.
        let notes_end = build.warnings.len();
        let fail = |id: usize, f: makepad_csg_graph::Failure| build_failure(p, file, id, f);
        // Joints: sized from the parts' own meshes, written into new nodes over them.
        let mech = {
            let graph = &mut self.graph;
            let sizing = steps.next("sizing the joints", joint_solids(p))?;
            // the jointed parts meshed side by side first, each part's mesh sizing its joints
            let jointed: Vec<NodeId> = if crate::mech::jointed(p) { p.joints.iter().flat_map(|j| std::iter::once(j.a).chain(j.b).chain(j.shoe)).map(|s| p.solids[s].node).collect() } else { Vec::new() };
            graph.mesh_ahead(&p.graph, &jointed, cancelled);
            let mut sized = 0;
            let mut mesh = |s: usize| {
                // each part the joints mesh, its share of the step
                let _share = share(sizing.as_ref(), sized, joint_solids(p), shown(&p.solids[s].id));
                sized += 1;
                graph.mesh(&p.graph, p.solids[s].node, cancelled).map_err(|f| f.message)
            };
            crate::mech::plan(p, &self.profile, &mut mesh).map_err(|e| {
                let (line, col) = e.loc.unwrap_or((1, 1));
                Failure { lost: None, file: file.to_string(), line, col, id: e.id, op: "joint".into(), message: e.message }
            })?
        };
        let (graph, nodes): (Arc<Graph>, Vec<NodeId>) = match &mech {
            Some(m) => (Arc::new(m.graph.clone()), m.nodes.clone()),
            None => (Arc::new(p.graph.clone()), p.solids.iter().map(|s| s.node).collect()),
        };
        // A placed solid that is one distance field is not meshed (unless asked), its eye on
        // or off: its field is its geometry for the layout, the checks, the slicer and the views.
        let mut meshes: Vec<SolidMesh> = Vec::with_capacity(inst.placed.len());
        // Each placed solid reads shape strokes in the script's model frame.
        let sculpt = crate::program::strokes_files(inst.script.source()).into_iter().find_map(|f| c.strokes.get(&f).filter(|l| l.has_clay()).cloned());
        for (k, placed) in inst.placed.iter().enumerate() {
            let of = if inst.placed.len() > 1 { format!(" {}/{}", k + 1, inst.placed.len()) } else { String::new() };
            let _step = steps.enter(format!("building {}{of}", shown(&p.solids[placed.solid].id)), 1)?;
            let needs_mesh = self.mesh_fields || emitted[placed.object.as_str()].insert.is_some();
            meshes.push(self.mesh_placed(inst, placed, &graph, nodes[placed.solid], needs_mesh, sculpt.as_ref(), cancelled, build)?);
        }
        // measured one by one, then the solids inside them
        let measuring = steps.next("measuring the parts", inst.placed.len() + 1)?;
        let frames = Self::frames(p);
        let base = build.objects.len();
        build.objects.extend(p.solids.iter().enumerate().map(|(i, s)| ObjectInfo { name: part_id(&inst.name, &s.id), printed: false, part: None, triangles: 0, world: mat4(&frames[i]), bounds: None, exact: None, frame: s.frame.as_ref().map(|(name, at, rotate)| (name.clone(), affine_mul(&frames[i], &makepad_csg_graph::eval::transform_matrix(*at, *rotate, [1.0; 3])))) }));
        let fields: Vec<Option<Arc<makepad_csg_graph::SdfShape>>> = meshes.iter().map(|(_, f)| f.as_ref().map(|(_, shape, _)| shape.clone())).collect();
        // each placed solid's print colour (a bond to a flexible one bends)
        let mut solid_colors: Vec<(usize, String)> = Vec::new();
        // the solids the script fuses on purpose: a bond's part and each it bonds, a braked
        // hinge's turning part and its shoe (it prints in that part)
        let fused_pairs: Vec<(usize, usize)> = p.joints.iter().filter_map(|j| match (j.proto, j.b, j.shoe) {
            ("Bond", Some(b), _) => Some((j.a, b)),
            (_, Some(b), Some(shoe)) => Some((b, shoe)),
            _ => None,
        }).collect();
        let site = InstanceSite { c, ii, inst, mapped, graph: &graph, nodes: &nodes, emitted: &emitted, fused_pairs: &fused_pairs, base };
        for (k, (placed, (m, field))) in inst.placed.iter().zip(meshes).enumerate() {
            steps.halt()?;
            let _share = share(measuring.as_ref(), k, inst.placed.len() + 1, shown(&p.solids[placed.solid].id));
            if let Some(color) = self.emit_placed(&site, placed, m, field, steps, build, out)? {
                solid_colors.push((placed.solid, color));
            }
        }
        let _inside = share(measuring.as_ref(), inst.placed.len(), inst.placed.len() + 1, "the parts inside");
        self.bound_inner_solids(&site, &fields, cancelled, &mut build.objects);
        // A mechanism with a missing body cannot be simulated as the complete assembly.
        let _fitting = steps.enter("fitting the joints", usize::from(crate::mech::jointed(p)))?;
        if let Some(mut m) = mech.filter(|m| m.solids.iter().all(|s| inst.placed.iter().any(|pl| pl.solid == *s && pl.print))) {
            let mut finals = Vec::new();
            for &s in &m.solids {
                finals.push(self.graph.mesh(&m.graph, m.nodes[s], cancelled).map_err(|f| fail(s, f))?);
            }
            m.finals = finals;
            // a part bonded to one of a flexible material bends about it
            for bond in &mut m.plan.bonds {
                let solid = m.solids[bond.to];
                let material = solid_colors.iter().find(|(s, _)| *s == solid).and_then(|(_, name)| build.colors.iter().find(|k| k.name == *name)).and_then(|k| k.material.as_deref());
                bond.flexible = material.is_some_and(fab_plate::flexible);
            }
            // how they bend is measured after the build ([`Mech::measure_flexes`])
            m.instance = inst.name.clone();
            m.file = file.to_string();
            m.names = m.names.iter().map(|n| part_id(&inst.name, n)).collect();
            build.mechs.push(m);
        }
        let body_notes = self.body_notes(p, file, &graph, &nodes);
        build.warnings.splice(notes_end..notes_end, body_notes);
        // the person's numbers, judged on what was just built; a failing one is also a warning
        // at its line (a person's edit commits with it, an AI edit is refused by its caller)
        let judged = judge_expects(&mut self.graph, &graph, &nodes, inst, cancelled);
        build.warnings.extend(judged.iter().filter(|j| j.verdict() == crate::expect::Verdict::Fail).map(|j| j.says()));
        build.expects.extend(judged);
        build.built.push(Last { graph, nodes, solids: p.solids.iter().map(|s| part_id(&inst.name, &s.id)).collect(), ids: p.solids.iter().map(|s| s.id.clone()).collect(), sides: written_sides(p) });
        Ok(())
    }

    /// A placed solid's mesh, when one is wanted, and its distance field, when it is one or clay
    /// makes it one.
    fn mesh_placed(&mut self, inst: &crate::program::Instance, placed: &Placed, graph: &Arc<Graph>, node: NodeId, needs_mesh: bool, sculpt: Option<&Arc<fab_paint_field::Strokes>>, cancelled: Option<&dyn Fn() -> bool>, build: &mut MeshBuild) -> Result<SolidMesh, Failure> {
        let p = &inst.script.program;
        let analytic = field_of(graph, node, &p.solids[placed.solid].id);
        let mut mesh = if analytic.is_none() || needs_mesh {
            let built = if self.draft.is_some()
                && self.uses_shared_brep
                && self.graph.draft > 1.0
                && matches!(graph.node(node).op, makepad_csg_graph::Op::Brep { .. })
                && !brep_has_tags(graph, node)
            {
                self.draft_node_mesh(graph, node, self.graph.brep_chord * self.graph.draft, cancelled)
            } else {
                self.graph.mesh(graph, node, cancelled)
            };
            Some(built.map_err(|f| build_failure(p, inst.script.file.as_str(), placed.solid, f))?)
        } else {
            None
        };
        // An exact body's clay follows its faces: the island is moved or transferred
        // across an edit of the body, never baked anew for one.
        let brep_clay = match (&analytic, sculpt) {
            (None, Some(strokes)) if matches!(graph.node(node).op, makepad_csg_graph::Op::Brep { .. }) => {
                let chord = self.graph.brep_chord * if self.graph.draft.is_finite() && self.graph.draft > 0.0 { self.graph.draft } else { 1.0 };
                // The mesh the graph just made of it (the same allocation), with its faces.
                makepad_csg_brep_model::engine::evaluated_body(makepad_csg_graph::eval::brep_steps(graph, node), chord, self.modelling, cancelled)
                    .ok()
                    .filter(|body| !body.mesh.triangles.is_empty())
                    .and_then(|body| {
                        let (mut min, mut max) = mesh_bounds(&body.mesh)?;
                        let part_object = part_id(&inst.name, &p.solids[placed.solid].id);
                        let (island, tier3, notice) = crate::clay_regen::evaluate_brep_clay(&mut self.clay_regen, &part_object, &body, strokes, strokes.clay_pitch());
                        build.warnings.extend(notice);
                        let of = makepad_csg_graph::SdfNode::Mesh(self.clay_regen.base_field(&part_object, &body.mesh));
                        if let Some((lo, hi)) = island.bounds {
                            for k in 0..3 {
                                min[k] = min[k].min(lo[k]);
                                max[k] = max[k].max(hi[k]);
                            }
                        }
                        let root = if island.bricks.is_empty() && island.colors.is_empty() && island.finishes.is_empty() { of } else { makepad_csg_graph::SdfNode::Clay { island, of: Box::new(of) } };
                        Some((makepad_csg_graph::SdfShape { root, min, max, materials: Vec::new() }, tier3))
                    })
            }
            _ => None,
        };
        let mut tier3 = None;
        let field = match (analytic, sculpt, brep_clay) {
            (_, _, Some((shape, job))) => {
                tier3 = job;
                Some((node, shape))
            }
            (Some((node, base)), Some(strokes), None) => {
                let part = part_id(&inst.name, &p.solids[placed.solid].id);
                Some((node, self.clay_regen.local_clay(&part, base, strokes, true)))
            }
            (None, Some(strokes), None) => mesh.as_ref().and_then(|m| {
                let (min, max) = mesh_bounds(m)?;
                let part = part_id(&inst.name, &p.solids[placed.solid].id);
                let root = makepad_csg_graph::SdfNode::Mesh(self.clay_regen.base_field(&part, m));
                let base = makepad_csg_graph::SdfShape { root, min, max, materials: Vec::new() };
                Some((node, self.clay_regen.local_clay(&part, base, strokes, false)))
            }),
            (field, None, None) => field,
        }.map(|(node, shape)| {
            let key = shape.key();
            (node, Arc::new(shape), key)
        });
        if let (Some(mut job), Some((_, _, key))) = (tier3, &field) {
            job.tier2_shape_key = *key;
            self.clay_regen.set_tier3_key(&job.part_object, *key);
            build.pending_clay_tier3.push(job);
        }
        if field.is_some() && !needs_mesh {
            mesh = None;
        }
        Ok((mesh, field))
    }

    /// Append a placed solid's plate part to `out`. Returns the name of its print colour, or None
    /// when the solid has no geometry.
    fn emit_placed(&mut self, site: &InstanceSite<'_>, placed: &Placed, m: Option<Arc<TriMesh>>, field: Option<SolidField>, steps: &Steps<'_>, build: &mut MeshBuild, out: &mut InstanceMeshes) -> Result<Option<String>, Failure> {
        let InstanceSite { c, ii, inst, mapped, graph, nodes, emitted, fused_pairs, base } = *site;
        let p = &inst.script.program;
        let inks = &mapped.inks;
        let empty = HashMap::new();
        let view_inks = if self.printer_linked { inks } else { &empty };
        let id = part_id(&inst.name, &p.solids[placed.solid].id);
        let emission = emitted[placed.object.as_str()];
        let group = part_id(&inst.name, emission.insert.as_ref().map_or(placed.object.as_str(), |i| i.into.as_str()));
        let field_box = field.as_ref().and_then(|(_, shape, key)| extent_of(shape, *key, &IDENTITY3));
        let info = &mut build.objects[base + placed.solid];
        info.triangles = m.as_ref().map_or(0, |m| m.triangles.len());
        info.bounds = match &field {
            Some(_) => field_box.map(|e| (e.min, e.max)),
            None => m.as_deref().and_then(mesh_bounds),
        };
        let prints = placed.print && placed.show && emission.insert.is_none();
        info.printed = prints;
        if info.bounds.is_none() {
            return Ok(None);
        }
        // An assembly's bodies are named by their label, else by the object and the body; the
        // first body an object lists is the object itself, so it takes the object's name.
        let listed = inst.script.object(&placed.object);
        let assembly = listed.is_some_and(|o| o.bodies.len() > 1);
        let first = listed.is_some_and(|o| o.glued.first() == Some(&placed.solid));
        let object_name = placed.name.as_deref().unwrap_or(&placed.object);
        let label = match &p.solids[placed.solid].label {
            _ if !assembly => object_name.to_string(),
            Some(label) => label.clone(),
            None if first => object_name.to_string(),
            None => format!("{object_name} {}", p.solids[placed.solid].id),
        };
        let printer_box = field.as_ref().and_then(|(_, shape, key)| extent_of(shape, *key, &TO_PRINTER)).map(|e| Bounds { min: e.min, max: e.max });
        steps.halt()?;
        // A body filled whole (`m.fill(body, material)`) prints in that material all through,
        // its first layer and its inside too, as its own colour.
        let whole = inst.script.paint.get(&placed.solid).and_then(|op| op.whole()).map(|(w, _)| swatch_color(&placed.paint, &w, &mut build.colors));
        // else the placement's, else the project's first, else an implicit first colour
        let color = match whole.or_else(|| placed.color.clone()).or_else(|| c.colors.first().map(|k| k.name.clone())) {
            Some(name) => name,
            None => {
                if !build.colors.iter().any(|k| k.name == FIRST_COLOUR) {
                    let d = default_color(0);
                    build.colors.push(fab_plate::PrintColor { name: FIRST_COLOUR.into(), rgb: None, fallback: [d[0], d[1], d[2]], design: None, at: Vec::new(), material: None, implicit: true });
                }
                FIRST_COLOUR.into()
            }
        };
        let (mut part, rm) = self.part(&id, &label, placed, display_color(&build.colors, view_inks, self.colour_mode, &color), m.as_ref(), printer_box, &mut build.warnings);
        // Reading optics costs O(1) per solid. Each emitted body carries its own record,
        // including an insert; an object list does not share its first body's optics.
        part.optics = p.solids[placed.solid].optics.map(|o| fab_plate::Optics {
            throughput: o.throughput,
            source: match o.source {
                makepad_model_script::lang::OpticsSource::Estimate => fab_plate::OpticsSource::Estimate,
                makepad_model_script::lang::OpticsSource::Measured => fab_plate::OpticsSource::Measured,
            },
        });
        // Each body keeps its own host key (a light pipe's names the LED it carries).
        part.link = p.solids[placed.solid].link.clone();
        // Reading keepouts costs O(points) per solid. Each emitted body or insert carries
        // its own records in the board's frame; a boolean does not inherit its operands'.
        part.keepouts = plate_keepouts(&p.solids[placed.solid].keepouts);
        // The bodies an object lists print as one: its placement's id glues them.
        if inst.script.object(&placed.object).is_some_and(|o| o.glued.contains(&placed.solid)) {
            part.body_of = Some(group.clone());
        }
        part.fused = fused_pairs.iter().filter_map(|&(x, y)| if x == placed.solid { Some(y) } else if y == placed.solid { Some(x) } else { None }).map(|s| part_id(&inst.name, &p.solids[s].id)).collect();
        part.fused.sort();
        part.fused.dedup();
        out.meshes.part_colors.push(color.clone());
        info.part = prints.then_some(out.printable_count);
        out.printable_count += usize::from(prints);
        if self.graph.draft == 1.0 && field.is_none() {
            info.exact = ExactMeasure::for_node(graph, nodes[placed.solid], self.graph.brep.as_ref());
        }
        out.meshes.printed.push(prints);
        out.meshes.visible.push(placed.show);
        out.attached.push(emission.insert.is_some());
        out.meshes.links.push(emission.link.clone());
        out.meshes.named.push(info.frame.clone());
        out.meshes.inserts.push(emission.insert.as_ref().map(|i| fab_plate::Insert {
            into: part_id(&inst.name, &p.solids[emitted[i.into.as_str()].bodies[0]].id),
            clearance: i.clearance,
            embed: i.embed,
            melt: i.melt.clone(),
        }));
        out.meshes.parts.push(part);
        out.meshes.render.push(rm);
        let node = nodes[placed.solid];
        out.meshes.part_shapes.push(match &graph.node(node).op {
            _ if field.is_some() => Some(ViewShape::Field(graph.clone(), node)),
            makepad_csg_graph::Op::Brep { .. } => Some(ViewShape::Exact(graph.clone(), node)),
            _ => None,
        });
        // Joint booleans mesh their operands, but those vertices approximate the
        // surface. Keep the analytic solid for the bed contact proof.
        out.part_rests.push(field.as_ref().map(|(_, s, key)| (s.clone(), *key)).or_else(|| crate::assembly_rest::shape(graph, node).map(|s| { let key = s.key(); (Arc::new(s), key) })));
        out.part_solids.push(field.as_ref().map(|(_, s, _)| s.clone()).or_else(|| crate::assembly_rest::solid(graph, node).map(Arc::new)));
        out.part_volumes.push(field.as_ref().filter(|_| self.graph.draft == 1.0).map(|(_, shape, key)| {
            let v = |p: [f64; 3]| makepad_csg_math::Vec3d::new(p[0], p[1], p[2]);
            let cell = field_cell(graph, node).unwrap_or_else(|| makepad_csg_sdf::default_cell(v(shape.min), v(shape.max), self.graph.finest_cell));
            match volume_known(*key, cell) {
                Some(volume) => FieldVolume::known_at(volume),
                None => {
                    let (shape, key) = (shape.clone(), *key);
                    FieldVolume::pending(move || volume_of(&shape, key, cell))
                }
            }
        }));
        out.part_fields.push(field);
        out.meshes.handles.push(PartHandles { part: Some(id.clone()), place: Some(group.clone()), at: placed.at, z: placed.z, rotate: placed.rotate, scale: placed.scale, drop: placed.drop, hidden: placed.hidden });
        out.placements.insert(group.clone(), Placement { at: placed.at, z: placed.z, rotate: placed.rotate, scale: placed.scale, drop: placed.drop });
        out.part_group.push(group);
        out.meshes.part_src.push((ii, placed.solid));
        Ok(Some(color))
    }

    /// Bounds of the solids that are part of placed ones (for highlights and handles), and of the
    /// areas the script marks. `fields`: per placed solid, its field.
    fn bound_inner_solids(&mut self, site: &InstanceSite<'_>, fields: &[Option<Arc<makepad_csg_graph::SdfShape>>], cancelled: Option<&dyn Fn() -> bool>, objects: &mut [ObjectInfo]) {
        let InstanceSite { inst, graph, nodes, base, .. } = *site;
        let p = &inst.script.program;
        // Bounds of the solids that are part of placed ones (for highlights and handles), no
        // search (a highlight needs no tight box): inside a placed field, its subtree tagged
        // with the solid (every operand is lowered into the part's field, a carve's box
        // cutter too, and nothing is meshed for them); a field of its own, its node's box.
        for i in 0..p.solids.len() {
            let Some(r) = inst.placed.iter().position(|pl| is_within(p, i, pl.solid)) else { continue };
            if objects[base + i].bounds.is_some() {
                continue;
            }
            let root_field = fields[r].as_deref();
            if let Some(b) = root_field.and_then(|f| tagged_bounds(&f.root, makepad_csg_sdf::part_id(&p.solids[i].id))) {
                objects[base + i].bounds = Some(b);
            } else if let Some((_, shape)) = field_of(graph, nodes[i], &p.solids[i].id) {
                objects[base + i].bounds = Some((shape.min, shape.max));
            } else if self.mesh_fields || root_field.is_none() {
                let bkey = graph.node(nodes[i]).key;
                if let Some(&cached) = self.brep_bounds_cache.get(&bkey) {
                    objects[base + i].bounds = Some(cached);
                } else if let Some(Ok((min, max))) = self.graph.brep_bounds(graph, nodes[i]) {
                    if self.brep_bounds_cache.len() > 512 {
                        self.brep_bounds_cache.clear();
                    }
                    self.brep_bounds_cache.insert(bkey, (min, max));
                    objects[base + i].bounds = Some((min, max));
                } else if let Ok(m) = self.graph.mesh(graph, nodes[i], cancelled) {
                    objects[base + i].triangles = m.triangles.len();
                    objects[base + i].bounds = mesh_bounds(&m);
                }
            }
        }
        // The areas the script marks (`m.no_trees`, `m.settings`): their own boxes, for
        // their handles and the gizmo.
        for i in crate::program::area_solids(p) {
            if objects[base + i].bounds.is_some() {
                continue;
            }
            if let Some((_, shape)) = field_of(graph, nodes[i], &p.solids[i].id) {
                objects[base + i].bounds = Some((shape.min, shape.max));
            } else if let Some(Ok((min, max))) = self.graph.brep_bounds(graph, nodes[i]) {
                objects[base + i].bounds = Some((min, max));
            } else if let Ok(m) = self.graph.mesh(graph, nodes[i], cancelled) {
                objects[base + i].triangles = m.triangles.len();
                objects[base + i].bounds = mesh_bounds(&m);
            }
        }
    }

    /// What the built bodies report of themselves, one line each.
    fn body_notes(&self, p: &Program, file: &str, graph: &Graph, nodes: &[NodeId]) -> Vec<String> {
        // A flaw belongs to the body handed out, including its placement. A split's
        // pin note belongs to the cut under its placement, and its pieces say it once.
        let mut body_notes = Vec::new();
        for (s, &node) in p.solids.iter().zip(nodes) {
            let (line, col) = s.loc.unwrap_or((1, 1));
            if s.proto == "Split" {
                if let Some(StepNote::SplitWithoutPins(no_room)) = self.graph.note(&p.graph, made_node(&p.graph, s.node)) {
                    let text = format!("{file}:{line}:{col}: {}", split_without_pins(no_room));
                    if !body_notes.contains(&text) {
                        body_notes.push(text);
                    }
                }
            }
            if self.modelling == crate::Modelling::Fast && matches!(graph.node(node).op, makepad_csg_graph::Op::Brep { .. })
                && self.graph.note(graph, node) == Some(StepNote::FailsFullCheck)
            {
                body_notes.push(format!("{file}:{line}:{col}: this shape builds and can be printed, but the modelling kernel's full check reports a small flaw in it, in Fast and in Exact alike. Another CAD tool may reject an export of it."));
            }
        }
        body_notes
    }

    fn plan_and_layout_plate(
        &mut self, c: &Compiled, arrange_gap: Option<f64>, instances: InstanceMeshes, build: &mut MeshBuild,
        mapped: &Mapped, steps: &Steps<'_>, plate_step: Option<&makepad_jobs::JobReporter>,
    ) -> Result<LaidOutPlate, Failure> {
        let InstanceMeshes { mut meshes, placements, part_group, attached, part_fields, part_volumes, part_rests, part_solids, .. } = instances;
        let PlacementMeshes { parts, render, part_src, part_colors, printed, .. } = &mut meshes;
        let MeshBuild { colors, warnings, built, .. } = build;
        let inks = &mapped.inks;
        let empty = HashMap::new();
        let view_inks = if self.printer_linked { inks } else { &empty };
        let print_steps: Vec<Option<Vec<makepad_csg_graph::BrepStep>>> = part_src
            .iter()
            .zip(&part_fields)
            .map(|((ii, s), field)| {
                let inst = &c.instances[*ii];
                // A sculpted B-Rep slices its field. An ordinary exact body keeps its
                // print-tolerance recipe unless the drag is showing its draft.
                if field.is_some() || self.draft.as_ref().is_some_and(|(i, _)| *i == inst.name) {
                    return None;
                }
                let (graph, node) = (&inst.script.program.graph, inst.script.program.solids[*s].node);
                matches!(graph.node(node).op, makepad_csg_graph::Op::Brep { .. }).then(|| makepad_csg_graph::eval::brep_steps(graph, node))
            })
            .collect();
        let by_object = c.settings.iter().rev().find(|(k, _)| k == "print_sequence").is_some_and(|(_, v)| v == "by object");
        let requested = arrange_gap.unwrap_or(DEFAULT_ARRANGE_GAP);
        let gap = shelf_gap(&self.machine, by_object, requested);
        if self.auto_arrange && gap > requested {
            warnings.push(format!("Object-by-object printing raised the arrange gap from {requested} mm to {gap} mm for toolhead clearance."));
        }
        // A grown pattern grows on its part's own shape in the model frame: a mesh part's before
        // the layout turns and moves it (exactly the model's, under TO_PRINTER), so where it
        // stands never changes the pattern.
        let pattern_meshes: Vec<Option<Arc<PartMesh>>> = parts
            .iter()
            .zip(part_src.iter())
            .map(|(part, (ii, s))| {
                let inst = &c.instances[*ii];
                let op = inst.script.paint.get(&inst.placed_of(*s)?.solid)?;
                (op.program.has_patterns() && !part.mesh.triangles.is_empty()).then(|| Arc::new(PartMesh { positions: part.mesh.positions.iter().map(|q| apply_affine(&FROM_PRINTER, *q)).collect(), triangles: part.mesh.triangles.clone() }))
            })
            .collect();
        // What each part's paint prints with, before the layout places it.
        let mut picture_errors = Vec::new();
        let mut plans: Vec<Option<PaintPlan>> = parts
            .iter()
            .zip(part_src.iter())
            .map(|(part, (ii, s))| {
                let inst = &c.instances[*ii];
                let placed = inst.placed_of(*s)?;
                let op = inst.script.paint.get(&placed.solid)?;
                // a body filled whole prints in that material as its own (its colour, above): the
                // paint is what goes over it after
                let op = match op.whole() {
                    Some((_, after)) if after.program.is_empty() => return None,
                    Some((_, after)) => after,
                    None => op.clone(),
                };
                let op = op.bind(&c.strokes);
                // a picture's raster is made from the filaments it prints with: its first guess's,
                // else the job's print colours (each a filament the printer loads), as they show
                let mut pictures = Vec::new();
                let op = if op.program.has_rasters() {
                    let loaded: Vec<(String, [f32; 3])> = colors.iter().filter(|c| !c.implicit).map(|c| (c.name.clone(), shown_color(colors, inks, &c.name))).collect();
                    let mut palette = (*op.palette).clone();
                    for spec in crate::picture::raster_specs(&op.program) {
                        let set = match crate::picture::set_of(spec, &loaded, &self.calibrated) {
                            Ok(set) => set,
                            Err(e) => {
                                picture_errors.push(format!("'{}': {e}", part.name));
                                continue;
                            }
                        };
                        let slots: Vec<u8> = set
                            .filaments
                            .iter()
                            .map(|f| {
                                let w = crate::paint::Swatch { rgb: f.colour, name: Some(f.name.clone()) };
                                let i = palette.iter().position(|p| *p == w).unwrap_or_else(|| {
                                    palette.push(w);
                                    palette.len() - 1
                                });
                                (i + 1).min(255) as u8
                            })
                            .collect();
                        pictures.push((fab_paint_field::raster::RasterSpec::key(spec), set, slots));
                    }
                    crate::paint::ObjectPaint { program: op.program, palette: Arc::new(palette), settings: op.settings }
                } else {
                    op
                };
                let own = fab_plate::paint::PaintColor { rgb: [part.color[0], part.color[1], part.color[2]], color: None, filament: None, nozzle: None };
                let colors: Vec<fab_plate::paint::PaintColor> = std::iter::once(own)
                    .chain(op.palette.iter().map(|w| {
                        let name = swatch_color(&placed.paint, w, colors);
                        fab_plate::paint::PaintColor { rgb: display_color(colors, view_inks, self.colour_mode, &name), color: Some(name), filament: None, nozzle: None }
                    }))
                    .collect();
                Some(PaintPlan { op, pictures, colors })
            })
            .collect();
        // All swatches are known now, including a design colour first supplied by another part.
        for ((part, name), plan) in parts.iter_mut().zip(part_colors.iter()).zip(&mut plans) {
            let own = display_color(colors, view_inks, self.colour_mode, name);
            part.color[..3].copy_from_slice(&own);
            if let Some(plan) = plan {
                plan.colors[0].rgb = own;
            }
        }
        // Each object stands where every nozzle its colours print with reaches.
        let nozzles = object_nozzles(&plans, part_colors, printed, &attached, &part_group, colors, mapped);
        let (model_to_plate, frames, in_part, rest_gaps, unplaced) = layout(&self.machine, &self.rim, by_object, gap, self.auto_arrange, &mut self.frozen_slots, parts, render, &placements, &part_group, &nozzles, &part_fields, &part_rests, &part_solids, &attached, layer_height(&c.settings), &mut |shape, key, m| extent_of(shape, key, m));
        steps.halt()?;
        warnings.extend(unplaced.into_iter().map(|(g, size)| no_room(&self.machine, &g, size, &nozzles[&g])));
        for ((part, steps), m) in parts.iter_mut().zip(print_steps).zip(&model_to_plate) {
            // A drag slices what it shows; the finished part slices at print tolerance.
            part.print_mesh = steps.map(|steps| print_mesh(steps, *m, self.print_chord, self.modelling));
        }
        let fields: Vec<Option<PartField>> = part_fields
            .into_iter()
            .zip(&model_to_plate)
            .zip(&in_part)
            .zip(part_volumes)
            .map(|(((f, m), (to_part, bounds, bottom_gap)), volume)| {
                f.map(|(node, shape, key)| {
                    let stretched = Stretched::of(&shape, m, to_part);
                    PartField { node, key, shape, to_printer: *m, to_part: *to_part, bounds: *bounds, bottom_gap: *bottom_gap, volume: volume.map(|v| v.scaled(det3(to_part).abs())), stretched }
                })
            })
            .collect();
        // How far a field part may sit into the bed is said, never silent.
        for ((part, f), attached) in parts.iter().zip(&fields).zip(&attached) {
            if *attached { continue; }
            match f.as_ref().map(|f| f.bottom_gap) {
                Some(Some(gap)) if gap > EXTENT_TOL => warnings.push(format!("'{}' may sit up to {gap:.3} mm into the bed: its field's bottom is proven only that close (a Splash field's bounds should be its solid's box)", part.name)),
                Some(None) => warnings.push(format!("'{}' rests on its field's box (no solid point of it was found): it may stand off the bed", part.name)),
                _ => {}
            }
        }
        // And an assembly part's, where the shape it rests by may reach below its object's rest.
        for (i, gap) in rest_gaps {
            warnings.push(format!("'{}' may sit up to {gap:.3} mm into the bed: the bottom of the shape it rests on is proven only that close", parts[i].name));
        }
        steps.halt()?;
        let cancelled = steps.cancelled;
        let stop = || cancelled.is_some_and(|c| c());
        if let Some(step) = plate_step {
            step.stage("painting", None, Some(0.4));
        }
        let nozzle = self.profile.nozzle;
        let paint: Vec<Option<Arc<PartPaint>>> = parts
            .iter()
            .zip(&model_to_plate)
            .zip(part_src.iter())
            .zip(&fields)
            .zip(&pattern_meshes)
            .zip(plans)
            .map(|(((((part, m), (ii, s)), field), pattern_mesh), plan)| {
                let PaintPlan { op, pictures, colors } = plan?;
                // each picture's raster made from its filaments; per picture its tile and the
                // slots of its filaments, for the face the views show
                let mut faces: Vec<(u64, Arc<dyn fab_paint_field::raster::RasterSpec>, fab_colour::tile::Tile, Vec<u8>)> = Vec::new();
                let program = if op.program.has_rasters() {
                    Arc::new(op.program.resolve_rasters(&mut |r| {
                        let spec = r.spec.as_any().downcast_ref::<crate::picture::Spec>()?;
                        let (_, set, slots) = pictures.iter().find(|p| p.0 == r.spec.key())?;
                        let (grid, tile) = crate::picture::grid(spec, set, nozzle);
                        faces.push((r.spec.key(), r.spec.clone(), tile, slots.clone()));
                        Some((grid, slots.clone()))
                    }))
                } else {
                    op.program
                };
                let from_printer = invert_affine(m)?;
                // a smooth-region flood is resolved on this part's current surface
                let program = if program.has_floods() {
                    Arc::new(program.resolve_floods(&mut |seed, angle| flood_on(part, field.as_ref(), &from_printer, seed, angle)))
                } else {
                    program
                };
                // a grown pattern grows on this part's current shape
                let program = if program.has_patterns() {
                    let mut k = 0;
                    Arc::new(program.resolve_patterns(&mut |g| {
                        k += 1;
                        grow_on(field.as_ref(), pattern_mesh.as_ref(), g, &part.object, k, self.patterns_wait, &stop)
                    }))
                } else {
                    program
                };
                // a weave paints whole links: each takes the material the fill gives at its centre
                let program = match crate::weave::links_of(&built[*ii].graph, built[*ii].nodes[*s]) {
                    Some((links, local)) => Arc::new(crate::weave::paint_by_link(&program, &links, &local)),
                    None => program,
                };
                // a field region with no box of its own reads as steep as it is over this part
                let program = if program.has_unboxed_fields() {
                    let b = part.bounds();
                    Arc::new(program.resolve_slopes((b.min, b.max), &from_printer))
                } else {
                    program
                };
                // a picture's face shows its stacks' colours, after the slots it prints with
                let seen = (!faces.is_empty()).then(|| {
                    let mut shown: Vec<[f32; 3]> = colors.iter().map(|c| c.rgb).collect();
                    let program = program.resolve_rasters(&mut |r| {
                        let (_, spec, tile, slots) = faces.iter().find(|f| f.0 == r.spec.key())?;
                        let spec = spec.as_any().downcast_ref::<crate::picture::Spec>()?;
                        let (grid, inks) = crate::picture::face_view(spec, tile, slots.len(), 255usize.saturating_sub(shown.len()));
                        let base = shown.len();
                        shown.extend(&inks);
                        Some((grid, slots.iter().copied().chain((0..inks.len()).map(|k| (base + k) as u8)).collect()))
                    });
                    (Arc::new(program), shown)
                });
                let clay = field.as_ref().and_then(|f| ClayPaint::of(&f.shape, &colors));
                Some(Arc::new(PartPaint { program, colors, settings: op.settings.clone(), to_printer: *m, stretch: fab_plate::stretch(&from_printer), from_printer, seen, clay }))
            })
            .collect();
        for (part, p) in parts.iter_mut().zip(&paint) {
            part.paint = p.as_ref().map(spatial_paint);
        }
        warnings.extend(picture_errors);
        // a picture part prints with the settings its grid needs, under its placement's own
        for (part, (ii, s)) in parts.iter_mut().zip(part_src.iter()) {
            let inst = &c.instances[*ii];
            let Some(arg) = inst.placed_of(*s).and_then(|placed| inst.script.program.solids[placed.solid].picture.as_ref()) else { continue };
            let mut print = crate::picture::settings(arg, nozzle);
            print.retain(|(k, _)| !part.print.iter().any(|(o, _)| o == k));
            print.append(&mut part.print);
            part.print = print;
        }
        Ok(LaidOutPlate { meshes, model_to_plate, frames, fields, paint, gap, by_object })
    }

    fn partition_printed_and_excluded(&self, c: &Compiled, layout: LaidOutPlate, build: &mut MeshBuild, mapped: &Mapped) -> PartitionedPlate {
        let LaidOutPlate { meshes, model_to_plate, frames, fields, paint, gap, by_object } = layout;
        let PlacementMeshes { parts, render, handles, printed, visible, mut links, mut named, mut inserts, part_src, part_shapes, part_colors } = meshes;
        let MeshBuild { built, colors, warnings, .. } = build;
        // Layout includes every placement so toggling print never shifts its neighbours.
        // Split before checks, fields, mechanics and slicing expose their indexed arrays.
        let printed_hosts: std::collections::HashSet<&str> = parts.iter().zip(&printed)
            .filter(|(_, printed)| **printed).map(|(p, _)| p.object.as_str()).collect();
        for insert in &mut inserts {
            if insert.as_ref().is_some_and(|i| !printed_hosts.contains(i.into.as_str())) {
                *insert = None;
            }
        }
        drop(printed_hosts);
        let mut excluded = Vec::new();
        let mut excluded_paint = Vec::new();
        let mut excluded_fields = Vec::new();
        let mut excluded_src = Vec::new();
        let (mut kept_shapes, mut excluded_shapes) = (Vec::new(), Vec::new());
        let (mut kept_parts, mut kept_render, mut kept_handles, mut kept_matrices, mut kept_frames,
            mut kept_fields, mut kept_paint, mut kept_src) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(),
            Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (i, (((((((mut part, rm), h), matrix), frame), field), paint), src)) in parts.into_iter()
            .zip(render).zip(handles).zip(model_to_plate).zip(frames).zip(fields).zip(paint).zip(part_src).enumerate() {
            if !visible[i] { continue; }
            if printed[i] { kept_shapes.push(part_shapes[i].clone()) } else { excluded_shapes.push(part_shapes[i].clone()) }
            if printed[i] {
                // a mesh part whose mesh did not change keeps the one it had: what keys a part
                // by its mesh (the Force study's samples) sees the same part, and its change
                // below compares pointers only
                let frame = match self.last_parts.iter().find(|(o, ..)| *o == part.object) {
                    Some((_, old, None, _)) if field.is_none() && !Arc::ptr_eq(&old.local, &frame.local) && *old.local == *frame.local => PartFrame { local: old.local.clone(), offset: frame.offset },
                    _ => frame,
                };
                kept_parts.push(part);
                kept_render.push(rm);
                kept_handles.push(h);
                kept_matrices.push(matrix);
                kept_frames.push(frame);
                kept_fields.push(field);
                kept_paint.push(paint);
                kept_src.push(src);
            } else {
                part.print_mesh = None;
                let colors = paint.as_ref().map(|p| Arc::new(fab_plate::paint::PartPaint { colors: p.colors.clone(), tri: Vec::new() }));
                excluded.push(ExcludedPart { part, link: links[i].take(), frame: named[i].take(), insert: inserts[i].take(), render: rm, handles: h, model_to_plate: matrix, paint: colors });
                excluded_paint.push(paint);
                excluded_fields.push(field);
                excluded_src.push(src);
            }
        }
        let shown_colors = || part_colors.iter().zip(&printed).zip(&visible).filter(|(_, shown)| **shown).map(|(cp, _)| cp);
        let part_colors: Vec<String> = shown_colors().filter(|(_, p)| **p).chain(shown_colors().filter(|(_, p)| !**p)).map(|(c, _)| c.clone()).collect();
        let (parts, render, handles, model_to_plate, frames, fields, mut paint, part_src) =
            (kept_parts, kept_render, kept_handles, kept_matrices, kept_frames, kept_fields, kept_paint, kept_src);
        let tools = job_tools(mapped, colors, &parts, &part_colors);
        paint.iter_mut().chain(excluded_paint.iter_mut()).for_each(|p| paint_tools(p, &tools));
        let weaves = part_src
            .iter()
            .zip(&model_to_plate)
            .zip(&paint)
            .enumerate()
            .filter_map(|(k, (((ii, s), m), p))| {
                let b = &built[*ii];
                let (links, local) = crate::weave::links_of(&b.graph, b.nodes[*s])?;
                // each link's colour is its paint's (the paint gives every link one material)
                let slots = p.as_ref().map_or_else(|| vec![0; links.loops.len()], |p| crate::weave::link_slots(&p.program, &links, &local));
                Some(crate::weave::WeavePart::new(k, links, crate::weave::compose(m, &local), slots))
            })
            .collect();
        let features_of = |(ii, s): &(usize, usize)| {
            let inst = &c.instances[*ii];
            let f = inst.placed_of(*s).and_then(|pl| inst.script.object(&pl.object)).map(|o| crate::paint::features(&inst.script.program, o)).unwrap_or_default();
            Arc::new(f)
        };
        let features = part_src.iter().map(&features_of).collect();
        let excluded_features = excluded_src.iter().map(features_of).collect();
        let study_of = |(ii, s): &(usize, usize)| {
            let inst = &c.instances[*ii];
            inst.placed_of(*s).and_then(|pl| inst.script.study.get(&pl.object)).cloned()
        };
        let studies = part_src.iter().map(&study_of).collect();
        let excluded_studies = excluded_src.iter().map(study_of).collect();
        let hands = part_src.iter().map(|(ii, s)| crate::mech::hands(&c.instances[*ii].script.program).into_iter().filter(|(solid, _)| solid == s).map(|(_, at)| at).collect()).collect();
        let paint_keys: Vec<u64> = paint.iter().map(|p: &Option<Arc<PartPaint>>| p.as_ref().map_or(0, |p| p.key())).collect();
        let changes: Vec<PartChange> = parts
            .iter()
            .zip(&frames)
            .zip(&fields)
            .zip(&paint_keys)
            .map(|(((part, frame), field), pk)| match self.last_parts.iter().find(|(o, _, _, _)| *o == part.object) {
                None => PartChange::New,
                // Paint changed: the part slices again, nothing of its shape is rebuilt.
                Some((_, _, _, old_pk)) if old_pk != pk => PartChange::Reshaped(whole(&part.bounds(), frame.offset)),
                Some((_, old, old_key, _)) => match (field, old_key) {
                    // A field part: its field is what changed or not.
                    (Some(f), Some(k)) if f.key == *k => if old.offset == frame.offset { PartChange::Same } else { PartChange::Moved },
                    (Some(_), _) | (None, Some(_)) => PartChange::Reshaped(whole(&part.bounds(), frame.offset)),
                    (None, None) => part_change(old, frame),
                },
            })
            .collect();
        let last_parts: Vec<_> = parts.iter().zip(&frames).zip(&fields).zip(&paint_keys).map(|(((p, f), field), pk)| (p.object.clone(), f.clone(), field.as_ref().map(|f| f.key), *pk)).collect();
        let mut plate = Plate { parts, excluded, settings: c.settings.clone() };
        plate.map_colors(&part_colors, &|n| tools.get(n).copied());
        warnings.extend(melt_warnings(&plate));
        let reports = machine::check(&self.machine, &plate);
        PartitionedPlate {
            plate, render, handles, model_to_plate, frames, fields, paint, features, studies, part_src,
            kept_shapes, excluded_fields, excluded_paint, excluded_features, excluded_studies, excluded_src,
            excluded_shapes, part_colors, hands, weaves, changes, last_parts, reports, gap, by_object,
        }
    }

    fn hash_and_finish_evaluated(
        &mut self, c: &Compiled, arrange_gap: Option<f64>, build: MeshBuild, partitioned: PartitionedPlate,
        steps: &Steps<'_>, plate_step: Option<&makepad_jobs::JobReporter>, started: std::time::Instant, meshed_ms: f64,
    ) -> Result<Evaluated, Failure> {
        let MeshBuild { objects, built, mechs, expects, pending_clay_tier3, colors, warnings } = build;
        let PartitionedPlate {
            plate, render, handles, model_to_plate, frames, fields, paint, features, studies, part_src,
            kept_shapes, excluded_fields, excluded_paint, excluded_features, excluded_studies, excluded_src,
            excluded_shapes, part_colors, hands, weaves, changes, last_parts, reports, gap, by_object,
        } = partitioned;
        let mut content = Sha256::new();
        for inst in &c.instances {
            content.update(inst.name.as_bytes());
            content.update(&[0]);
            content.update(inst.script.source().as_bytes());
            content.update(&inst.script.generated_key);
            // The host inputs it read and the libraries it ran with: an input that moved rebuilds
            // the same source into other geometry, and that geometry is what a slice is made from.
            for (kind, name) in &inst.script.program.inputs_read {
                content.update(&[1]);
                content.update(kind.as_bytes());
                content.update(&[0]);
                content.update(name.as_bytes());
                content.update(&[0]);
                match inst.script.env.inputs.stamp(&(kind.clone(), name.clone())) {
                    Some(stamp) => content.update(&stamp),
                    None => content.update(&[0]),
                }
            }
            for lib in inst.script.env.libraries.iter() {
                content.update(&[2]);
                content.update(lib.file.as_bytes());
                content.update(&[0]);
                content.update(lib.source.as_bytes());
            }
            // Its parameter values (a project's per-instance values build other geometry from
            // the same source), and a live drag's draft (a draft mesh is not the built one).
            for q in &inst.script.program.params {
                content.update(&q.call.value.to_bits().to_le_bytes());
            }
            let draft = self.draft.as_ref().filter(|(i, _)| *i == inst.name).map_or(1.0, |(_, f)| *f);
            content.update(&draft.to_bits().to_le_bytes());
            content.update(format!("{:?}", inst.placed).as_bytes());
            // The strokes it reads: a stroke recompiles no script and moves nothing placed, yet
            // what it paints or sculpts is what a slice is made from.
            for file in crate::program::strokes_files(inst.script.source()) {
                if let Some(log) = c.strokes.get(&file) {
                    content.update(file.as_bytes());
                    content.update(&log.key().to_le_bytes());
                    content.update(format!("{:?}", log.palette).as_bytes());
                }
            }
        }
        // The project's print colours: what the parts and their paint print and show as.
        content.update(format!("{:?}", c.colors).as_bytes());
        // The calibrated sets its pictures print with.
        content.update(format!("{:?}", self.calibrated).as_bytes());
        // The tolerance its exact parts slice at.
        content.update(&self.print_chord.to_bits().to_le_bytes());
        content.update(&[self.modelling as u8]);
        // What the job prints round the parts: where the layout puts them.
        content.update(format!("{:?}", self.rim).as_bytes());
        if gap != DEFAULT_ARRANGE_GAP || by_object {
            content.update(b"arrange");
            content.update(&[by_object as u8]);
            content.update(&gap.to_bits().to_le_bytes());
        }
        if !self.auto_arrange {
            content.update(b"design_frozen");
            for (g, xy) in &self.frozen_slots {
                content.update(g.as_bytes());
                content.update(&[0]);
                content.update(&xy[0].to_bits().to_le_bytes());
                content.update(&xy[1].to_bits().to_le_bytes());
            }
        }
        // Calibrated joints and weaves can change the printable solids under the same script.
        content.update(b"part_nodes");
        for &(ii, s) in &part_src {
            content.update(&built[ii].graph.node(built[ii].nodes[s]).key);
        }
        for (ex, &(ii, s)) in plate.excluded.iter().zip(&excluded_src) {
            if ex.insert.is_some() {
                content.update(b"insert_node");
                content.update(&built[ii].graph.node(built[ii].nodes[s]).key);
            }
        }
        let built_count = self.graph.built;
        steps.halt()?;
        if let Some(step) = plate_step {
            step.stage("checking it prints", None, Some(0.8));
        }
        let (mut printability, overlaps) = if self.draft.is_some() && !self.draft_printability {
            (fab_printability::Report::default(), None)
        } else {
            let (p, o) = analyse_plate_known(&self.machine, &plate, &fields, &self.materials, None);
            (p, Some(o))
        };
        // A texture finer than a line or shallower than a layer: warned, still sliced.
        if self.draft.is_none() || self.draft_printability {
            for (part, field) in plate.parts.iter().zip(&fields) {
                let Some(f) = field else { continue };
                let mut found = Vec::new();
                makepad_csg_sdf::texture::textures(&f.shape.root, &mut found);
                if found.is_empty() {
                    continue;
                }
                let b = part.bounds();
                let at = [(b.min[0] + b.max[0]) * 0.5, (b.min[1] + b.max[1]) * 0.5, b.max[2]];
                let found: Vec<(f64, f64)> = found.iter().map(|t| (t.feature, t.depth)).collect();
                printability.issues.extend(fab_printability::texture_issues(&part.object, at, fab_printability::Footprint::of_bounds(b), &found, &self.materials));
                printability.sort();
            }
        }
        // Extract exact model-frame intersection seam curves for merged B-rep solids (`// Fab merge:`).
        // Cached by `(object, merged_body_key)` and skipped for the actively drafted instance during
        // transient drags so `Want::Entities` + face-naming never stalls interactive drags.
        let mut seams = Vec::new();
        for (object, &(ii, s)) in plate.parts.iter().map(|p| p.object.as_str()).zip(&part_src)
            .chain(plate.excluded.iter().map(|p| p.part.object.as_str()).zip(&excluded_src))
        {
            if !c.instances[ii].script.source().contains("// Fab merge:") {
                continue;
            }
            let body_node = built[ii]
                .ids
                .iter()
                .position(|id| id == "merged_body")
                .map(|idx| built[ii].nodes[idx])
                .unwrap_or(built[ii].nodes[s]);
            let body_key = built[ii].graph.node(body_node).key;
            let cache_key = (object.to_string(), body_key);
            if let Some(cached) = self.seam_cache.get(&cache_key) {
                if let Some(seam) = cached {
                    seams.push(seam.clone());
                }
                continue;
            }
            if self.draft.as_ref().is_some_and(|(di, _)| *di == c.instances[ii].name) {
                continue;
            }
            if let Some(Ok((edges, faces))) = self.graph.brep_entities(&built[ii].graph, body_node) {
                let extracted = extract_evaluated_seam(object, &edges, &faces, Some(body_key));
                if self.seam_cache.len() > 64 {
                    self.seam_cache.clear();
                }
                self.seam_cache.insert(cache_key, extracted.clone());
                if let Some(seam) = extracted {
                    seams.push(seam);
                }
            }
        }
        // past its last stop, this build is what the next one is told apart from
        self.last_parts = last_parts;
        self.last = Some(built);
        // Clay of the parts this build made (shown or not) is kept; the rest has no part.
        self.clay_regen.retain(&|part| objects.iter().any(|o| o.name == part));
        let mut ev = Evaluated {
            modelling: self.modelling,
            arrange_gap,
            view: View { chord: self.graph.brep_chord, meshes: self.mesh_fields },
            viewed: vec![false; kept_shapes.len() + excluded_shapes.len()],
            shapes: kept_shapes.into_iter().chain(excluded_shapes).collect(),
            handles,
            printability: Arc::new(printability),
            overlaps,
            content: content.finish(),
            plate,
            render,
            objects,
            reports,
            machine: self.machine.clone(),
            rim: self.rim,
            warnings,
            millis: started.elapsed().as_secs_f64() * 1000.0,
            model_to_plate,
            built: built_count,
            frames,
            changes,
            phases: vec![("solids", meshed_ms), ("plate", started.elapsed().as_secs_f64() * 1000.0 - meshed_ms)],
            clay_anchors: clay_anchors(&fields),
            pending_clay_tier3,
            fields,
            paint,
            features,
            excluded_paint,
            excluded_fields,
            excluded_features,
            studies,
            excluded_studies,
            hands,
            mech: mechs.into_iter().map(Arc::new).collect(),
            expects,
            weaves,
            calls: c.instances.iter().flat_map(|i| &i.script.program.host_calls).map(|h| LibraryCall { board: h.board.clone(), function: h.function.clone(), args: h.args.clone() }).collect(),
            profile: self.profile.clone(),
            colors,
            part_colors,
            mapped: self.mapped.clone(),
            colour_mode: self.colour_mode,
            printer_linked: self.printer_linked,
            taken: self.taken(c),
            drifted: Vec::new(),
            lost: Vec::new(),
            seams,
        };
        // Its parts shown as the view shows them: a display mesh that fails says so and shows
        // as the model made it.
        match self.view_meshes(&ev) {
            Ok(meshes) => ev.show_as(self.view, meshes),
            Err(e) => ev.warnings.push(e),
        }
        Ok(ev)
    }

    /// What the exact solids that name edges or faces took at this build: one lookup in the
    /// engine's kept steps per such solid, nothing built.
    fn taken(&self, c: &Compiled) -> Vec<Taken> {
        use makepad_csg_graph::{BrepOp, Open, Op};
        let mut out = Vec::new();
        for inst in &c.instances {
            let p = &inst.script.program;
            let mut seen = Vec::new();
            for s in &p.solids {
                // a placed body's step sits under its placement
                let node = match &p.graph.node(s.node).op {
                    Op::Brep { op: BrepOp::Place { .. }, inputs } if !inputs.is_empty() => inputs[0],
                    _ => s.node,
                };
                let names = match &p.graph.node(node).op {
                    Op::Brep { op: BrepOp::Fillet { edges, .. } | BrepOp::Chamfer { edges, .. }, .. } => !edges.named.is_empty(),
                    Op::Brep { op: BrepOp::BevelVertex { vertices, .. }, .. } => !vertices.named.is_empty(),
                    Op::Brep { op: BrepOp::Shell { open: Open::Faces(_), .. } | BrepOp::Pull { .. } | BrepOp::TransformFace { .. } | BrepOp::Hole { on: Some(_), .. }, .. } => true,
                    _ => false,
                };
                if !names || seen.contains(&node) {
                    continue;
                }
                seen.push(node);
                if let Some(took) = self.graph.brep_taken(&p.graph, node) {
                    out.push(Taken { part: part_id(&inst.name, &s.id), file: inst.script.file.clone(), line: s.loc.map_or(1, |l| l.0), took });
                }
            }
        }
        out
    }

    /// A placed solid as a plate part (printer frame, welded) and its render mesh. A field
    /// part (`field_box`: its box in the printer frame) has a mesh only when one was built.
    fn part(&mut self, id: &str, name: &str, placed: &Placed, color: [f32; 3], m: Option<&Arc<TriMesh>>, field_box: Option<Bounds>, warnings: &mut Vec<String>) -> (Part, RenderMesh) {
        let check_open = placed.print && field_box.is_none();
        let (print, rm, open) = match m {
            Some(arc) => {
                let ptr = Arc::as_ptr(arc) as usize;
                let hit = self.part_cache.get(&ptr).and_then(|entry| {
                    entry.src.upgrade().filter(|u| Arc::ptr_eq(u, arc)).map(|_| {
                        (entry.print.clone(), entry.render.clone(), entry.open_edges)
                    })
                });
                match hit {
                    Some((print, rm, cached_open)) => {
                        let open = if check_open {
                            if cached_open == usize::MAX { print.open_edges() } else { cached_open }
                        } else {
                            0
                        };
                        (print, rm, open)
                    }
                    None => {
                        let to_printer = |p: [f64; 3]| [p[0], -p[2], p[1]];
                        let normals = match arc.exact_normals() {
                            Some(normals) => normals.iter().map(|n| [n.x, n.y, n.z]).collect(),
                            None => corner_normals(arc),
                        };
                        let mut print = PartMesh::default();
                        let mut weld: HashMap<[u64; 3], u32> = HashMap::with_capacity(arc.vertices.len());
                        let ids: Vec<u32> = arc
                            .vertices
                            .iter()
                            .map(|v| {
                                let q = to_printer([v.x, v.y, v.z]);
                                let next = print.positions.len() as u32;
                                *weld.entry([q[0].to_bits(), q[1].to_bits(), q[2].to_bits()]).or_insert_with(|| {
                                    print.positions.push(q);
                                    next
                                })
                            })
                            .collect();
                        let mut rm = RenderMesh::default();
                        for (i, t) in arc.triangles.iter().enumerate() {
                            let w = [ids[t[0] as usize], ids[t[1] as usize], ids[t[2] as usize]];
                            if w[0] == w[1] || w[1] == w[2] || w[0] == w[2] {
                                continue;
                            }
                            print.triangles.push(w);
                            for k in 0..3 {
                                let v = arc.vertices[t[k] as usize];
                                let q = to_printer([v.x, v.y, v.z]);
                                let n = to_printer(normals[i * 3 + k]);
                                rm.indices.push(rm.positions.len() as u32);
                                rm.positions.push([q[0] as f32, q[1] as f32, q[2] as f32]);
                                rm.normals.push([n[0] as f32, n[1] as f32, n[2] as f32]);
                            }
                        }
                        let open = if check_open { print.open_edges() } else { 0 };
                        if self.part_cache.len() >= 64 {
                            self.part_cache.retain(|_, v| v.src.strong_count() > 0);
                            if self.part_cache.len() >= 64 {
                                self.part_cache.clear();
                            }
                        }
                        self.part_cache.insert(
                            ptr,
                            CachedPartMesh {
                                src: Arc::downgrade(arc),
                                print: print.clone(),
                                render: rm.clone(),
                                open_edges: if check_open { open } else { usize::MAX },
                            },
                        );
                        (print, rm, open)
                    }
                }
            }
            None => (PartMesh::default(), RenderMesh::default(), 0),
        };
        if open > 0 {
            warnings.push(format!("'{id}' is not closed ({open} open edges): it will not slice as a solid"));
        }
        let part = Part { body_of: None, print_mesh: None, paint: None, print: placed.settings.clone(), object: id.to_string(), name: name.to_string(), filament: 1, color: [color[0], color[1], color[2], 1.0], nozzle: None, mesh: print, field_bounds: field_box, field_floor: None, ..Default::default() };
        (part, rm)
    }
}

/// A hold a job puts on its own build ([`Evaluator::gate`]): a test's or an agent's, for one
/// that acts on a build still on its way.
pub struct BuildGate {
    /// The job whose build it holds: a build for any other job never runs it.
    pub job: makepad_jobs::JobId,
    /// Runs once on the build's thread as its second step begins, its bar past 0 at that
    /// step's start; the build goes on when it returns.
    pub at_second_step: Box<dyn FnOnce() + Send + Sync>,
}

/// A build's steps on the job it works for ([`makepad_jobs::current`]), each its share of the
/// job's bar by its weight: every instance's joints sized (a share for each part they mesh),
/// each placed solid built, its parts measured (a share each) and its joints fitted, then the
/// plate laid out, painted and checked. A step says what it does: "building the wheels 6/8".
/// No step begins once the build's cancel is raised: each looks first, and the second again once
/// past the gate (a load its cancel lets go of stops there).
struct Steps<'a> {
    job: Option<makepad_jobs::JobReporter>,
    /// The build's own gate, when its job put one on it.
    gate: Option<Box<dyn FnOnce() + Send + Sync>>,
    /// The build's cancel.
    cancelled: Option<&'a dyn Fn() -> bool>,
    /// The weight done and the whole's.
    done: usize,
    of: usize,
}

impl<'a> Steps<'a> {
    fn new(c: &Compiled, gate: Option<BuildGate>, cancelled: Option<&'a dyn Fn() -> bool>) -> Steps<'a> {
        let weights = c.instances.iter().map(|i| {
            let p = &i.script.program;
            joint_solids(p) + i.placed.len() + i.placed.len() + 1 + usize::from(crate::mech::jointed(p))
        });
        let job = makepad_jobs::current();
        let gate = gate.filter(|g| job.as_ref().is_some_and(|j| j.id() == g.job)).map(|g| g.at_second_step);
        Steps { job, gate, cancelled, done: 0, of: 1 + weights.sum::<usize>() }
    }

    /// The build's cancel, as a failure.
    fn halt(&self) -> Result<(), Failure> {
        if self.cancelled.is_some_and(|stop| stop()) { Err(Failure::cancelled()) } else { Ok(()) }
    }

    /// The next step, `what`, of `weight` (none: no step): its share of the job, to report in.
    /// The second passes the build's gate once its bar shows where it starts. A cancel raised
    /// before it begins, or while it waits at the gate, ends the build there.
    fn next(&mut self, what: impl Into<String>, weight: usize) -> Result<Option<makepad_jobs::JobReporter>, Failure> {
        if weight == 0 {
            return Ok(None);
        }
        self.halt()?;
        let first = self.done == 0;
        let (lo, hi) = (self.done as f32 / self.of as f32, ((self.done + weight) as f32 / self.of as f32).min(1.0));
        self.done += weight;
        let step = self.job.as_ref().map(|j| j.part(lo, hi, what));
        if let Some(gate) = if first { None } else { self.gate.take() } {
            gate();
            self.halt()?;
        }
        Ok(step)
    }

    /// [`Self::next`] as the thread's job until the scope it returns ends: what runs there (a
    /// kernel deep down) reports inside the step.
    fn enter(&mut self, what: impl Into<String>, weight: usize) -> Result<Option<makepad_jobs::CurrentScope>, Failure> {
        Ok(self.next(what, weight)?.map(|step| makepad_jobs::enter(Some(step))))
    }
}

/// The `k`th of a step's `n` even shares, `what`, as the thread's job until the scope ends.
fn share(step: Option<&makepad_jobs::JobReporter>, k: usize, n: usize, what: impl Into<String>) -> Option<makepad_jobs::CurrentScope> {
    let n = n.max(1);
    let k = k.min(n - 1);
    step.map(|s| makepad_jobs::enter(Some(s.part(k as f32 / n as f32, (k + 1) as f32 / n as f32, what))))
}

/// A solid's id as a step names it: "wheels" for `wheels.union#2`, "tie rod" for `tie_rod`.
fn shown(id: &str) -> String {
    id.split(['.', '#']).next().unwrap_or(id).replace('_', " ")
}

/// How many parts a program's joints name: each is meshed to size them (none when hands holding its parts
/// are all its joints).
fn joint_solids(p: &Program) -> usize {
    if !crate::mech::jointed(p) {
        return 0;
    }
    let mut solids: Vec<usize> = Vec::new();
    for j in &p.joints {
        for s in std::iter::once(j.a).chain(j.b).chain(j.shoe) {
            if !solids.contains(&s) {
                solids.push(s);
            }
        }
    }
    solids.len()
}

fn triangle_key(m: &PartMesh, t: [u32; 3]) -> [u64; 9] {
    let p = t.map(|i| m.positions[i as usize].map(f64::to_bits));
    let k = (0..3).min_by_key(|&k| p[k]).unwrap();
    let mut key = [0u64; 9];
    for j in 0..3 {
        key[j * 3..j * 3 + 3].copy_from_slice(&p[(k + j) % 3]);
    }
    key
}

/// A part's whole box (plate frame, `offset` taken off) as a changed region.
fn whole(b: &Bounds, offset: [f64; 3]) -> ChangedRegion {
    ChangedRegion { z: (b.min[2] - offset[2], b.max[2] - offset[2]), xy: Bounds2 { min: [b.min[0] - offset[0], b.min[1] - offset[1]], max: [b.max[0] - offset[0], b.max[1] - offset[1]] } }
}

/// How a part's frame changed: the same mesh (moved or not), or the bounds
/// of the triangles one mesh has and the other has not.
fn part_change(old: &PartFrame, new: &PartFrame) -> PartChange {
    if Arc::ptr_eq(&old.local, &new.local) || *old.local == *new.local {
        return if old.offset == new.offset { PartChange::Same } else { PartChange::Moved };
    }
    // Both triangle lists sorted by a 64-bit mix of their keys (then by
    // the full key), and one merge walk: exact, without hashing the keys
    // into a set.
    let keyed = |m: &PartMesh| -> (Vec<[u64; 9]>, Vec<(u64, u32)>) {
        let keys: Vec<[u64; 9]> = m.triangles.iter().map(|&t| triangle_key(m, t)).collect();
        let mut order: Vec<(u64, u32)> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| (k.iter().fold(0x9e37_79b9_7f4a_7c15u64, |h, &x| (h ^ x).wrapping_mul(0x0100_0000_01b3).rotate_left(29)), i as u32))
            .collect();
        order.sort_unstable_by(|x, y| x.0.cmp(&y.0).then_with(|| keys[x.1 as usize].cmp(&keys[y.1 as usize])));
        (keys, order)
    };
    let ((ka, a), (kb, b)) = (keyed(&old.local), keyed(&new.local));
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut grow = |k: &[u64; 9]| {
        for c in 0..3 {
            for i in 0..3 {
                let x = f64::from_bits(k[c * 3 + i]);
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x);
            }
        }
    };
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let order = match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) => x.0.cmp(&y.0).then_with(|| ka[x.1 as usize].cmp(&kb[y.1 as usize])),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, _) => std::cmp::Ordering::Greater,
        };
        match order {
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => {
                grow(&ka[a[i].1 as usize]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                grow(&kb[b[j].1 as usize]);
                j += 1;
            }
        }
    }
    if lo[0] > hi[0] {
        // The same triangles in another order or indexing: the same solid,
        // another mesh (what a mesh hash sees), so all of it.
        let b = new.local.bounds();
        return PartChange::Reshaped(ChangedRegion { z: (b.min[2], b.max[2]), xy: Bounds2 { min: [b.min[0], b.min[1]], max: [b.max[0], b.max[1]] } });
    }
    PartChange::Reshaped(ChangedRegion { z: (lo[2], hi[2]), xy: Bounds2 { min: [lo[0], lo[1]], max: [hi[0], hi[1]] } })
}

/// An instance's placed distance fields from its live script alone (nothing meshed):
/// (instance/solid id, shape, key). A live drag shows them before the plate is rebuilt.
pub fn part_fields(inst: &crate::program::Instance, live: &crate::program::Script, strokes: &crate::StrokeFiles) -> Vec<(String, Arc<makepad_csg_graph::SdfShape>, [u8; 32])> {
    let p = &live.program;
    let sculpt = crate::program::strokes_files(live.source()).into_iter().find_map(|f| strokes.get(&f).filter(|l| l.has_clay()).cloned());
    inst.placed
        .iter()
        .filter_map(|pl| {
            let id = &inst.script.program.solids[pl.solid].id;
            let s = p.solid(id)?;
            let (_, shape) = field_of(&p.graph, s.node, &s.id)?;
            let shape = Arc::new(match &sculpt {
                Some(strokes) if !strokes.has_shape() => crate::clay_regen::spray_field(shape, strokes, strokes.clay_pitch()),
                Some(strokes) => shape.sculpted(strokes.clone()),
                None => shape,
            });
            let key = shape.key();
            Some((part_id(&inst.name, &s.id), shape, key))
        })
        .collect()
}

/// The box of a box moved: its corners moved (a placement's `at`, `rotate`, uniform `scale`).
fn moved_box((lo, hi): ([f64; 3], [f64; 3]), at: [f64; 3], rotate: [f64; 3], scale: f64) -> ([f64; 3], [f64; 3]) {
    let m = makepad_csg_graph::eval::transform_matrix(at, rotate, [scale; 3]);
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for c in 0..8 {
        let q = [if c & 1 == 0 { lo[0] } else { hi[0] }, if c & 2 == 0 { lo[1] } else { hi[1] }, if c & 4 == 0 { lo[2] } else { hi[2] }];
        for i in 0..3 {
            let x = m[i][0] * q[0] + m[i][1] * q[1] + m[i][2] * q[2] + m[i][3];
            min[i] = min[i].min(x);
            max[i] = max[i].max(x);
        }
    }
    (min, max)
}

/// The box, in `n`'s frame, of the subtree of field `n` tagged `id`: a solid lowered into its
/// part's field, found by its tag, moved by every placement above it.
fn tagged_bounds(n: &makepad_csg_graph::SdfNode, id: u32) -> Option<([f64; 3], [f64; 3])> {
    use makepad_csg_graph::SdfNode as N;
    match n {
        N::Id { id: tag, .. } if *tag == id => makepad_csg_sdf::node_bounds(n),
        N::Transform { at, rotate, scale, of } => tagged_bounds(of, id).map(|b| moved_box(b, *at, *rotate, *scale)),
        N::Instance { places, of } => {
            let b = tagged_bounds(of, id)?;
            places.iter().map(|pl| makepad_csg_sdf::bounds::map_bounds(&b, |q| pl.out_of(q))).reduce(|a, b| (std::array::from_fn(|k| a.0[k].min(b.0[k])), std::array::from_fn(|k| a.1[k].max(b.1[k]))))
        }
        N::Deform { deform, of, .. } => tagged_bounds(of, id).map(|b| makepad_csg_sdf::deform_bounds(deform, &b)),
        N::Combine { of, .. } => of.iter().find_map(|o| tagged_bounds(o, id)),
        N::Id { of, .. } | N::Material { of, .. } | N::Bone { of, .. } | N::Shell { of, .. } | N::Round { of, .. } | N::Sculpt { of, .. } | N::Texture { of, .. } => tagged_bounds(of, id),
        _ => None,
    }
}

/// The subtree of field `n` tagged `id` as a field of its own, in `n`'s frame: a solid lowered
/// into its part's field, with every move, copy and warp above it, and none of what its
/// neighbours or the nodes above it make of it (a blend's fillet, a shell, a carve's cut).
pub fn tagged_field(n: &makepad_csg_graph::SdfNode, id: u32) -> Option<makepad_csg_graph::SdfNode> {
    use makepad_csg_graph::SdfNode as N;
    match n {
        N::Id { id: tag, .. } if *tag == id => Some(n.clone()),
        N::Transform { at, rotate, scale, of } => tagged_field(of, id).map(|f| N::Transform { at: *at, rotate: *rotate, scale: *scale, of: Box::new(f) }),
        N::Instance { places, of } => tagged_field(of, id).map(|f| N::Instance { places: places.clone(), of: Box::new(f) }),
        N::Deform { deform, of, .. } => tagged_field(of, id).map(|f| N::deform(*deform, f)),
        N::Combine { of, .. } => of.iter().find_map(|o| tagged_field(o, id)),
        N::Id { of, .. } | N::Material { of, .. } | N::Bone { of, .. } | N::Shell { of, .. } | N::Round { of, .. } | N::Sculpt { of, .. } | N::Texture { of, .. } => tagged_field(of, id),
        _ => None,
    }
}

/// Instance `inst`'s `m.expect` statements judged on its build: each named solid read from its
/// mesh as the build made it (model frame, mm; an operand's mesh is in the build's cache), a field
/// solid's size from its proven extent (the proof the layout makes for a part, shared with it). A
/// field's volume and wall are not read here (its volume is baked in the background, `fab.measure`
/// reads its wall), and a draft (a drag's, a picture's) is judged when it is built in full: those
/// answer not checked, with why. O(expects) lookups, and for `wall` one ray per expect.
fn judge_expects(mesher: &mut makepad_csg_graph::Evaluator, graph: &Graph, nodes: &[NodeId], inst: &crate::program::Instance, cancelled: Option<&dyn Fn() -> bool>) -> Vec<crate::expect::Judged> {
    use crate::expect::{judge, Judged, Measure};
    use makepad_csg_math::Vec3d;
    let p = &inst.script.program;
    let draft = mesher.draft != 1.0;
    let mut out = Vec::new();
    for e in &inst.script.expects {
        // each named solid: its mesh, or a field's proven box (model frame)
        let mut meshes: Option<Result<Vec<(String, Result<Arc<TriMesh>, Bounds>)>, String>> = None;
        let mut seen = Vec::new();
        for w in &e.wants {
            let read = match &w.measure {
                Measure::Count => Ok(e.solids.len() as f64),
                _ if draft => Err("a draft (a drag or a picture): judged when it is built in full".to_string()),
                m => {
                    let ms = meshes.get_or_insert_with(|| {
                        e.solids.iter().map(|&k| {
                            let id = &p.solids[k].id;
                            let node = *nodes.get(k).ok_or_else(|| format!("`{id}` was not built"))?;
                            if let Some((_, shape)) = field_of(graph, node, id) {
                                const MODEL: [[f64; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
                                let key = shape.key();
                                return field_extent(&shape, key, &MODEL).map(|b| (id.clone(), Err(b))).ok_or_else(|| format!("`{id}` is empty"));
                            }
                            let mesh = mesher.mesh(graph, node, cancelled).map_err(|f| format!("`{id}` did not mesh: {}", f.message))?;
                            if mesh.triangles.is_empty() {
                                return Err(format!("`{id}` is empty"));
                            }
                            Ok((id.clone(), Ok(mesh)))
                        }).collect()
                    });
                    match ms {
                        Err(why) => Err(why.clone()),
                        Ok(ms) => match m {
                            Measure::X | Measure::Y | Measure::Z => {
                                let k = match m { Measure::X => 0, Measure::Y => 1, _ => 2 };
                                let span = |r: &Result<Arc<TriMesh>, Bounds>| match r {
                                    Ok(m) => {
                                        let b = m.bounding_box();
                                        ([b.min.x, b.min.y, b.min.z][k], [b.max.x, b.max.y, b.max.z][k])
                                    }
                                    Err(b) => (b.min[k], b.max[k]),
                                };
                                let (lo, hi) = ms.iter().map(|(_, r)| span(r)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (a, b)| (lo.min(a), hi.max(b)));
                                Ok(hi - lo)
                            }
                            _ if ms.iter().any(|(_, r)| r.is_err()) => {
                                let id = ms.iter().find(|(_, r)| r.is_err()).map_or("", |(id, _)| id.as_str());
                                Err(match m {
                                    Measure::VolumeMm3 => format!("`{id}` is a field: its volume is baked in the background once the build is in (fab.inspect has it then)"),
                                    _ => format!("`{id}` is a field: its wall is read with fab.measure {{what: \"wall\"}}"),
                                })
                            }
                            // signed: an inside-out mesh would read negative, and fail plainly
                            Measure::VolumeMm3 => Ok(ms.iter().filter_map(|(_, r)| r.as_ref().ok()).map(|m| m.triangles.iter().map(|t| {
                                let (a, b, c) = (m.vertices[t[0] as usize], m.vertices[t[1] as usize], m.vertices[t[2] as usize]);
                                a.dot(b.cross(c))
                            }).sum::<f64>() / 6.0).sum()),
                            // straight in from the surface point nearest `at`, on the nearest solid
                            Measure::Wall { at } => {
                                let at = Vec3d { x: at[0], y: at[1], z: at[2] };
                                let near = ms.iter().filter_map(|(_, r)| r.as_ref().ok()).filter_map(|m| {
                                    let bvh = makepad_csg_mesh::bvh::Bvh::build(m);
                                    let (d, q, tri) = bvh.closest(at)?;
                                    Some((d, q, tri, bvh, m))
                                }).min_by(|a, b| a.0.total_cmp(&b.0));
                                match near {
                                    None => Err("no surface to measure from".into()),
                                    Some((d, _, _, _, _)) if d > 1.0 => Err(format!("`at` is {d:.2} mm off the surface: give a point on it")),
                                    Some((_, q, tri, bvh, m)) => {
                                        let n = m.triangle_normal(tri as usize);
                                        bvh.ray(q - n * 1e-6, n * -1.0, 1e4, Some(tri)).map(|(t, _)| t).ok_or_else(|| "the ray found no far side (is the solid closed?)".to_string())
                                    }
                                }
                            }
                            Measure::Count => unreachable!("counted above"),
                        },
                    }
                }
            };
            seen.push(read);
        }
        let verdicts = e.wants.iter().zip(&seen).map(|(w, s)| judge(w, s.clone())).collect();
        out.push(Judged { instance: inst.name.clone(), file: inst.script.file.clone(), expect: e.clone(), seen, verdicts });
    }
    out
}

/// A node's distance field under rigid moves and uniform scales (in the model frame).
fn field_of(g: &Graph, id: NodeId, solid_id: &str) -> Option<(NodeId, makepad_csg_graph::SdfShape)> {
    use makepad_csg_graph::{Op, SdfNode, SdfShape};
    match &g.node(id).op {
        Op::Field { shape, .. } => Some((id, shape.clone())),
        Op::Links { links, .. } => Some((
            id,
            SdfShape {
                root: SdfNode::Id { id: makepad_model_script::lang::csg_sdf::part_id(solid_id), of: Box::new(SdfNode::Links(links.clone())) },
                min: links.min,
                max: links.max,
                materials: Vec::new(),
            },
        )),
        Op::Transform { source, at, rotate, scale } if scale[0] == scale[1] && scale[1] == scale[2] && scale[0] > 0.0 => {
            let (node, inner) = field_of(g, *source, solid_id)?;
            let (min, max) = moved_box((inner.min, inner.max), *at, *rotate, scale[0]);
            Some((node, SdfShape { root: SdfNode::Transform { at: *at, rotate: *rotate, scale: scale[0], of: Box::new(inner.root) }, min, max, materials: inner.materials }))
        }
        _ => None,
    }
}

/// The cell [`field_of`]'s field meshes at, in the frame of its shape: None when it takes the
/// default for its box.
fn field_cell(g: &Graph, id: NodeId) -> Option<f64> {
    use makepad_csg_graph::Op;
    match &g.node(id).op {
        Op::Field { cell, .. } => *cell,
        Op::Transform { source, scale, .. } => field_cell(g, *source).map(|cell| cell * scale[0]),
        _ => None,
    }
}

/// The determinant of a map's linear part.
fn det3(m: &[[f64; 4]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Solid `i` is `root` or part of it.
fn is_within(p: &Program, i: usize, root: usize) -> bool {
    let mut at = Some(i);
    while let Some(j) = at {
        if j == root {
            return true;
        }
        at = p.solids[j].parent;
    }
    false
}

/// Lay the parts out by object (`group[i]` is part i's). An object's placement is its own frame,
/// whatever its shape: it turns and scales about its model origin, and its origin sits at its
/// `at` on the bed, so an edit of its shape (a cutter's eye, a param) moves no point the edit
/// leaves alone. A free object (no `at`) sits with its footprint centre at its slot in a shelf
/// pack of all objects (biggest first, centred on the bed). Either drops onto the plate by its
/// lowest body (an assembly's bodies keep their arrangement).
/// A field part (`fields[i]`) lays out by its field's extent under its frame (`extent`), never a
/// mesh: its footprint by its box, and it rests on the lowest solid point its proof found (its
/// box may reach a little lower, by what the proof left open: the part's `bottom_gap`).
/// A free object's slot lies where all of its `nozzles` reach; the free objects no such slot
/// fits come last, with their footprints (they keep the slot the bed alone gives them).
/// Attached inserts share their host's group and placement, but never size its slot or set
/// its floor. Hidden hosts stay through this step solely to supply that same frame.
fn layout(
    machine: &Machine,
    rim: &Rim,
    by_object: bool,
    gap: f64,
    auto_arrange: bool,
    frozen_slots: &mut BTreeMap<String, [f64; 2]>,
    parts: &mut [Part],
    render: &mut [RenderMesh],
    placements: &BTreeMap<String, Placement>,
    group: &[String],
    nozzles: &BTreeMap<String, Vec<usize>>,
    fields: &[Option<(NodeId, Arc<makepad_csg_graph::SdfShape>, [u8; 32])>],
    rests: &[Option<(Arc<makepad_csg_graph::SdfShape>, [u8; 32])>],
    solids: &[Option<Arc<makepad_csg_graph::SdfShape>>],
    attached: &[bool],
    layer: f64,
    extent: &mut dyn FnMut(&makepad_csg_graph::SdfShape, [u8; 32], &[[f64; 4]; 3]) -> Option<Extent>,
) -> (Vec<[[f64; 4]; 3]>, Vec<PartFrame>, Vec<([[f64; 4]; 3], Option<Bounds>, Option<f64>)>, Vec<(usize, f64)>, Vec<(String, [f64; 2])>) {
    let mut part_frames = Vec::with_capacity(parts.len());
    // Each part's frame map, field box and bottom gap before its plate offset (see
    // `PartField::to_part`).
    let mut in_part = Vec::with_capacity(parts.len());
    // Model (x, y, z) to printer (x, -z, y), then each step below on the left.
    let mut frames = vec![TO_PRINTER; parts.len()];
    let bounds_of = |parts: &[Part]| -> BTreeMap<String, Bounds> {
        let mut out: BTreeMap<&str, Bounds> = BTreeMap::new();
        for (i, (part, g)) in parts.iter().zip(group).enumerate() {
            if attached.get(i) == Some(&true) { continue; }
            let b = out.entry(g.as_str()).or_insert(Bounds::EMPTY);
            *b = b.union(&part.bounds());
        }
        out.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    };
    let before = bounds_of(parts);
    for ((((part, rm), frame), g), field) in parts.iter_mut().zip(render.iter_mut()).zip(frames.iter_mut()).zip(group).zip(fields) {
        let Some(p) = placements.get(g) else { continue };
        if p.rotate == [0.0; 3] && p.scale == [1.0; 3] {
            continue;
        }
        // About the model's origin (the printer frame's, under TO_PRINTER): scaled along the
        // printer's axes, then turned (R S). A field part's extent is proven under the whole map
        // (its sides in its own frame), so a stretch needs no factor there.
        let r = rotation_xyz(p.rotate);
        let s = p.scale;
        let k = s[0];
        let uniform = s[1] == k && s[2] == k;
        let m: [[f64; 4]; 3] = if uniform {
            std::array::from_fn(|i| [k * r[i][0], k * r[i][1], k * r[i][2], 0.0])
        } else {
            std::array::from_fn(|i| [r[i][0] * s[0], r[i][1] * s[1], r[i][2] * s[2], 0.0])
        };
        *frame = affine_mul(&m, frame);
        if let Some((_, shape, key)) = field {
            part.field_bounds = extent(shape, *key, frame).map(|e| Bounds { min: e.min, max: e.max });
        }
        let turn = |q: [f64; 3]| -> [f64; 3] {
            if uniform {
                std::array::from_fn(|i| k * (r[i][0] * q[0] + r[i][1] * q[1] + r[i][2] * q[2]))
            } else {
                std::array::from_fn(|i| m[i][0] * q[0] + m[i][1] * q[1] + m[i][2] * q[2])
            }
        };
        for q in &mut part.mesh.positions {
            *q = turn(*q);
        }
        for q in &mut rm.positions {
            let t = turn([q[0] as f64, q[1] as f64, q[2] as f64]);
            *q = [t[0] as f32, t[1] as f32, t[2] as f32];
        }
        // A normal turns with the part; under a stretch it goes by the inverse transpose (R S⁻¹).
        for n in &mut rm.normals {
            let m = [n[0] as f64, n[1] as f64, n[2] as f64];
            if uniform {
                *n = std::array::from_fn(|i| (r[i][0] * m[0] + r[i][1] * m[1] + r[i][2] * m[2]) as f32);
            } else {
                let t: [f64; 3] = std::array::from_fn(|i| r[i][0] * m[0] / s[0] + r[i][1] * m[1] / s[1] + r[i][2] * m[2] / s[2]);
                let l = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt().max(1e-30);
                *n = t.map(|c| (c / l) as f32);
            }
        }
    }
    let after = bounds_of(parts);
    // Each part's lowest found solid point (printer z, as turned): its floor. What each object
    // rests on: its parts' lowest floor (the plate check tests the same). A field part's floor
    // comes with its box's proof. A part resting by a field alone (an assembly part's rest shape)
    // is proven lowest tree box first: one whose tree box lies above a floor its object already
    // has cannot set the rest, so its floor waits for the analysis that tells its gap
    // ([`FieldFloor::pending`]), never in the evaluate.
    let mut found: BTreeMap<&str, f64> = BTreeMap::new();
    let mut by_low = Vec::new();
    let mut proven = Vec::new();
    for (i, ((part, frame), (shape, field))) in parts.iter_mut().zip(&frames).zip(rests.iter().zip(fields)).enumerate() {
        if attached.get(i) == Some(&true) { continue; }
        match shape {
            Some((shape, key)) if field.is_none() => {
                by_low.push((tree_low(shape, *key, frame), i));
                continue;
            }
            Some((shape, key)) => part.field_floor = extent(shape, *key, frame).and_then(|e| e.found).map(|f| FieldFloor::proven(f.0[2])),
            None => {}
        }
        let f = found.entry(group[i].as_str()).or_insert(f64::INFINITY);
        *f = f.min(part.floor());
    }
    by_low.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (low, i) in by_low {
        let Some((shape, key)) = rests[i].clone() else { continue };
        let frame = frames[i];
        let f = found.entry(group[i].as_str()).or_insert(f64::INFINITY);
        if low > *f {
            parts[i].field_floor = Some(FieldFloor::pending(move || bottom_of(&shape, key, &frame).and_then(|b| b.witness)));
        } else {
            let bottom = bottom_of(&shape, key, &frame);
            parts[i].field_floor = bottom.and_then(|b| b.witness).map(FieldFloor::proven);
            *f = f.min(parts[i].floor());
            proven.push((i, bottom));
        }
    }
    // The rest from the proven floors in part order (a pending one lies above it).
    let mut rest: BTreeMap<&str, f64> = BTreeMap::new();
    for (i, (part, g)) in parts.iter().zip(group).enumerate() {
        if attached.get(i) == Some(&true) { continue; }
        let r = rest.entry(g.as_str()).or_insert(f64::INFINITY);
        if let Some(floor) = part.known_floor() {
            *r = r.min(floor);
        }
    }
    // A part whose rest shape's bottom proof left its solid free to reach more than the tolerance
    // below its object's rest (the proof ran out of budget): how far into the bed the object may
    // sit. A pending part's tree box lies above the rest.
    let rest_gaps: Vec<(usize, f64)> = proven.into_iter().filter_map(|(i, bottom)| {
        let gap = rest[group[i].as_str()] - bottom?.bound;
        (gap > EXTENT_TOL).then_some((i, gap))
    }).collect();
    // Where each object goes: its origin to its `at`, else (when `auto_arrange` is active, i.e.
    // Print mode) its footprint centre to its slot in the shelf pack of every object (a placed one
    // keeps its slot, so placing one never moves another). When `auto_arrange` is off (Design
    // mode), unplaced objects keep their frozen origin coordinates instead of shifting as other
    // objects change size, and bed-fit `no_room` warnings are suppressed.
    let mut slot: BTreeMap<&str, [f64; 2]> = BTreeMap::new();
    let needs_pack = auto_arrange
        || before
            .keys()
            .any(|g| placements.get(g).is_none_or(|p| p.at.is_none()) && !frozen_slots.contains_key(g));
    let mut unplaced = Vec::new();
    if needs_pack {
        // Free (arranged) objects pack by their actual transformed footprint (`after`) so rotated
        // or scaled parts respect the gap and bed bounds; pinned objects keep their pre-transform
        // slot size (`before`) so turning or scaling a placed part never shifts other free parts.
        // A slot keeps what the job prints round the object (its brim and the skirt) where the
        // object's nozzles reach, and as far off the bed's edges.
        let reach = |g: &str, size: [f64; 2], height: f64| inset_on(machine.reach(nozzles.get(g).map_or(&[][..], Vec::as_slice)), machine.bed, rim.past(size, height));
        let mut all: Vec<(&str, [f64; 2], f64, Rect)> = before.iter().map(|(g, b)| {
            let b = if placements.get(g).is_none_or(|p| p.at.is_none()) {
                after.get(g).unwrap_or(b)
            } else {
                b
            };
            let (size, height) = ([b.max[0] - b.min[0], b.max[1] - b.min[1]], b.max[2] - b.min[2]);
            (g.as_str(), size, height, reach(g, size, height))
        }).collect();
        let (slots, no_slot) = shelf_pack(machine, &mut all, by_object, gap);
        for (g, at) in slots {
            slot.insert(g, at);
        }
        if auto_arrange {
            // A placed object stands where it was put.
            unplaced = no_slot
                .into_iter()
                .filter(|g| placements.get(*g).is_none_or(|p| p.at.is_none()))
                .map(|g| {
                    let [w, d, _] = after.get(g).unwrap_or(&before[g]).size();
                    (g.to_string(), [w, d])
                })
                .collect();
        }
    }
    let mut group_xy: BTreeMap<&str, [f64; 2]> = BTreeMap::new();
    for g in before.keys() {
        let xy = if let Some(at) = placements.get(g).and_then(|p| p.at) {
            at
        } else if !auto_arrange {
            if let Some(&frozen) = frozen_slots.get(g) {
                frozen
            } else {
                let xy = match slot.get(g.as_str()) {
                    Some(at) => {
                        let b = after[g];
                        [at[0] - b.center()[0], at[1] - b.center()[1]]
                    }
                    None => [0.0; 2],
                };
                frozen_slots.insert(g.clone(), xy);
                xy
            }
        } else {
            let xy = match slot.get(g.as_str()) {
                Some(at) => {
                    let b = after[g];
                    [at[0] - b.center()[0], at[1] - b.center()[1]]
                }
                None => [0.0; 2],
            };
            frozen_slots.insert(g.clone(), xy);
            xy
        };
        group_xy.insert(g.as_str(), xy);
    }
    for (i, (part, rm)) in parts.iter_mut().zip(render.iter_mut()).enumerate() {
        let g = group[i].as_str();
        let xy = group_xy
            .get(g)
            .copied()
            .unwrap_or_else(|| placements.get(g).and_then(|p| p.at).unwrap_or([0.0; 2]));
        // 0.0 - rest, never -rest: a rest of +0.0 would move by -0.0, which keeps a vertex's -0.0
        // where +0.0 makes every zero +0.0. With `drop: false`, `p.z` sets the model origin Z
        // directly (allowing negative Z in Design view).
        let dz = match placements.get(g) {
            Some(p) if !p.drop => p.z,
            _ => 0.0 - rest.get(g).copied().unwrap_or(0.0),
        };
        let by = [xy[0], xy[1], dz];
        let gap = part.field_floor.as_ref().and_then(|f| f.known().flatten()).zip(part.field_bounds).map(|(low, b)| low - b.min[2]);
        in_part.push((frames[i], part.field_bounds, gap));
        for (row, d) in frames[i].iter_mut().zip(by) {
            row[3] += d;
        }
        part_frames.push(PartFrame { local: Arc::new(part.mesh.clone()), offset: by });
        part.mesh.translate(by);
        if let Some(b) = part.field_bounds.as_mut() {
            *b = Bounds { min: std::array::from_fn(|k| b.min[k] + by[k]), max: std::array::from_fn(|k| b.max[k] + by[k]) };
        }
        if let Some(f) = part.field_floor.as_mut() {
            f.raise(by[2]);
        }
        for q in &mut rm.positions {
            q[0] = (q[0] as f64 + by[0]) as f32;
            q[1] = (q[1] as f64 + by[1]) as f32;
            q[2] = (q[2] as f64 + by[2]) as f32;
        }
    }
    // Whether each part above the plate stands on printed material: proven from the parts'
    // solids where they now stand, when an analysis asks for the part's gap. A mesh part with a
    // solid is judged too, at its box's bottom.
    for (part, solid) in parts.iter_mut().zip(solids) {
        if part.field_floor.is_none() && solid.is_some() {
            part.field_floor = Some(FieldFloor::proven(part.bounds().min[2]));
        }
    }
    let stack = Arc::new(Stack {
        layer,
        parts: parts.iter().zip(solids).zip(&frames).enumerate().map(|(i, ((part, solid), frame))| Standing {
            shape: solid.as_ref().filter(|_| attached.get(i) != Some(&true)).zip(invert_affine(frame)).map(|(shape, from_printer)| (shape.clone(), from_printer)),
            field: std::sync::OnceLock::new(),
            bounds: part.bounds(),
            floor: part.field_floor.clone(),
            held: std::sync::OnceLock::new(),
        }).collect(),
    });
    for (i, part) in parts.iter_mut().enumerate() {
        if let (Some(floor), Some(_)) = (part.field_floor.as_mut(), &stack.parts[i].shape) {
            floor.held_by(Arc::new(PartHeld(stack.clone(), i)));
        }
    }
    (frames, part_frames, in_part, rest_gaps, unplaced)
}

/// The plate's parts where the layout stands them, for whether each one above the plate stands
/// on printed material ([`fab_plate::Held`]): its first layer over a held part's material in the
/// layer below, by at least [`CONTACT_AREA`]. Held material reaches down to the plate, so a part
/// on a part that floats floats too. What hangs past the contact is the overhang checks'.
struct Stack {
    /// The plate's layer height (mm).
    layer: f64,
    parts: Vec<Standing>,
}

/// One part of a [`Stack`].
struct Standing {
    /// Its rest shape and the map from the printer frame to the shape's; None: it is not judged
    /// (it holds nothing up, and floats when it rests above the plate).
    shape: Option<(Arc<makepad_csg_graph::SdfShape>, [[f64; 4]; 3])>,
    field: std::sync::OnceLock<Arc<dyn makepad_csg_sdf::Sdf3 + Send + Sync>>,
    bounds: Bounds,
    floor: Option<FieldFloor>,
    held: std::sync::OnceLock<bool>,
}

/// The least area (mm²) of a part's first layer that must stand on held material: a few lines
/// of it. An edge or a corner touching is less.
const CONTACT_AREA: f64 = 1.0;
/// The grid a contact is measured on (mm), coarser on a part so wide it would take more than
/// [`CONTACT_POINTS`] points.
const CONTACT_CELL: f64 = 0.1;
const CONTACT_POINTS: f64 = 10000.0;

impl Stack {
    /// Whether part `i`'s solid holds the printer point `p` (none without a shape).
    fn inside(&self, i: usize, p: [f64; 3]) -> bool {
        let part = &self.parts[i];
        let Some((shape, from_printer)) = &part.shape else { return false };
        let field = part.field.get_or_init(|| shape.field());
        let q = apply_affine(from_printer, p);
        makepad_csg_sdf::Sdf3::distance(&**field, makepad_csg_math::Vec3d::new(q[0], q[1], q[2])) <= 0.0
    }

    /// Whether part `i` is held: it rests on the plate, or stands on held parts.
    fn held(&self, i: usize) -> bool {
        *self.parts[i].held.get_or_init(|| self.prove(i))
    }

    fn prove(&self, i: usize) -> bool {
        let part = &self.parts[i];
        let b = part.bounds;
        let floor = part.floor.as_ref().and_then(FieldFloor::z).unwrap_or(b.min[2]);
        if floor <= machine::EDGE_SLACK {
            return true;
        }
        if part.shape.is_none() {
            return false;
        }
        let h = self.layer;
        // The parts in the layer below its first: each has its solid under the floor, so its own
        // floor is lower and proving it never comes back here.
        let under: Vec<usize> = (0..self.parts.len())
            .filter(|&j| {
                let o = self.parts[j].bounds;
                j != i && self.parts[j].shape.is_some() && o.min[2] < floor && o.max[2] >= floor - h && o.min[0] < b.max[0] && o.max[0] > b.min[0] && o.min[1] < b.max[1] && o.max[1] > b.min[1]
            })
            .collect();
        if under.is_empty() {
            return false;
        }
        let (w, d) = (b.max[0] - b.min[0], b.max[1] - b.min[1]);
        let cell = CONTACT_CELL.max((w * d / CONTACT_POINTS).sqrt());
        let need = (CONTACT_AREA / (cell * cell)).ceil() as usize;
        let mut held_under: Vec<Option<bool>> = vec![None; under.len()];
        let mut found = 0;
        for ix in 0..(w / cell).ceil() as usize {
            for iy in 0..(d / cell).ceil() as usize {
                let (x, y) = (b.min[0] + (ix as f64 + 0.5) * cell, b.min[1] + (iy as f64 + 0.5) * cell);
                // its first layer here, low or high in it, over held material in the layer below
                if !self.inside(i, [x, y, floor + 0.1 * h]) && !self.inside(i, [x, y, floor + 0.9 * h]) {
                    continue;
                }
                let on = under.iter().zip(&mut held_under).any(|(&j, held)| self.inside(j, [x, y, floor - 0.5 * h]) && *held.get_or_insert_with(|| self.held(j)));
                if on {
                    found += 1;
                    if found >= need {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Part `.1` of a [`Stack`], as its floor's [`fab_plate::Held`].
struct PartHeld(Arc<Stack>, usize);

impl fab_plate::Held for PartHeld {
    fn held(&self) -> bool {
        self.0.held(self.1)
    }
    fn known(&self) -> Option<bool> {
        self.0.parts[self.1].held.get().copied()
    }
}

/// Shelf-pack footprints, leaving room for sequential printing when requested. `items`: each
/// object's name, footprint, height and the part of the bed its footprint must lie in (the bed,
/// where every nozzle it prints with reaches: [`Machine::reach`]). Rows run along X, 5 mm inside the
/// bed's edges, and a row takes the next footprint while there is room for all of its own in
/// their regions. A row stands centred on the bed, and the rows stand centred one behind
/// another, unless that puts a footprint outside its region: then as near it as their regions
/// allow. Returns each footprint's centre, and the objects whose region has no room for theirs
/// (they stand where the bed alone puts them).
pub fn arrange<'a>(machine: &Machine, items: &mut [(&'a str, [f64; 2], f64, Rect)], by_object: bool) -> (Vec<(&'a str, [f64; 2])>, Vec<&'a str>) {
    shelf_pack(machine, items, by_object, shelf_gap(machine, by_object, DEFAULT_ARRANGE_GAP))
}

const DEFAULT_ARRANGE_GAP: f64 = 8.0;

fn shelf_gap(machine: &Machine, by_object: bool, requested: f64) -> f64 {
    // Keep the toolhead, brim or skirt, and spiral lift clear in sequential printing.
    if by_object { requested.max(machine.clearance.max_radius + 24.0) } else { requested }
}

fn shelf_pack<'a>(machine: &Machine, items: &mut [(&'a str, [f64; 2], f64, Rect)], by_object: bool, gap: f64) -> (Vec<(&'a str, [f64; 2])>, Vec<&'a str>) {
    let bed = &machine.bed;
    let (bw, bd) = (bed.max[0] - bed.min[0], bed.max[1] - bed.min[1]);
    // Where a footprint may go as the rows are packed: its region, 5 mm inside the bed's edges.
    let packed = |r: &Rect| Rect::new(r.min[0].max(bed.min[0] + 5.0), r.min[1].max(bed.min[1] + 5.0), r.max[0].min(bed.max[0] - 5.0), r.max[1].min(bed.max[1] - 5.0));
    // The span of starts (`lo`, `hi`) where a footprint `at` past the start lies in `r`, and
    // that span met with another.
    let span = |r: &Rect, k: usize, at: f64, size: f64| [r.min[k] - at, r.max[k] - at - size];
    let meet = |a: [f64; 2], b: [f64; 2]| [a[0].max(b[0]), a[1].min(b[1])];
    let open = |a: [f64; 2]| a[0] <= a[1] + machine::EDGE_SLACK;
    // The centred start where it is in the span (within the check's slack), else the span's
    // nearest where it has one.
    let start = |centred: f64, a: [f64; 2]| if !open(a) || (a[0] - machine::EDGE_SLACK..=a[1] + machine::EDGE_SLACK).contains(&centred) { centred } else { centred.clamp(a[0], a[1].max(a[0])) };
    items.sort_by(|a, b| (b.1[0] * b.1[1]).total_cmp(&(a.1[0] * a.1[1])).then_with(|| a.0.cmp(b.0)));
    let tallest = items.iter().max_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(b.0))).map(|i| i.0);
    struct Row<'a> {
        width: f64,
        depth: f64,
        cells: Vec<(&'a str, f64, [f64; 2], Rect)>,
        // the starts along X its cells' regions leave it
        span: [f64; 2],
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut isolated = false;
    for (g, s, h, region) in items.iter() {
        let alone = by_object && *h > machine.clearance.height_to_rod && Some(*g) != tallest;
        let fits = !alone && !isolated && rows.last().is_some_and(|r| r.width + gap + s[0] <= bw - 10.0 && open(meet(r.span, span(&packed(region), 0, r.width + gap, s[0]))));
        if !fits {
            rows.push(Row { width: 0.0, depth: 0.0, cells: Vec::new(), span: [f64::NEG_INFINITY, f64::INFINITY] });
        }
        let r = rows.last_mut().unwrap();
        let x = if r.cells.is_empty() { 0.0 } else { r.width + gap };
        r.span = meet(r.span, span(&packed(region), 0, x, s[0]));
        r.cells.push((g, x, *s, *region));
        r.width = x + s[0];
        r.depth = r.depth.max(s[1]);
        isolated = alone;
    }
    // The rows one behind another, each cell centred on its row: the starts along Y their
    // regions leave the rows.
    let mut y_span = [f64::NEG_INFINITY, f64::INFINITY];
    let mut y = 0.0;
    for r in &rows {
        for (_, _, s, region) in &r.cells {
            y_span = meet(y_span, span(&packed(region), 1, y + (r.depth - s[1]) * 0.5, s[1]));
        }
        y += r.depth + gap;
    }
    let total_d: f64 = rows.iter().map(|r| r.depth).sum::<f64>() + gap * rows.len().saturating_sub(1) as f64;
    let mut y = start(bed.min[1] + (bd - total_d).max(0.0) * 0.5, y_span);
    let mut out = Vec::new();
    let mut unplaced = Vec::new();
    for r in &rows {
        let x0 = start(bed.min[0] + (bw - r.width).max(0.0) * 0.5, r.span);
        for (g, x, s, region) in &r.cells {
            let c = [x0 + x + s[0] * 0.5, y + r.depth * 0.5];
            let footprint = Bounds { min: [c[0] - s[0] * 0.5, c[1] - s[1] * 0.5, 0.0], max: [c[0] + s[0] * 0.5, c[1] + s[1] * 0.5, 0.0] };
            if !region.contains_footprint(&footprint, machine::EDGE_SLACK) {
                unplaced.push(*g);
            }
            out.push((*g, c));
        }
        y += r.depth + gap;
    }
    (out, unplaced)
}

/// `a * b` of row-major affines.
pub fn affine_mul(a: &[[f64; 4]; 3], b: &[[f64; 4]; 3]) -> [[f64; 4]; 3] {
    std::array::from_fn(|i| {
        let mut row = [0.0; 4];
        for j in 0..4 {
            row[j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + if j == 3 { a[i][3] } else { 0.0 };
        }
        row
    })
}

/// `p` turned by `radians` about the unit `axis` through `center` (right-handed).
pub fn rotate_about(p: [f64; 3], center: [f64; 3], axis: [f64; 3], radians: f64) -> [f64; 3] {
    let d = [p[0] - center[0], p[1] - center[1], p[2] - center[2]];
    let (s, c) = radians.sin_cos();
    let k = axis;
    let kd = k[0] * d[0] + k[1] * d[1] + k[2] * d[2];
    let cross = [k[1] * d[2] - k[2] * d[1], k[2] * d[0] - k[0] * d[2], k[0] * d[1] - k[1] * d[0]];
    std::array::from_fn(|i| center[i] + d[i] * c + cross[i] * s + k[i] * kd * (1.0 - c))
}

/// The turn that takes unit `n` onto unit `to` (row-major), the shortest one.
pub fn turn_onto(n: [f64; 3], to: [f64; 3]) -> [[f64; 3]; 3] {
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
    let a = n.map(|x| x / len);
    let c = a[0] * to[0] + a[1] * to[1] + a[2] * to[2];
    let v = [a[1] * to[2] - a[2] * to[1], a[2] * to[0] - a[0] * to[2], a[0] * to[1] - a[1] * to[0]];
    if c < -1.0 + 1e-9 {
        // Opposite: half a turn about any axis across them.
        let axis = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let d = axis[0] * a[0] + axis[1] * a[1] + axis[2] * a[2];
        let u = [axis[0] - d * a[0], axis[1] - d * a[1], axis[2] - d * a[2]];
        let l = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
        let u = u.map(|x| x / l);
        return std::array::from_fn(|i| std::array::from_fn(|j| 2.0 * u[i] * u[j] - if i == j { 1.0 } else { 0.0 }));
    }
    let vx: [[f64; 3]; 3] = [[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]];
    let k = 1.0 / (1.0 + c);
    std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            let vx2: f64 = (0..3).map(|n| vx[i][n] * vx[n][j]).sum();
            (if i == j { 1.0 } else { 0.0 }) + vx[i][j] + k * vx2
        })
    })
}

/// `R = Rz Ry Rx` of degrees `[x, y, z]` (row-major): a `place`'s orientation.
pub fn rotation_xyz(d: [f64; 3]) -> [[f64; 3]; 3] {
    let (sx, cx) = d[0].to_radians().sin_cos();
    let (sy, cy) = d[1].to_radians().sin_cos();
    let (sz, cz) = d[2].to_radians().sin_cos();
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}

/// The degrees `[x, y, z]` of a rotation `R = Rz Ry Rx` (row-major), [`rotation_xyz`]'s inverse.
pub fn euler_xyz(r: &[[f64; 3]; 3]) -> [f64; 3] {
    let sy = (-r[2][0]).clamp(-1.0, 1.0);
    let y = sy.asin();
    let (x, z) = if sy.abs() < 0.999_999 {
        (r[2][1].atan2(r[2][2]), r[1][0].atan2(r[0][0]))
    } else {
        // gimbal lock: X and Z turn about the same axis; put it all in Z
        (0.0, (-r[0][1]).atan2(r[1][1]))
    };
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

/// How much a heat-set insert's measure may fall short of what it wants (mm): the facets of a
/// round hole and boss.
const MELT_TOL: f64 = 0.05;

/// The heat-set inserts whose part has no hole for them, or holds them with less wall round the
/// hole or less floor under it than their size wants. Cost: per such insert 41 rays through its
/// part's triangles, once per evaluation on the evaluator's worker.
fn melt_warnings(plate: &Plate) -> Vec<String> {
    let mut out = Vec::new();
    for e in &plate.excluded {
        let (Some(insert), Some(melt)) = (e.insert.as_ref(), e.melt()) else { continue };
        let Some(host) = plate.parts.iter().find(|p| p.object == insert.into) else { continue };
        if host.mesh.triangles.is_empty() {
            continue;
        }
        let (name, part, size) = (&e.part.name, &host.name, &melt.size);
        match melt.seat(&host.mesh) {
            fab_plate::melt::Seat::NoHole => out.push(format!("'{name}' has no hole in '{part}': seat it (heat_seat(body, [insert])) so the {size} insert melts into one")),
            fab_plate::melt::Seat::Held { wall, floor } => {
                if wall < melt.wall - MELT_TOL {
                    out.push(format!("'{name}' has {wall:.1} mm of '{part}' round its hole; an {size} insert wants {:.1} mm: give it a boss (heat_seat adds one unless boss: false) or move it in from the edge", melt.wall));
                }
                if floor <= 0.0 {
                    out.push(format!("'{name}''s hole runs through '{part}'; an {size} insert wants {:.1} mm under it: thicken the part there or make the hole shallower (depth)", melt.floor));
                } else if floor < melt.floor - MELT_TOL {
                    out.push(format!("'{name}' has {floor:.1} mm of '{part}' under its hole; an {size} insert wants {:.1} mm: thicken the part there or make the hole shallower (depth)", melt.floor));
                }
            }
        }
    }
    out
}

/// The node a solid's own call made, under its placement.
fn made_node(g: &Graph, mut id: NodeId) -> NodeId {
    use makepad_csg_graph::{BrepOp, Op};
    loop {
        id = match &g.node(id).op {
            Op::Brep { op: BrepOp::Place { .. }, inputs } if !inputs.is_empty() => inputs[0],
            Op::Transform { source, .. } | Op::Tag { source, .. } => *source,
            _ => return id,
        };
    }
}

/// What a split whose cut had no room for its pins says: the pin it tried and the one that would
/// stand, as their widths, with the radius to give it (`pin`, rounded down so that it stands, and
/// no less than the field takes).
fn split_without_pins(no_room: SplitNoRoom) -> String {
    let width = |r: f64| (200.0 * r).round() / 100.0;
    let tried = width(no_room.radius);
    match no_room.fits.map(|r| (10.0 * r).floor() / 10.0).filter(|r| *r >= 0.5) {
        Some(r) => format!("split without pins: the cut has no room for a {tried} mm pin; a {} mm one fits (pin: {r}mm, its radius)", width(r)),
        None => format!("split without pins: the cut has no room for a {tried} mm pin, nor for a 1 mm one"),
    }
}

#[cfg(test)]
#[path = "eval_export_step_tests.rs"]
mod export_step_tests;

#[cfg(test)]
#[path = "eval_extent_tests.rs"]
mod extent_tests;

#[cfg(test)]
#[path = "eval_cancel_tests.rs"]
mod cancel_tests;

#[cfg(test)]
#[path = "eval_tests.rs"]
mod paint_change_tests;

/// One part of a plate of test prints as the views show it ([`Evaluated::of_pieces`]).
pub struct ShownPiece {
    /// The plate part it is cut from.
    pub of: usize,
    /// Where it stands: its id and name, a mesh part's mesh cut and closed, a field part's box.
    pub part: Part,
    /// Its display mesh, for a part that shows one.
    pub render: RenderMesh,
    /// A field part's shape, cut.
    pub field: Option<makepad_csg_graph::SdfShape>,
    /// From the plate to where it stands (row-major, rigid).
    pub to_bed: [[f64; 4]; 3],
}

impl Evaluated {
    /// This plate with placed part `part` drawn as `render`, a step of its build, as a mesh:
    /// its field and paint are cleared so no view draws the whole part over it. For the view
    /// only; it is never sliced or edited. Everything else is as it was, its `place` call too:
    /// the panels read the part's turn, scale and eye from it.
    pub fn with_step(&self, part: usize, render: RenderMesh) -> Evaluated {
        let mut shown = self.clone();
        if part < shown.render.len() {
            shown.render[part] = render;
            shown.fields[part] = None;
            shown.paint[part] = None;
        }
        shown
    }

    /// The plate of these pieces, for the views and the checks: what they show of each is its
    /// part's, nothing is built, and none of it is ever edited or sliced.
    pub fn of_pieces(&self, pieces: Vec<ShownPiece>) -> Evaluated {
        let rigid_inverse = |m: &[[f64; 4]; 3]| -> [[f64; 4]; 3] {
            std::array::from_fn(|r| {
                let row = [m[0][r], m[1][r], m[2][r]];
                [row[0], row[1], row[2], -(row[0] * m[0][3] + row[1] * m[1][3] + row[2] * m[2][3])]
            })
        };
        let n = pieces.len();
        let mut parts = Vec::with_capacity(n);
        let mut render = Vec::with_capacity(n);
        let mut model_to_plate = Vec::with_capacity(n);
        let mut frames = Vec::with_capacity(n);
        let mut fields = Vec::with_capacity(n);
        let mut paint = Vec::with_capacity(n);
        let mut part_colors = Vec::with_capacity(n);
        for piece in pieces {
            let ShownPiece { of, part, render: shown, field, to_bed } = piece;
            let field = field.zip(self.fields.get(of).and_then(Option::as_ref)).map(|(shape, f)| {
                let (_, _, to_printer, _) = f.distance();
                let to_printer = affine_mul(&to_bed, to_printer);
                PartField { node: f.node, key: shape.key(), shape: Arc::new(shape), to_printer, to_part: to_printer, bounds: part.field_bounds, bottom_gap: None, volume: None, stretched: None }
            });
            fields.push(field);
            paint.push(self.paint.get(of).and_then(Option::as_ref).map(|p| Arc::new(PartPaint {
                to_printer: affine_mul(&to_bed, &p.to_printer),
                from_printer: affine_mul(&p.from_printer, &rigid_inverse(&to_bed)),
                ..(**p).clone()
            })));
            model_to_plate.push(self.model_to_plate.get(of).map_or(to_bed, |m| affine_mul(&to_bed, m)));
            frames.push(PartFrame { local: Arc::new(part.mesh.clone()), offset: [0.0; 3] });
            part_colors.push(self.part_colors.get(of).cloned().unwrap_or_default());
            parts.push(part);
            render.push(shown);
        }
        Evaluated {
            modelling: self.modelling,
            arrange_gap: self.arrange_gap,
            handles: vec![PartHandles::default(); n],
            printability: Arc::new(fab_printability::Report::default()),
            overlaps: None,
            content: self.content,
            plate: Plate { excluded: Vec::new(), parts, settings: self.plate.settings.clone() },
            render,
            objects: Vec::new(),
            reports: Vec::new(),
            machine: self.machine.clone(),
            rim: self.rim,
            warnings: Vec::new(),
            millis: 0.0,
            model_to_plate,
            built: 0,
            frames,
            changes: vec![PartChange::New; n],
            phases: Vec::new(),
            clay_anchors: clay_anchors(&fields),
            pending_clay_tier3: Vec::new(),
            fields,
            paint,
            features: vec![Arc::new(Vec::new()); n],
            excluded_paint: Vec::new(),
            excluded_fields: Vec::new(),
            excluded_features: Vec::new(),
            studies: vec![None; n],
            excluded_studies: Vec::new(),
            hands: vec![Vec::new(); n],
            mech: Vec::new(),
            expects: Vec::new(),
            weaves: Vec::new(),
            calls: Vec::new(),
            profile: self.profile.clone(),
            colors: self.colors.clone(),
            part_colors,
            mapped: self.mapped.clone(),
            colour_mode: self.colour_mode,
            printer_linked: self.printer_linked,
            view: self.view,
            shapes: vec![None; n],
            viewed: vec![false; n],
            taken: Vec::new(),
            drifted: Vec::new(),
            lost: Vec::new(),
            seams: Vec::new(),
        }
    }
}

/// Extract the exact intersection seam curves, per-vertex outward bisector normals, handle anchor,
/// and outward bisector normal (model frame, mm, Y-up) from a merged B-rep union body's entities.
fn extract_evaluated_seam(
    object: &str,
    edges: &[makepad_csg_graph::BrepEntity],
    faces: &[makepad_csg_graph::BrepEntity],
    preferred_origin: Option<makepad_csg_graph::Key>,
) -> Option<EvaluatedSeam> {
    use makepad_csg_graph::edges::Role;
    use std::collections::{BTreeMap, BTreeSet};

    // Outermost boolean origin: prefer the explicit `merged_body` key when present so nested merges
    // (`merge2` over `merge1`) never pick an earlier operand's boolean seam.
    let mut origin_counts: BTreeMap<makepad_csg_graph::Key, usize> = BTreeMap::new();
    for f in faces {
        let mut seen = BTreeSet::new();
        for n in &f.names {
            if matches!(n.role, Role::Operand(_)) && seen.insert(n.origin) {
                *origin_counts.entry(n.origin).or_default() += 1;
            }
        }
    }
    let seam_origin = match preferred_origin {
        Some(pref) if origin_counts.contains_key(&pref) => pref,
        _ => *origin_counts.iter().max_by_key(|(_, &c)| c)?.0,
    };

    let mut face_ops: HashMap<u32, Vec<u32>> = HashMap::with_capacity(faces.len());
    let mut face_normals: HashMap<u32, Option<[f64; 3]>> = HashMap::with_capacity(faces.len());
    let mut op_accum: HashMap<u32, ([f64; 3], f64)> = HashMap::new();
    for f in faces {
        let ops: Vec<u32> = f
            .names
            .iter()
            .filter_map(|n| match n.role {
                Role::Operand(j) if n.origin == seam_origin => Some(j),
                _ => None,
            })
            .collect();
        let w = f.size.max(1e-3);
        for &op in &ops {
            let entry = op_accum.entry(op).or_insert(([0.0; 3], 0.0));
            for k in 0..3 {
                entry.0[k] += f.at[k] * w;
            }
            entry.1 += w;
        }
        face_ops.insert(f.id, ops);
        face_normals.insert(f.id, f.normal);
    }
    let op_centers: HashMap<u32, [f64; 3]> = op_accum
        .into_iter()
        .map(|(op, (sum, w))| (op, [sum[0] / w, sum[1] / w, sum[2] / w]))
        .collect();

    // Overall body AABB from all edge vertices (for outward fallback & bevel max).
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for e in edges {
        for p in &e.points {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let body_center = [
        (lo[0] + hi[0]) * 0.5,
        (lo[1] + hi[1]) * 0.5,
        (lo[2] + hi[2]) * 0.5,
    ];
    let mut spans = [(hi[0] - lo[0]).abs(), (hi[1] - lo[1]).abs(), (hi[2] - lo[2]).abs()];
    spans.sort_by(f64::total_cmp);
    let max_bevel = (spans[1] * 0.5).max(spans[0] * 0.95).clamp(4.0, 200.0);

    let mut seam_edges: Vec<&makepad_csg_graph::BrepEntity> = Vec::new();
    for e in edges {
        if e.smooth || e.points.len() < 2 || e.faces.len() != 2 {
            continue;
        }
        let Some(a) = face_ops.get(&e.faces[0]) else { continue };
        let Some(b) = face_ops.get(&e.faces[1]) else { continue };
        if !a.is_empty() && !b.is_empty() && a.iter().all(|x| !b.contains(x)) {
            seam_edges.push(e);
        }
    }
    if seam_edges.is_empty() {
        return None;
    }

    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let dist2 = |a: [f64; 3], b: [f64; 3]| {
        let d = sub(a, b);
        dot(d, d)
    };
    let norm = |v: [f64; 3]| -> Option<[f64; 3]> {
        let l = dot(v, v).sqrt();
        (l > 1e-9).then(|| [v[0] / l, v[1] / l, v[2] / l])
    };
    let proj_perp = |v: [f64; 3], tang: [f64; 3]| -> [f64; 3] {
        let d = dot(v, tang);
        [v[0] - d * tang[0], v[1] - d * tang[1], v[2] - d * tang[2]]
    };

    // Compute per-sample outward bisector normals for each raw seam edge using exact planar face
    // normals where available and per-operand outward radial directions for curved faces.
    let face_outward = |fid: u32, p: [f64; 3], tang: [f64; 3]| -> Option<[f64; 3]> {
        if let Some(n) = face_normals.get(&fid).copied().flatten() {
            return norm(proj_perp(n, tang));
        }
        let center = face_ops
            .get(&fid)
            .and_then(|ops| ops.first())
            .and_then(|op| op_centers.get(op))
            .copied()
            .unwrap_or(body_center);
        norm(proj_perp(sub(p, center), tang))
    };

    let mut pieces: Vec<(Vec<[f64; 3]>, Vec<[f64; 3]>)> = Vec::with_capacity(seam_edges.len());
    for e in &seam_edges {
        let pts = &e.points;
        let n = pts.len();
        let closed_edge = n >= 3 && dist2(pts[0], pts[n - 1]) < 1e-6;
        let mut norms = Vec::with_capacity(n);
        for i in 0..n {
            let p = pts[i];
            let (p_prev, p_next) = if closed_edge && (i == 0 || i + 1 == n) {
                (pts[n - 2], pts[1])
            } else {
                (pts[i.saturating_sub(1)], pts[(i + 1).min(n - 1)])
            };
            let tang = norm(sub(p_next, p_prev)).unwrap_or([1.0, 0.0, 0.0]);
            let radial = norm(proj_perp(sub(p, body_center), tang)).unwrap_or([0.0, 1.0, 0.0]);
            let n0 = face_outward(e.faces[0], p, tang);
            let n1 = face_outward(e.faces[1], p, tang);
            let raw = match (n0, n1) {
                (Some(a), Some(b)) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]],
                (Some(a), None) | (None, Some(a)) => [a[0] + radial[0], a[1] + radial[1], a[2] + radial[2]],
                (None, None) => radial,
            };
            let out_n = norm(proj_perp(raw, tang))
                .or_else(|| norm(proj_perp(sub(p, body_center), tang)))
                .or_else(|| norm(proj_perp([0.0, 1.0, 0.0], tang)))
                .unwrap_or([0.0, 1.0, 0.0]);
            norms.push(out_n);
        }
        pieces.push((pts.clone(), norms));
    }

    // Stitch connected seam edges endpoint-to-endpoint into continuous polylines/loops.
    let stitch_eps2 = 1e-4_f64; // 0.01 mm
    let blend_norm = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] {
        norm([a[0] + b[0], a[1] + b[1], a[2] + b[2]]).unwrap_or(a)
    };
    let mut used = vec![false; pieces.len()];
    let mut curves: Vec<Vec<[f64; 3]>> = Vec::new();
    let mut curve_normals: Vec<Vec<[f64; 3]>> = Vec::new();
    for seed in 0..pieces.len() {
        if used[seed] {
            continue;
        }
        used[seed] = true;
        let (mut c_pts, mut c_nrms) = pieces[seed].clone();
        loop {
            let head = c_pts[0];
            let tail = *c_pts.last().unwrap();
            if c_pts.len() >= 3 && dist2(head, tail) <= stitch_eps2 {
                let avg = blend_norm(c_nrms[0], *c_nrms.last().unwrap());
                c_nrms[0] = avg;
                if let Some(last) = c_nrms.last_mut() {
                    *last = avg;
                }
                break;
            }
            // Find the closest unused piece whose endpoint touches `tail` or `head`.
            // (mode: 0 = tail<-start, 1 = tail<-end, 2 = head<-end, 3 = head<-start)
            let mut found: Option<(usize, u8, f64)> = None;
            for j in 0..pieces.len() {
                if used[j] {
                    continue;
                }
                let p_start = pieces[j].0[0];
                let p_end = *pieces[j].0.last().unwrap();
                for (mode, d2) in [
                    (0u8, dist2(tail, p_start)),
                    (1u8, dist2(tail, p_end)),
                    (2u8, dist2(head, p_end)),
                    (3u8, dist2(head, p_start)),
                ] {
                    if d2 <= stitch_eps2 && found.is_none_or(|(_, _, bd)| d2 < bd) {
                        found = Some((j, mode, d2));
                    }
                }
            }
            let Some((j, mode, _)) = found else { break };
            used[j] = true;
            let (mut p2, mut n2) = pieces[j].clone();
            match mode {
                0 => {
                    let avg = blend_norm(*c_nrms.last().unwrap(), n2[0]);
                    *c_nrms.last_mut().unwrap() = avg;
                    c_pts.extend_from_slice(&p2[1..]);
                    c_nrms.extend_from_slice(&n2[1..]);
                }
                1 => {
                    p2.reverse();
                    n2.reverse();
                    let avg = blend_norm(*c_nrms.last().unwrap(), n2[0]);
                    *c_nrms.last_mut().unwrap() = avg;
                    c_pts.extend_from_slice(&p2[1..]);
                    c_nrms.extend_from_slice(&n2[1..]);
                }
                2 => {
                    let avg = blend_norm(c_nrms[0], *n2.last().unwrap());
                    c_nrms[0] = avg;
                    p2.pop();
                    n2.pop();
                    p2.extend(c_pts);
                    n2.extend(c_nrms);
                    c_pts = p2;
                    c_nrms = n2;
                }
                _ => {
                    p2.reverse();
                    n2.reverse();
                    let avg = blend_norm(c_nrms[0], *n2.last().unwrap());
                    c_nrms[0] = avg;
                    p2.pop();
                    n2.pop();
                    p2.extend(c_pts);
                    n2.extend(c_nrms);
                    c_pts = p2;
                    c_nrms = n2;
                }
            }
        }
        curves.push(c_pts);
        curve_normals.push(c_nrms);
    }

    // Default anchor on the highest-Y (topmost in plate Z) substantial seam point.
    let mut anchor = curves[0][curves[0].len() / 2];
    let mut normal = curve_normals[0][curve_normals[0].len() / 2];
    let mut best_y = f64::MIN;
    for (pts, nrms) in curves.iter().zip(&curve_normals) {
        for (&p, &n) in pts.iter().zip(nrms) {
            if p[1] > best_y {
                best_y = p[1];
                anchor = p;
                normal = n;
            }
        }
    }

    Some(EvaluatedSeam {
        object: object.to_string(),
        curves,
        curve_normals,
        anchor,
        normal,
        max: max_bevel,
    })
}

