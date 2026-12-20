use crate::{
    ai,
    codec::{self, Format, Job, Operation, Picture, Reply, Worker},
    doc::{Block, BlockKind, DocPos, DocSelection, FindOptions, FontFamily, Run, TableCell, TableData, TextAlign, WriteDoc},
};
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_print_ui::{
    is_print_shortcut, print::{Orientation, PaperSize}, PrintRequest, PrintSheetWidgetRefExt,
};
use makepad_widgets::{
    makepad_draw::{image_cache, DrawSvg},
    makepad_platform::file_dialogs::{FileDialog, FileDialogAction},
    text_input::{TextMark, TextMarkKind},
    *,
};
use std::{path::{Path, PathBuf}, sync::Arc};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.DrawRuler = set_type_default() do #(DrawRuler::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn() {
            let p = self.pos * self.rect_size
            let x = p.x - self.edge
            let step = max(self.inch / 8.0, 1.0)
            let major = abs(x - floor(x / self.inch + 0.5) * self.inch)
            let minor = abs(x - floor(x / step + 0.5) * step)
            let grip = min(abs(p.x - self.left_x), abs(p.x - self.right_x))
            if grip < 6.0 && p.y > 8.0 && p.y < 21.0 - grip * 1.3 { return #2374de }
            if x < 0.0 || x > self.paper_width { return #e1e5eb }
            if (major < 0.65 && p.y < 13.0) || (minor < 0.6 && p.y < 6.0) { return #98a2b3 }
            if p.x < self.left_x || p.x > self.right_x { return #d5dbe4 }
            return #f6f8fc
        }
    }
    mod.widgets.WriteCanvas = set_type_default() do #(WriteCanvas::register_widget(vm)){
        width: Fill height: Fill flow: Down
        scroll: ScrollBars{show_scroll_x: false show_scroll_y: true}
        ruler: mod.widgets.DrawRuler{}
        flow_text: TextFlow{
            selectable: true font_size: 13 font_color: #1b2639
            draw_selection +: {color: #x4288ea66}
            draw_block +: {
                code_color: #eff3f9 quote_bg_color: #edf4fe quote_fg_color: #x5693e1
                table_border_color: #c3cedf table_header_bg_color: #eaf1fa
            }
        }
        paper +: {
            shadow: instance(1.0)
            pixel: fn(){
                let p = self.pos * self.rect_size
                let d = min(min(p.x,self.rect_size.x-p.x),min(p.y,self.rect_size.y-p.y))
                if self.shadow < 0.5 || d > 9.0 { return #ffffff }
                let a = d * d * 0.0016
                return vec4(0.0,0.04*a,0.14*a,a)
            }
        }
        ink +: {color: #x2478e0}
        checkbox +: {
            checked: instance(0.0)
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * 16.0)
                sdf.box(1.0, 1.0, 14.0, 14.0, 1.8)
                if self.checked > 0.5 {
                    sdf.fill(#2374de)
                    sdf.move_to(4.0, 8.0)
                    sdf.line_to(7.0, 11.0)
                    sdf.line_to(12.0, 5.0)
                    sdf.stroke(#fff, 1.7)
                } else {
                    sdf.stroke(#687892, 1.2)
                }
                return sdf.result
            }
        }
        bitmap +: {
            image_tex: texture_2d(float)
            pixel: fn(){return self.image_tex.sample(self.pos)}
        }
    }

    mod.widgets.PrintSheetRegistered = #(makepad_print_ui::register(vm))

    let Tool = Button{
        width: Fit height: 26 margin: 0
        padding: Inset{left: 7 right: 7}
        align: Align{x: 0.5 y: 0.5}
        draw_text +: {text_style: theme.font_regular{font_size: 9.5}}
        draw_bg +: {
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, 6.0)
                sdf.fill(mix(mix(self.color, self.color_hover, self.hover), #2474dd, max(self.active, self.down)))
                return sdf.result
            }
        }
        animator +: {
            open: {
                default: @off
                off: AnimatorState{from: {all: Forward{duration: 0.1}} apply: {draw_bg: {active: 0.0}}}
                on: AnimatorState{from: {all: Forward{duration: 0.1}} apply: {draw_bg: {active: 1.0}}}
            }
        }
    }
    let Picker = DropDown{height: 26 width: 90 margin: 0}
    let Field = TextInput{height: 27 margin: 0 width: 168 padding: Inset{left: 8 right: 8}}
    let Divider = SolidView{width: 1 height: 18 margin: Inset{left: 4 right: 4} draw_bg.color: theme.color_bevel_outset_2}
    let Bar = ScrollXView{
        width: Fill height: 40 flow: Right align: Align{y: 0.5}
        padding: Inset{left: 10 right: 10} spacing: 3
        show_bg: true draw_bg +: {color: theme.color_bg_container}
    }
    let Meta = Label{width: Fit height: Fit draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 9}}}
    let Swatch = Tool{
        width: 23 height: 23 text: ""
        draw_bg +: {
            pigment: instance(#000)
            pixel: fn(){
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.circle(11.5, 11.5, 9.0)
                sdf.fill(self.pigment)
                return sdf.result
            }
        }
    }

    mod.widgets.WriteView = View{
        width: Fill height: Fill flow: Down spacing: 0
        top := GlassPanel{
            width: Fill height: 44 flow: Down
            padding: 0 draw_bg +: {corner_radius: 0 fallback_color: theme.color_bg_app tint_color: theme.color_bg_app}
            ScrollXView{
                width: Fill height: Fill flow: Right align: Align{y: 0.5}
                padding: Inset{left: 12 right: 12} spacing: 5
                sidebar_btn := Tool{text: "Sidebar"}
                open_btn := Tool{text: "Open"}
                save_btn := Tool{text: "Save"}
                export_btn := Tool{text: "Export PDF"}
                print_btn := Tool{text: "Print"}
                View{width: Fill height: 1}
                title := Field{width: 204 text: "Untitled.html" empty_text: "Document name"}
                RoundedView{
                    width: Fit height: 22 flow: Right align: Align{y: 0.5}
                    padding: Inset{left: 9 right: 9}
                    draw_bg +: {color: theme.color_inset border_radius: 11 border_size: 0}
                    state := Meta{text: "Saved"}
                }
                View{width: Fill height: 1}
                undo_btn := Tool{text: "Undo"}
                redo_btn := Tool{text: "Redo"}
                find_btn := Tool{text: "Find"}
                mode_btn := Tool{text: "Fluid"}
                assistant_btn := Tool{text: "Assistant"}
            }
        }
        toolbar := Bar{
            style := Picker{width: 106 labels: ["Body" "Heading 1" "Heading 2" "Heading 3" "Heading 4" "Quote" "Code"]}
            family := Picker{width: 84 labels: ["Sans" "Serif" "Mono"]}
            size := Picker{width: 65 labels: ["Auto" "10" "11" "12" "13" "14" "15" "16" "18" "20" "22" "24" "26" "28" "32" "36" "48" "60" "72"]}
            Divider{}
            bold := Tool{text: "B" draw_text.text_style: theme.font_bold{font_size: 10}}
            italic := Tool{text: "I" draw_text.text_style: theme.font_italic{font_size: 10}}
            underline := Tool{text: "U"}
            strike := Tool{text: "S"}
            code := Tool{text: "</>"}
            color := Tool{text: "Ink"}
            highlight := Tool{text: "Highlight"}
            Divider{}
            alignment := Picker{width: 90 labels: ["Left" "Center" "Right" "Justify"]}
            bullets := Tool{text: "• List"}
            numbers := Tool{text: "1. List"}
            checks := Tool{text: "Checklist"}
            Divider{}
            table := Tool{text: "Table"}
            image := Tool{text: "Image"}
            rule := Tool{text: "Rule"}
            link := Tool{text: "Link"}
        }
        palette := Bar{
            visible: false
            palette_title := Meta{text: "Color"}
            clear_color := Tool{text: "Clear"}
            c0 := Swatch{draw_bg.pigment: #192437}
            c1 := Swatch{draw_bg.pigment: #667489}
            c2 := Swatch{draw_bg.pigment: #ca3648}
            c3 := Swatch{draw_bg.pigment: #ef7737}
            c4 := Swatch{draw_bg.pigment: #ffdf63}
            c5 := Swatch{draw_bg.pigment: #a4e8bd}
            c6 := Swatch{draw_bg.pigment: #008c74}
            c7 := Swatch{draw_bg.pigment: #2374db}
            c8 := Swatch{draw_bg.pigment: #a7d8ff}
            c9 := Swatch{draw_bg.pigment: #7753cc}
            c10 := Swatch{draw_bg.pigment: #e2c6ff}
            c11 := Swatch{draw_bg.pigment: #ffbad3}
        }
        table_menu := Bar{
            visible: false
            add_row := Tool{text: "Add row"}
            add_column := Tool{text: "Add column"}
            remove_table := Tool{text: "Delete table"}
        }
        link_bar := Bar{
            visible: false
            url := Field{width: 310 empty_text: "https://"}
            set_link := Tool{text: "Apply link"}
            unlink := Tool{text: "Remove link"}
        }
        find_bar := Bar{
            visible: false
            query := Field{empty_text: "Find"}
            replacement := Field{empty_text: "Replace with"}
            case_btn := Tool{text: "Aa"}
            whole := Tool{text: "Whole word"}
            previous := Tool{text: "Previous"}
            next := Tool{text: "Next"}
            replace := Tool{text: "Replace"}
            replace_all := Tool{text: "Replace all"}
            matches := Meta{}
            close_find := Tool{text: "Done"}
        }
        workspace := SolidView{
            width: Fill height: Fill flow: Right align: Align{y: 0.5}
            draw_bg.color: #e7ebf1
            sidebar := SolidView{
                visible: false draw_bg.color: theme.color_bg_container
                width: 205 height: Fill flow: Down padding: 14 spacing: 10
                Label{text: "Outline"}
                outline := Picker{width: Fill labels: ["Headings"]}
                Label{text: "Documents"}
                recent := Picker{width: Fill labels: ["Recent files"]}
                save_as := Tool{text: "Save As…"}
            }
            canvas := WriteCanvas{}
            assistant := SolidView{
                visible: false draw_bg.color: theme.color_bg_container
                width: 232 height: Fill flow: Down padding: 14 spacing: 9
                Label{text: "Writing Assistant"}
                Meta{text: "Local AI · selection or paragraph"}
                polish := Tool{text: "Polish Prose"}
                grammar := Tool{text: "Fix Grammar"}
                summarize := Tool{text: "Summarize"}
                expand := Tool{text: "Expand Outline"}
                convert := Tool{text: "Convert to Table"}
                suggestion := Field{width: Fill height: Fill is_multiline: true empty_text: "Suggestion"}
                apply := Tool{text: "Apply suggestion"}
                cancel := Tool{text: "Discard"}
            }
        }
        feedback := Bar{
            visible: false height: 34
            message := Meta{}
            discard := Tool{visible: false text: "Discard changes"}
            dismiss := Tool{text: "Dismiss"}
        }
        bottom := Bar{
            height: 28 spacing: 9
            stats := Meta{text: "0 words"}
            Divider{}
            active := Meta{text: "Body"}
            View{width: Fill height: 1}
            format := Meta{text: "HTML"}
            zoom := Picker{width: 84 height: 24 labels: ["75%" "90%" "100%" "110%" "125%" "150%" "175%" "200%"] selected_item: 2}
        }
        print_sheet := mod.widgets.PrintSheet{}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawRuler {
    #[deref] base: DrawQuad,
    #[live] edge: f32,
    #[live] paper_width: f32,
    #[live] inch: f32,
    #[live] left_x: f32,
    #[live] right_x: f32,
}

#[derive(Clone, Copy)]
enum Drag {
    Selection,
    Margin(bool),
    Resize { index: usize, left: f64, fraction: f32 },
    Image(usize, Vec2d),
}

#[derive(Default)]
struct Mapping {
    // One entry per cell or paragraph. All offsets in the flow are UTF-8 bytes.
    fields: Vec<(DocPos, usize, usize)>,
    tops: Vec<f64>,
    images: Vec<(usize, Rect)>,
    checks: Vec<(usize, Rect)>,
}

impl Mapping {
    fn byte(&self, tf: &TextFlow, at: DocPos) -> usize {
        let i = self.fields.partition_point(|(p, _, _)| *p <= at).saturating_sub(1);
        let Some(&(start, lo, hi)) = self.fields.get(i) else { return 0 };
        let chars = at.char_offset.saturating_sub(start.char_offset);
        tf.tracked_text()[lo..hi].char_indices().nth(chars).map_or(hi, |(b, _)| lo + b)
    }

    fn pos(&self, tf: &TextFlow, byte: usize) -> DocPos {
        let i = self.fields.partition_point(|(_, lo, _)| *lo <= byte).saturating_sub(1);
        let Some(&(start, lo, hi)) = self.fields.get(i) else { return DocPos::default() };
        let chars = tf.tracked_text()[lo..hi].char_indices().take_while(|(b, _)| lo + b < byte).count();
        DocPos::new(start.block, start.char_offset + chars)
    }

    fn insertion(&self, y: f64) -> usize {
        let i = self.tops.partition_point(|&top| top <= y);
        if i == 0 { return 0 }
        if i < self.tops.len() && y >= (self.tops[i - 1] + self.tops[i]) * 0.5 { i } else { i - 1 }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct WriteCanvas {
    #[source] source: ScriptObjectRef,
    #[live(true)] #[visible] visible: bool,
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[layout] layout: Layout,
    #[redraw] #[rust] area: Area,
    #[live] scroll: ScrollBars,
    #[live] ruler: DrawRuler,
    #[live] flow_text: TextFlow,
    #[live] paper: DrawQuad,
    #[live] bitmap: DrawQuad,
    #[live] checkbox: DrawQuad,
    #[live] svg: DrawSvg,
    #[live] ink: DrawColor,
    #[rust] doc: WriteDoc,
    #[rust] map: Mapping,
    #[rust] path: Option<PathBuf>,
    #[rust] root: PathBuf,
    #[rust] title: String,
    #[rust] reported_title: String,
    #[rust] reported_context: String,
    #[rust] saved: u64,
    #[rust] zoom: usize,
    #[rust] worker: Option<Worker>,
    #[rust] port: Option<AiServicePort>,
    #[rust] suggestion: Option<ai::Suggestion>,
    #[rust] files: Vec<PathBuf>,
    #[rust] headings: Vec<usize>,
    #[rust] outline_revision: Option<u64>,
    #[rust] query: String,
    #[rust] options: FindOptions,
    #[rust] highlight: bool,
    #[rust] drag: Option<Drag>,
    #[rust] drop_at: Option<usize>,
    #[rust] content_width: f64,
    #[rust] pastes: Vec<(u64, Option<String>)>,
    #[rust] reveal: bool,
    #[rust] focus: bool,
    #[rust] refresh: bool,
    #[rust] pending_open: Option<PathBuf>,
    #[rust] pending_close: bool,
    #[rust] notice: Option<String>,
    #[rust] svg_path: Option<PathBuf>,
    #[rust] opened_revision: u64,
    #[rust] opening: bool,
    #[rust] saving: bool,
    #[rust] margin_preview: Option<crate::doc::PageSetup>,
}

const ZOOMS: [f64; 8] = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
const SIZES: [u8; 19] = [0, 10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 26, 28, 32, 36, 48, 60, 72];
const COLORS: [u32; 12] = [
    0x192437ff, 0x667489ff, 0xca3648ff, 0xef7737ff, 0xffdf63ff, 0xa4e8bdff,
    0x008c74ff, 0x2374dbff, 0xa7d8ffff, 0x7753ccff, 0xe2c6ffff, 0xffbad3ff,
];

fn heading_size(kind: &BlockKind) -> f32 {
    match kind {
        BlockKind::Heading(n) => [26.0, 21.0, 18.0, 15.0][(*n).clamp(1, 4) as usize - 1],
        _ => 13.0,
    }
}

fn flow_align(align: TextAlign) -> text_flow::TextFlowAlign {
    match align {
        TextAlign::Left => text_flow::TextFlowAlign::Left,
        TextAlign::Center => text_flow::TextFlowAlign::Center,
        TextAlign::Right => text_flow::TextFlowAlign::Right,
        TextAlign::Justify => text_flow::TextFlowAlign::Justify,
    }
}

fn draw_field(cx: &mut Cx2d, tf: &mut TextFlow, map: &mut Mapping, at: DocPos, runs: &[Run], scale: f32, base: f32) -> usize {
    let lo = tf.text_len();
    for run in runs {
        let s = &run.style;
        let mono = s.font_family == FontFamily::Mono || s.code;
        let under = s.underline || s.link.is_some();
        let color = s.color.unwrap_or(if s.link.is_some() { 0x1561bdff } else { 0x1b2639ff });
        tf.font_sizes.push(s.font_size_pt.unwrap_or(base) * scale);
        tf.font_colors.push(Vec4f::from_u32(color));
        tf.highlight_colors.push(s.highlight.map(Vec4f::from_u32));
        if mono { tf.fixed.push() }
        if s.font_family == FontFamily::Serif { tf.serif.push() }
        if s.code { tf.inline_code.push() }
        if s.bold { tf.bold.push() }
        if s.italic { tf.italic.push() }
        if under { tf.underline.push() }
        if s.strike { tf.strikethrough.push() }
        // Whitespace is editable content, including code indentation and
        // the break at the end of a run.
        for (i, line) in run.text.split('\n').enumerate() {
            if i > 0 { tf.new_line_with_wrap_spacing(cx) }
            if line.starts_with(char::is_whitespace) { tf.first_thing_on_a_line = false }
            if !line.is_empty() { tf.draw_text(cx, line) }
        }
        if s.strike { tf.strikethrough.pop() }
        if under { tf.underline.pop() }
        if s.italic { tf.italic.pop() }
        if s.bold { tf.bold.pop() }
        if s.code { tf.inline_code.pop() }
        if s.font_family == FontFamily::Serif { tf.serif.pop() }
        if mono { tf.fixed.pop() }
        tf.highlight_colors.pop();
        tf.font_colors.pop();
        tf.font_sizes.pop();
    }
    let hi = tf.text_len();
    if lo == hi { tf.draw_caret_place(cx) }
    map.fields.push((at, lo, hi));
    tf.tracked_text()[lo..hi].chars().count()
}

fn draw_table(cx: &mut Cx2d, tf: &mut TextFlow, map: &mut Mapping, index: usize, table: &TableData, scale: f32) {
    let cols = std::iter::once(&table.headers).chain(&table.rows).map(Vec::len).max().unwrap_or(0);
    tf.align = text_flow::TextFlowAlign::Left;
    if cols == 0 {
        draw_field(cx, tf, map, DocPos::new(index, 0), &[], scale, 13.0);
        return;
    }
    tf.begin_table(cx, cols);
    let mut offset = 0;
    for (r, row) in std::iter::once(&table.headers).chain(&table.rows).enumerate() {
        if row.is_empty() { continue }
        if r == 0 { tf.begin_table_header_row(cx); tf.bold.push() } else { tf.begin_table_row(cx) }
        for cell in row {
            tf.begin_table_cell(cx, match cell.align { TextAlign::Center => 0.5, TextAlign::Right => 1.0, _ => 0.0 });
            if cell.align == TextAlign::Justify { tf.align = text_flow::TextFlowAlign::Justify }
            offset += 1 + draw_field(cx, tf, map, DocPos::new(index, offset), &cell.runs, scale, 12.0);
            tf.end_table_cell(cx);
            tf.align = text_flow::TextFlowAlign::Left;
        }
        if r == 0 { tf.bold.pop() }
        tf.end_table_row(cx);
    }
    tf.end_table(cx);
}

struct Pictures<'a> {
    root: &'a Path,
    bitmap: &'a mut DrawQuad,
    svg: &'a mut DrawSvg,
    svg_path: &'a mut Option<PathBuf>,
    ink: &'a mut DrawColor,
}

impl Pictures<'_> {
    fn draw(&mut self, cx: &mut Cx2d, src: &str, width: f64, chip: Option<Vec2d>) -> Rect {
        let path = self.root.join(src);
        let svg = path.extension().is_some_and(|s| s.eq_ignore_ascii_case("svg"));
        let mut aspect = 0.5;
        let mut texture = None;
        let mut vector = false;
        if svg {
            if let image_cache::SvgFile::Ready(bytes) = image_cache::load_svg_file_in_background_within(cx, &path, self.root) {
                if let Ok(source) = std::str::from_utf8(&bytes) {
                    if self.svg_path.as_ref() != Some(&path) {
                        self.svg.load_from_str_web(source);
                        *self.svg_path = Some(path.clone());
                    }
                    if self.svg.content_size.x > 0.0 {
                        aspect = self.svg.content_size.y / self.svg.content_size.x;
                        vector = true;
                    }
                }
            }
        } else if codec::image_path(&path) {
            let _ = image_cache::load_image_file_in_background_within(cx, &path, self.root);
            texture = image_cache::load_image_from_cache(cx, &path);
            if let Some((w, h)) = texture.as_ref().and_then(|t| t.natural_size(cx).or_else(|| t.allocated_size(cx))) {
                aspect = h as f64 / w.max(1) as f64;
            }
        }
        let size = dvec2(width, width * aspect);
        let rect = if let Some(pos) = chip {
            Rect { pos, size }
        } else {
            cx.walk_turtle(Walk::fixed(size.x, size.y))
        };
        if let Some(texture) = texture {
            self.bitmap.draw_vars.set_texture(0, &texture);
            self.bitmap.draw_abs(cx, rect);
        } else if vector {
            self.svg.draw_abs(cx, rect);
        } else {
            self.ink.color = Vec4f::from_u32(0xdce6f3ff);
            self.ink.draw_abs(cx, rect);
        }
        self.ink.color = Vec4f::from_u32(0x267ceaff);
        self.ink.draw_abs(cx, Rect { pos: rect.pos + rect.size - dvec2(9.0, 9.0), size: dvec2(10.0, 10.0) });
        rect
    }
}

impl WriteCanvas {
    fn render(&mut self, cx: &mut Cx2d, walk: Walk) {
        let rect = cx.peek_walk_turtle(walk);
        let page = self.margin_preview.unwrap_or(self.doc.page);
        let scale = ZOOMS[self.zoom];
        let width = if page.page_mode { (740.0 * scale).min(rect.size.x - 32.0) } else { rect.size.x.min(820.0) }.max(1.0);
        let edge = (rect.size.x - width) * 0.5;
        let ratio = width / page.width_pt.max(1.0) as f64;
        let gutter = (width * 0.06).min(42.0);
        let left = if page.page_mode { page.margin_left_pt as f64 * ratio } else { gutter };
        let right = if page.page_mode { page.margin_right_pt as f64 * ratio } else { gutter };
        self.content_width = (width - left - right).max(1.0);
        cx.begin_turtle(walk, self.layout);
        if page.page_mode {
            self.ruler.edge = edge as f32;
            self.ruler.paper_width = width as f32;
            self.ruler.inch = (72.0 * ratio).max(1.0) as f32;
            self.ruler.left_x = (edge + left) as f32;
            self.ruler.right_x = (edge + width - right) as f32;
            self.ruler.draw_walk(cx, Walk::fixed(rect.size.x, 22.0));
        }
        let shade = if page.page_mode { 9.0 } else { 0.0 };
        let pad = (edge - shade).max(0.0);
        let layout = Layout::flow_down().with_padding(Inset { left: pad, right: pad, top: shade, bottom: shade });
        self.scroll.begin(cx, Walk::fill(), layout);
        let mut sheet = Walk::new(Size::Fixed(width + 2.0 * shade), Size::fit());
        sheet.min_height = Some(FitBound::Abs(if page.page_mode { ratio * page.height_pt as f64 } else { rect.size.y }));
        let margins = Inset {
            left: shade + left, right: shade + right,
            top: shade + if page.page_mode { page.margin_top_pt as f64 * ratio } else { 30.0 },
            bottom: shade + if page.page_mode { page.margin_bottom_pt as f64 * ratio } else { 30.0 },
        };
        self.paper.draw_vars.set_dyn_instance(cx, live_id!(shadow), &[if page.page_mode { 1.0 } else { 0.0 }]);
        self.paper.begin(cx, sheet, Layout::flow_down().with_padding(margins));
        let map = &mut self.map;
        map.fields.clear();
        map.tops.clear();
        map.images.clear();
        map.checks.clear();
        let tf = &mut self.flow_text;
        tf.selectable = true;
        tf.font_size = 13.0 * scale as f32;
        tf.begin(cx, Walk::new(Size::fill(), Size::fit()));
        let mut number = 0;
        let mut pictures = Pictures { root: &self.root, bitmap: &mut self.bitmap, svg: &mut self.svg, svg_path: &mut self.svg_path, ink: &mut self.ink };
        for (i, b) in self.doc.blocks.iter().enumerate() {
            if i > 0 { tf.new_line_collapsed_with_spacing(cx, 9.0 * scale) }
            let top = cx.turtle().pos();
            map.tops.push(top.y);
            tf.align = flow_align(b.align);
            if !matches!(b.kind, BlockKind::NumberedList { .. }) { number = 0 }
            let at = DocPos::new(i, 0);
            match &b.kind {
                BlockKind::Table(t) => {
                    draw_table(cx, tf, map, i, t, scale as f32);
                    continue;
                }
                BlockKind::Image(img) => {
                    let frac = match self.drag {
                        Some(Drag::Resize { index, fraction, .. }) if index == i => fraction,
                        _ => img.width_frac,
                    };
                    let width = self.content_width * frac as f64;
                    let dx = b.align.offset((self.content_width - width) as f32);
                    cx.turtle_mut().move_right_down(dvec2(dx as f64, 0.0));
                    let r = pictures.draw(cx, &img.src, width, None);
                    map.images.push((i, r));
                    tf.track_object(cx, r);
                    if img.caption.is_empty() {
                        map.fields.push((at, tf.text_len() - '\u{fffc}'.len_utf8(), tf.text_len() - '\u{fffc}'.len_utf8()));
                    } else {
                        tf.new_line_collapsed_with_spacing(cx, 4.0);
                        draw_field(cx, tf, map, at, &img.caption, scale as f32, 11.0);
                    }
                    continue;
                }
                BlockKind::HorizontalRule => {
                    tf.sep(cx);
                    map.fields.push((at, tf.text_len(), tf.text_len()));
                    tf.track_object(cx, Rect { pos: top, size: dvec2(self.content_width, 4.0) });
                    continue;
                }
                BlockKind::Heading(_) => tf.bold.push(),
                BlockKind::CodeBlock { .. } => { tf.fixed.push(); tf.begin_code(cx) }
                BlockKind::Blockquote => tf.begin_quote(cx),
                BlockKind::BulletList { indent } => tf.begin_list_item(cx, "•", 2.0 + *indent as f64),
                BlockKind::NumberedList { indent } => {
                    number += 1;
                    tf.begin_list_item(cx, &format!("{number}."), 2.0 + *indent as f64);
                }
                BlockKind::Checklist { checked, indent } => {
                    tf.begin_list_item(cx, "", 0.0);
                    let pos = cx.turtle().pos() + dvec2(16.0 * *indent as f64 * scale, 0.0);
                    let size = dvec2(23.0, 23.0) * scale;
                    let offset = pos.x + size.x - cx.turtle().pos().x;
                    cx.turtle_mut().move_right_down(dvec2(offset, 0.0));
                    let padding = pos.x + size.x - cx.turtle().origin().x;
                    cx.turtle_mut().set_padding_left(padding);
                    self.checkbox.draw_vars.set_dyn_instance(cx, live_id!(checked), &[if *checked { 1.0 } else { 0.0 }]);
                    self.checkbox.draw_abs(cx, Rect { pos: pos + dvec2(0.0, 3.5 * scale), size: dvec2(16.0, 16.0) * scale });
                    map.checks.push((i, Rect { pos, size }));
                }
                _ => {}
            }
            draw_field(cx, tf, map, at, &b.runs, scale as f32, heading_size(&b.kind));
            match b.kind {
                BlockKind::Heading(_) => tf.bold.pop(),
                BlockKind::CodeBlock { .. } => { tf.end_code(cx); tf.fixed.pop() }
                BlockKind::Blockquote => tf.end_quote(cx),
                BlockKind::BulletList { .. } | BlockKind::NumberedList { .. } | BlockKind::Checklist { .. } => tf.end_list_item(cx),
                _ => {}
            }
        }
        tf.finish_line(cx);
        map.tops.push(cx.turtle().pos().y + tf.font_size as f64 * 1.4);
        let selection = self.doc.selection;
        let cursor = map.byte(tf, selection.cursor);
        tf.set_selection(map.byte(tf, selection.anchor), cursor);
        if self.query.is_empty() {
            if !tf.marks().is_empty() { tf.clear_marks(cx) }
        } else {
            let mut field = 0;
            let mut offset = 0;
            let mut byte = map.fields[0].1;
            // Matches are ordered and disjoint. Advance through each field
            // once even if the same word occurs thousands of times.
            let mut advance = |at: DocPos| {
                while field + 1 < map.fields.len() && map.fields[field + 1].0 <= at {
                    field += 1;
                    offset = map.fields[field].0.char_offset;
                    byte = map.fields[field].1;
                }
                let end = map.fields[field].2;
                byte = tf.tracked_text()[byte..end].char_indices().nth(at.char_offset.saturating_sub(offset))
                    .map_or(end, |(n, _)| byte + n);
                offset = at.char_offset;
                byte
            };
            let marks: Vec<_> = self.doc.find(&self.query, self.options).map(|s| {
                TextMark::new(advance(s.anchor), advance(s.cursor), TextMarkKind::Match)
            }).collect();
            if tf.marks() != marks { tf.set_marks(cx, marks) }
        }
        tf.end(cx);
        let caret = tf.caret_rect(cursor, true);
        let ink = pictures.ink;
        ink.color = Vec4f::from_u32(0x2479e6ff);
        if let Some(y) = self.drop_at.and_then(|i| map.tops.get(i)) {
            ink.draw_abs(cx, Rect { pos: dvec2(rect.pos.x + edge + left, y - 4.0), size: dvec2(self.content_width, 2.0) });
        }
        if let Some(mut caret) = caret {
            if selection.is_empty() && (self.focus || cx.has_key_focus(self.area)) {
                caret.size.x = 1.5;
                ink.draw_abs(cx, caret);
                cx.show_text_ime(self.area, caret.pos - rect.pos + dvec2(0.0, caret.size.y));
            }
        }
        self.paper.end(cx);
        self.scroll.end(cx);
        if let Some(Drag::Image(i, pos)) = self.drag {
            if let Some(Block { kind: BlockKind::Image(img), .. }) = self.doc.blocks.get(i) {
                Pictures { root: &self.root, bitmap: &mut self.bitmap, svg: &mut self.svg, svg_path: &mut self.svg_path, ink: &mut self.ink }
                    .draw(cx, &img.src, 100.0, Some(pos + dvec2(8.0, 10.0)));
            }
        }
        cx.end_turtle_with_area(&mut self.area);
        if self.focus {
            self.focus = false;
            cx.set_key_focus(self.area);
        }
        if self.reveal {
            if let Some(r) = caret { self.scroll.scroll_into_view_abs(cx, r) }
            self.reveal = false;
        }
        cx.add_nav_stop(self.area, NavRole::TextInput, Inset::default());
    }
}

impl WriteCanvas {
    fn changed(&mut self, cx: &mut Cx) {
        self.refresh = true;
        self.reveal = true;
        self.redraw(cx);
    }

    fn pos(&self, cx: &Cx, point: Vec2d) -> DocPos {
        let tf = &self.flow_text;
        tf.selection_point_to_char_index(cx, point).map(|i| self.map.pos(tf, i)).unwrap_or_else(|| self.doc.end())
    }

    fn select(&mut self, cursor: DocPos, extend: bool) {
        let anchor = if extend { self.doc.selection.anchor } else { cursor };
        self.doc.set_selection(DocSelection { anchor, cursor });
    }

    fn mark(&mut self, key: KeyCode) {
        let style = self.doc.active_style();
        self.doc.format(|s| match key {
            KeyCode::KeyB => s.bold = !style.bold,
            KeyCode::KeyI => s.italic = !style.italic,
            KeyCode::KeyU => s.underline = !style.underline,
            KeyCode::KeyS => s.strike = !style.strike,
            _ => s.code = !style.code,
        });
    }

    fn key(&mut self, cx: &mut Cx, e: &KeyEvent) {
        let pos = self.doc.selection.cursor;
        let shift = e.modifiers.shift;
        let edit = e.modifiers.is_edit_primary();
        let word = e.modifiers.alt || e.modifiers.control;
        match e.key_code {
            KeyCode::KeyZ if edit && !shift => { self.doc.undo(); }
            KeyCode::KeyZ | KeyCode::KeyY if edit => { self.doc.redo(); }
            KeyCode::KeyA if edit => self.doc.select_all(),
            KeyCode::KeyB | KeyCode::KeyI | KeyCode::KeyU if edit => self.mark(e.key_code),
            KeyCode::KeyV if edit => {
                if !self.pastes.iter().any(|(_, text)| text.is_some()) {
                    self.pastes.push((cx.read_clipboard(), None));
                }
            }
            KeyCode::ReturnKey => self.doc.insert_text("\n"),
            KeyCode::Tab => {
                if matches!(self.doc.blocks[pos.block].kind, BlockKind::Table(_)) {
                    let text = self.doc.blocks[pos.block].text();
                    let offsets = text.chars().enumerate().filter(|(_, c)| matches!(c, '\t' | '\n')).map(|(i, _)| i + 1);
                    let next = if shift { offsets.filter(|&o| o < pos.char_offset).last().unwrap_or(0) }
                        else { offsets.filter(|&o| o > pos.char_offset).next().unwrap_or_else(|| text.chars().count()) };
                    self.select(DocPos::new(pos.block, next), false);
                } else { self.doc.insert_text("\t") }
            }
            KeyCode::Backspace => self.doc.backspace(),
            KeyCode::Delete => self.doc.delete_forward(),
            KeyCode::ArrowLeft | KeyCode::ArrowRight => {
                let right = e.key_code == KeyCode::ArrowRight;
                let to = if !shift && !self.doc.selection.is_empty() {
                    let (a, b) = self.doc.selection.ordered();
                    if right { b } else { a }
                } else if right { self.doc.right(pos, word) } else { self.doc.left(pos, word) };
                self.select(to, shift);
            }
            KeyCode::Home | KeyCode::End => {
                let end = e.key_code == KeyCode::End;
                let p = if edit {
                    if end { self.doc.end() } else { DocPos::default() }
                } else { DocPos::new(pos.block, if end { self.doc.blocks[pos.block].len() } else { 0 }) };
                self.select(p, shift);
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown => {
                let tf = &self.flow_text;
                if let Some(r) = tf.caret_rect(self.map.byte(tf, pos), true) {
                    let dy = if e.key_code == KeyCode::ArrowDown { r.size.y + 9.0 } else { -9.0 };
                    let at = self.pos(cx, r.pos + tf.drawn_shift(cx) + dvec2(0.0, dy));
                    self.select(at, shift);
                }
            }
            _ => return,
        }
        self.changed(cx);
    }

    fn drag_files(&mut self, cx: &mut Cx, event: &Event) {
        let files = |items: &[DragItem]| items.iter().find_map(|item| match item {
            DragItem::FilePath { path, .. } if codec::image_path(Path::new(path)) => Some(PathBuf::from(path)),
            _ => None,
        });
        match event.drag_hits(cx, self.area) {
            DragHit::Drag(d) => {
                self.drop_at = if !matches!(d.state, DragState::Out) && files(&d.items).is_some() {
                    *d.response.lock().unwrap_or_else(|e| e.into_inner()) = DragResponse::Copy;
                    Some(self.map.insertion(d.abs.y))
                } else { None };
                self.redraw(cx);
            }
            DragHit::Drop(d) => {
                let before = self.drop_at.take().unwrap_or_else(|| self.map.insertion(d.abs.y));
                if let Some(path) = files(&d.items) {
                    self.insert_picture(before, Picture::File(path));
                }
                self.redraw(cx);
            }
            DragHit::DragEnd => { self.drop_at = None; self.redraw(cx) }
            _ => {}
        }
    }

    fn margin_at(&self, cx: &Cx, point: Vec2d) -> Option<bool> {
        if !self.doc.page.page_mode { return None }
        let p = point - self.area.rect(cx).pos;
        if !(0.0..=22.0).contains(&p.y) { return None }
        let x = p.x as f32;
        if (x - self.ruler.left_x).abs() <= 10.0 { Some(true) }
        else if (x - self.ruler.right_x).abs() <= 10.0 { Some(false) }
        else { None }
    }

    fn press(&mut self, cx: &mut Cx, e: &FingerDownEvent) {
        cx.set_key_focus(self.area);
        if let Some(left) = self.margin_at(cx, e.abs) {
            self.drag = Some(Drag::Margin(left));
        } else if let Some(&(i, _)) = self.map.checks.iter().find(|(_, r)| r.contains(e.abs)) {
            self.doc.toggle_check(i);
        } else if let Some(&(i, r)) = self.map.images.iter().find(|(_, r)| r.contains(e.abs)) {
            self.select(DocPos::new(i, 0), false);
            let d = r.pos + r.size - e.abs;
            self.drag = Some(if d.x < 14.0 && d.y < 14.0 {
                Drag::Resize { index: i, left: r.pos.x, fraction: (r.size.x / self.content_width) as f32 }
            } else { Drag::Image(i, e.abs) });
        } else {
            let at = self.pos(cx, e.abs);
            self.select(at, e.modifiers.shift);
            if e.tap_count >= 2 {
                let anchor = self.doc.left(at, true);
                let cursor = self.doc.right(anchor, true);
                self.doc.set_selection(DocSelection { anchor, cursor });
            }
            self.drag = Some(Drag::Selection);
        }
        self.refresh = true;
        self.redraw(cx);
    }

    fn motion(&mut self, cx: &mut Cx, abs: Vec2d) {
        match self.drag {
            Some(Drag::Margin(left)) => {
                let x = (abs.x - self.area.rect(cx).pos.x) as f32 - self.ruler.edge;
                let mut p = self.doc.page;
                let points = x * p.width_pt / self.ruler.paper_width;
                if left { p.margin_left_pt = points.max(0.0).min((p.width_pt - p.margin_right_pt - 36.0).max(0.0)) }
                else { p.margin_right_pt = (p.width_pt - points).max(0.0).min((p.width_pt - p.margin_left_pt - 36.0).max(0.0)) }
                self.margin_preview = Some(p);
            }
            Some(Drag::Resize { index, left, .. }) => {
                let fraction = ((abs.x - left) / self.content_width).clamp(0.15, 1.0) as f32;
                self.drag = Some(Drag::Resize { index, left, fraction });
            }
            Some(Drag::Image(i, _)) => {
                self.drag = Some(Drag::Image(i, abs));
                self.drop_at = Some(self.map.insertion(abs.y));
            }
            Some(Drag::Selection) => {
                self.select(self.pos(cx, abs), true);
                self.refresh = true;
            }
            None => return,
        }
        self.redraw(cx);
    }
}

impl Widget for WriteCanvas {
    fn is_interactive(&self) -> bool { true }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        self.render(cx, walk);
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if !self.scroll.handle_event(cx, event, scope).is_empty() { self.redraw(cx) }
        if self.opening { return }
        if matches!(event, Event::Drag(_) | Event::Drop(_) | Event::DragEnd) {
            self.drag_files(cx, event);
        }
        if let Event::MouseMove(e) = event {
            if self.area.rect(cx).contains(e.abs) {
                let hand = self.map.images.iter().chain(&self.map.checks).any(|(_, r)| r.contains(e.abs)) ||
                    self.margin_at(cx, e.abs).is_some();
                cx.set_cursor(if hand { MouseCursor::Hand } else { MouseCursor::Text });
            }
        }
        if let Event::Clipboard(e) = event {
            if let Some(i) = self.pastes.iter().position(|(id, _)| *id == e.request) {
                let (_, text) = self.pastes.remove(i);
                if let Some(img) = &e.content.image {
                    self.insert_picture(self.doc.selection.cursor.block + 1, Picture::Paste(img.clone()));
                } else if let Some(s) = text.as_ref().or(e.content.text.as_ref()) {
                    self.doc.replace_selection(s);
                }
                self.changed(cx);
            }
        }
        match event.hits(cx, self.area) {
            Hit::KeyFocus(_) => self.redraw(cx),
            Hit::KeyFocusLost(_) => { cx.hide_text_ime(); self.redraw(cx); }
            Hit::KeyDown(e) => self.key(cx, &e),
            Hit::TextInput(e) if e.was_paste => {
                self.pastes.retain(|(_, text)| text.is_some());
                self.pastes.push((cx.read_clipboard(), Some(e.input.clone())));
            }
            Hit::TextInput(e) => {
                if e.replace_last { self.doc.backspace() }
                self.doc.insert_text(&e.input);
                self.changed(cx);
            }
            Hit::TextCopy(e) => *e.response.borrow_mut() = Some(self.doc.selected_text()),
            Hit::TextCut(e) => {
                *e.response.borrow_mut() = Some(self.doc.selected_text());
                self.doc.replace_selection("");
                self.changed(cx);
            }
            Hit::FingerDown(e) if e.is_primary_hit() => self.press(cx, &e),
            Hit::FingerMove(e) => self.motion(cx, e.abs),
            Hit::FingerUp(_) => {
                match self.drag.take() {
                    Some(Drag::Image(i, _)) => {
                        if let Some(before) = self.drop_at.take() { self.doc.move_block(i, before) }
                    }
                    Some(Drag::Resize { index, fraction, .. }) => self.doc.resize_image(index, fraction),
                    Some(Drag::Margin(_)) => {
                        if let Some(p) = self.margin_preview.take() { self.doc.set_page(p) }
                    }
                    _ => {}
                }
                self.refresh = true;
                self.redraw(cx);
            }
            _ => {}
        }
    }
}

impl WriteCanvas {
    fn dirty(&self) -> bool {
        self.saved != self.doc.state_id() || self.title != self.path.as_deref().and_then(Path::file_name)
            .and_then(|n| n.to_str()).unwrap_or("Untitled.html")
    }

    fn send(&mut self, job: Job) -> bool {
        match self.worker.as_mut().ok_or_else(|| "File worker unavailable".to_string()).and_then(|w| w.submit(job)) {
            Ok(()) => true,
            Err(e) => { self.notice = Some(e); false }
        }
    }

    fn insert_picture(&mut self, before: usize, picture: Picture) {
        self.send(Job::Insert { root: self.root.clone(), before, picture });
    }

    fn open(&mut self, path: PathBuf, discard: bool) {
        if self.saving || self.opening {
            self.notice = Some("Please wait for the current file operation".into());
        } else if self.dirty() && !discard {
            self.pending_open = Some(path);
            self.notice = Some("Save your changes before opening another document, or discard them.".into());
        } else {
            self.opened_revision = self.doc.revision;
            self.opening = self.send(Job::Open(path));
        }
    }

    fn save(&mut self, mut path: PathBuf, export: bool) {
        if self.opening || self.saving { return }
        if export { path.set_extension("pdf"); }
        else if path.extension().is_none() { path.set_extension("html"); }
        let doc = Arc::new(if export { self.doc.snapshot() } else { self.doc.save_snapshot() });
        self.saving = self.send(Job::Save { path, export, root: self.root.clone(), doc });
        self.refresh = true;
    }

    fn file_dialog(&self) -> FileDialog {
        let folder = self.path.as_deref().and_then(Path::parent).unwrap_or(&self.root);
        FileDialog::new().set_location(folder.to_path_buf())
    }

    fn choose_save(&mut self, cx: &mut Cx, export: bool, as_new: bool) {
        let mut name = PathBuf::from(&self.title);
        if name.extension().is_none() { name.set_extension("html"); }
        if !as_new && !export {
            if let Some(path) = self.path.clone().filter(|p| p.file_name() == Some(name.as_os_str())) {
                self.save(path, false);
                return;
            }
        }
        let dialog = self.file_dialog();
        let dialog = if export {
            name.set_extension("pdf");
            dialog.set_id(live_id!(export_pdf)).add_filter("PDF".into(), vec!["pdf".into()])
        } else {
            dialog.set_id(live_id!(save_write)).add_filter("Documents".into(), ["html", "md", "rtf", "txt"].map(String::from).to_vec())
        };
        cx.open_save_file_dialog(dialog.set_filename(name.file_name().unwrap_or_default().to_string_lossy().to_string()));
    }

    /// The document as the Print sheet takes it: laid out again for each
    /// paper and orientation, starting from the page's own.
    fn print_request(&self) -> PrintRequest {
        let doc = self.doc.snapshot();
        let page = doc.page;
        let (short, long) = (page.width_pt.min(page.height_pt), page.width_pt.max(page.height_pt));
        let near = |paper: PaperSize| {
            let (w, h) = paper.points();
            (w - short).abs() < 1.0 && (h - long).abs() < 1.0
        };
        let paper = [PaperSize::A4, PaperSize::Letter, PaperSize::Legal].into_iter().find(|p| near(*p))
            .unwrap_or(PaperSize::CustomMm(short * 25.4 / 72.0, long * 25.4 / 72.0));
        let (title, root, name) = (self.title.clone(), self.root.clone(), self.title.clone());
        let mut request = PrintRequest::reflow(name, move |ticket| {
            let (width, height) = ticket.points();
            Ok(codec::print_pdf(&doc, &title, &root, width, height))
        });
        if !request.papers.contains(&paper) {
            request.papers.insert(0, paper);
        }
        request.paper = paper;
        if page.width_pt > page.height_pt {
            request.orientation = Orientation::Landscape;
        }
        request.save_dir = self.path.as_deref().and_then(Path::parent).map(Into::into).or_else(|| Some(self.root.clone()));
        request
    }

    fn print(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        if !self.opening {
            ui.print_sheet(cx, ids!(print_sheet)).open(cx, self.print_request());
        }
    }

    fn choose_open(&self, cx: &mut Cx, picture: bool) {
        let dialog = self.file_dialog();
        let dialog = if picture {
            dialog.set_id(live_id!(insert_image)).add_filter("Images".into(), ["png","jpg","jpeg","webp","svg"].map(String::from).to_vec())
        } else {
            dialog.set_id(live_id!(open_write)).add_filter("Documents".into(), ["html","htm","md","markdown","rtf","txt"].map(String::from).to_vec())
        };
        cx.open_select_file_dialog(dialog);
    }

    fn receive(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        while let Some(reply) = self.worker.as_mut().and_then(Worker::take) {
            match reply {
                Ok(Reply::Files(files)) => {
                    let mut labels = vec!["Recent files".to_string()];
                    labels.extend(files.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()));
                    ui.drop_down(cx, ids!(recent)).set_labels(cx, labels);
                    self.files = files;
                }
                Ok(Reply::Opened(path, doc)) => {
                    self.opening = false;
                    if self.doc.revision != self.opened_revision {
                        self.notice = Some("The document changed while opening. Open again to continue.".into());
                        continue;
                    }
                    self.root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
                    self.title = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.path = Some(path);
                    self.saved = doc.state_id();
                    self.doc = doc;
                    self.outline_revision = None;
                    self.svg_path = None;
                    self.suggestion = None;
                    self.pastes.clear();
                    self.drag = None;
                    self.drop_at = None;
                    self.scroll.set_scroll_pos(cx, dvec2(0.0, 0.0));
                    ui.text_input(cx, ids!(title)).set_text(cx, &self.title);
                    self.focus = true;
                    self.changed(cx);
                }
                Ok(Reply::Saved(path, version)) => {
                    self.saving = false;
                    self.title = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.path = Some(path);
                    self.saved = version;
                    ui.text_input(cx, ids!(title)).set_text(cx, &self.title);
                    if ui.widget(cx, ids!(sidebar)).visible() { self.send(Job::List); }
                    self.refresh = true;
                    if !self.dirty() {
                        ui.widget(cx, ids!(feedback)).set_visible(cx, false);
                        if self.pending_close { cx.quit() }
                        if let Some(path) = self.pending_open.take() { self.open(path, false) }
                    }
                }
                Ok(Reply::Exported(path)) => {
                    self.saving = false;
                    self.refresh = true;
                    self.notice = Some(format!("Exported {}", path.file_name().unwrap_or_default().to_string_lossy()));
                }
                Ok(Reply::Inserted(before, img)) => {
                    self.doc.insert_blocks(before, vec![Block { kind: BlockKind::Image(img), ..Default::default() }]);
                    self.focus = true;
                    self.changed(cx);
                }
                Err((operation, e)) => {
                    match operation {
                        Operation::Open => self.opening = false,
                        Operation::Save => self.saving = false,
                        Operation::Other => {}
                    }
                    self.notice = Some(e);
                    self.refresh = true;
                }
            }
        }
        if let Some(s) = &mut self.suggestion {
            match s.receive() {
                Ok(true) => {
                    ui.text_input(cx, ids!(suggestion)).set_text(cx, &s.text);
                    if s.done { ui.widget(cx, ids!(feedback)).set_visible(cx, false) }
                }
                Err(e) => {
                    self.notice = Some(format!("Local assistant unavailable. {e}"));
                    self.suggestion = None;
                }
                _ => {}
            }
        }
    }

    fn status(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        self.refresh = false;
        let s = self.doc.stats;
        ui.label(cx, ids!(stats)).set_text(cx, &format!("{} words  ·  {} chars  ·  {} paragraphs  ·  {} min read",
            s.words, s.chars, s.paragraphs, s.read_minutes()));
        ui.label(cx, ids!(state)).set_text(cx, if self.saving { "Saving…" } else if self.dirty() { "• Edited" } else { "Saved" });
        let style = self.doc.active_style();
        let b = &self.doc.blocks[self.doc.selection.cursor.block];
        let (kind, selected) = match b.kind {
            BlockKind::Heading(n) => (format!("Heading {n}"), n as usize),
            BlockKind::Blockquote => ("Quote".into(), 5),
            BlockKind::CodeBlock { .. } => ("Code".into(), 6),
            BlockKind::Image(_) => ("Image".into(), 0),
            BlockKind::Table(_) => ("Table".into(), 0),
            BlockKind::BulletList { .. } | BlockKind::NumberedList { .. } => ("List".into(), 0),
            BlockKind::Checklist { .. } => ("Checklist".into(), 0),
            _ => ("Body".into(), 0),
        };
        let size = style.font_size_pt.unwrap_or_else(|| heading_size(&b.kind));
        ui.label(cx, ids!(active)).set_text(cx, &format!("{kind}  ·  {:?} {size} pt", style.font_family));
        ui.drop_down(cx, ids!(family)).set_selected_item(cx, style.font_family as usize);
        ui.drop_down(cx, ids!(style)).set_selected_item(cx, selected);
        ui.drop_down(cx, ids!(alignment)).set_selected_item(cx, self.doc.active_alignment() as usize);
        ui.drop_down(cx, ids!(size)).set_selected_item(cx, SIZES.iter().position(|n| *n as f32 == size).unwrap_or(0));
        for (id, on) in [(live_id!(bold), style.bold), (live_id!(italic), style.italic),
            (live_id!(underline), style.underline), (live_id!(strike), style.strike), (live_id!(code), style.code),
            (live_id!(bullets), matches!(b.kind, BlockKind::BulletList { .. })),
            (live_id!(numbers), matches!(b.kind, BlockKind::NumberedList { .. })),
            (live_id!(checks), matches!(b.kind, BlockKind::Checklist { .. })),
            (live_id!(case_btn), self.options.case_sensitive), (live_id!(whole), self.options.whole_word)] {
            ui.button(cx, &[id]).set_open(cx, on);
        }
        let fmt = match Format::from_path(Path::new(&self.title)) {
            Some(Format::Markdown) => "Markdown (.md)",
            Some(Format::Rtf) => "Rich Text (.rtf)",
            Some(Format::Text) => "Plain text (.txt)",
            _ => "HTML (.html)",
        };
        ui.label(cx, ids!(format)).set_text(cx, fmt);
        ui.button(cx, ids!(mode_btn)).set_text(cx, if self.doc.page.page_mode { "Fluid" } else { "Page" });
        if !self.query.is_empty() {
            ui.label(cx, ids!(matches)).set_text(cx, &format!("{} matches", self.doc.find(&self.query, self.options).count()));
        } else { ui.label(cx, ids!(matches)).set_text(cx, "") }
        if ui.widget(cx, ids!(sidebar)).visible() && self.outline_revision != Some(self.doc.revision) {
            self.outline_revision = Some(self.doc.revision);
            self.headings.clear();
            let mut labels = vec!["Headings".to_string()];
            for (i, b) in self.doc.blocks.iter().enumerate() {
                if matches!(b.kind, BlockKind::Heading(_)) {
                    self.headings.push(i);
                    labels.push(b.text());
                }
            }
            ui.drop_down(cx, ids!(outline)).set_labels(cx, labels);
        }
        if let Some(port) = &self.port {
            let context = format!("{} · {} words · block {}", self.title, s.words, self.doc.selection.cursor.block);
            if self.reported_context != context {
                port.set_context(&context);
                self.reported_context = context;
            }
        }
        if self.reported_title != self.title {
            makepad_wm_api::set_title(cx, &self.title);
            ui.window(cx, ids!(main_window)).set_title(cx, &format!("{} — Write", self.title));
            self.reported_title.clone_from(&self.title);
        }
    }
}

fn toggle(ui: &WidgetRef, cx: &mut Cx, id: LiveId) -> bool {
    let widget = ui.widget(cx, &[id]);
    let show = !widget.visible();
    widget.set_visible(cx, show);
    show
}

impl WriteCanvas {
    fn find_bar(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        if toggle(ui, cx, live_id!(find_bar)) {
            let field = ui.text_input(cx, ids!(query));
            self.query = field.text();
            field.set_key_focus(cx);
        } else {
            self.query.clear();
            self.focus = true;
        }
        self.changed(cx);
    }

    fn link_bar(&self, cx: &mut Cx, ui: &WidgetRef) {
        if toggle(ui, cx, live_id!(link_bar)) {
            let field = ui.text_input(cx, ids!(url));
            field.set_text(cx, &self.doc.active_style().link.unwrap_or_default());
            field.set_key_focus(cx);
        }
    }

    fn assistant(&mut self, cx: &mut Cx, ui: &WidgetRef, action: &str) {
        self.suggestion = Some(ai::Suggestion::start(&self.doc, action));
        ui.text_input(cx, ids!(suggestion)).set_text(cx, "");
        self.notice = Some("Writing with local AI…".into());
    }

    fn actions(&mut self, cx: &mut Cx, ui: &WidgetRef, actions: &Actions) {
        for action in actions {
            if let Some(load) = action.downcast_ref::<image_cache::AsyncImageLoad>() {
                if let Some(result) = load.result.borrow_mut().take() {
                    image_cache::process_async_image_load(cx, &load.image_path, result);
                }
                self.redraw(cx);
            }
            if action.downcast_ref::<image_cache::AsyncSvgLoad>().is_some() { self.redraw(cx) }
            match action.downcast_ref::<FileDialogAction>() {
                Some(FileDialogAction::FileSelected { id, paths }) => {
                    let Some(path) = paths.first() else { continue };
                    if *id == live_id!(insert_image) {
                        self.insert_picture(self.doc.selection.cursor.block + 1, Picture::File(path.clone()));
                    } else if *id == live_id!(open_write) { self.open(path.clone(), false) }
                }
                Some(FileDialogAction::SaveFileSelected { id, path }) if *id == live_id!(save_write) || *id == live_id!(export_pdf) => {
                    self.save(path.clone(), *id == live_id!(export_pdf));
                }
                _ => {}
            }
        }
        macro_rules! hit {
            ($id:ident) => { ui.button(cx, ids!($id)).clicked(actions) };
        }
        macro_rules! pick {
            ($id:ident) => { ui.drop_down(cx, ids!($id)).changed(actions) };
        }
        if hit!(dismiss) || hit!(discard) {
            ui.widget(cx, ids!(feedback)).set_visible(cx, false);
            if hit!(discard) {
                if self.pending_close { cx.quit() }
                if let Some(path) = self.pending_open.take() { self.open(path, true) }
            } else if self.pending_close { cx.cancel_quit() }
            self.pending_open = None;
            self.pending_close = false;
        }
        if let Some(title) = ui.text_input(cx, ids!(title)).changed(actions) {
            self.title = title;
            self.refresh = true;
        }
        if hit!(sidebar_btn) {
            if toggle(ui, cx, live_id!(sidebar)) { self.send(Job::List); }
            self.refresh = true;
        }
        if let Some(n) = pick!(recent) {
            if let Some(path) = n.checked_sub(1).and_then(|i| self.files.get(i)).cloned() {
                self.open(path, false);
                ui.drop_down(cx, ids!(recent)).set_selected_item(cx, 0);
            }
        }
        if let Some(n) = pick!(outline) {
            if let Some(i) = n.checked_sub(1).and_then(|i| self.headings.get(i)).copied() {
                self.select(DocPos::new(i, 0), false);
                self.focus = true;
                self.changed(cx);
            }
        }
        if hit!(open_btn) { self.choose_open(cx, false) }
        if hit!(print_btn) { self.print(cx, ui) }
        if hit!(save_btn) || hit!(save_as) || hit!(export_btn) { self.choose_save(cx, hit!(export_btn), hit!(save_as)) }
        if hit!(image) { self.choose_open(cx, true) }
        if hit!(find_btn) || hit!(close_find) { self.find_bar(cx, ui) }
        if hit!(link) { self.link_bar(cx, ui) }
        if hit!(assistant_btn) { toggle(ui, cx, live_id!(assistant)); }
        for (id, task) in [
            (live_id!(polish), "Polish the prose without changing its meaning"),
            (live_id!(grammar), "Fix grammar and spelling"),
            (live_id!(summarize), "Summarize concisely"),
            (live_id!(expand), "Expand this outline into paragraphs"),
            (live_id!(convert), "Convert this material into a Markdown table with a header and separator row"),
        ] {
            if ui.button(cx, &[id]).clicked(actions) { self.assistant(cx, ui, task) }
        }
        if hit!(cancel) || hit!(apply) {
            if hit!(apply) {
                let Some(s) = &self.suggestion else { return };
                if let Err(e) = s.apply(&mut self.doc, &ui.text_input(cx, ids!(suggestion)).text()) {
                    self.notice = Some(e.into());
                    return;
                }
                self.notice = Some("AI updated the document · Undo".into());
                self.changed(cx);
            } else { ui.widget(cx, ids!(feedback)).set_visible(cx, false); }
            self.suggestion = None;
            ui.text_input(cx, ids!(suggestion)).set_text(cx, "");
        }
        if let Some(query) = ui.text_input(cx, ids!(query)).changed(actions) {
            self.query = query;
            self.changed(cx);
        }
        if hit!(case_btn) || hit!(whole) {
            self.options.case_sensitive ^= hit!(case_btn);
            self.options.whole_word ^= hit!(whole);
            self.changed(cx);
        }
        let enter = ui.text_input(cx, ids!(query)).returned(actions);
        if hit!(next) || hit!(previous) || hit!(replace) || enter.is_some() {
            if hit!(replace) && self.doc.find(&self.query, self.options).any(|s| s.ordered() == self.doc.selection.ordered()) {
                self.doc.replace_selection(&ui.text_input(cx, ids!(replacement)).text());
            }
            self.doc.find_next(&self.query, self.options, hit!(previous) || enter.is_some_and(|(_, m)| m.shift));
            self.changed(cx);
        }
        if hit!(replace_all) {
            let n = self.doc.replace_all(&self.query, &ui.text_input(cx, ids!(replacement)).text(), self.options);
            self.notice = Some(format!("Replaced {n} matches"));
            self.changed(cx);
        }
        if hit!(highlight) || hit!(color) {
            let widget = ui.widget(cx, ids!(palette));
            let bg = hit!(highlight);
            widget.set_visible(cx, !widget.visible() || self.highlight != bg);
            self.highlight = bg;
            ui.label(cx, ids!(palette_title)).set_text(cx, if bg { "Highlight" } else { "Text color" });
        }
        let swatches = [live_id!(c0), live_id!(c1), live_id!(c2), live_id!(c3), live_id!(c4), live_id!(c5),
            live_id!(c6), live_id!(c7), live_id!(c8), live_id!(c9), live_id!(c10), live_id!(c11)];
        let swatch = swatches.iter().position(|id| ui.button(cx, &[*id]).clicked(actions));
        let index = self.doc.selection.cursor.block;
        if let Some(i) = pick!(zoom) {
            self.zoom = i;
        } else if let Some(i) = pick!(style) {
            self.doc.set_kind(match i {
                1..=4 => BlockKind::Heading(i as u8),
                5 => BlockKind::Blockquote,
                6 => BlockKind::CodeBlock { lang: String::new() },
                _ => BlockKind::Paragraph,
            });
        } else if let Some(i) = pick!(family) {
            self.doc.format(|s| s.font_family = [FontFamily::Sans, FontFamily::Serif, FontFamily::Mono][i]);
        } else if let Some(i) = pick!(size) {
            self.doc.format(|s| s.font_size_pt = (i != 0).then_some(SIZES[i] as f32));
        } else if let Some(i) = pick!(alignment) {
            self.doc.set_align([TextAlign::Left, TextAlign::Center, TextAlign::Right, TextAlign::Justify][i]);
        } else if hit!(mode_btn) {
            let mut page = self.doc.page;
            page.page_mode = !page.page_mode;
            self.doc.set_page(page);
        } else if hit!(undo_btn) { self.doc.undo(); }
        else if hit!(redo_btn) { self.doc.redo(); }
        else if hit!(bold) { self.mark(KeyCode::KeyB) }
        else if hit!(italic) { self.mark(KeyCode::KeyI) }
        else if hit!(underline) { self.mark(KeyCode::KeyU) }
        else if hit!(strike) { self.mark(KeyCode::KeyS) }
        else if hit!(code) { self.mark(KeyCode::KeyC) }
        else if swatch.is_some() || hit!(clear_color) {
            let color = swatch.map(|n| COLORS[n]);
            self.doc.format(|s| if self.highlight { s.highlight = color } else { s.color = color });
            ui.widget(cx, ids!(palette)).set_visible(cx, false);
        } else if hit!(bullets) || hit!(numbers) || hit!(checks) {
            let kind = if hit!(bullets) { BlockKind::BulletList { indent: 0 } }
                else if hit!(numbers) { BlockKind::NumberedList { indent: 0 } }
                else { BlockKind::Checklist { checked: false, indent: 0 } };
            self.doc.set_kind(if std::mem::discriminant(&self.doc.blocks[index].kind) == std::mem::discriminant(&kind) {
                BlockKind::Paragraph
            } else { kind });
        } else if hit!(rule) {
            self.doc.insert_blocks(index + 1, vec![Block { kind: BlockKind::HorizontalRule, ..Default::default() }, Block::default()]);
        } else if hit!(table) {
            if matches!(self.doc.blocks[index].kind, BlockKind::Table(_)) {
                toggle(ui, cx, live_id!(table_menu));
            } else {
                let table = TableData {
                    headers: ["Column 1", "Column 2"].map(|s| TableCell { runs: vec![Run::plain(s)], ..Default::default() }).to_vec(),
                    rows: vec![vec![TableCell::default(); 2]; 2],
                    col_widths_frac: vec![0.5, 0.5],
                };
                self.doc.insert_blocks(index + 1, vec![Block { kind: BlockKind::Table(table), ..Default::default() }]);
            }
        } else if hit!(add_row) || hit!(add_column) || hit!(remove_table) {
            if matches!(self.doc.blocks[index].kind, BlockKind::Table(_)) {
                if hit!(add_row) { self.doc.add_row() }
                else if hit!(add_column) { self.doc.add_column() }
                else { self.doc.remove_block(index) }
            }
            ui.widget(cx, ids!(table_menu)).set_visible(cx, false);
        } else if hit!(set_link) || hit!(unlink) || ui.text_input(cx, ids!(url)).returned(actions).is_some() {
            let url = ui.text_input(cx, ids!(url)).text();
            let link = (!hit!(unlink) && !url.is_empty()).then_some(url);
            self.doc.format(|s| s.link = link.clone());
            ui.widget(cx, ids!(link_bar)).set_visible(cx, false);
        } else { return }
        self.focus = true;
        self.changed(cx);
    }

    pub fn app_event(&mut self, cx: &mut Cx, ui: &WidgetRef, event: &Event) {
        match event {
            Event::Startup => {
                self.root = codec::documents();
                self.title = "Untitled.html".into();
                self.zoom = 2;
                self.port = AiServicePort::open(cx, ai::manifest());
                match Worker::start(cx) {
                    Ok(worker) => self.worker = Some(worker),
                    Err(e) => self.notice = Some(e),
                }
                if let Some(path) = std::env::args_os().skip(1).map(PathBuf::from).find(|p| Format::from_path(p).is_some()) {
                    self.open(std::path::absolute(&path).unwrap_or(path), false);
                }
                self.refresh = true;
                self.focus = true;
            }
            Event::Signal => self.receive(cx, ui),
            Event::Actions(actions) => self.actions(cx, ui, actions),
            // The open Print sheet has the keyboard.
            Event::KeyDown(_) if ui.print_sheet(cx, ids!(print_sheet)).is_open() => {}
            Event::KeyDown(e) if is_print_shortcut(e) => self.print(cx, ui),
            Event::KeyDown(e) if e.modifiers.is_edit_primary() => match e.key_code {
                KeyCode::KeyF => self.find_bar(cx, ui),
                KeyCode::KeyK => self.link_bar(cx, ui),
                KeyCode::KeyS => self.choose_save(cx, false, e.modifiers.shift),
                KeyCode::KeyO => self.choose_open(cx, false),
                KeyCode::KeyG => {
                    self.doc.find_next(&self.query, self.options, e.modifiers.shift);
                    self.changed(cx);
                }
                _ => {}
            }
            Event::Custom(json) => match makepad_wm_api::WmEvent::parse(json) {
                Some(makepad_wm_api::WmEvent::Open { path }) => self.open(path.into(), false),
                Some(makepad_wm_api::WmEvent::CloseRequested) => {
                    if self.dirty() { self.pending_close = true } else { cx.quit() }
                }
                _ => {}
            }
            Event::WindowCloseRequested(e) if self.dirty() => {
                e.accept_close.set(false);
                self.pending_close = true;
            }
            Event::QuitRequested(e) if self.dirty() => {
                e.handled.set(true);
                self.pending_close = true;
            }
            _ => {}
        }
        if self.pending_close && matches!(event, Event::WindowCloseRequested(_) | Event::QuitRequested(_) | Event::Custom(_)) {
            self.notice = Some("Save changes before closing, or discard them.".into());
        }
        let calls = self.port.as_mut().map(|p| p.handle_event(cx, event)).unwrap_or_default();
        for ev in calls {
            match ev {
                PortEvent::Call(call) => {
                    let revision = self.doc.revision;
                    let result = ai::answer(&mut self.doc, &self.title, &call);
                    if let Some(port) = &self.port { port.reply(result) }
                    if self.doc.revision != revision {
                        self.notice = Some("AI updated the document · Undo".into());
                        self.changed(cx);
                    }
                }
                PortEvent::Registered(_) => { self.reported_context.clear(); self.refresh = true; }
                _ => {}
            }
        }
        if self.refresh { self.status(cx, ui) }
        if let Some(message) = self.notice.take() {
            ui.label(cx, ids!(message)).set_text(cx, &message);
            ui.widget(cx, ids!(feedback)).set_visible(cx, true);
            ui.widget(cx, ids!(discard)).set_visible(cx, self.pending_open.is_some() || self.pending_close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_recipes_draw_editable_fields_in_both_modes() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        cx.with_vm(makepad_widgets::script_mod);
        let ui = cx.with_vm(|vm| {
            script_mod(vm);
            let value = script_eval!(vm, { use mod.widgets.* WriteView{} });
            let root = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            root
        });
        let canvas = ui.widget(&cx, ids!(canvas));
        let overlay = cx.with_vm(|vm| Overlay::script_new(vm));
        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let mut doc = codec::html::decode(
            "<h1>Title</h1><p>  A<strong>café</strong></p><p></p><hr>\
             <ul><li data-checked=\"true\">Done</li><li data-checked=\"false\">Pending</li></ul>\
             <table><tr><th>One</th><th>Two</th></tr><tr><td></td><td>Three</td></tr></table>");
        doc.blocks[1].align = TextAlign::Right;
        canvas.borrow_mut::<WriteCanvas>().unwrap().doc = doc;
        for (page_mode, width) in [(true, 1100.0), (false, 540.0)] {
            {
                let mut editor = canvas.borrow_mut::<WriteCanvas>().unwrap();
                editor.doc.page.page_mode = page_mode;
                editor.query = "café".into();
                editor.zoom = 2;
            }
            let size = dvec2(width, 720.0);
            pass.set_size(&mut cx, size);
            {
                let event = DrawEvent::default();
                let mut draw = CxDraw::new(&mut cx, &event);
                let mut cx2d = Cx2d::new(&mut draw);
                cx2d.begin_pass(&pass, None);
                list.begin_always(&mut cx2d);
                cx2d.begin_root_turtle(size, Layout::flow_overlay());
                overlay.begin(&mut cx2d);
                ui.draw_all(&mut cx2d, &mut Scope::empty());
                overlay.end(&mut cx2d);
                cx2d.end_pass_sized_turtle();
                list.end(&mut cx2d);
                cx2d.end_pass(&pass);
            }
            let editor = canvas.borrow::<WriteCanvas>().unwrap();
            let tf = &editor.flow_text;
            assert!(editor.content_width > 300.0);
            assert_eq!(editor.map.checks.len(), 2);
            assert!(editor.map.checks[0].1.size.x > 0.0);
            let [(a, first), (b, second)] = editor.map.checks[..] else { unreachable!() };
            assert_eq!(first.size, second.size);
            assert_eq!(first.pos.x, second.pos.x);
            let start = |i| tf.caret_rect(editor.map.byte(tf, DocPos::new(i, 0)), true).unwrap().pos.x;
            assert_eq!(start(a), start(b));
            assert_eq!(tf.marks().len(), 1);
            let m = tf.marks()[0];
            assert_eq!(&tf.tracked_text()[m.start..m.end], "café");
            for (i, b) in editor.doc.blocks.iter().enumerate() {
                for n in 0..=b.len() {
                    let p = DocPos::new(i, n);
                    let byte = editor.map.byte(tf, p);
                    assert_eq!(editor.map.pos(tf, byte), p);
                    assert!(tf.caret_rect(byte, true).is_some(), "{p:?}");
                }
            }
        }

        // Cmd+P (Ctrl+P elsewhere) opens the Print sheet on this document.
        let sheet = ui.print_sheet(&cx, ids!(print_sheet));
        sheet.borrow_mut().unwrap().set_backend(Box::new(makepad_print_ui::controls::NoPrinters));
        let apple = cfg!(target_vendor = "apple");
        let modifiers = KeyModifiers { logo: apple, control: !apple, ..Default::default() };
        let key = Event::KeyDown(KeyEvent { key_code: KeyCode::KeyP, modifiers, ..Default::default() });
        let mut editor = canvas.borrow_mut::<WriteCanvas>().unwrap();
        editor.title = "Notes.html".into();
        editor.app_event(&mut cx, &ui, &key);
        assert!(sheet.is_open());
        assert_eq!(sheet.borrow().unwrap().title(), Some("Notes.html"));
        // The page's own paper leads the choices.
        let mut request = editor.print_request();
        assert_eq!(request.paper, PaperSize::Letter);
        let ticket = makepad_print_ui::print::PrintTicket { paper: PaperSize::A4, ..Default::default() };
        let document = request.source.document(&ticket).unwrap();
        let bytes = makepad_print_ui::save_pdf::pdf_bytes(&document, &ticket).unwrap();
        let mut pdf = makepad_pdf_parse::PdfDocument::parse(&bytes).unwrap();
        assert!((pdf.page(0).unwrap().width() - 595.28).abs() < 0.1, "laid out again on A4");
    }
}
