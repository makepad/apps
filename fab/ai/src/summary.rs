//! fab.summary: the whole plate in one answer that never passes its byte budget. What blocks the
//! build, each part's model box and mesh facts, the constrained sketches, the gaps between parts
//! and the feature tree, as compact Splash or compact JSON.
//!
//! The answer is packed, never cut: every section is a list in priority order, whole items are
//! taken while they fit ([`pack_summary`]), and `truncation` counts exactly what was left out.
//! Every coordinate is in the model frame (Y up, mm).

use crate::out::S;
use crate::spatial::{PairClearance, PairState, SpatialRelation};
use crate::verify::{self, Analysis, PartFacts, VerifyThresholds};
use fab_model::eval::Evaluated;
use fab_model::program::{part_id, split_id, Compiled};
use makepad_model::json::Value;
use std::collections::{BTreeSet, HashSet};

pub const DEFAULT_BUDGET: usize = 4096;
pub const MIN_BUDGET: usize = 1024;
pub const MAX_BUDGET: usize = 32768;
/// The budget of the summary `fab.inspect {compact: true}` carries beside its head.
pub const INSPECT_BUDGET: usize = 3200;
/// The head is `generation:hash`; a longer one is cut where the summary is made.
const HEAD_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummaryFormat {
    /// A Splash literal on one line (the default: the fewest tokens).
    Splash,
    /// Compact RFC 8259 JSON, every field present.
    Json,
}

#[derive(Clone, Debug)]
pub struct SummaryOptions {
    /// Hard output byte cap (default 4096, clamped 1024..32768).
    pub budget_bytes: usize,
    pub format: SummaryFormat,
    /// One part (`instance/solid`) or one instance: the answer is of it and the parts near it.
    pub object: Option<String>,
    /// The widest gap (mm) between two parts the clearances list (default 5 mm).
    pub clearance_mm: f64,
    pub include_tree: bool,
    pub include_dfm: bool,
    pub include_sketches: bool,
}

impl Default for SummaryOptions {
    fn default() -> Self {
        Self { budget_bytes: DEFAULT_BUDGET, format: SummaryFormat::Splash, object: None, clearance_mm: 5.0, include_tree: true, include_dfm: true, include_sketches: true }
    }
}

impl SummaryOptions {
    /// What a call asks for, the rest at its default; the budget is clamped.
    pub fn from_args(args: &Value) -> Result<Self, String> {
        let mut o = Self::default();
        if let Some(b) = verify::number_arg(args, "budget_bytes")? {
            o.budget_bytes = (b.max(0.0) as usize).clamp(MIN_BUDGET, MAX_BUDGET);
        }
        o.format = match args.get("format").and_then(Value::as_str) {
            None | Some("splash") => SummaryFormat::Splash,
            Some("json") => SummaryFormat::Json,
            Some(other) => return Err(format!("'format' must be splash or json, not '{other}'")),
        };
        o.object = args.get("object").and_then(Value::as_str).map(str::to_string);
        if let Some(c) = verify::number_arg(args, "clearance_mm")? {
            if !(0.0..=1000.0).contains(&c) {
                return Err("'clearance_mm' must be between 0 and 1000".into());
            }
            o.clearance_mm = c;
        }
        for (key, slot) in [("include_tree", &mut o.include_tree), ("include_dfm", &mut o.include_dfm), ("include_sketches", &mut o.include_sketches)] {
            if let Some(v) = args.get(key).and_then(Value::as_bool) {
                *slot = v;
            }
        }
        Ok(o)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockerSeverity {
    Error,
    Warning,
}

impl BlockerSeverity {
    pub fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// One thing that blocks the build, or is worth a look, with where and what to do.
#[derive(Clone, Debug)]
pub struct BlockerItem {
    pub severity: BlockerSeverity,
    /// `open_mesh`, `non_manifold`, `flipped_normals`, `self_intersection`, `thin_wall`,
    /// `steep_overhang`, `overlap`, `tight_clearance`, `sketch_conflict`,
    /// `sketch_under_constrained`, `sketch_redundant`, `expect_failed`, `expect_not_checked`, or a
    /// kind of the plate's own checks (`outside_bed`, ..).
    pub code: &'static str,
    pub part: Option<String>,
    pub detail: String,
    /// Model frame, Y up, mm.
    pub at_mm: Option<[f64; 3]>,
    pub fix_hint: String,
}

#[derive(Clone, Debug)]
pub struct PartCard {
    pub name: String,
    /// `exact`, `mesh` or `field`.
    pub engine: &'static str,
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
    pub size_mm: [f64; 3],
    /// None while a field part's volume is still being read.
    pub volume_mm3: Option<f64>,
    pub surface_area_mm2: f64,
    pub watertight: bool,
    pub euler: i64,
    pub shells: usize,
    pub min_wall_mm: Option<f64>,
    pub min_wall_at_mm: Option<[f64; 3]>,
    pub overhang_steep_mm2: f64,
    /// Degrees from vertical: 90 is a ceiling.
    pub overhang_max_deg: f64,
    pub bed_contact_mm2: f64,
    pub fits_bed: bool,
}

#[derive(Clone, Debug)]
pub struct SketchCard {
    pub name: String,
    /// `well`, `under`, `redundant` or `conflicting`.
    pub status: &'static str,
    pub dof: usize,
    pub conflicts: usize,
}

#[derive(Clone, Debug)]
pub struct TreeNodeCard {
    pub id: String,
    pub op: String,
    pub depth: u8,
    pub size_mm: Option<[f64; 3]>,
    pub children: usize,
}

/// What an answer left out, by section. [`SpatialSummary::truncation`] is what the summary itself
/// did not read; the rendered note adds what the budget left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TruncationNote {
    pub omitted_blockers: usize,
    pub omitted_parts: usize,
    pub omitted_sketches: usize,
    pub omitted_clearances: usize,
    pub omitted_tree_nodes: usize,
}

/// The plate's spatial snapshot, every coordinate in the model frame (Y up, mm). `ok` is a Splash
/// word, so the Splash answer writes that key quoted.
#[derive(Clone, Debug)]
pub struct SpatialSummary {
    pub head: String,
    /// The whole plate passes fab.verify at its default thresholds.
    pub ok: bool,
    pub part_count: usize,
    pub expects_passed: usize,
    pub expects_failed: usize,
    /// Errors first.
    pub blockers: Vec<BlockerItem>,
    pub parts: Vec<PartCard>,
    /// Deepest overlap first, then the tightest gaps.
    pub clearances: Vec<PairClearance>,
    pub sketches: Vec<SketchCard>,
    /// By depth: every object's emitted solid, then what those read, and so on.
    pub tree: Vec<TreeNodeCard>,
    pub truncation: TruncationNote,
}

/// The blockers that say whether the model is a sound solid, whatever it is printed on.
const STRUCTURAL: &[&str] = &["expect_failed", "expect_not_checked", "sketch_conflict", "sketch_under_constrained", "sketch_redundant", "open_mesh", "non_manifold", "flipped_normals", "self_intersection", "overlap"];

fn instance_of(part: &str) -> &str {
    split_id(part).map_or(part, |(instance, _)| instance)
}

/// Whether `object` names a printed part or an instance with one.
pub fn names_part(ev: &Evaluated, object: &str) -> bool {
    ev.plate.parts.iter().any(|p| p.object == object || instance_of(&p.object) == object)
}

fn card(f: &PartFacts) -> PartCard {
    let (min_mm, max_mm) = f.bounds.unwrap_or(([0.0; 3], [0.0; 3]));
    PartCard {
        name: f.name.clone(),
        engine: f.engine,
        min_mm,
        max_mm,
        size_mm: std::array::from_fn(|k| max_mm[k] - min_mm[k]),
        volume_mm3: f.volume_mm3,
        surface_area_mm2: f.surface_area_mm2,
        watertight: f.watertight,
        euler: f.euler,
        shells: f.shells,
        min_wall_mm: f.min_wall_mm,
        min_wall_at_mm: f.min_wall_at_mm,
        overhang_steep_mm2: f.overhang_steep_mm2,
        overhang_max_deg: f.overhang_max_deg,
        bed_contact_mm2: f.bed_contact_mm2,
        fits_bed: f.fits_bed,
    }
}

/// The feature tree of the placed scripts, by depth: an object's emitted solids at 0, the solids
/// each reads below it. A linked clone shares its original's tree and is left out.
fn tree(compiled: &Compiled, ev: &Evaluated, wanted: &dyn Fn(&str) -> bool) -> Vec<TreeNodeCard> {
    let mut out = Vec::new();
    for inst in compiled.instances.iter().filter(|i| i.link == 0 && wanted(&i.name)) {
        let solids = &inst.script.program.solids;
        let mut seen = HashSet::new();
        let mut level: Vec<usize> = inst.placed.iter().map(|p| p.solid).filter(|&k| k < solids.len() && seen.insert(k)).collect();
        let mut depth = 0u8;
        while !level.is_empty() {
            let mut next = Vec::new();
            for &k in &level {
                let solid = &solids[k];
                let id = part_id(&inst.name, &solid.id);
                let size_mm = ev.objects.iter().find(|o| o.name == id).and_then(|o| o.bounds).map(|(lo, hi)| std::array::from_fn(|a| hi[a] - lo[a]));
                out.push(TreeNodeCard { id, op: solid.proto.to_string(), depth, size_mm, children: solid.inputs.len() });
                next.extend(solid.inputs.iter().copied().filter(|&c| c < solids.len() && seen.insert(c)));
            }
            level = next;
            depth = depth.saturating_add(1);
        }
    }
    out.sort_by_key(|n| n.depth);
    out
}

/// The summary of a verify pass already made (the pass read its pairs out to `opts.clearance_mm`).
pub(crate) fn summarize(head: &str, compiled: &Compiled, ev: &Evaluated, opts: &SummaryOptions, analysis: Analysis) -> SpatialSummary {
    let Analysis { report, parts, pairs } = analysis;
    // the focus: the named parts, then the parts within reach of one
    let focus: Option<Vec<String>> = opts.object.as_deref().map(|object| {
        let mut names: Vec<String> = parts.iter().filter(|f| f.name == object || instance_of(&f.name) == object).map(|f| f.name.clone()).collect();
        let own = names.len();
        for p in &pairs {
            for (a, b) in [(&p.part_a, &p.part_b), (&p.part_b, &p.part_a)] {
                if names[..own].contains(a) && !names.contains(b) {
                    names.push(b.clone());
                }
            }
        }
        names
    });
    let in_focus = |name: &str| focus.as_ref().is_none_or(|names| names.iter().any(|n| n == name || instance_of(n) == name));
    let focused: BTreeSet<&str> = focus.iter().flatten().map(|n| instance_of(n)).collect();

    let blockers = report.issues.iter().map(|(_, b)| b)
        .filter(|b| opts.include_dfm || STRUCTURAL.contains(&b.code))
        .filter(|b| b.part.as_deref().is_none_or(|p| in_focus(p) || (focus.is_some() && b.code.starts_with("sketch_"))))
        .cloned().collect();
    let mut cards: Vec<PartCard> = parts.iter().filter(|f| in_focus(&f.name)).map(card).collect();
    if let Some(names) = &focus {
        cards.sort_by_key(|c| names.iter().position(|n| *n == c.name));
    }
    let clearances = pairs.into_iter()
        .filter(|p| p.gap_mm <= opts.clearance_mm)
        .filter(|p| focus.as_ref().is_none_or(|names| names.contains(&p.part_a) && names.contains(&p.part_b)))
        .collect();
    let mut sketches = Vec::new();
    if opts.include_sketches {
        use makepad_csg_cad::constrain::ConstraintStatus::*;
        let mut seen = BTreeSet::new();
        for inst in compiled.instances.iter().filter(|i| focus.is_none() || focused.contains(i.name.as_str())).filter(|i| seen.insert(i.script.file.clone())) {
            sketches.extend(inst.script.program.sketches.iter().map(|d| SketchCard {
                name: d.name.clone(),
                status: match d.status {
                    WellConstrained => "well",
                    UnderConstrained { .. } => "under",
                    OverConstrainedRedundant { .. } => "redundant",
                    OverConstrainedConflicting { .. } => "conflicting",
                },
                dof: d.dof,
                conflicts: d.conflicts.len(),
            }));
        }
        // the ones to act on first
        sketches.sort_by_key(|c: &SketchCard| match c.status { "conflicting" => 0, "under" => 1, "redundant" => 2, _ => 3 });
    }
    use fab_model::expect::Verdict;
    SpatialSummary {
        head: head.chars().take(HEAD_CHARS).collect(),
        ok: report.pass,
        part_count: ev.plate.parts.len(),
        expects_passed: ev.expects.iter().filter(|j| j.verdict() == Verdict::Pass).count(),
        expects_failed: ev.expects.iter().filter(|j| j.verdict() == Verdict::Fail).count(),
        blockers,
        parts: cards,
        clearances,
        sketches,
        tree: if opts.include_tree { tree(compiled, ev, &|instance| focus.is_none() || focused.contains(instance)) } else { Vec::new() },
        truncation: TruncationNote::default(),
    }
}

/// The plate's summary: one verify pass at the default thresholds, and what it read on the way.
pub fn build_summary(head: &str, compiled: &Compiled, ev: &Evaluated, opts: &SummaryOptions) -> SpatialSummary {
    let analysis = verify::analyse(compiled, ev, &VerifyThresholds::default(), opts.clearance_mm);
    summarize(head, compiled, ev, opts, analysis)
}

/// A value both formats write: numbers already rounded, strings whole.
enum V {
    Null,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    Arr(Vec<V>),
    Obj(Vec<(&'static str, V)>),
}

/// Two decimals, and never a negative zero.
fn r2(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 { 0.0 } else { r }
}

fn num(v: f64) -> V {
    if !v.is_finite() {
        return V::Null;
    }
    let r = r2(v);
    // a whole number is written as one: `12`, not `12.0`
    if r == r.trunc() && r.abs() < 1e15 { V::Int(r as i64) } else { V::Num(r) }
}

fn point(p: [f64; 3]) -> V {
    V::Arr(p.iter().map(|v| num(*v)).collect())
}

fn text(t: &str) -> V {
    V::Str(t.to_string())
}

fn count(n: usize) -> V {
    V::Int(n.min(i64::MAX as usize) as i64)
}

impl V {
    fn splash(&self) -> S {
        match self {
            V::Null => S::Nil,
            V::Bool(b) => S::Bool(*b),
            V::Int(i) => S::Int(*i),
            V::Num(n) => S::Num(*n),
            V::Str(t) => S::Str(t.clone()),
            V::Arr(items) => S::Array(items.iter().map(V::splash).collect()),
            V::Obj(fields) => S::object(fields.iter().map(|(k, v)| (*k, v.splash())).collect()),
        }
    }

    fn json(&self) -> Value {
        match self {
            V::Null => Value::Null,
            V::Bool(b) => Value::Bool(*b),
            V::Int(i) => Value::Int(*i),
            V::Num(n) => Value::F64(*n),
            V::Str(t) => Value::Str(t.clone()),
            V::Arr(items) => Value::Arr(items.iter().map(V::json).collect()),
            V::Obj(fields) => Value::Obj(fields.iter().map(|(k, v)| (k.to_string(), v.json())).collect()),
        }
    }

    /// None where the Splash writer refuses the value (it takes every value made here).
    fn write(&self, format: SummaryFormat) -> Option<String> {
        match format {
            SummaryFormat::Splash => makepad_script::syntax::write::write(&self.splash()).ok(),
            SummaryFormat::Json => Some(self.json().to_json()),
        }
    }
}

/// An object's fields: `lean` (Splash) leaves out the ones at their default.
struct Fields {
    lean: bool,
    fields: Vec<(&'static str, V)>,
}

impl Fields {
    fn new(lean: bool) -> Self {
        Self { lean, fields: Vec::new() }
    }
    fn put(&mut self, key: &'static str, v: V) -> &mut Self {
        self.fields.push((key, v));
        self
    }
    /// Left out of a lean object when it is the default.
    fn unless(&mut self, default: bool, key: &'static str, v: V) -> &mut Self {
        if !(self.lean && default) {
            self.fields.push((key, v));
        }
        self
    }
    fn opt(&mut self, key: &'static str, v: Option<V>) -> &mut Self {
        let default = v.is_none();
        self.unless(default, key, v.unwrap_or(V::Null))
    }
    fn done(&mut self) -> V {
        V::Obj(std::mem::take(&mut self.fields))
    }
}

fn blocker_v(b: &BlockerItem, lean: bool) -> V {
    Fields::new(lean)
        .put("severity", text(b.severity.name()))
        .put("code", text(b.code))
        .opt("part", b.part.as_deref().map(text))
        .put("detail", text(&b.detail))
        .opt("at_mm", b.at_mm.map(point))
        .put("fix", text(&b.fix_hint))
        .done()
}

fn part_v(c: &PartCard, lean: bool, dfm: bool) -> V {
    let mut f = Fields::new(lean);
    f.put("name", text(&c.name))
        .put("engine", text(c.engine))
        .put("min_mm", point(c.min_mm))
        .put("max_mm", point(c.max_mm))
        .put("size_mm", point(c.size_mm))
        .opt("volume_mm3", c.volume_mm3.map(num))
        .unless(c.surface_area_mm2 == 0.0, "area_mm2", num(c.surface_area_mm2))
        .unless(c.watertight, "watertight", V::Bool(c.watertight))
        .unless(c.euler == 2, "euler", V::Int(c.euler))
        .unless(c.shells == 1, "shells", count(c.shells));
    if dfm {
        f.opt("min_wall_mm", c.min_wall_mm.map(num))
            .opt("min_wall_at_mm", c.min_wall_at_mm.map(point))
            .unless(c.overhang_steep_mm2 == 0.0, "overhang_steep_mm2", num(c.overhang_steep_mm2))
            .unless(c.overhang_max_deg == 0.0, "overhang_max_deg", num(c.overhang_max_deg))
            .put("bed_contact_mm2", num(c.bed_contact_mm2))
            .unless(c.fits_bed, "fits_bed", V::Bool(c.fits_bed));
    }
    f.done()
}

fn sketch_v(c: &SketchCard, lean: bool) -> V {
    Fields::new(lean)
        .put("name", text(&c.name))
        .put("status", text(c.status))
        .unless(c.dof == 0, "dof", count(c.dof))
        .unless(c.conflicts == 0, "conflicts", count(c.conflicts))
        .done()
}

fn clearance_v(p: &PairClearance, lean: bool) -> V {
    Fields::new(lean)
        .put("a", text(&p.part_a))
        .put("b", text(&p.part_b))
        .put("state", text(match p.state {
            PairState::Overlap => "overlap",
            PairState::Touch => "touch",
            PairState::Clear => "clear",
        }))
        .put("gap_mm", num(p.gap_mm))
        .put("at_mm", point(p.at_model_mm))
        .put("a_is", text(match p.relation {
            SpatialRelation::Inside => "inside",
            SpatialRelation::Encloses => "enclosing",
            SpatialRelation::Overlaps => "overlapping",
            SpatialRelation::Above => "above",
            SpatialRelation::Below => "below",
            SpatialRelation::LeftOf => "left_of",
            SpatialRelation::RightOf => "right_of",
            SpatialRelation::InFrontOf => "in_front_of",
            SpatialRelation::Behind => "behind",
        }))
        .done()
}

fn tree_v(n: &TreeNodeCard, lean: bool) -> V {
    Fields::new(lean)
        .put("id", text(&n.id))
        .put("op", text(&n.op))
        .unless(n.depth == 0, "depth", V::Int(n.depth as i64))
        .opt("size_mm", n.size_mm.map(point))
        .unless(n.children == 0, "children", count(n.children))
        .done()
}

/// The sections in the order they are packed and written.
const SECTIONS: [&str; 5] = ["blockers", "parts", "sketches", "clearances", "tree"];
/// Each section's first share of the budget, in hundredths: the blockers 30, the parts and
/// sketches 35 between them, the clearances 20, the tree 15. What a section leaves is given out
/// again in the same order.
const SHARES: [(usize, usize); 4] = [(0, 30), (1, 35), (3, 20), (4, 15)];

fn note_v(note: &TruncationNote, lean: bool) -> V {
    Fields::new(lean)
        .unless(note.omitted_blockers == 0, "omitted_blockers", count(note.omitted_blockers))
        .unless(note.omitted_parts == 0, "omitted_parts", count(note.omitted_parts))
        .unless(note.omitted_sketches == 0, "omitted_sketches", count(note.omitted_sketches))
        .unless(note.omitted_clearances == 0, "omitted_clearances", count(note.omitted_clearances))
        .unless(note.omitted_tree_nodes == 0, "omitted_tree_nodes", count(note.omitted_tree_nodes))
        .done()
}

fn document(s: &SpatialSummary, opts: &SummaryOptions, note: &TruncationNote, sections: [Vec<V>; 5]) -> V {
    let (errors, warnings) = s.blockers.iter().fold((0, 0), |(e, w), b| if b.severity == BlockerSeverity::Error { (e + 1, w) } else { (e, w + 1) });
    let lean = opts.format == SummaryFormat::Splash;
    let mut fields = vec![
        ("head", text(&s.head)),
        ("ok", V::Bool(s.ok)),
        ("parts_n", count(s.part_count)),
        ("expects", V::Obj(vec![("passed", count(s.expects_passed)), ("failed", count(s.expects_failed))])),
        ("errors", count(errors)),
        ("warnings", count(warnings)),
        ("truncation", note_v(note, lean)),
    ];
    let present = [true, true, opts.include_sketches, true, opts.include_tree];
    for ((key, items), present) in SECTIONS.into_iter().zip(sections).zip(present) {
        if present {
            fields.push((key, V::Arr(items)));
        }
    }
    V::Obj(fields)
}

fn note_of(s: &SpatialSummary, totals: [usize; 5], take: [usize; 5]) -> TruncationNote {
    let left = |k: usize| totals[k] - take[k];
    TruncationNote {
        omitted_blockers: s.truncation.omitted_blockers + left(0),
        omitted_parts: s.truncation.omitted_parts + left(1),
        omitted_sketches: s.truncation.omitted_sketches + left(2),
        omitted_clearances: s.truncation.omitted_clearances + left(3),
        omitted_tree_nodes: s.truncation.omitted_tree_nodes + left(4),
    }
}

/// The summary's text within `opts.budget_bytes` (clamped to 1024..32768), and what it left out.
///
/// Whole items only. The envelope (head, ok, the counts, `truncation`) is always there. Each
/// section then takes items in its own order (errors before warnings, overlaps before gaps, the
/// tree by depth) while its share of the budget holds, and what is left of the budget is given out
/// again, blockers first. Linear in the items: each is written once to be measured, and the
/// answer once more.
pub fn pack_summary(summary: &SpatialSummary, opts: &SummaryOptions) -> (String, TruncationNote) {
    let budget = opts.budget_bytes.clamp(MIN_BUDGET, MAX_BUDGET);
    let lean = opts.format == SummaryFormat::Splash;
    let items = |k: usize| -> Vec<V> {
        match k {
            0 => summary.blockers.iter().map(|b| blocker_v(b, lean)).collect(),
            1 => summary.parts.iter().map(|c| part_v(c, lean, opts.include_dfm)).collect(),
            2 if opts.include_sketches => summary.sketches.iter().map(|c| sketch_v(c, lean)).collect(),
            3 => summary.clearances.iter().map(|p| clearance_v(p, lean)).collect(),
            4 if opts.include_tree => summary.tree.iter().map(|n| tree_v(n, lean)).collect(),
            _ => Vec::new(),
        }
    };
    let mut all: [Vec<V>; 5] = std::array::from_fn(items);
    // an item the writer refuses, or cannot measure, ends its section there
    let sizes: [Vec<usize>; 5] = std::array::from_fn(|k| all[k].iter().map_while(|v| v.write(opts.format).map(|t| t.len())).collect());
    let totals: [usize; 5] = std::array::from_fn(|k| all[k].len());
    let write = |take: [usize; 5], all: &mut [Vec<V>; 5]| -> (Option<String>, TruncationNote) {
        for k in 0..5 {
            all[k].truncate(take[k]);
        }
        let note = note_of(summary, totals, take);
        (document(summary, opts, &note, std::mem::take(all)).write(opts.format), note)
    };
    // the envelope at its longest: every section empty, every count of the note at its widest
    let widest = note_of(summary, totals.map(|n| n.max(1)), [0; 5]);
    let Some(envelope) = document(summary, opts, &widest, Default::default()).write(opts.format).map(|t| t.len()) else {
        return (fallback(opts.format), note_of(summary, totals, [0; 5]));
    };
    let between = if lean { 2 } else { 1 };
    let mut used = envelope;
    let mut take = [0usize; 5];
    let mut fill = |k: usize, used: &mut usize, cap: &mut usize| {
        while let Some(&size) = sizes[k].get(take[k]) {
            let cost = size + if take[k] > 0 { between } else { 0 };
            if *used + cost > budget || cost > *cap {
                break;
            }
            (*used, *cap, take[k]) = (*used + cost, *cap - cost, take[k] + 1);
        }
    };
    for (k, share) in SHARES {
        let mut cap = budget * share / 100;
        fill(k, &mut used, &mut cap);
        if k == 1 {
            fill(2, &mut used, &mut cap);
        }
    }
    for k in 0..5 {
        let mut cap = usize::MAX;
        fill(k, &mut used, &mut cap);
    }
    // The sizes add up exactly, so this holds at once. Were a writer ever to differ, the answer
    // still holds its budget: the last item of the lowest section goes until it does.
    loop {
        let mut rest: [Vec<V>; 5] = if take == totals { std::mem::take(&mut all) } else { std::array::from_fn(items) };
        let (text, note) = write(take, &mut rest);
        match text {
            Some(text) if text.len() <= budget => return (text, note),
            _ => match (0..5).rev().find(|&k| take[k] > 0) {
                Some(k) => take[k] -= 1,
                None => return (fallback(opts.format), note),
            },
        }
    }
}

/// The answer when not even the envelope can be written: valid in its format, and short.
fn fallback(format: SummaryFormat) -> String {
    match format {
        SummaryFormat::Splash => "{ok: false}".into(),
        SummaryFormat::Json => "{\"ok\":false}".into(),
    }
}

/// Render `summary` within `opts.budget_bytes`, leaving whole items out in priority order and
/// counting them in `truncation` ([`pack_summary`]).
pub fn render_summary(summary: &SpatialSummary, opts: &SummaryOptions) -> String {
    pack_summary(summary, opts).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FabModel, Machine, Session};

    const PRELUDE: &str = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\n";

    fn session(project: &str, scripts: &[(&str, String)]) -> Session {
        let mut s = Session::new(Machine::dual_nozzle_350(), std::env::temp_dir(), fab_model::Modelling::Exact);
        s.model = FabModel::load("Summary", project, scripts.iter().map(|(f, t)| (f.to_string(), t.clone())).collect()).unwrap();
        s.rebuild().unwrap();
        s
    }

    fn summary(s: &Session, opts: &SummaryOptions) -> SpatialSummary {
        build_summary(&s.model.head().text(), s.compiled.as_ref().unwrap(), s.last.as_ref().unwrap(), opts)
    }

    fn json(text: &str) -> Value {
        makepad_model::json::parse(text.as_bytes()).unwrap_or_else(|e| panic!("the summary is JSON ({e}): {text}"))
    }

    fn listed(doc: &Value, key: &str) -> usize {
        doc.get(key).and_then(Value::as_arr).map_or(0, <[Value]>::len)
    }

    fn omitted(doc: &Value, key: &str) -> usize {
        doc.get("truncation").and_then(|t| t.get(key)).and_then(Value::as_u64).unwrap() as usize
    }

    #[test]
    fn summary_strictly_respects_byte_budget_in_splash_and_json() {
        // twenty copies of a block with a thin fin, shelf-packed: twenty parts, twenty thin walls
        let body = format!("{PRELUDE}let base = m.box({{size: [10mm 10mm 10mm] at: [0, 5mm, 0]}})\nlet fin = m.box({{size: [0.35mm 8mm 6mm] at: [0, 13.9mm, 0]}})\nlet body = m.union(base, fin)\nobject(body)\n");
        let project: String = std::iter::once("use mod.fab.*\n".to_string()).chain((1..=20).map(|k| format!("script(\"body.cad.splash\", name: \"part{k}\")\n"))).collect();
        let mut s = session(&project, &[("body.cad.splash", body)]);
        let opts = |budget_bytes, format| SummaryOptions { budget_bytes, format, clearance_mm: 30.0, ..SummaryOptions::default() };
        let all = summary(&s, &opts(MAX_BUDGET, SummaryFormat::Json));
        assert_eq!((all.part_count, all.parts.len()), (20, 20));
        assert!(!all.ok && all.blockers.iter().filter(|b| b.code == "thin_wall" && b.severity == BlockerSeverity::Error).count() == 20, "{:?}", all.blockers);
        assert!(!all.clearances.is_empty() && all.tree.len() >= 20, "neighbours on the shelf and each body's tree: {} pairs, {} nodes", all.clearances.len(), all.tree.len());
        let totals = [("blockers", "omitted_blockers", all.blockers.len()), ("parts", "omitted_parts", all.parts.len()), ("sketches", "omitted_sketches", all.sketches.len()), ("clearances", "omitted_clearances", all.clearances.len()), ("tree", "omitted_tree_nodes", all.tree.len())];
        let mut shown_before = 0;
        for budget in [1024, 2048, 4096] {
            // JSON: within the budget, parses, and every item is either listed or counted
            let (text, note) = pack_summary(&all, &opts(budget, SummaryFormat::Json));
            assert!(text.len() <= budget, "json at {budget}: {} bytes", text.len());
            assert_eq!(text, render_summary(&all, &opts(budget, SummaryFormat::Json)));
            let doc = json(&text);
            let mut shown = 0;
            for (list, count, total) in totals {
                assert_eq!(listed(&doc, list) + omitted(&doc, count), total, "{list} at {budget}: {text}");
                shown += listed(&doc, list);
            }
            assert_eq!([note.omitted_blockers, note.omitted_parts, note.omitted_sketches, note.omitted_clearances, note.omitted_tree_nodes], totals.map(|(_, count, _)| omitted(&doc, count)));
            assert!(doc.get("ok").and_then(Value::as_bool) == Some(false) && doc.get("parts_n").and_then(Value::as_u64) == Some(20) && doc.get("errors").and_then(Value::as_u64) == Some(20), "{text}");
            assert!(listed(&doc, "blockers") >= 1 && shown > shown_before, "a wider budget lists more, and the blockers come first: {text}");
            assert!(budget > 1024 || note.omitted_parts > 0, "twenty parts do not fit 1 KB: {text}");
            assert!(shown == totals.iter().map(|t| t.2).sum::<usize>() || text.len() + 400 > budget, "the budget is used: {} of {budget}", text.len());
            shown_before = shown;

            // Splash: within the budget, parses, and says the same of what it left out
            let (text, note) = pack_summary(&all, &opts(budget, SummaryFormat::Splash));
            assert!(text.len() <= budget, "splash at {budget}: {} bytes", text.len());
            makepad_script::syntax::parse_value(&text).unwrap_or_else(|e| panic!("the summary is Splash ({e:?}): {text}"));
            assert!(text.starts_with("{head: \"") && text.contains("\"ok\": false") && text.contains("parts_n: 20"), "{text}");
            for (key, n) in [("omitted_blockers", note.omitted_blockers), ("omitted_parts", note.omitted_parts), ("omitted_clearances", note.omitted_clearances), ("omitted_tree_nodes", note.omitted_tree_nodes)] {
                assert_eq!(text.contains(&format!("{key}: {n}")), n > 0, "{key} {n}: {text}");
            }
            let count = |needle: &str| text.matches(needle).count();
            assert_eq!(count("code: \"thin_wall\"") + note.omitted_blockers, 20, "{text}");
            assert_eq!(count("engine: \"mesh\"") + note.omitted_parts, 20, "{text}");
        }
        // every budget a call may ask for holds, in both formats, and everything fits the widest
        for budget in [0, 1024, 1025, 1500, 3000, 7777, MAX_BUDGET, usize::MAX] {
            for format in [SummaryFormat::Splash, SummaryFormat::Json] {
                let (text, note) = pack_summary(&all, &opts(budget, format));
                assert!(text.len() <= budget.clamp(MIN_BUDGET, MAX_BUDGET), "{format:?} at {budget}: {} bytes", text.len());
                assert!(budget < MAX_BUDGET || note == TruncationNote::default(), "{format:?} at {budget} leaves out {note:?}");
                match format {
                    SummaryFormat::Json => drop(json(&text)),
                    SummaryFormat::Splash => drop(makepad_script::syntax::parse_value(&text).unwrap_or_else(|e| panic!("{e:?}: {text}"))),
                }
            }
        }

        // through the tool: the budget and the format as arguments, one part's own view, and
        // fab.inspect's compact answer
        let call = |s: &mut Session, tool: &str, args: &str| s.call(tool, &makepad_model::json::parse(args.as_bytes()).unwrap(), None);
        let r = call(&mut s, "summary", r#"{"budget_bytes":2048,"format":"json","clearance_mm":30}"#);
        assert!(r.ok && r.text.len() <= 2048 && listed(&json(&r.text), "parts") > 0, "{}", r.text);
        let r = call(&mut s, "summary", r#"{"object":"part3","include_tree":false,"include_dfm":false}"#);
        assert!(r.ok && r.text.len() <= DEFAULT_BUDGET && r.text.contains("{name: \"part3/body\"") && !r.text.contains("tree:") && !r.text.contains("thin_wall") && !r.text.contains("min_wall_mm"), "{}", r.text);
        assert!(!call(&mut s, "summary", r#"{"object":"nothing"}"#).ok && !call(&mut s, "summary", r#"{"format":"yaml"}"#).ok);
        let r = call(&mut s, "inspect", r#"{"compact":true}"#);
        assert!(r.ok && r.text.len() < INSPECT_BUDGET + 256 && r.text.contains("can_undo:") && r.text.contains("parts_n: 20") && !r.text.contains("project:"), "{}", r.text);
        assert!(call(&mut s, "inspect", r#"{"compact":false,"program":false}"#).text.contains("project:"), "without compact, fab.inspect answers as before");
    }

    #[test]
    fn summary_coordinates_are_in_model_frame() {
        // a block centred on model [10, 20, 30] mm with a thin fin on top, and a second object
        // beside it, so the bed's shelf pack places both away from where the model has them
        let source = format!("{PRELUDE}let base = m.box({{size: [10mm 10mm 10mm] at: [10mm, 20mm, 30mm]}})\nlet fin = m.box({{size: [0.3mm 6mm 6mm] at: [10mm, 27.9mm, 30mm]}})\nlet body = m.union(base, fin)\nobject(body)\nlet other = m.box({{size: [8mm 8mm 8mm] at: [-40mm, 4mm, 0]}})\nobject(other)\n");
        let s = session("use mod.fab.*\nscript(\"box.cad.splash\", name: \"box\")\n", &[("box.cad.splash", source)]);
        let ev = s.last.as_ref().unwrap();
        let all = summary(&s, &SummaryOptions::default());
        let card = all.parts.iter().find(|c| c.name == "box/body").unwrap_or_else(|| panic!("{:?}", all.parts));
        let near = |a: [f64; 3], b: [f64; 3], tol: f64| (0..3).all(|k| (a[k] - b[k]).abs() <= tol);
        assert!(near(card.min_mm, [5.0, 15.0, 25.0], 1e-6) && near(card.max_mm, [15.0, 30.9, 35.0], 1e-6) && near(card.size_mm, [10.0, 15.9, 10.0], 1e-6), "the model box, Y up: {card:?}");
        // the bed has the part elsewhere and turned Z up: the plate's own box is not the model's
        let i = ev.plate.parts.iter().position(|p| p.object == "box/body").unwrap();
        let plate = ev.plate.parts[i].bounds();
        assert!(plate.min[2].abs() < 1e-6 && (plate.max[2] - 15.9).abs() < 1e-6 && !near(plate.min, card.min_mm, 1.0), "the plate box is the printer's: {plate:?}");
        // the thin wall's point lies on the fin, where the model has it
        let thin = all.blockers.iter().find(|b| b.code == "thin_wall").unwrap_or_else(|| panic!("{:?}", all.blockers));
        let at = thin.at_mm.unwrap();
        assert!(thin.part.as_deref() == Some("box/body") && (at[0] - 10.0).abs() <= 0.16 && (25.0..=31.0).contains(&at[1]) && (27.0..=33.0).contains(&at[2]), "the fin is at x 10, y 25..30.9, z 27..33: {at:?}");
        assert!(card.min_wall_at_mm.is_some_and(|p| near(p, at, 1e-9)) && card.min_wall_mm.is_some_and(|w| (w - 0.3).abs() < 0.02), "{card:?}");
        assert!(thin.fix_hint.contains("widen wall from 0.30mm to >=0.80mm at ["), "{}", thin.fix_hint);
        assert!(card.watertight && card.shells == 1 && card.euler == 2 && card.fits_bed && card.volume_mm3.is_some_and(|v| (v - 1010.44).abs() < 2.0), "{card:?}");
        assert!((card.bed_contact_mm2 - 100.0).abs() < 1e-6 && card.overhang_max_deg == 0.0 && card.overhang_steep_mm2 == 0.0, "it stands on its base and nothing hangs over: {card:?}");
        // the text holds the same numbers, rounded to 0.01 mm, never a negative zero
        let text = render_summary(&all, &SummaryOptions::default());
        assert!(text.contains("name: \"box/body\", engine: \"mesh\", min_mm: [5, 15, 25], max_mm: [15, 30.9, 35], size_mm: [10, 15.9, 10]") && !text.contains("-0,") && !text.contains("-0]") && !text.contains("-0.0"), "{text}");
        let other = all.parts.iter().find(|c| c.name == "box/other").unwrap();
        assert!(near(other.min_mm, [-44.0, 0.0, -4.0], 1e-6) && near(other.max_mm, [-36.0, 8.0, 4.0], 1e-6), "{other:?}");
        assert_eq!(r2(-0.001).to_bits(), 0.0f64.to_bits());
    }
}
