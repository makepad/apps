//! The page's own controls: a formula whose numbers can be dragged, a slider, and a word in a coloured pill.

use crate::engine::Knob;
use makepad_maths_core::doc::{Block, BlockKind, Control, Formula};
use makepad_maths_core::syntax::{typeset, OccId, Syntax, SyntaxKind, SyntaxNode};
use makepad_widgets::makepad_draw::shader::draw_vector::DrawVector;
use makepad_widgets::makepad_draw::vector::{LineCap, LineJoin};
use makepad_widgets::makepad_latex_math::MathNode;
use makepad_widgets::math_view::MathView;
use makepad_widgets::*;
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*

    mod.widgets.FormulaViewBase = #(FormulaView::register_widget(vm))
    mod.widgets.FormulaView = set_type_default() do mod.widgets.FormulaViewBase{
        width: Fill
        height: Fit
        font_size: 13.0
        math: MathView{color: mod.maths.ink baseline_offset: 0.0}
        draw_code +: {color: mod.maths.ink_dim text_style: theme.font_code{font_size: 10 line_spacing: 1.45}}
        draw_mark +: {
            color: mod.maths.cyan
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, 3.0)
                sdf.fill(vec4(self.color.xyz, 0.22))
                sdf.box(0.0, self.rect_size.y - 2.0, self.rect_size.x, 2.0, 1.0)
                return sdf.fill(self.color)
            }
        }
    }

    mod.widgets.ValueSliderBase = #(ValueSlider::register_widget(vm))
    mod.widgets.ValueSlider = set_type_default() do mod.widgets.ValueSliderBase{
        width: Fill
        height: 28
        track: mod.maths.line
        accent: mod.maths.cyan
        knob: mod.maths.ink
        ink: mod.maths.ink
        ink_dim: mod.maths.ink_dim
        draw_text +: {text_style: theme.font_regular{font_size: 9.5}}
    }

    mod.widgets.BarBase = #(Bar::register_widget(vm))
    mod.widgets.Bar = set_type_default() do mod.widgets.BarBase{
        width: 3
        height: 24
        draw_bg +: {
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, 1.0)
                return sdf.fill(self.color)
            }
        }
    }

    mod.draw.DrawDial = mod.std.set_type_default() do #(DrawDial::script_shader(vm)){..mod.draw.DrawQuad}
    // A ring for a chapter: empty, and full with a tick once it is done.
    mod.widgets.DialBase = #(Dial::register_widget(vm))
    mod.widgets.Tick = set_type_default() do mod.widgets.DialBase{
        width: 16
        height: 16
        draw_bg +: {
            color: mod.maths.teal
            line: uniform(mod.maths.line)
            on: uniform(mod.maths.on_accent)
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                let c = self.rect_size * 0.5
                let glow = exp(-length(self.pos * self.rect_size - c) * 0.34) * 0.55 * self.value
                sdf.circle(c.x, c.y, 5.6)
                sdf.fill_keep(vec4(self.color.xyz, self.value))
                sdf.stroke(mix(self.line, self.color, self.value), 1.2)
                sdf.move_to(c.x - 2.7, c.y + 0.2)
                sdf.line_to(c.x - 0.7, c.y + 2.2)
                sdf.line_to(c.x + 2.8, c.y - 2.0)
                sdf.stroke(vec4(self.on.xyz, self.value), 1.4)
                return sdf.result + vec4(self.color.xyz * glow, glow) * (1.0 - sdf.result.w)
            }
        }
    }
    // How much of a course is done.
    mod.widgets.Meter = mod.widgets.DialBase{
        width: Fill
        height: 6
        draw_bg +: {
            color: mod.maths.teal
            line: uniform(mod.maths.line)
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, self.rect_size.y * 0.25)
                sdf.fill(self.line)
                sdf.box(0.0, 0.0, max(self.rect_size.x * self.value, 0.01), self.rect_size.y, self.rect_size.y * 0.25)
                return sdf.fill(vec4(self.color.xyz, step(0.001, self.value)))
            }
        }
    }

    mod.widgets.StepDotsBase = #(StepDots::register_widget(vm))
    mod.widgets.StepDots = set_type_default() do mod.widgets.StepDotsBase{
        width: Fill
        height: 18
        now: mod.maths.cyan
        done: mod.maths.teal
        rest: mod.maths.faint
    }

    mod.widgets.PillBase = #(Pill::register_widget(vm))
    mod.widgets.Pill = set_type_default() do mod.widgets.PillBase{
        width: Fit
        height: 20
        draw_bg +: {
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, self.rect_size.y * 0.25)
                sdf.fill_keep(vec4(self.color.xyz, 0.14))
                return sdf.stroke(vec4(self.color.xyz, 0.45), 1.0)
            }
        }
        draw_text +: {text_style: theme.font_bold{font_size: 8.5}}
    }
}

/// How a formula is shown: set as mathematics, or as the text it is where that would be harder to read.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Math(MathNode),
    Code(String),
}

/// Calls that hold drawing instructions rather than a formula.
const DRAWING: &[&str] = &["graphics", "graphics_3d", "graphics_row", "graphics_column", "graphics_grid", "geo_graphics", "show", "manipulate", "audio", "sound"];

pub fn call_head(node: &SyntaxNode) -> Option<(&str, &[SyntaxNode])> {
    let SyntaxKind::Call = node.kind else { return None };
    let (head, args) = node.children.split_first()?;
    if let SyntaxKind::Name(name) = &head.kind { Some((name, args)) } else { None }
}

/// Whether a function draws data or functions, with its options as an object at the end.
pub fn is_plot(name: &str) -> bool {
    name.contains("plot") || name.ends_with("chart") || name == "histogram"
}

/// The value a definition gives its name: of one with a slider the number that slides.
pub fn value_node(root: &SyntaxNode) -> Option<&SyntaxNode> {
    let SyntaxKind::Define(_) = root.kind else { return None };
    let value = root.children.first()?;
    match call_head(value) {
        Some(("slider", [number, ..])) => Some(number),
        _ => Some(value),
    }
}

pub fn setting(block: &Block, formula: &Formula) -> Setting {
    let code = || {
        let text: String = block.text[formula.span.clone()].split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().count() > 66 { text.chars().take(65).chain(['…']).collect() } else { text }
    };
    let Ok(syntax) = &formula.syntax else { return Setting::Code(code()) };
    // A slider is drawn below its number.
    if let (Some(_), Some(number)) = (block.control(), value_node(&syntax.root)) {
        let mut root = syntax.root.clone();
        root.children = vec![number.clone()];
        return Setting::Math(MathNode::Group(typeset::syntax(&Syntax { source: syntax.source.clone(), root })));
    }
    match call_head(&syntax.root) {
        Some((head, _)) if DRAWING.contains(&head) => Setting::Code(code()),
        Some((head, args)) if is_plot(head) => {
            // The options say how it looks, which the picture shows.
            let mut root = syntax.root.clone();
            root.children.truncate(1 + args.iter().take_while(|a| !matches!(a.kind, SyntaxKind::Object(_))).count());
            let kept = Syntax { source: syntax.source.clone(), root };
            Setting::Math(MathNode::Group(typeset::syntax(&kept)))
        }
        _ if block.text[formula.span.clone()].len() > 400 => Setting::Code(code()),
        _ => Setting::Math(MathNode::Group(typeset::syntax(syntax))),
    }
}

/// A slider's step: its own, or a round one fine enough for the screen.
pub fn step_of(c: &Control) -> f64 {
    c.step.filter(|s| *s > 0.0).unwrap_or_else(|| 10f64.powf(((c.max - c.min).abs() / 400.0).log10().floor()))
}

/// `value` on the grid of a control's steps, with the digits the step has.
pub fn stepped(c: &Control, value: f64) -> String {
    let step = step_of(c);
    let value = (c.min + ((value - c.min) / step).round() * step).clamp(c.min.min(c.max), c.max.max(c.min));
    digits_of(value, step)
}

fn digits_of(value: f64, step: f64) -> String {
    let digits = (0..12).find(|d| {
        let scaled = step * 10f64.powi(*d);
        (scaled - scaled.round()).abs() < 1e-6 * scaled.abs().max(1e-300) && scaled.round() != 0.0
    }).unwrap_or(12) as usize;
    let text = format!("{value:.digits$}");
    if text.trim_start_matches(['-', '0', '.']).is_empty() { "0".into() } else { text }
}

/// The number of `a = 2` or `a = slider(2, 0..5)`, and where it is within the block.
pub fn defined_value(block: &Block) -> Option<(f64, std::ops::Range<usize>)> {
    let BlockKind::Definition(s) = &block.kind else { return None };
    let value = value_node(&s.formula.syntax.as_ref().ok()?.root)?;
    let span = s.formula.span.start + value.span.start..s.formula.span.start + value.span.end;
    Some((block.text[span.clone()].replace(' ', "").parse().ok()?, span))
}

/// How much a number changes for each step of a drag: one in its last digit.
fn last_digit(text: &str) -> Option<f64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    Some(10f64.powi(-(text.split_once('.').map_or(0, |p| p.1.len()) as i32)))
}

#[derive(Clone, Debug, Default)]
pub enum FormulaAction {
    #[default]
    None,
    /// Another number at a place of the formula.
    Scrub { occ: OccId, text: String, done: bool },
    /// Another value for a definition with a slider.
    Slide { value: f64, done: bool },
    /// Clicked here.
    Tap(Vec2d),
    Edit,
}

#[derive(Clone, Debug)]
struct Scrub {
    occ: OccId,
    from: f64,
    step: f64,
    control: bool,
    moved: Option<String>,
}

/// Points of dragging for each step of a number.
const TRAVEL: f64 = 4.0;

#[derive(Script, ScriptHook, Widget)]
pub struct FormulaView {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    #[rust]
    area: Area,
    #[live]
    math: MathView,
    #[live]
    draw_code: DrawText,
    #[live]
    draw_mark: DrawColor,
    #[live]
    font_size: f64,
    #[rust]
    setting: Option<Setting>,
    #[rust]
    block: Option<(Arc<Block>, usize)>,
    /// A result as text.
    #[rust]
    text: String,
    /// Its size at `font_size`.
    #[rust]
    natural: Option<Vec2d>,
    /// The part of the number under the pointer.
    #[rust]
    marked: Option<(OccId, Rect)>,
    #[rust]
    drag: Option<Scrub>,
}

impl FormulaView {
    /// Shows a formula of the document, to be changed in place.
    pub fn set_formula(&mut self, cx: &mut Cx, block: &Arc<Block>, index: usize) {
        if self.block.as_ref().is_some_and(|(b, i)| Arc::ptr_eq(b, block) && *i == index) {
            return;
        }
        let Some(formula) = block.formulas().get(index).copied().cloned() else { return };
        self.set(cx, setting(block, &formula));
        self.block = Some((block.clone(), index));
    }

    /// Shows a result.
    pub fn set_node(&mut self, cx: &mut Cx, node: &MathNode, text: &str) {
        self.block = None;
        if self.text != text {
            self.text = text.into();
        }
        if !matches!(&self.setting, Some(Setting::Math(m)) if m == node) {
            self.set(cx, Setting::Math(node.clone()));
        }
    }

    fn set(&mut self, cx: &mut Cx, setting: Setting) {
        if self.setting.as_ref() == Some(&setting) {
            return;
        }
        self.setting = Some(setting);
        self.natural = None;
        self.marked = None;
        self.area.redraw(cx);
    }

    fn number_at(&self, cx: &Cx, abs: Vec2d) -> Option<(OccId, Rect, String)> {
        let (block, index) = self.block.as_ref()?;
        let Some(Setting::Math(_)) = &self.setting else { return None };
        let (part, name) = self.math.hit_test_part(cx, abs)?;
        let occ = OccId::from_part_name(name)?;
        let formula = *block.formulas().get(*index)?;
        let syntax = formula.syntax.as_ref().ok()?;
        let node = syntax.root.find(occ).filter(|n| matches!(n.kind, SyntaxKind::Number(_)))?;
        let text = syntax.text(node);
        last_digit(text)?;
        Some((occ, self.math.part_rect(cx, part)?, text.into()))
    }

    fn scrub(&self, dx: f64, large: bool) -> Option<(f64, String)> {
        let s = self.drag.as_ref()?;
        let value = s.from + (dx / TRAVEL).trunc() * s.step * if large { 10.0 } else { 1.0 };
        // The formula keeps its shape: a minus sign is not a digit.
        let value = if s.control { value } else { value.max(0.0) };
        Some((value, digits_of(value, s.step)))
    }

    fn report(&mut self, cx: &mut Cx, value: f64, text: String, done: bool) {
        let Some(s) = &mut self.drag else { return };
        if !done && s.moved.as_ref() == Some(&text) {
            return;
        }
        s.moved = Some(text.clone());
        let action = if s.control { FormulaAction::Slide { value, done } } else { FormulaAction::Scrub { occ: s.occ, text, done } };
        cx.widget_action(self.uid, action);
    }
}

impl Widget for FormulaView {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        // Tall letters and roots reach a little past the formula's box.
        let padding = Inset { top: 4.0, bottom: 4.0, ..Inset::default() };
        cx.begin_turtle(walk, Layout { align: Align { x: 0.0, y: 0.5 }, padding, clip_x: false, clip_y: false, ..Layout::default() });
        let code = match self.setting.clone() {
            Some(Setting::Math(node)) => {
                self.math.set_math_node(cx, node.clone(), true);
                let natural = match self.natural {
                    Some(size) => size,
                    None => {
                        self.math.font_size = self.font_size;
                        *self.natural.insert(self.math.formula_size(cx))
                    }
                };
                let room = cx.turtle().inner_width();
                let fit = if room.is_finite() { (room / natural.x.max(1.0)).min(1.0) } else { 1.0 };
                if fit > 0.62 {
                    self.math.font_size = self.font_size * fit;
                    if let Some((_, r)) = self.marked {
                        self.draw_mark.draw_abs(cx, Rect { pos: r.pos - dvec2(3.0, 2.0), size: r.size + dvec2(6.0, 6.0) });
                    }
                    let _ = self.math.draw_walk(cx, scope, Walk::fit());
                    None
                } else {
                    // Too wide to read as mathematics.
                    Some(match &self.block {
                        Some((block, index)) => block.formulas().get(*index).map_or_else(String::new, |f| block.text[f.span.clone()].lines().map(str::trim).collect::<Vec<_>>().join(" ")),
                        None => self.text.clone(),
                    })
                }
            }
            Some(Setting::Code(text)) => Some(text),
            None => None,
        };
        if let Some(text) = code {
            self.draw_code.draw_walk_with_wrap(cx, Walk { width: Size::fill(), height: Size::fit(), ..Walk::default() }, Align::default(), true, &text);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if self.block.is_none() {
            return;
        }
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                let number = self.number_at(cx, e.abs);
                cx.set_cursor(if number.is_some() { MouseCursor::EwResize } else { MouseCursor::Hand });
                let marked = number.map(|n| (n.0, n.1));
                if marked != self.marked {
                    self.marked = marked;
                    self.area.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) if self.drag.is_none() => {
                self.marked = None;
                self.area.redraw(cx);
            }
            Hit::FingerDown(e) if e.is_primary_hit() => {
                if e.tap_count == 2 {
                    cx.widget_action(self.uid, FormulaAction::Edit);
                    return;
                }
                let Some((occ, _, text)) = self.number_at(cx, e.abs) else { return };
                let slider = self.block.as_ref().and_then(|(b, _)| Some((b.control()?, defined_value(b)?.0)));
                self.drag = Some(match slider {
                    Some((control, value)) => Scrub { occ, from: value, step: step_of(&control), control: true, moved: None },
                    None => Scrub { occ, from: text.parse().unwrap_or(0.0), step: last_digit(&text).unwrap_or(1.0), control: false, moved: None },
                });
            }
            Hit::FingerMove(e) => {
                cx.set_cursor(MouseCursor::EwResize);
                if let Some((value, text)) = self.scrub(e.abs.x - e.abs_start.x, e.modifiers.shift) {
                    self.report(cx, value, text, false);
                }
            }
            Hit::FingerUp(e) => {
                let moved = self.drag.as_ref().is_some_and(|s| s.moved.is_some());
                if moved {
                    if let Some((value, text)) = self.scrub(e.abs.x - e.abs_start.x, e.modifiers.shift) {
                        self.report(cx, value, text, true);
                    }
                } else if e.was_tap() && e.tap_count == 1 {
                    cx.widget_action(self.uid, FormulaAction::Tap(e.abs));
                }
                self.drag = None;
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum SliderAction {
    #[default]
    None,
    Slide { value: f64, done: bool },
    /// The button that lets it run by itself.
    Play,
}

#[derive(Script, ScriptHook, Widget)]
pub struct ValueSlider {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    #[rust]
    area: Area,
    #[live]
    draw_vector: DrawVector,
    #[live]
    draw_text: DrawText,
    #[live]
    track: Vec4f,
    #[live]
    accent: Vec4f,
    #[live]
    knob: Vec4f,
    #[live]
    ink: Vec4f,
    #[live]
    ink_dim: Vec4f,
    #[rust]
    name: String,
    #[rust]
    value: f64,
    #[rust]
    text: String,
    #[rust]
    control: Option<Control>,
    #[rust]
    playing: bool,
    /// Without the button that lets it run.
    #[rust]
    still: bool,
    #[rust]
    hover: bool,
    #[rust]
    drag: bool,
}

impl ValueSlider {
    /// `name` stands in front where no formula does.
    pub fn set(&mut self, cx: &mut Cx, name: &str, value: f64, control: Control, playing: bool) {
        if self.value != value || self.control != Some(control) || self.playing != playing || self.name != name {
            self.text = stepped(&control, value);
            (self.value, self.control, self.playing, self.name) = (value, Some(control), playing, name.into());
            self.area.redraw(cx);
        }
    }

    /// Shows a control of a `manipulate`, which does not run by itself.
    pub fn set_knob(&mut self, cx: &mut Cx, knob: &Knob) {
        self.set(cx, &knob.name, knob.value, knob.control, false);
        self.still = true;
        let text = knob.text(knob.value);
        if self.text != text {
            self.text = text;
            self.area.redraw(cx);
        }
    }

    /// The track's ends.
    fn span(&self, r: Rect) -> [f64; 2] {
        let front = if self.name.is_empty() { 36.0 } else { 104.0 };
        [r.pos.x + front, r.pos.x + r.size.x - 58.0]
    }

    fn slide(&mut self, cx: &mut Cx, x: f64, done: bool) {
        let (Some(c), [a, b]) = (self.control, self.span(self.area.rect(cx))) else { return };
        let value = c.min + ((x - a) / (b - a).max(1.0)).clamp(0.0, 1.0) * (c.max - c.min);
        cx.widget_action(self.uid, SliderAction::Slide { value, done });
    }
}

impl Widget for ValueSlider {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let r = cx.walk_turtle_with_area(&mut self.area, walk);
        let Some(c) = self.control else { return DrawStep::done() };
        let [a, b] = self.span(r);
        let y = r.pos.y + r.size.y / 2.0;
        let at = a + ((self.value - c.min) / (c.max - c.min)).clamp(0.0, 1.0) * (b - a);
        let dv = &mut self.draw_vector;
        dv.begin();
        let mut line = |x0: f64, x1: f64, w: f32, c: Vec4f| {
            dv.set_color(c.x, c.y, c.z, c.w);
            dv.move_to(x0 as f32, y as f32);
            dv.line_to(x1 as f32, y as f32);
            dv.stroke_opts(w, LineCap::Round, LineJoin::Round, 4.0, 1.0);
        };
        line(a, b, 4.0, self.track);
        if at > a + 0.5 {
            line(a, at, 4.0, self.accent);
        }
        let k = self.accent;
        if self.hover || self.drag {
            dv.set_color(k.x, k.y, k.z, 0.22);
            dv.circle(at as f32, y as f32, 12.0);
            dv.fill();
        }
        dv.set_color(k.x, k.y, k.z, 1.0);
        dv.circle(at as f32, y as f32, 7.5);
        dv.fill();
        dv.set_color(self.knob.x, self.knob.y, self.knob.z, 1.0);
        dv.circle(at as f32, y as f32, 3.0);
        dv.fill();
        // Run or pause.
        let (x, y32) = ((a - 24.0) as f32, y as f32);
        dv.set_color(self.ink_dim.x, self.ink_dim.y, self.ink_dim.z, 1.0);
        if self.still {
        } else if self.playing {
            for dx in [-4.0, 1.0] {
                dv.rect(x + dx, y32 - 5.0, 3.0, 10.0);
                dv.fill();
            }
        } else {
            dv.move_to(x - 4.0, y32 - 5.5);
            dv.line_to(x + 5.0, y32);
            dv.line_to(x - 4.0, y32 + 5.5);
            dv.close();
            dv.fill();
        }
        dv.end(cx);
        let texts = [(self.name.clone(), r.pos.x, self.ink), (self.text.clone(), b + 16.0, self.ink)];
        for (text, x, color) in texts.iter().filter(|t| !t.0.is_empty()) {
            self.draw_text.color = *color;
            let size = self.draw_text.layout(cx, 0.0, 0.0, None, false, Align::default(), text).size_in_lpxs;
            self.draw_text.draw_abs(cx, dvec2(*x, y - size.height as f64 / 2.0), text);
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(_) | Hit::FingerHoverOver(_) => {
                cx.set_cursor(MouseCursor::Hand);
                if !self.hover {
                    self.hover = true;
                    self.area.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                self.hover = false;
                self.area.redraw(cx);
            }
            Hit::FingerDown(e) if e.is_primary_hit() => {
                let [a, b] = self.span(self.area.rect(cx));
                if e.abs.x < a - 11.0 {
                    if e.abs.x > a - 38.0 && !self.still {
                        cx.widget_action(self.uid, SliderAction::Play);
                    }
                } else if e.abs.x < b + 12.0 {
                    self.drag = true;
                    self.slide(cx, e.abs.x, false);
                }
            }
            Hit::FingerMove(e) if self.drag => self.slide(cx, e.abs.x, false),
            Hit::FingerUp(e) if self.drag => {
                self.drag = false;
                self.slide(cx, e.abs.x, true);
                self.area.redraw(cx);
            }
            _ => {}
        }
    }
}

/// A stroke of colour in front of a line.
#[derive(Script, ScriptHook, Widget)]
pub struct Bar {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_bg: DrawColor,
}

impl Bar {
    pub fn set(&mut self, cx: &mut Cx, color: Vec4f) {
        if self.draw_bg.color != color {
            self.draw_bg.color = color;
            self.draw_bg.redraw(cx);
        }
    }
}

impl Widget for Bar {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        self.draw_bg.draw_walk(cx, walk);
        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawDial {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    color: Vec4f,
    #[live]
    value: f32,
}

/// Shows a part of a whole, from 0 to 1.
#[derive(Script, ScriptHook, Widget)]
pub struct Dial {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_bg: DrawDial,
}

impl Dial {
    pub fn set(&mut self, cx: &mut Cx, value: f64) {
        if self.draw_bg.value != value as f32 {
            self.draw_bg.value = value as f32;
            self.draw_bg.redraw(cx);
        }
    }
}

impl Widget for Dial {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        self.draw_bg.draw_walk(cx, walk);
        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

#[derive(Clone, Debug, Default)]
pub enum StepDotsAction {
    #[default]
    None,
    Go(usize),
}

/// A dot for each step: the ones done, the one open, and those to come. A click goes there.
#[derive(Script, ScriptHook, Widget)]
pub struct StepDots {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    #[rust]
    area: Area,
    #[live]
    draw_vector: DrawVector,
    #[live]
    now: Vec4f,
    #[live]
    done: Vec4f,
    #[live]
    rest: Vec4f,
    #[rust]
    steps: Vec<bool>,
    #[rust]
    open: usize,
    #[rust]
    hover: Option<usize>,
}

impl StepDots {
    /// `steps` says of each whether it is done.
    pub fn set(&mut self, cx: &mut Cx, steps: Vec<bool>, open: usize) {
        if self.steps != steps || self.open != open {
            (self.steps, self.open) = (steps, open);
            self.area.redraw(cx);
        }
    }

    /// The middle of the first dot and the way to the next.
    fn places(&self, r: Rect) -> (f64, f64) {
        let n = self.steps.len().max(1) as f64;
        let gap = (r.size.x / n).min(22.0);
        (r.pos.x + r.size.x / 2.0 - gap * (n - 1.0) / 2.0, gap)
    }

    fn at(&self, cx: &Cx, abs: Vec2d) -> Option<usize> {
        let (first, gap) = self.places(self.area.rect(cx));
        let k = ((abs.x - first) / gap).round();
        (k >= 0.0 && k < self.steps.len() as f64).then_some(k as usize)
    }
}

impl Widget for StepDots {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let r = cx.walk_turtle_with_area(&mut self.area, walk);
        let (first, gap) = self.places(r);
        let y = (r.pos.y + r.size.y / 2.0) as f32;
        let dv = &mut self.draw_vector;
        dv.begin();
        for (k, done) in self.steps.iter().enumerate() {
            let x = (first + gap * k as f64) as f32;
            let c = if *done { self.done } else if k == self.open { self.now } else { self.rest };
            let size = (gap as f32 * 0.3).min(4.5);
            if k == self.open || self.hover == Some(k) {
                dv.set_color(c.x, c.y, c.z, 0.28);
                dv.circle(x, y, size + 3.5);
                dv.fill();
            }
            dv.set_color(c.x, c.y, c.z, c.w);
            dv.circle(x, y, if k == self.open { size + 1.0 } else { size });
            if *done || k == self.open { dv.fill() } else { dv.stroke(1.4) }
        }
        dv.end(cx);
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let hover = match event.hits(cx, self.area) {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                let hover = self.at(cx, e.abs);
                cx.set_cursor(if hover.is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                hover
            }
            Hit::FingerHoverOut(_) => None,
            Hit::FingerUp(e) if e.is_primary_hit() && e.was_tap() => {
                if let Some(k) = self.at(cx, e.abs) {
                    cx.widget_action(self.uid, StepDotsAction::Go(k));
                }
                return;
            }
            _ => return,
        };
        if hover != self.hover {
            self.hover = hover;
            self.area.redraw(cx);
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct Pill {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_bg: DrawColor,
    #[live]
    draw_text: DrawText,
    #[rust]
    text: String,
}

impl Pill {
    pub fn color(&self) -> Vec4f {
        self.draw_bg.color
    }

    pub fn set(&mut self, cx: &mut Cx, text: &str, color: Vec4f) {
        if self.text != text || self.draw_bg.color != color {
            self.text = text.into();
            self.draw_bg.color = color;
            self.draw_text.color = color;
            self.draw_bg.redraw(cx);
        }
    }
}

impl Widget for Pill {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, mut walk: Walk) -> DrawStep {
        let size = self.draw_text.layout(cx, 0.0, 0.0, None, false, Align::default(), &self.text).size_in_lpxs;
        walk.width = Size::Fixed(size.width as f64 + 16.0);
        let r = self.draw_bg.draw_walk(cx, walk);
        self.draw_text.draw_abs(cx, r.pos + (r.size - dvec2(size.width as f64, size.height as f64)) * 0.5, &self.text);
        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_maths_core::doc::Document;

    #[test]
    fn steps_have_their_digits() {
        let c = |min, max, step| Control { min, max, step };
        assert_eq!(stepped(&c(0.0, 5.0, Some(0.05)), 1.234), "1.25");
        assert_eq!(stepped(&c(-2.0, 2.0, Some(0.1)), -0.04), "0");
        assert_eq!(stepped(&c(0.0, 255.0, Some(1.0)), 110.4), "110");
        assert_eq!(stepped(&c(0.0, 1.0, None), 0.5004), "0.500");
        assert_eq!(stepped(&c(0.0, 1.0, Some(0.25)), 7.0), "1.00");
        assert_eq!((last_digit("0.42"), last_digit("8"), last_digit("1e5")), (Some(0.01), Some(1.0), None));
    }

    #[test]
    fn plots_are_set_without_their_options_and_drawings_as_text() {
        let document = Document::parse("a = slider(-1.5, -2..2)\n\n  plot(|x| sin(a*x), 0..1, {grid: true})\n\n  graphics([point([0, 0])])\n");
        let blocks: Vec<_> = document.blocks().map(|b| b.1.clone()).collect();
        let (value, span) = defined_value(&blocks[0]).unwrap();
        assert_eq!((value, &blocks[0].text[span]), (-1.5, "-1.5"));
        let latex = |i: usize| match setting(&blocks[i], blocks[i].formulas()[0]) {
            Setting::Math(node) => typeset::latex(&[node]),
            Setting::Code(code) => panic!("{code}"),
        };
        assert!(latex(0).contains("1.5") && !latex(0).contains("slider"), "{}", latex(0));
        assert!(latex(1).contains("sin") && !latex(1).contains("grid"), "{}", latex(1));
        assert!(matches!(setting(&blocks[2], blocks[2].formulas()[0]), Setting::Code(t) if t.starts_with("graphics(")));
    }
}
