//! The user's parts: [`FabPartsPanel`] lists every placed part of the plate
//! (never the printer's own geometry) with its filament colour, size and a
//! warning when it cannot print; [`FabPartPanel`] edits the selected part:
//! position, turn, scale, its parameters, print colour, and the plate tools
//! (drop to the plate, frame it).
//!
//! Parts and annotations edit through [`PartAction`]s and [`MeasureAction`]s;
//! the app makes each edit one undoable model transaction.

use crate::ui::code::TreeFold;
use crate::api::*;
use crate::ui::keymap::{self, ShortcutId as Key};
use crate::model::state::{part_axes, pose_stretch_about, pose_turn_shift, Pose};
use crate::print::colour_map::{ColorLinkRows, FabColorLink, PartPick};
use crate::print::trays::DrawFabChip;
use crate::tools::transform::{mm_to_world, pivot_in, shown_part, sketch_scaled, sketch_shifted, sketch_solid, sketch_turned};
use crate::ui::popover::{menu_picked, open_menu, MenuItem, MenuPlace};
use std::collections::{HashMap, HashSet};
use makepad_widgets_core::*;
use makepad_widgets_core::event::ScrollPhase;
use makepad_widgets_core::scroll_bar::{ScrollAxis, ScrollBar, ScrollBarAction};

const PART_MENU: LiveId = id!(fab_parts_context);
const SWATCH_TRAY_MENU: LiveId = id!(fab_parts_swatch_tray);
const ORIGIN_FIELD_MAX: f64 = 400.0;
/// How far a row of the parts tree sits in per level.
const TREE_STEP: f64 = 12.0;
/// Duration (s) of the smooth vertical scroll when Frame Selected (`.`) reveals a row.
const REVEAL_SCROLL_SECS: f64 = 0.18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Part,
    /// An object whose bodies print as one: its bodies are the part rows under it.
    Object,
    Script,
    AnnotationGroup,
    Measurement(usize),
}

/// One row of the expanded parts tree. Parts keep their model identity;
/// measurements use the document indices accepted by `MeasureAction`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: u64,
    pub parent: Option<u64>,
    pub kind: RowKind,
    pub name: String,
    /// Annotation value and kind; part details are derived from the live plate.
    pub detail: String,
    pub parts: Vec<usize>,
    /// The base instance's first part for a script node, or the child itself.
    /// Unused by annotation rows.
    pub rename: usize,
    /// Zero for a part row; the number of linked placements for a script node.
    pub instances: usize,
    pub pos_in_set: u32,
    pub set_size: u32,
}

/// Annotation groups share the tree's layout, collapse state and row template.
/// Titles identify groups; callers supply the child identities and contents.
pub struct AnnotationGroup {
    pub title: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Copy)]
enum RowCommand {
    Select,
    Delete,
}

impl Row {
    fn is_branch(&self) -> bool {
        matches!(self.kind, RowKind::Object | RowKind::Script | RowKind::AnnotationGroup)
    }

    fn is_part(&self) -> bool {
        matches!(self.kind, RowKind::Part | RowKind::Object | RowKind::Script)
    }

    fn excluded(&self, plate: &PlateInfo) -> bool {
        self.is_part() && !self.parts.iter().any(|i| plate.parts.get(*i).is_some_and(|p| p.printed || p.insert || p.is_board()))
    }

    /// A row of boards only: shown for reference, never printed; its eye shows or hides them.
    fn is_board(&self, plate: &PlateInfo) -> bool {
        self.is_part() && !self.parts.is_empty() && self.parts.iter().all(|i| plate.parts.get(*i).is_some_and(|p| p.is_board()))
    }

    fn eye_state(&self, plate: &PlateInfo) -> Option<bool> {
        if !self.is_part() { return None; }
        if self.is_board(plate) {
            return Some(self.parts.iter().filter_map(|i| plate.parts.get(*i)).any(|p| !p.hidden));
        }
        let mut parts = self.parts.iter().filter_map(|i| plate.parts.get(*i)).filter(|p| !p.insert && !p.is_board());
        let first = parts.next()?;
        Some(first.printed || parts.any(|p| p.printed))
    }

    /// The eye edits the placements that print (not inserts, not boards); a mixed script row
    /// switches those all off. A board row's shows or hides its boards (they never print).
    fn eye_action(&self, plate: &PlateInfo) -> Option<PartAction> {
        let on = self.eye_state(plate)?;
        let board = self.is_board(plate);
        let objects = self.parts.iter().filter_map(|i| plate.parts.get(*i)).filter(|p| !p.insert && p.is_board() == board).map(|p| p.object.clone()).collect();
        Some(if board { PartAction::SetHidden { objects, hidden: on } } else { PartAction::SetPrint { objects, print: !on } })
    }

    fn detail_text(&self, plate: &PlateInfo) -> String {
        let p = &plate.parts[self.rename];
        if self.kind == RowKind::Part && p.insert {
            // O(parts) host lookup per insert row when drawing refreshes the cached details;
            // the list already scans its parts per draw.
            let host = plate.parts.iter().find(|host| host.object == p.insert_into);
            let host = host.map_or(p.insert_into.as_str(), |host| host.name.as_str());
            // Printed into its host, the print pausing to place it; melted into it after the
            // print (a heat-set insert); else it only rides there.
            return if p.embed {
                format!("Printed into {host}")
            } else if !p.melt.is_empty() {
                format!("{} insert, melted into {host} after the print", p.melt)
            } else {
                format!("Rides in {host}")
            };
        }
        if self.kind == RowKind::Object { bodies_text(&plate.parts, &self.parts) }
        else if self.instances > 0 { format!("{} linked instances · {} parts", self.instances, self.parts.len()) }
        else if p.is_board() { format!("Board, not printed · {}", size_text(p)) }
        else { size_text(p) }
    }

    fn measurement_action(&self, command: RowCommand) -> Option<MeasureAction> {
        let RowKind::Measurement(index) = self.kind else { return None };
        Some(match command {
            RowCommand::Select => MeasureAction::Select(index),
            RowCommand::Delete => MeasureAction::Delete(index),
        })
    }

    fn annotation_selected(&self, state: &AppState) -> bool {
        matches!(self.kind, RowKind::Measurement(index) if state.selected_measure == Some(index))
    }

    fn rename_label(&self) -> &'static str {
        match self.kind {
            RowKind::Measurement(_) => "Rename measurement",
            RowKind::Object => "Rename object",
            _ => "Rename part",
        }
    }
}

/// The row `key` names in `tree`.
fn row_of(tree: &[Row], key: u64) -> Option<&Row> {
    tree.iter().find(|r| r.key == key)
}

/// How many rows `row` stands under: 0 at the root.
fn depth(tree: &[Row], row: &Row) -> u32 {
    std::iter::successors(row.parent, |&k| row_of(tree, k).and_then(|r| r.parent)).count() as u32
}

/// Whether a row `row` stands under is folded: it is not shown.
fn folded(tree: &[Row], collapsed: &HashSet<u64>, row: &Row) -> bool {
    std::iter::successors(row.parent, |&k| row_of(tree, k).and_then(|r| r.parent)).any(|k| collapsed.contains(&k))
}

/// The rows a typed filter leaves, kept until the rows ([`RowFilter::forget`]) or the filter change.
#[derive(Default)]
struct RowFilter {
    /// The rows' names in lower case, made when a filter first reads them.
    names: Vec<String>,
    text: String,
    shown: Vec<usize>,
}

impl RowFilter {
    fn forget(&mut self) {
        self.names.clear();
        self.text.clear();
    }

    /// The indices into `tree` that `filter` (not blank) leaves. A row that matches keeps its groups
    /// above it and its rows under it: O(rows · depth) when something changed, else O(filter).
    fn rows(&mut self, tree: &[Row], filter: &str) -> &[usize] {
        if self.text != filter {
            if self.names.is_empty() {
                self.names.extend(tree.iter().map(|r| r.name.to_lowercase()));
            }
            let words: Vec<String> = filter.split_whitespace().map(|w| w.to_lowercase()).collect();
            let hits: Vec<bool> = self.names.iter().map(|name| words.iter().all(|w| name.contains(w.as_str()))).collect();
            let up = |i: usize| tree[i].parent.and_then(|k| tree.iter().position(|r| r.key == k));
            let above = |i: usize| std::iter::successors(up(i), |&i| up(i));
            let mut keep = hits.clone();
            for i in (0..tree.len()).filter(|&i| hits[i]) {
                for group in above(i) { keep[group] = true; }
            }
            self.shown.clear();
            self.shown.extend((0..tree.len()).filter(|&i| keep[i] || above(i).any(|group| hits[group])));
            self.text.clear();
            self.text.push_str(filter);
        }
        &self.shown
    }
}

/// A linked placement's row: its script's, or one right under it.
fn linked(tree: &[Row], row: &Row) -> bool {
    row.kind == RowKind::Script || row.parent.and_then(|k| row_of(tree, k)).is_some_and(|p| p.kind == RowKind::Script)
}

fn measurement_name(measurement: &Measurement) -> &str {
    measurement.name.as_deref().filter(|name| !name.trim().is_empty()).unwrap_or(&measurement.label)
}

fn measurement_group(measurements: &[Measurement]) -> AnnotationGroup {
    AnnotationGroup {
        title: "Measurements".into(),
        rows: measurements.iter().enumerate().map(|(index, measurement)| Row {
            key: LiveId::from_str(&format!("measurement:{index}")).0,
            parent: None,
            kind: RowKind::Measurement(index),
            name: measurement_name(measurement).into(),
            detail: format!("{} · {}", crate::tools::measure::kind_label(measurement.kind), measurement.label),
            parts: Vec::new(),
            rename: 0,
            instances: 0,
            pos_in_set: 0,
            set_size: 0,
        }).collect(),
    }
}

/// Scripts and their children retain first appearance order. Multiple objects from
/// one placement stay flat; only distinct linked placements introduce a script node.
/// Nonempty annotation groups follow all parts, in the supplied order.
pub fn tree_rows(plate: &PlateInfo, annotations: &[AnnotationGroup]) -> Vec<Row> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut scripts = HashMap::new();
    // in their declared order: the plate lists its printed parts first, so a part switched off
    // would otherwise drop to the end (ties, a placed object's several bodies, as listed)
    let mut order: Vec<usize> = (0..plate.parts.len()).collect();
    order.sort_by_key(|&i| (plate.parts[i].order, i));
    for (i, p) in order.into_iter().map(|i| (i, &plate.parts[i])) {
        let script = if p.script.is_empty() { p.object.split('/').next().unwrap_or(&p.object) } else { &p.script };
        let group = *scripts.entry(script).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(i);
    }
    let mut rows = Vec::new();
    for parts in groups {
        let first = &plate.parts[parts[0]];
        let instances = parts.iter().map(|i| plate.parts[*i].link).collect::<HashSet<_>>().len();
        let parent = if instances > 1 {
            let key = LiveId::from_str(&format!("script:{}", first.script)).0;
            let file = first.file.rsplit(['/', '\\']).next().unwrap_or_default();
            let stem = file.strip_suffix(".cad.splash").unwrap_or_else(|| file.rsplit_once('.').map_or(file, |(stem, _)| stem));
            let rename = parts.iter().copied().find(|i| plate.parts[*i].link == 0).unwrap_or(parts[0]);
            rows.push(Row { key, parent: None, kind: RowKind::Script, name: if stem.is_empty() { first.name.clone() } else { stem.into() }, detail: String::new(), parts: parts.clone(), rename, instances, pos_in_set: 0, set_size: 0 });
            Some(key)
        } else { None };
        // An object whose bodies print as one stands where its first body is, its bodies under it.
        let mut items: Vec<(Option<&(String, String)>, Vec<usize>)> = Vec::new();
        for i in parts {
            match plate.parts[i].body_of.as_ref() {
                Some(of) => match items.iter_mut().find(|(o, _)| o.is_some_and(|o| o.0 == of.0)) {
                    Some(item) => item.1.push(i),
                    None => items.push((Some(of), vec![i])),
                },
                None => items.push((None, vec![i])),
            }
        }
        let part_row = |i: usize, parent: Option<u64>, pos: usize, count: u32| {
            let p = &plate.parts[i];
            Row { key: LiveId::from_str(&format!("part:{}", p.object)).0, parent, kind: RowKind::Part, name: p.name.clone(), detail: String::new(), parts: vec![i], rename: i, instances: 0, pos_in_set: pos as u32 + 1, set_size: count }
        };
        let count = items.len() as u32;
        for (pos, (of, bodies)) in items.into_iter().enumerate() {
            match of {
                Some((id, name)) => {
                    let key = LiveId::from_str(&format!("object:{id}")).0;
                    rows.push(Row { key, parent, kind: RowKind::Object, name: name.clone(), detail: String::new(), parts: bodies.clone(), rename: bodies[0], instances: 0, pos_in_set: pos as u32 + 1, set_size: count });
                    let n = bodies.len() as u32;
                    rows.extend(bodies.into_iter().enumerate().map(|(k, i)| part_row(i, Some(key), k, n)));
                }
                None => rows.push(part_row(bodies[0], parent, pos, count)),
            }
        }
    }
    for group in annotations.iter().filter(|group| !group.rows.is_empty()) {
        let key = LiveId::from_str(&format!("annotation:{}", group.title)).0;
        let count = group.rows.len() as u32;
        rows.push(Row { key, parent: None, kind: RowKind::AnnotationGroup, name: group.title.clone(), detail: format!("{count} item{}", if count == 1 { "" } else { "s" }), parts: Vec::new(), rename: 0, instances: 0, pos_in_set: 0, set_size: 0 });
        for (pos, child) in group.rows.iter().enumerate() {
            let mut child = child.clone();
            child.parent = Some(key);
            child.pos_in_set = pos as u32 + 1;
            child.set_size = count;
            rows.push(child);
        }
    }
    let roots = rows.iter().filter(|r| r.parent.is_none()).count() as u32;
    let mut pos = 0;
    for row in &mut rows {
        if row.parent.is_none() {
            pos += 1;
            row.pos_in_set = pos;
            row.set_size = roots;
        }
    }
    rows
}

pub(crate) fn duplicate_menu(has: bool) -> Vec<MenuItem> {
    vec![
        MenuItem::new(id!(part_duplicate_linked), "Duplicate (linked)").key(&keymap::shortcut(Key::DuplicateLinked)).enabled_if(has),
        MenuItem::new(id!(part_duplicate_copy), "Duplicate as copy").key(&keymap::shortcut(Key::DuplicateCopy)).enabled_if(has),
    ]
}

/// The "Material" flyout: the printer's trays by nozzle; a pick prints the whole part from
/// that tray (in the print colour mapped there, or a new one).
pub(crate) fn material_menu(state: &AppState, objects: &[String]) -> MenuItem {
    let m = &state.print.colors;
    let current = {
        let mut pos = objects.iter().filter_map(|o| state.plate.parts.iter().find(|p| p.object == *o)).map(|p| m.row(&p.print_color).and_then(|r| r.pos));
        let first = pos.next().flatten();
        if pos.all(|p| p == first) { first } else { None }
    };
    let has = !objects.is_empty() && !state.slice_blocks_edits() && !state.ui.in_mode(PlateMode::Mechanics);
    MenuItem::new(id!(part_material), "Material").flyout(crate::print::colours::tray_menu(m, current)).enabled_if(has)
}

pub(crate) fn part_menu(state: &AppState, objects: &[String], has: bool) -> Vec<MenuItem> {
    let in_mechanics = state.ui.in_mode(PlateMode::Mechanics);
    let has_any = has || !crate::tools::sketch::selected(state).is_empty();
    let can_edit = !state.slice_blocks_edits() && !in_mechanics;
    let mut items = vec![material_menu(state, objects), MenuItem::sep()];
    // Inserts only: printed into their part, the print pausing to place them, or riding in it.
    // A heat-set insert melts in after the print: it has no such choice.
    let inserts: Vec<&PlatePart> = objects.iter().filter_map(|o| state.plate.parts.iter().find(|p| p.object == *o)).collect();
    if !inserts.is_empty() && inserts.iter().all(|p| p.insert && p.melt.is_empty()) {
        let on = inserts.iter().all(|p| p.embed);
        items.push(MenuItem::new(id!(part_embed), "Print into its part (pause to place)").checked(on).enabled_if(has && !state.slice_blocks_edits()));
        items.push(MenuItem::sep());
    }
    items.extend([
        MenuItem::new(id!(part_cut), "Cut").key(&keymap::shortcut(Key::Cut)).enabled_if(has_any && can_edit),
        MenuItem::new(id!(part_copy), "Copy").key(&keymap::shortcut(Key::Copy)).enabled_if(has_any && !in_mechanics),
        MenuItem::new(id!(part_paste), "Paste").key(&keymap::shortcut(Key::Paste)).enabled_if(state.ui.has_clipboard && can_edit),
        MenuItem::sep(),
    ]);
    items.extend(duplicate_menu(has));
    let has_linked = !selected_linked_objects(state).is_empty()
        || objects.iter().any(|o| state.plate.parts.iter().find(|p| p.object == *o).is_some_and(|p| is_linked_instance(state, p)));
    if has_linked {
        items.push(MenuItem::new(id!(part_make_real), "Make real").enabled_if(has && can_edit));
    }
    items.extend([
        MenuItem::new(id!(part_delete), "Delete").key(&keymap::shortcut(Key::Delete)).enabled_if(has),
        MenuItem::new(id!(part_delete_script), "Delete script (all linked instances)").enabled_if(has),
    ]);
    items
}

/// Print these parts (or one part's painted material) from a tray: the edit that says so.
pub(crate) fn assign_tray(state: &AppState, objects: Vec<String>, pos: crate::print::colours::Position, paint: Vec<[f32; 3]>) -> PartAction {
    let m = &state.print.colors;
    // The colour already printing from there (a used one first); none: a new one.
    let color = m.rows.iter().filter(|r| r.pos == Some(pos)).max_by_key(|r| r.used).map(|r| r.name.clone());
    PartAction::AssignTray { objects, color, printer: m.layout.printer.clone(), side: crate::print::colours::head_word(&m.layout.heads, pos.head), tray: pos.tray_text(), paint }
}

/// Clone/copy each selected placement once, even when a script emits several parts.
pub fn duplicate_selected(cx: &mut Cx, state: &AppState, copy: bool) {
    let objects = selected_parts(state).into_iter().map(|i| state.plate.parts[i].object.clone()).collect::<Vec<_>>();
    part_menu_action(cx, state, &objects, if copy { id!(part_duplicate_copy) } else { id!(part_duplicate_linked) });
}

/// One selection, one action and one undo step; the worker resolves and orders placements.
pub fn delete_selected(cx: &mut Cx, state: &AppState) {
    let objects = selected_parts(state).into_iter().map(|i| state.plate.parts[i].object.clone()).collect::<Vec<_>>();
    part_menu_action(cx, state, &objects, id!(part_delete));
}

pub(crate) fn part_menu_action(cx: &mut Cx, state: &AppState, objects: &[String], pick: LiveId) -> bool {
    if let Some(pos) = crate::print::colours::tray_pick(&state.print.colors, pick) {
        if !objects.is_empty() && !state.slice_blocks_edits() && !state.ui.in_mode(PlateMode::Mechanics) {
            cx.action(assign_tray(state, objects.to_vec(), pos, Vec::new()));
        }
        return true;
    }
    if pick == id!(part_embed) {
        let inserts: Vec<&PlatePart> = objects.iter().filter_map(|o| state.plate.parts.iter().find(|p| p.object == *o && p.insert && p.melt.is_empty())).collect();
        if !inserts.is_empty() && !state.slice_blocks_edits() {
            let embed = !inserts.iter().all(|p| p.embed);
            cx.action(PartAction::SetEmbed { objects: inserts.iter().map(|p| p.object.clone()).collect(), embed });
        }
        return true;
    }
    if pick == id!(part_cut) || pick == id!(part_copy) || pick == id!(part_paste) {
        if !state.ui.in_mode(PlateMode::Mechanics) {
            let cmd = if pick == id!(part_cut) { "cut" } else if pick == id!(part_copy) { "copy" } else { "paste" };
            cx.action(ShellAction::Command(cmd.into()));
        }
        return true;
    }
    if pick == id!(part_make_real) {
        if !state.ui.in_mode(PlateMode::Mechanics) && !state.slice_blocks_edits() {
            let linked: Vec<String> = objects
                .iter()
                .filter(|o| state.plate.parts.iter().find(|p| p.object == **o).is_some_and(|p| is_linked_instance(state, p)))
                .cloned()
                .collect();
            if !linked.is_empty() {
                cx.action(PartAction::MakeReal { objects: linked });
            }
        }
        return true;
    }
    let linked = pick == id!(part_duplicate_linked);
    let copy = pick == id!(part_duplicate_copy);
    let delete = pick == id!(part_delete);
    let script = pick == id!(part_delete_script);
    if !(linked || copy || delete || script) { return false; }
    if state.ui.in_mode(PlateMode::Mechanics) { return true; }
    // Deletion stays available in a slice; the app explains a read-only Monitor view.
    if delete || script {
        cx.action(if script { PartAction::DeleteScripts { objects: objects.to_vec() } }
            else { PartAction::DeleteParts { objects: objects.to_vec() } });
        return true;
    }
    if state.slice_blocks_edits() { return true; }
    let by_object: HashMap<_, _> = state.plate.parts.iter().map(|p| (p.object.as_str(), p)).collect();
    let targets: Vec<String> = objects
        .iter()
        .filter_map(|object| by_object.get(object.as_str()).map(|p| p.object.clone()))
        .collect();
    if !targets.is_empty() {
        cx.action(PartAction::DuplicateParts { objects: targets, copy });
    }
    true
}

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    // List and tool glyphs in the quiet ink, the full ink under the pointer.
    let ToolIcon = mod.widgets.FabIconButton{
        width: 24
        height: 22
        draw_icon +: {color: fab.color_flat_ink_dim}
    }

    let EyeIcon = ToolIcon{}

    // A row's fold disclosure triangle, matching `PropSection`'s filled triangle: right while
    // folded, down while open. The whole 18 x 16 slot takes the press; only the triangle draws.
    let FoldIcon = mod.widgets.FabIconButton{
        width: 18
        height: 16
        icon_walk: Walk{width: 0 height: 0}
        draw_bg +: {
            opened: instance(0.0)
            tri_color: uniform(fab.color_text_dim)
            tri_hover: uniform(fab.color_text_hover)
            pixel: fn() {
                let dpi = self.draw_pass.dpi_factor
                let c = (floor((self.rect_pos + self.rect_size * 0.5) * dpi) + 0.5) / dpi - self.rect_pos
                let s = theme.prop_chevron
                let b = s * 0.35
                let h = b * 1.6
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                sdf.rotate(self.opened * PI * 0.5, c.x, c.y)
                sdf.move_to(c.x - h * 0.4, c.y - b)
                sdf.line_to(c.x + h * 0.6, c.y)
                sdf.line_to(c.x - h * 0.4, c.y + b)
                sdf.close_path()
                sdf.fill(self.tri_color.mix(self.tri_hover, max(self.hover, self.down)))
                return sdf.result
            }
        }
    }

    // A Transform number row: its label column the Parameters rows' (`param_panel::LABEL_W`), so
    // the Part panel's fields all start at one line.
    let TransformRow = PropNumberRow{
        label +: {width: #(crate::ui::param_panel::LABEL_W)}
    }

    mod.widgets.FabPartsPanelBase = #(FabPartsPanel::register_widget(vm))
    mod.widgets.FabPartsPanel = set_type_default() do mod.widgets.FabPartsPanelBase{
        width: Fill
        height: Fill
        flow: Down
        show_bg: true
        draw_bg +: { color: fab.color_editor }
        draw_shade: mod.draw.FabScrollShade{}
        scroll_x_bar: mod.widgets.ScrollBar{
            drag_scrolling: false
            auto_hide: true
        }
        // the toolbar: the area's editor selector, then the filter; as the Plate view's sidebar
        // (`stage`'s `part_side`), its title, the filter and its minimize/expand button
        tools := mod.widgets.FabEditorBar{
            title := mod.widgets.FabLabel{ visible: false text: "Parts" draw_text +: { text_style: theme.font_bold{font_size: fab.font_size_ui} } }
            // narrows the list to the parts whose names hold every word typed (Add, Feature and
            // Shape stand in the 3D view's bar)
            filter := mod.widgets.FabSearch{
                width: Fill{min: 60}
                row +: { input +: { empty_text: "Filter" a11y: {label: "Filter parts"} } }
            }
            side_close := ToolIcon{ visible: false a11y: {label: "Minimize parts"} draw_icon +: { svg: crate_resource("self://resources/icons/chevron_up.svg") } }
            side_open := ToolIcon{ visible: false a11y: {label: "Expand parts"} draw_icon +: { svg: crate_resource("self://resources/icons/chevron_down.svg") } }
        }
        hr := mod.widgets.FabHr{ visible: false }
        empty := View{
            width: Fill
            height: Fit
            padding: Inset{left: 14 right: 14 top: #(crate::ui::widgets::PANEL_TOP) bottom: 14}
            visible: false
            mod.widgets.FabLabelDim{ width: Fill text: "No parts yet. Add a shape, drop an STL, 3MF or glTF file on the window, or ask the AI to design one." }
        }
        list_wrap := View{
            width: Fill
            height: Fill
            padding: Inset{left: theme.prop_pad right: theme.prop_pad top: #(crate::ui::widgets::PANEL_TOP) bottom: theme.prop_section_gap * 2.0}
            list := PortalList{
                width: Fill
                height: Fill
                flow: Down
                auto_tail: false
                // A press picks a row; the list scrolls with the wheel and its bar, never by a drag.
                drag_scrolling: false
                // An open part's boolean tree, right under its row (the outliner's features).
                Features := mod.widgets.FabFeatureTree{}
                Row := View{
                width: Fill
                height: 34
                flow: Right
                align: Align{x: 0.0 y: 0.5}
                padding: Inset{left: 4 right: 6 top: 0 bottom: 0}
                spacing: 6
                cursor: MouseCursor.Hand
                show_bg: true
                draw_bg +: {
                    selected: instance(0.0)
                    hover: instance(0.0)
                    // selection as the feature rows show it: a rounded box inset in the row (hover
                    // lights the name instead, `text.title.name`'s `hot`)
                    pixel: fn() {
                        let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                        sdf.rect(0.0, 0.0, self.rect_size.x, self.rect_size.y)
                        sdf.fill(fab.color_editor)
                        sdf.box(4.0, 1.0, self.rect_size.x - 8.0, self.rect_size.y - 2.0, 3.0)
                        sdf.fill(vec4(fab.color_selection_bg.xyz, 0.0).mix(fab.color_selection_bg, self.selected))
                        return sdf.result
                    }
                }
                animator: Animator{
                    hover: {
                        default: @off
                        off: AnimatorState{
                            from: {all: Forward {duration: fab.anim_fast}}
                            apply: { draw_bg: {hover: 0.0} content_clip: {text: {title: {title_row: {name: {draw_text: {hot: 0.0}}}}}} }
                        }
                        on: AnimatorState{
                            from: {all: Snap}
                            apply: { draw_bg: {hover: 1.0} content_clip: {text: {title: {title_row: {name: {draw_text: {hot: 1.0}}}}}} }
                        }
                    }
                }
                // Indented tree content scrolls horizontally in lockstep with nested feature trees
                // while right-side swatch/warning/eye controls stay pinned and aligned.
                content_clip := View{
                    width: Fill
                    height: Fill
                    clip_x: true
                    clip_y: false
                    flow: Right
                    align: Align{x: 0.0 y: 0.5}
                    spacing: 6
                    // The fold's slot is kept on every row, top-aligned with the part's name line.
                    fold := View{
                        width: 18 height: Fill flow: Overlay padding: Inset{top: 2} align: Align{x: 0.5 y: 0.0}
                        branch := FoldIcon{ visible: false a11y: {label: "Expand"} draw_bg +: {opened: 0.0} }
                        branch_open := FoldIcon{ visible: false a11y: {label: "Collapse"} draw_bg +: {opened: 1.0} }
                    }
                    linked := View{
                        width: 14 height: 14 visible: false
                        FabIconSmall{ icon_walk: Walk{width: 14 height: 14} draw_icon +: {svg: crate_resource("self://resources/icons/link.svg")} }
                    }
                    text := View{
                        width: Fit
                        height: Fit
                        flow: Down
                        spacing: 2
                        // The name (with its dimmed engine label inline behind it) and its rename field
                        // share one line of fixed height so renaming moves nothing in the row.
                        title := View{
                            width: Fit
                            height: 16
                            flow: Overlay
                            align: Align{y: 0.5}
                            title_row := View{
                                width: Fit
                                height: Fill
                                flow: Right
                                align: Align{y: 0.5}
                                spacing: 6
                                // a part's name in bold: the parts stand apart from the features under them
                                name := mod.widgets.FabLabel{ width: Fit text: "" max_lines: 1
                                    draw_text +: { text_style: theme.font_bold{font_size: fab.font_size_ui} row_alpha: instance(1.0) hot: instance(0.0) get_color: fn() { return vec4(mix(self.color.rgb, theme.color_text_hover.rgb, self.hot), self.color.a * self.row_alpha) } }
                                }
                                // The engine that builds the part (Exact, Field, Mesh) dimmed behind the name (no pill).
                                engine_tip := FabTip{
                                    engine := mod.widgets.FabLabelSmall{
                                        width: Fit text: ""
                                        draw_text +: { color: fab.color_text_dim row_alpha: instance(1.0) get_color: fn() { return vec4(self.color.rgb, self.color.a * 0.55 * self.row_alpha) } }
                                    }
                                }
                            }
                            rename := mod.widgets.FabInput{
                                width: 160 height: Fill visible: false
                                margin: Inset{left: -4}
                                padding: Inset{left: 4 right: 4 top: 0 bottom: 0}
                            }
                        }
                        // the dimensions, clearly dimmed under the name
                        size := mod.widgets.FabLabelSmall{ width: Fit text: "" max_lines: 1
                            draw_text +: { color: fab.color_text_dim row_alpha: instance(1.0) get_color: fn() { return vec4(self.color.rgb, self.color.a * 0.55 * self.row_alpha) } }
                        }
                    }
                }
                // The part's colour, its edges on device pixels, with its nozzle's letter;
                // its tip says which nozzle and tray that is (`RowDisplay::tip`).
                swatch_tip := FabTip{
                    swatch := View{
                        width: 18
                        height: 18
                        // (a cursor of its own claims the pointer, which the tip around it needs)
                        cursor: MouseCursor.Hand
                        show_bg: true
                        draw_bg +: {
                            color: instance(vec4(0.8, 0.5, 0.2, 1.0))
                            pixel: fn() {
                                let dpi = self.draw_pass.dpi_factor
                                let lo = floor(self.rect_pos * dpi + 0.5) / dpi - self.rect_pos
                                let hi = floor((self.rect_pos + self.rect_size) * dpi + 0.5) / dpi - self.rect_pos
                                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, dpi)
                                sdf.box(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y, fab.radius)
                                sdf.fill(self.color)
                                return sdf.result
                            }
                        }
                        align: Align{x: 0.5 y: 0.5}
                        slot := mod.widgets.FabLabelSmall{ text: "1" draw_text +: { color: #xffffffd0 } }
                    }
                }
                // Printability warning left of the visibility toggle so the eye column stays aligned across all rows.
                // Its tip says what is wrong (`RowDisplay::warn_tip`).
                warn_tip := FabTip{
                    visible: false
                    warn := View{
                        width: 14
                        height: 14
                        // (a cursor of its own claims the pointer, which the tip around it needs)
                        cursor: MouseCursor.Default
                        FabIconSmall{
                            icon_walk: Walk{ width: 14 height: 14 }
                            draw_icon +: { color: fab.color_warning svg: crate_resource("self://resources/icons/warning.svg") }
                        }
                    }
                }
                eye := EyeIcon{
                    a11y: {label: "Hide part"}
                    draw_icon +: {svg: crate_resource("self://resources/icons/eye.svg")}
                }
                eye_off := EyeIcon{
                    visible: false
                    a11y: {label: "Show part"}
                    draw_icon +: {svg: crate_resource("self://resources/icons/eye_off.svg")}
                }
            }
            }
        }
        footer := View{
            visible: false
            width: Fill
            height: Fit
            padding: Inset{left: 10 right: 10 top: 6 bottom: 8}
            totals := mod.widgets.FabLabelSmall{ width: Fill text: "" }
        }
    }

    mod.widgets.FabColorRowsBase = #(FabColorRows::register_widget(vm))
    mod.widgets.FabColorRows = set_type_default() do mod.widgets.FabColorRowsBase{
        width: Fill height: Fit flow: Down spacing: 2
        Row := mod.widgets.FabColorLink{}
    }

    mod.widgets.FabPaintPaletteBase = #(FabPaintPalette::register_widget(vm))
    mod.widgets.FabPaintPalette = set_type_default() do mod.widgets.FabPaintPaletteBase{
        width: Fill height: Fit
        color_error: fab.color_error
        draw_chip: mod.draw.DrawFabChip{ radius: 3.0 }
        draw_text: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small - 2.0 }
        }
    }

    mod.widgets.FabBrushDialBase = #(FabBrushDial::register_widget(vm))
    mod.widgets.FabBrushDial = set_type_default() do mod.widgets.FabBrushDialBase{
        width: Fill height: 44
        draw_chip: mod.draw.DrawFabChip{}
        draw_text: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small - 1.0 }
        }
    }

    mod.widgets.FabPatternDialBase = #(FabPatternDial::register_widget(vm))
    mod.widgets.FabPatternDial = set_type_default() do mod.widgets.FabPatternDialBase{
        width: Fill height: 44
        draw_chip: mod.draw.DrawFabChip{}
        draw_text: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small - 1.0 }
        }
    }

    mod.widgets.FabPartPanelBase = #(FabPartPanel::register_widget(vm))
    mod.widgets.FabPartPanel = set_type_default() do mod.widgets.FabPartPanelBase{
        width: Fill
        height: Fill
        flow: Down
        show_bg: true
        draw_bg +: { color: fab.color_editor }
        // Nothing selected: the plate at a glance.
        // the toolbar: the area's editor selector (and this editor's tools, when it has any); as
        // the Plate view's sidebar (`stage`'s `part_side`): its title, the filter and its close
        editor_bar := mod.widgets.FabEditorBar{
            title := mod.widgets.FabLabel{ visible: false text: "Part" draw_text +: { text_style: theme.font_bold{font_size: fab.font_size_ui} } }
            // filters the rows below by name (a section's title shows it whole)
            search := mod.widgets.FabSearch{width: Fill{min: 80} row +: {input +: {empty_text: "Filter"}}}
            // as the Plate view's sidebar: minimize it to its bar at the view's foot, or expand it
            side_close := ToolIcon{ visible: false a11y: {label: "Minimize part"} draw_icon +: { svg: crate_resource("self://resources/icons/chevron_down.svg") } }
            side_open := ToolIcon{ visible: false a11y: {label: "Expand part"} draw_icon +: { svg: crate_resource("self://resources/icons/chevron_up.svg") } }
        }
        none := PropSection{
            // (one section alone: nothing to move it among)
            grip: false
            margin: Inset{left: theme.prop_pad right: theme.prop_pad top: #(crate::ui::widgets::PANEL_TOP) bottom: theme.prop_section_gap * 2.0}
            header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/grid.svg")}} title +: {text: "Plate"}}}
            body +: {
                plate_summary := mod.widgets.FabLabel{width: Fill text: "" a11y: {label: "Plate summary"}}
                mod.widgets.FabLabelDim{width: Fill text: "Select a part on the plate or in the list to edit it."}
            }
        }
        body := mod.widgets.FabScroll{
            visible: false
            padding: Inset{left: theme.prop_pad right: theme.prop_pad top: #(crate::ui::widgets::PANEL_TOP)}
            // The sections draw in lists of their own: a section records again only when what
            // it shows changed (its setters, or the panel's key of `rest`). The part's name and
            // size are the parts list's (rename there).
            rest := View{width: Fill height: Fit flow: Down new_batch: true
                // its slot: the box the section moves in when dragged by its grip (`section_reorder`)
                transform_slot := View{width: Fill height: Fit
                    transform := PropSection{
                        header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/move.svg")}} title +: {text: "Transform"}}}
                        body +: {
                            // what Position measures from
                            anchor_row := TransformRow{
                                label +: {text: "Anchor"}
                                value +: {num +: {visible: false} anchor := PropDropDown{width: Fill labels: ["Origin" "Centre" "Corner"] a11y: {label: "Position anchor"}}}
                            }
                            // X, Y (and Z in Design view) side by side, each its axis inside its field
                            xy := TransformRow{
                                margin: Inset{top: theme.prop_row_gap}
                                label +: {text: "Position" visible: false width: 0} gap +: {width: 0}
                                value +: {
                                    flow: Right spacing: 4
                                    num +: {a11y: {label: "X"} label: "Position X" min: -50.0 max: #(ORIGIN_FIELD_MAX) step: 0.5 snap: 5.0 precision: 1 suffix: " mm"}
                                    num_y := ValueInput{width: Fill height: Fill min_height: 0 a11y: {label: "Y"} label: "Y" min: -50.0 max: #(ORIGIN_FIELD_MAX) step: 0.5 snap: 5.0 precision: 1 suffix: " mm"}
                                    num_z := ValueInput{width: Fill height: Fill min_height: 0 a11y: {label: "Z"} label: "Z" min: -50.0 max: -50.0 step: 0.5 snap: 5.0 precision: 1 suffix: " mm"}
                                }
                            }
                            rs := View{width: Fill height: Fit flow: Down spacing: theme.prop_row_gap margin: Inset{top: theme.prop_row_gap}
                                rot := TransformRow{
                                    label +: {text: "Turn" visible: false width: 0} gap +: {width: 0}
                                    value +: {num +: {a11y: {label: "Turn"} label: "Turn" min: -360.0 max: 360.0 step: 1.0 snap: 15.0 precision: 0 suffix: "°"}}
                                }
                                // X, Y and Z side by side, the proportions lock after them
                                scale := TransformRow{
                                    label +: {text: "Scale" visible: false width: 0} gap +: {width: 0}
                                    value +: {
                                        flow: Right spacing: 4
                                        num +: {a11y: {label: "Scale X"} label: "Scale X" min: 1.0 max: 1000.0 step: 1.0 snap: 10.0 precision: 1 suffix: " %"}
                                        num_y := ValueInput{width: Fill height: Fill min_height: 0 a11y: {label: "Scale Y"} label: "Y" min: 1.0 max: 1000.0 step: 1.0 snap: 10.0 precision: 1 suffix: " %"}
                                        num_z := ValueInput{width: Fill height: Fill min_height: 0 a11y: {label: "Scale Z"} label: "Z" min: 1.0 max: 1000.0 step: 1.0 snap: 10.0 precision: 1 suffix: " %"}
                                    }
                                    trail +: {width: 26 padding: Inset{left: 4} align: Align{x: 0.5 y: 0.5} lock := mod.widgets.FabIconCheck{ a11y: {label: "Keep proportions"} width: 20 height: 20 align: Align{x: 0.5 y: 0.5} padding: 0 icon_walk: Walk{ width: 12 height: 12 } draw_icon +: { svg: crate_resource("self://resources/icons/link.svg") } }}
                                }
                            }
                            // The part's actions as a light strip (duplicate and delete are the parts list's menu;
                            // Drop to plate and Frame selected are the 3D view's toolbar's).
                            buttons := View{
                                width: Fill height: Fit flow: Right spacing: 4 margin: Inset{top: 4}
                                align: Align{x: 0.0 y: 0.5}
                                FabTip{text: "Make printable"
                                    make_printable := mod.widgets.FabActionButton{
                                        visible: false
                                        a11y: {label: "Make printable"}
                                        draw_icon +: {svg: crate_resource("self://resources/icons/cube.svg")}
                                    }
                                }
                                FabTip{text: "Turn selected linked instance(s) into independent full copies"
                                    make_real := mod.widgets.FabButton{
                                        visible: false
                                        text: "Make real"
                                        height: 22
                                        padding: Inset{left: 8 right: 8}
                                        a11y: {label: "Make real"}
                                    }
                                }
                            }
                        }
                    }
                }
                // The part's shape parameters, then each feature's fields, in groups that fold
                // ([`crate::ui::param_panel::FabParamPanel`], which was the Parameters editor's).
                // its slot: the box the section moves in when dragged by its grip (`section_reorder`)
                params_slot := View{width: Fill height: Fit
                    params := PropSection{
                        header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/shape.svg")}} title +: {text: "Parameters"}}}
                        // (its groups keep the sections' gap between them: no room of its own)
                        body +: {padding: Inset{left: theme.prop_pad right: theme.prop_pad top: 0 bottom: 0} panel := mod.widgets.FabParamPanel{}}
                    }
                }
                // its slot: the box the section moves in when dragged by its grip (`section_reorder`)
                colours_slot := View{width: Fill height: Fit
                    colours := PropSection{
                        header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/palette.svg")}} title +: {text: "Colours"}}}
                        body +: {rows := mod.widgets.FabColorRows{}}
                    }
                }
                // its slot: the box the section moves in when dragged by its grip (`section_reorder`)
                issues_slot := View{width: Fill height: Fit
                    issues := PropSection{
                        visible: false
                        header +: {hdr +: {icon +: {visible: true draw_icon +: {svg: crate_resource("self://resources/icons/printer.svg")}} title +: {text: "Printability"}}}
                        body +: {list := mod.widgets.FabLabel{width: Fill text: "" draw_text +: {color: fab.color_warning}}}
                    }
                }
            }
        }
    }
}

pub fn selected_parts(state: &AppState) -> Vec<usize> {
    state.plate.parts.iter().enumerate().filter(|(_, p)| p.element.is_some_and(|e| state.scene_state.selection.set.contains(&e))).map(|(i, _)| i).collect()
}

/// True when `part` shares its script with at least one other linked placement on the plate.
pub fn is_linked_instance(state: &AppState, part: &PlatePart) -> bool {
    part.link > 0 || state.plate.parts.iter().any(|other| other.script == part.script && other.link > 0)
}

/// Selected non-hidden objects that belong to a linked instance group (eligible for "Make real").
pub fn selected_linked_objects(state: &AppState) -> Vec<String> {
    let mut out = Vec::new();
    for i in selected_parts(state) {
        let p = &state.plate.parts[i];
        if !p.hidden && is_linked_instance(state, p) && !out.contains(&p.object) {
            out.push(p.object.clone());
        }
    }
    out
}

/// The part the part panel edits: the primary selection's.
pub fn active_part(state: &AppState) -> Option<usize> {
    state.scene_state.selection.active.and_then(|e| state.plate.part_of(e)).or_else(|| state.plate.parts.iter().position(|p| p.element.is_some_and(|e| state.scene_state.selection.contains(e))))
}

/// The plate in a few lines: its parts and filaments, its footprint, and the print when sliced.
fn plate_summary(state: &AppState) -> String {
    let parts = &state.plate.parts;
    if parts.is_empty() {
        return "Nothing on the plate yet.".into();
    }
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for p in parts {
        for k in 0..3 {
            lo[k] = lo[k].min(p.min_mm[k]);
            hi[k] = hi[k].max(p.max_mm[k]);
        }
    }
    let colours = state.print.colors.rows.iter().filter(|r| r.used).count();
    let mut out = format!(
        "{} part{} in {} colour{}\n{:.0} × {:.0} × {:.0} mm",
        parts.len(), if parts.len() == 1 { "" } else { "s" },
        colours, if colours == 1 { "" } else { "s" },
        hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2],
    );
    // a grown part that cannot grow looks done: it says so without being selected
    for line in &state.params.grow_lines {
        out.push('\n');
        out.push_str(&line.text);
    }
    let p = &state.print;
    if let Some(pv) = p.preview.as_ref().filter(|_| !p.stale) {
        // An estimate ahead of the playing preview says its totals meanwhile.
        let ahead = p.estimate.filter(|_| pv.total <= 0.0 && pv.filament_use.is_empty());
        out.push_str(&format!("\nPrint {} · {} layers", crate::print::format_time(ahead.map_or(pv.total, |e| e.seconds)), pv.max_layer() + 1));
        let grams: f64 = ahead.map_or_else(|| pv.filament_use.iter().map(|f| f.grams).sum(), |e| e.grams);
        if grams > 0.0 {
            out.push_str(&format!(" · {grams:.1} g"));
        }
    }
    out
}

fn size_text(p: &PlatePart) -> String {
    let s = p.size();
    format!("{:.1} × {:.1} × {:.1} mm", s[0], s[1], s[2])
}

/// An object whose bodies print as one: how many it has, and the size of all of them.
fn bodies_text(parts: &[PlatePart], bodies: &[usize]) -> String {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in bodies.iter().filter_map(|&i| parts.get(i)) {
        for k in 0..3 {
            lo[k] = lo[k].min(p.min_mm[k]);
            hi[k] = hi[k].max(p.max_mm[k]);
        }
    }
    format!("{} bodies as one · {:.1} × {:.1} × {:.1} mm", bodies.len(), hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2])
}

// ====================================================================// Parts list
// ====================================================================
#[derive(Default)]
struct RowDisplay {
    size: String,
    selected: bool,
    issue: bool,
    excluded: bool,
    eye: Option<bool>,
    color: [f32; 4],
    slot: String,
    /// The swatch's tooltip: the nozzle and tray its colour prints from.
    tip: String,
    /// The engine pill's word and tooltip (bodies built by different engines: "Mixed").
    engine: &'static str,
    engine_tip: &'static str,
    /// The warning icon's tooltip, when `issue`.
    warn_tip: &'static str,
    rect: Option<Rect>,
    /// The row as drawn, which its node stands where it shows ([`Widget::semantics_part_area`]).
    area: Area,
}

enum RenameTarget {
    Part(String),
    Measurement(usize),
}

#[derive(Clone, Copy, Debug)]
struct RevealScroll {
    from_y: f64,
    to_y: f64,
    x: Option<(f64, f64)>,
    elapsed: f64,
    last_time: Option<f64>,
}

struct RevealTarget {
    tree_idx: usize,
    feature: Option<(String, String)>,
}

/// Map a vertical content offset `scroll_y` (0 at the top of the list) to `PortalList`'s
/// `(first_id, first_scroll)` pair using precomputed per-item tops and heights.
fn scroll_y_to_portal_list(scroll_y: f64, item_y: &[f64], item_h: &[f64]) -> (usize, f64) {
    if item_y.is_empty() || scroll_y <= 0.0 {
        return (0, 0.0);
    }
    for pos in 0..item_y.len() {
        let top = item_y[pos];
        let h = item_h[pos];
        if scroll_y < top + h || pos + 1 == item_y.len() {
            return (pos, -(scroll_y - top).max(0.0));
        }
    }
    (0, 0.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SnapAxis {
    #[default]
    Undecided,
    LockedX,
    LockedY,
    Free,
}

/// 2D trackpad scroll axis snapper with soft breakout:
/// - Gestures starting within ±22.5° of horizontal or vertical snap cleanly to that axis so
///   vertical tree scrolling never wobbles sideways and horizontal panning never drifts vertically.
/// - Gestures starting diagonally immediately enter `Free` 2D scrolling on both axes.
/// - Deliberate off-axis travel past `BREAKOUT_PX` smoothly releases the snap into `Free` 2D mode
///   within the same gesture so the user can move freely on both axes with a trackpad.
#[derive(Clone, Copy, Debug, Default)]
struct ScrollAxisSnapper {
    axis: SnapAxis,
    pending: Vec2d,
    off_axis: f64,
    active: bool,
}

impl ScrollAxisSnapper {
    /// Minimum initial travel (px) before classifying a trackpad gesture as X, Y, or diagonal Free.
    const START_PX: f64 = 4.0;
    /// tan(22.5°): boundary between an axis snap cone and diagonal free 2D scrolling.
    const AXIS_SLOPE: f64 = std::f64::consts::SQRT_2 - 1.0;
    /// Cumulative coherent off-axis travel (px) that releases a snapped axis into Free 2D scrolling.
    const BREAKOUT_PX: f64 = 12.0;

    fn reset(&mut self) {
        self.axis = SnapAxis::Undecided;
        self.pending = dvec2(0.0, 0.0);
        self.off_axis = 0.0;
        self.active = false;
    }

    fn apply_axis(&self, delta: Vec2d, can_x: bool) -> Vec2d {
        match self.axis {
            SnapAxis::LockedX => dvec2(if can_x { delta.x } else { 0.0 }, 0.0),
            SnapAxis::LockedY | SnapAxis::Undecided => dvec2(0.0, delta.y),
            SnapAxis::Free => dvec2(if can_x { delta.x } else { 0.0 }, delta.y),
        }
    }

    fn filter(&mut self, phase: ScrollPhase, delta: Vec2d, can_x: bool, can_y: bool) -> Vec2d {
        match phase {
            ScrollPhase::None => {
                self.reset();
                dvec2(if can_x { delta.x } else { 0.0 }, delta.y)
            }
            ScrollPhase::Touched | ScrollPhase::MomentumEnded => {
                self.reset();
                dvec2(0.0, 0.0)
            }
            ScrollPhase::Began => {
                self.axis = SnapAxis::Undecided;
                self.pending = dvec2(0.0, 0.0);
                self.off_axis = 0.0;
                self.active = true;
                if delta == dvec2(0.0, 0.0) {
                    dvec2(0.0, 0.0)
                } else {
                    self.step_fingers(delta, can_x, can_y)
                }
            }
            ScrollPhase::Changed => {
                if !self.active {
                    self.axis = SnapAxis::Undecided;
                    self.pending = dvec2(0.0, 0.0);
                    self.off_axis = 0.0;
                    self.active = true;
                }
                self.step_fingers(delta, can_x, can_y)
            }
            ScrollPhase::Ended => {
                if self.axis == SnapAxis::Undecided {
                    let p = self.pending + delta;
                    self.pending = dvec2(0.0, 0.0);
                    if p == dvec2(0.0, 0.0) {
                        return dvec2(0.0, 0.0);
                    }
                    if can_x && p.x.abs() >= p.y.abs() {
                        self.axis = SnapAxis::LockedX;
                        return dvec2(p.x, 0.0);
                    }
                    self.axis = SnapAxis::LockedY;
                    return dvec2(0.0, p.y);
                }
                self.apply_axis(delta, can_x)
            }
            ScrollPhase::Momentum => self.apply_axis(delta, can_x),
        }
    }

    fn step_fingers(&mut self, delta: Vec2d, can_x: bool, can_y: bool) -> Vec2d {
        if !can_x {
            self.axis = SnapAxis::LockedY;
            self.pending = dvec2(0.0, 0.0);
            return dvec2(0.0, delta.y);
        }
        if !can_y {
            if delta.x.abs() > 0.0 {
                self.axis = SnapAxis::LockedX;
                self.pending = dvec2(0.0, 0.0);
                return dvec2(delta.x, 0.0);
            }
            return dvec2(0.0, delta.y);
        }
        match self.axis {
            SnapAxis::Undecided => {
                self.pending += delta;
                let (ax, ay) = (self.pending.x.abs(), self.pending.y.abs());
                if ax.max(ay) < Self::START_PX {
                    return dvec2(0.0, 0.0);
                }
                let flushed = self.pending;
                self.pending = dvec2(0.0, 0.0);
                self.off_axis = 0.0;
                if ay <= ax * Self::AXIS_SLOPE {
                    self.axis = SnapAxis::LockedX;
                    dvec2(flushed.x, 0.0)
                } else if ax <= ay * Self::AXIS_SLOPE {
                    self.axis = SnapAxis::LockedY;
                    dvec2(0.0, flushed.y)
                } else {
                    self.axis = SnapAxis::Free;
                    flushed
                }
            }
            SnapAxis::LockedX => {
                if delta.y * self.off_axis < 0.0 {
                    self.off_axis = delta.y;
                } else {
                    self.off_axis += delta.y;
                }
                if self.off_axis.abs() >= Self::BREAKOUT_PX && delta.y.abs() > delta.x.abs() * Self::AXIS_SLOPE {
                    self.axis = SnapAxis::Free;
                    delta
                } else {
                    dvec2(delta.x, 0.0)
                }
            }
            SnapAxis::LockedY => {
                if delta.x * self.off_axis < 0.0 {
                    self.off_axis = delta.x;
                } else {
                    self.off_axis += delta.x;
                }
                if self.off_axis.abs() >= Self::BREAKOUT_PX && delta.x.abs() > delta.y.abs() * Self::AXIS_SLOPE {
                    self.axis = SnapAxis::Free;
                    delta
                } else {
                    dvec2(0.0, delta.y)
                }
            }
            SnapAxis::Free => delta,
        }
    }
}

#[derive(Script, Widget)]
pub struct FabPartsPanel {
    #[deref]
    view: View,
    /// The Plate view's sidebar (`stage`'s `part_side`) instead of the dock's `Parts` tab.
    #[live]
    is_sidebar: bool,
    /// The shadow under the toolbar while the list is scrolled down.
    #[live]
    draw_shade: DrawQuad,
    /// Horizontal overlay scrollbar drawn along the bottom edge of the parts list.
    #[live]
    scroll_x_bar: ScrollBar,
    /// Current shared horizontal scroll offset (pt) applied to part rows and nested feature trees.
    #[rust]
    scroll_x: f64,
    /// Cached unscrolled row widths keyed by `(row_key, is_feature_tree)`.
    #[rust]
    item_widths: HashMap<(u64, bool), f64>,
    /// True when the list currently overflows vertically.
    #[rust]
    can_scroll_y: bool,
    /// Directional axis snapper with soft breakout for fluid 2D trackpad scrolling.
    #[rust]
    hscroll_snap: ScrollAxisSnapper,
    /// Maximum height (pt) the sidebar card may occupy in the 3D view's right column.
    #[rust]
    sidebar_max_h: f64,
    #[rust]
    sidebar_minimized: Option<bool>,
    #[rust]
    sidebar_fold: Option<(std::time::Instant, bool)>,
    #[rust]
    sidebar_next_frame: NextFrame,
    #[rust]
    sidebar_last_h: f64,
    #[rust]
    revision: Option<u64>,
    #[rust]
    display_revision: Option<((u64, u64, bool), u64)>,
    #[rust]
    measurement_labels: Vec<(Option<String>, String, MeasureKind)>,
    #[rust]
    published_measures: Option<u64>,
    #[rust]
    tree: Vec<Row>,
    #[rust]
    order: Vec<usize>,
    #[rust]
    visible_rows: Vec<usize>,
    #[rust]
    rows: Vec<RowDisplay>,
    #[rust]
    collapsed: HashSet<u64>,
    /// An eye or a fold was pressed (it toggles on the press): the click that ends that press is no second
    /// toggle, whichever row's eye it lands on (a hidden part moves in the list under the
    /// pointer); a click without a press (a semantic press) toggles.
    #[rust]
    eye_pressed: Option<u64>,
    /// The filter as typed: a row shows when its name, or one of its group's or its children's,
    /// holds every word (folds are ignored meanwhile, so no match hides).
    #[rust]
    filter: String,
    #[rust]
    row_filter: RowFilter,
    /// Part rows whose feature tree the person closed (every tree starts open).
    #[rust]
    closed_trees: HashSet<u64>,
    /// A part's tree opening or closing: how far it is open (0..1) and where it heads; a tree
    /// still closing keeps its place in the list until it is shut.
    #[rust]
    reveal: HashMap<u64, (f64, f64)>,
    #[rust]
    reveal_frame: NextFrame,
    #[rust]
    reveal_last: Option<f64>,
    /// Part rows with a feature tree, and the instance it is of (as last drawn).
    #[rust]
    tree_of: HashMap<u64, String>,
    /// The rows of `tree` that can have a feature tree: parts, except an object's bodies (they are
    /// one instance).
    #[rust]
    lone_parts: Vec<usize>,
    /// The list's items: a row of `tree` (its index), or an open part's feature tree (`true`).
    #[rust]
    items: Vec<(usize, bool)>,
    /// Each item's top and height, as last drawn.
    #[rust]
    item_y: Vec<f64>,
    #[rust]
    item_h: Vec<f64>,
    /// Scratch: the keys of `items`, to drop the widths of items that went.
    #[rust]
    live_items: HashSet<(u64, bool)>,
    #[rust]
    focused: Option<u64>,
    #[rust]
    rename: Option<(u64, RenameTarget, String)>,
    #[rust]
    rename_focus: bool,
    #[rust]
    context_objects: Vec<String>,
    #[rust]
    context_row: Option<u64>,
    #[rust]
    swatch_objects: Vec<String>,
    /// Last `state.ui.parts_reveal_rev` this panel has revealed.
    #[rust]
    revealed_rev: u64,
    /// True once `list` has been drawn at least once (used to glide vs snap on reveal).
    #[rust]
    had_drawn_list: bool,
    /// Active smooth vertical glide started by Frame Selected (`.`).
    #[rust]
    reveal_scroll: Option<RevealScroll>,
    #[rust]
    reveal_scroll_frame: NextFrame,
    /// Pending vertical scroll position (pt) to apply on the next `PortalList` draw pass.
    #[rust]
    pending_scroll_y: Option<f64>,
    /// Pending horizontal reveal `(target_item_pos, indent_x)` applied once the target row is
    /// measured by `scroll_x_bar`.
    #[rust]
    pending_reveal_x: Option<(usize, f64)>,
    /// Set when revealing a filtered-out row cleared `self.filter` so the sidebar search box syncs.
    #[rust]
    filter_cleared: bool,
}

impl FabPartsPanel {
    pub(crate) fn set_sidebar_max_h(&mut self, max_h: f64) {
        self.sidebar_max_h = max_h;
    }

    pub(crate) fn set_filter(&mut self, cx: &mut Cx, text: String) {
        if self.filter != text {
            self.filter = text;
            self.filter_cleared = false;
            self.view.redraw(cx);
        }
    }

    pub(crate) fn take_filter_cleared(&mut self) -> bool {
        std::mem::take(&mut self.filter_cleared)
    }

    /// Resolve which row (and optional feature inside its tree) Frame Selected (`.`) should reveal.
    fn reveal_target(&self, state: &AppState) -> Option<RevealTarget> {
        let part_idx = active_part(state).or_else(|| {
            state.picks.list.first().and_then(|pick| {
                state.plate.parts.iter().position(|p| p.object == pick.object)
            })
        });
        if let Some(part_idx) = part_idx {
            if let Some(leaf_idx) = self.tree.iter().position(|r| r.kind == RowKind::Part && r.parts.contains(&part_idx)) {
                let leaf = &self.tree[leaf_idx];
                if let Some(feat_id) = state.source.selected.as_deref() {
                    if let Some(part) = state.plate.parts.get(leaf.rename) {
                        if let Some((inst, _)) = part.object.split_once('/') {
                            if inst == state.source.instance
                                && !leaf.parent.and_then(|k| row_of(&self.tree, k)).is_some_and(|p| p.kind == RowKind::Object)
                                && state.source.rows_for(inst).iter().any(|f| f.id == feat_id)
                            {
                                return Some(RevealTarget {
                                    tree_idx: leaf_idx,
                                    feature: Some((inst.to_string(), feat_id.to_string())),
                                });
                            }
                        }
                    }
                }
                if let Some(parent_key) = leaf.parent {
                    if let Some(obj_idx) = self.tree.iter().position(|r| r.key == parent_key && r.kind == RowKind::Object) {
                        let all_bodies_selected = self.tree[obj_idx].parts.iter().all(|&i| {
                            state.plate.parts.get(i).and_then(|p| p.element).is_some_and(|e| state.scene_state.selection.contains(e))
                        });
                        if all_bodies_selected {
                            return Some(RevealTarget { tree_idx: obj_idx, feature: None });
                        }
                    }
                }
                return Some(RevealTarget { tree_idx: leaf_idx, feature: None });
            }
        }
        if let Some(index) = state.selected_measure {
            if let Some(idx) = self.tree.iter().position(|r| r.kind == RowKind::Measurement(index)) {
                return Some(RevealTarget { tree_idx: idx, feature: None });
            }
        }
        if let Some(feat_id) = state.source.selected.as_deref() {
            let inst = state.source.instance.as_str();
            if !inst.is_empty() && state.source.rows_for(inst).iter().any(|f| f.id == feat_id) {
                if let Some(leaf_idx) = self.tree.iter().position(|r| {
                    r.kind == RowKind::Part
                        && !r.parent.and_then(|k| row_of(&self.tree, k)).is_some_and(|p| p.kind == RowKind::Object)
                        && state.plate.parts.get(r.rename)
                            .and_then(|p| p.object.split_once('/'))
                            .is_some_and(|(i, _)| i == inst)
                }) {
                    return Some(RevealTarget {
                        tree_idx: leaf_idx,
                        feature: Some((inst.to_string(), feat_id.to_string())),
                    });
                }
            }
        }
        None
    }

    fn open_swatch_menu(&mut self, cx: &mut Cx, state: &AppState, row: &Row, anchor: Rect) {
        if !row.is_part() || state.slice_blocks_edits() || state.ui.in_mode(PlateMode::Mechanics) {
            return;
        }
        let m = &state.print.colors;
        if m.layout.trays.is_empty() {
            return;
        }
        let objects: Vec<String> = row.parts.iter().filter_map(|&i| state.plate.parts.get(i)).map(|p| p.object.clone()).collect();
        let Some(part) = state.plate.parts.get(row.rename) else { return };
        let current = m.row(&part.print_color).and_then(|r| r.pos);
        let items = crate::print::colours::tray_menu(m, current);
        if items.is_empty() {
            return;
        }
        self.swatch_objects = objects;
        open_menu(cx, SWATCH_TRAY_MENU, items, anchor, MenuPlace::Below);
    }

    fn focus_row(&mut self, cx: &mut Cx, scope: &mut Scope, key: u64) {
        self.focused = Some(key);
        cx.set_key_focus(self.view.area());
        if let Some(state) = scope.data.get_mut::<AppState>() {
            state.ui.parts_key = self.view.area();
        }
    }

    fn select_row(&mut self, cx: &mut Cx, scope: &mut Scope, row: &Row, toggle: bool) {
        self.focus_row(cx, scope, row.key);
        if row.kind == RowKind::AnnotationGroup {
            self.toggle_row(cx, row.key);
            return;
        }
        if let Some(action) = row.measurement_action(RowCommand::Select) {
            cx.action(action);
            return;
        }
        let Some(state) = scope.data.get::<AppState>() else { return };
        let elements: Vec<_> = row.parts.iter().filter_map(|i| state.plate.parts.get(*i).and_then(|p| p.element)).collect();
        let ids = if toggle {
            let remove = elements.iter().all(|e| state.scene_state.selection.set.contains(e));
            let targets: HashSet<_> = elements.iter().copied().collect();
            let mut others: Vec<_> = state.scene_state.selection.set.iter().copied().filter(|e| !targets.contains(e)).collect();
            if remove {
                if let Some(active) = state.scene_state.selection.active {
                    if let Some(i) = others.iter().position(|e| *e == active) { others.swap(0, i); }
                }
                others
            } else {
                let mut ids = elements;
                ids.extend(others);
                ids
            }
        } else { elements };
        cx.action(ShellAction::SelectSet(ids));
        // the part is the selection now: a feature picked in its tree is let go
        cx.action(crate::ui::code::SourceAction::Select { id: String::new(), reveal: false });
    }

    fn begin_rename(&mut self, cx: &mut Cx, scope: &mut Scope, row: &Row) {
        let Some(state) = scope.data.get::<AppState>() else { return };
        if state.slice_blocks_edits() || state.ui.in_mode(PlateMode::Mechanics) { return; }
        let (target, name) = match row.kind {
            RowKind::AnnotationGroup => return,
            RowKind::Measurement(index) => {
                let Some(measurement) = state.measurements.get(index) else { return };
                (RenameTarget::Measurement(index), measurement_name(measurement).to_string())
            }
            RowKind::Part | RowKind::Script => {
                let Some(part) = state.plate.parts.get(row.rename) else { return };
                (RenameTarget::Part(part.object.clone()), part.name.clone())
            }
            // its name is its placement's: its bodies are named by it
            RowKind::Object => {
                let Some(part) = state.plate.parts.get(row.rename) else { return };
                (RenameTarget::Part(part.object.clone()), row.name.clone())
            }
        };
        self.rename = Some((row.key, target, name));
        self.rename_focus = true;
        self.view.redraw(cx);
    }

    /// A fold drag (`TreeFold`) moved to `p`: the part rows it reaches here, with children, take
    /// its state.
    fn fold_drag(&mut self, cx: &mut Cx, p: DVec2) {
        let Some(open) = cx.global::<TreeFold>().open else { return };
        let list = self.view.portal_list(cx, ids!(list));
        // the part rows shown, in their order down the list (an open part's tree is its own)
        let mut rows: Vec<(usize, Rect)> = Vec::new();
        for &pos in &self.visible_rows {
            let Some(&(i, false)) = self.items.get(pos) else { continue };
            if let Some((_, item)) = list.get_item(pos) {
                rows.push((i, item.area().rect(cx)));
            }
        }
        rows.sort_by(|a, b| a.1.pos.y.total_cmp(&b.1.pos.y));
        let Some(h) = rows.iter().position(|(_, r)| r.contains(p)) else { return };
        let keys: Vec<String> = rows.iter().map(|(i, _)| format!("p{}", self.tree[*i].key)).collect();
        for k in TreeFold::reach(cx, &keys, h) {
            let i = rows[k].0;
            if self.expanded(&self.tree[i]) == Some(!open) {
                let key = self.tree[i].key;
                self.toggle_row(cx, key);
            }
        }
    }

    fn toggle_row(&mut self, cx: &mut Cx, key: u64) {
        if self.tree_of.contains_key(&key) && !row_of(&self.tree, key).is_some_and(Row::is_branch) {
            // closed: it opens; open: it closes
            let open = self.closed_trees.remove(&key);
            if !open { self.closed_trees.insert(key); }
            // it slides open or shut from where it is now
            let to = if open { 1.0 } else { 0.0 };
            self.reveal.entry(key).or_insert((1.0 - to, to)).1 = to;
            self.reveal_frame = cx.new_next_frame();
        } else if !self.collapsed.remove(&key) {
            self.collapsed.insert(key);
        }
        self.view.redraw(cx);
    }

    /// Whether `row`'s children (a branch's rows, a part's feature tree) show.
    fn expanded(&self, row: &Row) -> Option<bool> {
        if row.is_branch() {
            Some(!self.collapsed.contains(&row.key))
        } else if self.tree_of.contains_key(&row.key) {
            Some(!self.closed_trees.contains(&row.key))
        } else {
            None
        }
    }

    fn open_row_menu(&mut self, cx: &mut Cx, scope: &mut Scope, row: &Row, anchor: Rect) {
        if row.kind == RowKind::AnnotationGroup { return; }
        let Some(state) = scope.data.get::<AppState>() else { return };
        if let RowKind::Measurement(index) = row.kind {
            let has = index < state.measurements.len() && !state.slice_blocks_edits() && !state.ui.in_mode(PlateMode::Mechanics);
            let items = vec![
                MenuItem::new(id!(part_rename), "Rename").key(&keymap::shortcut(Key::Rename)).enabled_if(has),
                MenuItem::new(id!(annotation_delete), "Delete").key(&keymap::shortcut(Key::Delete)).enabled_if(has),
            ];
            self.context_objects.clear();
            self.context_row = Some(row.key);
            self.select_row(cx, scope, row, false);
            open_menu(cx, PART_MENU, items, anchor, MenuPlace::At);
            return;
        }
        let selected: HashSet<_> = selected_parts(state).into_iter().collect();
        let selected_row = row.parts.iter().all(|i| selected.contains(i));
        self.context_objects = if selected_row {
            selected_parts(state).into_iter().map(|i| state.plate.parts[i].object.clone()).collect()
        } else {
            row.parts.iter().filter_map(|i| state.plate.parts.get(*i)).map(|p| p.object.clone()).collect()
        };
        let has = !self.context_objects.is_empty() && !state.ui.in_mode(PlateMode::Mechanics);
        let mut items = part_menu(state, &self.context_objects, has);
        items.push(MenuItem::sep());
        items.push(MenuItem::new(id!(part_rename), "Rename").key(&keymap::shortcut(Key::Rename)).enabled_if(has && !state.slice_blocks_edits()));
        if !selected_row { self.select_row(cx, scope, row, false); }
        else { self.focus_row(cx, scope, row.key); }
        self.context_row = Some(row.key);
        open_menu(cx, PART_MENU, items, anchor, MenuPlace::At);
    }

    fn forget_measurement_targets(&mut self) {
        if matches!(self.rename, Some((_, RenameTarget::Measurement(_), _))) {
            self.rename = None;
            self.rename_focus = false;
        }
        let measurement = |key| row_of(&self.tree, key).is_some_and(|row| matches!(row.kind, RowKind::Measurement(_)));
        if self.context_row.is_some_and(measurement) { self.context_row = None; }
        if self.focused.is_some_and(measurement) { self.focused = None; }
    }

    fn sync_tree(&mut self, cx: &mut Cx, state: &AppState) {
        if self.published_measures != Some(state.measures_structure) {
            if self.published_measures.is_some() {
                self.forget_measurement_targets();
                cx.a11y.retire_parts(self.widget_uid().0);
                self.redraw(cx);
            }
            self.published_measures = Some(state.measures_structure);
        }
        // Compare just the displayed metadata, never clone points/normals per frame.
        // Measurement edits can arrive without a change to the plate's revision.
        let measurements_changed = self.measurement_labels.len() != state.measurements.len()
            || self.measurement_labels.iter().zip(&state.measurements).any(|((name, label, kind), m)| {
                name != &m.name || label != &m.label || *kind != m.kind
            });
        if self.revision == Some(state.plate.revision) && !measurements_changed { return; }
        self.display_revision = None;
        self.tree = tree_rows(&state.plate, &[measurement_group(&state.measurements)]);
        self.row_filter.forget();
        self.tree_of.clear();
        self.lone_parts.clear();
        self.lone_parts.extend(self.tree.iter().enumerate().filter(|(_, r)| {
            r.kind == RowKind::Part && !r.parent.and_then(|k| row_of(&self.tree, k)).is_some_and(|p| p.kind == RowKind::Object)
        }).map(|(i, _)| i));
        self.revision = Some(state.plate.revision);
        if measurements_changed {
            self.measurement_labels = state.measurements.iter().map(|m| (m.name.clone(), m.label.clone(), m.kind)).collect();
        }
        let keys: HashSet<_> = self.tree.iter().map(|r| r.key).collect();
        self.collapsed.retain(|key| keys.contains(key));
        // (a part whose tree is being read again keeps it closed: kept while its row stays)
        self.closed_trees.retain(|key| keys.contains(key));
        if self.rename.as_ref().is_some_and(|(key, _, _)| !keys.contains(key)) { self.rename = None; }
        if self.focused.is_some_and(|key| !keys.contains(&key)) { self.focused = None; }
    }

    /// Bring `tree_of` up to date: a part's feature tree is its instance's, when that instance has
    /// rows (programs are read again without a new plate revision). O(parts).
    fn sync_feature_trees(&mut self, state: &AppState) {
        for &i in &self.lone_parts {
            let row = &self.tree[i];
            let instance = state.plate.parts.get(row.rename).and_then(|p| p.object.split_once('/')).map(|(instance, _)| instance).filter(|&instance| {
                if instance == state.source.instance { !state.source.features.is_empty() } else { state.source.trees.get(instance).is_some_and(|t| !t.rows.is_empty()) }
            });
            match instance {
                Some(instance) if self.tree_of.get(&row.key).is_some_and(|i| i == instance) => {}
                Some(instance) => { self.tree_of.insert(row.key, instance.to_string()); }
                None => { self.tree_of.remove(&row.key); }
            }
        }
    }

    /// The rows this frame lists, and the feature trees open under them. A row to reveal is unfolded
    /// to, and a filter that hides it is cleared.
    fn list_items(&mut self, cx: &mut Cx, state: &AppState, reveal_target: Option<&RevealTarget>) {
        if let Some(target) = reveal_target {
            let mut anc = self.tree[target.tree_idx].parent;
            while let Some(k) = anc {
                self.collapsed.remove(&k);
                anc = row_of(&self.tree, k).and_then(|r| r.parent);
            }
            if target.feature.is_some() {
                let key = self.tree[target.tree_idx].key;
                self.closed_trees.remove(&key);
                self.reveal.remove(&key);
            }
            self.focused = Some(self.tree[target.tree_idx].key);
        }
        self.order.clear();
        if self.filter.trim().is_empty() {
            self.order.extend(self.tree.iter().enumerate().filter(|(_, r)| !folded(&self.tree, &self.collapsed, r)).map(|(i, _)| i));
        } else {
            self.order.extend_from_slice(self.row_filter.rows(&self.tree, &self.filter));
            if let Some(target) = reveal_target {
                if !self.order.contains(&target.tree_idx) {
                    self.filter.clear();
                    if self.is_sidebar {
                        self.filter_cleared = true;
                        cx.redraw_all();
                    } else {
                        self.view.text_input(cx, ids!(tools.filter.row.input)).set_text(cx, "");
                    }
                    self.order.clear();
                    self.order.extend(self.tree.iter().enumerate().filter(|(_, r)| !folded(&self.tree, &self.collapsed, r)).map(|(i, _)| i));
                }
            }
        }
        self.sync_feature_trees(state);
        self.reveal.retain(|key, _| self.tree_of.contains_key(key));
        self.items.clear();
        for &i in &self.order {
            self.items.push((i, false));
            let key = self.tree[i].key;
            let open = self.tree_of.contains_key(&key) && !self.closed_trees.contains(&key);
            if open || self.reveal.get(&key).is_some_and(|(now, _)| *now > 0.0) { self.items.push((i, true)); }
        }
    }

    /// What each row shows, read again when the plate or the print changed. O(rows).
    fn sync_rows(&mut self, cx: &mut Cx, state: &AppState) {
        let parts = &state.plate.parts;
        let show_issues = state.print_mode();
        let revision = ((state.plate.revision, state.field_loop_marks, show_issues), state.print.revision);
        if self.display_revision.is_none_or(|r| r.0 != revision.0) {
            self.rows = self.tree.iter().map(|row| {
                if !row.is_part() {
                    return RowDisplay {
                        size: row.detail.clone(),
                        selected: row.annotation_selected(state),
                        ..Default::default()
                    };
                }
                let p = &parts[row.rename];
                let [r, g, b] = crate::ui::popover::display_rgb([p.color[0], p.color[1], p.color[2]]);
                let mixed = row.parts.iter().any(|i| parts[*i].engine != p.engine);
                // Clay that lost its face is said on its part's row, like a part that cannot print.
                let reanchor = row.parts.iter().any(|i| parts[*i].needs_reanchor());
                let unprintable = row.parts.iter().any(|i| parts[*i].blocking || !parts[*i].issues.is_empty());
                RowDisplay {
                    size: row.detail_text(&state.plate),
                    selected: false,
                    // Printability issues hide while modelling; clay that lost its face shows in every mode.
                    issue: (show_issues && unprintable) || reanchor,
                    warn_tip: if reanchor { PlatePart::REANCHOR_NOTICE } else { "Has printability issues" },
                    excluded: row.excluded(&state.plate),
                    eye: row.eye_state(&state.plate),
                    color: [r, g, b, 1.0],
                    slot: String::new(),
                    tip: String::new(),
                    engine: if mixed { "Mixed" } else { p.engine.label() },
                    engine_tip: if mixed { "Its bodies are built by different engines: each body's pill names its own" } else { p.engine.tip() },
                    rect: None,
                    area: Area::Empty,
                }
            }).collect();
            self.view.view(cx, ids!(empty)).set_visible(cx, self.tree.is_empty());
            let issues = parts.iter().filter(|p| (show_issues && (p.blocking || !p.issues.is_empty())) || p.needs_reanchor()).count();
            let mut totals = format!("{} part{}", parts.len(), if parts.len() == 1 { "" } else { "s" });
            if issues > 0 { totals.push_str(&format!(" · {issues} with issues")); }
            if !state.plate.machine.is_empty() { totals.push_str(&format!(" · {}", state.plate.machine)); }
            self.view.label(cx, ids!(footer.totals)).set_text(cx, &totals);
        }
        if self.display_revision != Some(revision) {
            self.display_revision = Some(revision);
            for (row, shown) in self.tree.iter().zip(&mut self.rows) {
                if !row.is_part() { continue; }
                let p = &parts[row.rename];
                let slot = if row.parts.iter().all(|i| parts[*i].print_color == p.print_color) {
                    state.print.colors.row(&p.print_color).and_then(|r| r.pos).map_or_else(String::new, |pos| crate::print::colours::head_mark(&state.print.colors.layout.heads[pos.head]))
                } else { "-".into() };
                if shown.slot != slot {
                    shown.slot.clear();
                    shown.slot.push_str(&slot);
                }
                shown.tip = if slot == "-" {
                    "Its bodies print in more than one colour: see each in the Part panel's Colours".to_string()
                } else {
                    // its colour, then the nozzle and tray it prints from
                    colour_tip(state, &p.print_color)
                };
            }
        }
        // A feature picked in a part's open tree is what is selected: its part's row does not show
        // it too (folded, the part's row is all that can show it).
        let feature_picked = state.source.selected.is_some();
        for (row, shown) in self.tree.iter().zip(&mut self.rows) {
            shown.selected = if row.is_part() {
                let in_tree = feature_picked && !self.closed_trees.contains(&row.key) && self.tree_of.get(&row.key).is_some_and(|i| *i == state.source.instance);
                !in_tree && row.parts.iter().all(|i| parts[*i].element.is_some_and(|e| state.scene_state.selection.contains(e)))
            } else {
                row.annotation_selected(state)
            };
            shown.rect = None;
            shown.area = Area::Empty;
        }
    }

    /// Where each listed item starts and how tall it is. Returns the height of them all.
    fn measure_items(&mut self, cx: &mut Cx, state: &AppState, snap_tree_idx: Option<usize>) -> f64 {
        let (mut item_y, mut item_h) = (std::mem::take(&mut self.item_y), std::mem::take(&mut self.item_h));
        item_y.clear();
        item_h.clear();
        let list = self.view.portal_list(cx, ids!(list));
        let mut h = 0.0;
        for (pos, &(i, is_tree)) in self.items.iter().enumerate() {
            item_y.push(h);
            let ih = if is_tree {
                let key = self.tree[i].key;
                let open = self.reveal.get(&key).map_or(if self.closed_trees.contains(&key) { 0.0 } else { 1.0 }, |(now, _)| *now);
                if let Some(instance) = self.tree_of.get(&key) {
                    if snap_tree_idx == Some(i) {
                        if let Some((_, item)) = list.get_item(pos) {
                            if let Some(mut t) = item.borrow_mut::<crate::ui::code::FabFeatureTree>() {
                                t.snap_folds();
                            }
                        }
                        crate::ui::code::feature_tree_height(state, instance, open)
                    } else {
                        let live = list.get_item(pos)
                            .and_then(|(_, item)| item.borrow::<crate::ui::code::FabFeatureTree>().filter(|t| t.instance.as_deref() == Some(instance.as_str())).map(|t| t.current_height(state, instance, open)));
                        live.unwrap_or_else(|| crate::ui::code::feature_tree_height(state, instance, open))
                    }
                } else {
                    0.0
                }
            } else {
                34.0
            };
            item_h.push(ih);
            h += ih;
        }
        (self.item_y, self.item_h) = (item_y, item_h);
        h
    }

    /// The item to reveal, its top and height in the list, and its indent.
    fn reveal_place(&self, state: &AppState, target: &RevealTarget) -> Option<(usize, f64, f64, f64)> {
        if let Some((inst, feat_id)) = &target.feature {
            if let (Some(pos), Some((feat_y, feat_indent, feat_h))) = (
                self.items.iter().position(|&(i, is_tree)| i == target.tree_idx && is_tree),
                crate::ui::code::feature_row_layout(state, inst, feat_id),
            ) {
                let part_indent = 10.0 + TREE_STEP * depth(&self.tree, &self.tree[target.tree_idx]) as f64 + 14.0;
                return Some((pos, self.item_y[pos] + feat_y, feat_h, 4.0 + 6.0 + part_indent + feat_indent));
            }
        }
        let pos = self.items.iter().position(|&(i, is_tree)| i == target.tree_idx && !is_tree)?;
        let indent_x = 6.0 + TREE_STEP * depth(&self.tree, &self.tree[target.tree_idx]) as f64;
        Some((pos, self.item_y[pos], self.item_h[pos], indent_x))
    }

    /// Fit the sidebar's card to its list, or on its way as it folds or opens. Returns the height it
    /// is heading for.
    fn fold_sidebar(&mut self, cx: &mut Cx2d, minimized: bool, total_h: f64) -> f64 {
        if self.sidebar_minimized.is_some_and(|m| m != minimized) {
            self.sidebar_fold = Some((std::time::Instant::now(), !minimized));
        }
        self.sidebar_minimized = Some(minimized);
        let desired_h = total_h;
        const LIST_PAD_V: f64 = crate::ui::widgets::PANEL_TOP + 4.0;
        let max_h = (if self.sidebar_max_h > 0.0 { self.sidebar_max_h } else { 320.0 } - 48.0).max(68.0);
        let target_h = if self.tree.is_empty() { 0.0 } else { (desired_h + LIST_PAD_V).clamp(34.0 + LIST_PAD_V, max_h).round() };
        let (show_empty, show_list, list_h) = match self.sidebar_fold {
            Some((since, opening)) => {
                let f = (since.elapsed().as_secs_f64() / FOLD_TIME).clamp(0.0, 1.0);
                let eased = f * f * (3.0 - 2.0 * f);
                let k = if opening { eased } else { 1.0 - eased };
                let base = if opening { target_h } else { self.sidebar_last_h.max(target_h) };
                if f >= 1.0 {
                    self.sidebar_fold = None;
                    (!minimized && self.tree.is_empty(), !minimized && !self.tree.is_empty(), target_h)
                } else {
                    self.sidebar_next_frame = cx.new_next_frame();
                    (false, !self.tree.is_empty(), (base * k).round().max(0.0))
                }
            }
            None => (!minimized && self.tree.is_empty(), !minimized && !self.tree.is_empty(), target_h),
        };
        if !minimized && self.sidebar_fold.is_none() {
            self.sidebar_last_h = target_h;
        }
        self.view.view(cx, ids!(empty)).set_visible(cx, show_empty);
        let list_wrap = self.view.view(cx, ids!(list_wrap));
        list_wrap.set_visible(cx, show_list);
        if let Some(mut lw) = list_wrap.borrow_mut() {
            lw.walk.height = Size::Fixed(list_h);
        }
        self.view.view(cx, ids!(footer)).set_visible(cx, false);
        target_h
    }

    /// Scroll the list to an item to reveal it: glided to when it is not in place yet, at once in a
    /// list not drawn before.
    fn scroll_to(&mut self, cx: &mut Cx2d, list_ref: &PortalListRef, (target_pos, target_top, target_h, indent_x): (usize, f64, f64, f64), effective_vh: f64, max_scroll_y: f64) {
        let lead = ((effective_vh - target_h) * 0.30).max(0.0);
        let to_y = (target_top - lead).clamp(0.0, max_scroll_y);
        let cur_first = list_ref.first_id();
        let cur_scroll = list_ref.scroll_position();
        let from_y = (self.item_y.get(cur_first).copied().unwrap_or(0.0) - cur_scroll).clamp(0.0, max_scroll_y);
        self.pending_reveal_x = Some((target_pos, indent_x));
        if (to_y - from_y).abs() <= 0.5 || !self.had_drawn_list {
            self.reveal_scroll = None;
            self.pending_scroll_y = Some(to_y);
        } else {
            self.reveal_scroll = Some(RevealScroll {
                from_y,
                to_y,
                x: None,
                elapsed: 0.0,
                last_time: None,
            });
            self.reveal_scroll_frame = cx.new_next_frame();
        }
    }

    /// A part's feature tree, under its text. Returns its width.
    fn draw_feature_tree(&mut self, cx: &mut Cx2d, scope: &mut Scope, item: &WidgetRef, i: usize, snap: bool) -> f64 {
        // under its part's text: the row's indent, past the swatch
        let indent = 10.0 + TREE_STEP * depth(&self.tree, &self.tree[i]) as f64 + 14.0;
        let key = self.tree[i].key;
        let open = self.reveal.get(&key).map_or(if self.closed_trees.contains(&key) { 0.0 } else { 1.0 }, |(now, _)| *now);
        if let (Some(instance), Some(mut t)) = (self.tree_of.get(&key), item.borrow_mut::<crate::ui::code::FabFeatureTree>()) {
            t.show_instance(instance, indent, open);
            if snap {
                t.snap_folds();
            }
            t.set_scroll_x(self.scroll_x);
        }
        item.draw_all(cx, scope);
        if let Some(t) = item.borrow::<crate::ui::code::FabFeatureTree>() {
            let w = t.max_content_width();
            self.item_widths.insert((key, true), w);
            return w;
        }
        0.0
    }

    /// A row. Returns the width its text needs.
    fn draw_row(&mut self, cx: &mut Cx2d, item: &WidgetRef, i: usize) -> f64 {
                let (row, shown) = (&self.tree[i], &mut self.rows[i]);
                        let sel = if shown.selected { 1.0 } else { 0.0 };
                let indent = 6.0 + TREE_STEP * depth(&self.tree, row) as f64;
                if let Some(mut view) = item.as_view().borrow_mut() {
                    view.draw_bg.set_dyn_instance(cx, id!(selected), &[sel]);
                }
                if let Some(mut clip) = item.view(cx, ids!(content_clip)).borrow_mut() {
                    clip.layout.padding.left = indent;
                    clip.layout.scroll = dvec2(self.scroll_x, 0.0);
                }
                let open = if row.is_branch() { Some(!self.collapsed.contains(&row.key)) } else if self.tree_of.contains_key(&row.key) { Some(!self.closed_trees.contains(&row.key)) } else { None };
                item.widget(cx, ids!(branch)).set_visible(cx, open == Some(false));
                item.widget(cx, ids!(branch_open)).set_visible(cx, open == Some(true));
                item.view(cx, ids!(linked)).set_visible(cx, row.is_part() && linked(&self.tree, row));
                let [r, g, b, _] = shown.color;
                let sw = item.view(cx, ids!(swatch));
                sw.set_visible(cx, row.is_part());
                if let Some(mut sw) = sw.borrow_mut() {
                    sw.draw_bg.set_dyn_instance(cx, id!(color), &[r, g, b, 1.0]);
                }
                item.label(cx, ids!(swatch.slot)).set_text(cx, &shown.slot);
                let engine_tip_w = item.widget(cx, ids!(text.title.title_row.engine_tip));
                engine_tip_w.set_visible(cx, row.is_part() && !shown.engine.is_empty());
                item.label(cx, ids!(text.title.title_row.engine_tip.engine)).set_text(cx, shown.engine);
                if let Some(mut tip) = engine_tip_w.borrow_mut::<makepad_widgets_core::tip::Tip>() {
                    if tip.text != shown.engine_tip { tip.text = shown.engine_tip.to_string(); }
                }
                if let Some(mut tip) = item.widget(cx, ids!(swatch_tip)).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                    tip.text.clone_from(&shown.tip);
                }
                let alpha = if shown.excluded { 0.4 } else { 1.0 };
                for path in [
            ids!(text.title.title_row.name).as_slice(),
            ids!(text.title.title_row.engine_tip.engine).as_slice(),
            ids!(text.size).as_slice(),
        ] {
                    if let Some(mut label) = item.label(cx, path).borrow_mut() {
                        label.draw_text.set_dyn_instance(cx, id!(row_alpha), &[alpha]);
                    }
                }
                item.label(cx, ids!(text.title.title_row.name)).set_text(cx, &row.name);
                item.label(cx, ids!(text.size)).set_text(cx, &shown.size);
                let warn_tip_w = item.widget(cx, ids!(warn_tip));
                warn_tip_w.set_visible(cx, shown.issue);
                if let Some(mut tip) = warn_tip_w.borrow_mut::<makepad_widgets_core::tip::Tip>() {
                    if tip.text != shown.warn_tip { tip.text = shown.warn_tip.to_string(); }
                }
                item.widget(cx, ids!(eye)).set_visible(cx, shown.eye == Some(true));
                item.widget(cx, ids!(eye_off)).set_visible(cx, shown.eye == Some(false));
                let renaming = self.rename.as_ref().is_some_and(|(key, _, _)| *key == row.key);
                item.widget(cx, ids!(text.title.title_row)).set_visible(cx, !renaming);
                if renaming {
                    let input = item.widget(cx, ids!(text.rename));
                    crate::ui::print_settings::name_control(cx, &input, row.rename_label(), "text_field");
                }
                item.widget(cx, ids!(text.rename)).set_visible(cx, renaming);
                let focus = renaming && self.rename_focus;
                if focus {
                    let input = item.text_input(cx, ids!(text.rename));
                    input.set_text(cx, &self.rename.as_ref().unwrap().2);
                }
                item.draw_all(cx, &mut Scope::empty());
                if focus {
                    let input = item.text_input(cx, ids!(text.rename));
                    input.set_key_focus(cx);
                    if let Some(mut input) = input.borrow_mut() { input.select_all(cx); }
                    self.rename_focus = false;
                }
                let row_rect = item.area().rect(cx);
                let clip_rect = item.view(cx, ids!(content_clip)).area().rect(cx);
                let text_rect = item.view(cx, ids!(content_clip.text)).area().rect(cx);
                let mut needed_w = 0.0;
        if row_rect.size.x > 0.0 && text_rect.size.x > 0.0 {
                    let right_reserved = ((row_rect.pos.x + row_rect.size.x) - (clip_rect.pos.x + clip_rect.size.x)).max(0.0);
                    let raw_end = (text_rect.pos.x + text_rect.size.x + self.scroll_x) - row_rect.pos.x;
                    needed_w = raw_end + right_reserved + 8.0;
                    self.item_widths.insert((row.key, false), needed_w);
                        }
                shown.rect = Some(row_rect);
                shown.area = item.area();
        needed_w
    }

    /// The list scrolled down: a shadow along its top, under the toolbar; and when content
    /// overflows horizontally, an overlay scrollbar along its bottom edge.
    fn draw_scroll_edges(&mut self, cx: &mut Cx2d, content_w: f64, total_h: f64) {
        let list = self.view.portal_list(cx, ids!(list));
        let list_rect = list.area().rect(cx);
        let (first_id, first_scroll) = (list.first_id(), list.scroll_position());
        crate::ui::widgets::draw_scroll_shade(cx, &mut self.draw_shade, list_rect, first_id, first_scroll);
        self.can_scroll_y = total_h > list_rect.size.y + 0.5 || first_id > 0 || first_scroll > 0.5;
        if list_rect.size.x > 0.0 && list_rect.size.y > 0.0 {
            let before_x = self.scroll_x_bar.get_scroll_pos();
            cx.begin_turtle(Walk::abs_rect(list_rect), Layout::default());
            let clamped_x = self.scroll_x_bar.draw_scroll_bar(
                cx,
                ScrollAxis::Horizontal,
                list_rect,
                dvec2(content_w, if self.can_scroll_y { total_h.max(list_rect.size.y + 1.0) } else { list_rect.size.y }),
            );
            cx.end_turtle();
            if content_w <= list_rect.size.x + 0.5 {
                if self.scroll_x != 0.0 {
                    self.scroll_x = 0.0;
                    self.view.redraw(cx);
                }
            } else if (clamped_x - before_x).abs() > 0.01 {
                self.scroll_x = clamped_x;
                self.view.redraw(cx);
            }
            if let Some((target_pos, indent_x)) = self.pending_reveal_x {
                if self.visible_rows.contains(&target_pos) || self.reveal_scroll.is_none() {
                    self.pending_reveal_x = None;
                    let max_x = (content_w - list_rect.size.x).max(0.0);
                    let visible_text_w = (list_rect.size.x - 64.0).max(40.0);
                    let target_x = if indent_x < self.scroll_x + 8.0 {
                        Some((indent_x - 8.0).clamp(0.0, max_x))
                    } else if indent_x + 96.0 > self.scroll_x + visible_text_w {
                        Some((indent_x - 20.0).clamp(0.0, max_x))
                    } else {
                        None
                    };
                    if let Some(tx) = target_x.filter(|tx| (*tx - self.scroll_x).abs() > 0.5) {
                        if let Some(anim) = &mut self.reveal_scroll {
                            anim.x = Some((self.scroll_x, tx));
                        } else {
                            let cur_y = self.item_y.get(first_id).copied().unwrap_or(0.0) - first_scroll;
                            self.reveal_scroll = Some(RevealScroll {
                                from_y: cur_y,
                                to_y: cur_y,
                                x: Some((self.scroll_x, tx)),
                                elapsed: 0.0,
                                last_time: None,
                            });
                            self.reveal_scroll_frame = cx.new_next_frame();
                        }
                    }
                }
            }
        }
    }
}

impl ScriptHook for FabPartsPanel {
    fn on_after_apply(&mut self, _vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        if !apply.is_eval() {
            self.revision = None;
            self.display_revision = None;
        }
    }
}

impl Widget for FabPartsPanel {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Tree;
        makepad_platform::a11y::set_string(&mut node.name, "Parts");
        node.set_size = self.tree.iter().filter(|r| r.parent.is_none()).count() as u32;
        node.states.set(a11y_tree::States::MULTISELECTABLE, true);
    }

    fn semantics_parts(&self, cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        for &i in &self.order {
            let (row, shown) = (&self.tree[i], &self.rows[i]);
            let row_rect = if shown.rect.is_some() && shown.area.is_valid(cx) {
                shown.area.rect(cx)
            } else {
                shown.rect.unwrap_or_default()
            };
            let mut node = a11y_tree::Node {
                role: a11y_tree::Role::TreeItem,
                bounds: makepad_platform::a11y::semantic_rect(row_rect),
                level: depth(&self.tree, row) + 1,
                pos_in_set: row.pos_in_set,
                set_size: row.set_size,
                actions: a11y_tree::Actions::PRESS | a11y_tree::Actions::FOCUS,
                ..Default::default()
            };
            makepad_platform::a11y::set_string(&mut node.name, &row.name);
            let mut description = shown.size.clone();
            if row.is_part() && row.kind != RowKind::Script && linked(&self.tree, row) { description.push_str(", linked instance"); }
            if shown.issue { description.push_str(if shown.warn_tip == PlatePart::REANCHOR_NOTICE { ", sculpt anchor needs reattachment" } else { ", has printability issues" }); }
            if shown.excluded { description.push_str(", excluded from print"); }
            makepad_platform::a11y::set_string(&mut node.description, &description);
            node.states = a11y_tree::States::FOCUSABLE;
            if row.kind != RowKind::AnnotationGroup {
                node.actions = node.actions | a11y_tree::Actions::SELECT | a11y_tree::Actions::SHOW_MENU;
                node.states.set(a11y_tree::States::SELECTABLE, true);
            }
            if row.is_part() { node.actions = node.actions | a11y_tree::Actions::ADD_SELECTION; }
            node.states.set(a11y_tree::States::SELECTED, shown.selected);
            node.states.set(a11y_tree::States::FOCUSED, self.focused == Some(row.key) && cx.keyboard.key_focus() == self.view.area());
            node.states.set(a11y_tree::States::OFFSCREEN, shown.rect.is_none());
            if let Some(open) = self.expanded(row) {
                node.actions = node.actions | a11y_tree::Actions::EXPAND | a11y_tree::Actions::COLLAPSE;
                node.states.set(a11y_tree::States::EXPANDED, open);
                node.states.set(a11y_tree::States::COLLAPSED, !open);
            }
            out.push((row.key, row.parent, node));
        }
    }

    fn semantics_part_area(&self, key: u64) -> Area {
        // a drawn row: one the list scrolled past an edge is offscreen
        self.visible_rows.iter().filter_map(|&pos| self.items.get(pos)).filter(|(_, tree)| !tree).find(|(i, _)| self.tree[*i].key == key).map_or(Area::Empty, |(i, _)| self.rows[*i].area)
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        let Some(key) = cx.a11y.action_part_key(request.node) else { return ActionResult::Unhandled };
        match request.action {
            Actions::TOGGLE => return ActionResult::Unsupported,
            Actions::SELECT | Actions::PRESS | Actions::ADD_SELECTION | Actions::FOCUS |
            Actions::SHOW_MENU | Actions::EXPAND | Actions::COLLAPSE => {}
            _ => return ActionResult::Unhandled,
        }
        let Some(i) = self.order.iter().copied().find(|i| self.tree[*i].key == key) else { return ActionResult::Unsupported };
        let row = self.tree[i].clone();
        if matches!(row.kind, RowKind::Measurement(_)) {
            if matches!(request.action, Actions::EXPAND | Actions::COLLAPSE) { return ActionResult::Unhandled; }
            if !scope.data.get::<AppState>().is_some_and(|s| self.published_measures == Some(s.measures_structure)) {
                return ActionResult::Unsupported;
            }
        }
        if row.kind == RowKind::AnnotationGroup {
            if request.action == Actions::SELECT { return ActionResult::Unsupported; }
            if request.action == Actions::SHOW_MENU { return ActionResult::Unhandled; }
        }
        if request.action == Actions::SELECT || request.action == Actions::PRESS || request.action == Actions::ADD_SELECTION {
            self.select_row(cx, scope, &row, request.action == Actions::ADD_SELECTION);
        } else if request.action == Actions::FOCUS {
            self.focus_row(cx, scope, key);
        } else if request.action == Actions::SHOW_MENU {
            let anchor = if self.rows[i].rect.is_some() && self.rows[i].area.is_valid(cx) {
                self.rows[i].area.rect(cx)
            } else {
                self.rows[i].rect.unwrap_or_default()
            };
            self.open_row_menu(cx, scope, &row, anchor);
        } else if self.expanded(&row).is_some() && (request.action == Actions::EXPAND || request.action == Actions::COLLAPSE) {
            if self.expanded(&row) != Some(request.action == Actions::EXPAND) { self.toggle_row(cx, key); }
        } else {
            return ActionResult::Unhandled;
        }
        ActionResult::Handled
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.sidebar_next_frame.is_event(event).is_some() {
            self.view.redraw(cx);
        }
        let active = scope.data.get::<AppState>().is_none_or(|state| {
            if self.is_sidebar {
                !held_events::in_hidden_subtree(cx) && state.ui.parts_side_shown
            } else {
                state.ui.on_screen(crate::ui::editors::Editor::Parts)
            }
        });
        if !active {
            self.reveal_scroll = None;
            self.pending_scroll_y = None;
            self.pending_reveal_x = None;
            return;
        }
        let stale_measures = scope.data.get::<AppState>().is_some_and(|s| self.published_measures != Some(s.measures_structure));
        if stale_measures { self.forget_measurement_targets(); }
        let list_area = self.view.portal_list(cx, ids!(list)).area();
        // Horizontal scrollbar thumb/hover/bounce/flick/smooth-scroll handling runs before row hits
        // so dragging the horizontal thumb never clicks the row underneath it.
        let mut bar_scrolled = None;
        self.scroll_x_bar.handle_event_with(cx, event, &mut |_cx, action| {
            if let ScrollBarAction::Scroll { scroll_pos, .. } = action {
                bar_scrolled = Some(scroll_pos);
            }
        });
        if let Some(x) = bar_scrolled {
            self.scroll_x = x;
            self.view.redraw(cx);
        }
        if let Event::MouseDown(me) = event {
            if list_area.clipped_rect(cx).contains(me.abs) {
                self.reveal_scroll = None;
                self.pending_scroll_y = None;
                self.pending_reveal_x = None;
                if self.scroll_x_bar.is_motion_live(me.time) {
                    self.scroll_x_bar.stop_fling(me.time);
                }
            }
        }
        let mut scroll_handled = false;
        if let Event::Scroll(se) = event {
            let is_over = cx.is_scrolling_allowed_within(&list_area) && list_area.clipped_rect(cx).contains(se.abs);
            let can_x = self.scroll_x_bar.get_scroll_view_total() > self.scroll_x_bar.get_scroll_view_visible() + 0.5;
            if is_over || self.hscroll_snap.active {
                if se.scroll != Vec2d::default() {
                    self.reveal_scroll = None;
                    self.pending_scroll_y = None;
                    self.pending_reveal_x = None;
                }
                scroll_handled = true;
                // Claim both scroll axes on the same `list_area` on the first non-zero trackpad
                // movement so `CxScrollLatch` treats X+Y as one unified 2D scroller (allowing our
                // soft axis-snapper to break out cleanly into Free 2D within the same gesture).
                if is_over && se.scroll != Vec2d::default() && matches!(se.phase, ScrollPhase::Began | ScrollPhase::Changed) {
                    let _ = cx.is_scroll_owner(se, list_area, Vec2Index::Y, true);
                    if can_x {
                        let _ = cx.is_scroll_owner(se, list_area, Vec2Index::X, true);
                    } else {
                        se.handled_x.set(true);
                    }
                }
                let out = self.hscroll_snap.filter(se.phase, se.scroll, can_x, self.can_scroll_y);
                let phase_control = matches!(se.phase, ScrollPhase::Ended | ScrollPhase::MomentumEnded | ScrollPhase::Touched);
                if out.y != 0.0 || phase_control {
                    let mut y_se = se.clone();
                    y_se.scroll = dvec2(0.0, out.y);
                    y_se.handled_y.set(false);
                    self.view.handle_event(cx, &Event::Scroll(y_se), scope);
                }
                if can_x && (out.x != 0.0 || phase_control) {
                    let mut x_se = se.clone();
                    x_se.scroll = dvec2(out.x, 0.0);
                    x_se.handled_x.set(false);
                    let mut x_moved = None;
                    self.scroll_x_bar.handle_scroll_event(cx, &Event::Scroll(x_se), list_area, &mut |_cx, action| {
                        if let ScrollBarAction::Scroll { scroll_pos, .. } = action {
                            x_moved = Some(scroll_pos);
                        }
                    });
                    if let Some(x) = x_moved {
                        self.scroll_x = x;
                        self.view.redraw(cx);
                    }
                }
                // Soft left-edge snap: when fingers lift just a hair past 0, ease cleanly back to flush left.
                if se.phase == ScrollPhase::Ended && self.scroll_x > 0.0 && self.scroll_x < 4.0 && !self.scroll_x_bar.is_motion_live(se.time) {
                    self.scroll_x_bar.smooth_scroll_to(cx, 0.0);
                }
                if is_over {
                    se.handled_x.set(true);
                    se.handled_y.set(true);
                }
            }
        }
        if !scroll_handled {
            self.view.handle_event(cx, event, scope);
        }
        match event {
            Event::MouseUp(_) => cx.global::<TreeFold>().open = None,
            Event::MouseMove(e) => self.fold_drag(cx, e.abs),
            _ => {}
        }
        if let Event::KeyDown(e) = event {
            if e.key_code == KeyCode::F2 && !e.is_repeat && cx.keyboard.key_focus() == self.view.area() {
                if let Some(row) = self.tree.iter().find(|r| Some(r.key) == self.focused).cloned() {
                    self.begin_rename(cx, scope, &row);
                }
            }
        }
        if let Event::NextFrame(ne) = event {
            if ne.set.contains(&self.reveal_frame) && !self.reveal.is_empty() {
                let dt = self.reveal_last.map_or(0.0, |t| (ne.time - t).clamp(0.0, 0.05));
                self.reveal_last = Some(ne.time);
                let step = dt / crate::ui::code::fold_s();
                for (now, to) in self.reveal.values_mut() {
                    *now = if *to > *now { (*now + step).min(*to) } else { (*now - step).max(*to) };
                }
                // a tree that got where it was going needs no entry (closed_trees says the rest)
                self.reveal.retain(|_, (now, to)| now != to);
                if self.reveal.is_empty() { self.reveal_last = None; } else { self.reveal_frame = cx.new_next_frame(); }
                self.view.redraw(cx);
            }
            if ne.set.contains(&self.reveal_scroll_frame) {
                if let Some(anim) = &mut self.reveal_scroll {
                    let dt = anim.last_time.map_or(1.0 / 60.0, |t| (ne.time - t).clamp(0.0, 0.05));
                    anim.last_time = Some(ne.time);
                    anim.elapsed += dt;
                    let t = (anim.elapsed / REVEAL_SCROLL_SECS).clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - t).powi(3);
                    if (anim.to_y - anim.from_y).abs() > 0.01 {
                        self.pending_scroll_y = Some(anim.from_y + (anim.to_y - anim.from_y) * eased);
                    }
                    if let Some((fx, tx)) = anim.x {
                        let nx = fx + (tx - fx) * eased;
                        self.scroll_x = nx;
                        self.scroll_x_bar.set_scroll_pos_no_action(cx, nx);
                    }
                    if t >= 1.0 {
                        self.reveal_scroll = None;
                    } else {
                        self.reveal_scroll_frame = cx.new_next_frame();
                    }
                    self.view.redraw(cx);
                }
            }
        }
        // An eye's press-time toggle skips the click that ends that press, and only that one: the
        // mark lasts through the release's own actions (`RELEASED`), then goes, so a release
        // that clicks nothing (its button hid as it toggled) leaves no skip behind.
        const RELEASED: u64 = u64::MAX;
        match event {
            Event::Actions(_) => {}
            Event::MouseUp(_) if self.eye_pressed.is_some() => self.eye_pressed = Some(RELEASED),
            _ if self.eye_pressed == Some(RELEASED) => self.eye_pressed = None,
            _ => {}
        }
        let Event::Actions(actions) = event else { return };
        let list = self.view.portal_list(cx, ids!(list));
        for visible in 0..self.visible_rows.len() {
            let pos = self.visible_rows[visible];
            // an open part's tree handles its own events (the list hands them on)
            let Some(&(i, false)) = self.items.get(pos) else { continue };
            if stale_measures && matches!(self.tree[i].kind, RowKind::Measurement(_)) { continue; }
            let key = self.tree[i].key;
            if let Some((_, item)) = list.get_item(pos) {
                let input = item.text_input(cx, ids!(text.rename));
                if self.rename.as_ref().is_some_and(|(key, _, _)| *key == self.tree[i].key) {
                    if input.escaped(actions) {
                        self.rename = None;
                        self.focus_row(cx, scope, key);
                        self.view.redraw(cx);
                    } else if input.returned(actions).is_some() || input.key_focus_lost(actions) {
                        let name = input.text().trim().to_string();
                        if let Some((_, target, old)) = self.rename.take() {
                            if name != old {
                                match target {
                                    RenameTarget::Part(object) if !name.is_empty() => cx.action(PartAction::Rename { object, name }),
                                    RenameTarget::Measurement(index) => cx.action(MeasureAction::Rename(index, name)),
                                    _ => {}
                                }
                            }
                        }
                        if input.returned(actions).is_some() { self.focus_row(cx, scope, key); }
                        self.view.redraw(cx);
                    }
                }
                let fold_pressed = item.button(cx, ids!(branch)).pressed(actions) || item.button(cx, ids!(branch_open)).pressed(actions);
                let fold_clicked = item.button(cx, ids!(branch)).clicked(actions) || item.button(cx, ids!(branch_open)).clicked(actions);
                // a fold toggles as it is pressed (its click after is skipped, as an eye's is)
                if fold_pressed || (fold_clicked && self.eye_pressed.take().is_none()) {
                    if fold_pressed { self.eye_pressed = Some(key); }
                    self.focus_row(cx, scope, key);
                    self.toggle_row(cx, key);
                    // a drag on from the press folds or unfolds the rows it crosses the same way
                    if fold_pressed {
                        let open = self.expanded(&self.tree[i]).unwrap_or(true);
                        TreeFold::start(cx, open, format!("p{key}"));
                    }
                } else if item.button(cx, ids!(eye)).pressed(actions) || item.button(cx, ids!(eye_off)).pressed(actions)
                    || ((item.button(cx, ids!(eye)).clicked(actions) || item.button(cx, ids!(eye_off)).clicked(actions)) && self.eye_pressed.take().is_none())
                {
                    // the eye toggles as it is pressed
                    if item.button(cx, ids!(eye)).pressed(actions) || item.button(cx, ids!(eye_off)).pressed(actions) {
                        self.eye_pressed = Some(key);
                    }
                    if let Some(state) = scope.data.get::<AppState>() {
                        if !state.slice_blocks_edits() && !state.ui.in_mode(PlateMode::Mechanics) {
                            if let Some(action) = self.tree[i].eye_action(&state.plate) { cx.action(action); }
                        }
                    }
                } else if let Some(up) = item.view(cx, ids!(swatch)).finger_up(actions) {
                    if !up.cancelled && up.is_over && !up.is_sweep
                        && up.device.mouse_button().is_none_or(|b| b.is_primary())
                        && (up.abs - up.abs_start).length() < crate::nav::DRAG_THRESHOLD_PT
                    {
                        let row = self.tree[i].clone();
                        let anchor = item.view(cx, ids!(swatch)).area().rect(cx);
                        if let Some(state) = scope.data.get::<AppState>() {
                            self.open_swatch_menu(cx, state, &row, anchor);
                        }
                    }
                } else if let Some(down) = item.as_view().finger_down(actions).filter(|d| d.device.is_primary_hit()) {
                    // a row is picked as it is pressed
                    let row = self.tree[i].clone();
                    self.select_row(cx, scope, &row, down.modifiers.shift || down.modifiers.is_primary());
                    if down.tap_count == 2 { self.begin_rename(cx, scope, &row); }
                } else if let Some(up) = item.as_view().finger_up(actions) {
                    if !up.cancelled && up.is_over && !up.is_sweep
                        && up.device.mouse_button().is_some_and(|b| b.is_secondary())
                        && (up.abs - up.abs_start).length() < crate::nav::DRAG_THRESHOLD_PT
                    {
                        let row = self.tree[i].clone();
                        self.open_row_menu(cx, scope, &row, Rect { pos: up.abs, size: dvec2(0.0, 0.0) });
                    }
                }
            }
        }
        if self.eye_pressed == Some(RELEASED) {
            self.eye_pressed = None;
        }
        if let Some(pick) = menu_picked(actions, SWATCH_TRAY_MENU) {
            let objects = std::mem::take(&mut self.swatch_objects);
            if !objects.is_empty() {
                if let Some(state) = scope.data.get::<AppState>() {
                    if let Some(pos) = crate::print::colours::tray_pick(&state.print.colors, pick) {
                        cx.action(assign_tray(state, objects, pos, Vec::new()));
                    }
                }
            }
        }
        if let Some(pick) = menu_picked(actions, PART_MENU) {
            if pick == id!(part_rename) {
                if let Some(row) = self.tree.iter().find(|r| Some(r.key) == self.context_row).cloned() {
                    self.begin_rename(cx, scope, &row);
                }
            } else if pick == id!(annotation_delete) {
                if let Some(state) = scope.data.get::<AppState>() {
                    if !state.slice_blocks_edits() && !state.ui.in_mode(PlateMode::Mechanics) {
                        if let Some(action) = self.tree.iter().find(|r| Some(r.key) == self.context_row).and_then(|row| row.measurement_action(RowCommand::Delete)) {
                            cx.action(action);
                        }
                    }
                }
            } else if let Some(state) = scope.data.get::<AppState>() {
                part_menu_action(cx, state, &self.context_objects, pick);
            }
        }
        if let Some(text) = self.view.text_input(cx, ids!(tools.filter.row.input)).changed(actions) {
            self.filter = text;
            self.view.redraw(cx);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(state) = scope.data.get::<AppState>() else { return self.view.draw_walk(cx, scope, walk) };
        self.sync_tree(cx, state);
        let minimized = self.is_sidebar && !state.ui.parts_sidebar;
        let reveal_requested = !minimized && self.revealed_rev != state.ui.parts_reveal_rev;
        let reveal_target = if reveal_requested {
            self.revealed_rev = state.ui.parts_reveal_rev;
            self.reveal_target(state)
        } else {
            None
        };
        self.list_items(cx, state, reveal_target.as_ref());
        self.sync_rows(cx, state);
        let snap_tree_idx = reveal_target.as_ref().filter(|t| t.feature.is_some()).map(|t| t.tree_idx);
        let total_h = self.measure_items(cx, state, snap_tree_idx);
        let reveal_place = reveal_target.as_ref().and_then(|target| self.reveal_place(state, target));
        let sidebar_target_h = if self.is_sidebar { self.fold_sidebar(cx, minimized, total_h) } else { 0.0 };
        self.visible_rows.clear();
        let old_area = self.view.area();
        let mut frame_max_w = 0.0_f64;
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let list_ref = step.as_portal_list();
            let viewport_h = cx.turtle().inner_rect().size.y;
            let effective_vh = if self.is_sidebar && self.sidebar_fold.is_some() {
                (sidebar_target_h - (crate::ui::widgets::PANEL_TOP + 16.0)).max(viewport_h).max(34.0)
            } else {
                viewport_h.max(34.0)
            };
            let max_scroll_y = (total_h - effective_vh).max(0.0);
            if let Some(place) = reveal_place {
                self.scroll_to(cx, &list_ref, place, effective_vh, max_scroll_y);
            }
            let apply_y = self.pending_scroll_y.take();
            if apply_y.is_some() || self.reveal_scroll.is_some() {
                list_ref.stop_scrolling();
            }
            let Some(mut list) = list_ref.borrow_mut() else { continue };
            list.set_item_range(cx, 0, self.items.len());
            if let Some(y) = apply_y {
                let y = y.clamp(0.0, max_scroll_y);
                let (first_id, first_scroll) = scroll_y_to_portal_list(y, &self.item_y, &self.item_h);
                list.set_first_id_and_scroll(first_id, first_scroll);
            }
            self.had_drawn_list = true;
            while let Some(pos) = list.next_visible_item(cx) {
                let Some(&(i, tree)) = self.items.get(pos) else { continue };
                self.visible_rows.push(pos);
                let width = if tree {
                    let item = list.item(cx, pos, id!(Features));
                    self.draw_feature_tree(cx, scope, &item, i, snap_tree_idx == Some(i))
                } else {
                    let item = list.item(cx, pos, id!(Row));
                    self.draw_row(cx, &item, i)
                };
                frame_max_w = frame_max_w.max(width);
            }
        }
        self.live_items.clear();
        self.live_items.extend(self.items.iter().map(|&(i, is_tree)| (self.tree[i].key, is_tree)));
        self.item_widths.retain(|k, _| self.live_items.contains(k));
        let content_w = self.item_widths.values().copied().fold(frame_max_w, f64::max);
        if let Some(state) = scope.data.get_mut::<AppState>() {
            state.ui.refresh_plate_keys(old_area, self.view.area());
        }
        if !minimized && (!self.is_sidebar || !self.tree.is_empty()) {
            self.draw_scroll_edges(cx, content_w, total_h);
        }
        DrawStep::done()
    }
}

// ====================================================================// Print colour chips
// ====================================================================
/// A print colour's tooltip: its name and its tray's.
fn colour_tip(state: &AppState, name: &str) -> String {
    let m = &state.print.colors;
    let Some(r) = m.row(name) else { return name.to_string() };
    if r.unassigned() {
        return format!("{}\nNo tray yet: pick one in the part's Colours list; it prints as the first material until then", r.name);
    }
    match &r.tray {
        Some(t) => format!("{}\n{}", r.name, crate::print::colours::tray_tip(t, &m.layout)),
        None => r.name.clone(),
    }
}

fn painted_materials(part: &PlatePart) -> impl Iterator<Item = (&str, [f32; 3])> {
    part.paint.iter().flat_map(|paint| paint.colors.iter().skip(1)).filter_map(|color| {
        let name = color.color.as_deref()?;
        (name != part.print_color).then_some((name, color.rgb))
    })
}

fn base_objects(state: &AppState, part: &PlatePart) -> Vec<String> {
    let mut objects: Vec<_> = selected_parts(state).into_iter().map(|i| state.plate.parts[i].object.clone()).collect();
    if !objects.contains(&part.object) { return vec![part.object.clone()]; }
    objects.sort_unstable();
    objects.dedup();
    objects
}

impl PartPick {
    /// Read the destination again on a press: selection can change before the parent redraws.
    pub(crate) fn matches(&self, state: &AppState, name: &str, base: bool) -> bool {
        let Some(part) = active_part(state).map(|i| &state.plate.parts[i]) else { return false };
        if base { return part.print_color == name && self.objects == base_objects(state, part); }
        self.objects.as_slice() == std::slice::from_ref(&part.object) && !self.paint.is_empty()
            && painted_materials(part).filter(|(n, _)| *n == name).map(|(_, rgb)| rgb).eq(self.paint.iter().copied())
    }
}

/// The print colours a part prints with, as the palette has them: its own (its `color:`)
/// first, then each painted one (fills and strokes) once, with the painted materials (colour
/// values) that print in it. A painted material without a colour of its own prints in the
/// part's and moves with it.
pub(crate) fn part_colours(m: &crate::print::colours::Mapping, p: &PlatePart) -> Vec<(crate::print::colours::Row, Vec<[f32; 3]>)> {
    let mut colours: Vec<(String, Vec<[f32; 3]>)> = vec![(p.print_color.clone(), Vec::new())];
    for (name, rgb) in painted_materials(p) {
        match colours.iter_mut().find(|(n, _)| n == name) {
            Some((_, rgbs)) => rgbs.push(rgb),
            None => colours.push((name.to_owned(), vec![rgb])),
        }
    }
    colours.into_iter().filter_map(|(n, rgbs)| m.row(&n).map(|r| (r.clone(), rgbs))).collect()
}

/// The Part panel's Colours list: one [`FabColorLink`] row per colour the part prints with
/// ([`part_colours`]), base first; each row's slot is the dropdown that picks its tray.
#[derive(Script, WidgetRegister, WidgetRef)]
pub struct FabColorRows {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[layout] layout: Layout,
    #[rust] template: Option<ScriptObjectRef>,
    #[rust] rows: ColorLinkRows,
    #[rust] area: Area,
}

impl ScriptHook for FabColorRows {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, apply: &Apply, _scope: &mut Scope, value: ScriptValue) {
        if !apply.is_eval() {
            if let Some(obj) = value.as_object() {
                vm.vec_with(obj, |vm, vec| {
                    for kv in vec {
                        if kv.key.as_id() == Some(id!(Row)) {
                            if let Some(row) = kv.value.as_object() { self.template = Some(vm.new_object_ref(row)); }
                        }
                    }
                });
            }
        }
        if apply.is_reload() { self.rows.sync(vm.cx_mut(), self.uid, None, std::iter::empty()); }
    }
}

impl WidgetNode for FabColorRows {
    fn widget_uid(&self) -> WidgetUid { self.uid }
    fn walk(&mut self, _: &mut Cx) -> Walk { self.walk }
    fn area(&self) -> Area { self.area }
    fn redraw(&mut self, cx: &mut Cx) { self.area.redraw(cx); }
    fn children(&self, visit: &mut dyn FnMut(LiveId, WidgetRef)) { self.rows.children(visit); }
}

impl Widget for FabColorRows {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::List;
        makepad_platform::a11y::set_string(&mut node.name, "Part colours");
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        for row in self.rows.iter() { row.handle_event(cx, event, scope); }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let (colours, base, object, objects) = match scope.data.get::<AppState>().and_then(|state| Some((state, active_part(state)?))) {
            Some((state, k)) => {
                let part = &state.plate.parts[k];
                // The base colour's pick prints every selected part from the tray, as the part
                // menu's does; a painted colour's only this part's materials.
                let objects = base_objects(state, part);
                (part_colours(&state.print.colors, part), part.print_color.clone(), part.object.clone(), objects)
            }
            None => (Vec::new(), String::new(), String::new(), Vec::new()),
        };
        cx.begin_turtle(walk, self.layout);
        self.rows.sync(cx, self.uid, self.template.as_ref(), colours.iter().map(|(row, _)| {
            let role = if row.name == base { id!(base) } else { id!(paint) };
            role.bytes_append(row.name.as_bytes())
        }));
        for ((row, paint), w) in colours.into_iter().zip(self.rows.iter()) {
            if let Some(mut link) = w.borrow_mut::<FabColorLink>() {
                link.base = row.name == base;
                link.part = Some(PartPick { objects: if link.base { objects.clone() } else { vec![object.clone()] }, paint });
                link.row = Some(row);
            }
            w.draw_all(cx, scope);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

struct PaintChip {
    rect: Rect,
    name: String,
    key: u64,
    plate_index: usize,
}

/// The brush's compact swatch row: the print colours (identity is the name, so two whites in
/// two materials are two swatches), each with its nozzle under it.
#[derive(Script, ScriptHook, Widget)]
pub struct FabPaintPalette {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[live] color_error: Vec4f,
    #[live] #[redraw] draw_chip: DrawFabChip,
    #[live] draw_text: DrawText,
    /// A swatch's side.
    #[live(14.0)] chip: f64,
    /// The swatches centred in the width (the rail's narrow strip), else from the left.
    #[live(true)] centred: bool,
    #[rust] chips: Vec<PaintChip>,
    #[rust] published_plate: Option<(Option<String>, bool)>,
    #[rust] retire_plate: bool,
    #[rust] current: Option<String>,
    #[rust] hint: PropHint,
    #[rust] area: Area,
}

/// After a pick: the plate view's paint row draws in a list of its own that the view's redraws
/// reuse, so the swatch ring, the brush dial's disc and the support toggles redraw only when asked.
fn repaint_brush_row(cx: &mut Cx) {
    crate::ui::redraw(cx, &[ids!(model_ui.context.paint_bar)]);
}

impl FabPaintPalette {
    fn plate_matches(&self, state: &AppState) -> bool {
        !self.retire_plate && self.published_plate.as_ref().is_some_and(|(bed, demo)| *bed == state.plates.on_bed && *demo == state.plates.on_demo)
    }

    fn pick(&mut self, cx: &mut Cx, state: &AppState, drawn: usize) -> bool {
        if !self.plate_matches(state) {
            self.retire_plate = true;
            return false;
        }
        let chip = &self.chips[drawn];
        let colors = &state.plate.colors;
        let index = if colors.get(chip.plate_index).is_some_and(|color| color.name == chip.name) {
            chip.plate_index
        } else if let Some(index) = colors.iter().position(|color| color.name == chip.name) {
            index
        } else { return false };
        cx.action(crate::ui::stage::StageAction::PaintColor(index));
        repaint_brush_row(cx);
        true
    }
}

impl Widget for FabPaintPalette {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::RadioGroup;
        makepad_platform::a11y::set_string(&mut node.name, "Brush colour");
    }

    fn semantics_parts(&self, _cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        for (i, chip) in self.chips.iter().enumerate() {
            let node = a11y_tree::Node {
                role: a11y_tree::Role::Radio,
                name: chip.name.clone(),
                bounds: makepad_platform::a11y::semantic_rect(chip.rect),
                pos_in_set: i as u32 + 1,
                set_size: self.chips.len() as u32,
                actions: a11y_tree::Actions::PRESS | a11y_tree::Actions::SELECT,
                ..Default::default()
            };
            out.push((chip.key, None, node));
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        let Some(key) = cx.a11y.action_part_key(request.node) else {
            return if request.node == a11y_tree::NodeId::widget(self.uid.0) { ActionResult::Unhandled } else { ActionResult::Unsupported };
        };
        if request.action == Actions::TOGGLE { return ActionResult::Unsupported; }
        if !matches!(request.action, Actions::PRESS | Actions::SELECT) { return ActionResult::Unhandled; }
        let Some(state) = scope.data.get::<AppState>() else { return ActionResult::Disabled };
        let Some(drawn) = self.chips.iter().position(|chip| chip.key == key) else { return ActionResult::Unsupported };
        if self.pick(cx, state, drawn) { ActionResult::Handled } else { ActionResult::Unsupported }
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let uid = self.uid;
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                let over = self.chips.iter().find(|chip| chip.rect.contains(e.abs));
                match (over, scope.data.get::<AppState>()) {
                    (Some(chip), Some(state)) if self.plate_matches(state) => {
                        let text = colour_tip(state, &chip.name);
                        self.hint.hover(cx, uid, Some((LiveId(chip.key), chip.rect, text.as_str())));
                    }
                    _ => self.hint.clear(cx, uid),
                }
            }
            Hit::FingerHoverOut(_) | Hit::Nothing if matches!(event, Event::MouseMove(_)) => self.hint.clear(cx, uid),
            Hit::FingerUp(fe) if fe.is_over && !fe.cancelled => {
                if let Some(drawn) = self.chips.iter().position(|chip| chip.rect.contains(fe.abs)) {
                    self.hint.clear(cx, uid);
                    if let Some(state) = scope.data.get::<AppState>() { self.pick(cx, state, drawn); }
                }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.chips.clear();
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        if !self.plate_matches(state) {
            if self.published_plate.is_some() {
                cx.a11y.retire_parts(self.uid.0);
                self.redraw(cx);
            }
            self.published_plate = Some((state.plates.on_bed.clone(), state.plates.on_demo));
            self.retire_plate = false;
        }
        // painting a support channel, no colour is the brush's
        self.current = state.ui.paint_name.clone().filter(|_| state.ui.paint_target == PaintTarget::Color);
        let m = &state.print.colors;
        // The used colours first, then the project's others.
        let mut colors: Vec<(usize, &crate::print::colours::Row)> = Vec::new();
        for used in [true, false] {
            for (i, c) in state.plate.colors.iter().enumerate() {
                if let Some(r) = m.row(&c.name).filter(|r| r.used == used && (used || !r.implicit)) {
                    colors.push((i, r));
                }
            }
        }
        // Square swatches with the nozzle mark under each, as many to a row as fit.
        let chip = self.chip;
        let gap = (chip * 0.22).round();
        let cell_h = chip + 11.0;
        // A Fit width (a row of tools across the view) takes every swatch in one row.
        let fit = walk.width.is_fit();
        let width = if fit { colors.len().max(1) as f64 * (chip + gap) - gap + 4.0 } else { cx.turtle().next_walk_width(walk.width, walk.margin) };
        let columns = (((width + gap) / (chip + gap)).floor().max(1.0) as usize).min(colors.len().max(1));
        let grid_w = columns as f64 * (chip + gap) - gap;
        let mut walk = walk;
        if fit {
            walk.width = Size::Fixed(width);
        }
        walk.height = Size::Fixed(colors.len().div_ceil(columns) as f64 * (cell_h + gap) + 1.0);
        let rect = cx.walk_turtle(walk);
        // clear of the active swatch's outline on the left
        let left = if self.centred { ((width - grid_w) * 0.5).max(0.0) } else { 2.0 };
        for (k, (index, row)) in colors.into_iter().enumerate() {
            let r = Rect { pos: rect.pos + dvec2(left + (k % columns) as f64 * (chip + gap), 1.0 + (k / columns) as f64 * (cell_h + gap)), size: dvec2(chip, chip) };
            self.draw_chip.spool = 0.0;
            self.draw_chip.ring_width = 1.0;
            if self.current.as_deref() == Some(row.name.as_str()) {
                // The active colour: a white outline round its swatch.
                self.draw_chip.fill = vec4(1.0, 1.0, 1.0, 1.0);
                self.draw_chip.ring = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_chip.draw_abs(cx, Rect { pos: r.pos - dvec2(2.0, 2.0), size: r.size + dvec2(4.0, 4.0) });
            }
            let [r0, g0, b0] = crate::ui::popover::display_rgb([row.shown[0], row.shown[1], row.shown[2]]);
            self.draw_chip.fill = vec4(r0, g0, b0, 1.0);
            self.draw_chip.ring = if row.unassigned() { self.color_error } else { vec4(0.0, 0.0, 0.0, 0.5) };
            self.draw_chip.ring_width = if row.unassigned() { 1.5 } else { 1.0 };
            self.draw_chip.draw_abs(cx, r);
            let mark = row.pos.map_or_else(|| "–".into(), |p| crate::print::colours::head_mark(&m.layout.heads[p.head]));
            let tw = self.draw_text.prepare_single_line_run(cx, &mark).map(|t| t.width_in_lpxs as f64).unwrap_or(6.0);
            self.draw_text.draw_abs(cx, dvec2(r.pos.x + (chip - tw) * 0.5, r.pos.y + chip + 1.0), &mark);
            self.chips.push(PaintChip {
                rect: Rect { pos: r.pos, size: dvec2(chip, cell_h) },
                key: LiveId::from_str(&row.name).0.max(1), name: row.name.clone(), plate_index: index,
            });
        }
        cx.add_rect_area(&mut self.area, rect);
        DrawStep::done()
    }
}

/// A brush strip dial: diameter as a disc, fill angle as two rays, sculpt strength, or (`force`)
/// a load's size. Drag it up or down, or scroll over it; the number sits under it.
#[derive(Script, ScriptHook, Widget)]
pub struct FabBrushDial {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[live] #[redraw] draw_chip: DrawFabChip,
    #[live] draw_text: DrawText,
    #[live] angle: bool,
    #[live] sculpt: bool,
    #[live] strength: bool,
    #[live] force: bool,
    #[live(true)] #[visible] visible: bool,
    #[rust] drag: Option<(f64, f64)>,
    /// A picked load's size while a drag moves it (written into the script on release).
    #[rust] dragged: Option<f64>,
    #[rust] hover: bool,
    #[rust] area: Area,
}

/// The brush diameters the dial spans (mm), drawn as a log scale of discs.
const DIAL_MIN_MM: f64 = 0.2;
const DIAL_MAX_MM: f64 = 200.0;

/// What the Force strip's dial sizes: the load picked (one the script writes at its top, not a
/// fixture), else the next load of the strip's kind. Its kind, its size and the load's index.
fn force_target(state: &AppState) -> (ForceKind, f64, Option<usize>) {
    let picked = state.force.focus.and_then(|i| Some((i, state.force.loads.get(i)?))).filter(|(_, l)| l.top && l.kind != ForceKind::Fixed);
    match picked {
        Some((i, l)) => (l.kind, l.size(), Some(i)),
        None => (state.ui.force_kind, state.ui.force_size[state.ui.force_kind as usize], None),
    }
}

impl FabBrushDial {
    /// A load size to `v` (its kind's range): a picked load's at once (`now`) or once the drag
    /// ends, the next load's at once.
    fn set_force(&mut self, cx: &mut Cx, state: &AppState, v: f64, now: bool) {
        let (kind, _, picked) = force_target(state);
        let Some((lo, hi)) = kind.sizes() else { return };
        let v = v.clamp(lo, hi);
        match picked {
            Some(i) if now => {
                self.dragged = None;
                cx.action(ForceAction::Value(i, state.force.loads[i].sized(v)));
            }
            Some(_) => self.dragged = Some(v),
            None => cx.action(crate::ui::stage::StageAction::ForceSize(kind, v)),
        }
    }

    fn value(&self, state: &AppState) -> f64 {
        if self.force {
            return self.dragged.unwrap_or(force_target(state).1);
        }
        if self.strength { state.ui.sculpt_strength } else if self.angle { state.ui.paint_angle } else if self.sculpt { state.ui.sculpt_radius * 2.0 } else { state.ui.paint_radius * 2.0 }
    }

    fn set(&self, cx: &mut Cx, value: f64) {
        if self.strength {
            cx.action(crate::ui::stage::StageAction::SculptStrength(value.clamp(0.1, 1.0)));
        } else if self.angle {
            cx.action(crate::ui::stage::StageAction::PaintAngle(value.clamp(1.0, 180.0)));
        } else if self.sculpt {
            cx.action(crate::ui::stage::StageAction::SculptRadius((value * 0.5).clamp(crate::tools::paint::MIN_RADIUS, crate::tools::paint::MAX_RADIUS)));
        } else {
            cx.action(crate::ui::stage::StageAction::PaintRadius((value * 0.5).clamp(crate::tools::paint::MIN_RADIUS, crate::tools::paint::MAX_RADIUS)));
        }
    }
}

impl FabBrushDial {
    /// The Force strip's dial: a drag scales the size (up grows it), a wheel notch by a tenth.
    fn force_event(&mut self, cx: &mut Cx, event: &Event, state: &AppState, value: f64) {
        let sized = force_target(state).0.sizes().is_some();
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(_) => {
                self.hover = true;
                if sized {
                    cx.set_cursor(MouseCursor::Hand);
                }
                self.area.redraw(cx);
            }
            Hit::FingerHoverOut(_) => {
                self.hover = false;
                self.area.redraw(cx);
            }
            Hit::FingerDown(fe) if sized => {
                self.drag = Some((fe.abs.y, value));
                self.area.redraw(cx);
            }
            Hit::FingerMove(fe) => {
                if let Some((y0, v0)) = self.drag {
                    self.set_force(cx, state, v0 * ((y0 - fe.abs.y) * 0.03).exp(), false);
                    self.area.redraw(cx);
                }
            }
            Hit::FingerUp(_) => {
                self.drag = None;
                if let Some(v) = self.dragged {
                    self.set_force(cx, state, v, true);
                }
                self.area.redraw(cx);
            }
            Hit::FingerScroll(fe) if sized => {
                let notches = (-fe.scroll.y / 40.0).clamp(-3.0, 3.0);
                self.set_force(cx, state, value * 1.1f64.powf(notches), true);
                event.set_scroll_handled(Vec2Index::X);
                event.set_scroll_handled(Vec2Index::Y);
                self.area.redraw(cx);
            }
            _ => {}
        }
    }
}

impl Widget for FabBrushDial {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, if self.force { "Load size" } else if self.strength { "Sculpt strength" } else if self.angle { "Smooth fill angle" } else { "Brush diameter" });
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let Some(state) = scope.data.get::<AppState>() else { return };
        let value = self.value(state);
        if self.force {
            self.force_event(cx, event, state, value);
            return;
        }
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(_) => {
                self.hover = true;
                cx.set_cursor(MouseCursor::Hand);
                self.area.redraw(cx);
            }
            Hit::FingerHoverOut(_) => {
                self.hover = false;
                self.area.redraw(cx);
            }
            Hit::FingerDown(fe) => {
                self.drag = Some((fe.abs.y, value));
                cx.set_cursor(MouseCursor::Hand);
                self.area.redraw(cx);
            }
            Hit::FingerMove(fe) => {
                if let Some((y0, v0)) = self.drag {
                    let up = y0 - fe.abs.y;
                    self.set(cx, if self.strength { v0 + up * 0.01 } else if self.angle { v0 + up } else { v0 * (up * 0.03).exp() });
                    self.area.redraw(cx);
                }
            }
            Hit::FingerUp(_) => {
                self.drag = None;
                self.area.redraw(cx);
            }
            Hit::FingerScroll(fe) => {
                // Scroll up (negative) grows it, the way Shift+scroll sizes the brush in the view.
                let notches = (-fe.scroll.y / 40.0).clamp(-3.0, 3.0);
                self.set(cx, if self.strength { value + notches * 0.05 } else if self.angle { value + notches * 2.0 } else { value * 1.1f64.powf(notches) });
                // Consume the wheel even at a limit so the viewport cannot zoom.
                event.set_scroll_handled(Vec2Index::X);
                event.set_scroll_handled(Vec2Index::Y);
                self.area.redraw(cx);
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.visible { return DrawStep::done(); }
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        let value = self.value(state);
        let rect = cx.walk_turtle(walk);
        let hot = self.hover || self.drag.is_some();
        let well = Rect { pos: rect.pos, size: dvec2(rect.size.x, 30.0) };
        self.draw_chip.spool = 0.0;
        let force = self.force.then(|| force_target(state).0);
        if let Some(kind) = force {
            let t = kind.sizes().map_or(0.0, |(lo, hi)| ((value / lo).max(1.0).ln() / (hi / lo).ln()).clamp(0.0, 1.0));
            self.draw_chip.disc = (5.0 + t * 21.0) as f32;
            self.draw_chip.wedge = 0.0;
            self.draw_chip.fill = if kind.sizes().is_some() { vec4(0.8, 0.8, 0.85, 1.0) } else { vec4(0.4, 0.4, 0.45, 1.0) };
            self.draw_chip.ring = if hot { vec4(1.0, 1.0, 1.0, 1.0) } else { vec4(0.0, 0.0, 0.0, 0.55) };
        } else if self.angle {
            self.draw_chip.disc = 1.0;
            self.draw_chip.wedge = value.to_radians() as f32;
            self.draw_chip.fill = if hot { vec4(1.0, 1.0, 1.0, 1.0) } else { vec4(0.8, 0.8, 0.85, 1.0) };
        } else {
            let t = if self.strength { ((value - 0.1) / 0.9).clamp(0.0, 1.0) } else { ((value / DIAL_MIN_MM).max(1.0).ln() / (DIAL_MAX_MM / DIAL_MIN_MM).ln()).clamp(0.0, 1.0) };
            // A support brush shows the tint it paints, not the colour.
            let [r, g, b] = if self.sculpt { [0.8, 0.8, 0.85] } else { crate::ui::popover::display_rgb(state.ui.paint_target.tint().unwrap_or(state.ui.paint_color)) };
            self.draw_chip.disc = (5.0 + t * 21.0) as f32;
            self.draw_chip.wedge = 0.0;
            self.draw_chip.fill = vec4(r, g, b, 1.0);
            self.draw_chip.ring = if hot { vec4(1.0, 1.0, 1.0, 1.0) } else { vec4(0.0, 0.0, 0.0, 0.55) };
        }
        self.draw_chip.draw_abs(cx, well);
        self.draw_chip.disc = 0.0;
        self.draw_chip.wedge = 0.0;
        let text = if let Some(kind) = force {
            match kind.sizes() {
                None => "-".to_string(),
                Some(_) if hot => format!("{}{}", crate::ui::force::size_text(value), kind.unit().replace(' ', "")),
                Some(_) => crate::ui::force::size_text(value),
            }
        } else if self.strength {
            format!("{value:.2}")
        } else if self.angle {
            format!("{value:.0}\u{b0}")
        } else if hot {
            format!("{}mm", crate::tools::paint::diameter_text(value))
        } else {
            crate::tools::paint::diameter_text(value)
        };
        let tw = self.draw_text.prepare_single_line_run(cx, &text).map(|r| r.width_in_lpxs as f64).unwrap_or(16.0);
        self.draw_text.color = if hot { vec4(1.0, 1.0, 1.0, 1.0) } else { vec4(0.62, 0.62, 0.68, 1.0) };
        self.draw_text.draw_abs(cx, dvec2(rect.pos.x + (rect.size.x - tw) * 0.5, rect.pos.y + 31.0), &text);
        cx.add_rect_area(&mut self.area, rect);
        DrawStep::done()
    }
}

/// One of the Pattern fill's settings in the paint strip, by `which`: 0 its kind (a click for
/// the next), 1 its size, 2 its seed, 3 its sharpness, 4 its balance (each dragged up or down,
/// or scrolled). The value sits under it.
#[derive(Script, ScriptHook, Widget)]
pub struct FabPatternDial {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[live] #[redraw] draw_chip: DrawFabChip,
    #[live] draw_text: DrawText,
    #[live] which: usize,
    #[live(true)] #[visible] visible: bool,
    /// Where a press began and the pattern then, and whether it has moved off a click.
    #[rust] drag: Option<(f64, PaintPattern, bool)>,
    #[rust] hover: bool,
    #[rust] area: Area,
}

impl FabPatternDial {
    /// The pattern with this dial's setting moved by `up` points of drag (or a tenth of a wheel
    /// notch per point) from `from`.
    fn moved(&self, from: PaintPattern, up: f64) -> PaintPattern {
        let mut p = from;
        match self.which {
            1 => p.scale = from.scale * (up * 0.03).exp(),
            2 => p.seed = (from.seed as f64 + (up / 8.0).round()).clamp(1.0, PaintPattern::SEEDS as f64) as u32,
            3 => p.sharp = from.sharp + up * 0.01,
            4 => p.balance = from.balance + up * 0.01,
            _ => {}
        }
        p.held()
    }

    fn label(&self, p: &PaintPattern, hot: bool) -> String {
        match self.which {
            0 => p.kind.label().to_string(),
            1 if hot => format!("{}mm", crate::tools::paint::diameter_text(p.scale)),
            1 => crate::tools::paint::diameter_text(p.scale),
            2 => format!("#{}", p.seed),
            3 => format!("{:.2}", p.sharp),
            _ => format!("{:+.2}", p.balance),
        }
    }
}

impl Widget for FabPatternDial {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, ["Pattern kind", "Pattern size", "Pattern seed", "Pattern sharpness", "Pattern balance"][self.which.min(4)]);
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        let Some(state) = scope.data.get::<AppState>() else { return };
        let pattern = state.ui.paint_pattern;
        let set = |cx: &mut Cx, p: PaintPattern| cx.action(crate::ui::stage::StageAction::PaintPattern(p));
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(_) => {
                self.hover = true;
                cx.set_cursor(MouseCursor::Hand);
                self.area.redraw(cx);
            }
            Hit::FingerHoverOut(_) => {
                self.hover = false;
                self.area.redraw(cx);
            }
            Hit::FingerDown(fe) => {
                self.drag = Some((fe.abs.y, pattern, false));
                self.area.redraw(cx);
            }
            Hit::FingerMove(fe) => {
                if let Some((y0, from, moved)) = self.drag {
                    let up = y0 - fe.abs.y;
                    let moved = moved || up.abs() > 3.0;
                    self.drag = Some((y0, from, moved));
                    if moved && self.which != 0 {
                        set(cx, self.moved(from, up));
                    }
                    self.area.redraw(cx);
                }
            }
            Hit::FingerUp(_) => {
                // the kind steps on a click
                if let Some((_, from, false)) = self.drag {
                    if self.which == 0 {
                        let kind = from.kind.next();
                        set(cx, PaintPattern { kind, sharp: kind.sharp(), ..from });
                    }
                }
                self.drag = None;
                self.area.redraw(cx);
            }
            Hit::FingerScroll(fe) if self.which != 0 => {
                let notches = (-fe.scroll.y / 40.0).clamp(-3.0, 3.0);
                set(cx, self.moved(pattern, notches * if self.which == 2 { 8.0 } else { 3.2 }));
                event.set_scroll_handled(Vec2Index::X);
                event.set_scroll_handled(Vec2Index::Y);
                self.area.redraw(cx);
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.visible { return DrawStep::done(); }
        let Some(state) = scope.data.get::<AppState>() else { return DrawStep::done() };
        let p = state.ui.paint_pattern;
        let rect = cx.walk_turtle(walk);
        let hot = self.hover || self.drag.is_some();
        let well = Rect { pos: rect.pos, size: dvec2(rect.size.x, 30.0) };
        // how far along its range the setting is, drawn as the disc's size
        let t = match self.which {
            1 => (p.scale / PaintPattern::SCALE.0).ln() / (PaintPattern::SCALE.1 / PaintPattern::SCALE.0).ln(),
            2 => p.seed as f64 / PaintPattern::SEEDS as f64,
            3 => p.sharp,
            4 => 0.5 + 0.5 * p.balance,
            _ => 0.5,
        };
        let [r, g, b] = if self.which == 0 { crate::ui::popover::display_rgb(state.ui.paint_color) } else { [0.8, 0.8, 0.85] };
        self.draw_chip.spool = 0.0;
        self.draw_chip.wedge = 0.0;
        self.draw_chip.disc = (5.0 + t.clamp(0.0, 1.0) * 21.0) as f32;
        self.draw_chip.fill = vec4(r, g, b, 1.0);
        self.draw_chip.ring = if hot { vec4(1.0, 1.0, 1.0, 1.0) } else { vec4(0.0, 0.0, 0.0, 0.55) };
        self.draw_chip.draw_abs(cx, well);
        self.draw_chip.disc = 0.0;
        let text = self.label(&p, hot);
        let tw = self.draw_text.prepare_single_line_run(cx, &text).map(|r| r.width_in_lpxs as f64).unwrap_or(16.0);
        self.draw_text.color = if hot { vec4(1.0, 1.0, 1.0, 1.0) } else { vec4(0.62, 0.62, 0.68, 1.0) };
        self.draw_text.draw_abs(cx, dvec2(rect.pos.x + (rect.size.x - tw) * 0.5, rect.pos.y + 31.0), &text);
        cx.add_rect_area(&mut self.area, rect);
        DrawStep::done()
    }
}

// ====================================================================// Part properties
// ====================================================================
#[derive(Script, ScriptHook, Widget)]
pub struct FabPartPanel {
    #[deref]
    view: View,
    #[live]
    is_sidebar: bool,
    #[rust]
    position_shown: Option<(usize, u64, PositionAnchor, Pose, bool)>,
    #[rust]
    shown_xyz: [f64; 3],
    /// What `rest` shows besides its setters' values, as it last recorded: the part and its
    /// plate (which of its sections and rows show, its painted colours), the print colours
    /// (the colour row and the trays read them as they draw), and whether Design view is active.
    #[rust]
    rest_shown: Option<(String, u64, crate::print::colours::Mapping, bool)>,
    /// Each object's sections, open or folded, as it was last left (this run only: never
    /// written), and the object they are shown for now; an object not seen yet starts folded.
    #[rust]
    folds: std::collections::HashMap<String, [bool; 4]>,
    #[rust]
    folds_of: Option<String>,
    /// The sidebar minimizing or expanding: since when, and which; the body's height when it was
    /// last open (what it grows back to), its own height to restore, and whether it was minimized
    /// at the last draw.
    #[rust]
    fold: Option<(std::time::Instant, bool)>,
    #[rust]
    body_h: f64,
    #[rust]
    body_height: Option<Size>,
    #[rust]
    minimized: Option<bool>,
    #[rust]
    next_frame: NextFrame,
    /// Search query driven from the unified sidebar header when `is_sidebar` is true.
    #[rust]
    sidebar_filter: Option<String>,
}

/// The Part sidebar's sections, in fold order.
const SECTIONS: [&[LiveId]; 4] = [ids!(transform), ids!(params), ids!(colours), ids!(issues)];
/// How long the sidebar takes to minimize or expand (s).
const FOLD_TIME: f64 = 0.22;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PositionAnchor {
    #[default]
    Origin,
    Centre,
    Corner,
}

impl PositionAnchor {
    pub fn xyz(self, part: &PlatePart) -> [f64; 3] {
        match self {
            Self::Origin => part.origin,
            Self::Centre => part.center(),
            Self::Corner => part.min_mm,
        }
    }

    fn xyz_in(self, state: &AppState, part: &PlatePart) -> [f64; 3] {
        match self {
            Self::Origin if sketch_solid(state, part).is_some() => pivot_in(state, part),
            _ => self.xyz(part),
        }
    }

    /// The origin move for an edit to one of the panel's position fields (0 X, 1 Y, 2 Z).
    pub fn place_field(self, part: &PlatePart, axis: usize, value: f64) -> PartAction {
        self.place_field_in(part, axis, value, axis == 2 || !part.dropped)
    }

    /// The origin move for an edit to one of the panel's position fields in Design (`modeling`)
    /// or Print (`!modeling`) view.
    pub fn place_field_in(self, part: &PlatePart, axis: usize, value: f64, modeling: bool) -> PartAction {
        let mut at = [part.origin[0], part.origin[1]];
        let mut z = if modeling && (axis == 2 || !part.dropped) { Some(part.origin[2]) } else { None };
        let cur = self.xyz(part);
        if axis < 2 {
            at[axis] = value + (at[axis] - cur[axis]);
        } else if axis == 2 {
            z = Some(value + (part.origin[2] - cur[2]));
        }
        PartAction::Place { object: part.object.clone(), at, z, rotate: part.rotate }
    }
}

/// The scale an edit of the Scale field of `axis` (0 X, 1 Y, 2 Z) to `percent` sets, from
/// `now`: with the lock, all three by the same factor (a uniform scale stays uniform); without
/// it, that axis alone. Each factor kept within 0.01..=10.
fn scale_by_field(now: [f64; 3], axis: usize, percent: f64, locked: bool) -> [f64; 3] {
    if locked {
        let f = (percent / 100.0) / now[axis].max(1e-6);
        now.map(|k| (k * f).clamp(0.01, 10.0))
    } else {
        let mut new = now;
        new[axis] = (percent / 100.0).clamp(0.01, 10.0);
        new
    }
}

impl FabPartPanel {
    /// Every section folded (the Plate view's sidebar expands so). O(sections).
    pub fn fold_all(&mut self, cx: &mut Cx) {
        self.set_folds(cx, [false; 4]);
    }

    pub(crate) fn set_sidebar_filter(&mut self, cx: &mut Cx, text: String) {
        if self.sidebar_filter.as_deref() != Some(text.as_str()) {
            self.sidebar_filter = Some(text);
            self.view.redraw(cx);
        }
    }

    /// Its sections open (true) or folded, as they are.
    fn folds_now(&self, cx: &Cx) -> [bool; 4] {
        SECTIONS.map(|path| self.view.widget(cx, path).as_prop_section().is_open(cx))
    }

    fn set_folds(&mut self, cx: &mut Cx, open: [bool; 4]) {
        for (path, open) in SECTIONS.into_iter().zip(open) {
            let section = self.view.widget(cx, path);
            if section.as_prop_section().is_open(cx) != open {
                section.as_prop_section().set_is_open(cx, open, Animate::No);
            }
        }
    }

    /// The sections as `object` left them (folded for one not seen yet), the last object's kept.
    fn follow_folds(&mut self, cx: &mut Cx, object: Option<String>) {
        if object == self.folds_of {
            return;
        }
        if let Some(old) = self.folds_of.take() {
            let now = self.folds_now(cx);
            self.folds.insert(old, now);
        }
        if let Some(new) = &object {
            let open = self.folds.get(new).copied().unwrap_or([false; 4]);
            self.set_folds(cx, open);
        }
        self.folds_of = object;
    }
}

impl Widget for FabPartPanel {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, "Part");
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        // the sidebar minimizing or expanding: each frame draws the next step
        if self.next_frame.is_event(event).is_some() {
            self.view.redraw(cx);
        }
        let active = scope.data.get::<AppState>().is_none_or(|state| {
            if self.is_sidebar {
                !held_events::in_hidden_subtree(cx) && state.ui.part_side_shown
            } else {
                state.ui.on_screen(crate::ui::editors::Editor::Part)
            }
        });
        if !active { return; }
        if let Event::Actions(actions) = event {
            if self.view.text_input(cx, ids!(editor_bar.search.row.input)).changed(actions).is_some() {
                self.view.redraw(cx);
            }
        }
        // a section held by its grip moves with the pointer, the others sliding aside
        // (`section_reorder`): first, and with its animation's frames too. `body.rest` has
        // `new_batch: true`, so redrawing `self.view` alone skips re-recording the sections.
        if matches!(event, Event::MouseDown(_) | Event::MouseMove(_) | Event::MouseUp(_) | Event::NextFrame(_)) {
            let order: Vec<(LiveId, WidgetRef, WidgetRef)> = [(id!(transform_slot), id!(transform)), (id!(params_slot), id!(params)), (id!(colours_slot), id!(colours)), (id!(issues_slot), id!(issues))]
                .into_iter().map(|(slot, id)| (slot, self.view.widget(cx, &[id]), self.view.widget(cx, &[slot]))).collect();
            if crate::ui::widgets::section_reorder(cx, event, id!(part_sections), &order, self.view.area()) {
                self.view.view(cx, ids!(body.rest)).redraw(cx);
            }
        }
        // the headers first: a press reads the fold it is about to turn
        if matches!(event, Event::MouseMove(_) | Event::MouseDown(_) | Event::MouseUp(_) | Event::MouseLeave(_) | Event::ClearHover) {
            let sections = [ids!(none), ids!(transform), ids!(params), ids!(colours), ids!(issues)].map(|path| self.view.widget(cx, path));
            crate::ui::widgets::section_headers(cx, event, &sections);
        }
        self.view.handle_event(cx, event, scope);
        let Event::Actions(actions) = event else { return };
        let Some(state) = scope.data.get_mut::<AppState>() else { return };
        let Some(index) = active_part(state) else { return };
        let p = &state.plate.parts[index];
        let object = &p.object;
        let v = &self.view;
        if state.slice_blocks_edits() { return; }
        if v.radio_button(cx, ids!(body.transform.rs.scale.trail.lock)).clicked(actions) {
            state.ui.scale_locked = !state.ui.scale_locked;
            crate::ui::redraw(cx, &[ids!(tab_part)]);
        }
        if p.imported_mesh && v.button(cx, ids!(body.transform.buttons.make_printable)).clicked(actions) {
            cx.action(PartAction::MakePrintable { object: object.clone() });
        }
        if v.button(cx, ids!(body.transform.buttons.make_real)).clicked(actions) {
            let objects = selected_linked_objects(state);
            if !objects.is_empty() {
                cx.action(PartAction::MakeReal { objects });
            }
        }
        let o = p.origin;
        let anchor_xyz = state.ui.part_anchor.xyz_in(state, p);
        let x = v.value_input(cx, ids!(body.transform.xy.value.num));
        let y = v.value_input(cx, ids!(body.transform.xy.value.num_y));
        let z = v.value_input(cx, ids!(body.transform.xy.value.num_z));
        let scales = [
            v.value_input(cx, ids!(body.transform.rs.scale.value.num)),
            v.value_input(cx, ids!(body.transform.rs.scale.value.num_y)),
            v.value_input(cx, ids!(body.transform.rs.scale.value.num_z)),
        ];
        // While a number scrubs, the part follows through the placement preview.
        let about = mm_to_world(pivot_in(state, p));
        let zero = vec3(0.0, 0.0, 0.0);
        let pose = if let Some(nx) = x.changed(actions) {
            Some(pose_turn_shift(zero, 0.0, mm_to_world([nx - anchor_xyz[0], 0.0, 0.0])))
        } else if let Some(ny) = y.changed(actions) {
            Some(pose_turn_shift(zero, 0.0, mm_to_world([0.0, ny - anchor_xyz[1], 0.0])))
        } else if let Some(nz) = z.changed(actions) {
            Some(pose_turn_shift(zero, 0.0, mm_to_world([0.0, 0.0, nz - anchor_xyz[2]])))
        } else if let Some(r) = v.value_input(cx, ids!(body.transform.rs.rot.value.num)).changed(actions) {
            Some(pose_turn_shift(about, (r - p.rotate) as f32, zero))
        } else {
            scales.iter().enumerate().find_map(|(axis, field)| {
                let value = field.changed(actions)?;
                let new = scale_by_field(p.scale, axis, value, state.ui.scale_locked);
                Some(pose_stretch_about(about, &part_axes(p.turn), std::array::from_fn(|i| (new[i] / p.scale[i].max(1e-6)) as f32)))
            })
        };
        if let (Some(pose), Some(e)) = (pose, p.element) {
            state.scene_state.set_nudge(Some((e, pose)));
            // The nudge appears in the viewport, overlays, gizmo, and these placement controls.
            crate::ui::redraw(cx, &[ids!(tab_viewport), ids!(tab_part), ids!(tool_overlay), ids!(part_gizmo)]);
        }
        let modeling = state.modeling();
        let p = &state.plate.parts[index];
        let commit_axis = |cx: &mut Cx, axis: usize, value: f64| {
            let mut shift = [0.0; 3];
            shift[axis] = value - anchor_xyz[axis];
            if let Some(action) = sketch_shifted(state, p, shift) {
                cx.action(action);
            } else {
                let mut at = [p.origin[0], p.origin[1]];
                let mut z = if modeling && (axis == 2 || !p.dropped) { Some(p.origin[2]) } else { None };
                if axis < 2 {
                    at[axis] += shift[axis];
                } else if axis == 2 {
                    z = Some(p.origin[2] + shift[2]);
                }
                cx.action(PartAction::Place { object: p.object.clone(), at, z, rotate: p.rotate });
            }
        };
        if let Some(nx) = x.ended(actions) {
            commit_axis(cx, 0, nx);
        }
        if let Some(ny) = y.ended(actions) {
            commit_axis(cx, 1, ny);
        }
        if modeling {
            if let Some(nz) = z.ended(actions) {
                commit_axis(cx, 2, nz);
            }
        }
        if let Some(choice) = v.drop_down(cx, ids!(body.transform.anchor)).changed(actions) {
            state.ui.part_anchor = match choice { 1 => PositionAnchor::Centre, 2 => PositionAnchor::Corner, _ => PositionAnchor::Origin };
            crate::ui::redraw(cx, &[ids!(tab_part)]);
        }
        if let Some(r) = v.value_input(cx, ids!(body.transform.rs.rot.value.num)).ended(actions) {
            if let Some(action) = sketch_turned(state, p, r - p.rotate) {
                cx.action(action);
            } else {
                let piv = pivot_in(state, p);
                let (s, c) = (r - p.rotate).to_radians().sin_cos();
                let rx = o[0] - piv[0];
                let ry = o[1] - piv[1];
                let at = [piv[0] + c * rx - s * ry, piv[1] + s * rx + c * ry];
                let pz = (modeling && !p.dropped).then_some(p.origin[2]);
                cx.action(PartAction::Place { object: object.clone(), at, z: pz, rotate: r });
            }
        }
        for (axis, field) in scales.iter().enumerate() {
            if let Some(value) = field.ended(actions) {
                let new = scale_by_field(p.scale, axis, value, state.ui.scale_locked);
                let factors = std::array::from_fn(|i| new[i] / p.scale[i].max(1e-6));
                if let Some(action) = sketch_scaled(state, p, factors) {
                    cx.action(action);
                } else {
                    cx.action(PartAction::Scale { object: object.clone(), scale: new });
                }
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        // the sections in the order they were dragged into
        let rest = self.view.widget(cx, ids!(rest));
        crate::ui::widgets::apply_section_order(cx, id!(part_sections), &rest);
        if let Some(state) = scope.data.get::<AppState>() {
            // As it shows now: a part being placed reads where it is, not where it was.
            let part = active_part(state).map(|i| (i, shown_part(state, &state.plate.parts[i])));
            let minimized = self.is_sidebar && !state.ui.part_sidebar;
            self.view.widget(cx, ids!(none)).set_visible(cx, part.is_none() && !minimized);
            if part.is_none() && !minimized {
                self.view.label(cx, ids!(none.plate_summary)).set_text(cx, &plate_summary(state));
            }
            // each object's sections as it left them
            let object = part.as_ref().map(|(i, _)| state.plate.parts[*i].object.clone());
            self.follow_folds(cx, object);
            // (a widget, not a View: the body is a scroll box with a shadow, `FabScroll`); the
            // Plate view's sidebar minimized shows its bar alone, the body easing shut and open
            if self.minimized.is_some_and(|m| m != minimized) && part.is_some() {
                self.fold = Some((std::time::Instant::now(), !minimized));
            }
            self.minimized = Some(minimized);
            let body = self.view.widget(cx, ids!(body));
            match self.fold {
                Some((since, opening)) => {
                    let f = (since.elapsed().as_secs_f64() / FOLD_TIME).clamp(0.0, 1.0);
                    let eased = f * f * (3.0 - 2.0 * f);
                    let k = if opening { eased } else { 1.0 - eased };
                    if let Some(mut b) = body.borrow_mut::<ScrollShadowView>() {
                        let own = *self.body_height.get_or_insert(b.walk.height);
                        b.walk.height = if f >= 1.0 { own } else { Size::Fixed((self.body_h * k).max(0.0)) };
                    }
                    if f >= 1.0 {
                        self.fold = None;
                        body.set_visible(cx, part.is_some() && !minimized);
                    } else {
                        body.set_visible(cx, part.is_some());
                        self.next_frame = cx.new_next_frame();
                    }
                }
                None => body.set_visible(cx, part.is_some() && !minimized),
            }
            if let Some((index, p)) = part {
                let v = &self.view;
                v.button(cx, ids!(body.transform.buttons.make_printable)).set_visible(cx, p.imported_mesh);
                v.button(cx, ids!(body.transform.buttons.make_real)).set_visible(cx, !selected_linked_objects(state).is_empty());
                let can_edit = !state.slice_blocks_edits();
                for id in [ids!(body.transform.xy), ids!(body.transform.rs), ids!(body.transform.anchor_row)] {
                    v.widget(cx, id).set_visible(cx, can_edit);
                }
                let modeling = state.modeling();
                v.widget(cx, ids!(body.transform.xy.value.num_z)).set_visible(cx, modeling);
                let position = (index, state.plate.revision, state.ui.part_anchor, state.scene_state.nudge_of(p.element), modeling);
                if self.position_shown.is_none_or(|(_, _, anchor, _, was_m)| anchor != state.ui.part_anchor || was_m != modeling) {
                    v.drop_down(cx, ids!(body.transform.anchor)).set_selected_item(cx, state.ui.part_anchor as usize);
                    // A footprint may extend beyond the origin field's range; Design models free
                    // of the bed too. Equal limits give ValueInput an unbounded coordinate with
                    // the same scrub step and snap.
                    for field in [ids!(body.transform.xy.value.num), ids!(body.transform.xy.value.num_y)] {
                        if let Some(mut f) = v.value_input(cx, field).borrow_mut() {
                            f.max = if state.ui.part_anchor == PositionAnchor::Origin && !modeling { ORIGIN_FIELD_MAX } else { f.min };
                        }
                    }
                }
                if self.position_shown != Some(position) {
                    self.shown_xyz = state.ui.part_anchor.xyz_in(state, &p);
                    self.position_shown = Some(position);
                }
                // Each setter leaves a field being edited alone and takes the value on release.
                v.value_input(cx, ids!(body.transform.xy.value.num)).set_value(cx, self.shown_xyz[0]);
                v.value_input(cx, ids!(body.transform.xy.value.num_y)).set_value(cx, self.shown_xyz[1]);
                v.value_input(cx, ids!(body.transform.xy.value.num_z)).set_value(cx, self.shown_xyz[2]);
                v.value_input(cx, ids!(body.transform.rs.rot.value.num)).set_value(cx, p.rotate);
                v.value_input(cx, ids!(body.transform.rs.scale.value.num)).set_value(cx, p.scale[0] * 100.0);
                v.value_input(cx, ids!(body.transform.rs.scale.value.num_y)).set_value(cx, p.scale[1] * 100.0);
                v.value_input(cx, ids!(body.transform.rs.scale.value.num_z)).set_value(cx, p.scale[2] * 100.0);
                let lock = v.radio_button(cx, ids!(body.transform.rs.scale.trail.lock));
                if lock.active(cx) != state.ui.scale_locked {
                    lock.set_active(cx, state.ui.scale_locked, Animate::No);
                }
                let mut issues = if modeling { Vec::new() } else { p.issues.clone() };
                if !modeling && p.blocking && issues.is_empty() {
                    issues.push("Off the printable volume or out of a nozzle's reach.".into());
                }
                if p.needs_reanchor() {
                    issues.push(format!("{}: the face its sculpted clay was on was split or is gone, and the clay stays where it was.", PlatePart::REANCHOR_NOTICE));
                }
                v.widget(cx, ids!(body.issues)).set_visible(cx, !issues.is_empty());
                v.label(cx, ids!(body.issues.list)).set_text(cx, &issues.join("\n"));
                let same = self.rest_shown.as_ref().is_some_and(|(object, revision, colors, was_m)| *object == p.object && *revision == state.plate.revision && *colors == state.print.colors && *was_m == modeling);
                if !same {
                    self.rest_shown = Some((p.object.clone(), state.plate.revision, state.print.colors.clone(), modeling));
                    v.view(cx, ids!(body.rest)).redraw(cx);
                }
            }
        }
        // the toolbar's search filters the sections' rows (`filter_sections`)
        let query = if self.is_sidebar {
            self.sidebar_filter.clone().unwrap_or_default()
        } else {
            self.view.text_input(cx, ids!(editor_bar.search.row.input)).text()
        };
        let sections = [ids!(transform), ids!(params), ids!(colours), ids!(issues)].map(|path| self.view.widget(cx, path));
        crate::ui::widgets::filter_sections(cx, LiveId(self.view.widget_uid().0), &query, &sections);
        let step = self.view.draw_walk(cx, scope, walk);
        // the body's height while it shows whole: what an expand grows back to
        if self.fold.is_none() {
            let h = self.view.widget(cx, ids!(body)).area().rect(cx).size.y;
            if h > 1.0 {
                self.body_h = h;
            }
        }
        step
    }
}

#[cfg(test)]
mod tree_tests {
    use super::*;

    /// The Part panel's Scale: locked, one axis's edit scales all three by its factor (a uniform
    /// scale stays uniform, a stretched one keeps its proportions); unlocked, that axis alone.
    #[test]
    fn a_scale_field_scales_one_axis_or_all_three_by_the_lock() {
        assert_eq!(scale_by_field([1.0; 3], 0, 150.0, true), [1.5; 3], "locked uniform scale stays uniform");
        assert_eq!(scale_by_field([1.0, 0.5, 2.0], 1, 100.0, true), [2.0, 1.0, 4.0], "locked stretched scale keeps its proportions");
        assert_eq!(scale_by_field([1.0; 3], 2, 50.0, false), [1.0, 1.0, 0.5], "unlocked scale changes only the edited axis");
        assert_eq!(scale_by_field([1.0, 1.0, 9.0], 0, 200.0, true), [2.0, 2.0, 10.0], "locked scale clamps each factor");
    }

    #[test]
    fn delete_menu_dispatches_a_whole_selection_as_one_action_even_under_a_slice() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.print.play.active = true;
        state.ui.enter(Workspace::Monitor);
        let objects = vec!["bracket/body".into(), "bracket~1/body".into()];
        // Keep the action visible to the app so Monitor can explain the restriction.
        let actions = cx.capture_actions(|cx| {
            assert!(part_menu_action(cx, &state, &objects, id!(part_delete)));
        });
        let deletions: Vec<_> = actions.iter().filter_map(|a| a.downcast_ref::<PartAction>()).collect();
        assert_eq!(deletions, [&PartAction::DeleteParts { objects }]);
    }


    fn part(script: &str, link: u32, name: &str) -> PlatePart {
        let instance = if link == 0 { script.to_string() } else { format!("{script}~{link}") };
        PlatePart { printed: true, object: format!("{instance}/body"), script: script.into(), link, file: format!("{script}.cad.splash"), name: name.into(), ..Default::default() }
    }

    /// A filter typed over an unchanged outliner reads its rows' names once; new rows read them again.
    #[test]
    fn a_kept_filter_allocates_nothing_and_follows_new_rows() {
        let mut plate = PlateInfo { parts: (0..200).map(|i| part(&format!("p{i}"), 0, &format!("Bracket {i}"))).collect(), ..Default::default() };
        let tree = tree_rows(&plate, &[]);
        let mut filter = RowFilter::default();
        assert_eq!(filter.rows(&tree, "bracket 19").len(), 12, "every number with a 19");
        let mut kept = 0;
        let n = crate::test_alloc::measured(|| kept = filter.rows(&tree, "bracket 19").len());
        assert_eq!((kept, n), (12, 0), "rows and allocations of a second frame");
        assert_eq!(filter.rows(&tree, "BRACKET 7").len(), 38, "every number with a 7");
        plate.parts[7].name = "Wheel".into();
        filter.forget();
        assert_eq!(filter.rows(&tree_rows(&plate, &[]), "BRACKET 7").len(), 37, "the renamed part is no match");
    }

    #[test]
    fn the_tree_keeps_the_declared_order_whatever_prints() {
        // the plate lists its printed parts first: "wheel", switched off, comes after "body"
        let mut wheel = part("wheel", 0, "Wheel");
        wheel.order = (0, 0);
        wheel.printed = false;
        let mut body = part("body", 0, "Body");
        body.order = (1, 0);
        let plate = PlateInfo { parts: vec![body, wheel], ..Default::default() };
        let names: Vec<String> = tree_rows(&plate, &[]).into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["Wheel", "Body"], "declared order, not printed first");
    }

    #[test]
    fn row_eye_dispatches_print_for_one_clone_or_the_whole_script() {
        let mut plate = PlateInfo { parts: vec![part("bracket", 0, "Base"), part("bracket", 1, "Clone")], ..Default::default() };
        plate.parts[1].printed = false;
        let rows = tree_rows(&plate, &[]);
        assert_eq!(rows[1].eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["bracket/body".into()], print: false }));
        assert_eq!(rows[2].eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["bracket~1/body".into()], print: true }));
        assert_eq!(rows[0].eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["bracket/body".into(), "bracket~1/body".into()], print: false }));
        plate.parts[0].printed = false;
        assert_eq!(rows[0].eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["bracket/body".into(), "bracket~1/body".into()], print: true }));
    }

    /// A board row (its part linked `board:<name>`) never prints: undimmed, said so, and its eye
    /// shows or hides it; the script row's eye prints the case alone; View › Show Board reads it.
    #[test]
    fn a_board_rows_eye_shows_or_hides_it_and_never_prints_it() {
        let case = part("box", 0, "Case");
        let mut board = part("box", 1, "Board");
        board.printed = false;
        board.max_mm = [40.0, 74.0, 4.8];
        board.linked = Some(LinkedPlace { key: "board:demo".into(), plate_from_frame: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] });
        let mut state = AppState::default();
        state.plate = PlateInfo { parts: vec![case, board], ..Default::default() };
        let rows = tree_rows(&state.plate, &[]);
        let row = &rows[2];
        assert!(!row.excluded(&state.plate), "a board is not dimmed as left out of the print");
        assert_eq!(row.detail_text(&state.plate), "Board, not printed · 40.0 × 74.0 × 4.8 mm", "the board says it is not printed");
        assert_eq!(row.eye_state(&state.plate), Some(true), "a shown board's eye is open");
        assert_eq!(row.eye_action(&state.plate), Some(PartAction::SetHidden { objects: vec!["box~1/body".into()], hidden: true }), "its eye hides it");
        assert_eq!(rows[0].eye_action(&state.plate), Some(PartAction::SetPrint { objects: vec!["box/body".into()], print: false }), "the script row's eye prints the case alone");
        assert_eq!(state.board_shown(), Some(true), "Show Board is on");
        state.plate.parts[1].hidden = true;
        assert_eq!(row.eye_state(&state.plate), Some(false), "a hidden board's eye is shut");
        assert_eq!(row.eye_action(&state.plate), Some(PartAction::SetHidden { objects: vec!["box~1/body".into()], hidden: false }), "its eye shows it again");
        assert_eq!(state.board_shown(), Some(false), "Show Board is off");
        state.plate.parts.pop();
        assert_eq!(state.board_shown(), None, "a plate without a board has no Show Board");
    }

    #[test]
    fn an_insert_row_rides_in_its_host_and_has_no_eye() {
        let host = part("holder", 0, "Holder");
        let mut insert = part("holder", 1, "Nut");
        insert.printed = false;
        insert.insert = true;
        insert.insert_into = host.object.clone();
        let mut plate = PlateInfo { parts: vec![host, insert], ..Default::default() };
        let rows = tree_rows(&plate, &[]);
        let row = &rows[2];
        assert_eq!(row.detail_text(&plate), "Rides in Holder", "the insert names its host's display name");
        plate.parts[1].embed = true;
        assert_eq!(tree_rows(&plate, &[])[2].detail_text(&plate), "Printed into Holder", "an item printed into its host says so");
        plate.parts[1].embed = false;
        plate.parts[1].melt = "M3".into();
        assert_eq!(tree_rows(&plate, &[])[2].detail_text(&plate), "M3 insert, melted into Holder after the print", "a heat-set insert says when it goes in");
        plate.parts[1].melt.clear();
        assert!(!row.excluded(&plate), "the insert is neither dimmed nor described as excluded");
        assert_eq!(row.eye_state(&plate), None, "the insert has no eye control");
        assert_eq!(row.eye_action(&plate), None, "the insert cannot toggle printing");
        assert_eq!(rows[0].eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["holder/body".into()], print: false }), "the group eye skips the insert");
        plate.parts[0].printed = false;
        assert!(rows[1].excluded(&plate), "an ordinary hidden part still dims");
        assert!(!rows[0].excluded(&plate), "a group with a visible insert stays undimmed");
        assert_eq!(rows[0].eye_state(&plate), Some(false), "the group eye reflects only its toggleable parts");
        assert_eq!(rows[0].eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["holder/body".into()], print: true }), "the group eye restores only its hidden part");
    }

    #[test]
    fn single_instance_stays_flat() {
        let plate = PlateInfo { parts: vec![part("bracket", 0, "Bracket")], ..Default::default() };
        let rows = tree_rows(&plate, &[]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Bracket");
        assert_eq!(rows[0].parts, vec![0]);
        assert_eq!(rows[0].parent, None);
        assert_eq!(rows[0].instances, 0);
    }

    #[test]
    fn linked_placements_nest_under_their_script() {
        // A clone can precede the base in the plate; node rename still targets the base.
        let plate = PlateInfo { parts: vec![part("bracket", 2, "Bracket 3"), part("bracket", 0, "Bracket")], ..Default::default() };
        let rows = tree_rows(&plate, &[]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "bracket");
        assert_eq!(rows[0].instances, 2);
        assert_eq!(rows[0].parts, vec![0, 1]);
        assert_eq!(rows[0].rename, 1);
        assert_eq!(rows[1].parent, Some(rows[0].key));
        assert_eq!(rows[2].parent, Some(rows[0].key));
        assert_eq!(rows[1].parts, vec![0]);
        assert_eq!(rows[2].parts, vec![1]);
        assert_eq!((rows[1].pos_in_set, rows[2].pos_in_set, rows[2].set_size), (1, 2, 2));
    }

    #[test]
    fn an_independent_copy_is_its_own_root() {
        let plate = PlateInfo { parts: vec![part("bracket", 0, "Bracket"), part("bracket_2", 0, "Bracket copy"), part("bracket", 1, "Bracket 2")], ..Default::default() };
        let rows = tree_rows(&plate, &[]);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].parts, vec![0, 2]);
        assert_eq!(rows[3].name, "Bracket copy");
        assert_eq!(rows[3].parent, None);
        assert_eq!(rows[3].parts, vec![1]);
        assert_eq!(rows[0].set_size, 2);
    }

    #[test]
    fn ordering_and_identity_survive_rename_and_unrelated_insertions() {
        let mut plate = PlateInfo { parts: vec![part("z", 0, "Zed"), part("a", 0, "A"), part("z", 1, "Zed 2")], ..Default::default() };
        let before = tree_rows(&plate, &[]);
        assert_eq!(before.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["z", "Zed", "Zed 2", "A"]);
        assert_eq!(tree_rows(&plate, &[]), before);
        plate.parts[0].name = "Renamed".into();
        plate.parts.insert(0, part("new", 0, "New"));
        let after = tree_rows(&plate, &[]);
        assert_eq!(after[1..].iter().map(|r| r.key).collect::<Vec<_>>(), before.iter().map(|r| r.key).collect::<Vec<_>>());
        assert_eq!(after[2].name, "Renamed");
        assert_eq!(after.iter().map(|r| r.key).collect::<HashSet<_>>().len(), after.len());
    }

    #[test]
    fn multiple_objects_in_one_placement_do_not_look_linked() {
        let mut other = part("assembly", 0, "Lid");
        other.object = "assembly/lid".into();
        let plate = PlateInfo { parts: vec![part("assembly", 0, "Box"), other], ..Default::default() };
        let rows = tree_rows(&plate, &[]);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.parent.is_none() && r.instances == 0));
    }

    /// A body of `instance`'s object "bust", which prints its bodies as one.
    fn body(script: &str, link: u32, solid: &str) -> PlatePart {
        let mut p = part(script, link, &format!("bust {solid}"));
        let instance = p.object.split('/').next().unwrap().to_string();
        p.object = format!("{instance}/{solid}");
        p.body_of = Some((format!("{instance}/bust"), "bust".into()));
        p
    }

    #[test]
    fn an_object_printing_its_bodies_as_one_holds_them_under_it() {
        let plate = PlateInfo { parts: vec![body("hair", 0, "head"), body("hair", 0, "lock"), body("hair", 0, "other"), part("bracket", 0, "Bracket")], ..Default::default() };
        let rows = tree_rows(&plate, &[]);
        let shown: Vec<(RowKind, &str, u32)> = rows.iter().map(|r| (r.kind, r.name.as_str(), depth(&rows, r))).collect();
        assert_eq!(shown, vec![(RowKind::Object, "bust", 0), (RowKind::Part, "bust head", 1), (RowKind::Part, "bust lock", 1), (RowKind::Part, "bust other", 1), (RowKind::Part, "Bracket", 0)]);
        let object = &rows[0];
        assert!(object.is_branch() && object.is_part() && !linked(&rows, object));
        assert_eq!((object.parts.clone(), object.rename, object.pos_in_set, object.set_size), (vec![0, 1, 2], 0, 1, 2));
        for (k, row) in rows[1..4].iter().enumerate() {
            assert_eq!((row.parent, row.parts.clone(), row.pos_in_set, row.set_size), (Some(object.key), vec![k], k as u32 + 1, 3), "body {k}");
            assert!(!linked(&rows, row));
        }
        // The object's eye switches all of its bodies, a body's that body.
        assert_eq!(object.eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["hair/head".into(), "hair/lock".into(), "hair/other".into()], print: false }));
        assert_eq!(rows[2].eye_action(&plate), Some(PartAction::SetPrint { objects: vec!["hair/lock".into()], print: false }));
        // Folded, its bodies are not shown; the rest is.
        let collapsed = HashSet::from([object.key]);
        assert_eq!(rows.iter().map(|r| folded(&rows, &collapsed, r)).collect::<Vec<_>>(), vec![false, true, true, true, false]);
        assert_eq!(bodies_text(&plate.parts, &object.parts), "3 bodies as one · 0.0 × 0.0 × 0.0 mm");
    }

    #[test]
    fn linked_objects_of_bodies_nest_under_their_script() {
        let plate = PlateInfo { parts: vec![body("hair", 0, "head"), body("hair", 0, "lock"), body("hair", 1, "head"), body("hair", 1, "lock")], ..Default::default() };
        let rows = tree_rows(&plate, &[]);
        let shown: Vec<(RowKind, u32)> = rows.iter().map(|r| (r.kind, depth(&rows, r))).collect();
        assert_eq!(shown, vec![(RowKind::Script, 0), (RowKind::Object, 1), (RowKind::Part, 2), (RowKind::Part, 2), (RowKind::Object, 1), (RowKind::Part, 2), (RowKind::Part, 2)]);
        assert_ne!(rows[1].key, rows[4].key, "each placement's object is a row of its own");
        assert_eq!((rows[1].parts.clone(), rows[4].parts.clone()), (vec![0, 1], vec![2, 3]));
        assert!(linked(&rows, &rows[1]) && !linked(&rows, &rows[2]), "the object is the linked placement, its bodies are its");
        // Folding the script hides both objects and their bodies.
        let collapsed = HashSet::from([rows[0].key]);
        assert!(rows[1..].iter().all(|r| folded(&rows, &collapsed, r)));
    }

    fn measurement(name: Option<&str>, kind: MeasureKind, label: &str) -> Measurement {
        Measurement {
            name: name.map(str::to_string),
            kind,
            points: Vec::new(),
            value: 0.0,
            label: label.into(),
            circle: None,
            gap: None,
            normals: Vec::new(),
        }
    }

    #[test]
    fn empty_measurements_do_not_add_a_group() {
        let plate = PlateInfo { parts: vec![part("bracket", 0, "Bracket")], ..Default::default() };
        assert_eq!(tree_rows(&plate, &[measurement_group(&[])]), tree_rows(&plate, &[]));
        assert!(tree_rows(&PlateInfo::default(), &[measurement_group(&[])]).is_empty());
    }

    #[test]
    fn measurements_follow_all_parts_with_their_values_and_kinds() {
        let plate = PlateInfo {
            parts: vec![part("bracket", 0, "Bracket"), part("bracket", 1, "Bracket 2"), part("copy", 0, "Copy")],
            ..Default::default()
        };
        let measurements = vec![
            measurement(Some("Width"), MeasureKind::Distance, "25.0 mm"),
            measurement(None, MeasureKind::Angle, "90.0°"),
        ];
        let parts = tree_rows(&plate, &[]);
        let rows = tree_rows(&plate, &[measurement_group(&measurements)]);
        assert_eq!(rows[..parts.len()].iter().map(|r| r.key).collect::<Vec<_>>(), parts.iter().map(|r| r.key).collect::<Vec<_>>());
        let group = &rows[parts.len()];
        assert_eq!(group.kind, RowKind::AnnotationGroup);
        assert_eq!(group.name, "Measurements");
        assert!(group.is_branch());
        assert_eq!((group.parent, group.pos_in_set, group.set_size), (None, 3, 3));
        let children = &rows[parts.len() + 1..];
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].name, "Width");
        assert_eq!(children[0].detail, "Distance · 25.0 mm");
        assert_eq!(children[1].name, "90.0°");
        assert_eq!(children[1].detail, "Angle · 90.0°");
        for (index, row) in children.iter().enumerate() {
            assert_eq!(row.kind, RowKind::Measurement(index));
            assert_eq!(row.parent, Some(group.key));
            assert_eq!((row.pos_in_set, row.set_size), (index as u32 + 1, 2));
            assert!(row.parts.is_empty());
            assert!(!row.is_branch());
        }
    }

    #[test]
    fn annotation_groups_share_ordering_and_keep_row_identity_on_rename() {
        let mut measurements = vec![measurement(None, MeasureKind::Radius, "R 5.00 mm")];
        let first = tree_rows(&PlateInfo::default(), &[measurement_group(&measurements)]);
        measurements[0].name = Some("Bore".into());
        let mut group = measurement_group(&measurements);
        group.title = "Dimensions".into();
        let rows = tree_rows(&PlateInfo::default(), &[AnnotationGroup { title: "Empty".into(), rows: Vec::new() }, group]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Dimensions");
        assert_eq!(rows[0].set_size, 1);
        assert_eq!(rows[1].name, "Bore");
        assert_eq!(rows[1].key, first[1].key);
        assert_eq!(rows[1].parent, Some(rows[0].key));
    }

    #[test]
    fn measurement_wire_ids_live_for_one_anonymous_sequence() {
        use crate::tools::measure::install;
        use crate::ui::shell::tests::PartTest;
        use a11y_tree::{ActionResult as R, Actions as A};

        let mut test = PartTest::new(|vm| {
            let panel = FabPartsPanel::register_widget(vm);
            let template = script! {
                use mod.widgets.*
                #(panel){width: Fill height: Fill list := PortalList{width: Fill height: Fill Row := View{width: Fill height: 34}}}
            };
            let value = vm.eval(template);
            WidgetRef::script_from_value(vm, value)
        });
        let element = ElementId(7);
        test.state.borrow_mut().plate.parts.push(PlatePart { element: Some(element), ..part("bracket", 0, "Bracket") });
        let mut first = measurement(Some("Width"), MeasureKind::Distance, "");
        let second = measurement(Some("Height"), MeasureKind::Distance, "");
        install(&mut test.state.borrow_mut(), vec![first.clone()], 1);
        test.draw();
        let one = test.named("Width").id;
        let part = test.named("Bracket").id;
        let owner = test.cx.a11y.action_owner(one);
        assert_eq!(test.owner_action::<FabPartsPanel>(owner, A::PRESS), R::Unhandled, "the outliner delegates its own node");
        test.assert_refused(one, A::TOGGLE, R::Unsupported, "a measurement has no toggle");
        install(&mut test.state.borrow_mut(), vec![first.clone(), second.clone()], 2);
        for verb in [A::FOCUS, A::SHOW_MENU, A::SELECT, A::PRESS, A::ADD_SELECTION] {
            test.assert_refused(one, verb, R::Unsupported, "a structural add refuses every measurement action before draw");
        }
        let (result, actions) = test.act(part, A::SELECT);
        assert_eq!(result, R::Handled, "a part can still be selected during a measurement stamp mismatch");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref(), Some(ShellAction::SelectSet(ids)) if ids == &[element])),
            "the unaffected part selects its own element");
        test.draw();
        for id in [part, one] { test.assert_refused(id, A::PRESS, R::NoSuchNode, "the structural add retires the whole outliner"); }
        let ids = |test: &PartTest, name: &str| [test.named("Bracket").id, test.named("Measurements").id, test.named(name).id, test.named("Height").id];
        let old = ids(&test, "Width");
        first.name = Some("Length".into());
        install(&mut test.state.borrow_mut(), vec![first.clone(), second.clone()], 2);
        test.draw();
        assert_eq!(ids(&test, "Length"), old, "a rename keeps every outliner id");
        first.value = 0.125;
        install(&mut test.state.borrow_mut(), vec![first.clone(), second.clone()], 2);
        test.draw();
        assert_eq!(ids(&test, "Length"), old, "a changed dimension keeps every outliner id");
        let (result, actions) = test.act(old[3], A::PRESS);
        assert_eq!(result, R::Handled, "the surviving second measurement responds to PRESS");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref(), Some(MeasureAction::Select(1)))), "the second ruler selects document index one");

        // Keep the labels and length identical while replacing the anonymous sequence.
        assert_eq!(test.act(old[2], A::SHOW_MENU).0, R::Handled, "the current ruler opens its context menu");
        {
            let mut panel = test.root.borrow_mut::<FabPartsPanel>().unwrap();
            let row = panel.tree.iter().find(|r| r.kind == RowKind::Measurement(0)).unwrap().clone();
            panel.begin_rename(&mut test.cx, &mut Scope::with_data(&mut *test.state.borrow_mut()), &row);
            assert!(panel.rename.is_some() && panel.context_row == Some(row.key) && panel.focused == Some(row.key),
                "the outgoing measurement owns the editor, context command and focus");
        }
        install(&mut test.state.borrow_mut(), vec![first, second.clone()], 3);
        test.draw();
        {
            let panel = test.root.borrow::<FabPartsPanel>().unwrap();
            assert!(panel.rename.is_none() && panel.context_row.is_none() && panel.focused.is_none(),
                "identical labels cannot transfer rename, Delete or focus to a replacement ruler");
        }
        for id in old { test.assert_refused(id, A::PRESS, R::NoSuchNode, "an equal-length replacement retires every old id"); }
        let old = ids(&test, "Length");
        install(&mut test.state.borrow_mut(), vec![second], 4);
        for id in &old[2..] { test.assert_refused(*id, A::PRESS, R::Unsupported, "deleting the first ruler refuses both old indices before draw"); }
        test.draw();
        for id in old { test.assert_refused(id, A::PRESS, R::NoSuchNode, "deleting the first ruler retires its sequence"); }
        let height = test.named("Height").id;
        let (result, actions) = test.act(height, A::PRESS);
        assert_eq!(result, R::Handled, "the remaining ruler receives a fresh working id");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref(), Some(MeasureAction::Select(0)))), "the new id selects Height at its current index");
    }

    #[test]
    fn measurement_rows_map_selection_and_delete_to_document_indices() {
        let mut state = AppState::default();
        let element = ElementId(7);
        let mut printed_part = part("bracket", 0, "Bracket");
        printed_part.element = Some(element);
        state.plate.parts.push(printed_part);
        state.measurements = vec![
            measurement(None, MeasureKind::Distance, "10.0 mm"),
            measurement(Some("Height"), MeasureKind::Distance, "20.0 mm"),
        ];
        let rows = tree_rows(&state.plate, &[measurement_group(&state.measurements)]);
        assert!(rows.iter().all(|row| !row.annotation_selected(&state)));
        for row in &rows[..2] {
            assert_eq!(row.measurement_action(RowCommand::Select), None);
            assert_eq!(row.measurement_action(RowCommand::Delete), None);
        }
        for (index, row) in rows[2..].iter().enumerate() {
            assert_eq!(row.measurement_action(RowCommand::Select), Some(MeasureAction::Select(index)));
            assert_eq!(row.measurement_action(RowCommand::Delete), Some(MeasureAction::Delete(index)));
        }
        state.apply_core(&ShellAction::SelectSet(vec![element]));
        let Some(MeasureAction::Select(index)) = rows[3].measurement_action(RowCommand::Select) else { panic!("measurement selection") };
        assert!(crate::tools::measure::select(&mut state, index));
        assert!(selected_parts(&state).is_empty());
        assert!(!rows[1].annotation_selected(&state));
        assert!(!rows[2].annotation_selected(&state));
        assert!(rows[3].annotation_selected(&state));
        state.apply_core(&ShellAction::SelectSet(vec![element]));
        assert_eq!(state.selected_measure, None);
        assert_eq!(selected_parts(&state), vec![0]);
    }

    #[test]
    fn swatch_opens_filament_tray_flyout_directly() {
        use crate::print::colours::{Position, TrayState, TrayView};
        use crate::ui::popover::{ui_actions, FabUiAction};
        use crate::ui::shell::tests::PartTest;
        use fab_plate::machine::SlotPath;

        let mut test = PartTest::new(|vm| {
            let panel = FabPartsPanel::register_widget(vm);
            let template = script! {
                use mod.widgets.*
                #(panel){width: Fill height: Fill list := PortalList{width: Fill height: Fill Row := View{width: Fill height: 34}}}
            };
            let value = vm.eval(template);
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.screen = 1u64 << crate::ui::editors::Editor::Parts as u64;
            let mut p = part("box1", 0, "box1");
            p.print_color = "Colour 1".into();
            s.plate.parts.push(p);
            let heads = vec!["left".to_string()];
            s.print.colors.layout.trays = vec![
                TrayView {
                    pos: Position::parse(&heads, "left", "A1").unwrap(),
                    unit: "AMS A".into(),
                    state: TrayState::Loaded,
                    material: Some("PLA".into()),
                    colour: Some([0.9, 0.9, 0.9, 1.0]),
                    name: Some("PLA white".into()),
                    remain: None,
                    temps: None,
                    path: SlotPath::Shared,
                },
                TrayView {
                    pos: Position::parse(&heads, "left", "A2").unwrap(),
                    unit: "AMS A".into(),
                    state: TrayState::Loaded,
                    material: Some("PLA".into()),
                    colour: Some([0.1, 0.4, 0.9, 1.0]),
                    name: Some("PLA blue".into()),
                    remain: None,
                    temps: None,
                    path: SlotPath::Shared,
                },
            ];
            s.print.colors.layout.heads = heads;
        }
        test.draw();
        let row = test.root.borrow::<FabPartsPanel>().unwrap().tree.iter().find(|r| r.is_part()).unwrap().clone();
        let anchor = Rect { pos: dvec2(100.0, 40.0), size: dvec2(14.0, 14.0) };
        let open_actions = test.cx.capture_actions(|cx| {
            let s = test.state.borrow();
            test.root.borrow_mut::<FabPartsPanel>().unwrap().open_swatch_menu(cx, &s, &row, anchor);
        });
        let menu_items = ui_actions(&open_actions).find_map(|a| match a {
            FabUiAction::OpenMenu { owner, items, .. } if *owner == SWATCH_TRAY_MENU => Some(items.clone()),
            _ => None,
        }).expect("swatch opens SWATCH_TRAY_MENU filament flyout directly");
        let pick_id = menu_items.iter().find(|it| it.enabled && !it.separator).expect("filament tray row").id;

        let picked_actions = test.cx.capture_actions(|cx| {
            cx.action(FabUiAction::MenuPicked { owner: SWATCH_TRAY_MENU, id: pick_id });
        });
        let emitted = test.cx.capture_actions(|cx| {
            let mut s = test.state.borrow_mut();
            test.root.handle_event(cx, &Event::Actions(picked_actions), &mut Scope::with_data(&mut *s));
        });
        assert!(emitted.iter().any(|a| a.downcast_ref::<PartAction>().is_some()),
            "picking a filament from the swatch flyout dispatches a PartAction");
    }

    #[test]
    fn trackpad_scroll_snapper_locks_axes_and_breaks_out_to_free_2d() {
        let mut snap = ScrollAxisSnapper::default();

        // 1. Vertical gesture with small horizontal wobble snaps cleanly to Y (zero X drift).
        assert_eq!(snap.filter(ScrollPhase::Began, dvec2(0.0, 0.0), true, true), dvec2(0.0, 0.0));
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(0.5, 2.0), true, true), dvec2(0.0, 0.0));
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(0.6, 5.0), true, true), dvec2(0.0, 7.0));
        assert_eq!(snap.axis, SnapAxis::LockedY);
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(1.5, 8.0), true, true), dvec2(0.0, 8.0));
        // Momentum after a locked vertical flick stays purely vertical.
        assert_eq!(snap.filter(ScrollPhase::Ended, dvec2(0.0, 0.0), true, true), dvec2(0.0, 0.0));
        assert_eq!(snap.filter(ScrollPhase::Momentum, dvec2(2.0, 10.0), true, true), dvec2(0.0, 10.0));
        assert_eq!(snap.filter(ScrollPhase::MomentumEnded, dvec2(0.0, 0.0), true, true), dvec2(0.0, 0.0));

        // 2. Vertical start that deliberately swings sideways breaks out smoothly into Free 2D.
        snap.filter(ScrollPhase::Began, dvec2(0.0, 0.0), true, true);
        snap.filter(ScrollPhase::Changed, dvec2(0.0, 6.0), true, true);
        assert_eq!(snap.axis, SnapAxis::LockedY);
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(6.0, 1.0), true, true), dvec2(0.0, 1.0));
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(7.0, 1.0), true, true), dvec2(7.0, 1.0));
        assert_eq!(snap.axis, SnapAxis::Free);
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(4.0, 5.0), true, true), dvec2(4.0, 5.0));

        // 3. Diagonal gesture immediately scrolls freely on both axes.
        snap.filter(ScrollPhase::Began, dvec2(0.0, 0.0), true, true);
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(5.0, 5.0), true, true), dvec2(5.0, 5.0));
        assert_eq!(snap.axis, SnapAxis::Free);
        assert_eq!(snap.filter(ScrollPhase::Momentum, dvec2(3.0, 4.0), true, true), dvec2(3.0, 4.0));

        // 4. Horizontal gesture with small vertical wobble snaps cleanly to X.
        snap.filter(ScrollPhase::Began, dvec2(0.0, 0.0), true, true);
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(6.0, 1.0), true, true), dvec2(6.0, 0.0));
        assert_eq!(snap.axis, SnapAxis::LockedX);
        assert_eq!(snap.filter(ScrollPhase::Changed, dvec2(5.0, 1.2), true, true), dvec2(5.0, 0.0));

        // 5. Mouse wheel (ScrollPhase::None) passes straight through with no buffering.
        assert_eq!(snap.filter(ScrollPhase::None, dvec2(12.0, 0.0), true, true), dvec2(12.0, 0.0));
        assert_eq!(snap.filter(ScrollPhase::None, dvec2(0.0, 18.0), true, true), dvec2(0.0, 18.0));
    }

    #[test]
    fn a_frame_with_nothing_new_allocates_nothing() {
        use crate::ui::code::FeatureRow;
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::ui::script_mod_kit(vm);
            crate::print::trays::script_mod(vm);
            crate::ui::code::script_mod(vm);
            script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPartsPanel{ width: 220 height: 320 } });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.screen = 1u64 << crate::ui::editors::Editor::Parts as u64;
            for i in 0..40 {
                let mut p = part(&format!("p{i}"), 0, &format!("Bracket {i}"));
                p.object = format!("bracket_{i}/body");
                s.plate.parts.push(p);
            }
            s.source.instance = "bracket_3".into();
            s.source.install_features(vec![FeatureRow { id: "box".into(), named: true, verb: "Place".into(), ..Default::default() }]);
        }
        test.draw();
        test.draw();
        let state = test.state.borrow();
        let mut panel = test.root.borrow_mut::<FabPartsPanel>().unwrap();
        let mut listed = 0;
        let n = crate::test_alloc::measured(|| {
            panel.sync_tree(&mut test.cx, &state);
            panel.list_items(&mut test.cx, &state, None);
            panel.sync_rows(&mut test.cx, &state);
            listed = panel.items.len();
        });
        assert_eq!((listed, n), (41, 0), "40 rows and a feature tree, and the allocations to list them again");
    }

    #[test]
    fn deeply_nested_parts_tree_measures_horizontal_overflow_and_scrolls() {
        use crate::ui::code::FeatureRow;
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::ui::script_mod_kit(vm);
            crate::print::trays::script_mod(vm);
            crate::ui::code::script_mod(vm);
            script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPartsPanel{ width: 220 height: 320 } });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut s = test.state.borrow_mut();
            s.ui.screen = 1u64 << crate::ui::editors::Editor::Parts as u64;
            let mut p = part("merged", 0, "merged");
            p.object = "merged/merged_done".into();
            s.plate.parts.push(p);
            let mut rows = Vec::new();
            for depth in 0..9usize {
                rows.push(FeatureRow {
                    id: format!("op{depth}.merged_deep_feature_name"),
                    depth,
                    named: true,
                    verb: "Place".into(),
                    children: usize::from(depth < 8),
                    can_bypass: true,
                    ..Default::default()
                });
            }
            s.source.instance = "merged".into();
            s.source.install_features(rows);
        }
        test.draw();
        let (total_x, visible_x) = {
            let panel = test.root.borrow::<FabPartsPanel>().unwrap();
            (panel.scroll_x_bar.get_scroll_view_total(), panel.scroll_x_bar.get_scroll_view_visible())
        };
        assert!(
            total_x > visible_x + 40.0,
            "deeply nested feature tree must overflow horizontally (total_x={total_x:.1}, visible_x={visible_x:.1})"
        );

        let list_rect = test.root.portal_list(&test.cx, ids!(list)).area().rect(&test.cx);
        let center = list_rect.pos + list_rect.size * 0.5;
        let send_scroll = |test: &mut PartTest, phase: ScrollPhase, scroll: Vec2d, time: f64| {
            let ev = Event::Scroll(makepad_widgets_core::event::ScrollEvent {
                window_id: CxWindowPool::id_zero(),
                scroll,
                abs: center,
                modifiers: KeyModifiers::default(),
                handled_x: std::cell::Cell::new(false),
                handled_y: std::cell::Cell::new(false),
                is_mouse: phase == ScrollPhase::None,
                time,
                phase,
            });
            let mut s = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *s));
        };

        // Horizontal trackpad scroll moves `scroll_x` cleanly into the deep tree.
        send_scroll(&mut test, ScrollPhase::Began, dvec2(0.0, 0.0), 1.00);
        send_scroll(&mut test, ScrollPhase::Changed, dvec2(18.0, 1.5), 1.01);
        send_scroll(&mut test, ScrollPhase::Changed, dvec2(24.0, 1.0), 1.02);
        send_scroll(&mut test, ScrollPhase::Ended, dvec2(0.0, 0.0), 1.03);
        let scrolled_x = test.root.borrow::<FabPartsPanel>().unwrap().scroll_x;
        assert!(scrolled_x >= 35.0, "horizontal trackpad scroll should advance scroll_x (got {scrolled_x:.1})");
        test.draw();

        // Diagonal trackpad scroll updates horizontal scroll freely as well.
        send_scroll(&mut test, ScrollPhase::Began, dvec2(0.0, 0.0), 2.00);
        send_scroll(&mut test, ScrollPhase::Changed, dvec2(12.0, 12.0), 2.01);
        send_scroll(&mut test, ScrollPhase::Ended, dvec2(0.0, 0.0), 2.02);
        let diag_x = test.root.borrow::<FabPartsPanel>().unwrap().scroll_x;
        assert!(diag_x > scrolled_x + 5.0, "diagonal trackpad scroll must move X freely ({scrolled_x:.1} -> {diag_x:.1})");

        // Pure vertical scroll (when vertically scrollable) with small horizontal wobble keeps X steady.
        test.root.borrow_mut::<FabPartsPanel>().unwrap().can_scroll_y = true;
        send_scroll(&mut test, ScrollPhase::Began, dvec2(0.0, 0.0), 3.00);
        send_scroll(&mut test, ScrollPhase::Changed, dvec2(0.5, 10.0), 3.01);
        send_scroll(&mut test, ScrollPhase::Changed, dvec2(1.0, 15.0), 3.02);
        send_scroll(&mut test, ScrollPhase::Ended, dvec2(0.0, 0.0), 3.03);
        let after_vert_x = test.root.borrow::<FabPartsPanel>().unwrap().scroll_x;
        assert!(
            (after_vert_x - diag_x).abs() < 1e-6,
            "vertical scroll with small horizontal wobble must keep scroll_x snapped ({diag_x:.1} vs {after_vert_x:.1})"
        );
    }

    #[test]
    fn frame_selected_scrolls_parts_outliner_uncollapses_and_clears_blocking_filter() {
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::ui::script_mod_kit(vm);
            crate::print::trays::script_mod(vm);
            crate::ui::code::script_mod(vm);
            script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPartsPanel{ width: 240 height: 220 } });
            WidgetRef::script_from_value(vm, value)
        });
        let elem = |n: u32| ElementId(100 + n);
        {
            let mut s = test.state.borrow_mut();
            s.ui.screen = 1u64 << crate::ui::editors::Editor::Parts as u64;
            for i in 0..20usize {
                let mut p = part(&format!("part{i}"), 0, &format!("part{i}"));
                p.element = Some(elem(i as u32));
                p.order = (i, 0);
                s.plate.parts.push(p);
            }
            // Add a linked script group (2 instances) at the end so it creates a collapsible branch.
            for k in 0..2usize {
                let mut p = part("bracket", k as u32, &format!("bracket_{k}"));
                p.object = format!("bracket_{k}/body");
                p.element = Some(elem(50 + k as u32));
                p.order = (20 + k, 0);
                s.plate.parts.push(p);
            }
            s.plate.revision += 1;
        }
        test.draw();
        let list_rect = test.root.portal_list(&test.cx, ids!(list)).area().rect(&test.cx);
        assert!(list_rect.size.y > 100.0 && list_rect.size.y < 220.0, "parts list laid out: {list_rect:?}");

        let drive_glide = |test: &mut PartTest, t0: f64| {
            for step in 0..20 {
                let frame = test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll_frame;
                if test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll.is_none() {
                    break;
                }
                let mut set = std::collections::HashSet::new();
                set.insert(frame);
                let ev = Event::NextFrame(NextFrameEvent {
                    frame: step as u64 + 1,
                    time: t0 + step as f64 * 0.02,
                    set,
                });
                {
                    let mut s = test.state.borrow_mut();
                    test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *s));
                }
                test.draw();
            }
        };

        // 1. Select part #18 (far below the initial viewport) and trigger FrameSelected (`.`).
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::SelectSet(vec![elem(18)]));
            assert!(s.apply_core(&ShellAction::FrameSelected));
        }
        test.draw();
        assert!(
            test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll.is_some(),
            "FrameSelected should start a smooth reveal glide for an offscreen part"
        );
        drive_glide(&mut test, 1.0);
        {
            let panel = test.root.borrow::<FabPartsPanel>().unwrap();
            assert!(panel.reveal_scroll.is_none(), "reveal glide should settle");
            let idx = panel.tree.iter().position(|r| r.name == "part18").unwrap();
            let row_rect = panel.rows[idx].rect.expect("part18 row must be drawn on screen");
            assert!(
                row_rect.pos.y >= list_rect.pos.y - 1.0 && row_rect.pos.y + row_rect.size.y <= list_rect.pos.y + list_rect.size.y + 1.0,
                "part18 row must be visible inside list viewport ({row_rect:?} vs {list_rect:?})"
            );
        }

        // 2. Select part #0 (now offscreen above) and verify user scroll cancels an active glide,
        // then re-trigger FrameSelected and glide back to the top.
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::SelectSet(vec![elem(0)]));
            s.apply_core(&ShellAction::FrameSelected);
        }
        test.draw();
        assert!(test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll.is_some());
        {
            let ev = Event::Scroll(makepad_widgets_core::event::ScrollEvent {
                window_id: CxWindowPool::id_zero(),
                scroll: dvec2(0.0, 12.0),
                abs: list_rect.pos + list_rect.size * 0.5,
                modifiers: KeyModifiers::default(),
                handled_x: std::cell::Cell::new(false),
                handled_y: std::cell::Cell::new(false),
                is_mouse: true,
                time: 2.0,
                phase: ScrollPhase::None,
            });
            let mut s = test.state.borrow_mut();
            test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *s));
        }
        assert!(
            test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll.is_none(),
            "manual scroll must cancel an active reveal glide immediately"
        );
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::FrameSelected);
        }
        test.draw();
        drive_glide(&mut test, 3.0);
        {
            let panel = test.root.borrow::<FabPartsPanel>().unwrap();
            let idx = panel.tree.iter().position(|r| r.name == "part0").unwrap();
            let row_rect = panel.rows[idx].rect.expect("part0 row must be back on screen");
            assert!(
                row_rect.pos.y >= list_rect.pos.y - 1.0 && row_rect.pos.y + row_rect.size.y <= list_rect.pos.y + list_rect.size.y + 1.0,
                "part0 row must be visible inside list viewport ({row_rect:?} vs {list_rect:?})"
            );
        }

        // 3. Collapse the linked script branch AND set a blocking filter, select child bracket_1,
        // then trigger FrameSelected -> must clear blocking filter, expand branch, and scroll to it.
        let script_key = test.root.borrow::<FabPartsPanel>().unwrap().tree
            .iter().find(|r| r.kind == RowKind::Script).expect("script branch").key;
        {
            let mut panel = test.root.borrow_mut::<FabPartsPanel>().unwrap();
            panel.collapsed.insert(script_key);
            panel.filter = "part0".into();
        }
        test.draw();
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::SelectSet(vec![elem(51)]));
            s.apply_core(&ShellAction::FrameSelected);
        }
        test.draw();
        drive_glide(&mut test, 4.0);
        {
            let panel = test.root.borrow::<FabPartsPanel>().unwrap();
            assert!(panel.filter.is_empty(), "blocking filter must be cleared to reveal selected object");
            assert!(!panel.collapsed.contains(&script_key), "collapsed parent branch must be expanded");
            let idx = panel.tree.iter().position(|r| r.name == "bracket_1").unwrap();
            let row_rect = panel.rows[idx].rect.expect("bracket_1 row must be drawn on screen");
            assert!(
                row_rect.pos.y >= list_rect.pos.y - 1.0 && row_rect.pos.y + row_rect.size.y <= list_rect.pos.y + list_rect.size.y + 1.0,
                "bracket_1 row must be visible inside list viewport ({row_rect:?} vs {list_rect:?})"
            );
        }
    }

    #[test]
    fn frame_selected_reveals_folded_nested_feature_vertically_and_horizontally() {
        use crate::ui::code::FeatureRow;
        use crate::ui::shell::tests::PartTest;

        let mut test = PartTest::new(|vm| {
            crate::ui::script_mod_kit(vm);
            crate::print::trays::script_mod(vm);
            crate::ui::code::script_mod(vm);
            script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPartsPanel{ width: 220 height: 180 } });
            WidgetRef::script_from_value(vm, value)
        });
        let elem0 = ElementId(201);
        {
            let mut s = test.state.borrow_mut();
            s.ui.screen = 1u64 << crate::ui::editors::Editor::Parts as u64;
            let mut p = part("merged", 0, "merged");
            p.object = "merged/body".into();
            p.element = Some(elem0);
            s.plate.parts.push(p);
            let mut rows = Vec::new();
            for i in 0..8usize {
                rows.push(FeatureRow {
                    id: format!("pad_{i}"),
                    depth: 0,
                    named: true,
                    verb: "box".into(),
                    ..Default::default()
                });
            }
            for depth in 0..8usize {
                rows.push(FeatureRow {
                    id: format!("op{depth}.nested_deep_feature_name"),
                    depth,
                    named: true,
                    verb: "Place".into(),
                    children: usize::from(depth < 7),
                    ..Default::default()
                });
            }
            s.source.instance = "merged".into();
            s.source.install_features(rows);
            // Fold an ancestor of depth 7 and select it.
            s.source.collapsed.insert("op2.nested_deep_feature_name".into());
            s.source.selected = Some("op7.nested_deep_feature_name".into());
            s.apply_core(&ShellAction::SelectSet(vec![elem0]));
        }
        test.draw();
        // Trigger FrameSelected (`.`): should unfold `op2` and scroll both vertically and horizontally.
        {
            let mut s = test.state.borrow_mut();
            s.apply_core(&ShellAction::FrameSelected);
            assert!(
                !s.source.collapsed.contains("op2.nested_deep_feature_name"),
                "FrameSelected must unfold collapsed ancestor features"
            );
        }
        test.draw();
        for step in 0..20 {
            let frame = test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll_frame;
            if test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll.is_none() {
                break;
            }
            let mut set = std::collections::HashSet::new();
            set.insert(frame);
            let ev = Event::NextFrame(NextFrameEvent { frame: step as u64 + 1, time: 1.0 + step as f64 * 0.02, set });
            {
                let mut s = test.state.borrow_mut();
                test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *s));
            }
            test.draw();
        }
        {
            let list = test.root.portal_list(&test.cx, ids!(list));
            let panel = test.root.borrow::<FabPartsPanel>().unwrap();
            assert!(
                list.first_id() > 0 || list.scroll_position() < -80.0,
                "list must have scrolled vertically down to deep feature (first_id={}, first_scroll={})",
                list.first_id(),
                list.scroll_position()
            );
            assert!(
                panel.scroll_x > 40.0,
                "horizontal scroll must move right toward deeply nested feature (scroll_x={})",
                panel.scroll_x
            );
        }
        // Selecting the top-level part (no feature selected) and hitting FrameSelected resets X back to 0.
        {
            let mut s = test.state.borrow_mut();
            s.source.selected = None;
            s.apply_core(&ShellAction::FrameSelected);
        }
        test.draw();
        for step in 0..20 {
            let frame = test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll_frame;
            if test.root.borrow::<FabPartsPanel>().unwrap().reveal_scroll.is_none() {
                break;
            }
            let mut set = std::collections::HashSet::new();
            set.insert(frame);
            let ev = Event::NextFrame(NextFrameEvent { frame: step as u64 + 1, time: 2.0 + step as f64 * 0.02, set });
            {
                let mut s = test.state.borrow_mut();
                test.root.handle_event(&mut test.cx, &ev, &mut Scope::with_data(&mut *s));
            }
            test.draw();
        }
        {
            let panel = test.root.borrow::<FabPartsPanel>().unwrap();
            assert!(
                panel.scroll_x < 1.0,
                "revealing top-level part must scroll horizontal offset back to 0 (scroll_x={})",
                panel.scroll_x
            );
        }
    }
}
