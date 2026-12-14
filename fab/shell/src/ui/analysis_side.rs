//! Floating Printability Analysis sidebar (`FabAnalysisList`) for [`PlateMode::Analysis`].
//!
//! Displays the active printer profile thresholds, clickable category breakdown (synced with the
//! top-bar Analysis sub-modes), key physical geometry metrics (min wall thickness, bed contact &
//! CoM stability, overhang area, mesh health), inline heatmap color legend, and a scrollable list
//! of every detected printing problem with click-to-frame and hover-to-highlight in 3D.

use crate::api::{AnalysisLens, AppState, ShellAction};
use crate::print::trays::DrawFabChip;
use crate::print::PrintAction;
use fab_printability::{Issue, Severity};
use makepad_widgets_core::*;
use std::cell::Cell;

thread_local! {
    /// Index into `state.print.report().issues` currently hovered in the Analysis sidebar,
    /// read by `FabToolOverlay` to pulse a matching 3D highlight reticle in the viewport.
    static HOVERED_ANALYSIS_ISSUE: Cell<Option<usize>> = const { Cell::new(None) };
    /// Index into `state.print.report().issues` currently hovered in the 3D viewport (`pick_marker`),
    /// read by both `FabToolOverlay` (for floating 3D callout pill) and `FabAnalysisList`.
    static HOVERED_VIEWPORT_ISSUE: Cell<Option<usize>> = const { Cell::new(None) };
}

pub fn hovered_issue() -> Option<usize> {
    HOVERED_ANALYSIS_ISSUE.with(|c| c.get())
}

pub fn set_hovered_issue(index: Option<usize>) {
    HOVERED_ANALYSIS_ISSUE.with(|c| c.set(index));
}

pub fn hovered_viewport_issue() -> Option<usize> {
    HOVERED_VIEWPORT_ISSUE.with(|c| c.get())
}

pub fn set_hovered_viewport_issue(index: Option<usize>) {
    HOVERED_VIEWPORT_ISSUE.with(|c| c.set(index));
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabAnalysisListBase = #(FabAnalysisList::register_widget(vm))
    mod.widgets.FabAnalysisList = set_type_default() do mod.widgets.FabAnalysisListBase{
        width: Fill
        height: Fit
        color_text: fab.color_text
        color_active: fab.color_text_active
        color_dim: fab.color_text_dim
        color_accent: fab.color_accent
        color_divider: fab.color_border_light
        color_hover: vec4(1.0, 1.0, 1.0, 0.06)
        color_selected: vec4(0.18, 0.48, 0.92, 0.22)
        color_error: fab.color_error
        color_warning: fab.color_warning
        color_ok: vec4(0.28, 0.78, 0.46, 1.0)
        color_info: vec4(0.38, 0.72, 0.96, 1.0)
        draw_hit: mod.draw.DrawFabChip{ radius: 0.0 }
        draw_chip: mod.draw.DrawFabChip{ radius: 3.0 }
        draw_head: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_bold{ font_size: fab.font_size_small }
        }
        draw_bold: mod.draw.DrawText{
            color: fab.color_text_active
            text_style: theme.font_bold{ font_size: fab.font_size_ui }
        }
        draw_text: mod.draw.DrawText{
            color: fab.color_text
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
        draw_dim: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitTarget {
    Lens(AnalysisLens),
    Issue(usize),
}

struct HitBox {
    rect: Rect,
    target: HitTarget,
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabAnalysisList {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    area: Area,
    #[live]
    color_text: Vec4f,
    #[live]
    color_active: Vec4f,
    #[live]
    color_dim: Vec4f,
    #[live]
    color_accent: Vec4f,
    #[live]
    color_divider: Vec4f,
    #[live]
    color_hover: Vec4f,
    #[live]
    color_selected: Vec4f,
    #[live]
    color_error: Vec4f,
    #[live]
    color_warning: Vec4f,
    #[live]
    color_ok: Vec4f,
    #[live]
    color_info: Vec4f,
    #[live]
    draw_hit: DrawFabChip,
    #[live]
    draw_chip: DrawFabChip,
    #[live]
    draw_head: DrawText,
    #[live]
    draw_bold: DrawText,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_dim: DrawText,
    #[rust]
    hits: Vec<HitBox>,
    #[rust]
    hovered: Option<HitTarget>,
    #[rust]
    last_height: f64,
}

/// Human-friendly short title for a printability `issue.kind`.
pub fn issue_title(kind: &str) -> &'static str {
    match kind {
        "overhang" => "Steep overhang",
        "bridge" => "Unsupported bridge",
        "floating_island" => "Floating island",
        "hanging_tip" => "Mid-air hanging tip",
        "mid_air" => "Mid-air geometry",
        "floor_in_air" => "Unsupported floor",
        "uncovered_overhang" => "Unsupported overhang",
        "cantilever" => "Unsupported cantilever",
        "thin_feature" | "thin_wall" => "Thin wall",
        "texture_fine" | "lost_detail" => "Fine detail below nozzle",
        "flimsy_detail" => "Flimsy slender detail",
        "layer_shear" => "Vertical pin (Z-shear risk)",
        "thin_neck" => "Thin structural neck",
        "weak_joint" => "Weak layer footing",
        "tipping_risk" => "Tipping risk (CoM)",
        "tall_slender" => "Tall slender tower",
        "small_bed_contact" | "plate_contact" => "Small bed contact",
        "warp_corner" => "Sharp warp corner",
        "narrow_gap" => "Narrow fusing gap",
        "small_hole" => "Small undersized hole",
        "overlap" => "Overlapping parts",
        "bodies_apart" => "Separated multi-body",
        "open_edges" => "Open mesh edges",
        "nonmanifold_edges" => "Non-manifold edges",
        "nonmanifold_vertices" => "Pinched mesh vertices",
        "flipped_normals" => "Inverted mesh normals",
        "outside_bed" => "Outside build plate",
        "height" => "Exceeds printer height",
        "reach" => "Outside nozzle reach",
        "filament_nozzle" => "Filament/nozzle mismatch",
        "bed_temperature" | "bed_temperature_mix" => "Bed temperature conflict",
        "abrasive" => "Abrasive filament warning",
        "temperature_mix" => "Temperature conflict",
        "flow" => "Flow rate exceeded",
        "purge" => "High purge waste",
        "empty_layer" => "Empty layer gap",
        "insert_hit" => "Insert collision",
        "embed_uncovered" => "Uncovered embed",
        "suction_cup" => "Resin suction cup",
        _ => "Printability note",
    }
}

/// Concise numeric metric pill for an issue row.
fn issue_badge(issue: &Issue) -> Option<String> {
    match issue.kind {
        "thin_feature" | "thin_wall" | "narrow_gap" => Some(format!("{:.2} mm", issue.measure)),
        "small_hole" => Some(format!("Ø {:.2} mm", issue.measure)),
        "flimsy_detail" | "layer_shear" | "tall_slender" => Some(format!("{:.1}:1", issue.measure)),
        "bridge" => Some(format!("{:.1} mm span", issue.measure)),
        "overhang" | "thin_neck" | "small_bed_contact" | "plate_contact" => {
            if issue.measure > 0.0 {
                Some(format!("{:.1} mm²", issue.measure))
            } else {
                None
            }
        }
        "tipping_risk" => {
            if issue.severity == Severity::Error {
                Some(format!("−{:.1} mm", issue.measure))
            } else {
                Some(format!("{:.1} mm", issue.measure))
            }
        }
        "warp_corner" => Some(format!("{:.0}°", issue.measure)),
        "hanging_tip" | "floating_island" => Some(format!("z {:.1} mm", issue.at_mm[2])),
        "open_edges" | "nonmanifold_edges" | "nonmanifold_vertices" | "flipped_normals" => {
            Some(format!("{}", issue.measure.round() as usize))
        }
        _ => None,
    }
}

/// Simple word-wrapping helper for compact fixed-width sidebar rows.
fn wrap_lines(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.len() + 1 + word.len() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            if lines.len() >= max_lines {
                if let Some(last) = lines.last_mut() {
                    if !last.ends_with('…') {
                        last.push('…');
                    }
                }
                return lines;
            }
            current.push_str(word);
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    lines
}

/// Summary counts and repairability status for the floating Analysis card header/footer.
pub fn analysis_summary(state: &AppState) -> (usize, usize, usize, bool) {
    let report = state.print.report();
    let counts = report.counts();
    let can_repair = report.issues.iter().any(|i| i.fix == Some("make_printable"));
    (counts[0], counts[1], counts[2], can_repair)
}

impl FabAnalysisList {
    fn severity_color(&self, sev: Severity) -> Vec4f {
        match sev {
            Severity::Error => self.color_error,
            Severity::Warning => self.color_warning,
            Severity::Info => self.color_info,
        }
    }

    fn draw_pill(&mut self, cx: &mut Cx2d, rect: Rect, color: Vec4f, radius: f32) {
        self.draw_chip.fill = color;
        self.draw_chip.ring = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_chip.radius = radius;
        self.draw_chip.draw_abs(cx, rect);
    }

    fn draw_divider(&mut self, cx: &mut Cx2d, x: f64, y: f64, w: f64) {
        self.draw_pill(
            cx,
            Rect { pos: dvec2(x, y), size: dvec2(w, 1.0) },
            vec4(self.color_divider.x, self.color_divider.y, self.color_divider.z, 0.45),
            0.0,
        );
    }
}

impl Widget for FabAnalysisList {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Event::MouseMove(e) = event {
            let next = self.hits.iter().find(|h| h.rect.contains(e.abs)).map(|h| h.target);
            if next != self.hovered {
                self.hovered = next;
                let hover_idx = match next {
                    Some(HitTarget::Issue(i)) => Some(i),
                    _ => None,
                };
                set_hovered_issue(hover_idx);
                cx.set_cursor(if next.is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                self.area.redraw(cx);
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
        }
        match event.hits(cx, self.area) {
            Hit::FingerHoverOut(_) => {
                if self.hovered.take().is_some() {
                    set_hovered_issue(None);
                    cx.set_cursor(MouseCursor::Default);
                    self.area.redraw(cx);
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
            }
            Hit::FingerUp(fe) if fe.is_over && !fe.cancelled => {
                if let Some(hit) = self.hits.iter().find(|h| h.rect.contains(fe.abs)) {
                    let target = hit.target;
                    match target {
                        HitTarget::Lens(lens) => {
                            let cur = scope.data.get::<AppState>().map(|s| s.ui.analysis_lens);
                            let next = if cur == Some(lens) && lens != AnalysisLens::All {
                                AnalysisLens::All
                            } else {
                                lens
                            };
                            cx.action(ShellAction::SetAnalysisLens(next));
                        }
                        HitTarget::Issue(idx) => {
                            cx.action(PrintAction::SelectIssue(idx));
                        }
                    }
                    self.area.redraw(cx);
                }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(state) = scope.data.get::<AppState>() else {
            return DrawStep::done();
        };
        let report = state.print.report();
        let lens = state.ui.analysis_lens;
        let picked = state.print.picked_issue;
        let multi_part = state.plate.parts.len() > 1;

        let width = cx.turtle().inner_rect().size.x.max(220.0);
        let pad_x = 8.0;
        let inner_w = (width - pad_x * 2.0).max(160.0);
        let max_chars = ((inner_w - 18.0) / 6.0).floor().max(24.0) as usize;

        // Pre-compute filtered issues so we know the exact height to allocate in one pass.
        let filtered: Vec<(usize, &Issue)> = report
            .issues
            .iter()
            .enumerate()
            .filter(|(_, iss)| lens.matches_kind(iss.kind))
            .collect();

        // Count per category & worst severity per category.
        let cat_stats = |target: AnalysisLens| -> (usize, Option<Severity>) {
            let mut n = 0usize;
            let mut worst: Option<Severity> = None;
            for iss in &report.issues {
                if target.matches_kind(iss.kind) {
                    n += 1;
                    worst = Some(match worst {
                        Some(w) if w <= iss.severity => w,
                        _ => iss.severity,
                    });
                }
            }
            (n, worst)
        };

        // Pre-wrap issue text lines for exact height calculation.
        let wrapped_issues: Vec<(usize, &Issue, Vec<String>, Vec<String>)> = filtered
            .iter()
            .map(|&(idx, iss)| {
                let expanded = picked == Some(idx) || self.hovered == Some(HitTarget::Issue(idx));
                let msg_lines = wrap_lines(&iss.message, max_chars, if expanded { 4 } else { 2 });
                let hint_lines = if expanded || iss.severity == Severity::Error {
                    wrap_lines(&iss.hint, max_chars, if expanded { 4 } else { 2 })
                } else {
                    Vec::new()
                };
                (idx, iss, msg_lines, hint_lines)
            })
            .collect();

        // Compute total content height accurately.
        let mut total_h = 4.0;
        total_h += 18.0; // profile spec strip
        total_h += 6.0;  // divider
        total_h += 5.0 * 22.0 + 4.0; // 5 category rows
        total_h += 8.0;  // divider
        total_h += 16.0 + 2.0 * 18.0 + 4.0; // metrics header + 2 rows
        total_h += 8.0;  // divider
        total_h += 34.0; // color legend strip
        total_h += 8.0;  // divider
        total_h += 18.0; // findings header
        if wrapped_issues.is_empty() {
            total_h += 38.0;
        } else {
            for (_, _, msg_l, hint_l) in &wrapped_issues {
                total_h += 20.0 + (msg_l.len() as f64) * 14.0 + (hint_l.len() as f64) * 13.5 + 10.0;
            }
        }
        total_h += 6.0;
        self.last_height = total_h;

        let rect = cx.walk_turtle(Walk {
            width: walk.width,
            height: Size::Fixed(total_h),
            margin: walk.margin,
            ..Default::default()
        });
        self.draw_hit.fill = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_hit.ring = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_hit.draw_abs(cx, rect);
        self.area = self.draw_hit.area();
        let x0 = rect.pos.x + pad_x;
        let mut y = rect.pos.y + 4.0;
        self.hits.clear();

        // 1. Active printer / material profile strip.
        let lw = if report.line_width > 0.0 { report.line_width } else { 0.4 };
        let lh = if report.first_layer_height > 0.0 { report.first_layer_height } else { 0.2 };
        let oh = if report.overhang_limit > 0.0 { report.overhang_limit } else { 45.0 };
        let mat = if report.filament_kind.is_empty() { "PLA" } else { &report.filament_kind };
        let spec_line = format!("{lw:.2} mm nozzle · {lh:.2} mm layer · {oh:.0}° limit · {mat}");
        self.draw_dim.color = self.color_dim;
        self.draw_dim.draw_abs(cx, dvec2(x0, y + 1.0), &spec_line);
        y += 18.0;

        self.draw_divider(cx, x0, y + 2.0, inner_w);
        y += 6.0;

        // 2. Interactive category rows (synced with AnalysisLens).
        let categories = [
            (AnalysisLens::All, "All print checks"),
            (AnalysisLens::Overhangs, "Overhangs & bridges"),
            (AnalysisLens::ThinWalls, "Thin walls & details"),
            (AnalysisLens::Flimsy, "Flimsy & bed stability"),
            (AnalysisLens::Gaps, "Gaps, clearance & mesh"),
        ];
        for (cat_lens, label) in categories {
            let row_rect = Rect { pos: dvec2(x0 - 4.0, y), size: dvec2(inner_w + 8.0, 20.0) };
            let active = lens == cat_lens;
            let hovered = self.hovered == Some(HitTarget::Lens(cat_lens));
            if active {
                self.draw_pill(cx, row_rect, self.color_selected, 4.0);
            } else if hovered {
                self.draw_pill(cx, row_rect, self.color_hover, 4.0);
            }
            self.hits.push(HitBox { rect: row_rect, target: HitTarget::Lens(cat_lens) });

            let (count, worst) = cat_stats(cat_lens);
            let dot_color = match worst {
                Some(s) => self.severity_color(s),
                None => self.color_ok,
            };
            self.draw_pill(
                cx,
                Rect { pos: dvec2(x0 + 2.0, y + 6.5), size: dvec2(7.0, 7.0) },
                dot_color,
                3.5,
            );

            self.draw_text.color = if active { self.color_active } else { self.color_text };
            self.draw_text.draw_abs(cx, dvec2(x0 + 15.0, y + 3.5), label);

            let badge = if count == 0 { "OK".to_string() } else { count.to_string() };
            let badge_w = (badge.len() as f64 * 6.5 + 10.0).max(24.0);
            let badge_x = x0 + inner_w - badge_w;
            let badge_bg = if count == 0 {
                vec4(self.color_ok.x, self.color_ok.y, self.color_ok.z, 0.16)
            } else {
                vec4(dot_color.x, dot_color.y, dot_color.z, 0.22)
            };
            self.draw_pill(
                cx,
                Rect { pos: dvec2(badge_x, y + 3.0), size: dvec2(badge_w, 14.0) },
                badge_bg,
                7.0,
            );
            self.draw_dim.color = if count == 0 { self.color_ok } else { dot_color };
            self.draw_dim.draw_abs(cx, dvec2(badge_x + 5.0, y + 3.5), &badge);

            y += 22.0;
        }
        y += 4.0;

        self.draw_divider(cx, x0, y + 2.0, inner_w);
        y += 8.0;

        // 3. Key physical geometry metrics across the plate.
        self.draw_head.color = self.color_dim;
        self.draw_head.draw_abs(cx, dvec2(x0, y), "MODEL METRICS");
        y += 16.0;

        let min_wall = report.objects.iter().filter_map(|o| o.min_wall_mm).reduce(f64::min);
        let bed_area: f64 = report.objects.iter().map(|o| o.stability.bed_contact_mm2.max(o.first_layer_area_mm2)).sum();
        let worst_margin = report
            .objects
            .iter()
            .filter(|o| o.stability.com_mm.is_some())
            .map(|o| o.stability.com_margin_mm)
            .reduce(f64::min);
        let steep_area: f64 = report.objects.iter().map(|o| o.overhang_area_mm2[1..].iter().sum::<f64>()).sum();
        let bad_edges: usize = report
            .objects
            .iter()
            .map(|o| o.open_edges + o.nonmanifold_edges + o.non_manifold_vertices + o.flipped_edges)
            .sum();

        let half_w = inner_w * 0.5;
        // Row A: Min wall | Steep overhang
        let (wall_str, wall_col) = match min_wall {
            Some(w) if w < report.thickness_config.critical_mm => (format!("{w:.2} mm!"), self.color_error),
            Some(w) if w < report.thickness_config.warn_mm => (format!("{w:.2} mm"), self.color_warning),
            Some(w) => (format!("{w:.2} mm"), self.color_text),
            None => (format!("≥ {:.1} mm", report.thickness_config.search_max_mm.max(2.0)), self.color_ok),
        };
        self.draw_dim.color = self.color_dim;
        self.draw_dim.draw_abs(cx, dvec2(x0, y), "Min wall:");
        self.draw_text.color = wall_col;
        self.draw_text.draw_abs(cx, dvec2(x0 + 54.0, y), &wall_str);

        let (oh_str, oh_col) = if steep_area > 20.0 {
            (format!("{steep_area:.0} mm²"), self.color_warning)
        } else if steep_area > 0.5 {
            (format!("{steep_area:.1} mm²"), self.color_text)
        } else {
            ("None".into(), self.color_ok)
        };
        self.draw_dim.color = self.color_dim;
        self.draw_dim.draw_abs(cx, dvec2(x0 + half_w, y), "Overhang:");
        self.draw_text.color = oh_col;
        self.draw_text.draw_abs(cx, dvec2(x0 + half_w + 58.0, y), &oh_str);
        y += 18.0;

        // Row B: Bed contact / Stability | Mesh health
        let (bed_str, bed_col) = if worst_margin.is_some_and(|m| m < -0.5) {
            ("Tipping!".into(), self.color_error)
        } else if bed_area > 0.5 {
            (format!("{bed_area:.0} mm²"), self.color_text)
        } else if report.objects.is_empty() {
            ("—".into(), self.color_dim)
        } else {
            ("Floating".into(), self.color_warning)
        };
        self.draw_dim.color = self.color_dim;
        self.draw_dim.draw_abs(cx, dvec2(x0, y), "Bed base:");
        self.draw_text.color = bed_col;
        self.draw_text.draw_abs(cx, dvec2(x0 + 54.0, y), &bed_str);

        let (mesh_str, mesh_col) = if report.objects.is_empty() {
            ("—".into(), self.color_dim)
        } else if bad_edges == 0 {
            ("Watertight".into(), self.color_ok)
        } else {
            (format!("{bad_edges} defects"), self.color_error)
        };
        self.draw_dim.color = self.color_dim;
        self.draw_dim.draw_abs(cx, dvec2(x0 + half_w, y), "Mesh:");
        self.draw_text.color = mesh_col;
        self.draw_text.draw_abs(cx, dvec2(x0 + half_w + 36.0, y), &mesh_str);
        y += 22.0;

        self.draw_divider(cx, x0, y + 2.0, inner_w);
        y += 8.0;

        // 4. Active surface heatmap color scale bar.
        let colors = lens.overlay().colors();
        let (left_lbl, right_lbl) = match lens {
            AnalysisLens::All => ("Safe", "Critical risk"),
            AnalysisLens::Overhangs => ("Supported", "90° / Bridge"),
            AnalysisLens::ThinWalls => ("≥ 2× nozzle", "< 1× nozzle"),
            AnalysisLens::Flimsy => ("Sturdy", "Snap / tip"),
            AnalysisLens::Gaps => ("Clear", "Fuses / defect"),
        };
        self.draw_dim.color = self.color_dim;
        self.draw_dim.draw_abs(cx, dvec2(x0, y), left_lbl);
        let right_w = right_lbl.len() as f64 * 5.8;
        self.draw_dim.draw_abs(cx, dvec2((x0 + inner_w - right_w).max(x0 + 70.0), y), right_lbl);
        let seg_w = (inner_w - 10.0) / 6.0;
        for (k, c) in colors.iter().enumerate() {
            self.draw_pill(
                cx,
                Rect { pos: dvec2(x0 + k as f64 * (seg_w + 2.0), y + 16.0), size: dvec2(seg_w, 8.0) },
                vec4(c[0], c[1], c[2], c[3]),
                2.0,
            );
        }
        y += 34.0;

        self.draw_divider(cx, x0, y + 2.0, inner_w);
        y += 8.0;

        // 5. Scrollable list of findings matching the active lens.
        let heading = if filtered.is_empty() {
            format!("FINDINGS · {}", lens.label().to_ascii_uppercase())
        } else {
            format!("FINDINGS ({}) · {}", filtered.len(), lens.label().to_ascii_uppercase())
        };
        self.draw_head.color = self.color_dim;
        self.draw_head.draw_abs(cx, dvec2(x0, y), &heading);
        y += 18.0;

        if wrapped_issues.is_empty() {
            let ok_rect = Rect { pos: dvec2(x0, y), size: dvec2(inner_w, 30.0) };
            self.draw_pill(
                cx,
                ok_rect,
                vec4(self.color_ok.x, self.color_ok.y, self.color_ok.z, 0.12),
                5.0,
            );
            self.draw_text.color = self.color_ok;
            let msg = if report.objects.is_empty() {
                "Add or open a model to inspect printability."
            } else {
                "No printing problems detected in this view."
            };
            self.draw_text.draw_abs(cx, dvec2(x0 + 10.0, y + 8.5), msg);
        } else {
            for (idx, iss, msg_lines, hint_lines) in &wrapped_issues {
                let row_h = 20.0 + (msg_lines.len() as f64) * 14.0 + (hint_lines.len() as f64) * 13.5 + 6.0;
                let row_rect = Rect { pos: dvec2(x0 - 4.0, y), size: dvec2(inner_w + 8.0, row_h) };
                let is_sel = picked == Some(*idx);
                let is_hov = self.hovered == Some(HitTarget::Issue(*idx))
                    || hovered_viewport_issue() == Some(*idx);
                if is_sel {
                    self.draw_pill(cx, row_rect, self.color_selected, 5.0);
                } else if is_hov {
                    self.draw_pill(cx, row_rect, self.color_hover, 5.0);
                }
                self.hits.push(HitBox { rect: row_rect, target: HitTarget::Issue(*idx) });

                let sev_col = self.severity_color(iss.severity);
                // Left severity accent stripe.
                self.draw_pill(
                    cx,
                    Rect { pos: dvec2(x0, y + 4.0), size: dvec2(3.0, row_h - 8.0) },
                    sev_col,
                    1.5,
                );

                let tx = x0 + 9.0;
                let title = issue_title(iss.kind);
                self.draw_bold.color = self.color_active;
                self.draw_bold.draw_abs(cx, dvec2(tx, y + 3.0), title);

                // Right-aligned metric badge (or object name on multi-part plates).
                let badge = issue_badge(iss).or_else(|| {
                    if multi_part {
                        iss.object.clone()
                    } else {
                        None
                    }
                });
                if let Some(b) = badge {
                    let bw = b.len() as f64 * 6.0 + 8.0;
                    let bx = (x0 + inner_w - bw).max(tx + 95.0);
                    self.draw_pill(
                        cx,
                        Rect { pos: dvec2(bx, y + 3.0), size: dvec2(bw, 14.0) },
                        vec4(sev_col.x, sev_col.y, sev_col.z, 0.18),
                        4.0,
                    );
                    self.draw_dim.color = sev_col;
                    self.draw_dim.draw_abs(cx, dvec2(bx + 4.0, y + 3.5), &b);
                }

                let mut ly = y + 20.0;
                self.draw_text.color = self.color_text;
                for line in msg_lines {
                    self.draw_text.draw_abs(cx, dvec2(tx, ly), line);
                    ly += 14.0;
                }
                if !hint_lines.is_empty() {
                    self.draw_dim.color = self.color_dim;
                    for line in hint_lines {
                        self.draw_dim.draw_abs(cx, dvec2(tx, ly), line);
                        ly += 13.5;
                    }
                }
                y += row_h + 4.0;
            }
        }

        DrawStep::done()
    }
}
