//! The document model: cells, a dependency graph with topological
//! recalculation, per-cell formatting, undo/redo, and CSV.
//!
//! Nothing here knows about Makepad either — the whole workbook can be driven
//! and asserted from tests.

use crate::formula::{self, CellRef, ErrKind, Expr, Value, ValueCache};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

pub type Pos = (usize, usize);

// ---------------------------------------------------------------------------
// formatting
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum NumFormat {
    #[default]
    General,
    /// `0.00`
    Fixed2,
    /// `#,##0.00`
    Thousands,
    /// `0.0%`
    Percent,
    CurrencyUsd,
    CurrencyEur,
    CurrencyGbp,
    IsoDate,
    Time,
    DateTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum HAlign {
    /// Numbers right, text left — the spreadsheet default.
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

impl HAlign {
    /// The 0.0/0.5/1.0 the grid's `CellStyle` wants.
    pub fn factor(self, is_num: bool) -> f64 {
        match self {
            HAlign::Auto => {
                if is_num {
                    1.0
                } else {
                    0.0
                }
            }
            HAlign::Left => 0.0,
            HAlign::Center => 0.5,
            HAlign::Right => 1.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellFormat {
    pub bold: bool,
    pub italic: bool,
    pub align: HAlign,
    pub num: NumFormat,
}

impl CellFormat {
    pub fn is_default(&self) -> bool {
        *self == CellFormat::default()
    }
}

/// Group the integer part with thousands separators.
fn group_thousands(int_part: &str) -> String {
    let (sign, digits) = match int_part.strip_prefix('-') {
        Some(d) => ("-", d),
        None => ("", int_part),
    };
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{sign}{out}")
}

/// Render a value for the grid, applying the cell's number format. Non-numeric
/// values ignore the format entirely, exactly as in Excel.
pub fn display_value(v: &Value, fmt: NumFormat) -> String {
    display_in_epoch(v, fmt, false)
}

fn display_in_epoch(v: &Value, fmt: NumFormat, date_1904: bool) -> String {
    let Value::Num(n) = v else {
        return v.to_text();
    };
    match fmt {
        NumFormat::General => formula::format_general(*n),
        NumFormat::Fixed2 => format!("{:.2}", n),
        NumFormat::IsoDate | NumFormat::Time | NumFormat::DateTime => {
            let seconds = ((n - n.floor()) * 86400.0).round() as u32;
            let time = || format!("{:02}:{:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
            if fmt == NumFormat::Time {
                return time();
            }
            let day = n.floor() + if fmt == NumFormat::DateTime && seconds == 86400 { 1.0 } else { 0.0 };
            let date = if !date_1904 && day == 60.0 {
                "1900-02-29".to_string()
            } else {
                let date = if date_1904 { (day - 24107.0) as i32 } else { excel_day(day) };
                makepad_civil_time::format_iso(date)
            };
            if fmt == NumFormat::DateTime { format!("{date} {}", time()) } else { date }
        }
        NumFormat::Thousands
        | NumFormat::CurrencyUsd
        | NumFormat::CurrencyEur
        | NumFormat::CurrencyGbp => {
            let s = format!("{:.2}", n);
            let (i, f) = s.split_once('.').unwrap_or((s.as_str(), "00"));
            let symbol = match fmt {
                NumFormat::CurrencyUsd => "$",
                NumFormat::CurrencyEur => "€",
                NumFormat::CurrencyGbp => "£",
                _ => "",
            };
            format!("{symbol}{}.{}", group_thousands(i), f)
        }
        NumFormat::Percent => format!("{:.1}%", n * 100.0),
    }
}

// ---------------------------------------------------------------------------
// cells
// ---------------------------------------------------------------------------

pub(crate) fn excel_day(serial: f64) -> makepad_civil_time::Day {
    (serial.floor() - if serial >= 60.0 { 25569.0 } else { 25568.0 }) as i32
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CellHyperlink {
    pub target: String,
    pub tooltip: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    /// Exactly what the user typed, `=` and all.
    pub input: String,
    /// Parsed formula, if the input started with `=`.
    pub ast: Option<Arc<Expr>>,
    /// Typed literal, or an imported cached result for a formula the engine cannot evaluate.
    pub literal: Value,
    pub format: CellFormat,
    pub hyperlink: Option<CellHyperlink>,
    pub(crate) shared_formula: Option<crate::xlsx::SharedFormula>,
}

impl Cell {
    fn translated(&self, drow: isize, dcol: isize) -> Self {
        let mut cell = self.clone();
        if self.ast.is_some() {
            cell.input = translate_input(&self.input, drow, dcol);
            cell.literal = Value::Empty;
            cell.shared_formula = None;
        }
        cell
    }

    fn set_input(&mut self, input: &str) {
        self.input = input.to_string();
        self.ast = None;
        self.shared_formula = None;
        self.literal = Value::Empty;
        if let Some(src) = input.strip_prefix('=') {
            match formula::parse(src) {
                Ok(e) => self.ast = Some(Arc::new(e)),
                // A formula that will not parse is stored as a parse error, so
                // the text stays editable but the cell shows #ERROR!.
                Err(_) => self.ast = Some(Arc::new(Expr::ErrLit(ErrKind::Parse))),
            }
            return;
        }
        self.literal = coerce_literal(input);
    }
}

/// Typed text becomes a number when it reads as one, a bool for TRUE/FALSE,
/// text otherwise. A trailing `%` makes a percentage.
fn coerce_literal(input: &str) -> Value {
    let t = input.trim();
    if t.is_empty() {
        return Value::Empty;
    }
    if let Ok(n) = t.parse::<f64>() {
        if n.is_finite() {
            return Value::Num(n);
        }
    }
    if let Some(p) = t.strip_suffix('%') {
        if let Ok(n) = p.trim().parse::<f64>() {
            if n.is_finite() {
                return Value::Num(n / 100.0);
            }
        }
    }
    match t.to_ascii_uppercase().as_str() {
        "TRUE" => Value::Bool(true),
        "FALSE" => Value::Bool(false),
        _ => Value::Text(input.to_string()),
    }
}

// ---------------------------------------------------------------------------
// sheet
// ---------------------------------------------------------------------------

pub struct Sheet {
    pub id: u64,
    pub date_1904: bool,
    pub very_hidden: bool,
    pub name: String,
    pub hidden: bool,
    bounds: std::cell::Cell<Option<(Pos, Pos)>>,
    bounds_dirty: std::cell::Cell<bool>,
    // A worker can pin a save without copying every populated cell. The
    // editor detaches a sheet only if it changes while that snapshot lives.
    cells: Arc<HashMap<Pos, Cell>>,
    values: Arc<ValueCache>,
    /// Outgoing subscriptions on other sheets, and readers of this sheet.
    reads: HashMap<Pos, Vec<(u64, Pos, Pos)>>,
    readers: Readers,
    /// display column -> width in points, when the user resized it
    pub col_widths: HashMap<usize, f64>,
    /// The file (or storage key) this sheet was opened from or last saved
    /// to. The document controller handles overwrite confirmation.
    pub file: Option<String>,
}

impl Default for Sheet {
    fn default() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed) as u64,
            date_1904: false,
            very_hidden: false,
            name: String::new(),
            hidden: false,
            bounds: Default::default(),
            bounds_dirty: Default::default(),
            cells: Default::default(),
            values: Default::default(),
            reads: Default::default(),
            readers: Default::default(),
            col_widths: Default::default(),
            file: None,
        }
    }
}

impl Sheet {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    /// The raw text of a cell — what the formula bar shows.
    pub fn input(&self, pos: Pos) -> &str {
        self.cells.get(&pos).map(|c| c.input.as_str()).unwrap_or("")
    }

    pub fn value(&self, pos: Pos) -> Value {
        self.values.get(pos).cloned().unwrap_or(Value::Empty)
    }

    pub fn format(&self, pos: Pos) -> CellFormat {
        self.cells
            .get(&pos)
            .map(|c| c.format.clone())
            .unwrap_or_default()
    }

    /// What the grid prints in this cell.
    pub fn display(&self, pos: Pos) -> String {
        let v = self.value(pos);
        if matches!(v, Value::Empty) {
            return String::new();
        }
        if matches!(v, Value::Err(ErrKind::Name | ErrKind::Parse)) {
            if let Some(cell) = self.cells.get(&pos).filter(|c| c.ast.is_some()) {
                if cell.shared_formula.is_some() && cell.literal == Value::Empty {
                    return "#ERROR! · unsupported shared formula".into();
                }
                if cell.literal != Value::Empty {
                    return format!("{} · stale cache: {}", v.to_text(), cell.literal.to_text());
                }
            }
        }
        display_in_epoch(&v, self.format(pos).num, self.date_1904)
    }

    /// How many cells hold a formula. CSV stores what cells show, so Save
    /// reports this many formulas written as their values.
    pub fn formula_count(&self) -> usize {
        self.cells.values().filter(|c| c.ast.is_some()).count()
    }

    /// Bounding box of every non-empty cell, or None when the sheet is blank.
    pub fn used_range(&self) -> Option<(Pos, Pos)> {
        if !self.bounds_dirty.replace(false) {
            return self.bounds.get();
        }
        self.bounds.set(None);
        let mut it = self
            .cells
            .iter()
            .filter(|(_, c)| !c.input.is_empty())
            .map(|(p, _)| *p);
        let first = it.next()?;
        let (mut r0, mut c0, mut r1, mut c1) = (first.0, first.1, first.0, first.1);
        for (r, c) in it {
            r0 = r0.min(r);
            c0 = c0.min(c);
            r1 = r1.max(r);
            c1 = c1.max(c);
        }
        self.bounds.set(Some(((r0, c0), (r1, c1))));
        self.bounds.get()
    }

    pub fn cells_iter(&self) -> impl Iterator<Item = (Pos, &Cell)> {
        self.cells.iter().map(|(pos, cell)| (*pos, cell))
    }

    pub fn hyperlink(&self, pos: Pos) -> Option<&CellHyperlink> {
        self.cells.get(&pos)?.hyperlink.as_ref()
    }

    pub fn set_hyperlink(&mut self, pos: Pos, link: Option<CellHyperlink>) {
        Arc::make_mut(&mut self.cells).entry(pos).or_default().hyperlink = link;
        self.write_format(pos, |_| {});
    }

    pub fn set_cell_raw(
        &mut self,
        pos: Pos,
        input: &str,
        format: CellFormat,
        hyperlink: Option<CellHyperlink>,
    ) {
        self.write(pos, input);
        Arc::make_mut(&mut self.cells).entry(pos).or_default().hyperlink = hyperlink;
        self.write_format(pos, |f| *f = format);
    }

    // Imported OOXML distinguishes explicit text, booleans and errors even when
    // their spelling could be parsed as a formula or a number in the editor.
    pub(crate) fn set_literal_raw(
        &mut self,
        pos: Pos,
        input: String,
        value: Value,
        format: CellFormat,
    ) {
        self.write(pos, "");
        self.update_bounds(pos, !input.is_empty());
        Arc::make_mut(&mut self.cells).insert(
            pos,
            Cell {
                input,
                literal: value,
                format,
                ..Default::default()
            },
        );
    }

    pub(crate) fn set_formula_cache(&mut self, pos: Pos, value: Value) {
        if let Some(cell) = Arc::make_mut(&mut self.cells).get_mut(&pos) {
            cell.literal = value;
        }
    }

    pub(crate) fn set_shared_formula(&mut self, pos: Pos, shared: crate::xlsx::SharedFormula) {
        if let Some(cell) = Arc::make_mut(&mut self.cells).get_mut(&pos) {
            cell.shared_formula = Some(shared);
        }
    }

    fn update_bounds(&mut self, pos: Pos, present: bool) {
        match (self.bounds.get(), present) {
            (Some((a, b)), true) => self.bounds.set(Some((
                (a.0.min(pos.0), a.1.min(pos.1)),
                (b.0.max(pos.0), b.1.max(pos.1)),
            ))),
            (None, true) => self.bounds.set(Some((pos, pos))),
            (Some((a, b)), false)
                if self.cells.get(&pos).is_some_and(|c| !c.input.is_empty())
                    && (a.0 == pos.0 || b.0 == pos.0 || a.1 == pos.1 || b.1 == pos.1) =>
            {
                self.bounds_dirty.set(true)
            }
            _ => {}
        }
    }

    // -- mutation ---------------------------------------------------------

    /// Set a cell's text. Recalculation rewires all changed references together;
    /// callers batch a set of writes and then call [`Sheet::recalc`].
    pub(crate) fn write(&mut self, pos: Pos, input: &str) {
        self.update_bounds(pos, !input.is_empty());
        if input.is_empty() {
            // Keep a cell that still carries formatting.
            match Arc::make_mut(&mut self.cells).get_mut(&pos) {
                Some(c) if !c.format.is_default() || c.hyperlink.is_some() => {
                    c.set_input("");
                }
                _ => {
                    Arc::make_mut(&mut self.cells).remove(&pos);
                }
            }
            return;
        }
        let cell = Arc::make_mut(&mut self.cells).entry(pos).or_default();
        cell.set_input(input);
    }

    fn clear(&mut self, pos: Pos) {
        self.write(pos, "");
        self.set_hyperlink(pos, None);
    }

    fn write_format(&mut self, pos: Pos, f: impl FnOnce(&mut CellFormat)) {
        let cell = Arc::make_mut(&mut self.cells).entry(pos).or_default();
        f(&mut cell.format);
        if cell.input.is_empty()
            && cell.literal == Value::Empty
            && cell.format.is_default()
            && cell.hyperlink.is_none()
        {
            Arc::make_mut(&mut self.cells).remove(&pos);
        }
    }

    /// Recompute changed cells and their dependents on a standalone sheet.
    pub fn recalc(&mut self, seeds: &[Pos]) {
        recalculate(std::slice::from_mut(self), &[seeds.to_vec()], false);
    }

    fn eval_one<'a>(&self, pos: Pos, lookup: &impl Fn(&str) -> Option<&'a Sheet>) -> Value {
        let Some(cell) = self.cells.get(&pos) else {
            return Value::Empty;
        };
        match &cell.ast {
            None => cell.literal.clone(),
            Some(ast) => {
                let mut src = WorkbookCellSource {
                    local: self,
                    lookup,
                };
                // Imported caches are evidence for recovery, never live inputs.
                formula::eval(ast, &mut src)
            }
        }
    }

    pub fn recalc_all(&mut self) {
        recalculate(std::slice::from_mut(self), &[], true);
    }

    fn write_cell(&mut self, pos: Pos, cell: &Cell) {
        if cell.ast.is_some() {
            self.set_cell_raw(
                pos,
                &cell.input,
                cell.format.clone(),
                cell.hyperlink.clone(),
            );
            self.set_formula_cache(pos, cell.literal.clone());
            if let Some(shared) = &cell.shared_formula {
                self.set_shared_formula(pos, shared.clone());
            }
        } else {
            self.set_literal_raw(
                pos,
                cell.input.clone(),
                cell.literal.clone(),
                cell.format.clone(),
            );
            self.set_hyperlink(pos, cell.hyperlink.clone());
        }
    }

    // -- snapshots for undo ------------------------------------------------

    fn snapshot(&self, positions: &[Pos]) -> Vec<(Pos, Option<Cell>)> {
        positions
            .iter()
            .map(|p| (*p, self.cells.get(p).cloned()))
            .collect()
    }

    fn swap_cells(&mut self, snap: &mut [(Pos, Option<Cell>)]) {
        for (pos, saved) in snap {
            self.update_bounds(*pos, saved.as_ref().is_some_and(|c| !c.input.is_empty()));
            *saved = match saved.take() {
                Some(c) => Arc::make_mut(&mut self.cells).insert(*pos, c),
                None => Arc::make_mut(&mut self.cells).remove(pos),
            };
        }
    }

    pub fn range_stats(&self, (start, end): (Pos, Pos)) -> SelectionStats {
        let mut stats = SelectionStats::default();
        self.values.visit(start, end, |_, value| stats.add(value));
        stats
    }

    // -- statistics --------------------------------------------------------

    /// SUM / COUNT / numeric-count over a set of cells, for the status bar.
    pub fn stats(&self, positions: impl Iterator<Item = Pos>) -> SelectionStats {
        let mut s = SelectionStats::default();
        for p in positions {
            if let Some(value) = self.values.get(p) {
                s.add(value);
            }
        }
        s
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct SelectionStats {
    /// Non-empty cells.
    pub count: usize,
    /// Cells holding a number.
    pub numeric: usize,
    pub sum: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl SelectionStats {
    fn add(&mut self, v: &Value) {
        if let Value::Num(n) = *v {
            self.numeric += 1;
            self.sum += n;
            self.min = Some(self.min.map_or(n, |m| m.min(n)));
            self.max = Some(self.max.map_or(n, |m| m.max(n)));
        }
        if *v != Value::Empty {
            self.count += 1;
        }
    }

    pub fn average(&self) -> Option<f64> {
        (self.numeric > 0).then(|| self.sum / self.numeric as f64)
    }
}

// ---------------------------------------------------------------------------
// Workbook dependencies
// ---------------------------------------------------------------------------

type Node = (u64, Pos);
type Subscription = (Pos, Pos, Node);

/// Index both axes by the smallest aligned intervals covering the rectangle.
/// A point probes one bucket per occupied pair of levels, then checks bounds.
/// An entire column costs one subscription, even if the sheet is empty.
#[derive(Default)]
struct Readers {
    points: HashMap<Pos, HashSet<Node>>,
    intervals: HashMap<(u32, u32), HashMap<Pos, HashSet<Subscription>>>,
}

impl Readers {
    fn update(&mut self, start: Pos, end: Pos, reader: Node, add: bool) {
        if start == end {
            if add {
                self.points.entry(start).or_default().insert(reader);
            } else if let Some(set) = self.points.get_mut(&start) {
                set.remove(&reader);
                if set.is_empty() {
                    self.points.remove(&start);
                }
            }
            return;
        }
        let level = (
            usize::BITS - (start.0 ^ end.0).leading_zeros(),
            usize::BITS - (start.1 ^ end.1).leading_zeros(),
        );
        let bucket = Self::bucket(start, level);
        let edge = (start, end, reader);
        let buckets = self.intervals.entry(level).or_default();
        if add {
            buckets.entry(bucket).or_default().insert(edge);
        } else if let Some(set) = buckets.get_mut(&bucket) {
            set.remove(&edge);
            if set.is_empty() {
                buckets.remove(&bucket);
            }
            if buckets.is_empty() {
                self.intervals.remove(&level);
            }
        }
    }

    fn bucket(pos: Pos, level: (u32, u32)) -> Pos {
        (pos.0.checked_shr(level.0).unwrap_or(0), pos.1.checked_shr(level.1).unwrap_or(0))
    }

    fn visit(&self, pos: Pos, mut emit: impl FnMut(Node)) {
        if let Some(set) = self.points.get(&pos) {
            for &reader in set {
                emit(reader);
            }
        }
        for (&level, buckets) in &self.intervals {
            let bucket = Self::bucket(pos, level);
            if let Some(set) = buckets.get(&bucket) {
                for &(a, b, reader) in set {
                    if contains((a, b), pos) {
                        emit(reader);
                    }
                }
            }
        }
    }
}

fn rectangle((a, b): (Pos, Pos)) -> impl Iterator<Item = Pos> {
    (a.0..=b.0).flat_map(move |r| (a.1..=b.1).map(move |c| (r, c)))
}

fn contains((a, b): (Pos, Pos), p: Pos) -> bool {
    (a.0..=b.0).contains(&p.0) && (a.1..=b.1).contains(&p.1)
}

// IF evaluates lazily, but both arms participate in the static graph. A
// dormant self-reference is circular. Only members of that component are
// forced to #CIRC!, so downstream IF/IFERROR can handle it normally.
fn recalculate(sheets: &mut [Sheet], seeds: &[Vec<Pos>], full: bool) {
    let mut ids = HashMap::new();
    let mut names = HashMap::new();
    for (i, sheet) in sheets.iter_mut().enumerate() {
        ids.insert(sheet.id, i);
        names.insert(sheet.name.to_lowercase(), i);
        if full {
            if let Some(values) = Arc::get_mut(&mut sheet.values) {
                values.clear();
            } else {
                sheet.values = Arc::default();
            }
            sheet.readers = Readers::default();
            sheet.reads.clear();
        }
    }

    let mut dirty = HashSet::new();
    let mut pending = VecDeque::new();
    for i in 0..sheets.len() {
        let all;
        let positions = if full {
            all = sheets[i].cells.keys().copied().collect::<Vec<_>>();
            &all
        } else {
            &seeds[i]
        };
        for &pos in positions {
            let node = (sheets[i].id, pos);
            if let Some(old) = sheets[i].reads.remove(&pos) {
                for (id, a, b) in old {
                    if let Some(&j) = ids.get(&id) {
                        sheets[j].readers.update(a, b, node, false);
                    }
                }
            }
            let cell = sheets[i].cells.get(&pos);
            if let Some(ast) = cell.and_then(|c| c.ast.as_ref()) {
                let mut reads = Vec::new();
                ast.each_range(&mut |name, a, b| {
                    let target = match name {
                        Some(n) => names.get(&n.to_lowercase()).copied(),
                        None => Some(i),
                    };
                    if let Some(j) = target {
                        reads.push((sheets[j].id, a, b));
                    }
                });
                for &(id, a, b) in &reads {
                    sheets[ids[&id]].readers.update(a, b, node, true);
                }
                sheets[i].reads.insert(pos, reads);
            } else {
                let value = cell.map(|c| c.literal.clone()).unwrap_or_default();
                Arc::make_mut(&mut sheets[i].values).set(pos, value);
                if full || (sheets[i].readers.intervals.is_empty() && !sheets[i].readers.points.contains_key(&pos)) {
                    continue;
                }
            }
            if dirty.insert(node) {
                pending.push_back(node);
            }
        }
    }

    // Literals are already in the cache. Build only the reachable formula
    // subgraph. Looking up a dirty formula as a point also orders range sums.
    let mut forward: HashMap<Node, Vec<Node>> = HashMap::new();
    let mut reverse: HashMap<Node, Vec<Node>> = HashMap::new();
    while let Some(node @ (id, pos)) = pending.pop_front() {
        let sheet = &sheets[ids[&id]];
        let formula = sheet.reads.contains_key(&pos);
        sheet.readers.visit(pos, |reader| {
            if !ids.contains_key(&reader.0) {
                return;
            }
            if dirty.insert(reader) {
                pending.push_back(reader);
            }
            if formula {
                forward.entry(node).or_default().push(reader);
                reverse.entry(reader).or_default().push(node);
            }
        });
    }

    // Iterative Kosaraju gives source components first without recursing
    // through potentially very long chains of cells.
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    let mut stack = Vec::new();
    for root in dirty {
        if !sheets[ids[&root.0]].reads.contains_key(&root.1) || seen.contains(&root) {
            continue;
        }
        stack.push((root, false));
        while let Some((node, done)) = stack.pop() {
            if done {
                order.push(node);
            } else if seen.insert(node) {
                stack.push((node, true));
                if let Some(next) = forward.get(&node) {
                    stack.extend(next.iter().map(|&n| (n, false)));
                }
            }
        }
    }
    let mut component = Vec::new();
    for root in order.into_iter().rev() {
        if !seen.remove(&root) {
            continue;
        }
        component.clear();
        component.push(root);
        let mut cursor = 0;
        while cursor < component.len() {
            if let Some(prev) = reverse.get(&component[cursor]) {
                component.extend(prev.iter().copied().filter(|n| seen.remove(n)));
            }
            cursor += 1;
        }
        let cycle = component.len() > 1 || forward.get(&root).is_some_and(|v| v.contains(&root));
        for &(id, pos) in &component {
            let i = ids[&id];
            let value = if cycle {
                Value::Err(ErrKind::Circ)
            } else {
                sheets[i].eval_one(pos, &|name| names.get(&name.to_lowercase()).map(|&j| &sheets[j]))
            };
            Arc::make_mut(&mut sheets[i].values).set(pos, value);
        }
    }
}

struct WorkbookCellSource<'a, F> {
    local: &'a Sheet,
    lookup: &'a F,
}

impl<'a, 's: 'a, F: Fn(&str) -> Option<&'s Sheet>> formula::CellSource
    for WorkbookCellSource<'a, F>
{
    fn cell_value(&mut self, row: usize, col: usize) -> Value {
        self.local.value((row, col))
    }

    fn sheet_cell_value(&mut self, sheet: &str, row: usize, col: usize) -> Value {
        match self.cached_values(Some(sheet)) {
            Ok(Some(values)) => values.get((row, col)).cloned().unwrap_or_default(),
            _ => Value::Err(ErrKind::Ref),
        }
    }

    fn cached_values(&self, sheet: Option<&str>) -> Result<Option<&ValueCache>, ErrKind> {
        let sheet = match sheet {
            Some(name) if !formula::eq_ignore_case(name, &self.local.name) => {
                (self.lookup)(name).ok_or(ErrKind::Ref)?
            }
            _ => self.local,
        };
        Ok(Some(&sheet.values))
    }
}

struct UndoEntry {
    active_sheet: usize,
    change: Change,
}

enum Change {
    Cells { slices: Vec<SheetUndoSlice>, style_only: bool },
    Tab {
        index: usize,
        stored: Option<Box<Sheet>>,
        other_active: usize,
        formulas: Vec<SheetUndoSlice>,
    },
    Rename { index: usize, name: String, formulas: Vec<SheetUndoSlice> },
    Width { col: usize, width: Option<f64> },
}

struct SheetUndoSlice {
    sheet: usize,
    cells: Vec<(Pos, Option<Cell>)>,
}

// ---------------------------------------------------------------------------
// workbook
// ---------------------------------------------------------------------------

pub struct Workbook {
    pub sheets: Vec<Sheet>,
    pub active: usize,
    pub xlsx_imported: bool,
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
}

impl Default for Workbook {
    fn default() -> Self {
        Self {
            sheets: vec![Sheet::new("Sheet1")],
            active: 0,
            xlsx_imported: false,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

pub fn unique_sheet_name(name: &str, used: &mut HashSet<String>) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{fffe}' | '\u{ffff}'))
        .map(|c| if "\\/?*[]:".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim_matches(|c: char| c == '\'' || c.is_whitespace());
    let base = if clean.is_empty() { "Sheet" } else { clean };
    for n in 1usize.. {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!(" ({n})")
        };
        let mut room = 31 - suffix.len();
        let mut candidate: String = base
            .chars()
            .take_while(|c| {
                if room < c.len_utf16() {
                    return false;
                }
                room -= c.len_utf16();
                true
            })
            .collect();
        candidate.truncate(candidate.trim_end_matches('\'').len());
        candidate.push_str(&suffix);
        if used.insert(candidate.to_lowercase()) {
            return candidate;
        }
    }
    unreachable!()
}

/// Rewrite only sheet prefixes. Keep original spacing, anchors, string
/// literals, and even unsupported formula syntax intact.
pub(crate) fn rewrite_qualifiers(input: &str, names: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut chars = input.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let quoted = c == '\'';
        if quoted || c == '"' {
            while let Some((_, next)) = chars.next() {
                if next == c {
                    if chars.peek().is_some_and(|&(_, x)| x == c) {
                        chars.next();
                    } else {
                        break;
                    }
                }
            }
        } else if c.is_alphanumeric() || matches!(c, '_' | '.') {
            while chars.peek().is_some_and(|&(_, x)| x.is_alphanumeric() || matches!(x, '_' | '.')) {
                chars.next();
            }
        } else {
            out.push(c);
            continue;
        }
        let end = chars.peek().map_or(input.len(), |&(i, _)| i);
        let token = &input[start..end];
        if c != '"' && input[end..].trim_start().starts_with('!') {
            let name = if quoted && token.len() >= 2 {
                token[1..token.len() - 1].replace("''", "'")
            } else {
                token.to_string()
            };
            if let Some(new) = names.get(&name.to_lowercase()) {
                if quoted || !new.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    || new.starts_with(|x: char| x.is_ascii_digit())
                {
                    out.push('\'');
                    out.push_str(&new.replace('\'', "''"));
                    out.push('\'');
                } else {
                    out.push_str(new);
                }
                continue;
            }
        }
        out.push_str(token);
    }
    out
}

impl Workbook {
    pub fn sheet_index(&self, name: &str) -> Option<usize> {
        self.sheets
            .iter()
            .position(|s| formula::eq_ignore_case(&s.name, name))
    }
    pub fn select_sheet_by_name(&mut self, name: &str) -> bool {
        if let Some(index) = self.sheet_index(name).filter(|&i| !self.sheets[i].hidden) {
            self.active = index;
            true
        } else {
            false
        }
    }

    pub fn sheet_by_name(&self, name: &str) -> Option<&Sheet> {
        self.sheets.get(self.sheet_index(name)?)
    }
    pub fn sheet_by_name_mut(&mut self, name: &str) -> Option<&mut Sheet> {
        let i = self.sheet_index(name)?;
        self.sheets.get_mut(i)
    }
    pub fn ensure_hidden_sheet(&mut self, name: &str) -> usize {
        let index = self.sheet_index(name).unwrap_or_else(|| {
            let mut hidden = Sheet::new(name);
            hidden.date_1904 = self.sheet().date_1904;
            self.sheets.push(hidden);
            self.recalc_all();
            self.sheets.len() - 1
        });
        self.sheets[index].hidden = true;
        index
    }
    pub fn recalc_all(&mut self) {
        recalculate(&mut self.sheets, &[], true);
    }

    fn recalc_workbook(&mut self, seeds: Vec<Vec<Pos>>) {
        recalculate(&mut self.sheets, &seeds, false);
    }

    /// Immutable data for document workers. Derived subscriptions and history
    /// stay with the editor and can be rebuilt on a new document install.
    pub(crate) fn snapshot(&self) -> Self {
        let sheets = self.sheets.iter().map(|s| Sheet {
            id: s.id,
            name: s.name.clone(),
            hidden: s.hidden,
            very_hidden: s.very_hidden,
            date_1904: s.date_1904,
            bounds: s.bounds.clone(),
            bounds_dirty: s.bounds_dirty.clone(),
            cells: s.cells.clone(),
            values: s.values.clone(),
            col_widths: s.col_widths.clone(),
            file: s.file.clone(),
            ..Sheet::default()
        }).collect();
        Self { sheets, active: self.active, xlsx_imported: self.xlsx_imported, undo: Vec::new(), redo: Vec::new() }
    }

    pub fn set_cell_with_link(
        &mut self,
        pos: Pos,
        input: &str,
        format: Option<CellFormat>,
        hyperlink: Option<CellHyperlink>,
    ) {
        self.transact(&[pos], |s, p| {
            s.set_cell_raw(
                p,
                input,
                format.clone().unwrap_or_else(|| s.format(p)),
                hyperlink.clone(),
            );
        });
    }

    /// A workbook holding the worked example, so a fresh window shows a real
    /// sheet rather than an empty void.
    pub fn with_demo() -> Self {
        Self {
            sheets: vec![demo_sheet()],
            ..Default::default()
        }
    }

    pub fn sheet(&self) -> &Sheet {
        &self.sheets[self.active]
    }

    pub fn sheet_mut(&mut self) -> &mut Sheet {
        let i = self.active;
        &mut self.sheets[i]
    }

    pub fn add_sheet(&mut self) -> usize {
        let mut n = self.sheets.len() + 1;
        while self.sheet_index(&format!("Sheet{n}")).is_some() {
            n += 1;
        }
        let mut sheet = Sheet::new(format!("Sheet{n}"));
        sheet.date_1904 = self.sheet().date_1904;
        let old = self.active;
        self.sheets.push(sheet);
        self.active = self.sheets.len() - 1;
        self.record(Change::Tab {
            index: self.active, stored: None, other_active: old, formulas: Vec::new(),
        });
        self.recalc_all();
        self.active
    }

    pub fn rename_sheet(&mut self, index: usize, name: &str) -> bool {
        let name = name.trim();
        let Some(sheet) = self.sheets.get(index) else { return false };
        if name == sheet.name || unique_sheet_name(name, &mut HashSet::new()) != name
            || self.sheet_index(name).is_some_and(|i| i != index)
        {
            return false;
        }
        let old = std::mem::replace(&mut self.sheets[index].name, name.to_owned());
        let formulas = self.update_references(&old, Some(name));
        self.record(Change::Rename { index, name: old, formulas });
        self.recalc_all();
        true
    }

    fn update_references(&mut self, old: &str, new: Option<&str>) -> Vec<SheetUndoSlice> {
        let names = new.map(|name| HashMap::from([(old.to_lowercase(), name.to_owned())]));
        let mut formulas = Vec::new();
        for (i, sheet) in self.sheets.iter_mut().enumerate() {
            let mut cells = Vec::new();
            for (&pos, cell) in Arc::make_mut(&mut sheet.cells) {
                let Some(ast) = &cell.ast else { continue };
                if !cell.input.contains('!') {
                    continue;
                }
                let rewritten = if let Some(names) = &names {
                    rewrite_qualifiers(&cell.input, names)
                } else {
                    let mut refers = false;
                    ast.each_sheet_ref(&mut |n| refers |= formula::eq_ignore_case(n, old));
                    if !refers {
                        continue;
                    }
                    let mut updated = (**ast).clone();
                    updated.invalidate_sheet(old);
                    format!("={}", updated.to_formula())
                };
                if rewritten != cell.input {
                    cells.push((pos, Some(cell.clone())));
                    let cache = std::mem::take(&mut cell.literal);
                    let shared = cell.shared_formula.take();
                    cell.set_input(&rewritten);
                    cell.literal = cache;
                    cell.shared_formula = shared;
                }
            }
            if !cells.is_empty() {
                formulas.push(SheetUndoSlice { sheet: i, cells });
            }
        }
        formulas
    }

    pub fn remove_sheet(&mut self, index: usize) {
        let Some(sheet) = self.sheets.get(index) else { return };
        if self.sheets.len() <= 1 || (!sheet.hidden && self.sheets.iter().filter(|s| !s.hidden).count() <= 1) {
            return;
        }
        let old = self.active;
        let removed = self.sheets.remove(index);
        self.active = if index < old { old - 1 } else { old.min(self.sheets.len() - 1) };
        if self.sheet().hidden {
            self.active = self.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
        }
        let formulas = self.update_references(&removed.name, None);
        self.record(Change::Tab { index, stored: Some(Box::new(removed)), other_active: old, formulas });
        self.recalc_all();
    }

    pub fn resize_column(&mut self, col: usize, width: f64) {
        let old = self.sheet_mut().col_widths.insert(col, width);
        if old != Some(width) {
            self.record(Change::Width { col, width: old });
        }
    }

    pub fn open_loaded_sheet(&mut self, mut sheet: Sheet) {
        let mut used = self.sheets.iter().map(|s| s.name.to_lowercase()).collect();
        sheet.name = unique_sheet_name(&sheet.name, &mut used);
        sheet.date_1904 = self.sheet().date_1904;
        if !sheet.hidden {
            self.active = self.sheets.len();
        }
        self.sheets.push(sheet);
        self.undo.clear();
        self.redo.clear();
        self.recalc_all();
    }

    fn record(&mut self, change: Change) {
        self.undo.push(UndoEntry { active_sheet: self.active, change });
        self.redo.clear();
    }

    fn transact(&mut self, positions: &[Pos], mut f: impl FnMut(&mut Sheet, Pos)) {
        let active = self.active;
        self.transact_multi(&[(active, positions.to_vec())], |sheets| {
            for &pos in positions {
                f(&mut sheets[active], pos);
            }
        });
    }

    /// Apply cell edits across sheets as one undo step. Declare every edited
    /// position in `targets`; the closure uses the sheets' raw cell setters.
    pub fn transact_multi(
        &mut self,
        targets: &[(usize, Vec<Pos>)],
        apply: impl FnOnce(&mut [Sheet]),
    ) {
        let mut positions = vec![Vec::new(); self.sheets.len()];
        for (i, cells) in targets {
            positions[*i].extend_from_slice(cells);
        }
        let mut slices = Vec::new();
        for (i, cells) in positions.iter_mut().enumerate() {
            if !cells.is_empty() {
                cells.sort_unstable();
                cells.dedup();
                slices.push(SheetUndoSlice {
                    sheet: i,
                    cells: self.sheets[i].snapshot(cells),
                });
            }
        }
        if slices.is_empty() {
            return;
        }
        apply(&mut self.sheets);
        self.recalc_workbook(positions);

        for slice in &mut slices {
            let sheet = &self.sheets[slice.sheet];
            slice.cells.retain(|(pos, old)| !cells_equal(old.as_ref(), sheet.cells.get(pos)));
        }
        slices.retain(|slice| !slice.cells.is_empty());
        if !slices.is_empty() {
            self.record(Change::Cells { slices, style_only: false });
        }
    }

    // Chunk snapshots, keeping a single history entry for the entire action.
    fn apply_cells(&mut self, positions: impl Iterator<Item = Pos>, style_only: bool,
                   mut f: impl FnMut(&mut Sheet, Pos)) {
        let mut slices = Vec::new();
        let mut seeds = vec![Vec::new(); self.sheets.len()];
        let i = self.active;
        let sheet = &mut self.sheets[i];
        let mut positions = positions.peekable();
        while positions.peek().is_some() {
            let mut cells = Vec::new();
            for pos in positions.by_ref().take(1024) {
                let old = sheet.cells.get(&pos).cloned();
                f(sheet, pos);
                if !cells_equal(old.as_ref(), sheet.cells.get(&pos)) {
                    cells.push((pos, old));
                    if !style_only {
                        seeds[i].push(pos);
                    }
                }
            }
            if !cells.is_empty() {
                slices.push(SheetUndoSlice { sheet: i, cells });
            }
        }
        if !slices.is_empty() {
            if !style_only {
                self.recalc_workbook(seeds);
            }
            self.record(Change::Cells { slices, style_only });
        }
    }

    pub fn clear_range(&mut self, range: (Pos, Pos)) {
        let (a, b) = range;
        let area = (b.0 - a.0 + 1).saturating_mul(b.1 - a.1 + 1);
        if area <= self.sheet().cells.len() {
            self.apply_cells(rectangle(range), false, Sheet::clear);
        } else {
            let positions: Vec<_> = self.sheet().cells.keys().copied().filter(|&p| contains(range, p)).collect();
            self.apply_cells(positions.into_iter(), false, Sheet::clear);
        }
    }

    pub fn format_range(&mut self, range: (Pos, Pos), f: impl Fn(&mut CellFormat) + Copy) {
        self.apply_cells(rectangle(range), true, |s, p| s.write_format(p, f));
    }

    pub fn set_input(&mut self, pos: Pos, input: &str) {
        self.transact(&[pos], |s, p| s.write(p, input));
    }

    pub fn clear_cells(&mut self, positions: &[Pos]) {
        self.transact(positions, Sheet::clear);
    }

    pub fn set_format(&mut self, positions: &[Pos], f: impl Fn(&mut CellFormat) + Copy) {
        let mut positions = positions.to_vec();
        positions.sort_unstable();
        positions.dedup();
        self.apply_cells(positions.into_iter(), true, |s, p| s.write_format(p, f));
    }

    /// Write a rectangular block of raw text with its top-left at `origin`.
    pub fn paste_block(&mut self, origin: Pos, rows: &[Vec<String>]) {
        let positions = rows.iter().enumerate().flat_map(|(r, row)| {
            (0..row.len()).map(move |c| (origin.0 + r, origin.1 + c))
        });
        self.apply_cells(positions, false, |s, p| {
            let input = &rows[p.0 - origin.0][p.1 - origin.1];
            if leading_zero(input) {
                s.set_literal_raw(p, input.clone(), Value::Text(input.clone()), s.format(p));
            } else {
                s.write(p, input);
            }
        });
    }

    pub fn paste_copy(&mut self, origin: Pos, copy: &CellCopy, values_only: bool) {
        let drow = origin.0 as isize - copy.start.0 as isize;
        let dcol = origin.1 as isize - copy.start.1 as isize;
        let positions = (0..copy.rows).flat_map(|r| {
            (0..copy.cols).map(move |c| (origin.0 + r, origin.1 + c))
        });
        self.apply_cells(positions, false, |sheet, p| {
            let offset = (p.0 - origin.0, p.1 - origin.1);
            let Some((cell, value)) = copy.data.get(&offset) else {
                sheet.write(p, "");
                if !values_only {
                    Arc::make_mut(&mut sheet.cells).remove(&p);
                }
                return;
            };
            if values_only {
                let input = match value {
                    Value::Num(n) => n.to_string(),
                    other => other.to_text(),
                };
                sheet.set_literal_raw(p, input, value.clone(), sheet.format(p));
            } else {
                sheet.write_cell(p, &cell.translated(drow, dcol));
            }
        });
    }

    /// Fill `dest` from the block `src`, translating relative references —
    /// the fill-handle rule. `src` and `dest` are inclusive rectangles.
    pub fn fill(&mut self, src: (Pos, Pos), dest: (Pos, Pos)) {
        let (s0, s1) = src;
        let rows = s1.0 - s0.0 + 1;
        let cols = s1.1 - s0.1 + 1;
        let template: HashMap<_, _> = rectangle(src).filter_map(|p| {
            self.sheet().cells.get(&p).map(|cell| (p, cell.clone()))
        }).collect();
        let positions = rectangle(dest).filter(|&p| !contains(src, p));
        self.apply_cells(positions, false, |s, (r, c)| {
            let sr = s0.0 + (r as isize - s0.0 as isize).rem_euclid(rows as isize) as usize;
            let sc = s0.1 + (c as isize - s0.1 as isize).rem_euclid(cols as isize) as usize;
            let cell = template.get(&(sr, sc)).map(|cell| {
                cell.translated(r as isize - sr as isize, c as isize - sc as isize)
            }).unwrap_or_default();
            s.write_cell((r, c), &cell);
        });
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn restore_entry(&mut self, entry: &mut UndoEntry) {
        self.active = entry.active_sheet;
        match &mut entry.change {
            Change::Cells { slices, style_only } => {
                let mut seeds = vec![Vec::new(); self.sheets.len()];
                for slice in slices {
                    self.sheets[slice.sheet].swap_cells(&mut slice.cells);
                    if !*style_only {
                        seeds[slice.sheet].extend(slice.cells.iter().map(|(pos, _)| *pos));
                    }
                }
                if !*style_only {
                    self.recalc_workbook(seeds);
                }
            }
            Change::Rename { index, name, formulas } => {
                std::mem::swap(&mut self.sheets[*index].name, name);
                for slice in formulas {
                    self.sheets[slice.sheet].swap_cells(&mut slice.cells);
                }
                self.recalc_all();
            }
            Change::Tab { index, stored, other_active, formulas } => {
                // Formula snapshots use indices in the smaller workbook.
                let insert = stored.take();
                if insert.is_none() {
                    *stored = Some(Box::new(self.sheets.remove(*index)));
                }
                for slice in formulas {
                    self.sheets[slice.sheet].swap_cells(&mut slice.cells);
                }
                if let Some(sheet) = insert {
                    self.sheets.insert(*index, *sheet);
                }
                std::mem::swap(&mut entry.active_sheet, other_active);
                self.active = entry.active_sheet;
                self.recalc_all();
            }
            Change::Width { col, width } => {
                let widths = &mut self.sheet_mut().col_widths;
                *width = match *width {
                    Some(w) => widths.insert(*col, w),
                    None => widths.remove(col),
                };
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut entry) = self.undo.pop() else {
            return false;
        };
        self.restore_entry(&mut entry);
        self.redo.push(entry);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut entry) = self.redo.pop() else {
            return false;
        };
        self.restore_entry(&mut entry);
        self.undo.push(entry);
        true
    }
}

fn cells_equal(a: Option<&Cell>, b: Option<&Cell>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.input == y.input
                && x.format == y.format
                && x.hyperlink == y.hyperlink
                && x.shared_formula == y.shared_formula
                && x.literal == y.literal
                && x.ast.is_some() == y.ast.is_some()
        }
        _ => false,
    }
}

/// Shift the relative references in a cell's raw text. Non-formula text is
/// returned unchanged.
pub fn translate_input(input: &str, drow: isize, dcol: isize) -> String {
    let Some(src) = input.strip_prefix('=') else {
        return input.to_string();
    };
    match formula::parse(src) {
        Ok(e) => format!("={}", e.translate(drow, dcol).to_formula()),
        Err(_) => input.to_string(),
    }
}

// ---------------------------------------------------------------------------
// CSV
// ---------------------------------------------------------------------------

/// Keep the worksheet origin on disk, including all leading blank rows.
pub fn to_csv(sheet: &Sheet) -> String {
    to_delimited(sheet, ',')
}

pub fn to_delimited(sheet: &Sheet, delimiter: char) -> String {
    let Some((_, end)) = sheet.used_range() else { return String::new() };
    delimited_range(sheet, (0, 0), end, delimiter, true)
}

fn delimited_range(sheet: &Sheet, start: Pos, end: Pos, delimiter: char, exact: bool) -> String {
    let mut out = String::new();
    for r in start.0..=end.0 {
        for c in start.1..=end.1 {
            if c > start.1 {
                out.push(delimiter);
            }
            let text = match sheet.values.get((r, c)) {
                Some(Value::Num(n)) if exact && sheet.format((r, c)).num == NumFormat::General => n.to_string(),
                _ => sheet.display((r, c)),
            };
            if text.contains([delimiter, '"', '\n', '\r']) {
                out.push('"');
                out.push_str(&text.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(&text);
            }
        }
        out.push('\n');
    }
    out
}

pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    parse_delimited(text, ',')
}

fn parse_delimited(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut pending = false;
    while let Some(c) = chars.next() {
        pending = true;
        if quoted {
            if c != '"' {
                field.push(c);
            } else if chars.peek() == Some(&'"') {
                field.push('"');
                chars.next();
            } else {
                quoted = false;
            }
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut field));
        } else if matches!(c, '\r' | '\n') {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
            pending = false;
        } else {
            field.push(c);
        }
    }
    if pending {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn leading_zero(field: &str) -> bool {
    field.starts_with('0') && field.len() > 1 && field.bytes().all(|b| b.is_ascii_digit())
}

/// Bundled examples intentionally contain executable formulas.
pub fn sheet_from_csv(name: &str, text: &str) -> Sheet {
    import_fields(name, text, ',', true)
}

/// External documents describe values, including literal leading equals.
pub fn from_delimited(name: &str, text: &str, delimiter: char) -> Sheet {
    import_fields(name, text, delimiter, false)
}

fn import_fields(name: &str, text: &str, delimiter: char, formulas: bool) -> Sheet {
    let mut sheet = Sheet::new(unique_sheet_name(name, &mut HashSet::new()));
    for (r, row) in parse_delimited(text, delimiter).into_iter().enumerate() {
        for (c, field) in row.into_iter().enumerate() {
            if (!formulas && field.starts_with('=')) || leading_zero(&field) {
                sheet.set_literal_raw((r, c), field.clone(), Value::Text(field), CellFormat::default());
            } else if !field.is_empty() {
                sheet.write((r, c), &field);
            }
        }
    }
    sheet.recalc_all();
    sheet
}

pub fn to_tsv(sheet: &Sheet, from: Pos, to: Pos) -> String {
    delimited_range(sheet, from, to, '\t', false)
}

pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    parse_delimited(text, '\t')
}

/// A frozen clipboard, including blank extent, type, style and formula source.
pub struct CellCopy {
    start: Pos,
    pub rows: usize,
    pub cols: usize,
    pub text: String,
    data: HashMap<Pos, (Cell, Value)>,
}

impl CellCopy {
    pub fn new(sheet: &Sheet, (start, end): (Pos, Pos)) -> Self {
        let mut data = HashMap::new();
        for r in start.0..=end.0 {
            for c in start.1..=end.1 {
                if let Some(cell) = sheet.cells.get(&(r, c)) {
                    data.insert((r - start.0, c - start.1), (cell.clone(), sheet.value((r, c))));
                }
            }
        }
        Self {
            start,
            rows: end.0 - start.0 + 1,
            cols: end.1 - start.1 + 1,
            text: to_tsv(sheet, start, end),
            data,
        }
    }
}

/// A small worked example so a fresh window is not an empty void.
pub fn demo_sheet() -> Sheet {
    let mut s = Sheet::new("Budget");
    let mut set = |cell: &str, v: &str| {
        let r = formula::parse_a1(cell).unwrap();
        s.write((r.row, r.col), v);
    };
    set("A1", "Quarterly Budget");
    set("A3", "Month");
    set("B3", "Revenue");
    set("C3", "Costs");
    set("D3", "Profit");
    set("E3", "Margin");
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"];
    let revenue = [120500, 132800, 128400, 145200, 158900, 171300];
    let costs = [88400, 91200, 91850, 91400, 94800, 98100];
    for i in 0..6 {
        let row = 4 + i;
        set(&format!("A{row}"), months[i]);
        set(&format!("B{row}"), &revenue[i].to_string());
        set(&format!("C{row}"), &costs[i].to_string());
        set(&format!("D{row}"), &format!("=B{row}-C{row}"));
        set(&format!("E{row}"), &format!("=D{row}/B{row}"));
    }
    set("A10", "TOTAL");
    set("B10", "=SUM(B4:B9)");
    set("C10", "=SUM(C4:C9)");
    set("D10", "=B10-C10");
    set("E10", "=D10/B10");
    set("A12", "Best month");
    set("B12", "=MAX(D4:D9)");
    set("A13", "Average profit");
    set("B13", "=ROUND(AVERAGE(D4:D9))");
    set("A14", "Months above 40k");
    set("B14", "=IF(B12>40000,\"yes\",\"no\")");

    for cell in [
        "A1", "A3", "B3", "C3", "D3", "E3", "A10", "B10", "C10", "D10", "E10",
    ] {
        let r = formula::parse_a1(cell).unwrap();
        s.write_format((r.row, r.col), |f| f.bold = true);
    }
    for cell in ["B4", "B5", "B6", "B7", "B8", "B9", "B10"] {
        let r = formula::parse_a1(cell).unwrap();
        s.write_format((r.row, r.col), |f| f.num = NumFormat::Thousands);
    }
    for cell in ["C4", "C5", "C6", "C7", "C8", "C9", "C10"] {
        let r = formula::parse_a1(cell).unwrap();
        s.write_format((r.row, r.col), |f| f.num = NumFormat::Thousands);
    }
    for cell in ["D4", "D5", "D6", "D7", "D8", "D9", "D10", "B12", "B13"] {
        let r = formula::parse_a1(cell).unwrap();
        s.write_format((r.row, r.col), |f| f.num = NumFormat::Thousands);
    }
    for cell in ["E4", "E5", "E6", "E7", "E8", "E9", "E10"] {
        let r = formula::parse_a1(cell).unwrap();
        s.write_format((r.row, r.col), |f| f.num = NumFormat::Percent);
    }
    for cell in ["A3", "B3", "C3", "D3", "E3"] {
        let r = formula::parse_a1(cell).unwrap();
        s.write_format((r.row, r.col), |f| f.align = HAlign::Center);
    }
    s.col_widths.insert(0, 130.0);
    s.recalc_all();
    s
}

/// `A1` for a position — re-exported for the UI's name box.
pub fn pos_name(pos: Pos) -> String {
    formula::ref_name(pos.0, pos.1)
}

/// Parse a name-box entry like `b7` into a position.
pub fn name_pos(text: &str) -> Option<Pos> {
    formula::parse_a1(text.trim()).map(|r: CellRef| (r.row, r.col))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> Pos {
        let r = formula::parse_a1(name).unwrap();
        (r.row, r.col)
    }

    fn wb_with(cells: &[(&str, &str)]) -> Workbook {
        let mut wb = Workbook::default();
        for (name, text) in cells {
            wb.set_input(at(name), text);
        }
        wb
    }

    fn shown(wb: &Workbook, name: &str) -> String {
        wb.sheet().display(at(name))
    }

    // -- recalculation -----------------------------------------------------

    #[test]
    fn large_intervals_track_sparse_edits_and_rebuild_in_order() {
        let mut wb = wb_with(&[
            ("A20001", "1"), ("B1", "=SUM(A1:A20001)"), ("C1", "=SUM(A1:A9000000)"),
        ]);
        assert_eq!(shown(&wb, "B1"), "1");
        wb.set_input(at("A20001"), "2");
        assert_eq!(shown(&wb, "B1"), "2");
        wb.set_input(at("A20001"), "=D1*2");
        wb.set_input(at("D1"), "3");
        wb.set_input(at("A9000000"), "5");
        let totals = |wb: &Workbook| (shown(wb, "B1"), shown(wb, "C1"));
        let incremental = totals(&wb);
        assert_eq!(incremental, ("6".into(), "11".into()));
        wb.recalc_all();
        assert_eq!(totals(&wb), incremental);
        let mut visits = 0;
        wb.sheet().values.visit(at("A1"), at("A9000000"), |_, _| visits += 1);
        assert_eq!(visits, 2);
        wb.set_input(at("A20001"), "=SUM(A1:A20001)");
        wb.set_input(at("D2"), "=IFERROR(B1,99)");
        assert_eq!(shown(&wb, "A20001"), "#CIRC!");
        assert_eq!(shown(&wb, "D2"), "99");
        wb.set_input(at("A20001"), "4");
        assert_eq!(shown(&wb, "D2"), "4");
        wb.set_input(at("E1"), "=IF(FALSE,E1,42)");
        assert_eq!(shown(&wb, "E1"), "#CIRC!", "static dependencies include both arms");
    }

    #[test]
    fn reciprocal_reads_are_independent_until_the_cells_form_a_cycle() {
        let mut wb = wb_with(&[("A1", "3"), ("B1", "=Sheet2!A1"), ("C1", "=IFERROR(B1,42)")]);
        wb.add_sheet();
        wb.set_input(at("A1"), "7");
        wb.set_input(at("B1"), "=Sheet1!A1");
        assert_eq!(wb.sheets[0].display(at("B1")), "7");
        assert_eq!(shown(&wb, "B1"), "3");
        wb.set_input(at("A1"), "=SUM(Sheet1!B1:B20001)");
        assert_eq!(wb.sheets[0].display(at("B1")), "#CIRC!");
        assert_eq!(shown(&wb, "A1"), "#CIRC!");
        assert_eq!(shown(&wb, "B1"), "3");
        assert_eq!(wb.sheets[0].display(at("C1")), "42");
        wb.set_input(at("A1"), "8");
        assert_eq!(wb.sheets[0].display(at("C1")), "8");
        wb.recalc_all();
        assert_eq!(wb.sheets[0].display(at("C1")), "8");
    }

    #[test]
    fn rename_preserves_spelling_anchors_and_literal_strings_through_history() {
        let mut wb = wb_with(&[("A1", "8")]);
        wb.add_sheet();
        let original = r#"='Sheet1'!$A1 + SUM(Sheet1!A$1:$A$2)"#;
        wb.set_input(at("A1"), original);
        wb.set_input(at("B1"), r#"="Sheet1!A1""#);
        assert!(!wb.rename_sheet(0, "sHeET2"));
        assert!(!wb.rename_sheet(0, "Invalid/name"));
        assert!(wb.rename_sheet(0, "Pat's data"));
        assert_eq!(wb.sheet().input(at("A1")), "='Pat''s data'!$A1 + SUM('Pat''s data'!A$1:$A$2)");
        assert_eq!(shown(&wb, "A1"), "16");
        assert_eq!(shown(&wb, "B1"), "Sheet1!A1");
        assert!(wb.undo());
        assert_eq!(wb.sheet().input(at("A1")), original);
        assert!(wb.redo());
        assert_eq!(wb.sheets[0].name, "Pat's data");
        assert_eq!(shown(&wb, "A1"), "16");
    }

    #[test]
    fn deleted_references_cannot_silently_bind_to_a_replacement_sheet() {
        let mut wb = Workbook::default();
        wb.add_sheet();
        wb.set_input(at("A1"), "9");
        wb.active = 0;
        wb.set_input(at("A1"), "=IFERROR(SUM(Sheet2!A1:A20001),42)");
        wb.remove_sheet(1);
        assert_eq!(shown(&wb, "A1"), "42");
        assert!(wb.undo());
        assert_eq!(shown(&wb, "A1"), "9");
        assert!(wb.redo());
        wb.add_sheet();
        wb.set_input(at("A1"), "11");
        assert_eq!(wb.sheets[0].display(at("A1")), "42");
    }

    #[test]
    fn tabs_and_widths_restore_identity_and_protect_last_visible_sheet() {
        let mut wb = Workbook::default();
        let hidden = wb.ensure_hidden_sheet("Private");
        wb.sheets[hidden].very_hidden = true;
        assert!(!wb.select_sheet_by_name("Private"));
        wb.remove_sheet(0);
        assert_eq!(wb.sheets.len(), 2);
        let i = wb.add_sheet();
        let id = wb.sheet().id;
        assert!(wb.undo());
        assert_eq!(wb.active, 0);
        assert!(wb.redo());
        assert_eq!(wb.sheet().id, id);
        wb.resize_column(70, 141.0);
        wb.set_input((5, 70), "keep");
        wb.remove_sheet(i);
        assert_eq!(wb.active, 0);
        assert!(wb.undo());
        assert_eq!(wb.sheet().id, id);
        assert_eq!(wb.sheet().input((5, 70)), "keep");
        assert!(wb.undo());
        assert!(wb.undo());
        assert!(!wb.sheet().col_widths.contains_key(&70));
        assert!(wb.redo());
        assert_eq!(wb.sheet().col_widths[&70], 141.0);
        assert!(wb.redo());
        assert!(wb.redo());
        assert_eq!(wb.active, 0);
    }

    #[test]
    fn snapshot_pins_values_across_dense_clear_and_undo() {
        let mut wb = Workbook::default();
        for r in 0..=20_000 {
            wb.sheet_mut().write((r, 0), "1");
        }
        wb.recalc_all();
        let snapshot = wb.snapshot();
        assert!(Arc::ptr_eq(&wb.sheet().cells, &snapshot.sheet().cells));
        let range = (at("A1"), at("A20001"));
        wb.clear_range(range);
        assert_eq!(wb.sheet().range_stats(range).count, 0);
        assert_eq!(snapshot.sheet().range_stats(range).sum, 20001.0);
        assert!(wb.undo());
        assert_eq!(wb.sheet().range_stats(range).count, 20001);
        assert_eq!(shown(&wb, "A20001"), "1");
    }

    #[test]
    fn pasting_identical_literals_keeps_cached_values_and_precise_csv() {
        let mut wb = wb_with(&[("A1", "0.12345678901234566")]);
        let copy = CellCopy::new(wb.sheet(), (at("A1"), at("A1")));
        wb.paste_copy(at("A1"), &copy, false);
        assert_eq!(to_csv(wb.sheet()), "0.12345678901234566\n");
        assert_eq!(wb.sheet().value(at("A1")), Value::Num(0.12345678901234566));
    }

    #[test]
    fn large_selection_style_and_clear_are_each_one_undo_step() {
        let mut wb = wb_with(&[("A1", "1"), ("A20001", "=A1+1"), ("B1", "=SUM(A1:A20001)")]);
        let range = (at("A1"), at("A20001"));
        let ast = wb.sheet().cells[&range.1].ast.clone().unwrap();
        wb.format_range(range, |f| f.bold = true);
        assert!(wb.sheet().format(range.1).bold);
        assert_eq!(wb.sheet().range_stats(range).sum, 3.0);
        assert!(wb.undo());
        assert!(!wb.sheet().format(range.1).bold);
        assert!(Arc::ptr_eq(wb.sheet().cells[&range.1].ast.as_ref().unwrap(), &ast));
        wb.clear_range(range);
        assert_eq!(wb.sheet().range_stats(range).count, 0);
        assert_eq!(shown(&wb, "B1"), "0");
        assert!(wb.undo());
        assert_eq!(shown(&wb, "A20001"), "2");
        assert_eq!(shown(&wb, "B1"), "3");
        assert!(wb.redo());
        assert_eq!(shown(&wb, "A20001"), "");
    }

    #[test]
    fn tsv_preserves_quotes_newlines_and_blank_rows_with_typed_internal_paste() {
        let mut wb = wb_with(&[("A1", "one\ttwo\n\"three\""), ("A2", "2"), ("B2", "=A2+$A$2+0.12345678901234566")]);
        wb.set_format(&[at("B2")], |f| f.num = NumFormat::CurrencyGbp);
        wb.sheet_mut().set_literal_raw(at("B1"), "=007".into(), Value::Text("=007".into()), Default::default());
        wb.recalc_all();
        let copy = CellCopy::new(wb.sheet(), (at("A1"), at("B3")));
        assert_eq!(parse_tsv(&copy.text), vec![vec!["one\ttwo\n\"three\"", "=007"], vec!["2", "£4.12"], vec!["", ""]]);
        assert_eq!(parse_tsv("a\n\n\n"), vec![vec!["a"], vec![""], vec![""]]);
        wb.paste_copy(at("C1"), &copy, false);
        assert_eq!(wb.sheet().input(at("D2")), "=C2+$A$2+0.12345678901234566");
        assert_eq!(wb.sheet().format(at("D2")).num, NumFormat::CurrencyGbp);
        assert_eq!(wb.sheet().value(at("D1")), Value::Text("=007".into()));
        wb.paste_copy(at("E1"), &copy, true);
        assert_eq!(wb.sheet().value(at("F2")), wb.sheet().value(at("B2")));
        assert!(!wb.sheet().input(at("F2")).starts_with('='));
        assert!(wb.undo());
        assert_eq!(shown(&wb, "F2"), "");
    }

    #[test]
    fn workbook_cross_sheet_recalc_and_multi_sheet_atomic_undo() {
        let mut wb = Workbook::default();
        wb.rename_sheet(0, "Quarterly VAT Summary");
        let bank = wb.add_sheet();
        wb.rename_sheet(bank, "Bank Transactions");
        let expenses = wb.add_sheet();
        wb.rename_sheet(expenses, "Money Out (Expenses)");
        let link = |id: &str| {
            Some(CellHyperlink {
                target: id.to_owned(),
                tooltip: Some(id.to_owned()),
            })
        };
        let p = at("A1");
        wb.set_cell_with_link(p, "2", None, link("old expense"));
        assert!(wb.select_sheet_by_name("bank transactions"));
        wb.set_cell_with_link(p, "1", None, link("old bank"));
        wb.set_input(at("B1"), "VAT");
        assert!(wb.select_sheet_by_name("Quarterly VAT Summary"));
        wb.set_input(p, r#"=SUMIFS('Bank Transactions'!A1:A2,'Bank Transactions'!B1:B2,"VAT")+'Money Out (Expenses)'!A1"#);
        wb.set_input(at("B1"), "=A1*2");
        let summary = |wb: &Workbook| wb.sheets[0].value(at("B1"));
        assert_eq!(summary(&wb), Value::Num(6.0));

        wb.transact_multi(
            &[(expenses, vec![p]), (bank, vec![p]), (bank, vec![p])],
            |sheets| {
                sheets[bank].set_cell_raw(p, "7", Default::default(), link("new bank"));
                sheets[expenses].set_cell_raw(p, "5", Default::default(), link("new expense"));
            },
        );
        assert_eq!(summary(&wb), Value::Num(24.0));
        assert!(wb.select_sheet_by_name("Money Out (Expenses)"));
        assert!(wb.undo());
        assert_eq!(wb.active, 0);
        for (i, input, target) in [(bank, "1", "old bank"), (expenses, "2", "old expense")] {
            assert_eq!(wb.sheets[i].input(p), input);
            assert_eq!(wb.sheets[i].hyperlink(p), link(target).as_ref());
        }
        assert_eq!(summary(&wb), Value::Num(6.0));
        assert!(wb.redo());
        assert_eq!(wb.active, 0);
        for (i, input, target) in [(bank, "7", "new bank"), (expenses, "5", "new expense")] {
            assert_eq!(wb.sheets[i].input(p), input);
            assert_eq!(wb.sheets[i].hyperlink(p), link(target).as_ref());
        }
        assert_eq!(summary(&wb), Value::Num(24.0));

        // A link-only edit is independently undoable.
        wb.transact_multi(&[(bank, vec![p])], |sheets| {
            sheets[bank].set_hyperlink(p, None)
        });
        assert!(wb.undo());
        assert_eq!(wb.sheets[bank].hyperlink(p), link("new bank").as_ref());
        assert!(!wb.select_sheet_by_name("missing"));
    }

    #[test]
    fn workbook_orders_diamonds_and_recovers_from_sheet_cycles() {
        let mut wb = Workbook::default();
        for name in ["Left", "Right", "Source"] {
            let i = wb.add_sheet();
            wb.rename_sheet(i, name);
        }
        let p = at("A1");
        wb.sheets[0].write(p, "=Left!A1+Right!A1");
        wb.sheets[0].write(at("B1"), "=IFERROR(Left!A1,42)");
        wb.sheets[1].write(p, "=Source!A1");
        wb.sheets[1].write(at("B1"), "=Left!A1*2");
        wb.sheets[2].write(p, "=Source!A1*3");
        wb.sheets[3].write(p, "5");
        wb.recalc_all();
        assert_eq!(wb.sheets[0].value(p), Value::Num(20.0));
        assert_eq!(wb.sheets[1].value(at("B1")), Value::Num(10.0));
        wb.set_input(p, "=Left!A1");
        assert_eq!(wb.sheets[1].value(p), Value::Err(ErrKind::Circ));
        assert_eq!(wb.sheets[3].value(p), Value::Err(ErrKind::Circ));
        assert_eq!(wb.sheets[0].value(p), Value::Err(ErrKind::Circ));
        assert_eq!(wb.sheets[0].value(at("B1")), Value::Num(42.0));
        wb.set_input(p, "6");
        assert_eq!(wb.sheets[0].value(p), Value::Num(24.0));
        assert_eq!(wb.sheets[1].value(at("B1")), Value::Num(12.0));
    }

    #[test]
    fn conditional_ranges_follow_sparse_edits_across_rows_and_columns() {
        let mut wb = Workbook::default();
        let data = wb.add_sheet();
        wb.rename_sheet(data, "Data");
        // Populate both sides of the column-block boundary out of order.
        for (addr, input) in [
            ("B66", "VAT"),
            ("D66", "12"),
            ("A64", "VAT"),
            ("C64", "7"),
            ("A65", "Private"),
            ("C65", "100"),
            ("A66", "VAT"),
            ("C66", "3"),
        ] {
            wb.sheets[data].write(at(addr), input);
        }
        wb.sheets[0].write(at("A1"), r#"=SUMIFS(Data!D70:C60,Data!B70:A60,"v?t")"#);
        wb.sheets[0].write(at("A2"), r#"=COUNTIFS(Missing!A1:A2,"*")"#);
        wb.recalc_all();
        assert_eq!(wb.sheets[0].value(at("A1")), Value::Num(22.0));
        assert_eq!(wb.sheets[0].value(at("A2")), Value::Err(ErrKind::Ref));
        wb.clear_cells(&[at("B66"), at("A65"), at("A64")]);
        assert_eq!(wb.sheets[0].value(at("A1")), Value::Num(3.0));
        assert!(wb.undo());
        assert_eq!(wb.sheets[0].value(at("A1")), Value::Num(22.0));
    }

    #[test]
    fn editing_an_input_updates_dependents() {
        let mut wb = wb_with(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "=SUM(A1:A3)")]);
        assert_eq!(shown(&wb, "B1"), "6");
        wb.set_input(at("A2"), "10");
        assert_eq!(shown(&wb, "B1"), "14", "the sum must follow its range");
        wb.set_input(at("A2"), "");
        assert_eq!(shown(&wb, "B1"), "4", "clearing a cell recalculates too");
    }

    #[test]
    fn chains_recalculate_in_order() {
        let mut wb = wb_with(&[
            ("A1", "1"),
            ("B1", "=A1*2"),
            ("C1", "=B1*2"),
            ("D1", "=C1*2"),
        ]);
        assert_eq!(shown(&wb, "D1"), "8");
        wb.set_input(at("A1"), "3");
        assert_eq!(shown(&wb, "B1"), "6");
        assert_eq!(shown(&wb, "C1"), "12");
        assert_eq!(shown(&wb, "D1"), "24");
    }

    #[test]
    fn diamond_dependency_computes_once_and_correctly() {
        let mut wb = wb_with(&[
            ("A1", "2"),
            ("B1", "=A1+1"),
            ("C1", "=A1*3"),
            ("D1", "=B1+C1"),
        ]);
        assert_eq!(shown(&wb, "D1"), "9");
        wb.set_input(at("A1"), "5");
        assert_eq!(shown(&wb, "D1"), "21");
    }

    #[test]
    fn a_formula_becoming_a_literal_drops_its_edges() {
        let mut wb = wb_with(&[("A1", "1"), ("B1", "=A1+1")]);
        assert_eq!(shown(&wb, "B1"), "2");
        wb.set_input(at("B1"), "99");
        wb.set_input(at("A1"), "50");
        assert_eq!(shown(&wb, "B1"), "99", "B1 no longer follows A1");
    }

    #[test]
    fn cycles_report_circ_and_recover() {
        let mut wb = wb_with(&[("A1", "=B1"), ("B1", "=A1")]);
        assert_eq!(shown(&wb, "A1"), "#CIRC!");
        assert_eq!(shown(&wb, "B1"), "#CIRC!");
        // breaking the cycle heals both cells
        wb.set_input(at("B1"), "7");
        assert_eq!(shown(&wb, "A1"), "7");
        assert_eq!(shown(&wb, "B1"), "7");
    }

    #[test]
    fn self_reference_is_a_cycle() {
        let wb = wb_with(&[("A1", "=A1+1")]);
        assert_eq!(shown(&wb, "A1"), "#CIRC!");
    }

    #[test]
    fn a_cell_downstream_of_a_cycle_is_also_circ() {
        let wb = wb_with(&[("A1", "=B1"), ("B1", "=A1"), ("C1", "=A1+1")]);
        assert_eq!(shown(&wb, "C1"), "#CIRC!");
    }

    #[test]
    fn long_cycle_is_detected() {
        let wb = wb_with(&[("A1", "=A2"), ("A2", "=A3"), ("A3", "=A1")]);
        assert_eq!(shown(&wb, "A1"), "#CIRC!");
        assert_eq!(shown(&wb, "A3"), "#CIRC!");
    }

    // -- literals and display ---------------------------------------------

    #[test]
    fn typed_text_is_coerced() {
        let wb = wb_with(&[
            ("A1", "42"),
            ("A2", "-3.5"),
            ("A3", "hello"),
            ("A4", "TRUE"),
            ("A5", "50%"),
            ("A6", "1e3"),
        ]);
        assert_eq!(wb.sheet().value(at("A1")), Value::Num(42.0));
        assert_eq!(wb.sheet().value(at("A2")), Value::Num(-3.5));
        assert_eq!(wb.sheet().value(at("A3")), Value::Text("hello".into()));
        assert_eq!(wb.sheet().value(at("A4")), Value::Bool(true));
        assert_eq!(wb.sheet().value(at("A5")), Value::Num(0.5));
        assert_eq!(wb.sheet().value(at("A6")), Value::Num(1000.0));
    }

    #[test]
    fn the_formula_bar_shows_raw_text() {
        let wb = wb_with(&[("A1", "2"), ("B1", "=A1*3")]);
        assert_eq!(wb.sheet().input(at("B1")), "=A1*3");
        assert_eq!(shown(&wb, "B1"), "6", "but the grid shows the value");
    }

    #[test]
    fn broken_formulas_stay_editable() {
        let wb = wb_with(&[("A1", "=1+")]);
        assert_eq!(shown(&wb, "A1"), "#ERROR!");
        assert_eq!(wb.sheet().input(at("A1")), "=1+");
    }

    #[test]
    fn number_formats() {
        let mut wb = wb_with(&[("A1", "1234.5"), ("A2", "0.256"), ("A3", "text")]);
        assert_eq!(shown(&wb, "A1"), "1234.5");
        wb.set_format(&[at("A1")], |f| f.num = NumFormat::Fixed2);
        assert_eq!(shown(&wb, "A1"), "1234.50");
        wb.set_format(&[at("A1")], |f| f.num = NumFormat::Thousands);
        assert_eq!(shown(&wb, "A1"), "1,234.50");
        wb.set_format(&[at("A2")], |f| f.num = NumFormat::Percent);
        assert_eq!(shown(&wb, "A2"), "25.6%");
        // a format never mangles text
        wb.set_format(&[at("A3")], |f| f.num = NumFormat::Fixed2);
        assert_eq!(shown(&wb, "A3"), "text");
    }

    #[test]
    fn thousands_grouping_edges() {
        assert_eq!(group_thousands("1"), "1");
        assert_eq!(group_thousands("100"), "100");
        assert_eq!(group_thousands("1000"), "1,000");
        assert_eq!(group_thousands("1234567"), "1,234,567");
        assert_eq!(group_thousands("-1234567"), "-1,234,567");
    }

    #[test]
    fn formats_survive_clearing_content() {
        let mut wb = wb_with(&[("A1", "5")]);
        wb.set_format(&[at("A1")], |f| f.bold = true);
        wb.clear_cells(&[at("A1")]);
        assert_eq!(shown(&wb, "A1"), "");
        assert!(wb.sheet().format(at("A1")).bold, "formatting is not content");
    }

    // -- undo / redo -------------------------------------------------------

    #[test]
    fn undo_and_redo_a_cell_edit() {
        let mut wb = wb_with(&[("A1", "1")]);
        wb.set_input(at("A1"), "2");
        assert_eq!(shown(&wb, "A1"), "2");
        assert!(wb.undo());
        assert_eq!(shown(&wb, "A1"), "1");
        assert!(wb.redo());
        assert_eq!(shown(&wb, "A1"), "2");
    }

    #[test]
    fn undo_recalculates_dependents() {
        let mut wb = wb_with(&[("A1", "1"), ("B1", "=A1*10")]);
        wb.set_input(at("A1"), "5");
        assert_eq!(shown(&wb, "B1"), "50");
        wb.undo();
        assert_eq!(shown(&wb, "B1"), "10", "undo must recalculate, not just restore");
    }

    #[test]
    fn undo_restores_a_deleted_cell() {
        let mut wb = wb_with(&[("A1", "hello")]);
        wb.clear_cells(&[at("A1")]);
        assert_eq!(shown(&wb, "A1"), "");
        wb.undo();
        assert_eq!(shown(&wb, "A1"), "hello");
    }

    #[test]
    fn undo_stack_unwinds_in_order() {
        let mut wb = Workbook::default();
        for v in ["1", "2", "3"] {
            wb.set_input(at("A1"), v);
        }
        assert_eq!(shown(&wb, "A1"), "3");
        wb.undo();
        assert_eq!(shown(&wb, "A1"), "2");
        wb.undo();
        assert_eq!(shown(&wb, "A1"), "1");
        wb.undo();
        assert_eq!(shown(&wb, "A1"), "", "the first write is undoable too");
        assert!(!wb.undo(), "nothing left to undo");
    }

    #[test]
    fn a_new_edit_clears_the_redo_stack() {
        let mut wb = wb_with(&[("A1", "1")]);
        wb.set_input(at("A1"), "2");
        wb.undo();
        assert!(wb.can_redo());
        wb.set_input(at("A1"), "9");
        assert!(!wb.can_redo());
    }

    #[test]
    fn opening_a_loaded_sheet_activates_it_and_clears_history() {
        let mut wb = Workbook::default();
        wb.set_input(at("A1"), "1");
        wb.set_input(at("A1"), "2");
        assert!(wb.undo());
        assert!(wb.can_undo());
        assert!(wb.can_redo());

        wb.open_loaded_sheet(Sheet::new("Loaded"));

        assert_eq!(wb.active, 1);
        assert_eq!(wb.sheet().name, "Loaded");
        assert!(!wb.can_undo());
        assert!(!wb.can_redo());
    }

    #[test]
    fn a_no_op_edit_is_not_recorded() {
        let mut wb = wb_with(&[("A1", "1")]);
        assert!(wb.can_undo());
        while wb.undo() {}
        wb.set_input(at("A1"), "");
        assert!(!wb.can_undo(), "writing empty over empty changes nothing");
    }

    #[test]
    fn undo_covers_formatting() {
        let mut wb = wb_with(&[("A1", "1")]);
        wb.set_format(&[at("A1")], |f| f.bold = true);
        assert!(wb.sheet().format(at("A1")).bold);
        wb.undo();
        assert!(!wb.sheet().format(at("A1")).bold);
    }

    // -- fill --------------------------------------------------------------

    #[test]
    fn fill_down_translates_relative_refs() {
        let mut wb = wb_with(&[
            ("A1", "1"),
            ("A2", "2"),
            ("A3", "3"),
            ("B1", "=A1*10"),
        ]);
        wb.fill((at("B1"), at("B1")), (at("B1"), at("B3")));
        assert_eq!(wb.sheet().input(at("B2")), "=A2*10");
        assert_eq!(wb.sheet().input(at("B3")), "=A3*10");
        assert_eq!(shown(&wb, "B2"), "20");
        assert_eq!(shown(&wb, "B3"), "30");
    }

    #[test]
    fn fill_right_translates_columns() {
        let mut wb = wb_with(&[("A1", "2"), ("B1", "3"), ("A2", "=A1*2")]);
        wb.fill((at("A2"), at("A2")), (at("A2"), at("B2")));
        assert_eq!(wb.sheet().input(at("B2")), "=B1*2");
        assert_eq!(shown(&wb, "B2"), "6");
    }

    #[test]
    fn fill_keeps_absolute_refs_pinned() {
        let mut wb = wb_with(&[("A1", "10"), ("C1", "=$A$1*2")]);
        wb.fill((at("C1"), at("C1")), (at("C1"), at("C3")));
        assert_eq!(wb.sheet().input(at("C3")), "=$A$1*2");
        assert_eq!(shown(&wb, "C3"), "20");
    }

    #[test]
    fn fill_copies_literals_and_formats() {
        let mut wb = wb_with(&[("A1", "hi")]);
        wb.set_format(&[at("A1")], |f| f.bold = true);
        wb.fill((at("A1"), at("A1")), (at("A1"), at("A3")));
        assert_eq!(shown(&wb, "A3"), "hi");
        assert!(wb.sheet().format(at("A3")).bold);
    }

    #[test]
    fn fill_repeats_a_multi_cell_source() {
        let mut wb = wb_with(&[("A1", "x"), ("A2", "y")]);
        wb.fill((at("A1"), at("A2")), (at("A1"), at("A6")));
        assert_eq!(shown(&wb, "A3"), "x");
        assert_eq!(shown(&wb, "A4"), "y");
        assert_eq!(shown(&wb, "A5"), "x");
    }

    #[test]
    fn fill_off_the_sheet_yields_ref_errors() {
        let mut wb = wb_with(&[("B2", "=A2")]);
        // filling left past column A must produce #REF!
        wb.fill((at("B2"), at("B2")), (at("A2"), at("B2")));
        assert_eq!(shown(&wb, "A2"), "#REF!");
    }

    #[test]
    fn fill_is_undoable_in_one_step() {
        let mut wb = wb_with(&[("A1", "1"), ("B1", "=A1*10")]);
        wb.fill((at("B1"), at("B1")), (at("B1"), at("B5")));
        assert_eq!(shown(&wb, "B5"), "0");
        wb.undo();
        assert_eq!(wb.sheet().input(at("B5")), "", "one fill, one undo");
    }

    // -- paste -------------------------------------------------------------

    #[test]
    fn paste_block_writes_a_rectangle() {
        let mut wb = Workbook::default();
        let rows = parse_tsv("1\t2\n3\t4\n");
        wb.paste_block(at("B2"), &rows);
        assert_eq!(shown(&wb, "B2"), "1");
        assert_eq!(shown(&wb, "C2"), "2");
        assert_eq!(shown(&wb, "B3"), "3");
        assert_eq!(shown(&wb, "C3"), "4");
    }

    #[test]
    fn paste_is_one_undo_step() {
        let mut wb = Workbook::default();
        wb.paste_block(at("A1"), &parse_tsv("1\t2\n3\t4"));
        wb.undo();
        assert_eq!(shown(&wb, "A1"), "");
        assert_eq!(shown(&wb, "B2"), "");
    }

    #[test]
    fn pasted_formulas_are_live() {
        let mut wb = wb_with(&[("A1", "5")]);
        wb.paste_block(at("B1"), &parse_tsv("=A1*2"));
        assert_eq!(shown(&wb, "B1"), "10");
    }

    #[test]
    fn tsv_round_trip() {
        let wb = wb_with(&[("A1", "1"), ("B1", "2"), ("A2", "3"), ("B2", "4")]);
        let tsv = to_tsv(wb.sheet(), at("A1"), at("B2"));
        assert_eq!(tsv, "1\t2\n3\t4\n");
        assert_eq!(parse_tsv(&tsv), vec![vec!["1", "2"], vec!["3", "4"]]);
    }

    // -- CSV ---------------------------------------------------------------

    #[test]
    fn csv_export_writes_values_not_formulas() {
        let wb = wb_with(&[("A1", "1"), ("B1", "2"), ("C1", "=A1+B1")]);
        assert_eq!(to_csv(wb.sheet()), "1,2,3\n");
    }

    #[test]
    fn csv_quotes_when_it_has_to() {
        let wb = wb_with(&[("A1", "a,b"), ("B1", "say \"hi\""), ("C1", "plain")]);
        assert_eq!(to_csv(wb.sheet()), "\"a,b\",\"say \"\"hi\"\"\",plain\n");
    }

    #[test]
    fn csv_import_round_trips() {
        let text = "name,qty\napple,3\npear,4\n";
        let sheet = sheet_from_csv("S", text);
        assert_eq!(sheet.display(at("A1")), "name");
        assert_eq!(sheet.display(at("B3")), "4");
        assert_eq!(to_csv(&sheet), text);
    }

    #[test]
    fn csv_import_keeps_formulas_live() {
        let sheet = sheet_from_csv("S", "1,2,=A1+B1\n");
        assert_eq!(sheet.display(at("C1")), "3");
    }

    #[test]
    fn csv_parsing_handles_quotes_and_blanks() {
        assert_eq!(
            parse_csv("a,\"b,c\",\n"),
            vec![vec!["a".to_string(), "b,c".to_string(), String::new()]]
        );
        assert_eq!(parse_csv(""), Vec::<Vec<String>>::new());
        assert_eq!(
            parse_csv("x\r\ny\r\n"),
            vec![vec!["x".to_string()], vec!["y".to_string()]]
        );
    }

    #[test]
    fn used_range_is_the_bounding_box() {
        let wb = wb_with(&[("B2", "x"), ("D5", "y")]);
        assert_eq!(wb.sheet().used_range(), Some(((1, 1), (4, 3))));
        assert_eq!(Sheet::new("empty").used_range(), None);
    }

    // -- statistics --------------------------------------------------------

    #[test]
    fn selection_stats_for_the_status_bar() {
        let wb = wb_with(&[("A1", "1"), ("A2", "2"), ("A3", "text"), ("A4", "3")]);
        let s = wb
            .sheet()
            .stats([at("A1"), at("A2"), at("A3"), at("A4"), at("A5")].into_iter());
        assert_eq!(s.sum, 6.0);
        assert_eq!(s.numeric, 3);
        assert_eq!(s.count, 4, "text counts as filled, blanks do not");
        assert_eq!(s.average(), Some(2.0));
        assert_eq!(s.min, Some(1.0));
        assert_eq!(s.max, Some(3.0));
    }

    // -- sheets ------------------------------------------------------------

    #[test]
    fn sheets_are_independent() {
        let mut wb = Workbook::default();
        wb.set_input(at("A1"), "first");
        wb.add_sheet();
        assert_eq!(wb.sheets.len(), 2);
        assert_eq!(shown(&wb, "A1"), "", "the new sheet starts blank");
        wb.set_input(at("A1"), "second");
        wb.active = 0;
        assert_eq!(shown(&wb, "A1"), "first");
    }

    #[test]
    fn sheets_can_be_renamed_and_removed() {
        let mut wb = Workbook::default();
        wb.add_sheet();
        wb.rename_sheet(1, "Data");
        assert_eq!(wb.sheets[1].name, "Data");
        wb.rename_sheet(1, "   ");
        assert_eq!(wb.sheets[1].name, "Data", "a blank name is refused");
        wb.remove_sheet(1);
        assert_eq!(wb.sheets.len(), 1);
        wb.remove_sheet(0);
        assert_eq!(wb.sheets.len(), 1, "the last sheet cannot be removed");
    }

    #[test]
    fn name_box_round_trip() {
        assert_eq!(pos_name((3, 1)), "B4");
        assert_eq!(name_pos("b4"), Some((3, 1)));
        assert_eq!(name_pos(" C10 "), Some((9, 2)));
        assert_eq!(name_pos("nonsense"), None);
    }

}
