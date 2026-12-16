//! Floating Printability Analysis sidebar (`FabAnalysisSide`) for [`PlateMode::Analysis`].
//!
//! Structured like the Parts/Part sidebar (`FabEditorBar` with title, `FabSearch` filter,
//! flat `Repair mesh` header action, and minimize/expand chevron), an `"Only show problems"`
//! toggle, and folding `PropSection` accordions whose headers carry the active heatmap legend
//! pills (`Sturdy` … `Snap / tip`, etc.) and count badges on the right.

use crate::api::{AnalysisLens, AppState, PartAction, ShellAction};
use crate::print::trays::DrawFabChip;
use crate::print::PrintAction;
use fab_printability::{Issue, Report, Severity, SurfaceOverlay};
use makepad_widgets_core::*;
use std::cell::Cell;

thread_local! {
    /// Index into `state.print.report().issues` currently hovered in the Analysis sidebar,
    /// read by `FabToolOverlay` to pulse a matching 3D highlight reticle in the viewport.
    static HOVERED_ANALYSIS_ISSUE: Cell<Option<usize>> = const { Cell::new(None) };
    /// Index into `state.print.report().issues` currently hovered in the 3D viewport (`pick_marker`),
    /// read by both `FabToolOverlay` (for floating 3D callout pill) and `FabAnalysisFindings`.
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

/// Which category bucket an issue belongs to inside the Printability accordion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalysisBucket {
    Overhangs,
    ThinWalls,
    Flimsy,
    Gaps,
    Other,
}

impl AnalysisBucket {
    pub fn from_code(code: u32) -> Self {
        match code {
            1 => Self::Overhangs,
            2 => Self::ThinWalls,
            3 => Self::Flimsy,
            4 => Self::Gaps,
            _ => Self::Other,
        }
    }

    pub fn matches_kind(self, kind: &str) -> bool {
        match self {
            Self::Overhangs => AnalysisLens::Overhangs.matches_kind(kind),
            Self::ThinWalls => AnalysisLens::ThinWalls.matches_kind(kind),
            Self::Flimsy => AnalysisLens::Flimsy.matches_kind(kind),
            Self::Gaps => AnalysisLens::Gaps.matches_kind(kind),
            Self::Other => {
                !AnalysisLens::Overhangs.matches_kind(kind)
                    && !AnalysisLens::ThinWalls.matches_kind(kind)
                    && !AnalysisLens::Flimsy.matches_kind(kind)
                    && !AnalysisLens::Gaps.matches_kind(kind)
            }
        }
    }

    pub fn matches_lens(self, lens: AnalysisLens) -> bool {
        match (self, lens) {
            (_, AnalysisLens::All) => true,
            (Self::Overhangs, AnalysisLens::Overhangs) => true,
            (Self::ThinWalls, AnalysisLens::ThinWalls) => true,
            (Self::Flimsy, AnalysisLens::Flimsy) => true,
            (Self::Gaps, AnalysisLens::Gaps) => true,
            _ => false,
        }
    }

    pub fn overlay(self) -> SurfaceOverlay {
        match self {
            Self::Overhangs => SurfaceOverlay::Overhangs,
            Self::ThinWalls => SurfaceOverlay::ThinWalls,
            Self::Flimsy => SurfaceOverlay::Flimsy,
            Self::Gaps => SurfaceOverlay::Clearance,
            Self::Other => SurfaceOverlay::All,
        }
    }

    pub fn legend_labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Overhangs => ("Supported", "90°"),
            Self::ThinWalls => ("≥2×", "<1×"),
            Self::Flimsy => ("Sturdy", "Snap / tip"),
            Self::Gaps => ("Clear", "Fuses"),
            Self::Other => ("Safe", "Risk"),
        }
    }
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

/// Word-wrapping helper for sidebar text: wraps the complete string without
/// truncating or adding ellipses, splitting any over-long token at `max_chars`.
pub(crate) fn wrap_lines(text: &str, max_chars: usize) -> Vec<String> {
    let limit = max_chars.max(8);
    let mut lines: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let mut current = String::new();
        let mut current_len = 0usize;
        for word in para.split_whitespace() {
            let word_len = word.chars().count();
            if current.is_empty() {
                if word_len <= limit {
                    current.push_str(word);
                    current_len = word_len;
                } else {
                    for ch in word.chars() {
                        if current_len >= limit {
                            lines.push(std::mem::take(&mut current));
                            current_len = 0;
                        }
                        current.push(ch);
                        current_len += 1;
                    }
                }
            } else if current_len + 1 + word_len <= limit {
                current.push(' ');
                current.push_str(word);
                current_len += 1 + word_len;
            } else {
                lines.push(std::mem::take(&mut current));
                current_len = 0;
                if word_len <= limit {
                    current.push_str(word);
                    current_len = word_len;
                } else {
                    for ch in word.chars() {
                        if current_len >= limit {
                            lines.push(std::mem::take(&mut current));
                            current_len = 0;
                        }
                        current.push(ch);
                        current_len += 1;
                    }
                }
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}

/// Case-insensitive multi-word match against an issue's title, message, hint, or object name.
pub(crate) fn issue_matches_filter(issue: &Issue, filter_words: &[String]) -> bool {
    if filter_words.is_empty() {
        return true;
    }
    let title = issue_title(issue.kind).to_lowercase();
    let msg = issue.message.to_lowercase();
    let hint = issue.hint.to_lowercase();
    let obj = issue.object.as_deref().unwrap_or("").to_lowercase();
    filter_words.iter().all(|w| {
        title.contains(w.as_str())
            || msg.contains(w.as_str())
            || hint.contains(w.as_str())
            || obj.contains(w.as_str())
    })
}

/// Summary counts and repairability status for the floating Analysis card header.
pub fn analysis_summary(state: &AppState) -> (usize, usize, usize, bool) {
    let report = state.print.report();
    let counts = report.counts();
    let can_repair = report.issues.iter().any(|i| i.fix == Some("make_printable"));
    (counts[0], counts[1], counts[2], can_repair)
}

fn metrics_have_problems(report: &Report) -> bool {
    let min_wall = report.objects.iter().filter_map(|o| o.min_wall_mm).reduce(f64::min);
    let wall_bad = min_wall.is_some_and(|w| w < report.thickness_config.warn_mm);
    let steep_area: f64 = report.objects.iter().map(|o| o.overhang_area_mm2[1..].iter().sum::<f64>()).sum();
    let oh_bad = steep_area > 20.0;
    let bed_area: f64 = report.objects.iter().map(|o| o.stability.bed_contact_mm2.max(o.first_layer_area_mm2)).sum();
    let worst_margin = report
        .objects
        .iter()
        .filter(|o| o.stability.com_mm.is_some())
        .map(|o| o.stability.com_margin_mm)
        .reduce(f64::min);
    let bed_bad = worst_margin.is_some_and(|m| m < -0.5) || (!report.objects.is_empty() && bed_area <= 0.5);
    let bad_edges: usize = report
        .objects
        .iter()
        .map(|o| o.open_edges + o.nonmanifold_edges + o.non_manifold_vertices + o.flipped_edges)
        .sum();
    let mesh_bad = bad_edges > 0;
    wall_bad || oh_bad || bed_bad || mesh_bad
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabLegendPillsBase = #(FabLegendPills::register_widget(vm))
    mod.widgets.FabLegendPills = set_type_default() do mod.widgets.FabLegendPillsBase{
        width: Fit
        height: 18
        bucket: 0
        color_dim: fab.color_text_dim
        color_error: fab.color_error
        color_warning: fab.color_warning
        color_ok: vec4(0.28, 0.78, 0.46, 1.0)
        color_info: vec4(0.38, 0.72, 0.96, 1.0)
        draw_chip: mod.draw.DrawFabChip{ radius: 2.0 }
        draw_dim: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small - 0.5 }
        }
    }

    mod.widgets.FabAnalysisMetricsBase = #(FabAnalysisMetrics::register_widget(vm))
    mod.widgets.FabAnalysisMetrics = set_type_default() do mod.widgets.FabAnalysisMetricsBase{
        width: Fill
        height: Fit
        color_text: fab.color_text
        color_dim: fab.color_text_dim
        color_error: fab.color_error
        color_warning: fab.color_warning
        color_ok: vec4(0.28, 0.78, 0.46, 1.0)
        draw_text: mod.draw.DrawText{
            color: fab.color_text
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
        draw_dim: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
    }

    mod.widgets.FabAnalysisFindingsBase = #(FabAnalysisFindings::register_widget(vm))
    mod.widgets.FabAnalysisFindings = set_type_default() do mod.widgets.FabAnalysisFindingsBase{
        width: Fill
        height: Fit
        bucket: 1
        color_text: fab.color_text
        color_active: fab.color_text_active
        color_dim: fab.color_text_dim
        color_hover: vec4(1.0, 1.0, 1.0, 0.06)
        color_selected: vec4(0.18, 0.48, 0.92, 0.22)
        color_error: fab.color_error
        color_warning: fab.color_warning
        color_ok: vec4(0.28, 0.78, 0.46, 1.0)
        color_info: vec4(0.38, 0.72, 0.96, 1.0)
        draw_hit: mod.draw.DrawFabChip{ radius: 0.0 }
        draw_chip: mod.draw.DrawFabChip{ radius: 3.0 }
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

    let AnalysisSection = PropSection{
        grip: false
        margin: Inset{bottom: 4}
        header +: {hdr +: {
            title +: {text: ""}
            trail +: {
                width: Fit height: Fit flow: Right spacing: 4 align: Align{y: 0.5}
                legend := mod.widgets.FabLegendPills{}
            }
        }}
        body +: {flow: Down spacing: 4 padding: Inset{left: 6 right: 6 top: 4 bottom: 6}}
    }

    mod.widgets.FabAnalysisSideBase = #(FabAnalysisSide::register_widget(vm))
    mod.widgets.FabAnalysisSide = set_type_default() do mod.widgets.FabAnalysisSideBase{
        width: Fill
        height: Fit{max: FitBound.Rel{base: Base.Full factor: 1.0}}
        flow: Down
        // Header styled like the Parts/Part sidebar: title, inline search, flat Repair mesh action,
        // and minimize/expand chevron.
        side_bar := mod.widgets.FabEditorBar{
            padding: Inset{left: 4 right: 2}
            spacing: 4
            draw_bg +: { line: 0.0 }
            rule +: { visible: false }
            title := mod.widgets.FabLabel{
                width: Fit text: "Printability"
                draw_text +: { text_style: theme.font_bold{font_size: fab.font_size_ui} }
            }
            search := mod.widgets.FabSearch{
                width: Fill{min: 48}
                row +: { input +: { empty_text: "Filter" a11y: {label: "Filter printability"} } }
            }
            spacer := View{ visible: false width: Fill height: 1 }
            repair_tip := FabTip{ visible: false text: "Repair mesh defects automatically"
                repair := mod.widgets.FabButton{
                    height: 22
                    padding: Inset{left: 7 right: 7 top: 0 bottom: 0}
                    text: "Repair mesh"
                    a11y: {label: "Repair mesh"}
                }
            }
            close := mod.widgets.FabIconButton{
                width: 24 height: 22
                a11y: {label: "Minimize printability panel"}
                draw_icon +: { color: fab.color_flat_ink_dim svg: crate_resource("self://resources/icons/chevron_up.svg") }
            }
            open := mod.widgets.FabIconButton{
                visible: false
                width: 24 height: 22
                a11y: {label: "Expand printability panel"}
                draw_icon +: { color: fab.color_flat_ink_dim svg: crate_resource("self://resources/icons/chevron_down.svg") }
            }
        }
        body := View{
            width: Fill
            height: Fit{max: FitBound.Rel{base: Base.Unused factor: 1.0}}
            flow: Down
            clip_y: true
            spacing: 4
            controls := View{
                width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 6
                padding: Inset{left: 6 right: 6 top: 2 bottom: 2}
                only_problems := mod.widgets.FabCheckBox{
                    text: "Only show problems"
                    a11y: {label: "Only show problems"}
                }
                Filler{}
                status := mod.widgets.FabLabelSmall{ width: Fit text: "" }
            }
            findings_scroll := mod.widgets.FabScroll{
                height: Fit{max: FitBound.Rel{base: Base.Unused factor: 1.0}}
                fade_bottom: true
                padding: Inset{left: 2 right: 10 top: 2 bottom: 4}
                ready_banner := View{
                    visible: false
                    width: Fill height: Fit
                    padding: Inset{left: 10 right: 10 top: 8 bottom: 8}
                    margin: Inset{left: 2 right: 2 top: 2 bottom: 4}
                    show_bg: true
                    draw_bg +: {
                        color: vec4(0.28, 0.78, 0.46, 0.14)
                        pixel: fn() {
                            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                            sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, fab.radius)
                            sdf.fill(self.color)
                            return sdf.result
                        }
                    }
                    label := mod.widgets.FabLabelSmall{
                        width: Fill
                        text: "Ready to print — no problems found."
                        draw_text +: { color: vec4(0.28, 0.78, 0.46, 1.0) }
                    }
                }
                sec_metrics := AnalysisSection{
                    header +: {hdr +: {
                        title +: {text: "Model metrics"}
                        trail +: { legend +: { bucket: 0 } }
                    }}
                    body +: { metrics_view := mod.widgets.FabAnalysisMetrics{} }
                }
                sec_overhangs := AnalysisSection{
                    header +: {hdr +: {
                        title +: {text: "Overhangs"}
                        trail +: { legend +: { bucket: 1 } }
                    }}
                    body +: { list := mod.widgets.FabAnalysisFindings{ bucket: 1 } }
                }
                sec_thin := AnalysisSection{
                    header +: {hdr +: {
                        title +: {text: "Thin walls"}
                        trail +: { legend +: { bucket: 2 } }
                    }}
                    body +: { list := mod.widgets.FabAnalysisFindings{ bucket: 2 } }
                }
                sec_flimsy := AnalysisSection{
                    header +: {hdr +: {
                        title +: {text: "Flimsy"}
                        trail +: { legend +: { bucket: 3 } }
                    }}
                    body +: { list := mod.widgets.FabAnalysisFindings{ bucket: 3 } }
                }
                sec_gaps := AnalysisSection{
                    header +: {hdr +: {
                        title +: {text: "Gaps & mesh"}
                        trail +: { legend +: { bucket: 4 } }
                    }}
                    body +: { list := mod.widgets.FabAnalysisFindings{ bucket: 4 } }
                }
                sec_other := AnalysisSection{
                    visible: false
                    header +: {hdr +: {
                        title +: {text: "Other checks"}
                        trail +: { legend +: { bucket: 5 } }
                    }}
                    body +: { list := mod.widgets.FabAnalysisFindings{ bucket: 5 } }
                }
            }
        }
    }
}

/// Compact right-aligned header legend: `Sturdy [6 color pills] Snap / tip` + count badge
/// (or concise health pill for `Model metrics`).
#[derive(Script, ScriptHook, Widget)]
pub struct FabLegendPills {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    area: Area,
    /// `0` = Model metrics summary pill, `1..=5` = `AnalysisBucket`.
    #[live]
    bucket: u32,
    #[live]
    color_dim: Vec4f,
    #[live]
    color_error: Vec4f,
    #[live]
    color_warning: Vec4f,
    #[live]
    color_ok: Vec4f,
    #[live]
    color_info: Vec4f,
    #[live]
    draw_chip: DrawFabChip,
    #[live]
    draw_dim: DrawText,
    #[rust]
    filter_words: Vec<String>,
}

impl FabLegendPills {
    fn set_filter_words(&mut self, words: &[String]) {
        if self.filter_words != words {
            self.filter_words.clear();
            self.filter_words.extend_from_slice(words);
        }
    }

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
}

impl Widget for FabLegendPills {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(state) = scope.data.get::<AppState>() else {
            return DrawStep::done();
        };
        let report = state.print.report();
        if self.bucket == 0 {
            let (badge, col) = if report.objects.is_empty() {
                ("—".to_string(), self.color_dim)
            } else if metrics_have_problems(report) {
                ("Check".to_string(), self.color_warning)
            } else {
                ("OK".to_string(), self.color_ok)
            };
            let chars = badge.chars().count() as f64;
            let bw = (chars * 5.6 + 10.0).max(24.0);
            let rect = cx.walk_turtle(Walk {
                width: Size::Fixed(bw),
                height: Size::Fixed(18.0),
                margin: walk.margin,
                ..Default::default()
            });
            cx.add_rect_area(&mut self.area, rect);
            self.draw_pill(
                cx,
                Rect { pos: dvec2(rect.pos.x, rect.pos.y + 2.0), size: dvec2(bw, 14.0) },
                vec4(col.x, col.y, col.z, 0.18),
                7.0,
            );
            self.draw_dim.color = col;
            let tx = rect.pos.x + ((bw - chars * 5.4) * 0.5).max(4.0);
            self.draw_dim.draw_abs(cx, dvec2(tx, rect.pos.y + 3.0), &badge);
            return DrawStep::done();
        }

        let bucket = AnalysisBucket::from_code(self.bucket);
        let mut count = 0usize;
        let mut worst: Option<Severity> = None;
        for iss in &report.issues {
            if bucket.matches_kind(iss.kind) && issue_matches_filter(iss, &self.filter_words) {
                count += 1;
                worst = Some(match worst {
                    Some(w) if w <= iss.severity => w,
                    _ => iss.severity,
                });
            }
        }
        let (left_lbl, right_lbl) = bucket.legend_labels();
        let left_w = left_lbl.chars().count() as f64 * 5.4;
        let right_w = right_lbl.chars().count() as f64 * 5.4;
        let seg_w = 7.0;
        let seg_gap = 1.5;
        let pills_w = 6.0 * seg_w + 5.0 * seg_gap;
        let badge = if count == 0 { "OK".to_string() } else { count.to_string() };
        let badge_chars = badge.chars().count() as f64;
        let badge_w = (badge_chars * 5.6 + 10.0).max(22.0);
        let total_w = left_w + 4.0 + pills_w + 4.0 + right_w + 6.0 + badge_w;

        let rect = cx.walk_turtle(Walk {
            width: Size::Fixed(total_w),
            height: Size::Fixed(18.0),
            margin: walk.margin,
            ..Default::default()
        });
        cx.add_rect_area(&mut self.area, rect);

        let mut x = rect.pos.x;
        let y = rect.pos.y;
        self.draw_dim.color = vec4(self.color_dim.x, self.color_dim.y, self.color_dim.z, 0.85);
        self.draw_dim.draw_abs(cx, dvec2(x, y + 3.0), left_lbl);
        x += left_w + 4.0;

        let colors = bucket.overlay().colors();
        for (k, c) in colors.iter().enumerate() {
            self.draw_pill(
                cx,
                Rect { pos: dvec2(x + k as f64 * (seg_w + seg_gap), y + 6.0), size: dvec2(seg_w, 6.0) },
                vec4(c[0], c[1], c[2], c[3]),
                2.0,
            );
        }
        x += pills_w + 4.0;

        self.draw_dim.color = vec4(self.color_dim.x, self.color_dim.y, self.color_dim.z, 0.85);
        self.draw_dim.draw_abs(cx, dvec2(x, y + 3.0), right_lbl);
        x += right_w + 6.0;

        let badge_col = match worst {
            Some(s) => self.severity_color(s),
            None => self.color_ok,
        };
        let badge_bg = if count == 0 {
            vec4(self.color_ok.x, self.color_ok.y, self.color_ok.z, 0.16)
        } else {
            vec4(badge_col.x, badge_col.y, badge_col.z, 0.22)
        };
        self.draw_pill(
            cx,
            Rect { pos: dvec2(x, y + 2.0), size: dvec2(badge_w, 14.0) },
            badge_bg,
            7.0,
        );
        self.draw_dim.color = badge_col;
        let tx = x + ((badge_w - badge_chars * 5.4) * 0.5).max(4.0);
        self.draw_dim.draw_abs(cx, dvec2(tx, y + 3.0), &badge);
        DrawStep::done()
    }
}

/// Physical model metrics block inside the `Model metrics` folding section.
#[derive(Script, ScriptHook, Widget)]
pub struct FabAnalysisMetrics {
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
    color_dim: Vec4f,
    #[live]
    color_error: Vec4f,
    #[live]
    color_warning: Vec4f,
    #[live]
    color_ok: Vec4f,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_dim: DrawText,
    #[rust]
    only_problems: bool,
}

impl Widget for FabAnalysisMetrics {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let Some(state) = scope.data.get::<AppState>() else {
            return DrawStep::done();
        };
        let report = state.print.report();
        let width = cx.turtle().inner_rect().size.x.max(200.0);
        let pad_x = 4.0;
        let inner_w = (width - pad_x * 2.0).max(160.0);

        let lw = if report.line_width > 0.0 { report.line_width } else { 0.4 };
        let lh = if report.first_layer_height > 0.0 { report.first_layer_height } else { 0.2 };
        let oh = if report.overhang_limit > 0.0 { report.overhang_limit } else { 45.0 };
        let mat = if report.filament_kind.is_empty() { "PLA" } else { &report.filament_kind };
        let spec_line = format!("{lw:.2} mm nozzle · {lh:.2} mm layer · {oh:.0}° limit · {mat}");
        let spec_lines = wrap_lines(&spec_line, (inner_w / 6.0).floor().max(24.0) as usize);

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

        let (wall_str, wall_col, wall_bad) = match min_wall {
            Some(w) if w < report.thickness_config.critical_mm => (format!("{w:.2} mm!"), self.color_error, true),
            Some(w) if w < report.thickness_config.warn_mm => (format!("{w:.2} mm"), self.color_warning, true),
            Some(w) => (format!("{w:.2} mm"), self.color_text, false),
            None => (format!("≥ {:.1} mm", report.thickness_config.search_max_mm.max(2.0)), self.color_ok, false),
        };
        let (oh_str, oh_col, oh_bad) = if steep_area > 20.0 {
            (format!("{steep_area:.0} mm²"), self.color_warning, true)
        } else if steep_area > 0.5 {
            (format!("{steep_area:.1} mm²"), self.color_text, false)
        } else {
            ("None".into(), self.color_ok, false)
        };
        let (bed_str, bed_col, bed_bad) = if worst_margin.is_some_and(|m| m < -0.5) {
            ("Tipping!".into(), self.color_error, true)
        } else if bed_area > 0.5 {
            (format!("{bed_area:.0} mm²"), self.color_text, false)
        } else if report.objects.is_empty() {
            ("—".into(), self.color_dim, false)
        } else {
            ("Floating".into(), self.color_warning, true)
        };
        let (mesh_str, mesh_col, mesh_bad) = if report.objects.is_empty() {
            ("—".into(), self.color_dim, false)
        } else if bad_edges == 0 {
            ("Watertight".into(), self.color_ok, false)
        } else {
            (format!("{bad_edges} defects"), self.color_error, true)
        };

        let items: Vec<(&str, String, Vec4f)> = [
            ("Min wall:", wall_str, wall_col, wall_bad),
            ("Overhang:", oh_str, oh_col, oh_bad),
            ("Bed base:", bed_str, bed_col, bed_bad),
            ("Mesh:", mesh_str, mesh_col, mesh_bad),
        ]
        .into_iter()
        .filter(|(_, _, _, bad)| !self.only_problems || *bad)
        .map(|(k, v, c, _)| (k, v, c))
        .collect();

        let metric_rows = (items.len() + 1) / 2;
        let spec_h = if self.only_problems { 0.0 } else { (spec_lines.len().max(1) as f64) * 14.0 + 4.0 };
        let total_h = spec_h + (metric_rows as f64) * 18.0 + 2.0;

        let rect = cx.walk_turtle(Walk {
            width: walk.width,
            height: Size::Fixed(total_h),
            margin: walk.margin,
            ..Default::default()
        });
        cx.add_rect_area(&mut self.area, rect);
        let x0 = rect.pos.x + pad_x;
        let mut y = rect.pos.y;
        if !self.only_problems {
            self.draw_dim.color = self.color_dim;
            for line in &spec_lines {
                self.draw_dim.draw_abs(cx, dvec2(x0, y), line);
                y += 14.0;
            }
            y += 4.0;
        }
        let half_w = inner_w * 0.5;
        for pair in items.chunks(2) {
            for (col_idx, (lbl, val, col)) in pair.iter().enumerate() {
                let cx_pos = x0 + col_idx as f64 * half_w;
                self.draw_dim.color = self.color_dim;
                self.draw_dim.draw_abs(cx, dvec2(cx_pos, y), lbl);
                let val_off = (lbl.chars().count() as f64 * 5.8 + 4.0).max(40.0);
                self.draw_text.color = *col;
                self.draw_text.draw_abs(cx, dvec2(cx_pos + val_off, y), val);
            }
            y += 18.0;
        }
        DrawStep::done()
    }
}

struct HitBox {
    rect: Rect,
    issue_idx: usize,
}

/// Full-text wrapped findings list for a single printability category accordion section.
#[derive(Script, ScriptHook, Widget)]
pub struct FabAnalysisFindings {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    area: Area,
    #[live]
    bucket: u32,
    #[live]
    color_text: Vec4f,
    #[live]
    color_active: Vec4f,
    #[live]
    color_dim: Vec4f,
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
    draw_bold: DrawText,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_dim: DrawText,
    #[rust]
    hits: Vec<HitBox>,
    #[rust]
    hovered: Option<usize>,
    #[rust]
    filter_words: Vec<String>,
}

impl FabAnalysisFindings {
    fn set_filter_words(&mut self, words: &[String]) {
        if self.filter_words != words {
            self.filter_words.clear();
            self.filter_words.extend_from_slice(words);
        }
    }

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
}

impl Widget for FabAnalysisFindings {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(fe) | Hit::FingerHoverOver(fe) => {
                let next = self.hits.iter().find(|h| h.rect.contains(fe.abs)).map(|h| h.issue_idx);
                if next != self.hovered {
                    self.hovered = next;
                    set_hovered_issue(next);
                    cx.set_cursor(if next.is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                    self.area.redraw(cx);
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
            }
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
                    cx.action(PrintAction::SelectIssue(hit.issue_idx));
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
        let bucket = AnalysisBucket::from_code(self.bucket);
        let picked = state.print.picked_issue;
        let multi_part = state.plate.parts.len() > 1;

        let width = cx.turtle().inner_rect().size.x.max(200.0);
        let pad_x = 4.0;
        let inner_w = (width - pad_x * 2.0).max(150.0);
        let max_chars = ((inner_w - 14.0) / 6.0).floor().max(22.0) as usize;

        let filtered: Vec<(usize, &Issue, Vec<String>, Vec<String>)> = report
            .issues
            .iter()
            .enumerate()
            .filter(|(_, iss)| bucket.matches_kind(iss.kind) && issue_matches_filter(iss, &self.filter_words))
            .map(|(idx, iss)| {
                let msg_lines = wrap_lines(&iss.message, max_chars);
                let hint_lines = if iss.hint.trim().is_empty() {
                    Vec::new()
                } else {
                    wrap_lines(&iss.hint, max_chars)
                };
                (idx, iss, msg_lines, hint_lines)
            })
            .collect();

        let mut total_h = 0.0;
        if filtered.is_empty() {
            total_h += 24.0;
        } else {
            for (_, _, msg_l, hint_l) in &filtered {
                total_h += 20.0 + (msg_l.len() as f64) * 14.0 + (hint_l.len() as f64) * 13.5 + 10.0;
            }
        }

        let rect = cx.walk_turtle(Walk {
            width: walk.width,
            height: Size::Fixed(total_h),
            margin: walk.margin,
            ..Default::default()
        });
        cx.add_rect_area(&mut self.area, rect);
        self.draw_hit.fill = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_hit.ring = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_hit.draw_abs(cx, rect);
        self.area = self.draw_hit.area();
        self.hits.clear();

        let x0 = rect.pos.x + pad_x;
        let mut y = rect.pos.y;

        if filtered.is_empty() {
            self.draw_dim.color = self.color_ok;
            self.draw_dim.draw_abs(cx, dvec2(x0 + 4.0, y + 4.0), "No issues detected.");
            return DrawStep::done();
        }

        for (idx, iss, msg_lines, hint_lines) in &filtered {
            let row_h = 20.0 + (msg_lines.len() as f64) * 14.0 + (hint_lines.len() as f64) * 13.5 + 6.0;
            let row_rect = Rect { pos: dvec2(x0 - 4.0, y), size: dvec2(inner_w + 8.0, row_h) };
            let is_sel = picked == Some(*idx);
            let is_hov = self.hovered == Some(*idx) || hovered_viewport_issue() == Some(*idx);
            if is_sel {
                self.draw_pill(cx, row_rect, self.color_selected, 5.0);
            } else if is_hov {
                self.draw_pill(cx, row_rect, self.color_hover, 5.0);
            }
            self.hits.push(HitBox { rect: row_rect, issue_idx: *idx });

            let sev_col = self.severity_color(iss.severity);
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

            let badge = issue_badge(iss).or_else(|| if multi_part { iss.object.clone() } else { None });
            if let Some(b) = badge {
                let bw = b.chars().count() as f64 * 6.0 + 8.0;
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
        DrawStep::done()
    }
}

/// Duration (seconds) of the floating Printability sidebar's smooth fold/unfold animation.
const ANALYSIS_FOLD_TIME: f64 = 0.22;

/// Complete floating Printability Analysis sidebar (header with search & flat Repair button,
/// `"Only show problems"` toggle, and folding `PropSection` accordions inside a scrollable body).
#[derive(Script, ScriptHook, Widget)]
pub struct FabAnalysisSide {
    #[deref]
    view: View,
    #[rust]
    filter: String,
    #[rust]
    only_problems: bool,
    #[rust]
    initialized_folds: bool,
    #[rust]
    last_lens: Option<AnalysisLens>,
    #[rust]
    minimized: Option<bool>,
    #[rust]
    fold: Option<(std::time::Instant, bool)>,
    #[rust]
    fold_next_frame: NextFrame,
    #[rust]
    body_h: f64,
    #[rust]
    body_walk_h: Option<Size>,
}

impl FabAnalysisSide {
    pub fn set_scroll_max_h(&mut self, cx: &mut Cx, max_h: f64) {
        if let Some(mut scroll) = self.view.widget(cx, ids!(body.findings_scroll)).borrow_mut::<ScrollShadowView>() {
            scroll.walk.height = Size::Fit {
                min: None,
                max: Some(FitBound::Abs(max_h)),
            };
        }
    }

    pub fn reset_scroll(&mut self, cx: &mut Cx) {
        if let Some(mut scroll) = self.view.widget(cx, ids!(body.findings_scroll)).borrow_mut::<ScrollShadowView>() {
            scroll.set_scroll(cx, dvec2(0.0, 0.0));
        }
    }

    pub fn sync(&mut self, cx: &mut Cx, state: &AppState) {
        let expanded = state.ui.analysis_sidebar;
        let report = state.print.report();
        let (err_n, warn_n, info_n, can_repair) = analysis_summary(state);
        let lens = state.ui.analysis_lens;
        let words: Vec<String> = self.filter.split_whitespace().map(|w| w.to_lowercase()).collect();

        // Header bar (matches Parts/Part sidebar).
        let bar = self.view.view(cx, ids!(side_bar));
        bar.widget(cx, ids!(search)).set_visible(cx, expanded);
        bar.widget(cx, ids!(spacer)).set_visible(cx, !expanded);
        bar.widget(cx, ids!(repair_tip)).set_visible(cx, expanded && can_repair);
        bar.widget(cx, ids!(close)).set_visible(cx, expanded);
        bar.widget(cx, ids!(open)).set_visible(cx, !expanded);

        let body = self.view.view(cx, ids!(body));
        let minimized = !expanded;
        if self.minimized.is_some_and(|m| m != minimized) {
            self.fold = Some((std::time::Instant::now(), !minimized));
        }
        self.minimized = Some(minimized);
        match self.fold {
            Some((since, opening)) => {
                let f = (since.elapsed().as_secs_f64() / ANALYSIS_FOLD_TIME).clamp(0.0, 1.0);
                let eased = f * f * (3.0 - 2.0 * f);
                let k = if opening { eased } else { 1.0 - eased };
                if let Some(mut b) = body.borrow_mut() {
                    let own = *self.body_walk_h.get_or_insert(b.walk.height);
                    b.walk.height = if f >= 1.0 {
                        own
                    } else {
                        Size::Fixed((self.body_h * k).max(0.0))
                    };
                }
                if f >= 1.0 {
                    self.fold = None;
                    body.set_visible(cx, expanded);
                } else {
                    body.set_visible(cx, true);
                    self.fold_next_frame = cx.new_next_frame();
                }
            }
            None => body.set_visible(cx, expanded),
        }
        if !expanded && self.fold.is_none() {
            return;
        }

        let status_text = if state.plate.parts.is_empty() {
            String::new()
        } else if err_n == 0 && warn_n == 0 && info_n == 0 {
            "Ready to print".to_string()
        } else {
            let mut parts_str = Vec::new();
            if err_n > 0 {
                parts_str.push(format!("{err_n} error{}", if err_n == 1 { "" } else { "s" }));
            }
            if warn_n > 0 {
                parts_str.push(format!("{warn_n} warning{}", if warn_n == 1 { "" } else { "s" }));
            }
            if err_n == 0 && warn_n == 0 && info_n > 0 {
                parts_str.push(format!("{info_n} note{}", if info_n == 1 { "" } else { "s" }));
            }
            parts_str.join(" · ")
        };
        body.label(cx, ids!(controls.status)).set_text(cx, &status_text);
        let cb = body.check_box(cx, ids!(controls.only_problems));
        if cb.active(cx) != self.only_problems {
            cb.set_active(cx, self.only_problems, Animate::No);
        }

        let scroll = body.view(cx, ids!(findings_scroll));
        let metrics_problems = metrics_have_problems(report);
        let metrics_match_filter = words.is_empty()
            || words.iter().all(|w| "model metrics wall overhang bed mesh nozzle layer".contains(w.as_str()));
        let show_metrics = !report.objects.is_empty()
            && metrics_match_filter
            && (!self.only_problems || metrics_problems);
        let sec_metrics = scroll.widget(cx, ids!(sec_metrics));
        sec_metrics.set_visible(cx, show_metrics);
        if let Some(mut m) = sec_metrics.widget(cx, ids!(metrics_view)).borrow_mut::<FabAnalysisMetrics>() {
            m.only_problems = self.only_problems;
        }
        if !self.initialized_folds {
            sec_metrics.as_prop_section().set_is_open(cx, true, Animate::No);
        }

        let lens_changed = self.last_lens != Some(lens);
        if lens_changed {
            self.last_lens = Some(lens);
            self.reset_scroll(cx);
        }

        let sections = [
            (ids!(sec_overhangs), AnalysisBucket::Overhangs),
            (ids!(sec_thin), AnalysisBucket::ThinWalls),
            (ids!(sec_flimsy), AnalysisBucket::Flimsy),
            (ids!(sec_gaps), AnalysisBucket::Gaps),
            (ids!(sec_other), AnalysisBucket::Other),
        ];

        let mut any_section_visible = show_metrics;
        for (sec_id, bucket) in sections {
            let count = report
                .issues
                .iter()
                .filter(|iss| bucket.matches_kind(iss.kind) && issue_matches_filter(iss, &words))
                .count();
            let lens_ok = bucket.matches_lens(lens);
            let show = if bucket == AnalysisBucket::Other {
                lens_ok && count > 0
            } else if !words.is_empty() || self.only_problems {
                lens_ok && count > 0
            } else {
                lens_ok
            };
            let sec = scroll.widget(cx, sec_id);
            sec.set_visible(cx, show);
            if show {
                any_section_visible = true;
            }
            if let Some(mut lg) = sec.as_prop_section().header().widget(cx, ids!(hdr.trail.legend)).borrow_mut::<FabLegendPills>() {
                lg.set_filter_words(&words);
            }
            if let Some(mut list) = sec.widget(cx, ids!(list)).borrow_mut::<FabAnalysisFindings>() {
                list.set_filter_words(&words);
            }
            if !self.initialized_folds {
                sec.as_prop_section().set_is_open(cx, count > 0, Animate::No);
            } else if lens_changed && lens != AnalysisLens::All && bucket.matches_lens(lens) {
                sec.as_prop_section().set_is_open(cx, true, Animate::No);
            }
        }
        self.initialized_folds = true;

        let banner = scroll.view(cx, ids!(ready_banner));
        let show_banner = !any_section_visible || report.objects.is_empty();
        banner.set_visible(cx, show_banner);
        if show_banner {
            let msg = if report.objects.is_empty() {
                "Add or open a model to inspect printability."
            } else if !words.is_empty() {
                "No findings match the current filter."
            } else {
                "Ready to print — no problems found."
            };
            banner.label(cx, ids!(label)).set_text(cx, msg);
        }
    }
}

impl Widget for FabAnalysisSide {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.fold_next_frame.is_event(event).is_some() {
            self.view.redraw(cx);
        }
        let sections = [
            self.view.widget(cx, ids!(body.findings_scroll.sec_metrics)),
            self.view.widget(cx, ids!(body.findings_scroll.sec_overhangs)),
            self.view.widget(cx, ids!(body.findings_scroll.sec_thin)),
            self.view.widget(cx, ids!(body.findings_scroll.sec_flimsy)),
            self.view.widget(cx, ids!(body.findings_scroll.sec_gaps)),
            self.view.widget(cx, ids!(body.findings_scroll.sec_other)),
        ];
        crate::ui::widgets::section_headers(cx, event, &sections);
        self.view.handle_event(cx, event, scope);

        let Event::Actions(actions) = event else { return };
        if self.view.button(cx, ids!(side_bar.close)).clicked(actions) {
            cx.action(ShellAction::AnalysisSidebar(false));
        }
        if self.view.button(cx, ids!(side_bar.open)).clicked(actions) {
            cx.action(ShellAction::AnalysisSidebar(true));
        }
        if self.view.button(cx, ids!(side_bar.repair_tip.repair)).clicked(actions) {
            if let Some(state) = scope.data.get::<AppState>() {
                let target = state
                    .print
                    .report()
                    .issues
                    .iter()
                    .find(|i| i.fix == Some("make_printable"))
                    .and_then(|i| i.object.clone())
                    .or_else(|| state.plate.parts.first().map(|p| p.object.clone()));
                if let Some(object) = target {
                    cx.action(PartAction::MakePrintable { object });
                }
            }
        }
        if let Some(text) = self.view.text_input(cx, ids!(side_bar.search.row.input)).changed(actions) {
            if self.filter != text {
                self.filter = text;
                if let Some(state) = scope.data.get::<AppState>() {
                    self.sync(cx, state);
                }
                self.view.redraw(cx);
            }
        }
        if let Some(on) = self.view.check_box(cx, ids!(body.controls.only_problems)).changed(actions) {
            if self.only_problems != on {
                self.only_problems = on;
                if let Some(state) = scope.data.get::<AppState>() {
                    self.sync(cx, state);
                }
                self.view.redraw(cx);
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if let Some(state) = scope.data.get::<AppState>() {
            self.sync(cx, state);
        }
        let step = self.view.draw_walk(cx, scope, walk);
        if self.fold.is_none() && self.minimized == Some(false) {
            let h = self.view.view(cx, ids!(body)).area().rect(cx).size.y;
            if h > 1.0 {
                self.body_h = h;
            }
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::{issue_matches_filter, wrap_lines};
    use fab_printability::{Footprint, Issue, Severity};

    #[test]
    fn wrap_lines_preserves_every_word_without_ellipses() {
        let text = "Thin unbraced wall or tab can wobble during printing and snap in use: thicken to at least 1.6 mm or add a rib/gusset along the base to stiffen it.";
        let lines = wrap_lines(text, 40);
        assert!(lines.len() >= 4, "long hint wraps onto as many lines as needed: {lines:?}");
        for line in &lines {
            assert!(!line.contains('…') && !line.contains("..."), "must never truncate with ellipsis: {line:?}");
            assert!(line.chars().count() <= 40, "line fits within column width: {line:?}");
        }
        assert_eq!(lines.join(" "), text, "no words dropped");
    }

    #[test]
    fn wrap_lines_handles_multibyte_utf8_and_long_tokens() {
        let text = "Unbraced thin fin/tab: 0.10 mm thick × 25.3 mm span (253.4:1) — Ø 1.20 mm";
        let lines = wrap_lines(text, 28);
        assert_eq!(lines.join(" "), text);
        let long_token = "a".repeat(65);
        let split = wrap_lines(&long_token, 20);
        assert_eq!(split.concat(), long_token);
        assert!(split.iter().all(|l| l.chars().count() <= 20));
    }

    #[test]
    fn issue_filter_matches_title_message_hint_and_object() {
        let iss = Issue {
            kind: "flimsy_detail",
            severity: Severity::Error,
            object: Some("bracket_left".into()),
            at_mm: [0.0, 0.0, 10.0],
            footprint: Footprint::square([0.0, 0.0, 10.0], 2.0),
            layer: None,
            layer_to: None,
            measure: 24.0,
            message: "Unbraced thin fin/tab: 0.20 mm thick".into(),
            hint: "Add a stiffening gusset".into(),
            fix: None,
            area_mm2: 0.0,
            lowest_z: 0.0,
            highest_z: 10.0,
            flags: 0,
        };
        assert!(issue_matches_filter(&iss, &[]));
        assert!(issue_matches_filter(&iss, &["flimsy".into(), "gusset".into()]));
        assert!(issue_matches_filter(&iss, &["bracket".into()]));
        assert!(!issue_matches_filter(&iss, &["overhang".into()]));
    }
}
