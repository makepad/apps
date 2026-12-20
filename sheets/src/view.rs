//! The spreadsheet surface: the grid, the formula bar, the toolbar, the sheet
//! tabs and the status bar, plus every gesture that ties them together.
//!
//! The stock `DataGrid` widget already owns cell drawing, scrolling, selection,
//! arrow/Tab/Enter navigation, and resizing. What lives here
//! is everything above that: which text a cell shows, the in-cell editor, the
//! fill handle, paste, undo/redo, formatting and the chrome.

use crate::docs;
use crate::formula::{Value, FUNCTIONS};
use crate::sheet::{self, HAlign, NumFormat, Pos, Workbook};
use crate::theme;
use makepad_print_ui::{is_print_shortcut, print, PrintRequest, PrintSheetAction, PrintSheetWidgetExt};
use makepad_widgets::makepad_platform::storage::{StorageHandle, StorageRequestId, StorageResponse, StorageResult};
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle};
use makepad_widgets::*;

const ROWS: usize = 1000;
const COLS: usize = 64;
/// Must match `default_col_width` in the splash below.
const DEFAULT_COL_WIDTH: f64 = 96.0;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.PrintSheetRegistered = #(makepad_print_ui::register(vm))

    // SolidView, not View: a plain View's draw_bg is a bare DrawQuad with no
    // colour, so `show_bg` alone paints nothing.
    let Sep = SolidView{
        width: 1 height: 16
        margin: Inset{left: 3 right: 3}
        draw_bg +: {color: mod.theme.color_bevel_outset_2}
    }

    // Compact toolbar controls inherit the active Splash style.
    let TBtn = Button{
        height: 24 width: Fit
        margin: 0
        padding: Inset{left: 7 right: 7 top: 3 bottom: 3}
        align: Align{x: 0.5 y: 0.5}
        draw_text +: {
            color: mod.theme.color_text
            color_hover: mod.theme.color_text_hover
            text_style: theme.font_regular{font_size: 8.5}
        }
    }

    let SheetTabBtn = TBtn{
        height: 20
        padding: Inset{left: 10 right: 10 top: 2 bottom: 2}
    }

    let FieldInput = TextInput{
        height: 22
        margin: 0
        padding: Inset{left: 6 right: 5 top: 3 bottom: 2}
        draw_text +: {
            text_style: TextStyle{
                font_family: FontFamily{
                    latin := FontMember{
                        res: crate_resource("self:../../../widgets/resources/jetbrains_mono_variable.ttf")
                        asc: 0.0 desc: 0.0 weight: 400.0
                    }
                }
                font_size: 9.0
                line_spacing: 1.2
            }
            color: mod.theme.color_text_hover
            color_hover: mod.theme.color_text_hover
            color_focus: mod.theme.color_text_hover
            color_down: mod.theme.color_text_hover
            color_empty: mod.theme.color_text_disabled
        }
    }

    mod.widgets.MpSheetsBase = #(MpSheets::register_widget(vm))
    mod.widgets.MpSheets = set_type_default() do mod.widgets.MpSheetsBase{
        width: Fill height: Fill
        flow: Down

        draw_italic +: {text_style: theme.font_italic{font_size: 9.0}}
        draw_bold_italic +: {text_style: theme.font_bold_italic{font_size: 9.0}}

        toolbar := ScrollXView{
            width: Fill height: Fit
            min_height: 44
            show_bg: true
            flow: Right spacing: 3
            padding: Inset{left: 6 right: 6 top: 4 bottom: 4}
            align: Align{y: 0.5}
            draw_bg +: {color: mod.theme.color_bg_container}

            new_btn := TBtn{text: "New"}
            disk_controls := View{
                width: Fit height: Fit
                flow: Right spacing: 3 align: Align{y: 0.5}
                open_btn := TBtn{text: "Open"}
                save_btn := TBtn{text: "Save"}
                path_input := FieldInput{
                    width: 190
                    empty_text: ".xlsx, .csv or .tsv"
                }
            }
            demo_pick := View{
                width: Fit height: Fit
                visible: false
                demo_picker := DropDown{
                    width: 180 height: 24
                    labels: ["Open demo..."]
                }
            }
            export_pdf_btn := TBtn{text: "Export PDF"}
            sep1 := Sep{}
            undo_btn := TBtn{text: "Undo"}
            redo_btn := TBtn{text: "Redo"}
            sep2 := Sep{}
            bold_btn := TBtn{
                text: "B"
                draw_text +: {text_style: theme.font_bold{font_size: 9.5}}
            }
            italic_btn := TBtn{
                text: "I"
                draw_text +: {text_style: theme.font_italic{font_size: 9.5}}
            }
            sep3 := Sep{}
            align_l := TBtn{text: "L"}
            align_c := TBtn{text: "C"}
            align_r := TBtn{text: "R"}
            sep4 := Sep{}
            fmt_gen := TBtn{text: "Gen"}
            fmt_dec := TBtn{text: "0.00"}
            fmt_thou := TBtn{text: "1,000"}
            fmt_pct := TBtn{text: "%"}
            fmt_usd := TBtn{text: "USD"}
            fmt_eur := TBtn{text: "EUR"}
            fmt_gbp := TBtn{text: "GBP"}
            fmt_date := TBtn{text: "ISO Date"}
            paste_values := TBtn{text: "Paste Values"}
            sep5 := Sep{}
            // DropDown and TextInput have no `visible` of their own, so
            // the phone hides them through a wrapper.
            fx_wrap := View{
                width: Fit height: Fit
                fx_menu := DropDown{
                    width: 108 height: 24
                    labels: ["fx"]
                            draw_text +: {
                        text_style: theme.font_regular{font_size: 8.5}
                        color: mod.theme.color_text
                    }
                }
            }
            // The phone's overflow: opens `more_panel` in place of the grid.
            more_btn := TBtn{visible: false text: "More"}
        }

        decision := SolidView{
            visible: false
            width: Fill height: Fit
            padding: Inset{left: 10 right: 10 top: 6 bottom: 6}
            flow: Down spacing: 5
            draw_bg +: {color: mod.theme.color_fg_app}
            decision_message := Label{
                width: Fill height: Fit
                draw_text +: {
                    color: mod.theme.color_text
                    text_style: theme.font_bold{font_size: 10}
                }
            }
            View{
                width: Fill height: Fit
                flow: Right spacing: 6 align: Align{y: 0.5}
                decision_cancel := TBtn{text: "Cancel"}
                decision_copy := TBtn{text: "Save a Copy"}
                decision_confirm := TBtn{text: "Discard"}
            }
        }

        formula_bar := SolidView{
            width: Fill height: Fit
            min_height: 44
            flow: Right spacing: 6
            padding: Inset{left: 6 right: 6 top: 3 bottom: 3}
            align: Align{y: 0.5}
            draw_bg +: {color: mod.theme.color_bg_app}

            name_box := FieldInput{width: 76 empty_text: ""}
            fx_label := Label{
                text: "fx"
                align: Align{x: 0.5 y: 0.5}
                draw_text +: {
                    color: mod.theme.color_text_disabled
                    text_style: theme.font_italic{font_size: 9.5}
                }
            }
            formula_input := FieldInput{
                width: Fill
                empty_text: "Enter a value, or = to start a formula"
            }
        }

        // The grid, and the phone's command sheet over it: a scrolling
        // list of 48 pt rows (commands, then the functions) that stays
        // reachable in the 332 pt landscape where a popup menu would not.
        body := View{
            width: Fill height: Fill
            flow: Overlay
            grid_wrap := View{
                width: Fill height: Fill
                grid := DataGrid{
                    width: Fill height: Fill
                    rows: 1000
                    cols: 64
                    default_col_width: 96.0
                    default_row_height: 22.0
                    col_header_height: 22.0
                    row_header_width: 48.0
                    cell_pad_x: 6.0
                    zebra_stripes: false

                    color_bg: mod.theme.color_bg_app
                    color_cell: mod.theme.color_bg_app
                    color_cell_alt: mod.theme.color_bg_app
                    color_text: mod.theme.color_text
                    color_header: mod.theme.color_fg_app
                    color_header_active: mod.theme.color_bevel_outset_2
                    color_header_text: mod.theme.color_text_hover
                    color_selection: mod.sheets.sel_fill
                    color_selection_border: mod.theme.color_focus
                    color_drag_marker: mod.theme.color_focus
                    color_resize_guide: mod.sheets.accent_ghost

                    draw_cell +: {
                        border_color: uniform(mod.theme.color_bevel_outset_2)
                        border_size: uniform(1.0)
                    }
                    draw_text +: {
                        text_style: TextStyle{
                            font_family: FontFamily{
                                latin := FontMember{
                                    res: crate_resource("self:../../../widgets/resources/jetbrains_mono_variable.ttf")
                                    asc: 0.0 desc: 0.0 weight: 400.0
                                }
                            }
                            font_size: 9.0
                            line_spacing: 1.2
                        }
                        color: mod.theme.color_text
                    }
                    draw_text_bold +: {
                        text_style: TextStyle{
                            font_family: FontFamily{
                                latin := FontMember{
                                    res: crate_resource("self:../../../widgets/resources/jetbrains_mono_variable.ttf")
                                    asc: 0.0 desc: 0.0 weight: 700.0
                                }
                            }
                            font_size: 9.0
                            line_spacing: 1.2
                        }
                        color: mod.theme.color_text_hover
                    }

                    Editor := TextInput{
                        width: Fill height: Fill
                        margin: 0
                        padding: Inset{left: 5 right: 4 top: 3 bottom: 2}
                                draw_text +: {
                            text_style: TextStyle{
                                font_family: FontFamily{
                                    latin := FontMember{
                                        res: crate_resource("self:../../../widgets/resources/jetbrains_mono_variable.ttf")
                                        asc: 0.0 desc: 0.0 weight: 400.0
                                    }
                                }
                                font_size: 9.0
                                line_spacing: 1.2
                            }
                            color: mod.theme.color_text_hover
                            color_hover: mod.theme.color_text_hover
                            color_focus: mod.theme.color_text_hover
                            color_down: mod.theme.color_text_hover
                        }
                    }
                }
            }
            more_panel := SolidView{
                visible: false
                width: Fill height: Fill
                draw_bg +: {color: mod.theme.color_bg_app}
                more_list := PortalList{
                    width: Fill height: Fill
                    Row := ButtonFlat{
                        width: Fill height: 48 margin: 0
                        padding: Inset{left: 16 right: 16}
                        align: Align{x: 0.0 y: 0.5}
                        draw_bg +: {color: #0000 color_hover: mod.theme.color_fg_app color_down: mod.theme.color_fg_app border_size: 0.0 border_radius: 0.0}
                        draw_text +: {
                            color: mod.theme.color_text color_hover: mod.theme.color_text_hover color_down: mod.theme.color_text_hover
                            text_style: theme.font_regular{font_size: 10.5}
                        }
                    }
                    Header := Label{
                        width: Fill height: 40 padding: Inset{left: 8 top: 8}
                        draw_text +: {color: mod.theme.color_text_disabled text_style: theme.font_bold{font_size: 9}}
                    }
                }
            }
        }

        tabbar := SolidView{
            width: Fill height: 26
            flow: Right spacing: 3
            padding: Inset{left: 6 right: 6 top: 3 bottom: 3}
            align: Align{y: 0.5}
            draw_bg +: {color: mod.theme.color_bg_container}

            // The tabs scroll sideways; "+" and Rename's field sit outside
            // the strip, so any number of long names keeps them on screen.
            prev_tabs := SheetTabBtn{text: "‹" visible: false}
            tab_strip := PortalList{
                width: Fill height: Fill
                flow: Right align: Align{y: 0.5}
                use_vertical_finger_scroll: true
                Tab := SheetTabBtn{height: Fill margin: Inset{right: 3}}
                Active := SheetTabBtn{
                    height: Fill margin: Inset{right: 3}
                    draw_text +: {
                        text_style: theme.font_bold{font_size: 9.0}
                        color: mod.theme.color_text_hover
                    }
                    draw_bg +: {border_color: mod.theme.color_focus border_size: 1.0}
                }
            }
            next_tabs := SheetTabBtn{text: "›" visible: false}
            add_tab := SheetTabBtn{text: "+"}
            tab_sep := Sep{}
            rename_wrap := View{
                width: Fit height: Fit
                rename_input := FieldInput{width: 118 height: 20 empty_text: "rename sheet"}
            }
            del_tab := SheetTabBtn{text: "Delete"}
        }

        statusbar := SolidView{
            width: Fill height: 22
            flow: Right spacing: 12
            padding: Inset{left: 8 right: 8}
            align: Align{y: 0.5}
            draw_bg +: {color: mod.theme.color_fg_app}

            status_msg := Label{
                width: Fill
                draw_text +: {
                    color: mod.theme.color_text_disabled
                    text_style: theme.font_regular{font_size: 8.5}
                }
            }
            status_stats := Label{
                width: Fit
                draw_text +: {
                    color: mod.theme.color_text
                    text_style: TextStyle{
                        font_family: FontFamily{
                            latin := FontMember{
                                res: crate_resource("self:../../../widgets/resources/jetbrains_mono_variable.ttf")
                                asc: 0.0 desc: 0.0 weight: 400.0
                            }
                        }
                        font_size: 8.5
                        line_spacing: 1.2
                    }
                }
            }
        }

        print_sheet := mod.widgets.PrintSheet{}
    }
}

/// One visible cell's absolute rectangle, recorded while drawing so that the
/// fill handle can be hit-tested against the same geometry the user sees.
#[derive(Clone, Copy)]
pub struct CellRect {
    row: usize,
    display_col: usize,
    rect: Rect,
}

/// An in-progress fill-handle drag.
#[derive(Clone, Copy)]
pub struct FillDrag {
    s0: Pos,
    s1: Pos,
    cur: Pos,
}

fn initial_workbook() -> Workbook {
    docs::docs().initial()
}

#[derive(Clone, Debug, Default)]
pub enum MpSheetsAction {
    #[default]
    None,
    CellClicked {
        sheet: String,
        pos: Pos,
        hyperlink: Option<String>,
    },
    WorkbookModified,
}

enum DocumentAction {
    New,
    Open(String),
    Demo(docs::DemoDoc),
    Close,
    Delete(u64),
    Write(Box<docs::Save>),
}

struct Prompt {
    action: DocumentAction,
    message: String,
    confirm: &'static str,
}

enum StorageOperation {
    Read(docs::Target),
    Check(Box<docs::Save>),
    Write(docs::Target, docs::SaveOutcome),
    ExportPdf(String),
}

#[derive(Default)]
struct DocumentState {
    version: docs::Version,
    saved: u64,
    path: Option<String>,
    prompt: Option<Prompt>,
    storage: Option<(StorageRequestId, StorageOperation)>,
    task: Option<TaskHandle<Result<docs::Reply, String>>>,
}

impl DocumentState {
    fn replace(&mut self) {
        let id = self.version.id + 1;
        *self = Self::default();
        self.version.id = id;
    }

    fn modified(&mut self) {
        self.version.revision += 1;
        self.prompt = None;
    }

    fn dirty(&self) -> bool {
        self.version.revision != self.saved
    }

    fn busy(&self) -> bool {
        self.storage.is_some() || self.task.is_some()
    }
}

fn print_options(paper: print::PaperSize, orientation: print::Orientation) -> crate::pdf::SheetPdfOptions {
    crate::pdf::SheetPdfOptions {
        paper: match paper {
            print::PaperSize::Letter => crate::pdf::PaperSize::Letter,
            _ => crate::pdf::PaperSize::A4,
        },
        orientation: match orientation {
            print::Orientation::Landscape => crate::pdf::Orientation::Landscape,
            _ => crate::pdf::Orientation::Portrait,
        },
        ..Default::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Editor {
    Grid,
    Formula,
}

struct Draft {
    sheet_id: u64,
    pos: Pos,
    text: String,
    editor: Editor,
}

#[derive(Script, ScriptHook, Widget)]
pub struct MpSheets {
    #[deref]
    view: View,
    #[live]
    draw_fill: DrawColor,
    #[live]
    draw_italic: DrawText,
    #[live]
    draw_bold_italic: DrawText,

    #[rust(initial_workbook())]
    wb: Workbook,
    #[rust]
    meta: crate::xlsx::WorkbookMeta,
    #[rust]
    embedded: bool,
    #[rust]
    read_only: bool,
    #[rust]
    editing: Option<Draft>,
    #[rust]
    seed_editor: bool,
    #[rust]
    defer_stats: bool,
    #[rust]
    clipboard: Option<sheet::CellCopy>,
    #[rust]
    tabs: Vec<usize>,
    #[rust]
    current_tab: usize,
    #[rust]
    extent: Pos,
    #[rust]
    sized_columns: Vec<usize>,
    #[rust]
    selections: std::collections::HashMap<u64, GridSelection>,
    #[rust]
    fill: Option<FillDrag>,
    #[rust]
    cell_rects: Vec<CellRect>,
    #[rust]
    handle_rect: Option<Rect>,
    #[rust]
    status: String,
    #[rust]
    chrome_synced: bool,
    #[rust]
    widths_applied: bool,
    #[rust]
    storage: Option<StorageHandle>,
    #[rust]
    document: DocumentState,
    /// The chrome layout last applied (desktop or a phone orientation) and
    /// the width it was sized for.
    #[rust]
    chrome_mode: Option<(ChromeMode, i64)>,
    /// The phone's "Rename sheet": the rename field shows until it returns.
    #[rust]
    renaming: bool,
    /// The phone's command sheet is showing in place of the grid.
    #[rust]
    more_open: bool,
}

/// Desktop keeps the dense 24 pt chrome. The phone (narrower than 700 pt,
/// or shorter than 420 pt in landscape) gets 48 pt targets in 56 pt rows,
/// with the file and format commands behind "More" in portrait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChromeMode {
    Desktop,
    PhonePortrait,
    PhoneLandscape,
}

impl ChromeMode {
    fn for_size(size: Vec2d) -> Self {
        if size.x < 700.0 {
            Self::PhonePortrait
        } else if size.y < 420.0 {
            Self::PhoneLandscape
        } else {
            Self::Desktop
        }
    }
    fn phone(self) -> bool {
        self != Self::Desktop
    }
}

/// The phone's command sheet, in order; the functions follow under a header.
const MORE_COMMANDS: [&str; 21] = [
    "New", "Open", "Save", "Export PDF", "Redo", "Bold", "Italic", "Align left", "Align center", "Align right",
    "General", "Two decimals", "Thousands", "Percent", "USD", "EUR", "GBP", "ISO Date", "Paste Values", "Rename sheet", "Delete sheet",
];

/// One row of the command sheet.
#[derive(Clone, Copy)]
enum MoreRow {
    Command(&'static str),
    Header,
    Function(usize),
}

fn more_rows(embedded: bool) -> Vec<MoreRow> {
    let mut rows: Vec<MoreRow> = MORE_COMMANDS
        .iter()
        .copied()
        .filter(|c| !embedded || !matches!(*c, "New" | "Open" | "Save" | "Export PDF"))
        .map(|c| MoreRow::Command(c))
        .collect();
    rows.push(MoreRow::Header);
    rows.extend((0..FUNCTIONS.len()).map(MoreRow::Function));
    rows
}

impl MpSheets {
    pub fn workbook(&self) -> &Workbook {
        &self.wb
    }
    pub fn workbook_mut(&mut self) -> &mut Workbook {
        &mut self.wb
    }

    pub fn set_embedded_mode(&mut self, cx: &mut Cx, embedded: bool) {
        self.embedded = embedded;
        let phone = self.chrome_mode.is_some_and(|(m, _)| m.phone());
        for id in [ids!(new_btn), ids!(export_pdf_btn)] {
            self.view.widget(cx, id).set_visible(cx, !embedded && !phone);
        }
        self.view
            .widget(cx, ids!(disk_controls))
            .set_visible(cx, !embedded && self.can_save());
        self.view
            .widget(cx, ids!(demo_pick))
            .set_visible(cx, !embedded && !docs::docs().demos().is_empty());
        if embedded && self.wb.sheet().hidden {
            self.wb.active = self.wb.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
            self.reset_loaded_sheet_view(cx);
        }
        self.after_model_change(cx);
    }

    pub fn set_read_only(&mut self, cx: &mut Cx, read_only: bool) {
        self.commit_live_editor(cx);
        self.read_only = read_only;
        self.document.prompt = None;
        self.fill = None;
        for id in [ids!(formula_input), ids!(rename_input)] {
            self.view.text_input(cx, id).set_is_read_only(cx, read_only);
        }
        for id in [
            ids!(undo_btn),
            ids!(redo_btn),
            ids!(add_tab),
            ids!(del_tab),
            ids!(bold_btn),
            ids!(italic_btn),
            ids!(align_l),
            ids!(align_c),
            ids!(align_r),
            ids!(fmt_gen),
            ids!(fmt_dec),
            ids!(fmt_thou),
            ids!(fmt_pct),
            ids!(fmt_usd), ids!(fmt_eur), ids!(fmt_gbp), ids!(fmt_date), ids!(paste_values),
            ids!(fx_menu),
        ] {
            self.view.widget(cx, id).set_disabled(cx, read_only);
        }
        let mut grid = self.view.widget(cx, ids!(grid));
        let resizable = !read_only;
        script_apply_eval!(cx, grid, { allow_col_resize: #(resizable) allow_row_resize: #(resizable) });
        self.after_model_change(cx);
    }

    pub fn set_workbook(&mut self, cx: &mut Cx, mut wb: Workbook) {
        if wb.sheets.is_empty() {
            wb = Workbook::default();
        }
        if wb.sheets.get(wb.active).is_none_or(|s| s.hidden) {
            wb.active = wb.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
        }
        self.document.replace();
        self.editing = None;
        self.seed_editor = false;
        self.selections.clear();
        self.tabs.clear();
        self.current_tab = 0;
        self.view.portal_list(cx, ids!(tab_strip)).set_first_id(0);
        self.wb = wb;
        self.meta = Default::default();
        self.fill = None;
        self.status.clear();
        self.reset_loaded_sheet_view(cx);
        self.after_model_change(cx);
    }

    pub fn notify_workbook_changed(&mut self, cx: &mut Cx) {
        self.widths_applied = false;
        self.document.modified();
        self.sync_chrome(cx);
        self.view.redraw(cx);
    }

    fn grid_rows(&self) -> usize {
        self.wb.sheet().used_range().map_or(ROWS, |(_, (r, _))| {
            r.saturating_add(100).max(ROWS)
        }).max(self.extent.0)
    }

    fn grid_cols(&self) -> usize {
        self.wb.sheet().used_range().map_or(COLS, |(_, (_, c))| {
            c.saturating_add(10).max(COLS)
        }).max(self.extent.1)
    }

    fn include_cell(&mut self, cx: &mut Cx, pos: Pos) {
        self.extent.0 = self.extent.0.max(pos.0.saturating_add(1));
        self.extent.1 = self.extent.1.max(pos.1.saturating_add(1));
        self.grid(cx).set_grid_size(self.grid_rows(), self.grid_cols());
    }

    fn visible_sheet_indices(&self) -> Vec<usize> {
        self.wb
            .sheets
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.hidden)
            .map(|(i, _)| i)
            .collect()
    }

    pub fn select_sheet_by_name(&mut self, cx: &mut Cx, name: &str) -> bool {
        let Some(index) = self.wb.sheet_index(name) else {
            return false;
        };
        if self.wb.sheets[index].hidden {
            return false;
        }
        self.select_sheet(cx, index);
        true
    }

    fn remember_selection(&mut self, cx: &Cx) {
        if let Some(sel) = self.grid(cx).selection() {
            self.selections.insert(self.wb.sheet().id, sel);
        }
    }

    fn restore_selection(&mut self, cx: &mut Cx) {
        let sel = self.selections.get(&self.wb.sheet().id).copied()
            .unwrap_or_else(|| GridSelection::single(0, 0));
        self.extent = (0, 0);
        self.include_cell(cx, (sel.anchor.0.max(sel.head.0), sel.anchor.1.max(sel.head.1)));
        let grid = self.grid(cx);
        grid.rows_moved(cx);
        grid.set_selection(cx, Some(sel));
        grid.scroll_cell_into_view(cx, sel.head.0, sel.head.1);
        self.widths_applied = false;
    }

    fn select_sheet(&mut self, cx: &mut Cx, index: usize) {
        self.commit_live_editor(cx);
        if index != self.wb.active {
            self.remember_selection(cx);
            self.wb.active = index;
            self.restore_selection(cx);
        }
        self.status = format!("Sheet {}", self.wb.sheet().name);
        self.after_model_change(cx);
    }

    fn modified(&mut self, cx: &mut Cx) {
        self.document.modified();
        cx.widget_action(self.widget_uid(), MpSheetsAction::WorkbookModified);
    }

    fn grid(&self, cx: &Cx) -> DataGridRef {
        self.view.data_grid(cx, ids!(grid))
    }

    fn grid_area(&self, cx: &mut Cx) -> Area {
        self.view.widget(cx, ids!(grid)).area()
    }

    fn active(&self, cx: &Cx) -> Pos {
        self.grid(cx).active_cell().unwrap_or((0, 0))
    }

    // -- editing -----------------------------------------------------------

    fn set_draft(&mut self, pos: Pos, text: String, editor: Editor) {
        self.editing = Some(Draft { sheet_id: self.wb.sheet().id, pos, text, editor });
    }

    fn start_edit(&mut self, cx: &mut Cx, pos: Pos, replace: Option<String>) {
        if self.read_only {
            return;
        }
        self.commit_live_editor(cx);
        let text = replace.unwrap_or_else(|| self.wb.sheet().input(pos).to_owned());
        self.set_draft(pos, text, Editor::Grid);
        self.seed_editor = true;
        let grid = self.grid(cx);
        grid.set_selection(cx, Some(GridSelection::single(pos.0, pos.1)));
        grid.scroll_cell_into_view(cx, pos.0, pos.1);
        grid.redraw(cx);
    }

    fn commit_live_editor(&mut self, cx: &mut Cx) {
        let Some(draft) = self.editing.take() else { return };
        self.seed_editor = false;
        let Some(i) = self.wb.sheets.iter().position(|s| s.id == draft.sheet_id) else { return };
        if !self.read_only && self.wb.sheets[i].input(draft.pos) != draft.text {
            self.wb.transact_multi(&[(i, vec![draft.pos])], |sheets| {
                sheets[i].write(draft.pos, &draft.text);
            });
            self.modified(cx);
        }
        self.sync_chrome(cx);
        self.grid(cx).redraw(cx);
    }

    fn commit_edit(&mut self, cx: &mut Cx, pos: Pos, text: &str, step: (isize, isize)) {
        if self.read_only {
            return;
        }
        if let Some(draft) = self.editing.as_mut() {
            draft.text = text.to_owned();
        } else {
            self.set_draft(pos, text.to_owned(), Editor::Formula);
        }
        self.commit_live_editor(cx);
        if step != (0, 0) {
            let row = pos.0.saturating_add_signed(step.0);
            let col = pos.1.saturating_add_signed(step.1);
            self.include_cell(cx, (row, col));
            let grid = self.grid(cx);
            grid.set_selection(cx, Some(GridSelection::single(row, col)));
            grid.scroll_cell_into_view(cx, row, col);
        }
        self.status = format!("{} = {}", sheet::pos_name(pos), self.wb.sheet().display(pos));
        self.sync_selection(cx);
    }

    fn cancel_edit(&mut self, cx: &mut Cx) {
        self.editing = None;
        self.seed_editor = false;
        self.sync_selection(cx);
        self.grid(cx).redraw(cx);
    }

    /// What the assistant is told about the sheet on screen (`sheets.summary`):
    /// its name, its used range, the header row and the selection.
    pub fn ai_summary(&self, cx: &Cx) -> String {
        let sheet = self.wb.sheet();
        let mut out = format!(
            "Sheet \"{}\" ({} of {})",
            sheet.name,
            self.wb.active + 1,
            self.wb.sheets.len()
        );
        match sheet.used_range() {
            Some(((r0, c0), (r1, c1))) => {
                out.push_str(&format!(
                    ", used {}:{} ({} rows × {} columns).",
                    sheet::pos_name((r0, c0)),
                    sheet::pos_name((r1, c1)),
                    r1 - r0 + 1,
                    c1 - c0 + 1
                ));
                let header: Vec<String> = (c0..=c1).take(26).map(|c| sheet.display((r0, c))).collect();
                out.push_str(&format!(" Header row: {}.", header.join(" | ")));
            }
            None => out.push_str(", empty."),
        }
        let ((sr0, sc0), (sr1, sc1)) = self.selection_rect(cx);
        out.push_str(&format!(
            " Selection: {}:{}.",
            sheet::pos_name((sr0, sc0)),
            sheet::pos_name((sr1, sc1))
        ));
        out
    }

    /// Run one assistant tool against this live workbook. Writes use the
    /// workbook's normal transaction funnel, then the same post-model refresh
    /// as paste, undo and direct edits so chrome, copy state and the grid all
    /// observe the recalculated values.
    pub fn ai_answer(
        &mut self,
        cx: &mut Cx,
        call: &makepad_ai_services::wire::ServiceCall,
    ) -> makepad_ai_services::wire::ToolResult {
        let writes = matches!(call.tool.as_str(), "write_cell" | "set_range");
        if writes {
            self.commit_live_editor(cx);
        }
        let summary = self.ai_summary(cx);
        if writes && self.read_only {
            return makepad_ai_services::wire::ToolResult::failed(
                &call.call_id,
                "Workbook is read-only",
            );
        }
        let result = crate::ai::answer(call, || summary, &mut self.wb);
        if writes && result.outcome.is_ok() {
            self.modified(cx);
            self.status = result.note.clone();
            self.after_model_change(cx);
        }
        result
    }

    fn selection_rect(&self, cx: &Cx) -> (Pos, Pos) {
        let sel = self.grid(cx).selection().unwrap_or_else(|| GridSelection::single(0, 0));
        let (r0, r1) = sel.row_range();
        let (c0, c1) = sel.col_range();
        let used = self.wb.sheet().used_range().unwrap_or_default();
        match sel.kind {
            GridSelectKind::Cells => ((r0, c0), (r1, c1)),
            GridSelectKind::All => used,
            GridSelectKind::Rows => ((r0, used.0.1), (r1, used.1.1)),
            GridSelectKind::Cols => ((used.0.0, c0), (used.1.0, c1)),
        }
    }

    // -- chrome ------------------------------------------------------------

    fn apply_chrome_mode(&mut self, cx: &mut Cx, mode: ChromeMode, width: f64) {
        let phone = mode.phone();
        let portrait = mode == ChromeMode::PhonePortrait;
        let (target_h, font, side) = if phone { (48.0, 10.5, 16.0) } else { (24.0, 8.5, 6.0) };
        let mut toolbar = self.view.widget(cx, ids!(toolbar));
        if phone {
            script_apply_eval!(cx, toolbar, {height: 56 padding.left: #(side) padding.right: #(side) padding.top: 4 padding.bottom: 4 spacing: 4});
        } else {
            script_apply_eval!(cx, toolbar, {height: mod.prelude.widgets_internal.Fit padding.left: 6 padding.right: 6 padding.top: 4 padding.bottom: 4 spacing: 3});
        }
        for id in [
            ids!(new_btn), ids!(open_btn), ids!(save_btn), ids!(undo_btn), ids!(redo_btn),
            ids!(bold_btn), ids!(italic_btn), ids!(align_l), ids!(align_c), ids!(align_r),
            ids!(fmt_gen), ids!(fmt_dec), ids!(fmt_thou), ids!(fmt_pct), ids!(more_btn),
            ids!(fmt_usd), ids!(fmt_eur), ids!(fmt_gbp), ids!(fmt_date), ids!(paste_values),
            ids!(export_pdf_btn),
        ] {
            let mut w = self.view.widget(cx, id);
            let pad = if phone { 12.0 } else { 7.0 };
            script_apply_eval!(cx, w, {height: #(target_h) padding.left: #(pad) padding.right: #(pad) padding.top: 3 padding.bottom: 3});
            let size = if id == ids!(bold_btn) || id == ids!(italic_btn) { font + 1.0 } else { font };
            script_apply_eval!(cx, w, {draw_text +: {text_style +: {font_size: #(size)}}});
        }
        // Portrait keeps the document name, Undo and More; landscape keeps
        // the wide command row; New/Open/Save move to More on every phone.
        for id in [ids!(new_btn), ids!(open_btn), ids!(save_btn), ids!(export_pdf_btn)] {
            self.view
                .widget(cx, id)
                .set_visible(cx, !phone && !self.embedded);
        }
        for id in [
            ids!(redo_btn), ids!(bold_btn), ids!(italic_btn), ids!(align_l), ids!(align_c),
            ids!(align_r), ids!(fmt_gen), ids!(fmt_dec), ids!(fmt_thou), ids!(fmt_pct), ids!(fx_wrap),
            ids!(sep1), ids!(sep2), ids!(sep3), ids!(sep4), ids!(sep5),
        ] {
            self.view.widget(cx, id).set_visible(cx, !portrait);
        }
        // The number formats live in More on every phone, which leaves the
        // landscape row room for fx and More itself.
        for id in [ids!(fmt_gen), ids!(fmt_dec), ids!(fmt_thou), ids!(fmt_pct), ids!(fmt_usd), ids!(fmt_eur), ids!(fmt_gbp), ids!(fmt_date), ids!(paste_values), ids!(sep4)] {
            self.view.widget(cx, id).set_visible(cx, !phone);
        }
        self.view.widget(cx, ids!(more_btn)).set_visible(cx, phone);
        if !phone && self.more_open {
            self.set_more_open(cx, false);
        }
        // Single-letter commands still get a 48 pt square target.
        for id in [ids!(bold_btn), ids!(italic_btn), ids!(align_l), ids!(align_c), ids!(align_r)] {
            let mut w = self.view.widget(cx, id);
            if phone {
                script_apply_eval!(cx, w, {width: 48 padding.left: 0 padding.right: 0});
            } else {
                script_apply_eval!(cx, w, {width: mod.prelude.widgets_internal.Fit});
            }
        }
        let mut fx_menu = self.view.widget(cx, ids!(fx_menu));
        script_apply_eval!(cx, fx_menu, {height: #(target_h) draw_text +: {text_style +: {font_size: #(font)}}});
        // The name field takes what portrait leaves: 16 + name + 4 + Undo
        // (≈64) + 4 + More (80) + 16.
        let path_w = if portrait { (width - 16.0 - 4.0 - 64.0 - 4.0 - 80.0 - 16.0).max(96.0) } else { 190.0 };
        let mut path = self.view.widget(cx, ids!(path_input));
        script_apply_eval!(cx, path, {width: #(path_w) height: #(if phone { 48.0 } else { 22.0 })});

        // Formula row: 56 pt; name box 64×48, fx 24, 8 pt gaps.
        let mut bar = self.view.widget(cx, ids!(formula_bar));
        if phone {
            script_apply_eval!(cx, bar, {height: 56 padding.left: 16 padding.right: 16 padding.top: 4 padding.bottom: 4 spacing: 8});
        } else {
            script_apply_eval!(cx, bar, {height: mod.prelude.widgets_internal.Fit padding.left: 6 padding.right: 6 padding.top: 3 padding.bottom: 3 spacing: 6});
        }
        let mut name = self.view.widget(cx, ids!(name_box));
        script_apply_eval!(cx, name, {width: #(if phone { 64.0 } else { 76.0 }) height: #(if phone { 48.0 } else { 22.0 })});
        let mut fx = self.view.widget(cx, ids!(fx_label));
        script_apply_eval!(cx, fx, {width: #(if phone { 24.0 } else { 16.0 })});
        // A placeholder that doesn't fit its field ends in "…", so the
        // phone gets a shorter one that fits.
        if let Some(mut field) = self.view.text_input(cx, ids!(formula_input)).borrow_mut() {
            let hint = if portrait { "Value or =formula" } else { "Enter a value, or = to start a formula" };
            field.set_empty_text(cx, hint.to_string());
        }
        let mut formula = self.view.widget(cx, ids!(formula_input));
        script_apply_eval!(cx, formula, {height: #(if phone { 48.0 } else { 22.0 })});
        let field_font = if phone { 10.5 } else { 9.0 };
        for id in [ids!(name_box), ids!(formula_input), ids!(path_input), ids!(rename_input)] {
            let mut w = self.view.widget(cx, id);
            script_apply_eval!(cx, w, {draw_text +: {text_style +: {font_size: #(field_font)}}});
        }

        // Sheet tabs: a reserved 56 pt bar of 48 pt tabs; Rename/Delete move
        // into More on the phone.
        let mut tabbar = self.view.widget(cx, ids!(tabbar));
        let (tabbar_h, tabbar_v, tabbar_gap) = if phone { (56.0, 4.0, 8.0) } else { (26.0, 3.0, 3.0) };
        script_apply_eval!(cx, tabbar, {
            height: #(tabbar_h)
            padding.left: #(side) padding.right: #(side) padding.top: #(tabbar_v) padding.bottom: #(tabbar_v)
            spacing: #(tabbar_gap)
        });
        let tab_h = if phone { 48.0 } else { 20.0 };
        for id in [ids!(prev_tabs), ids!(next_tabs)] {
            let mut arrow = self.view.widget(cx, id);
            script_apply_eval!(cx, arrow, {height: #(tab_h) width: #(if phone { 48.0 } else { 26.0 })});
        }
        let mut add = self.view.widget(cx, ids!(add_tab));
        script_apply_eval!(cx, add, {draw_text +: {text_style +: {font_size: #(font + 2.0)}}});
        if phone {
            script_apply_eval!(cx, add, {height: #(tab_h) width: 48});
        } else {
            script_apply_eval!(cx, add, {height: #(tab_h) width: mod.prelude.widgets_internal.Fit});
        }
        let mut rename = self.view.widget(cx, ids!(rename_input));
        script_apply_eval!(cx, rename, {height: #(if phone { 48.0 } else { 20.0 }) width: #(if phone { 160.0 } else { 118.0 })});
        self.view.widget(cx, ids!(tab_sep)).set_visible(cx, !phone);
        self.view.widget(cx, ids!(del_tab)).set_visible(cx, !phone);
        self.view.widget(cx, ids!(rename_wrap)).set_visible(cx, !phone || self.renaming);

        // Status: a reserved 24 pt row.
        let mut status = self.view.widget(cx, ids!(statusbar));
        let (status_h, status_side) = if phone { (24.0, 16.0) } else { (22.0, 8.0) };
        script_apply_eval!(cx, status, {
            height: #(status_h) padding.left: #(status_side) padding.right: #(status_side)
        });
        for id in [ids!(status_msg), ids!(status_stats)] {
            if let Some(mut l) = self.view.label(cx, id).borrow_mut() {
                l.draw_text.text_style.font_size = if phone { 9.0 } else { 8.5 };
            }
        }
    }

    fn set_more_open(&mut self, cx: &mut Cx, open: bool) {
        self.more_open = open;
        self.view.widget(cx, ids!(more_panel)).set_visible(cx, open);
        // The sheet gets the tab and status rows too: in the 332 pt
        // landscape that is five rows of commands instead of three.
        for id in [ids!(grid_wrap), ids!(tabbar), ids!(statusbar)] {
            self.view.widget(cx, id).set_visible(cx, !open);
        }
        self.view.button(cx, ids!(more_btn)).set_text(cx, if open { "Done" } else { "More" });
        self.view.redraw(cx);
    }

    /// Drop the chosen function into the formula bar (the fx menu's action).
    fn insert_function(&mut self, cx: &mut Cx, index: usize) {
        if self.read_only {
            return;
        }
        let Some((name, help)) = FUNCTIONS.get(index) else {
            return;
        };
        let pos = self.active(cx);
        let existing = self.wb.sheet().input(pos).to_string();
        let text = if existing.starts_with('=') {
            format!("{existing}{name}(")
        } else {
            format!("={name}(")
        };
        self.status = help.to_string();
        // sync_chrome rewrites the formula bar from the active cell, so seed
        // the field after it, not before.
        self.sync_chrome(cx);
        let fi = self.view.text_input(cx, ids!(formula_input));
        self.set_draft(pos, text.clone(), Editor::Formula);
        fi.set_text(cx, &text);
        fi.take_key_focus(cx);
    }

    fn delete_sheet(&mut self, cx: &mut Cx) {
        if !self.read_only && self.visible_sheet_indices().len() > 1 {
            self.confirm_delete(cx);
        }
    }

    fn delete_confirmed(&mut self, cx: &mut Cx) {
        if self.read_only || self.visible_sheet_indices().len() <= 1 {
            return;
        }
        self.remember_selection(cx);
        self.wb.remove_sheet(self.wb.active);
        if self.embedded && self.wb.sheet().hidden {
            self.wb.active = self.wb.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
        }
        self.modified(cx);
        self.restore_selection(cx);
        self.status = "Sheet removed".into();
        self.after_model_change(cx);
    }

    fn run_more(&mut self, cx: &mut Cx, command: &str) {
        match Some(command) {
            Some("New") => self.new_sheet_doc(cx),
            Some("Open") => self.open_csv(cx),
            Some("Save") => self.save_csv(cx),
            Some("Export PDF") => self.choose_pdf(cx),
            Some("Redo") => self.redo(cx),
            Some("Bold") => {
                let on = !self.wb.sheet().format(self.active(cx)).bold;
                self.apply_format(cx, move |f| f.bold = on);
            }
            Some("Italic") => {
                let on = !self.wb.sheet().format(self.active(cx)).italic;
                self.apply_format(cx, move |f| f.italic = on);
            }
            Some("Align left") => self.apply_format(cx, |f| f.align = HAlign::Left),
            Some("Align center") => self.apply_format(cx, |f| f.align = HAlign::Center),
            Some("Align right") => self.apply_format(cx, |f| f.align = HAlign::Right),
            Some("General") => self.apply_format(cx, |f| f.num = NumFormat::General),
            Some("Two decimals") => self.apply_format(cx, |f| f.num = NumFormat::Fixed2),
            Some("Thousands") => self.apply_format(cx, |f| f.num = NumFormat::Thousands),
            Some("Percent") => self.apply_format(cx, |f| f.num = NumFormat::Percent),
            Some("USD") => self.apply_format(cx, |f| f.num = NumFormat::CurrencyUsd),
            Some("EUR") => self.apply_format(cx, |f| f.num = NumFormat::CurrencyEur),
            Some("GBP") => self.apply_format(cx, |f| f.num = NumFormat::CurrencyGbp),
            Some("ISO Date") => self.apply_format(cx, |f| f.num = NumFormat::IsoDate),
            Some("Paste Values") => self.paste_values(cx),
            Some("Rename sheet") if !self.read_only => {
                self.renaming = true;
                let field = self.view.text_input(cx, ids!(rename_input));
                field.set_text(cx, &self.wb.sheet().name.clone());
                self.view.widget(cx, ids!(rename_wrap)).set_visible(cx, true);
                field.take_key_focus(cx);
                self.view.redraw(cx);
            }
            Some("Delete sheet") => self.delete_sheet(cx),
            _ => {}
        }
    }

    /// The status row only: a layout change (rotation, a resized window)
    /// refreshes this and never the name box or formula field, which may
    /// hold an unfinished edit.
    fn sync_status(&mut self, cx: &mut Cx) {
        let pos = self.active(cx);
        // Scan the selected data once on release, never on a drag frame.
        let area = self.grid_area(cx);
        self.defer_stats = cx.fingers.is_area_captured(area);
        if self.defer_stats {
            self.view.label(cx, ids!(status_stats)).set_text(cx, "");
            self.view.label(cx, ids!(status_msg)).set_text(cx, &sheet::pos_name(pos));
            return;
        }
        let (a, b) = self.selection_rect(cx);
        let count = (b.0 - a.0 + 1).saturating_mul(b.1 - a.1 + 1);
        let stats = self.wb.sheet().range_stats((a, b));
        let mut line = String::new();
        if stats.numeric > 0 {
            line.push_str(&format!(
                "Sum {}   Avg {}   ",
                crate::formula::format_general(stats.sum),
                crate::formula::format_general(stats.average().unwrap_or(0.0))
            ));
        }
        line.push_str(&format!("Count {}", stats.count));
        self.view
            .label(cx, ids!(status_stats))
            .set_text(cx, &line);

        let phone = self.chrome_mode.is_some_and(|(m, _)| m.phone());
        let msg = if self.status.is_empty() && self.read_only {
            format!("{} · Read-only", self.wb.sheet().name)
        } else if self.status.is_empty() && phone {
            // No keyboard on the phone: say where the selection is instead.
            format!(
                "{} · {} · {} cell{}",
                self.wb.sheet().name,
                sheet::pos_name(pos),
                count,
                if count == 1 { "" } else { "s" }
            )
        } else if self.status.is_empty() {
            format!(
                "{} | {} cell{} selected | Cmd/Ctrl+C copy | Cmd/Ctrl+V paste | Cmd/Ctrl+Z undo | drag the corner handle to fill",
                self.wb.sheet().name,
                count,
                if count == 1 { "" } else { "s" }
            )
        } else {
            self.status.clone()
        };
        self.view.label(cx, ids!(status_msg)).set_text(cx, &msg);
        self.sync_doc_prompt(cx);
    }

    fn sync_selection(&mut self, cx: &mut Cx) {
        let pos = self.active(cx);
        self.view
            .text_input(cx, ids!(name_box))
            .set_text(cx, &sheet::pos_name(pos));
        if self.editing.is_none() {
            self.view.text_input(cx, ids!(formula_input)).set_text(cx, self.wb.sheet().input(pos));
        }
        self.sync_status(cx);
    }

    fn sync_chrome(&mut self, cx: &mut Cx) {
        self.sync_selection(cx);
        // Undo/Redo read as available only when they are.
        let c = theme::colors(cx);
        for (id, live) in [
            (ids!(undo_btn), self.wb.can_undo()),
            (ids!(redo_btn), self.wb.can_redo()),
        ] {
            let col = if live { c.fg } else { c.fg_dark };
            let mut w = self.view.widget(cx, id);
            script_apply_eval!(cx, w, {
                draw_text +: {color: #(col)}
            });
        }

        self.sync_tabs(cx);
    }

    fn sync_tabs(&mut self, cx: &mut Cx) {
        self.tabs = self.visible_sheet_indices();
        let ordinal = self.tabs.iter().position(|&i| i == self.wb.active).unwrap_or(0);
        if self.current_tab != ordinal {
            self.current_tab = ordinal;
            self.view.portal_list(cx, ids!(tab_strip)).keep_index_visible(cx, ordinal);
        }
        let multiple = self.tabs.len() > 1;
        self.view.widget(cx, ids!(prev_tabs)).set_visible(cx, multiple);
        self.view.widget(cx, ids!(next_tabs)).set_visible(cx, multiple);
        self.view.button(cx, ids!(prev_tabs)).set_enabled(cx, ordinal > 0);
        self.view.button(cx, ids!(next_tabs)).set_enabled(cx, ordinal + 1 < self.tabs.len());
        self.view.widget(cx, ids!(del_tab)).set_disabled(cx, self.read_only || !multiple);
    }

    // -- commands ----------------------------------------------------------

    fn apply_format(&mut self, cx: &mut Cx, f: impl Fn(&mut sheet::CellFormat) + Copy) {
        if self.read_only {
            return;
        }
        self.commit_live_editor(cx);
        self.wb.format_range(self.selection_rect(cx), f);
        self.modified(cx);
        self.sync_chrome(cx);
        self.grid(cx).redraw(cx);
    }

    fn undo(&mut self, cx: &mut Cx) {
        if self.read_only {
            return;
        }
        self.commit_live_editor(cx);
        self.remember_selection(cx);
        let active = self.wb.sheet().id;
        self.status = if self.wb.undo() {
            self.modified(cx);
            "Undo".into()
        } else {
            "Nothing to undo".into()
        };
        self.widths_applied = false;
        if self.wb.sheet().id != active {
            self.restore_selection(cx);
        }
        self.after_model_change(cx);
    }

    fn redo(&mut self, cx: &mut Cx) {
        if self.read_only {
            return;
        }
        self.commit_live_editor(cx);
        self.remember_selection(cx);
        let active = self.wb.sheet().id;
        self.status = if self.wb.redo() {
            self.modified(cx);
            "Redo".into()
        } else {
            "Nothing to redo".into()
        };
        self.widths_applied = false;
        if self.wb.sheet().id != active {
            self.restore_selection(cx);
        }
        self.after_model_change(cx);
    }

    fn after_model_change(&mut self, cx: &mut Cx) {
        self.sync_chrome(cx);
        self.grid(cx).redraw(cx);
        self.view.redraw(cx);
    }

    fn reset_loaded_sheet_view(&mut self, cx: &mut Cx) {
        self.widths_applied = false;
        self.extent = (0, 0);
        let grid = self.grid(cx);
        grid.set_selection(cx, Some(GridSelection::single(0, 0)));
        grid.scroll_cell_into_view(cx, 0, 0);
        grid.rows_moved(cx);
    }

    fn paste_clipboard(&mut self, cx: &mut Cx, text: &str) {
        if self.read_only {
            return;
        }
        let origin = self.selection_rect(cx).0;
        if let Some(copy) = self.clipboard.as_ref().filter(|copy| copy.text == text) {
            self.wb.paste_copy(origin, copy, false);
            self.finish_paste(cx, origin, copy.rows, copy.cols);
            return;
        }
        let rows = sheet::parse_tsv(text);
        if let Some(width) = rows.iter().map(Vec::len).max() {
            self.clipboard = None;
            self.wb.paste_block(origin, &rows);
            self.finish_paste(cx, origin, rows.len(), width);
        }
    }

    fn paste_values(&mut self, cx: &mut Cx) {
        if self.read_only {
            return;
        }
        self.commit_live_editor(cx);
        let origin = self.selection_rect(cx).0;
        let Some(copy) = &self.clipboard else {
            self.status = "Copy cells in Sheets first".into();
            self.sync_status(cx);
            return;
        };
        self.wb.paste_copy(origin, copy, true);
        self.finish_paste(cx, origin, copy.rows, copy.cols);
    }

    fn finish_paste(&mut self, cx: &mut Cx, anchor: Pos, rows: usize, cols: usize) {
        self.modified(cx);
        let head = (anchor.0 + rows - 1, anchor.1 + cols - 1);
        self.include_cell(cx, head);
        self.grid(cx).set_selection(cx, Some(GridSelection { kind: GridSelectKind::Cells, anchor, head }));
        self.status = format!("Pasted {rows} × {cols}");
        self.after_model_change(cx);
    }

    fn copy_selection(&mut self, cx: &mut Cx, request: Option<&TextClipboardEvent>) {
        let range = self.selection_rect(cx);
        let copy = sheet::CellCopy::new(self.wb.sheet(), range);
        if let Some(request) = request {
            *request.response.borrow_mut() = Some(copy.text.clone());
        } else {
            docs::copy_text(cx, &copy.text);
        }
        self.clipboard = Some(copy);
        self.status = format!("Copied {}:{}", sheet::pos_name(range.0), sheet::pos_name(range.1));
        self.sync_status(cx);
    }

    pub fn set_storage(&mut self, storage: StorageHandle) {
        self.storage = Some(storage);
        self.chrome_synced = false;
    }

    pub(crate) fn unavailable_handle(&mut self, cx: &mut Cx) {
        self.status = "This host cannot read file handles. Open a named document in storage.".into();
        self.sync_status(cx);
    }

    fn can_save(&self) -> bool {
        self.storage.is_some() || docs::docs().can_save()
    }

    fn sync_doc_prompt(&mut self, cx: &mut Cx) {
        let prompt = self.document.prompt.as_ref();
        self.view.widget(cx, ids!(decision)).set_visible(cx, prompt.is_some());
        if let Some(prompt) = prompt {
            self.view.label(cx, ids!(decision_message)).set_text(cx, &prompt.message);
            self.view.button(cx, ids!(decision_confirm)).set_text(cx, prompt.confirm);
            self.view.widget(cx, ids!(decision_copy))
                .set_visible(cx, matches!(prompt.action, DocumentAction::Write(_)));
        }
    }

    fn prompt(&mut self, cx: &mut Cx, action: DocumentAction, message: String, confirm: &'static str) {
        self.document.prompt = Some(Prompt { action, message, confirm });
        self.sync_doc_prompt(cx);
        self.view.redraw(cx);
    }

    fn handle_decision(&mut self, cx: &mut Cx, actions: &Actions) {
        let cancel = self.view.button(cx, ids!(decision_cancel)).clicked(actions);
        let copy = self.view.button(cx, ids!(decision_copy)).clicked(actions);
        let confirm = self.view.button(cx, ids!(decision_confirm)).clicked(actions);
        if !(cancel || copy || confirm) {
            return;
        }
        // A new draft disarms the old decision, even if it had not lost focus yet.
        self.commit_live_editor(cx);
        let Some(prompt) = self.document.prompt.take() else { return };
        self.sync_doc_prompt(cx);
        self.view.redraw(cx);
        if copy {
            if let DocumentAction::Write(save) = prompt.action {
                let name = std::path::Path::new(&save.target.path).with_extension("");
                let field = self.view.text_input(cx, ids!(path_input));
                field.set_text(cx, &format!("{} copy.xlsx", name.display()));
                field.take_key_focus(cx);
                self.status = "Choose a name for the copy, then Save".into();
                self.sync_status(cx);
            }
        } else if confirm {
            self.perform_document_action(cx, prompt.action);
        }
    }

    fn busy(&mut self, cx: &mut Cx) -> bool {
        if self.document.busy() {
            self.status = "A document operation is still in progress".into();
            self.sync_status(cx);
            return true;
        }
        false
    }

    fn may_replace(&mut self, cx: &mut Cx, action: DocumentAction) -> bool {
        self.commit_live_editor(cx);
        if self.busy(cx) {
            return false;
        }
        if !self.document.dirty() {
            return true;
        }
        let next = match &action {
            DocumentAction::New => "creating a new workbook".into(),
            DocumentAction::Open(path) => format!("opening {path}"),
            DocumentAction::Demo(demo) => format!("opening {}", demo.title),
            _ => "closing".into(),
        };
        let current = self.document.path.as_deref().unwrap_or("this workbook");
        self.prompt(cx, action, format!("Save changes to {current} before {next}, or discard them?"), "Discard changes");
        false
    }

    pub fn request_close(&mut self, cx: &mut Cx) -> bool {
        self.may_replace(cx, DocumentAction::Close)
    }

    fn confirm_delete(&mut self, cx: &mut Cx) {
        self.commit_live_editor(cx);
        let sheet = self.wb.sheet();
        self.prompt(cx, DocumentAction::Delete(sheet.id), format!("Delete the sheet “{}”?", sheet.name), "Delete sheet");
    }

    fn perform_document_action(&mut self, cx: &mut Cx, action: DocumentAction) {
        self.document.prompt = None;
        match action {
            DocumentAction::New => {
                self.set_workbook(cx, Workbook::default());
                self.view.text_input(cx, ids!(path_input)).set_text(cx, "");
                self.status = "New workbook".into();
            }
            DocumentAction::Close => {
                self.document.saved = self.document.version.revision;
                cx.quit();
            }
            DocumentAction::Delete(id) => {
                if self.wb.sheet().id == id && !self.read_only {
                    self.delete_confirmed(cx);
                }
            }
            DocumentAction::Demo(demo) => match docs::docs().load(demo.id) {
                Ok(sheet) => {
                    self.install_document(cx, docs::Document::Sheet(sheet), "");
                    self.status = format!("Loaded {}", demo.title);
                }
                Err(e) => self.status = format!("Demo unavailable: {e}"),
            },
            DocumentAction::Open(path) => {
                self.status = format!("Opening {path}…");
                let target = docs::Target { version: self.document.version, path };
                if let Some(storage) = &self.storage {
                    let id = storage.get(cx, &target.path);
                    self.document.storage = Some((id, StorageOperation::Read(target)));
                } else {
                    self.submit(cx, docs::Job::Open(target));
                }
            }
            DocumentAction::Write(save) => {
                self.status = format!("Saving {}…", save.target.path);
                let job = if self.storage.is_some() {
                    docs::Job::Encode(save)
                } else {
                    docs::Job::Write(save)
                };
                self.submit(cx, job);
            }
        }
        self.sync_status(cx);
    }

    fn submit(&mut self, cx: &mut Cx, job: docs::Job) {
        // Browser builds without worker support still have asynchronous storage.
        if cfg!(all(target_arch = "wasm32", not(target_feature = "atomics"))) {
            self.finish(cx, job.run());
            return;
        }
        match cx.task_pool().submit_named(Class::Interactive, "sheets-file", move || job.run()) {
            Ok(task) => self.document.task = Some(task),
            Err(e) => self.status = format!("Document worker unavailable: {e}"),
        }
    }

    fn on_storage(&mut self, cx: &mut Cx, responses: &[StorageResponse]) {
        for response in responses {
            if !self.document.storage.as_ref().is_some_and(|(id, _)| response.request_id == *id) {
                continue;
            }
            let (_, operation) = self.document.storage.take().unwrap();
            let reply = match (operation, &response.result) {
                (StorageOperation::Read(target), Ok(StorageResult::Value(Some(bytes)))) => {
                    self.submit(cx, docs::Job::Decode(target, bytes.clone()));
                    self.sync_status(cx);
                    continue;
                }
                (StorageOperation::Read(target), Ok(StorageResult::Value(None))) =>
                    Err(format!("Nothing is saved as {} yet", target.path)),
                (StorageOperation::Check(save), Ok(StorageResult::Stat(stat))) =>
                    Ok(docs::Reply::Checked(save, stat.is_some())),
                (StorageOperation::Write(target, outcome), Ok(StorageResult::Unit)) =>
                    Ok(docs::Reply::Saved(target, outcome)),
                (StorageOperation::ExportPdf(key), Ok(StorageResult::Unit)) =>
                    Ok(docs::Reply::PdfExported(key)),
                (_, Err(e)) => Err(e.to_string()),
                _ => Err("Unexpected storage response".into()),
            };
            self.finish(cx, reply);
        }
    }

    fn finish(&mut self, cx: &mut Cx, reply: Result<docs::Reply, String>) {
        use docs::Reply;
        match reply {
            Ok(Reply::Opened(target, doc)) => {
                self.commit_live_editor(cx);
                if target.version == self.document.version && !self.read_only {
                    self.install_document(cx, doc, &target.path);
                } else {
                    self.status = "Open cancelled because the workbook changed".into();
                }
            }
            Ok(Reply::Checked(save, exists)) => {
                if self.read_only || save.target.version != self.document.version {
                    self.status = "Save cancelled because the workbook changed".into();
                } else if let Some(message) = save.warning(exists) {
                    self.status.clear();
                    self.prompt(cx, DocumentAction::Write(save), message, if exists { "Replace" } else { "Save" });
                } else {
                    self.perform_document_action(cx, DocumentAction::Write(save));
                }
            }
            Ok(Reply::Encoded(target, outcome, bytes)) => {
                if self.read_only || target.version != self.document.version {
                    self.status = "Save cancelled because the document changed".into();
                } else if let Some(storage) = &self.storage {
                    let id = storage.set(cx, &target.path, bytes);
                    self.document.storage = Some((id, StorageOperation::Write(target, outcome)));
                }
            }
            Ok(Reply::Saved(target, outcome)) => {
                let path = target.path;
                if target.version != self.document.version {
                    self.status = format!("Saved an earlier revision of {path}. Newer edits are unsaved.");
                } else if outcome == docs::SaveOutcome::Export {
                    self.status = format!("Exported values to {path}. Save as XLSX to keep the workbook.");
                } else {
                    self.document.saved = target.version.revision;
                    self.document.path = Some(path.clone());
                    for sheet in &mut self.wb.sheets {
                        sheet.file = Some(path.clone());
                    }
                    self.status = format!("Saved {path}");
                }
            }
            Ok(Reply::PdfRendered(key, bytes)) => {
                if let Some(storage) = &self.storage {
                    let id = storage.set(cx, &key, bytes);
                    self.document.storage = Some((id, StorageOperation::ExportPdf(key)));
                }
            }
            Ok(Reply::PdfExported(path)) => self.status = format!("Exported PDF to {path}"),
            Err(e) => self.status = format!("Document error: {e}"),
        }
        self.sync_status(cx);
    }

    fn open_csv(&mut self, cx: &mut Cx) {
        let name = self.view.text_input(cx, ids!(path_input)).text();
        self.open_path(cx, name.trim());
    }

    pub fn open_path(&mut self, cx: &mut Cx, name: &str) {
        if self.embedded || self.read_only {
            return;
        }
        match docs::resolve(name, self.storage.is_some(), cfg!(makepad_os)) {
            Ok(path) => {
                if self.may_replace(cx, DocumentAction::Open(path.clone())) {
                    self.perform_document_action(cx, DocumentAction::Open(path));
                }
            }
            Err(e) => {
                self.status = e;
                self.sync_status(cx);
            }
        }
    }

    fn install_document(&mut self, cx: &mut Cx, document: docs::Document, path: &str) {
        let (mut wb, meta) = match document {
            docs::Document::Sheet(sheet) => {
                let mut wb = Workbook::default();
                wb.sheets = vec![sheet];
                (wb, Default::default())
            }
            docs::Document::Workbook(wb, meta) => (wb, meta),
        };
        let path_owned = (!path.is_empty()).then(|| path.to_owned());
        for sheet in &mut wb.sheets {
            sheet.file = path_owned.clone();
        }
        self.set_workbook(cx, wb);
        self.meta = meta;
        self.document.path = path_owned;
        self.view.text_input(cx, ids!(path_input)).set_text(cx, path);
        self.status = if self.wb.xlsx_imported {
            format!("Opened {path}. Save a copy to preserve unsupported features in the original.")
        } else {
            format!("Opened {path}")
        };
    }

    fn save_snapshot(&self, path: String) -> Box<docs::Save> {
        Box::new(docs::Save {
            target: docs::Target { version: self.document.version, path },
            book: self.wb.snapshot(),
            meta: self.meta.clone(),
        })
    }

    fn save_csv(&mut self, cx: &mut Cx) {
        if self.embedded || self.read_only {
            return;
        }
        self.commit_live_editor(cx);
        if !self.can_save() || self.busy(cx) {
            return;
        }
        self.document.prompt = None;
        let name = self.view.text_input(cx, ids!(path_input)).text();
        let path = match docs::resolve(name.trim(), self.storage.is_some(), cfg!(makepad_os)) {
            Ok(path) => path,
            Err(e) => {
                self.status = e;
                self.sync_status(cx);
                return;
            }
        };
        self.status = format!("Checking {path}…");
        let save = self.save_snapshot(path);
        if let Some(storage) = &self.storage {
            let id = storage.stat(cx, &save.target.path);
            self.document.storage = Some((id, StorageOperation::Check(save)));
        } else {
            self.submit(cx, docs::Job::Check(save));
        }
        self.sync_status(cx);
    }

    /// `<document>.pdf`, naming the sheet too when the workbook shows several.
    fn pdf_name(&self) -> String {
        let sheet = &self.wb.sheet().name;
        let stem = self.document.path.as_deref()
            .and_then(|path| std::path::Path::new(path).file_stem())
            .and_then(|stem| stem.to_str());
        match stem {
            Some(stem) if self.visible_sheet_indices().len() > 1 => format!("{stem} - {sheet}.pdf"),
            Some(stem) => format!("{stem}.pdf"),
            None => format!("{sheet}.pdf"),
        }
    }

    /// Export goes to storage when the view has it, else where the save
    /// dialog says.
    fn choose_pdf(&mut self, cx: &mut Cx) {
        if self.embedded {
            return;
        }
        self.commit_live_editor(cx);
        if self.busy(cx) {
            return;
        }
        let name = self.pdf_name();
        if self.storage.is_some() {
            self.export_pdf(cx, name);
            return;
        }
        let mut dialog = FileDialog::new()
            .set_id(live_id!(sheets_export_pdf))
            .add_filter("PDF".into(), vec!["pdf".into()])
            .set_filename(name);
        if let Some(folder) = self.document.path.as_deref().and_then(|p| std::path::Path::new(p).parent()) {
            dialog = dialog.set_location(folder.to_path_buf());
        }
        cx.open_save_file_dialog(dialog);
    }

    /// Renders the active sheet on the document worker.
    fn export_pdf(&mut self, cx: &mut Cx, path: String) {
        self.commit_live_editor(cx);
        if self.busy(cx) {
            return;
        }
        self.status = format!("Exporting {path}…");
        self.submit(cx, docs::Job::Pdf(Box::new(docs::Pdf {
            book: self.wb.snapshot(),
            options: Default::default(),
            path,
            storage: self.storage.is_some(),
        })));
        self.sync_status(cx);
    }

    /// Opens the Print sheet on the active sheet as it stands now.
    fn print(&mut self, cx: &mut Cx) {
        if self.embedded {
            return;
        }
        self.commit_live_editor(cx);
        if self.busy(cx) {
            return;
        }
        let request = self.print_request();
        self.view.print_sheet(cx, ids!(print_sheet)).open(cx, request);
    }

    fn print_request(&self) -> PrintRequest {
        let book = self.wb.snapshot();
        let sheet = self.wb.sheet();
        let width: f64 = sheet.used_range().map_or(0.0, |((_, left), (_, right))| {
            (left..=right).map(|col| sheet.col_widths.get(&col).copied().unwrap_or(DEFAULT_COL_WIDTH)).sum()
        });
        let title = self.pdf_name().trim_end_matches(".pdf").to_string();
        let mut request = PrintRequest::reflow(title, move |ticket| {
            crate::pdf::export(book.sheet(), &print_options(ticket.paper, ticket.orientation))
        });
        request.papers = vec![print::PaperSize::A4, print::PaperSize::Letter];
        // Columns that overrun an upright A4 page start on a landscape one.
        if width * 0.75 > 523.0 {
            request.orientation = print::Orientation::Landscape;
        }
        request.host_saves = self.storage.is_some();
        request.save_dir = self.document.path.as_deref()
            .and_then(|path| std::path::Path::new(path).parent())
            .map(Into::into);
        request
    }

    fn open_demo(&mut self, cx: &mut Cx, index: usize) {
        if self.embedded || self.read_only {
            return;
        }
        let Some(demo) = docs::docs().demos().get(index).copied() else { return };
        if self.may_replace(cx, DocumentAction::Demo(demo)) {
            self.perform_document_action(cx, DocumentAction::Demo(demo));
        }
    }

    fn new_sheet_doc(&mut self, cx: &mut Cx) {
        if !self.embedded && !self.read_only && self.may_replace(cx, DocumentAction::New) {
            self.perform_document_action(cx, DocumentAction::New);
        }
    }

    // -- fill handle -------------------------------------------------------

    fn cell_at(&self, abs: Vec2d) -> Option<Pos> {
        self.cell_rects
            .iter()
            .find(|c| c.rect.contains(abs))
            .map(|c| (c.row, c.display_col))
    }

    /// The fill gesture runs *before* the grid sees the mouse, so dragging the
    /// handle does not start a selection drag instead.
    fn handle_fill_gesture(&mut self, cx: &mut Cx, event: &Event) -> bool {
        match event {
            Event::MouseDown(e) => {
                if self.fill.is_some() || self.editing.is_some() {
                    return false;
                }
                let Some(hr) = self.handle_rect else {
                    return false;
                };
                if !hr.contains(e.abs) {
                    return false;
                }
                let ((r0, c0), (r1, c1)) = self.selection_rect(cx);
                self.fill = Some(FillDrag {
                    s0: (r0, c0),
                    s1: (r1, c1),
                    cur: (r1, c1),
                });
                true
            }
            Event::MouseMove(e) if self.fill.is_some() => {
                if let Some(pos) = self.cell_at(e.abs) {
                    if let Some(f) = &mut self.fill {
                        if f.cur != pos {
                            f.cur = pos;
                            self.view.redraw(cx);
                        }
                    }
                }
                true
            }
            // The mouse press itself taken away fills nothing; not consumed.
            Event::FingerCancel(c) if c.device.is_mouse() && cx.fingers.press_taken_away(c.digit_id) && self.fill.is_some() => {
                self.fill = None;
                false
            }
            Event::MouseUp(_) if self.fill.is_some() => {
                if let Some(f) = self.fill.take() {
                    self.commit_fill(cx, f);
                }
                true
            }
            _ => false,
        }
    }

    /// The destination a drag to `cur` means: Excel extends along whichever
    /// axis the pointer moved furthest.
    fn fill_dest(f: &FillDrag) -> (Pos, Pos) {
        // How far the pointer reaches beyond each edge of the source block.
        let down = f.cur.0 as isize - f.s1.0 as isize;
        let up = f.s0.0 as isize - f.cur.0 as isize;
        let right = f.cur.1 as isize - f.s1.1 as isize;
        let left = f.s0.1 as isize - f.cur.1 as isize;
        let vertical = down.max(up).max(0);
        let horizontal = right.max(left).max(0);
        if vertical == 0 && horizontal == 0 {
            return (f.s0, f.s1);
        }
        if vertical >= horizontal {
            if down > 0 {
                (f.s0, (f.cur.0, f.s1.1))
            } else {
                ((f.cur.0, f.s0.1), f.s1)
            }
        } else if right > 0 {
            (f.s0, (f.s1.0, f.cur.1))
        } else {
            ((f.s0.0, f.cur.1), f.s1)
        }
    }

    fn commit_fill(&mut self, cx: &mut Cx, f: FillDrag) {
        if self.read_only {
            return;
        }
        let dest = Self::fill_dest(&f);
        if dest == (f.s0, f.s1) {
            self.view.redraw(cx);
            return;
        }
        self.wb.fill((f.s0, f.s1), dest);
        self.modified(cx);
        self.grid(cx).set_selection(
            cx,
            Some(GridSelection {
                kind: GridSelectKind::Cells,
                anchor: dest.0,
                head: dest.1,
            }),
        );
        self.status = format!(
            "Filled {}:{}",
            sheet::pos_name(dest.0),
            sheet::pos_name(dest.1)
        );
        self.after_model_change(cx);
    }

    // -- keyboard ----------------------------------------------------------

    fn handle_global_keys(&mut self, cx: &mut Cx, event: &Event) {
        if let Event::KeyDown(ke) = event {
            if is_print_shortcut(ke) {
                self.print(cx);
                return;
            }
            if (ke.modifiers.logo || ke.modifiers.control) && ke.modifiers.shift && ke.key_code == KeyCode::KeyP {
                self.choose_pdf(cx);
                return;
            }
            if (ke.modifiers.logo || ke.modifiers.control) && ke.key_code == KeyCode::KeyS {
                self.save_csv(cx);
                return;
            }
        }
        let area = self.grid_area(cx);
        if self.editing.is_some() || area.is_empty() || !cx.has_key_focus(area) {
            return;
        }
        match event {
            Event::TextCopy(request) => self.copy_selection(cx, Some(request)),
            Event::TextInput(te) if te.was_paste => self.paste_clipboard(cx, &te.input),
            Event::KeyDown(ke) if ke.modifiers.logo || ke.modifiers.control => {
                match ke.key_code {
                    KeyCode::KeyZ if ke.modifiers.shift => self.redo(cx),
                    KeyCode::KeyZ => self.undo(cx),
                    KeyCode::KeyY => self.redo(cx),
                    KeyCode::KeyB => {
                        let pos = self.active(cx);
                        let on = !self.wb.sheet().format(pos).bold;
                        self.apply_format(cx, move |f| f.bold = on);
                    }
                    KeyCode::KeyI => {
                        let pos = self.active(cx);
                        let on = !self.wb.sheet().format(pos).italic;
                        self.apply_format(cx, move |f| f.italic = on);
                    }
                    KeyCode::KeyC => self.copy_selection(cx, None),
                    _ => (),
                }
            }
            _ => (),
        }
    }
}

impl Widget for MpSheets {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let size = cx.peek_walk_turtle(walk).size;
        let mode = ChromeMode::for_size(size);
        let key = (mode, size.x.round() as i64);
        if size.x > 0.0 && self.chrome_mode != Some(key) {
            self.chrome_mode = Some(key);
            self.apply_chrome_mode(cx, mode, size.x);
            self.sync_status(cx);
        }
        let c = theme::colors(cx);
        self.cell_rects.clear();
        let mut handle = None;
        let editing = self.editing.as_ref().filter(|d| d.editor == Editor::Grid).map(|d| d.pos);
        let mut drew_grid = false;
        let mut saw_editor = false;
        let fill = self.fill;

        let strip = self.view.portal_list(cx, ids!(tab_strip));
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            if step.widget_uid() == strip.widget_uid() {
                if let Some(mut list) = strip.borrow_mut() {
                    list.set_item_range(cx, 0, self.tabs.len());
                    while let Some(ordinal) = list.next_visible_item(cx) {
                        let Some(&index) = self.tabs.get(ordinal) else { continue };
                        let template = if index == self.wb.active { live_id!(Active) } else { live_id!(Tab) };
                        let item = list.item(cx, ordinal, template);
                        item.set_text(cx, &self.wb.sheets[index].name);
                        item.draw_all(cx, &mut Scope::empty());
                    }
                }
                continue;
            }
            if let Some(mut list) = step.as_portal_list().borrow_mut() {
                let rows = more_rows(self.embedded);
                list.set_item_range(cx, 0, rows.len());
                while let Some(index) = list.next_visible_item(cx) {
                    let Some(row) = rows.get(index) else {
                        continue;
                    };
                    let (template, text) = match *row {
                        MoreRow::Command(command) => (live_id!(Row), command.to_string()),
                        MoreRow::Header => (live_id!(Header), "Insert function".to_string()),
                        MoreRow::Function(f) => (live_id!(Row), format!("{}( )", FUNCTIONS[f].0)),
                    };
                    let item = list.item(cx, index, template);
                    item.set_text(cx, &text);
                    item.draw_all(cx, &mut Scope::empty());
                }
                continue;
            }
            let grid_ref = step.as_data_grid();
            let Some(mut grid) = grid_ref.borrow_mut() else {
                continue;
            };
            drew_grid = true;
            grid.set_grid_size(self.grid_rows(), self.grid_cols());
            if !self.widths_applied {
                self.widths_applied = true;
                for col in self.sized_columns.drain(..) {
                    grid.set_col_width(col, DEFAULT_COL_WIDTH);
                }
                for (&col, &width) in &self.wb.sheet().col_widths {
                    let display = grid.data_to_display(col);
                    grid.set_col_width(display, width);
                    self.sized_columns.push(display);
                }
            }
            let sel = grid.selection();

            while let Some(cell) = grid.next_cell(cx) {
                let pos = (cell.row, cell.col);
                self.cell_rects.push(CellRect {
                    row: cell.row,
                    display_col: cell.display_col,
                    rect: cell.rect,
                });

                if Some(pos) == editing {
                    if let Some(item) = grid.item(cx, cell.row, cell.col, id!(Editor)) {
                        saw_editor = true;
                        let seed = std::mem::take(&mut self.seed_editor);
                        if seed {
                            if let Some(draft) = &self.editing {
                                item.as_text_input().set_text(cx, &draft.text);
                            }
                        }
                        grid.draw_item(cx, &cell, &item, None);
                        if seed {
                            item.as_text_input().take_key_focus(cx);
                        }
                    }
                    continue;
                }

                let value = self.wb.sheet().value(pos);
                let fmt = self.wb.sheet().format(pos);
                if matches!(value, Value::Empty) {
                    grid.cell_text_styled(cx, &cell, "", CellStyle::default());
                    continue;
                }
                let text = self.wb.sheet().display(pos);
                let align = fmt.align.factor(value.is_num());
                let color = match &value {
                    _ if self.wb.sheet().hyperlink(pos).is_some() => Some(c.accent),
                    Value::Err(_) => Some(c.red),
                    Value::Bool(_) => Some(c.green),
                    _ => None,
                };

                if fmt.italic {
                    // The grid has regular and bold faces. Use its same cell
                    // insets for the two italic faces without hosting widgets.
                    if cx.a11y.on {
                        // Publish the cell text to the grid's accessibility
                        // tree without emitting a second set of glyphs.
                        grid.cell_text_styled(cx, &cell, &text, CellStyle {
                            font_scale: 0.0,
                            color: Some(Vec4f::default()),
                            ..Default::default()
                        });
                    } else {
                        grid.cell_bg(cx, &cell, c.bg);
                    }
                    let face = if fmt.bold { &mut self.draw_bold_italic } else { &mut self.draw_italic };
                    face.color = color.unwrap_or(c.fg);
                    let size = face.layout(cx, 0.0, 0.0, None, false, Align::default(), &text).size_in_lpxs;
                    let space = cell.rect.size.x - 12.0 - size.width as f64;
                    let offset = dvec2(6.0 + space.max(0.0) * align, (cell.rect.size.y - size.height as f64) * 0.5);
                    if space < 0.0 {
                        cx.push_clip_rect(cell.rect);
                    }
                    face.draw_abs(cx, cell.rect.pos + offset, &text);
                    if space < 0.0 {
                        cx.pop_clip_rect();
                    }
                    continue;
                }

                grid.cell_text_styled(
                    cx,
                    &cell,
                    &text,
                    CellStyle {
                        bg: None,
                        color,
                        align,
                        bold: fmt.bold,
                        font_scale: 1.0,
                    },
                );
            }

            // The fill handle sits on the selection's bottom-right corner.
            if let Some(sel) = sel {
                if !self.read_only && sel.kind == GridSelectKind::Cells && editing.is_none() {
                    let (_, r1) = sel.row_range();
                    let (_, c1) = sel.col_range();
                    if let Some(cr) = self
                        .cell_rects
                        .iter()
                        .find(|cr| cr.row == r1 && cr.display_col == c1)
                    {
                        let s = 8.0;
                        handle = Some(Rect {
                            pos: dvec2(
                                cr.rect.pos.x + cr.rect.size.x - s * 0.5 - 1.0,
                                cr.rect.pos.y + cr.rect.size.y - s * 0.5 - 1.0,
                            ),
                            size: dvec2(s, s),
                        });
                    }
                }
            }
        }

        // Painted after the grid so the selection overlay cannot cover them.
        if let Some(f) = fill {
            let dest = Self::fill_dest(&f);
            let a = self
                .cell_rects
                .iter()
                .find(|cr| cr.row == dest.0 .0 && cr.display_col == dest.0 .1)
                .map(|cr| cr.rect);
            let b = self
                .cell_rects
                .iter()
                .find(|cr| cr.row == dest.1 .0 && cr.display_col == dest.1 .1)
                .map(|cr| cr.rect);
            if let (Some(a), Some(b)) = (a, b) {
                let r = Rect {
                    pos: a.pos,
                    size: dvec2(
                        b.pos.x + b.size.x - a.pos.x,
                        b.pos.y + b.size.y - a.pos.y,
                    ),
                };
                self.draw_fill.color = c.accent;
                for edge in [
                    Rect { pos: r.pos, size: dvec2(r.size.x, 1.0) },
                    Rect {
                        pos: dvec2(r.pos.x, r.pos.y + r.size.y - 1.0),
                        size: dvec2(r.size.x, 1.0),
                    },
                    Rect { pos: r.pos, size: dvec2(1.0, r.size.y) },
                    Rect {
                        pos: dvec2(r.pos.x + r.size.x - 1.0, r.pos.y),
                        size: dvec2(1.0, r.size.y),
                    },
                ] {
                    self.draw_fill.draw_abs(cx, edge);
                }
            }
        }
        if let Some(r) = handle {
            self.draw_fill.color = c.accent;
            self.draw_fill.draw_abs(cx, r);
        }
        self.handle_rect = handle;
        if drew_grid && editing.is_some() && !saw_editor {
            self.commit_live_editor(cx);
            let area = self.grid_area(cx);
            cx.set_key_focus(area);
        }

        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if let Event::Storage(responses) = event {
            self.on_storage(cx, responses);
        }
        if let Event::Signal = event {
            if let Some(result) = self.document.task.as_mut().and_then(TaskHandle::try_take) {
                self.document.task = None;
                self.finish(cx, result.unwrap_or_else(|e| Err(e.to_string())));
            }
        }
        let print_sheet = self.view.print_sheet(cx, ids!(print_sheet));
        if print_sheet.intercept(cx, event) {
            return;
        }
        if let Event::Actions(actions) = event {
            if matches!(print_sheet.action(actions), Some(PrintSheetAction::SaveInHost)) {
                self.export_pdf(cx, self.pdf_name());
            }
        }
        if !self.read_only && self.handle_fill_gesture(cx, event) {
            return;
        }
        if self.defer_stats {
            let area = self.grid_area(cx);
            if !cx.fingers.is_area_captured(area) {
                self.sync_status(cx);
            }
        }
        self.handle_global_keys(cx, event);
        self.view.handle_event(cx, event, scope);

        if !self.chrome_synced {
            self.chrome_synced = true;
            let grid = self.grid(cx);
            if grid.selection().is_none() {
                grid.set_selection(cx, Some(GridSelection::single(0, 0)));
            }
            // Entry 0 is the menu's own title; the rest are the functions, in
            // the same order `FUNCTIONS` lists them.
            let mut labels = Vec::with_capacity(FUNCTIONS.len() + 1);
            labels.push("fx".to_string());
            labels.extend(FUNCTIONS.iter().map(|(name, _)| name.to_string()));
            self.view.drop_down(cx, ids!(fx_menu)).set_labels(cx, labels);
            let source = docs::docs();
            let can_save = self.can_save();
            let has_demos = !source.demos().is_empty();
            self.view
                .widget(cx, ids!(disk_controls))
                .set_visible(cx, can_save && !self.embedded);
            self.view
                .widget(cx, ids!(demo_pick))
                .set_visible(cx, has_demos && !self.embedded);
            let mut demo_labels = Vec::with_capacity(source.demos().len() + 1);
            demo_labels.push("Open demo...".to_string());
            demo_labels.extend(source.demos().iter().map(|demo| demo.title.to_string()));
            self.view.drop_down(cx, ids!(demo_picker)).set_labels(cx, demo_labels);
            // The disk controls' visibility above is the desktop's; the
            // phone chrome hides its own share again.
            if let Some((mode, width)) = self.chrome_mode {
                self.apply_chrome_mode(cx, mode, width as f64);
            }
            self.sync_chrome(cx);
        }
        let Event::Actions(actions) = event else {
            return;
        };
        let grid = self.grid(cx);

        // in-cell editor: Enter commits and steps down, Escape cancels
        for (row, col, widget) in grid.cell_widgets_with_actions(actions) {
            let Some(draft) = self.editing.as_mut().filter(|d| d.editor == Editor::Grid && d.pos == (row, col)) else {
                continue;
            };
            let ti = widget.as_text_input();
            if let Some(text) = ti.changed(actions) {
                draft.text = text;
            }
            if let Some((text, mods)) = ti.returned(actions) {
                let step = if mods.shift { (-1, 0) } else { (1, 0) };
                self.commit_edit(cx, (row, col), &text, step);
                let area = self.grid_area(cx);
                cx.set_key_focus(area);
            } else if ti.escaped(actions) {
                self.cancel_edit(cx);
                let area = self.grid_area(cx);
                cx.set_key_focus(area);
            } else if ti.key_focus_lost(actions) {
                self.commit_live_editor(cx);
            }
        }

        let bar = self.view.text_input(cx, ids!(formula_input));
        if let Some(text) = bar.changed(actions) {
            if self.editing.as_ref().is_some_and(|d| d.editor == Editor::Grid) {
                self.commit_live_editor(cx);
            }
            self.set_draft(self.active(cx), text, Editor::Formula);
        }
        if let Some((text, _)) = bar.returned(actions) {
            self.commit_edit(cx, self.active(cx), &text, (1, 0));
            let area = self.grid_area(cx);
            cx.set_key_focus(area);
        } else if bar.escaped(actions) {
            self.cancel_edit(cx);
            let area = self.grid_area(cx);
            cx.set_key_focus(area);
        } else if bar.key_focus_lost(actions) && self.editing.as_ref().is_some_and(|d| d.editor == Editor::Formula) {
            self.commit_live_editor(cx);
        }

        for action in grid.actions(actions) {
            match action {
                DataGridAction::EditCell { row, col, replace } => {
                    self.start_edit(cx, (row, col), replace);
                }
                DataGridAction::CellClicked { row, col, .. } => {
                    let pos = (row, col);
                    cx.widget_action(
                        self.widget_uid(),
                        MpSheetsAction::CellClicked {
                            sheet: self.wb.sheet().name.clone(),
                            pos,
                            hyperlink: self.wb.sheet().hyperlink(pos).map(|h| h.target.clone()),
                        },
                    );
                    if self.editing.is_some() {
                        self.commit_live_editor(cx);
                    }
                }
                DataGridAction::SelectionChanged { .. } => {
                    if self.editing.as_ref().is_some_and(|d| d.pos != self.active(cx)) {
                        self.commit_live_editor(cx);
                    }
                    self.status.clear();
                    self.sync_selection(cx);
                }
                DataGridAction::ClearCells if !self.read_only => {
                    let range = self.selection_rect(cx);
                    self.wb.clear_range(range);
                    self.modified(cx);
                    self.status = format!("Cleared {}:{}", sheet::pos_name(range.0), sheet::pos_name(range.1));
                    self.after_model_change(cx);
                }
                DataGridAction::ColumnResized { col, display_col, width } if !self.read_only => {
                    self.wb.resize_column(col, width);
                    if !self.sized_columns.contains(&display_col) {
                        self.sized_columns.push(display_col);
                    }
                    self.modified(cx);
                    self.sync_chrome(cx);
                }
                _ => (),
            }
        }

        // name box: jump to a cell
        if let Some((text, _)) = self.view.text_input(cx, ids!(name_box)).returned(actions) {
            if let Some(pos) = sheet::name_pos(&text) {
                self.commit_live_editor(cx);
                self.include_cell(cx, pos);
                let grid = self.grid(cx);
                grid.set_selection(cx, Some(GridSelection::single(pos.0, pos.1)));
                grid.scroll_cell_into_view(cx, pos.0, pos.1);
                self.sync_chrome(cx);
                let area = self.grid_area(cx);
                cx.set_key_focus(area);
            }
        }

        // file
        for action in actions {
            if let Some(FileDialogAction::SaveFileSelected { id, path }) = action.downcast_ref::<FileDialogAction>() {
                if *id == live_id!(sheets_export_pdf) {
                    let mut path = path.clone();
                    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")) {
                        path.set_extension("pdf");
                    }
                    self.export_pdf(cx, path.to_string_lossy().into_owned());
                }
            }
        }
        self.handle_decision(cx, actions);
        if self.view.button(cx, ids!(export_pdf_btn)).clicked(actions) {
            self.choose_pdf(cx);
        }
        if self.view.button(cx, ids!(new_btn)).clicked(actions) {
            self.new_sheet_doc(cx);
        }
        if self.view.button(cx, ids!(open_btn)).clicked(actions) {
            self.open_csv(cx);
        }
        if self.view.button(cx, ids!(save_btn)).clicked(actions) {
            self.save_csv(cx);
        }
        if let Some(i) = self.view.drop_down(cx, ids!(demo_picker)).selected(actions) {
            if i > 0 {
                self.open_demo(cx, i - 1);
            }
            self.view.drop_down(cx, ids!(demo_picker)).set_selected_item(cx, 0);
        }
        if self.view.button(cx, ids!(undo_btn)).clicked(actions) {
            self.undo(cx);
        }
        if self.view.button(cx, ids!(redo_btn)).clicked(actions) {
            self.redo(cx);
        }

        // formatting
        if self.view.button(cx, ids!(bold_btn)).clicked(actions) {
            let pos = self.active(cx);
            let on = !self.wb.sheet().format(pos).bold;
            self.apply_format(cx, move |f| f.bold = on);
        }
        if self.view.button(cx, ids!(italic_btn)).clicked(actions) {
            let pos = self.active(cx);
            let on = !self.wb.sheet().format(pos).italic;
            self.apply_format(cx, move |f| f.italic = on);
        }
        for (id, a) in [
            (ids!(align_l), HAlign::Left),
            (ids!(align_c), HAlign::Center),
            (ids!(align_r), HAlign::Right),
        ] {
            if self.view.button(cx, id).clicked(actions) {
                self.apply_format(cx, move |f| f.align = a);
            }
        }
        for (id, n) in [
            (ids!(fmt_gen), NumFormat::General),
            (ids!(fmt_dec), NumFormat::Fixed2),
            (ids!(fmt_thou), NumFormat::Thousands),
            (ids!(fmt_pct), NumFormat::Percent),
            (ids!(fmt_usd), NumFormat::CurrencyUsd),
            (ids!(fmt_eur), NumFormat::CurrencyEur),
            (ids!(fmt_gbp), NumFormat::CurrencyGbp),
            (ids!(fmt_date), NumFormat::IsoDate),
        ] {
            if self.view.button(cx, id).clicked(actions) {
                self.apply_format(cx, move |f| f.num = n);
            }
        }

        if self.view.button(cx, ids!(paste_values)).clicked(actions) {
            self.paste_values(cx);
        }

        // fx menu: drop the chosen function into the formula bar
        if let Some(i) = self.view.drop_down(cx, ids!(fx_menu)).selected(actions) {
            if i > 0 {
                self.insert_function(cx, i - 1);
                self.view.drop_down(cx, ids!(fx_menu)).set_selected_item(cx, 0);
            }
        }

        let strip = self.view.portal_list(cx, ids!(tab_strip));
        let target = if self.view.button(cx, ids!(prev_tabs)).clicked(actions) {
            self.current_tab.checked_sub(1)
        } else if self.view.button(cx, ids!(next_tabs)).clicked(actions) {
            Some(self.current_tab + 1)
        } else {
            strip.items_with_actions(actions).into_iter()
                .find_map(|(i, item)| item.as_button().clicked(actions).then_some(i))
        };
        if let Some(&index) = target.and_then(|i| self.tabs.get(i)) {
            self.select_sheet(cx, index);
        }
        if !self.read_only && self.view.button(cx, ids!(add_tab)).clicked(actions) {
            self.commit_live_editor(cx);
            self.remember_selection(cx);
            self.wb.add_sheet();
            self.modified(cx);
            self.restore_selection(cx);
            self.status = "New sheet".into();
            self.after_model_change(cx);
        }
        if self.view.button(cx, ids!(del_tab)).clicked(actions) {
            self.delete_sheet(cx);
        }
        if self.view.button(cx, ids!(more_btn)).clicked(actions) {
            let open = !self.more_open;
            self.set_more_open(cx, open);
        }
        let rows = more_rows(self.embedded);
        let list = self.view.portal_list(cx, ids!(more_list));
        for (index, item) in list.items_with_actions(actions) {
            if !item.as_button().clicked(actions) {
                continue;
            }
            self.set_more_open(cx, false);
            match rows.get(index).copied() {
                Some(MoreRow::Command(command)) => self.run_more(cx, command),
                Some(MoreRow::Function(f)) => self.insert_function(cx, f),
                _ => {}
            }
        }
        if let Some((text, _)) = self
            .view
            .text_input(cx, ids!(rename_input))
            .returned(actions)
        {
            if self.read_only {
                return;
            }
            let i = self.wb.active;
            if self.wb.rename_sheet(i, &text) {
                self.modified(cx);
                self.status = format!("Renamed to {}", self.wb.sheet().name);
            } else {
                self.status = "Choose a unique, valid sheet name (up to 31 characters)".into();
            }
            self.view.text_input(cx, ids!(rename_input)).set_text(cx, "");
            if self.renaming {
                self.renaming = false;
                let phone = self.chrome_mode.is_some_and(|(m, _)| m.phone());
                self.view.widget(cx, ids!(rename_wrap)).set_visible(cx, !phone);
            }
            self.after_model_change(cx);
        }
    }
}

impl MpSheetsRef {
    pub fn select_sheet_by_name(&self, cx: &mut Cx, name: &str) -> bool {
        self.borrow_mut()
            .is_some_and(|mut inner| inner.select_sheet_by_name(cx, name))
    }

    pub fn set_embedded_mode(&self, cx: &mut Cx, embedded: bool) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.set_embedded_mode(cx, embedded);
        }
    }

    pub fn set_read_only(&self, cx: &mut Cx, read_only: bool) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.set_read_only(cx, read_only);
        }
    }

    pub fn set_workbook(&self, cx: &mut Cx, wb: Workbook) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.set_workbook(cx, wb);
        }
    }

    pub fn workbook(&self) -> Option<std::cell::Ref<'_, Workbook>> {
        self.borrow()
            .map(|inner| std::cell::Ref::map(inner, |s| s.workbook()))
    }

    /// Drop the guard before calling [`Self::notify_workbook_changed`].
    pub fn workbook_mut(&self) -> Option<std::cell::RefMut<'_, Workbook>> {
        self.borrow_mut()
            .map(|inner| std::cell::RefMut::map(inner, |s| s.workbook_mut()))
    }

    pub fn notify_workbook_changed(&self, cx: &mut Cx) {
        if let Some(mut inner) = self.borrow_mut() {
            inner.notify_workbook_changed(cx);
        }
    }

    pub fn actions(&self, actions: &Actions) -> Vec<MpSheetsAction> {
        actions
            .filter_widget_actions_cast::<MpSheetsAction>(self.widget_uid())
            .filter(|a| !matches!(a, MpSheetsAction::None))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw_at(cx: &mut Cx, view: &mut MpSheets, size: Vec2d) {
        let pass = DrawPass::new(cx);
        pass.set_size(cx, size);
        let mut root = DrawList2d::new(cx);
        let overlay = Overlay { draw_list: DrawList::new(cx) };
        cx.redraw_all();
        let event = std::mem::take(&mut cx.new_draw_event);
        let mut draw = CxDraw::new(cx, &event);
        let mut cx2d = Cx2d::new(&mut draw);
        cx2d.begin_pass(&pass, Some(1.0));
        root.begin_always(&mut cx2d);
        overlay.begin(&mut cx2d);
        cx2d.begin_root_turtle(size, Layout::default());
        let _ = view.draw_walk(&mut cx2d, &mut Scope::empty(), Walk::fill());
        cx2d.end_pass_sized_turtle();
        overlay.end(&mut cx2d);
        root.end(&mut cx2d);
        cx2d.end_pass(&pass);
    }

    #[test]
    fn embedded_mode_hides_hidden_sheets_and_emits_cell_clicked() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let widget = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::theme::install(vm);
            script_mod(vm);
            let value = script_eval!(vm, { use mod.widgets.* MpSheets {} });
            WidgetRef::script_from_value(vm, value)
        });
        let sheets = widget.as_mp_sheets();
        let mut wb = Workbook::default();
        wb.ensure_hidden_sheet("Sheet1");
        wb.sheets[0].name = "_MailLinks".into();
        wb.add_sheet();
        wb.rename_sheet(1, "Invoices");
        wb.set_cell_with_link(
            (1250, 0),
            "Email",
            None,
            Some(sheet::CellHyperlink {
                target: "https://example.test/mail/42".into(),
                tooltip: None,
            }),
        );
        wb.ensure_hidden_sheet("Import Metadata");
        let summary = wb.add_sheet();
        wb.rename_sheet(summary, "Summary");
        wb.active = 0; // A hidden active sheet falls back to the first visible one.
        sheets.set_embedded_mode(&mut cx, true);
        sheets.set_workbook(&mut cx, wb);
        sheets.set_read_only(&mut cx, true);
        assert!(!sheets.select_sheet_by_name(&mut cx, "_MailLinks"));
        let mut inner = sheets.borrow_mut().unwrap();
        assert_eq!(inner.wb.active, 1);
        assert!(inner.grid_rows() > 1250);
        draw_at(&mut cx, &mut inner, dvec2(1000.0, 600.0));
        let strip = inner.view.portal_list(&cx, ids!(tab_strip));
        assert_eq!(strip.get_item(0).unwrap().1.text(), "Invoices");
        assert_eq!(strip.get_item(1).unwrap().1.text(), "Summary");
        assert!(strip.get_item(2).is_none());
        let tab = strip.get_item(1).unwrap().1.widget_uid();
        let click = cx.capture_actions(|cx| {
            cx.group_widget_actions(strip.widget_uid(), tab, |cx| {
                cx.widget_action(tab, ButtonAction::Clicked(Default::default()));
            });
        });
        inner.handle_event(&mut cx, &Event::Actions(click), &mut Scope::empty());
        assert_eq!(inner.wb.active, summary);
        assert!(inner.select_sheet_by_name(&mut cx, "invoices"));
        assert!(!inner.view.widget(&cx, ids!(disk_controls)).visible());
        inner.paste_clipboard(&mut cx, "blocked");
        assert_eq!(inner.wb.sheet().input((0, 0)), "");
        let uid = inner.grid(&cx).widget_uid();
        let event = cx.capture_actions(|cx| {
            cx.widget_action(
                uid,
                DataGridAction::CellClicked {
                    row: 1250,
                    col: 0,
                    modifiers: Default::default(),
                },
            )
        });
        let actions = cx.capture_actions(|cx| {
            inner.handle_event(cx, &Event::Actions(event), &mut Scope::empty())
        });
        drop(inner);
        assert!(
            matches!(sheets.actions(&actions).as_slice(), [MpSheetsAction::CellClicked {
            sheet, pos: (1250, 0), hyperlink: Some(link),
        }] if sheet == "Invoices" && link == "https://example.test/mail/42")
        );
        sheets.workbook_mut().unwrap().set_input((1, 1), "42");
        sheets.notify_workbook_changed(&mut cx);
        assert_eq!(sheets.workbook().unwrap().sheet().input((1, 1)), "42");
        sheets.set_read_only(&mut cx, false);
        let actions =
            cx.capture_actions(|cx| sheets.borrow_mut().unwrap().paste_clipboard(cx, "editable"));
        assert!(matches!(
            sheets.actions(&actions).as_slice(),
            [MpSheetsAction::WorkbookModified]
        ));
        assert_eq!(sheets.workbook().unwrap().sheet().input((0, 0)), "editable");
        for redo in [false, true] {
            let actions = cx.capture_actions(|cx| {
                let mut inner = sheets.borrow_mut().unwrap();
                if redo {
                    inner.redo(cx);
                } else {
                    inner.undo(cx);
                }
            });
            assert!(matches!(
                sheets.actions(&actions).as_slice(),
                [MpSheetsAction::WorkbookModified]
            ));
            assert_eq!(
                sheets.workbook().unwrap().sheet().input((0, 0)),
                if redo { "editable" } else { "" }
            );
        }
    }

    #[test]
    fn a_new_workbook_retires_the_grid_parts() {
        use a11y_tree::{mirror::Tree, Node, NodeId, Role};
        use makepad_platform::a11y::{semantic_rect, snapshot_rect};

        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut view = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::theme::install(vm);
            script_mod(vm);
            MpSheets::script_new_with_default(vm)
        });
        cx.a11y.set_consumers(a11y_tree::consumer::TEST);
        let window = WindowHandle::new(&mut cx);
        let window_uid = WidgetUid::new();
        let mut tree = Tree::new();
        let mut draw_a1 = |cx: &mut Cx, view: &mut MpSheets| {
            cx.a11y.begin_frame();
            let token = cx.a11y.begin_node(window_uid.0, None);
            cx.a11y.begin_window(window.window_id());
            draw_at(cx, view, dvec2(402.0, 794.0));
            cx.a11y.end_window();
            cx.a11y.end_node(token, Node { role: Role::Window, ..Default::default() }, Area::Empty);
            let mut a11y = std::mem::take(&mut cx.a11y);
            a11y.finish_frame(Area::Empty, |_| None, |area| snapshot_rect(&area, cx).map(semantic_rect),
                |_| None, |_, bytes| { tree.apply(a11y_tree::wire::decode_update(&bytes).unwrap()); });
            cx.a11y = a11y;

            let grid = NodeId::widget(view.grid(cx).widget_uid().0);
            tree.children(grid)
                .flat_map(|row| tree.children(row.id))
                .find(|node| node.role == Role::Cell && node.table.is_some_and(|t| (t.row, t.col) == (0, 0)))
                .expect("the grid publishes cell A1").id
        };

        let old = draw_a1(&mut cx, &mut view);
        assert!(cx.a11y.action_part_key(old).is_some(), "the original A1 accepts part actions");
        view.new_sheet_doc(&mut cx);
        assert_eq!(cx.a11y.action_part_key(old), None, "a new workbook retires A1 before redraw");
        let fresh = draw_a1(&mut cx, &mut view);
        assert_ne!(fresh, old, "the new workbook publishes a different id for A1");
        view.paste_clipboard(&mut cx, "edited");
        assert_eq!(view.wb.sheet().display((0, 0)), "edited", "the paste edits A1");
        assert_eq!(draw_a1(&mut cx, &mut view), fresh, "editing A1 preserves its published id");
    }

    /// Rotating the phone (or resizing the window) re-dimensions the chrome
    /// but never rewrites the formula field: an unfinished formula survives.
    #[test]
    fn layout_change_keeps_an_unfinished_formula() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut view = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::theme::install(vm);
            script_mod(vm);
            MpSheets::script_new_with_default(vm)
        });
        draw_at(&mut cx, &mut view, dvec2(402.0, 794.0));
        view.view.text_input(&mut cx, ids!(formula_input)).set_text(&mut cx, "=SUM(B4:B9");
        for size in [dvec2(892.0, 332.0), dvec2(1240.0, 800.0), dvec2(402.0, 794.0)] {
            draw_at(&mut cx, &mut view, size);
            assert_eq!(view.view.text_input(&mut cx, ids!(formula_input)).text(), "=SUM(B4:B9", "{size:?}");
        }
        assert!(view.chrome_mode.is_some_and(|(m, _)| m == ChromeMode::PhonePortrait));
    }

    fn drag(s0: Pos, s1: Pos, cur: Pos) -> (Pos, Pos) {
        MpSheets::fill_dest(&FillDrag { s0, s1, cur })
    }

    #[test]
    fn fill_down_extends_the_rows() {
        assert_eq!(drag((0, 0), (0, 0), (4, 0)), ((0, 0), (4, 0)));
        assert_eq!(drag((0, 1), (2, 1), (6, 1)), ((0, 1), (6, 1)));
    }

    #[test]
    fn fill_right_extends_the_columns() {
        assert_eq!(drag((0, 0), (0, 0), (0, 3)), ((0, 0), (0, 3)));
        assert_eq!(drag((1, 0), (1, 2), (1, 5)), ((1, 0), (1, 5)));
    }

    #[test]
    fn fill_picks_the_dominant_axis() {
        // five rows down, one column across: vertical wins
        assert_eq!(drag((0, 0), (0, 0), (5, 1)), ((0, 0), (5, 0)));
        // one row down, five columns across: horizontal wins
        assert_eq!(drag((0, 0), (0, 0), (1, 5)), ((0, 0), (0, 5)));
    }

    #[test]
    fn dragging_back_onto_the_source_is_a_no_op() {
        assert_eq!(drag((2, 2), (2, 2), (2, 2)), ((2, 2), (2, 2)));
    }

    #[test]
    fn fill_upwards_extends_above_the_source() {
        assert_eq!(drag((5, 0), (5, 0), (2, 0)), ((2, 0), (5, 0)));
    }

    fn test_view(cx: &mut Cx) -> MpSheets {
        cx.init_cx_os();
        let mut view = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::theme::install(vm);
            script_mod(vm);
            MpSheets::script_new_with_default(vm)
        });
        view.handle_event(cx, &Event::Startup, &mut Scope::empty());
        view.set_workbook(cx, Workbook::default());
        view
    }

    #[test]
    fn print_opens_the_sheet_with_the_paper_the_columns_need() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = test_view(&mut cx);
        view.wb.set_input((0, 0), "first");
        let request = view.print_request();
        assert_eq!(request.title, "Sheet1");
        assert_eq!(request.orientation, print::Orientation::Portrait);
        assert_eq!(request.papers, [print::PaperSize::A4, print::PaperSize::Letter]);
        assert!(!request.host_saves);
        view.wb.set_input((0, 12), "far");
        assert_eq!(view.print_request().orientation, print::Orientation::Landscape);

        let sheet = view.view.print_sheet(&cx, ids!(print_sheet));
        sheet.borrow_mut().unwrap().set_backend(Box::new(makepad_print_ui::controls::NoPrinters));
        let key = Event::KeyDown(KeyEvent {
            key_code: KeyCode::KeyP,
            modifiers: KeyModifiers { logo: cfg!(target_vendor = "apple"), control: !cfg!(target_vendor = "apple"), ..Default::default() },
            is_repeat: false,
            time: 0.0,
        });
        view.handle_event(&mut cx, &key, &mut Scope::empty());
        assert!(sheet.is_open());
    }

    #[test]
    fn pdf_export_renders_the_live_edit_and_goes_to_storage() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = test_view(&mut cx);
        view.set_storage(cx.storage("sheets"));
        view.wb.set_input((0, 0), "first");
        assert_eq!(view.pdf_name(), "Sheet1.pdf");
        view.document.path = Some("books/budget.xlsx".into());
        assert_eq!(view.pdf_name(), "budget.pdf");
        view.wb.add_sheet();
        assert_eq!(view.pdf_name(), "budget - Sheet2.pdf");

        let pdf = docs::Pdf { book: view.wb.snapshot(), options: Default::default(), path: "out.pdf".into(), storage: true };
        let docs::Reply::PdfRendered(key, bytes) = docs::Job::Pdf(Box::new(pdf)).run().unwrap() else { panic!() };
        assert!(bytes.starts_with(b"%PDF-"));
        view.finish(&mut cx, Ok(docs::Reply::PdfRendered(key, bytes)));
        assert!(matches!(&view.document.storage, Some((_, StorageOperation::ExportPdf(key))) if key == "out.pdf"));
    }

    #[test]
    fn editor_draft_survives_virtualization_and_commits_on_tab_save_or_blur() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = test_view(&mut cx);
        let size = dvec2(1000.0, 600.0);
        draw_at(&mut cx, &mut view, size);
        view.start_edit(&mut cx, (0, 0), Some("first".into()));
        draw_at(&mut cx, &mut view, size);
        let grid = view.grid(&cx);
        let (_, editor) = grid.get_item(0, 0).unwrap();
        let actions = cx.capture_actions(|cx| {
            cx.group_widget_actions(grid.widget_uid(), editor.widget_uid(), |cx| {
                cx.widget_action(editor.widget_uid(), TextInputAction::Changed("typed".into()));
            });
        });
        view.handle_event(&mut cx, &Event::Actions(actions), &mut Scope::empty());
        grid.set_scroll(&mut cx, dvec2(0.0, 3000.0));
        draw_at(&mut cx, &mut view, size);
        assert!(view.editing.is_none());
        assert_eq!(view.wb.sheet().input((0, 0)), "typed");

        view.wb.add_sheet();
        view.start_edit(&mut cx, (3, 1), Some("unmounted".into()));
        view.select_sheet(&mut cx, 0);
        assert_eq!(view.wb.sheets[1].input((3, 1)), "unmounted");
        assert_eq!(view.wb.sheet().input((3, 1)), "");
        let bar = view.view.text_input(&cx, ids!(formula_input));
        let changed = cx.capture_actions(|cx| cx.widget_action(bar.widget_uid(), TextInputAction::Changed("=1+2".into())));
        view.handle_event(&mut cx, &Event::Actions(changed), &mut Scope::empty());
        let pos = view.active(&cx);
        view.save_csv(&mut cx);
        assert_eq!(view.save_snapshot("test.xlsx".into()).book.sheet().value(pos), Value::Num(3.0));
        let changed = cx.capture_actions(|cx| cx.widget_action(bar.widget_uid(), TextInputAction::Changed("blur".into())));
        view.handle_event(&mut cx, &Event::Actions(changed), &mut Scope::empty());
        let blur = cx.capture_actions(|cx| cx.widget_action(bar.widget_uid(), TextInputAction::KeyFocusLost));
        view.handle_event(&mut cx, &Event::Actions(blur), &mut Scope::empty());
        assert_eq!(view.wb.sheet().input(pos), "blur");
        view.start_edit(&mut cx, pos, Some("discard".into()));
        view.cancel_edit(&mut cx);
        assert_eq!(view.wb.sheet().input(pos), "blur");
        view.start_edit(&mut cx, pos, Some("closing".into()));
        assert!(!view.request_close(&mut cx));
        assert_eq!(view.wb.sheet().input(pos), "closing");
    }

    #[test]
    fn text_undo_stays_with_the_focused_formula_editor() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = test_view(&mut cx);
        view.wb.set_input((5, 5), "unrelated");
        draw_at(&mut cx, &mut view, dvec2(1000.0, 600.0));
        let bar = view.view.text_input(&cx, ids!(formula_input));
        bar.take_key_focus(&mut cx);
        cx.widget_action(bar.widget_uid(), TextInputAction::KeyFocus);
        cx.handle_actions();
        let mut dispatch = |event: Event| {
            let actions = cx.capture_actions(|cx| view.handle_event(cx, &event, &mut Scope::empty()));
            view.handle_event(&mut cx, &Event::Actions(actions), &mut Scope::empty());
        };
        for text in ["hello", " world"] {
            dispatch(Event::TextInput(TextInputEvent { input: text.into(), was_paste: true, ..Default::default() }));
        }
        assert_eq!(bar.text(), "hello world");
        for key_code in [KeyCode::KeyZ, KeyCode::KeyB, KeyCode::KeyC, KeyCode::KeyV] {
            dispatch(Event::KeyDown(KeyEvent {
                key_code, modifiers: KeyModifiers { logo: true, control: true, ..Default::default() },
                ..Default::default()
            }));
        }
        assert_eq!(bar.text(), "hello");
        assert_eq!(view.wb.sheet().input((5, 5)), "unrelated");
        assert!(!view.wb.sheet().format((0, 0)).bold);
        assert!(view.clipboard.is_none());
    }

    #[test]
    fn copy_header_selection_and_paste_past_the_original_grid() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = test_view(&mut cx);
        view.wb.set_input((0, 0), "start");
        view.wb.set_input((501, 0), "last");
        let grid = view.grid(&cx);
        grid.set_selection(&mut cx, Some(GridSelection {
            kind: GridSelectKind::Cols, anchor: (0, 0), head: (0, 0),
        }));
        view.sync_selection(&mut cx);
        assert!(view.clipboard.is_none());
        let request = TextClipboardEvent::default();
        view.copy_selection(&mut cx, Some(&request));
        let text = request.response.borrow().clone().unwrap();
        assert_eq!(text.lines().count(), 502);
        assert!(text.ends_with("last\n"));
        grid.set_selection(&mut cx, Some(GridSelection::single(0, 63)));
        view.paste_clipboard(&mut cx, "a\tb\tc");
        assert_eq!(view.selection_rect(&cx), ((0, 63), (0, 65)));
        assert_eq!(view.wb.sheet().input((0, 65)), "c");
        view.wb.set_input((200_000, 204), "far");
        draw_at(&mut cx, &mut view, dvec2(1000.0, 600.0));
        assert!(view.grid_rows() > 200_000 && view.grid_cols() > 204);
        assert!(view.cell_rects.len() < 500);
        grid.set_selection(&mut cx, Some(GridSelection {
            kind: GridSelectKind::Rows, anchor: (200_000, 0), head: (200_000, 0),
        }));
        view.copy_selection(&mut cx, Some(&request));
        let text = request.response.borrow().clone().unwrap();
        assert_eq!(sheet::parse_tsv(&text)[0][204], "far");
    }

    #[test]
    fn ninth_tab_and_column_resize_follow_undo_and_redo() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut view = test_view(&mut cx);
        let click = |cx: &mut Cx, view: &mut MpSheets, id: &[LiveId]| {
            let uid = view.view.button(cx, id).widget_uid();
            let actions = cx.capture_actions(|cx| cx.widget_action(uid, ButtonAction::Clicked(Default::default())));
            view.handle_event(cx, &Event::Actions(actions), &mut Scope::empty());
        };
        for _ in 1..=8 {
            click(&mut cx, &mut view, ids!(add_tab));
        }
        let strip = view.view.portal_list(&cx, ids!(tab_strip));
        draw_at(&mut cx, &mut view, dvec2(402.0, 794.0));
        draw_at(&mut cx, &mut view, dvec2(402.0, 794.0));
        assert!(strip.first_id() > 0);
        assert_eq!(strip.get_item(8).unwrap().1.text(), "Sheet9");
        click(&mut cx, &mut view, ids!(prev_tabs));
        assert_eq!(view.wb.active, 7);
        click(&mut cx, &mut view, ids!(next_tabs));
        assert_eq!(view.wb.active, 8);
        let grid = view.grid(&cx);
        grid.set_selection(&mut cx, Some(GridSelection::single(3, 2)));
        let actions = cx.capture_actions(|cx| cx.widget_action(grid.widget_uid(),
            DataGridAction::ColumnResized { col: 2, display_col: 2, width: 140.0 }));
        view.handle_event(&mut cx, &Event::Actions(actions), &mut Scope::empty());
        view.select_sheet(&mut cx, 0);
        view.undo(&mut cx);
        assert_eq!(view.active(&cx), (3, 2));
        assert!(!view.wb.sheet().col_widths.contains_key(&2));
        view.redo(&mut cx);
        assert_eq!(view.wb.sheet().col_widths[&2], 140.0);
        view.delete_sheet(&mut cx);
        assert_eq!(view.wb.sheets.len(), 9);
        click(&mut cx, &mut view, ids!(decision_confirm));
        assert_eq!(view.wb.sheets.len(), 8);
        view.undo(&mut cx);
        assert_eq!(view.wb.active, 8);
        assert_eq!(view.active(&cx), (3, 2));
    }

    #[test]
    fn storage_stat_and_save_completion_stay_bound_to_the_original_document() {
        use makepad_widgets::makepad_platform::storage::StorageOp;

        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut view = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::theme::install(vm);
            script_mod(vm);
            MpSheets::script_new_with_default(vm)
        });
        let mut book = Workbook::default();
        book.set_input((0, 0), "first");
        book.add_sheet();
        book.set_input((0, 0), "second");
        view.install_document(&mut cx, docs::Document::Workbook(book, Default::default()), "source.xlsx");
        assert_eq!(view.wb.active, 1);
        let save = view.save_snapshot("values.tsv".into());
        let request_id = StorageRequestId(17);
        view.document.storage = Some((request_id, StorageOperation::Check(save)));
        view.select_sheet(&mut cx, 0);
        view.on_storage(&mut cx, &[StorageResponse {
            request_id,
            namespace: "sheets".into(),
            op: StorageOp::Stat,
            result: Ok(StorageResult::Stat(None)),
        }]);
        let prompt = view.document.prompt.take().unwrap();
        assert!(prompt.message.contains("Sheet2"));
        let DocumentAction::Write(save) = prompt.action else { panic!() };
        let docs::Reply::Encoded(target, outcome, bytes) = docs::Job::Encode(save).run().unwrap() else { panic!() };
        assert_eq!(bytes, b"second\n");
        assert_eq!(outcome, docs::SaveOutcome::Export);
        view.wb.set_input((0, 0), "newer");
        view.modified(&mut cx);
        view.finish(&mut cx, Ok(docs::Reply::Saved(target, outcome)));
        assert!(view.document.dirty());
        assert_eq!(view.document.path.as_deref(), Some("source.xlsx"));
        assert_eq!(view.wb.sheet().file.as_deref(), Some("source.xlsx"));
        view.new_sheet_doc(&mut cx);
        assert!(matches!(view.document.prompt.take().unwrap().action, DocumentAction::New));
        view.open_path(&mut cx, "replacement.xlsx");
        assert!(matches!(view.document.prompt.take().unwrap().action, DocumentAction::Open(_)));
        assert!(!view.request_close(&mut cx));
        assert!(matches!(view.document.prompt.take().unwrap().action, DocumentAction::Close));
        assert_eq!(view.wb.sheet().input((0, 0)), "newer");

        let old = view.document.version;
        view.set_workbook(&mut cx, Workbook::default());
        view.modified(&mut cx);
        assert_eq!(view.document.version.revision, old.revision);
        assert_ne!(view.document.version.id, old.id);
        let target = docs::Target { version: old, path: "old.xlsx".into() };
        view.finish(&mut cx, Ok(docs::Reply::Saved(target, docs::SaveOutcome::Document)));
        assert!(view.document.dirty());
        assert!(view.document.path.is_none());
    }
}
