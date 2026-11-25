//! Bundled effect selection using the same tile grid as the asset library:
//! the VJ pack's preset picker (`EffectPicker`, the pack's
//! [`picker_widget`](makepad_content_packs::EffectPack::picker_widget)).
//! The selection edits a graph parameter through the host's ordinary
//! undoable write ([`PickerParamWrite`]). Catalog text and thumbnail
//! preparation run on the background task pool.

use makepad_content_packs::picker::{ListedPreset, PickerAction, PickerParamWrite, PresetPicker};
use makepad_stage_ui::live_grid::{pad_entry_index, GridEntry, VjPadMatrix, VjTileGrid};
use makepad_asset_data::{AssetId, BlobId};
use makepad_flow::{Graph, Literal};
use makepad_live_frame::{FrameBinding, FrameSource, LiveFrameViewWidgetRefExt};
use makepad_stage_live_video::{FrameRenderer, LiveEffect};
use makepad_stage_vj_fx::effects::seed;
use makepad_widgets::image::DrawImage;
use makepad_widgets::*;
use std::rc::Rc;
use std::sync::Arc;

mod preview_cache;
mod thumb_inputs;
mod thumbnails;

const MAX_PRESETS: usize = 512;

/// Resolve the picker to an authored source parameter. A picker never
/// invents a node or edits an imported module through the root writer.
pub fn configure_tree(cx: &mut Cx, root: &WidgetRef, instance: &str, surface: bool, graph: &Graph, writable: bool) {
    if let Some(mut picker) = root.borrow_mut::<EffectPicker>() {
        let selected = picker.target.split_once('.').and_then(|(node, key)| {
            if node.contains('/') || key != "effect" { return None; }
            let node = graph.nodes.iter().find(|candidate| candidate.id == node && matches!(candidate.type_name.as_str(), "FxSource" | "FxEffect" | "FrameTransition"))?;
            node.params.iter().find(|(name, _)| name == key).and_then(|(_, value)| match value {
                Literal::Str(text) | Literal::Id(text) => Some(text.clone()),
                _ => None,
            })
        });
        picker.configure(cx, instance, surface, selected.as_deref().unwrap_or_default(), writable && selected.is_some());
    }
    let mut children = Vec::new();
    root.children(&mut |_, widget| children.push(widget));
    for child in children { configure_tree(cx, &child, instance, surface, graph, writable); }
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*
    let stage = mod.stage

    mod.widgets.EffectPicker = set_type_default() do #(EffectPicker::register_widget(vm)) {
        width: Fill height: 180 flow: Down spacing: 4
        // The tile a drag carries: a small card riding the pointer, its
        // thumbnail over its name, drawn over everything.
        draw_carried_bg +: {
            color: stage.raised
            edge: uniform(stage.accent)
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(1.0, 1.0, self.rect_size.x - 2.0, self.rect_size.y - 2.0, 5.0)
                sdf.fill_keep(vec4(self.color.xyz, 0.88))
                sdf.stroke(self.edge, 1.5)
                return sdf.result
            }
        }
        draw_carried_image +: {border_radius: 3.0 opacity: 0.9}
        draw_carried_title +: {color: stage.text_hi text_style: theme.font_bold{font_size: 8}}
        bar := View {
            width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}
            notice := Label {
                width: Fill height: Fit text: "Loading effects…"
                draw_text +: {color: stage.muted text_style: theme.font_regular{font_size: 9}}
            }
            retry := StageButton {height: 22 margin: 0 visible: false text: "Retry previews"}
        }
        grid := VjTileGrid {width: Fill height: Fill}
        pads := VjPadMatrix {width: Fill height: Fill visible: false}
        preview := RoundedView {
            width: 142 height: 80 visible: false
            flow: Overlay cursor: MouseCursor.Hand
            draw_bg +: {
                color: stage.cell border_color: stage.border_hi
                border_size: 1.0 border_radius: 2.5
                pixel: fn() {
                    let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                    sdf.box(1.0, 1.0, self.rect_size.x - 2.0, self.rect_size.y - 2.0, self.border_radius)
                    sdf.fill_keep(self.color)
                    sdf.stroke(self.border_color, self.border_size)
                    return sdf.result
                }
            }
            preview_frame_box := View {width: Fill height: Fill
                preview_frame := LiveFrameView {
                    width: Fill height: Fill margin: 1 fit: FrameFit.Contain
                    status_align: Align{x: 0.5 y: 0.35} status_padding: 6 status_wrap: true
                    draw_status +: {color: stage.glass_ink_dim text_style: theme.font_regular{font_size: 8}}
                    draw_frame +: {
                        color: stage.cell border_radius: 1.5
                        pixel: fn() {
                            let color = self.frame_color()
                            let shade = 1.0 - smoothstep(0.55, 1.0, self.pos.y) * 0.65
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, self.border_radius)
                            sdf.fill(vec4(color.xyz * shade, color.w))
                            return sdf.result
                        }
                    }
                }
            }
            View {
                width: Fill height: Fill flow: Down padding: 7
                View {width: Fill height: Fill}
                preview_title := Label {
                    width: Fill height: Fit max_lines: 1
                    flow: Flow.Right{wrap: false} text: "Choose effect"
                    draw_text +: {color: stage.glass_label text_style: theme.font_bold{font_size: 8}}
                }
            }
        }
    }
}

/// What a tile's pointer did, for the drag: carried beyond 8 points, let
/// go there, or let go within them.
enum TileGesture {
    Carry,
    Drop,
    Release,
}

#[derive(Clone)]
struct PreparedTile {
    effect: LiveEffect,
    /// Local catalog identity, never passed to the asset server as a row id.
    key: AssetId,
    thumbnail: thumbnails::Spec,
}

#[derive(Script, ScriptHook, Widget)]
pub struct EffectPicker {
    #[deref]
    view: View,
    /// Qualified graph parameter, e.g. `crossfade.effect`: the one a click
    /// writes, and whose value marks the running tile. A managed picker
    /// writes nothing (its host routes the click); the target then only
    /// marks the tile, and its host sets it (`set_target`).
    #[live]
    pub target: String,
    #[live]
    pub matrix: bool,
    #[live]
    pub compact: bool,
    #[live]
    pub category: String,
    /// Product browsers delegate typed source/FX routing to their Rust host.
    #[live]
    pub managed: bool,
    #[rust]
    instance: String,
    #[rust]
    surface: bool,
    #[rust]
    writable: bool,
    #[rust]
    selected: String,
    #[rust]
    entries: Vec<GridEntry>,
    #[rust]
    effects: Vec<LiveEffect>,
    /// Visible positions map into the full, immutable catalog order.
    #[rust]
    filtered: Vec<usize>,
    #[rust]
    task: Option<TaskHandle<Arc<Vec<PreparedTile>>>>,
    #[rust]
    thumbnail_specs: Vec<thumbnails::Spec>,
    #[rust]
    thumbnails: Option<thumbnails::Shared>,
    #[rust]
    thumbnail_version: u64,
    #[rust]
    live_bound: bool,
    /// Supplied only from the generation owning preview_frame's binding.
    #[rust]
    live_preset: Option<Vec<String>>,
    #[rust]
    loaded: bool,
    /// The livecoded documents' generation the list was read at.
    #[rust]
    live_seen: u64,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    error: Option<String>,
    #[rust]
    notice: Option<String>,
    /// The tile a drag holds, as it was when the drag began, and where the
    /// pointer is: the carried card is drawn there until the drag ends.
    #[rust]
    drag_at: Option<(usize, Vec2d)>,
    #[live]
    drag_list: DrawList2d,
    #[live]
    draw_carried_bg: DrawColor,
    #[live]
    draw_carried_image: DrawImage,
    #[live]
    draw_carried_title: DrawText,
}

impl Drop for EffectPicker {
    fn drop(&mut self) {
        if let Some(shared) = &self.thumbnails {
            shared.borrow_mut().unsubscribe(self.widget_uid());
        }
    }
}

/// Whether a preset belongs to the lane `category` names: TRANSITION its
/// transitions, TEXT the kinetic text effects, GENERATIVE and TRANSFORM
/// their category's other effects, the empty lane every non-transition.
fn in_lane(category: &str, preset: &str) -> bool {
    let transition = seed::is_transition_preset(preset);
    match category {
        "transition" => transition,
        "" => !transition,
        "text" => !transition && seed::is_text_preset(preset),
        category => !transition && !seed::is_text_preset(preset)
            && seed::preset_category(preset).is_some_and(|value| value.tags().contains(&category)),
    }
}

impl EffectPicker {
    pub fn configure(&mut self, cx: &mut Cx, instance: &str, surface: bool, selected: &str, writable: bool) {
        self.instance = instance.to_string();
        self.surface = surface;
        self.writable = writable;
        if self.selected != selected {
            self.selected = selected.to_string();
            self.refresh_grid(cx);
        }
        self.pump(cx);
    }

    /// Start loading the catalog without being drawn (a host listing the
    /// effects itself).
    pub fn ensure_loaded(&mut self, cx: &mut Cx) {
        if !self.loaded { self.pump(cx); }
    }

    pub fn set_category(&mut self, cx: &mut Cx, category: &str) {
        if self.category == category { return; }
        self.category = category.to_string();
        self.notice = None;
        if let Some(mut grid) = self.view.widget(cx, ids!(pads)).borrow_mut::<VjPadMatrix>() {
            grid.set_offset(cx, 0);
        }
        self.refresh_grid(cx);
        self.refresh_notice(cx);
    }

    pub fn set_target(&mut self, cx: &mut Cx, target: &str) {
        if self.target == target { return; }
        self.clear_live_frame(cx);
        self.target = target.to_string();
        // The next configure_tree resolves selection and write permission
        // against this target before an effect can be assigned to it.
        self.selected.clear();
        self.writable = false;
        self.notice = None;
        self.refresh_grid(cx);
        self.refresh_notice(cx);
    }

    /// The compact monitor shows the host's installed output, never a catalog
    /// demo. `running` names every built-in stage the card stands for (a
    /// channel's generator and transform), each as its exact generation runs
    /// it, empty for a stage that is off; None uses a generic caption rather
    /// than presenting authored intent as live.
    pub fn set_live_frame(&mut self, cx: &mut Cx, source: Rc<dyn FrameSource>, binding: FrameBinding, running: Option<&[&str]>) {
        if !self.compact { return; }
        self.view.widget(cx, ids!(preview_frame)).as_live_frame_view().set_frame(cx, source, binding);
        self.live_bound = true;
        self.live_preset = running.map(|stages| stages.iter().map(|stage| stage.to_string()).collect());
        self.refresh_preview_title(cx);
    }

    pub fn clear_live_frame(&mut self, cx: &mut Cx) {
        self.view.widget(cx, ids!(preview_frame)).as_live_frame_view().clear_frame(cx);
        self.live_bound = false;
        self.live_preset = None;
        self.refresh_preview_title(cx);
    }

    fn refresh_preview_title(&mut self, cx: &mut Cx) {
        let title_of = |preset: &str| self.effects.iter().find(|effect| effect.name == preset)
            .map(|effect| effect.title.as_str()).unwrap_or(preset).to_string();
        let title = if self.live_bound {
            match self.live_preset.as_deref() {
                // Choose effect only when no built-in stage is on.
                Some(stages) if stages.iter().all(String::is_empty) => "Choose effect".to_string(),
                Some(stages) => format!("Live · {}", stages.iter().filter(|stage| !stage.is_empty()).map(|stage| title_of(stage)).collect::<Vec<_>>().join(" + ")),
                None => "Live effect".to_string(),
            }
        } else if self.selected.is_empty() {
            "Choose effect".to_string()
        } else {
            format!("Selected · {}", title_of(&self.selected))
        };
        // With nothing chosen the card stays empty rather than showing the
        // unaffected picture underneath.
        let chosen = match (self.live_bound, self.live_preset.as_deref()) {
            (true, Some(stages)) => stages.iter().any(|stage| !stage.is_empty()),
            (true, None) => true,
            (false, _) => false,
        };
        let frame = self.view.view(cx, ids!(preview_frame_box));
        if frame.visible() != chosen { frame.set_visible(cx, chosen); }
        let label = self.view.label(cx, ids!(preview_title));
        if label.text() != title { label.set_text(cx, &title); }
    }

    fn sync_mode(&mut self, cx: &mut Cx) {
        if !self.compact && self.live_bound { self.clear_live_frame(cx); }
        self.view.widget(cx, ids!(grid)).set_visible(cx, !self.compact && !self.matrix);
        self.view.widget(cx, ids!(pads)).set_visible(cx, !self.compact && self.matrix);
        self.view.view(cx, ids!(preview)).set_visible(cx, self.compact);
        self.view.view(cx, ids!(bar)).set_visible(cx, !self.compact);
    }

    fn refresh_grid(&mut self, cx: &mut Cx) {
        for (entry, effect) in self.entries.iter_mut().zip(&self.effects) {
            entry.active = effect.name == self.selected;
        }
        self.filtered = self.effects.iter().enumerate()
            .filter_map(|(index, effect)| in_lane(&self.category, &effect.name).then_some(index))
            .collect();
        let visible: Vec<_> = self.filtered.iter().map(|index| self.entries[*index].clone()).collect();
        if let Some(mut grid) = self.view.widget(cx, ids!(grid)).borrow_mut::<VjTileGrid>() {
            grid.set_entries(cx, visible.clone());
        }
        if let Some(mut grid) = self.view.widget(cx, ids!(pads)).borrow_mut::<VjPadMatrix>() {
            grid.set_total(cx, visible.len());
            grid.set_entries(cx, visible);
        }
        self.refresh_preview_title(cx);
        self.sync_mode(cx);
    }

    /// Tiles whose preview ended in an error.
    fn failed_previews(&self) -> usize {
        self.entries.iter().zip(&self.effects).filter(|(entry, effect)| effect.admitted && entry.failed).count()
    }

    fn refresh_notice(&mut self, cx: &mut Cx) {
        let failed = self.failed_previews();
        let summary = format!("{failed} preview{} failed — hover a tile for the reason", if failed == 1 { "" } else { "s" });
        let message = self.notice.as_deref().or(self.error.as_deref()).unwrap_or(
            if !self.loaded { "Loading effects…" }
            else if failed > 0 { summary.as_str() }
            else { "Bundled effects" }
        );
        self.view.label(cx, ids!(notice)).set_text(cx, message);
        self.show_retry(cx);
    }

    /// The Retry button is there while any preview is an error.
    fn show_retry(&mut self, cx: &mut Cx) {
        let button = self.view.button(cx, ids!(retry));
        let wanted = !self.compact && self.failed_previews() > 0;
        if button.visible() != wanted { button.set_visible(cx, wanted); }
    }

    /// Ask for every failed preview again.
    fn retry_previews(&mut self, cx: &mut Cx) {
        let Some(shared) = self.thumbnails.clone() else { return };
        shared.borrow_mut().retry_failed(cx);
        // The next sync takes the errors off the tiles and the draw asks again.
        self.thumbnail_version = 0;
        self.sync_thumbnails(cx);
        self.view.redraw(cx);
        self.next_frame = cx.new_next_frame();
    }

    fn pump(&mut self, cx: &mut Cx) {
        // A livecoded document arrived, changed or went: read the list again.
        let live = seed::live_generation();
        if self.live_seen != live && self.task.is_none() {
            self.live_seen = live;
            self.loaded = false;
        }
        if !self.loaded && self.task.is_none() {
            // The CUT page's picker: an effect an edit cannot seek to (the
            // preview would refuse the edit) is shown, but unavailable.
            let for_edits = self.target.starts_with("edit.");
            match cx.task_pool().submit(Class::Background, move || {
                let mut effects = FrameRenderer::effects();
                effects.extend(FrameRenderer::transitions());
                if for_edits {
                    for effect in effects.iter_mut().filter(|effect| effect.admitted) {
                        let refusal = seed::preset_source(&effect.name)
                            .and_then(|source| makepad_stage_vj_fx::effects::admit::scan(&source).seek_refusal());
                        if let Some(why) = refusal {
                            effect.admitted = false;
                            effect.reason = Some(format!("Can't be used in edits: {why}"));
                        }
                    }
                }
                // Keep unsupported presets visible, after those the current
                // runtime can execute, instead of opening on a disabled wall.
                effects.sort_by_key(|effect| !effect.admitted);
                Arc::new(effects.into_iter().take(MAX_PRESETS).map(|effect| {
                    let digest = BlobId::hash_of(format!("stage.bundled-effect:{}", effect.name).as_bytes());
                    let mut key = [0u8; 16];
                    key.copy_from_slice(&digest.as_bytes()[..16]);
                    // A livecoded document stands in for a bundled one of its name.
                    let source = seed::preset_source(&effect.name).unwrap_or_else(|| Arc::from(""));
                    let thumbnail = thumbnails::Spec::new(&effect.name, &source, seed::is_transition_preset(&effect.name));
                    PreparedTile { effect, key: AssetId::from_bytes(key), thumbnail }
                }).collect::<Vec<_>>())
            }) {
                Ok(task) => { self.task = Some(task); self.error = None; }
                Err(error) => {
                    let message = format!("Effect library waiting: {error}");
                    if self.error.as_ref() != Some(&message) { log!("{message}"); }
                    self.error = Some(message);
                    if matches!(error, SubmitError::Closed) { self.loaded = true; }
                }
            }
        }
        if let Some(result) = self.task.as_mut().and_then(TaskHandle::try_take) {
            self.task = None;
            self.loaded = true;
            match result {
                Ok(tiles) => {
                    let tiles = Arc::try_unwrap(tiles).unwrap_or_else(|tiles| (*tiles).clone());
                    self.effects = tiles.iter().map(|tile| tile.effect.clone()).collect();
                    self.entries = tiles.iter().map(|tile| GridEntry {
                        asset: tile.key,
                        title: if tile.effect.admitted { tile.effect.title.clone() }
                            else { format!("Unavailable · {}", tile.effect.title) },
                        sub: tile.effect.reason.clone().unwrap_or_else(|| tile.effect.engine.clone()),
                        state: if tile.effect.admitted { "PRESET" } else { "UNAVAILABLE" }.into(),
                        texture: None, frames: Vec::new(), fps: 0.0, cells: false,
                        loading: tile.effect.admitted, failed: false, active: tile.effect.name == self.selected,
                        live: false, placeholder: false, pending: false, fx: true,
                    }).collect();
                    self.thumbnail_specs = tiles.into_iter().map(|tile| tile.thumbnail).collect();
                    self.thumbnails = (!self.compact).then(|| thumbnails::shared(cx));
                    self.refresh_grid(cx);
                }
                Err(error) => self.error = Some(format!("Effect library: {error}")),
            }
        }
        self.refresh_notice(cx);
        self.sync_mode(cx);
        if self.task.is_some() || !self.loaded {
            self.next_frame = cx.new_next_frame();
        }
    }

    /// The tiles whose previews to ask for: an effect the live path refuses
    /// has no preview to wait for (its tile says why instead).
    fn visible_thumbnails(&self, cx: &Cx) -> Vec<usize> {
        let mut shown = self.visible_tiles(cx);
        shown.retain(|index| self.effects.get(*index).is_some_and(|effect| effect.admitted));
        shown
    }

    fn visible_tiles(&self, cx: &Cx) -> Vec<usize> {
        if self.matrix {
            let widget = self.view.widget(cx, ids!(pads));
            let Some(grid) = widget.borrow::<VjPadMatrix>() else { return Vec::new() };
            return (0..40).filter_map(|pad| self.filtered.get(pad_entry_index(grid.bank, pad)).copied()).collect();
        }
        let widget = self.view.widget(cx, ids!(grid));
        let columns = widget.borrow::<VjTileGrid>().map_or(1, |grid| grid.last_cols.max(1));
        let list = widget.portal_list(cx, ids!(list));
        let first = list.first_id() * columns;
        let count = list.visible_items().max(1) * columns;
        self.filtered.iter().skip(first).take(count).copied().collect()
    }

    fn sync_thumbnails(&mut self, cx: &mut Cx) {
        if self.compact {
            // A mode change releases the old browser's texture clones too.
            if let Some(shared) = self.thumbnails.take() {
                for entry in &mut self.entries { entry.texture = None; entry.frames.clear(); }
                self.refresh_grid(cx);
                shared.borrow_mut().unsubscribe(self.widget_uid());
                self.thumbnail_version = 0;
            }
            return;
        }
        let Some(shared) = self.thumbnails.clone() else { return };
        let uid = self.widget_uid();
        let mut cache = shared.borrow_mut();
        cache.subscribe(uid);
        let version = cache.version;
        if self.thumbnail_version == version {
            cache.acknowledge(uid, version);
            return;
        }
        self.thumbnail_version = version;
        for ((entry, effect), spec) in self.entries.iter_mut().zip(&self.effects).zip(&self.thumbnail_specs) {
            if !effect.admitted { continue; }
            match cache.preview(spec.key) {
                Some(thumbnails::Preview::Ready { poster, frames }) => {
                    entry.texture = Some(poster.clone());
                    entry.frames = frames.clone();
                    entry.fps = thumbnails::FPS;
                    entry.cells = true;
                    entry.loading = false;
                    entry.failed = false;
                    entry.sub = effect.reason.clone().unwrap_or_else(|| effect.engine.clone());
                }
                Some(thumbnails::Preview::Failed(reason)) => {
                    entry.texture = None;
                    entry.frames.clear();
                    entry.fps = 0.0;
                    entry.cells = false;
                    entry.loading = false;
                    entry.failed = true;
                    // Thumbnail support is separate from preset admission.
                    entry.sub = format!("Preview failed: {reason}");
                }
                None => {
                    entry.texture = None;
                    entry.frames.clear();
                    entry.fps = 0.0;
                    entry.cells = false;
                    entry.loading = true;
                    entry.failed = false;
                }
            }
        }
        drop(cache);
        self.show_retry(cx);
        // Release the grids' cloned vectors too, including hidden grids.
        // Acknowledging before this handoff would not enforce the memory cap.
        self.refresh_grid(cx);
        shared.borrow_mut().acknowledge(uid, version);
    }

    fn draw_thumbnails(&mut self, cx: &mut Cx2d) {
        if self.compact { return; }
        if self.thumbnails.is_none() { self.thumbnails = Some(thumbnails::shared(cx)); }
        let Some(shared) = self.thumbnails.clone() else { return };
        let visible = self.visible_thumbnails(cx);
        let paint = cx.repaint_id();
        let mut cache = shared.borrow_mut();
        cache.subscribe(self.widget_uid());
        for (order, index) in visible.iter().copied().enumerate() {
            if let Some(spec) = self.thumbnail_specs.get(index) {
                cache.request(spec, paint, order + 1);
            }
        }
        cache.render(cx);
        let busy = cache.busy(paint);
        drop(cache);
        self.sync_thumbnails(cx);
        if busy { self.next_frame = cx.new_next_frame(); }
    }

    /// The drag is over: the carried card goes with the next draw.
    fn end_drag(&mut self, cx: &mut Cx) {
        if self.drag_at.take().is_some() {
            self.view.redraw(cx);
        }
    }

    /// The tile a drag carries, riding the pointer: a small card with its
    /// thumbnail (when it has one) over its name, above and to the right of
    /// the pointer so it leaves the drop line a stack draws under it in
    /// sight, turned to the other side at the pass's edges. In an overlay,
    /// so no panel's clip cuts it off; the overlay is begun on every draw,
    /// so the card is gone the draw after the drag ends.
    fn draw_carried(&mut self, cx: &mut Cx2d) {
        self.drag_list.begin_overlay_reuse(cx);
        let pass = cx.current_pass_size();
        cx.begin_root_turtle(pass, Layout::default());
        if let Some((index, abs)) = self.drag_at {
            let title = self.effects.get(index).map(|effect| effect.title.clone()).unwrap_or_default();
            let texture = self.entries.get(index).and_then(|entry| entry.texture.clone());
            let (pad, thumb_w, title_h, room) = (5.0, 112.0, 13.0, 12.0);
            let thumb = texture.map(|texture| {
                let format = texture.get_format(cx);
                let aspect = format.vec_width_height().or_else(|| format.render_fixed_width_height())
                    .filter(|(w, h)| *w > 0 && *h > 0).map_or(16.0 / 9.0, |(w, h)| w as f64 / h as f64);
                (texture, dvec2(thumb_w, (thumb_w / aspect).clamp(36.0, 84.0)))
            });
            let title_w = self.draw_carried_title.prepare_single_line_run(cx, &title)
                .map_or(title.chars().count() as f64 * 6.0, |run| run.width_in_lpxs as f64);
            let thumb_h = thumb.as_ref().map_or(0.0, |(_, size)| size.y + pad);
            let size = dvec2(title_w.max(thumb.as_ref().map_or(0.0, |(_, size)| size.x)) + pad * 2.0, pad + thumb_h + title_h + pad);
            let mut pos = dvec2(abs.x + room, abs.y - size.y - room * 0.5);
            if pos.x + size.x > pass.x { pos.x = abs.x - room - size.x; }
            if pos.y < 0.0 { pos.y = abs.y + room; }
            self.draw_carried_bg.draw_abs(cx, Rect { pos, size });
            if let Some((texture, thumb_size)) = thumb {
                self.draw_carried_image.draw_vars.set_texture(0, &texture);
                self.draw_carried_image.draw_abs(cx, Rect { pos: dvec2(pos.x + (size.x - thumb_size.x) * 0.5, pos.y + pad), size: thumb_size });
            }
            self.draw_carried_title.draw_abs(cx, dvec2(pos.x + pad, pos.y + pad + thumb_h), &title);
        }
        cx.end_pass_sized_turtle();
        self.drag_list.end(cx);
    }

    /// A tile carried beyond 8 points or let go (the drag source of a
    /// managed picker): the tile (`None` when the bank or the filter has
    /// moved it away since), the pointer, and what the gesture did. A pad of
    /// the matrix drags as a tile of the grid does.
    fn drag_gesture(&self, cx: &Cx, actions: &Actions) -> Option<(Option<usize>, Vec2d, TileGesture)> {
        let slots = [ids!(c1), ids!(c2), ids!(c3), ids!(c4), ids!(c5), ids!(c6), ids!(c7), ids!(c8)];
        if self.matrix {
            let widget = self.view.widget(cx, ids!(pads));
            // Release the borrow before widget lookup walks this same tree.
            let bank = widget.borrow::<VjPadMatrix>()?.bank;
            let rows = [ids!(r0), ids!(r1), ids!(r2), ids!(r3), ids!(r4)];
            for (row, path) in rows.iter().enumerate() {
                let row_view = widget.view(cx, *path);
                for (slot, path) in slots.iter().enumerate() {
                    let pad = row_view.view(cx, *path);
                    let index = || self.filtered.get(pad_entry_index(bank, row * 8 + slot)).copied();
                    if let Some(up) = pad.finger_up(actions) {
                        let gesture = if (up.abs - up.abs_start).length() >= 8.0 { TileGesture::Drop } else { TileGesture::Release };
                        return Some((index(), up.abs, gesture));
                    }
                    if let Some(moved) = pad.finger_move(actions) {
                        if (moved.abs - moved.abs_start).length() >= 8.0 {
                            return Some((index(), moved.abs, TileGesture::Carry));
                        }
                    }
                }
            }
            return None;
        }
        let widget = self.view.widget(cx, ids!(grid));
        let columns = widget.borrow::<VjTileGrid>()?.last_cols.max(1);
        let list = widget.portal_list(cx, ids!(list));
        for (row, item) in list.items_with_actions(actions) {
            for (slot, path) in slots.iter().enumerate().take(columns) {
                let tile = item.view(cx, *path);
                let index = || self.filtered.get(row * columns + slot).copied();
                if let Some(up) = tile.finger_up(actions) {
                    let gesture = if (up.abs - up.abs_start).length() >= 8.0 { TileGesture::Drop } else { TileGesture::Release };
                    return Some((index(), up.abs, gesture));
                }
                if let Some(moved) = tile.finger_move(actions) {
                    if (moved.abs - moved.abs_start).length() >= 8.0 {
                        return Some((index(), moved.abs, TileGesture::Carry));
                    }
                }
            }
        }
        None
    }

    /// The grid tile the pointer came onto (`Some(index)`) or left (`None`),
    /// for the unavailable tiles' why-not line.
    /// The effects the picker shows now (its category, in its order), for a
    /// host that lists them itself (the CUT page's list mode): preset,
    /// title, the tile's sub line, its thumbnail, and why not when it is
    /// unavailable.
    pub fn listed(&self) -> Vec<ListedPreset> {
        self.filtered.iter().filter_map(|index| {
            let (effect, entry) = (self.effects.get(*index)?, self.entries.get(*index)?);
            let why = (!effect.admitted).then(|| effect.reason.clone().unwrap_or_else(|| "Effect unavailable".into()));
            Some(ListedPreset { preset: effect.name.clone(), title: effect.title.clone(), sub: entry.sub.clone(), thumbnail: entry.texture.clone(), why })
        }).collect()
    }

    fn hover_gesture(&self, cx: &Cx, actions: &Actions) -> Option<Option<usize>> {
        if self.matrix {
            return None;
        }
        let slots = [ids!(c1), ids!(c2), ids!(c3), ids!(c4), ids!(c5), ids!(c6), ids!(c7), ids!(c8)];
        let widget = self.view.widget(cx, ids!(grid));
        let columns = widget.borrow::<VjTileGrid>()?.last_cols.max(1);
        let list = widget.portal_list(cx, ids!(list));
        let mut out = None;
        for (row, item) in list.items_with_actions(actions) {
            for (slot, path) in slots.iter().enumerate().take(columns) {
                let tile = item.view(cx, *path);
                if tile.finger_hover_out(actions).is_some() && out.is_none() {
                    out = Some(None);
                }
                if tile.finger_hover_in(actions).is_some() {
                    out = Some(self.filtered.get(row * columns + slot).copied());
                }
            }
        }
        out
    }

    fn selection(&self, cx: &Cx, actions: &Actions) -> Option<(usize, bool)> {
        let slots = [ids!(c1), ids!(c2), ids!(c3), ids!(c4), ids!(c5), ids!(c6), ids!(c7), ids!(c8)];
        if self.matrix {
            let widget = self.view.widget(cx, ids!(pads));
            // Release the borrow before widget lookup walks this same tree.
            let bank = widget.borrow::<VjPadMatrix>()?.bank;
            let rows = [ids!(r0), ids!(r1), ids!(r2), ids!(r3), ids!(r4)];
            for (row, path) in rows.iter().enumerate() {
                let row_view = widget.view(cx, *path);
                for (slot, path) in slots.iter().enumerate() {
                    if let Some(up) = row_view.view(cx, *path).finger_up(actions) {
                        if up.is_over && (up.abs - up.abs_start).length() < 8.0 {
                            return self.filtered.get(pad_entry_index(bank, row * 8 + slot)).map(|index| (*index, up.modifiers.shift));
                        }
                    }
                }
            }
            return None;
        }
        let widget = self.view.widget(cx, ids!(grid));
        let columns = widget.borrow::<VjTileGrid>()?.last_cols.max(1);
        let list = widget.portal_list(cx, ids!(list));
        for (row, item) in list.items_with_actions(actions) {
            for (slot, path) in slots.iter().enumerate().take(columns) {
                if let Some(up) = item.view(cx, *path).finger_up(actions) {
                    if up.is_over && (up.abs - up.abs_start).length() < 8.0 {
                        return self.filtered.get(row * columns + slot).map(|index| (*index, up.modifiers.shift));
                    }
                }
            }
        }
        None
    }
}

impl Widget for EffectPicker {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        // Cache retirement also reaches hidden pickers via Actions. Synchronize
        // before forwarding any event, rather than relying on visible draws.
        self.sync_thumbnails(cx);
        self.view.handle_event(cx, event, scope);
        if self.next_frame.is_event(event).is_some() {
            self.pump(cx);
            self.view.redraw(cx);
        }
        if let Event::Actions(actions) = event {
            if self.compact {
                if let Some(up) = self.view.view(cx, ids!(preview)).finger_up(actions) {
                    if up.is_over && (up.abs - up.abs_start).length() < 8.0 {
                        cx.widget_action(self.widget_uid(), PickerAction::Open);
                    }
                }
                return;
            }
            if self.view.button(cx, ids!(retry)).clicked(actions) {
                self.retry_previews(cx);
            }
            if self.managed {
                // Hovering an unavailable tile says why, in the picker's
                // notice line (the tile itself has room for a few words).
                if let Some(hovered) = self.hover_gesture(cx, actions) {
                    let reason = hovered.and_then(|index| Some((self.effects.get(index)?, self.entries.get(index)?)))
                        .and_then(|(effect, entry)| if !effect.admitted {
                            Some(format!("{} — {}", effect.title, effect.reason.clone().unwrap_or_else(|| "unavailable".into())))
                        } else {
                            entry.failed.then(|| format!("{} — {}", effect.title, entry.sub))
                        });
                    if reason != self.notice {
                        self.notice = reason;
                        self.refresh_notice(cx);
                    }
                }
                if let Some((index, abs, gesture)) = self.drag_gesture(cx, actions) {
                    // The tile the drag began on: a bank turned or a filter
                    // changed under a held tile cannot hand over another.
                    let index = self.drag_at.map(|(index, _)| index).or(index);
                    let effect = index.and_then(|index| self.effects.get(index).map(|effect| {
                        let why = (!effect.admitted).then(|| effect.reason.clone().unwrap_or_else(|| "Effect unavailable".into()));
                        (index, effect.name.clone(), effect.title.clone(), why)
                    }));
                    let category = self.category.clone();
                    match gesture {
                        TileGesture::Carry => if let Some((index, preset, title, None)) = effect {
                            self.drag_at = Some((index, abs));
                            self.view.redraw(cx);
                            cx.widget_action(self.widget_uid(), PickerAction::Drag { preset, title, category, abs });
                        },
                        // Let go, it is always dropped: an unavailable one
                        // says why, for the host to refuse it (and close
                        // whatever it opened for the drag).
                        TileGesture::Drop => {
                            self.end_drag(cx);
                            if let Some((_, preset, title, why)) = effect {
                                if why.is_some() {
                                    self.notice = why.clone();
                                    self.refresh_notice(cx);
                                }
                                cx.widget_action(self.widget_uid(), PickerAction::Drop { preset, title, category, abs, why });
                            }
                        }
                        // Let go within 8 points of where it was taken (a
                        // tile carried back onto itself is a click, below,
                        // when it lands on the tile): nothing is carried.
                        TileGesture::Release => self.end_drag(cx),
                    }
                }
            }
            let Some((index, shift)) = self.selection(cx, actions) else { return };
            let Some(effect) = self.effects.get(index) else { return };
            if !effect.admitted {
                self.notice = Some(effect.reason.clone().unwrap_or_else(|| "Effect unavailable".into()));
                self.refresh_notice(cx);
                return;
            }
            if self.managed {
                self.notice = None;
                cx.widget_action(self.widget_uid(), PickerAction::Choose {
                    preset: effect.name.clone(), title: effect.title.clone(),
                    category: self.category.clone(), shift,
                });
                return;
            }
            if !self.writable {
                self.notice = Some("This effect source is not writable".into());
                self.refresh_notice(cx);
                return;
            }
            let Some((node, key)) = self.target.split_once('.') else { return };
            if effect.name == self.selected { return; }
            self.notice = None;
            cx.action(PickerParamWrite {
                instance: self.instance.clone(), surface: self.surface,
                node: node.to_string(), key: key.to_string(),
                value_json: makepad_strict_json::s(&effect.name).to_json(),
            });
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.loaded { self.pump(cx); }
        self.sync_thumbnails(cx);
        self.sync_mode(cx);
        let step = self.view.draw_walk(cx, scope, walk);
        if step.is_done() {
            self.draw_thumbnails(cx);
            // Only a managed picker's tiles drag.
            if self.managed { self.draw_carried(cx); }
        }
        step
    }
}

impl PresetPicker for EffectPicker {
    fn set_category(&mut self, cx: &mut Cx, category: &str) {
        EffectPicker::set_category(self, cx, category);
    }
    fn ensure_loaded(&mut self, cx: &mut Cx) {
        EffectPicker::ensure_loaded(self, cx);
    }
    fn listed(&self) -> Vec<ListedPreset> {
        EffectPicker::listed(self)
    }
    fn set_target(&mut self, cx: &mut Cx, target: &str) {
        EffectPicker::set_target(self, cx, target);
    }
}

impl EffectPickerRef {
    pub fn set_live_frame(&self, cx: &mut Cx, source: Rc<dyn FrameSource>, binding: FrameBinding, running: Option<&[&str]>) {
        if let Some(mut picker) = self.borrow_mut() { picker.set_live_frame(cx, source, binding, running); }
    }

    pub fn clear_live_frame(&self, cx: &mut Cx) {
        if let Some(mut picker) = self.borrow_mut() { picker.clear_live_frame(cx); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_effects_have_their_own_lane() {
        let lane = |category: &str| seed::bundled_presets().iter().map(|(name, _)| *name).filter(|name| in_lane(category, name)).collect::<Vec<_>>();
        let (text, generative, transform) = (lane("text"), lane("generative"), lane("transform"));
        assert!(text.len() >= 60, "the text lane holds {}", text.len());
        assert!(text.iter().all(|name| seed::is_text_preset(name)));
        assert!(text.contains(&"314_text_tunnel") && text.contains(&"375_glass_slab"), "a generative and a transform text effect");
        assert!(!generative.iter().chain(&transform).any(|name| seed::is_text_preset(name)), "GENERATIVE and TRANSFORM leave text out");
        assert!(generative.contains(&"01_fireworks") && transform.contains(&"164_stretch"));
        // Every non-transition effect is in a lane (a hybrid in both of
        // GENERATIVE and TRANSFORM), a text effect in TEXT only.
        for name in lane("") {
            let lanes = [&text, &generative, &transform].iter().filter(|lane| lane.contains(&name)).count();
            assert!(lanes >= 1, "{name}");
            assert!(!text.contains(&name) || lanes == 1, "{name}");
        }
        assert!(lane("transition").iter().all(|name| !text.contains(name)));
    }
}
