//! Virtualized folder views over one path-based selection.
//!
//! Selection is held as a set of **paths**, not indices. That is what lets a
//! re-sort, a re-listing, a rename or a folder expanding under the cursor
//! leave the selection exactly where the user put it — an index-based
//! selection silently moves to whatever file slid into that slot.

use makepad_widgets::*;
use makepad_file_preview::{QuickLookPaneWidgetExt, QuickLookAction};
use makepad_widgets::makepad_draw::text::selection::{Cursor, Selection};

mod browser;
use browser::Miller;
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle};

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate::{
    model::{format_size, FileEntry, SortKey, SortSpec},
    theme::Palette,
    thumbs::{clear_thumb, fill_thumb, Thumbs},
};
use makepad_diskmap::{DiskMapAction, DiskMapRef, DiskMapWidgetExt};

/// Cells in a grid row. The row template carries this many; the ones past the
/// column count for the current width are hidden, and hidden views take no
/// layout, so the visible cells always split the width evenly.
pub const GRID_MAX_COLUMNS: usize = 12;
/// Width the auto-fitted Name column leaves for the vertical scroll bar, so
/// the last column's text never ends up underneath it.
const SCROLL_BAR_ALLOWANCE: f64 = 16.0;
/// One indent step of the List view's folder tree, in points.
const INDENT_STEP: f64 = 15.0;

/// The four icon sizes Cmd+plus and Cmd+minus cycle: (tile width, row height,
/// thumbnail height). The name always gets its two lines under the picture, so
/// only the picture grows.
pub const ZOOM_LEVELS: [(f64, f64, f64); 4] = [
    (102.0, 100.0, 38.0),
    (132.0, 128.0, 56.0),
    (176.0, 168.0, 90.0),
    (236.0, 220.0, 140.0),
];
/// The size a window opens at — the one round two shipped.
pub const DEFAULT_ZOOM: usize = 1;

/// The columns a fresh window shows. Created and Permissions are off until
/// the user picks them out of the column menu.
pub const DEFAULT_COLUMNS: [SortKey; 4] = [
    SortKey::Name,
    SortKey::Modified,
    SortKey::Size,
    SortKey::Kind,
];

/// The Trash listing's columns, whatever the user picked elsewhere.
pub const TRASH_COLUMNS: [SortKey; 5] = [
    SortKey::Name,
    SortKey::OriginalLocation,
    SortKey::Deleted,
    SortKey::Size,
    SortKey::Kind,
];

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let FileTile = View{
        width: Fill
        height: Fill
        flow: Overlay
        cursor: MouseCursor.Hand
        tile_sel := RoundedView{
            visible: false
            width: Fill
            height: Fill
            draw_bg +: {color: mod.mpf.sel_soft border_radius: 10.0}
        }
        tile_body := View{
            width: Fill
            height: Fill
            flow: Down
            spacing: 6
            padding: Inset{left: 4 right: 4 top: 10 bottom: 6}
            align: Align{x: 0.5 y: 0.0}
            tile_thumb := MpfThumb{
                width: Fill
                height: 56
            }
            tile_name_slot := View{
                width: Fill
                // Two lines at this size need 40pt; 34 clipped the descenders
                // of the second one.
                height: 40
                flow: Overlay
                name_sel := RoundedView{
                    visible: false
                    width: Fill height: 36
                    draw_bg +: {color: mod.mpf.choice border_radius: 6.0}
                }
                tile_name := Label{
                    width: Fill
                    height: Fill
                    align: Align{x: 0.5 y: 0.5}
                    max_lines: 2
                    text_overflow: TextOverflow.Ellipsis
                    draw_text +: {
                        color: mod.theme.color_text
                        text_style: theme.font_regular{font_size: 9.5}
                    }
                }
                // The inline editor sits in a View of its own because only
                // View, Label, Image and Button carry `visible`.
                tile_edit_box := View{
                    visible: false
                    width: Fill
                    height: 22
                    tile_edit := MpfInput{}
                }
            }
        }
    }

    let CompactRow = View{
        width: Fill
        height: 26
        flow: Overlay
        cursor: MouseCursor.Hand
        row_sel := RoundedView{
            visible: false
            width: Fill
            height: Fill
            draw_bg +: {color: mod.mpf.choice border_radius: 6.0}
        }
        row_body := View{
            width: Fill
            height: Fill
            flow: Right
            spacing: 9
            // The right padding clears the scroll bar so the size column's
            // last glyph is not clipped against it.
            padding: Inset{left: 16 right: 24}
            align: Align{y: 0.5}
            row_thumb := MpfThumb{
                width: 18
                height: 18
                img +: {width: 18 height: 18}
            }
            row_name_slot := View{
                width: Fill
                height: Fill
                flow: Overlay
                align: Align{y: 0.5}
                row_name := Label{
                    width: Fill
                    max_lines: 1
                    text_overflow: TextOverflow.Ellipsis
                    draw_text +: {
                        color: mod.theme.color_text
                        text_style: theme.font_regular{font_size: 9.5}
                    }
                }
                row_edit_box := View{
                    visible: false
                    width: Fill
                    height: 22
                    row_edit := MpfInput{}
                }
            }
            // The size right-aligns inside its own box: a Label's own align
            // does not push its ink to the box edge, and text that runs on
            // ends up under the scroll bar.
            row_size_box := View{
                width: 96
                height: Fill
                align: Align{x: 1.0 y: 0.5}
                row_size := Label{
                    draw_text +: {
                        color: mod.mpf.fg_dim
                        text_style: theme.font_regular{font_size: 9.0}
                    }
                }
            }
        }
    }

    mod.widgets.FileContentsBase = #(FileContents::register_widget(vm))
    mod.widgets.FileContents = set_type_default() do mod.widgets.FileContentsBase{
        width: Fill
        height: Fill

        selection_pill +: {
            color: mod.mpf.choice
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(3.0, 1.0, self.rect_size.x - 6.0, self.rect_size.y - 2.0, 6.0)
                sdf.fill(self.color)
                return sdf.result
            }
        }
        drag_chip: DragChip{}
        icons_page := View{
            width: Fill
            height: Fill
            icons_list := PortalList{
                width: Fill
                height: Fill
                scroll_bar: ScrollBar{}
                GridRow := View{
                    width: Fill
                    height: 128
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 4
                    padding: Inset{left: 12 right: 12}
                    c0 := FileTile{}
                    c1 := FileTile{}
                    c2 := FileTile{}
                    c3 := FileTile{}
                    c4 := FileTile{}
                    c5 := FileTile{}
                    c6 := FileTile{}
                    c7 := FileTile{}
                    c8 := FileTile{}
                    c9 := FileTile{}
                    c10 := FileTile{}
                    c11 := FileTile{}
                }
            }
        }

        list_page := View{
            visible: false
            width: Fill
            height: Fill
            list_grid := DataGrid{
                width: Fill
                height: Fill
                rows: 0
                cols: 4
                show_row_headers: false
                zebra_stripes: true
                allow_col_resize: true
                allow_col_reorder: false
                default_row_height: 28.0
                col_header_height: 30.0
                cell_pad_x: 12.0
                color_bg: mod.mpf.canvas
                color_cell: mod.mpf.canvas
                color_cell_alt: mod.mpf.stripe
                color_text: mod.theme.color_text
                color_header: mod.mpf.stripe
                color_header_active: mod.mpf.hover
                color_header_text: mod.mpf.fg_dim
                color_selection: mod.mpf.sel_soft
                color_selection_border: mod.theme.color_focus
                color_drag_marker: mod.theme.color_focus
                color_resize_guide: mod.theme.color_bevel_outset_2
                draw_cell +: {
                    border_color: uniform(mod.mpf.canvas)
                    border_size: uniform(0.0)
                }
                draw_text +: {
                    color: mod.theme.color_text
                    text_style: theme.font_regular{font_size: 9.5}
                }
                draw_text_bold +: {
                    color: mod.mpf.fg_dim
                    text_style: theme.font_bold{font_size: 9.0}
                }
                NameCell := View{
                    width: Fill
                    height: Fill
                    flow: Right
                    spacing: 7
                    padding: Inset{left: 6 right: 6}
                    align: Align{y: 0.5}
                    // The tree indent: a spacer whose width is the row's depth.
                    cell_indent := View{
                        width: 0
                        height: 1
                    }
                    // The disclosure triangle. A folder that can be opened
                    // shows one; everything else shows an empty box of the
                    // same width so the names still line up.
                    // The triangle is an icon, not a character: ▸ and ▾ are
                    // not in the UI font and came out as empty .notdef boxes.
                    cell_twist := View{
                        width: 13
                        height: Fill
                        flow: Overlay
                        align: Align{x: 0.5 y: 0.5}
                        cursor: MouseCursor.Hand
                        twist_closed := View{
                            visible: false
                            width: Fill
                            height: Fill
                            align: Align{x: 0.5 y: 0.5}
                            Icon{
                                icon_walk: Walk{width: 7 height: 7}
                                draw_icon +: {
                                    svg: crate_resource("self://resources/icons/twist-right.svg")
                                    color: mod.mpf.fg_dim
                                }
                            }
                        }
                        twist_open := View{
                            visible: false
                            width: Fill
                            height: Fill
                            align: Align{x: 0.5 y: 0.5}
                            Icon{
                                icon_walk: Walk{width: 7 height: 7}
                                draw_icon +: {
                                    svg: crate_resource("self://resources/icons/twist-down.svg")
                                    color: mod.theme.color_text
                                }
                            }
                        }
                    }
                    cell_thumb := MpfThumb{
                        width: 18
                        height: 18
                        img +: {width: 18 height: 18}
                    }
                    cell_name_slot := View{
                        width: Fill
                        height: Fill
                        flow: Overlay
                        align: Align{y: 0.5}
                        cell_name := Label{
                            width: Fill
                            max_lines: 1
                            text_overflow: TextOverflow.Ellipsis
                            draw_text +: {
                                color: mod.theme.color_text
                                text_style: theme.font_regular{font_size: 9.5}
                            }
                        }
                        cell_edit_box := View{
                            visible: false
                            width: Fill
                            height: 22
                            cell_edit := MpfInput{}
                        }
                    }
                }
            }
        }

        columns_page := View{
            visible: false
            width: Fill height: Fill
            flow: Right align: Align{y: 0.5}
            miller := PortalList{
                width: Fill height: Fill
                flow: Right align: Align{y: 0.5}
                Column := View{
                    width: 236 height: Fill
                    flow: Right align: Align{y: 0.5}
                    padding: Inset{left: 5} spacing: 5
                    rows := PortalList{
                        width: Fill height: Fill
                        Item := CompactRow{
                            height: 30
                            row_body +: {
                                padding: Inset{left: 8 right: 10}
                                spacing: 6
                                row_size_box +: {visible: false}
                                next_folder := Icon{
                                    icon_walk: Walk{width: 7 height: 9}
                                    draw_icon +: {
                                        svg: crate_resource("self://resources/icons/twist-right.svg")
                                        color: mod.mpf.fg_dim
                                    }
                                }
                            }
                        }
                    }
                    SolidView{width: 1 height: Fill draw_bg +: {color: mod.mpf.stripe}}
                }
            }
            column_inspector := View{
                width: Fill height: Fill
                padding: Inset{left: 10 right: 10 top: 10 bottom: 10}
                column_demo := MpfThumb{
                    width: Fill height: Fill visible: false
                    img +: {width: 130 height: 110}
                }
                column_preview := QuickLookPane{
                    enable_playback: false
                    glass +: {header +: {
                        open_file +: {visible: false}
                        close_file +: {visible: false}
                    }}
                }
            }
        }

        gallery_page := View{
            visible: false
            width: Fill height: Fill flow: Down
            padding: Inset{top: 12 left: 12 right: 12 bottom: 6}
            spacing: 10
            gallery_stage := View{
                width: Fill height: Fill flow: Right align: Align{y: 0.5}
                spacing: 12
                gallery_demo := MpfThumb{
                    width: Fill height: Fill visible: false
                    img +: {width: 180 height: 150}
                }
                gallery_preview := QuickLookPane{
                    enable_playback: false
                    glass +: {header +: {close_file +: {visible: false}}}
                }
                summary := View{
                    width: 190 height: Fill flow: Down
                    padding: Inset{left: 6 right: 8 top: 24}
                    spacing: 10
                    gallery_name := Label{
                        width: Fill max_lines: 3 text_overflow: TextOverflow.Ellipsis
                        draw_text +: {color: theme.color_text text_style: theme.font_bold{font_size: 12}}
                    }
                    gallery_kind := Label{width: Fill draw_text +: {color: mod.mpf.fg_dim}}
                    SolidView{width: Fill height: 1 draw_bg +: {color: mod.mpf.stripe}}
                    gallery_size := Label{width: Fill draw_text +: {color: theme.color_text}}
                    gallery_date := Label{width: Fill draw_text +: {color: mod.mpf.fg_dim}}
                }
            }
            filmstrip := PortalList{
                width: Fill height: 122
                flow: Right align: Align{y: 0.5}
                use_vertical_finger_scroll: true
                Frame := FileTile{width: 116 height: 118 margin: Inset{left: 3 right: 3}}
            }
        }

        compact_page := View{
            visible: false
            width: Fill
            height: Fill
            compact_list := PortalList{
                width: Fill
                height: Fill
                scroll_bar: ScrollBar{}
                CompactRow := CompactRow{}
            }
        }

        treemap_page := View{
            visible: false
            width: Fill
            height: Fill
            treemap := DiskMap{
                draw_bg +: {color: mod.mpf.canvas}
                draw_text +: {color: mod.theme.color_text}
                draw_bold +: {color: mod.theme.color_text_hover}
            }
        }
    }
}

/// The ways to look at a folder. Treemap is one scan drawn flat (2D),
/// extruded (2.5D) or in perspective — the toolbar picks which, and the
/// scan, camera and pick are shared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Icons,
    List,
    Compact,
    Columns,
    Gallery,
    Treemap,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Icons => "Icons",
            ViewMode::List => "List",
            ViewMode::Compact => "Compact",
            ViewMode::Columns => "Columns",
            ViewMode::Gallery => "Gallery",
            ViewMode::Treemap => "Disk Map",
        }
    }

    /// Whether this mode shows the treemap page, whatever the projection.
    pub fn is_treemap(self) -> bool {
        matches!(self, ViewMode::Treemap)
    }
}

/// One line of the display list: an entry, and where it sits in the List
/// view's folder tree.
#[derive(Clone, Debug)]
pub struct Row {
    pub entry: FileEntry,
    /// 0 for the folder's own entries, 1 for the children of an expanded
    /// folder, and so on. Only the List view draws it.
    pub depth: usize,
    /// True when this folder can be opened in place — a folder, in the List
    /// view, that we have not found to be empty.
    pub expandable: bool,
    pub expanded: bool,
}

/// What a click in the body means to the app.
#[derive(Clone, Debug)]
pub enum FileContentsAction {
    Open(FileEntry),
    Selected(FileEntry),
    /// A column header was clicked; the listing is re-ordered.
    Sorted,
    /// The view changed what it is saying about itself and the status line
    /// should ask it again — the treemap picking something the listing does
    /// not hold, which is most of the map.
    Restated,
    /// The inline editor was confirmed: `path` should become `name`.
    Renamed(PathBuf, String),
    /// The inline editor was dismissed with nothing changed.
    RenameCancelled,
    /// A folder in List or Columns needs an asynchronous listing.
    NeedChildren(PathBuf),
    /// The map's filter chip was clicked away; the filter controls should
    /// show themselves cleared.
    MapFilterCleared,
    /// A secondary press: open the context menu at `at`, for `entry` when the
    /// press landed on one and for the folder itself when it landed on the
    /// empty space.
    Context {
        at: DVec2,
        entry: Option<FileEntry>,
    },
}

/// Where one row was drawn this frame.
#[derive(Clone, Copy, Debug)]
pub struct HitRect {
    pub position: usize,
    area: Area,
    uid: WidgetUid,
}

/// A secondary press, resolved against what was drawn.
#[derive(Clone, Debug)]
pub struct ContextHit {
    pub at: DVec2,
    pub position: Option<usize>,
    /// The target when it is not in the current listing at all — a file the
    /// treemap found several folders down. The menu acts on it exactly as it
    /// acts on a row, because it is exactly as real a file.
    pub off_list: Option<FileEntry>,
}

/// The colors the body sets from Rust. Everything else comes straight from
/// `mod.theme`; only the fast text-cell path needs a `Vec4f` in hand.
#[derive(Clone, Copy, Default)]
pub struct Colors {
    pub dim: Vec4f,
    pub selection: Vec4f,
}

/// A press the body wants the shell to look at. It carries nothing: its only
/// job is to make sure an `Actions` event happens at all, because a secondary
/// press that no widget claims produces no actions of its own and the shell's
/// action handler would never run.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ContentsPing {
    #[default]
    Ping,
}

#[derive(Script, Widget)]
pub struct FileContents {
    #[deref]
    view: View,
    /// The current folder's own entries, as the worker read them.
    #[rust]
    entries: Vec<FileEntry>,
    /// Children of folders the List view has expanded, keyed by folder.
    #[rust]
    children: HashMap<PathBuf, Vec<FileEntry>>,
    #[rust]
    expanded: HashSet<PathBuf>,
    /// Folders whose children have been asked for but not yet delivered.
    #[rust]
    pending: HashSet<PathBuf>,
    /// The display list every view walks: filtered, sorted, and — in the List
    /// view — flattened out of the expanded tree.
    #[rust]
    rows: Vec<Row>,
    #[rust]
    filter: String,
    #[rust]
    sort: SortSpec,
    /// The selection, by path so it survives everything that renumbers rows.
    #[rust]
    selected: HashSet<PathBuf>,
    /// The last path the user landed on: the one Space previews, Cmd+I
    /// describes, and Shift+click extends from.
    #[rust]
    anchor: Option<PathBuf>,
    /// An exact hint for repeated arrow keys. The path remains authoritative
    /// after a reorder, listing change or branch replacement.
    #[rust]
    anchor_index: usize,
    #[rust]
    pending_selection: Option<FileEntry>,
    /// A Storage selection can be below the folder listing. Keep its entry
    /// with the selection so Preview and Get Info act on the clicked file.
    #[rust]
    map_entry: Option<FileEntry>,
    #[rust]
    map_entry_pending: Option<PathBuf>,
    #[rust]
    map_entry_job: Option<(PathBuf, TaskHandle<Option<FileEntry>>)>,
    #[rust]
    map_entry_queue_full: bool,
    #[rust]
    mode: ViewMode,
    /// Tiles per row in the icons view, from the current width.
    #[rust]
    grid_columns: usize,
    #[rust]
    last_width: f64,
    #[rust]
    colors: Colors,
    #[rust]
    thumbs: Thumbs,
    #[rust]
    grid_ready: bool,
    /// Set once the user drags a column divider: from then on the widths are
    /// theirs for the rest of the session and the Name column stops
    /// auto-fitting to the window.
    #[rust]
    columns_user_sized: bool,
    /// The columns the list view shows, in order. Name always leads; the
    /// rest are the user's to pick.
    #[rust]
    columns: Vec<SortKey>,
    #[rust]
    trash_columns: bool,
    /// The window width the Name column was last fitted to. Re-fitting only
    /// when this changes is what lets a column drag stick: fitting every
    /// frame would pull the width back under the user's hand.
    #[rust]
    fitted_width: f64,
    /// The icon size, an index into [`ZOOM_LEVELS`].
    #[rust]
    zoom: usize,
    /// The phone layout: 14/20 names in a 40 pt two-line slot, 8 pt below
    /// the picture.
    #[rust]
    phone: bool,
    /// The file being renamed in place, if any.
    #[rust]
    renaming: Option<PathBuf>,
    /// The editor cannot take key focus until it has been drawn once and has
    /// an area to focus; this is the frame after.
    #[rust]
    rename_focus: NextFrame,
    /// The file whose editor has already been filled with its current name.
    /// Filling it every frame would erase what the user is typing.
    #[rust]
    rename_seeded: Option<PathBuf>,
    #[live]
    selection_pill: DrawColor,
    #[live]
    drag_chip: ScriptObjectRef,
    #[rust]
    drag_origin: Option<(DVec2, PathBuf)>,
    #[rust]
    drop_folder: Option<PathBuf>,
    #[rust]
    miller: Miller,
    #[rust]
    preview_path: Option<PathBuf>,
    #[rust]
    pending_menu: Option<(PathBuf, DVec2)>,
    #[rust]
    text_color: Vec4f,
    /// The screen rectangle of every row drawn this frame, by display
    /// position. A context menu has to know what is under the pointer even
    /// though the widget under it swallowed the press, so the answer comes
    /// from geometry the drawing already knows.
    #[rust]
    hit_rects: Vec<HitRect>,
    /// A secondary press waiting to be reported to the shell.
    #[rust]
    pending_context: Option<ContextHit>,
}

impl ScriptHook for FileContents {
    fn on_after_apply(&mut self, vm: &mut ScriptVm, _apply: &Apply, _scope: &mut Scope, _value: ScriptValue) {
        self.text_color = theme_tokens::color(vm, "color_text").expect("system text role");
        let palette = Palette::for_vm(vm);
        self.colors = Colors {
            dim: palette.metadata(),
            selection: palette.choice(),
        };
    }
}

impl FileContents {
    // -------------------------------------------------------------- model

    pub fn set_entries(&mut self, cx: &mut Cx, entries: Vec<FileEntry>) {
        self.cancel_rename(cx);
        self.thumbs.cancel();
        self.miller = Miller::default();
        self.view.portal_list(cx, ids!(filmstrip)).set_first_id_and_scroll(0, 0.);
        self.view.portal_list(cx, ids!(miller)).set_first_id_and_scroll(0, 0.);
        self.drag_origin = None;
        self.pending_menu = None;
        self.pending_selection = None;
        self.preview_path = None;
        self.clear_panes(cx);
        self.entries = entries;
        // A new listing is a new folder: nothing it expanded still applies.
        self.children.clear();
        self.expanded.clear();
        self.pending.clear();
        self.selected.clear();
        self.anchor = None;
        self.reorder(cx);
    }

    /// Deliver the children of a folder the List tree expanded.
    pub fn set_children(&mut self, cx: &mut Cx, folder: &Path, entries: Vec<FileEntry>) {
        self.pending.remove(folder);
        if self.mode == ViewMode::Columns && !self.miller.folders.iter().any(|p| p == folder) {
            return;
        }
        self.children.insert(folder.to_path_buf(), entries);
        if self.mode == ViewMode::Columns {
            self.fill_column(cx, folder);
        } else {
            self.reorder(cx);
        }
    }

    pub fn set_filter(&mut self, cx: &mut Cx, filter: String) {
        self.filter = filter;
        self.reorder(cx);
    }

    pub fn sort(&self) -> SortSpec {
        self.sort
    }

    pub fn set_sort(&mut self, cx: &mut Cx, sort: SortSpec) {
        self.sort = sort;
        self.reorder(cx);
    }

    pub fn zoom(&self) -> usize {
        self.zoom
    }

    /// Step the icon size. Returns the tile width now in force, for the
    /// status line.
    pub fn set_zoom(&mut self, cx: &mut Cx, zoom: usize) -> f64 {
        self.zoom = zoom.min(ZOOM_LEVELS.len() - 1);
        self.view.redraw(cx);
        ZOOM_LEVELS[self.zoom].0
    }

    /// Switch the tiles between the phone's type and spacing and the desk's.
    pub fn set_phone(&mut self, cx: &mut Cx, phone: bool) {
        if self.phone != phone {
            self.phone = phone;
            self.view.redraw(cx);
        }
    }

    /// Rebuild the display order from the filter, the sort and the expansions.
    fn reorder(&mut self, cx: &mut Cx) {
        let needle = self.filter.to_lowercase();
        let mut rows = Vec::with_capacity(self.entries.len());
        let tree = self.mode == ViewMode::List;
        self.push_rows(&self.entries, 0, &needle, tree, &mut rows);
        let moved = rows.len() < self.rows.len() || rows.iter().zip(&self.rows)
            .any(|(new, old)| old.entry.path != new.entry.path || old.depth != new.depth);
        if moved { self.view.data_grid(cx, ids!(list_grid)).rows_moved(cx); }
        self.rows = rows;
        if self.mode == ViewMode::Columns {
            self.miller.rebuild(&mut self.rows, &self.children, self.sort);
        }
        self.select_browser_default();
        self.sync_selection(cx);
        self.view.redraw(cx);
    }

    fn select_browser_default(&mut self) {
        if matches!(self.mode, ViewMode::Columns | ViewMode::Gallery) && self.anchor_position().is_none() {
            self.selected.clear();
            self.anchor = self.rows.first().map(|row| row.entry.path.clone());
            if let Some(path) = self.anchor.as_ref() { self.selected.insert(path.clone()); }
        }
    }

    /// Append one level of the tree, sorted, then recurse into whatever of it
    /// is expanded.
    fn push_rows(
        &self,
        entries: &[FileEntry],
        depth: usize,
        needle: &str,
        tree: bool,
        out: &mut Vec<Row>,
    ) {
        let mut order: Vec<usize> = (0..entries.len())
            .filter(|i| {
                // A filter only ever hides entries at the top level: hiding a
                // child would leave its parent claiming to be open onto
                // nothing.
                depth > 0 || needle.is_empty() || entries[*i].name.to_lowercase().contains(needle)
            })
            .collect();
        crate::model::sort_indices(entries, &mut order, self.sort);
        for index in order {
            let entry = &entries[index];
            let expanded = self.expanded.contains(&entry.path);
            let expandable = tree && entry.is_dir && entry.child_count.unwrap_or(1) > 0;
            out.push(Row {
                depth,
                expandable,
                expanded: expanded && expandable,
                entry: entry.clone(),
            });
            if !expanded || !expandable {
                continue;
            }
            if let Some(children) = self.children.get(&entry.path) {
                self.push_rows(children, depth + 1, needle, tree, out);
            }
        }
    }

    pub fn set_mode(&mut self, cx: &mut Cx, mode: ViewMode) {
        let previous = self.mode;
        self.cancel_rename(cx);
        if previous != mode {
            self.preview_path = None;
            self.clear_panes(cx);
            self.miller = Miller::default();
        }
        self.mode = mode;
        self.view
            .view(cx, ids!(icons_page))
            .set_visible(cx, mode == ViewMode::Icons);
        self.view
            .view(cx, ids!(list_page))
            .set_visible(cx, mode == ViewMode::List);
        self.view
            .view(cx, ids!(compact_page))
            .set_visible(cx, mode == ViewMode::Compact);
        self.view
            .view(cx, ids!(treemap_page))
            .set_visible(cx, mode.is_treemap());
        self.view.view(cx, ids!(columns_page)).set_visible(cx, mode == ViewMode::Columns);
        self.view.view(cx, ids!(gallery_page)).set_visible(cx, mode == ViewMode::Gallery);
        if mode != previous && (matches!(mode, ViewMode::List | ViewMode::Columns)
            || matches!(previous, ViewMode::List | ViewMode::Columns)) {
            self.reorder(cx);
        } else {
            self.select_browser_default();
            self.sync_selection(cx);
        }
        if let Some(position) = self.anchor_position() { self.scroll_into_view(cx, position); }
        self.view.redraw(cx);
    }

    /// The treemap, for the shell to point at a folder and drain.
    pub fn treemap(&self, cx: &mut Cx) -> DiskMapRef {
        self.view.disk_map(cx, ids!(treemap))
    }

    pub fn set_colors(&mut self, cx: &mut Cx, colors: Colors) {
        self.colors = colors;
        self.view.redraw(cx);
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn total(&self) -> usize {
        self.miller.ranges.last().map_or_else(|| self.entries.len(), |range| range.len())
    }

    /// Thumbnails decoded and resident, for the status line.
    pub fn thumbs_resident(&self) -> usize {
        self.thumbs.resident()
    }

    /// The columns the list view shows, in order.
    pub fn columns(&self) -> Vec<SortKey> {
        if self.trash_columns {
            TRASH_COLUMNS.to_vec()
        } else if self.columns.is_empty() {
            DEFAULT_COLUMNS.to_vec()
        } else {
            self.columns.clone()
        }
    }

    /// Show or hide one column. Name is the row's identity and always stays.
    pub fn toggle_column(&mut self, cx: &mut Cx, column: SortKey) {
        if column == SortKey::Name || self.trash_columns {
            return;
        }
        let mut columns = self.columns();
        match columns.iter().position(|c| *c == column) {
            Some(at) => {
                columns.remove(at);
                // Sorting by a column nobody can see is a sort with no
                // indicator: fall back to the name order.
                if self.sort.key == column {
                    self.sort = SortSpec::default();
                    self.reorder(cx);
                }
            }
            // Keep the natural order rather than appending: the columns read
            // the same however they were switched on.
            None => {
                columns.push(column);
                columns.sort_by_key(|c| {
                    SortKey::ALL.iter().position(|a| a == c).unwrap_or(usize::MAX)
                });
            }
        }
        self.columns = columns;
        self.refit_columns(cx);
    }

    pub fn set_trash_columns(&mut self, cx: &mut Cx, on: bool) {
        if self.trash_columns != on {
            self.trash_columns = on;
            self.refit_columns(cx);
        }
    }

    fn refit_columns(&mut self, cx: &mut Cx) {
        // The widths belong to the column set that asked for them.
        self.grid_ready = false;
        self.columns_user_sized = false;
        self.fitted_width = 0.0;
        let grid = self.view.data_grid(cx, ids!(list_grid));
        grid.redraw(cx);
        self.view.redraw(cx);
    }

    /// Push the current column set's labels and widths into the grid.
    fn apply_columns(&self, grid: &mut DataGrid) {
        let columns = self.columns();
        grid.set_col_labels(columns.iter().map(|c| c.label().to_string()).collect());
        for (index, column) in columns.iter().enumerate() {
            grid.set_col_width(index, column.default_width());
        }
    }

    // ---------------------------------------------------------- selection

    /// Resolve metadata for a deep Storage pick on the pool. Even the demo
    /// backend can be busy scanning; pointer handling never waits for it.
    pub fn poll_map_entry(&mut self, cx: &mut Cx) -> bool {
        let mut changed = false;
        let result = self.map_entry_job.as_mut().and_then(|(_, job)| job.try_take());
        if let Some(result) = result {
            let (path, _) = self.map_entry_job.take().unwrap();
            if self.anchor.as_ref() == Some(&path) {
                match result {
                    Ok(entry) => {
                        self.map_entry = entry;
                        changed = true;
                        if let Some((_, at)) = self.pending_menu.take().filter(|(p, _)| p == &path) {
                            self.pending_context = Some(ContextHit {
                                at, position: None, off_list: self.map_entry.clone(),
                            });
                            cx.widget_action(self.widget_uid(), ContentsPing::Ping);
                        }
                    }
                    Err(error) => log!("files: selection metadata failed: {error}"),
                }
            }
        }
        if self.map_entry_job.is_none() {
            if let Some(path) = self.map_entry_pending.clone() {
                if self.anchor.as_ref() != Some(&path) {
                    self.map_entry_pending = None;
                } else {
                    let lookup = path.clone();
                    match cx.task_pool().submit(Class::Visible, move || crate::model::entry_at(&lookup)) {
                        Ok(job) => {
                            self.map_entry_job = Some((path, job));
                            self.map_entry_pending = None;
                            self.map_entry_queue_full = false;
                        }
                        Err(error) if !self.map_entry_queue_full => {
                            log!("files: selection metadata queue full, retrying: {error}");
                            self.map_entry_queue_full = true;
                        }
                        Err(_) => {}
                    }
                }
            }
        }
        if self.map_entry_pending.is_some() || self.map_entry_job.is_some() {let _ = cx.new_next_frame();}
        changed
    }

    /// The entry the shell acts on: the one the user last landed on.
    pub fn selected_entry(&self) -> Option<FileEntry> {
        let anchor = self.anchor.as_ref()?;
        self.anchor_position().map(|i| self.rows[i].entry.clone())
            .or_else(||self.map_entry.as_ref().filter(|e| &e.path==anchor).cloned())
    }

    /// Everything selected, in display order — what copy, cut and batch
    /// rename operate on.
    pub fn selected_entries(&self) -> Vec<FileEntry> {
        if self.selected.is_empty() { return Vec::new(); }
        if self.selected.len() == 1 && self.anchor.as_ref().is_some_and(|p| self.selected.contains(p)) {
            return self.selected_entry().into_iter().collect();
        }
        let mut entries: Vec<_> = self.rows.iter()
            .filter(|r| self.selected.contains(&r.entry.path))
            .map(|r| r.entry.clone()).collect();
        if let Some(entry)=&self.map_entry {
            if self.selected.contains(&entry.path) && !entries.iter().any(|e|e.path==entry.path) {entries.push(entry.clone());}
        }
        entries
    }

    pub fn selection_count(&self) -> usize {
        self.selected.len()
    }

    /// Put the selection on exactly these paths (as far as they are on
    /// screen), with the first as the anchor. Used after an operation lands.
    pub fn select_paths(&mut self, cx: &mut Cx, paths: &[PathBuf]) {
        if self.mode == ViewMode::Columns && self.resume_branch(cx, paths) { return; }
        let wanted = paths.iter().collect::<std::collections::HashSet<_>>();
        self.selected = self.rows.iter().filter(|row| wanted.contains(&row.entry.path))
            .map(|row| row.entry.path.clone()).collect();
        self.anchor = paths.iter().find(|path| self.selected.contains(*path)).cloned();
        let anchor = self.anchor.clone();
        self.treemap(cx).set_selected(cx, anchor);
        if let Some(anchor) = self.anchor.clone() {
            if let Some(position) = self.rows.iter().position(|r| r.entry.path == anchor) {
                self.scroll_into_view(cx, position);
            }
        }
        self.sync_selection(cx);
        self.view.redraw(cx);
    }

    pub fn select_all(&mut self, cx: &mut Cx) {
        let range = self.selection_range(self.anchor_position());
        self.selected = self.rows[range].iter().map(|r| r.entry.path.clone()).collect();
        if self.anchor.is_none() {
            self.anchor = self.rows.first().map(|r| r.entry.path.clone());
        }
        self.sync_selection(cx);
        self.view.redraw(cx);
    }

    pub fn clear_selection(&mut self, cx: &mut Cx) {
        self.selected.clear();
        self.anchor = None;
        self.sync_selection(cx);
        self.view.redraw(cx);
    }

    /// A click at `position` in the display list, with the modifiers that
    /// decide what it means.
    fn click(&mut self, cx: &mut Cx, position: usize, modifiers: KeyModifiers) {
        let Some(row) = self.rows.get(position) else {
            return;
        };
        let path = row.entry.path.clone();
        self.miller.restore = None;
        if self.mode == ViewMode::Columns && self.anchor_position().is_some_and(|i| self.rows[i].depth != row.depth) {
            self.selected.clear();
            self.anchor = None;
        }
        if modifiers.shift {
            // Extend from the anchor: the run between the two, inclusive.
            let from = self.anchor_position().unwrap_or(position);
            let (lo, hi) = (from.min(position), from.max(position));
            self.selected = self.rows[lo..=hi]
                .iter()
                .map(|r| r.entry.path.clone())
                .collect();
        } else if modifiers.logo || modifiers.control {
            // Toggle one out of the set without disturbing the rest.
            if !self.selected.remove(&path) {
                self.selected.insert(path.clone());
            }
        } else {
            self.selected.clear();
            self.selected.insert(path.clone());
        }
        self.anchor_index = position;
        self.anchor = Some(path);
        self.sync_selection(cx);
        self.view.redraw(cx);
    }

    /// Keep the grid's own scroll on the anchor. The row highlight is painted
    /// by the cell drawing instead of by `GridSelection`, because a selection
    /// made of scattered Cmd-clicks is not a rectangle and the grid's own
    /// overlay can only draw rectangles.
    fn sync_selection(&mut self, cx: &mut Cx) {
        if matches!(self.mode, ViewMode::Gallery | ViewMode::Columns) {
            self.sync_browser(cx);
            return;
        }
        if self.mode != ViewMode::List { return; }
        let grid = self.view.data_grid(cx, ids!(list_grid));
        grid.set_selection(cx, None);
        if let Some(row) = self.anchor_position() {
            grid.scroll_cell_into_view(cx, row, 0);
        }
    }

    /// Move the selection by `amount` display positions and return what is
    /// now selected. `extend` grows the selection instead of replacing it.
    pub fn move_selection(
        &mut self,
        cx: &mut Cx,
        amount: isize,
        extend: bool,
    ) -> Option<FileEntry> {
        if self.rows.is_empty() {
            self.selected.clear();
            self.anchor = None;
            return None;
        }
        let current = self.anchor_position();
        let range = self.selection_range(current);
        let next = browser::next_item(range, current, amount)?;
        let path = self.rows[next].entry.path.clone();
        if extend {
            self.selected.insert(path.clone());
        } else {
            self.selected.clear();
            self.selected.insert(path.clone());
        }
        self.miller.restore = None;
        self.anchor_index = next;
        self.anchor = Some(path);
        self.sync_selection(cx);
        self.scroll_into_view(cx, next);
        self.view.redraw(cx);
        self.selected_entry()
    }

    /// How many display positions one arrow key covers in this view.
    pub fn row_stride(&self) -> isize {
        match self.mode {
            ViewMode::Icons => self.grid_columns.max(1) as isize,
            _ => 1,
        }
    }

    fn scroll_into_view(&mut self, cx: &mut Cx, position: usize) {
        match self.mode {
            ViewMode::Icons => {
                let row = position / self.grid_columns.max(1);
                self.view
                    .portal_list(cx, ids!(icons_list))
                    .smooth_scroll_to(cx, row, 90.0, None, 0.0);
            }
            ViewMode::Compact => {
                self.view
                    .portal_list(cx, ids!(compact_list))
                    .smooth_scroll_to(cx, position, 90.0, None, 0.0);
            }
            ViewMode::Columns => self.scroll_column(cx, position),
            ViewMode::Gallery => self.view.portal_list(cx, ids!(filmstrip))
                .smooth_scroll_to(cx, position, 90.0, None, 0.0),
            // The grid scrolls itself from `sync_selection`; the map has
            // no scroll at all.
            ViewMode::List | ViewMode::Treemap => {}
        }
    }

    // ----------------------------------------------------------- renaming

    /// True while an inline editor is open, so Escape can close it.
    pub fn is_renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// Open the inline editor over `path`'s name.
    pub fn begin_rename(&mut self, cx: &mut Cx, path: &Path) -> bool {
        if let Some((paths, rename)) = &mut self.miller.restore {
            if paths.first().is_some_and(|p| p == path) {
                *rename = true;
                return true;
            }
        }
        if self.mode.is_treemap() { return false; }
        let Some(position) = self.rows.iter().position(|r| r.entry.path == path) else { return false };
        self.scroll_into_view(cx, position);
        self.renaming = Some(path.to_path_buf());
        self.selected.clear();
        self.selected.insert(path.to_path_buf());
        self.anchor = Some(path.to_path_buf());
        // The field has no area until it has been drawn, so focus waits a
        // frame.
        self.rename_seeded = None;
        self.view.redraw(cx);
        true
    }

    /// Close the editor without renaming anything.
    pub fn cancel_rename(&mut self, cx: &mut Cx) {
        if self.renaming.is_some() {
            if let Some(field) = self
                .rename_position()
                .and_then(|position| self.rename_editor(cx, position))
            {
                let area = field.area();
                if !area.is_empty() && cx.has_key_focus(area) {
                    cx.set_key_focus(Area::Empty);
                }
            }
            self.renaming = None;
            self.view.redraw(cx);
        }
    }

    /// The widget hosting the inline editor for the row at `position`, if it
    /// is on screen.
    fn rename_editor(&self, cx: &mut Cx, position: usize) -> Option<TextInputRef> {
        match self.mode {
            ViewMode::Icons => {
                let columns = self.grid_columns.max(1);
                let list = self.view.portal_list(cx, ids!(icons_list));
                let (row, column) = (position / columns, position % columns);
                let (_, item) = list.get_item(row)?;
                Some(
                    item.widget(cx, CELL_IDS[column])
                        .text_input(cx, ids!(tile_edit)),
                )
            }
            ViewMode::Compact => {
                let list = self.view.portal_list(cx, ids!(compact_list));
                let (_, item) = list.get_item(position)?;
                Some(item.text_input(cx, ids!(row_edit)))
            }
            ViewMode::List => {
                let grid = self.view.data_grid(cx, ids!(list_grid));
                let (_, item) = grid.get_item(position, 0)?;
                Some(item.text_input(cx, ids!(cell_edit)))
            }
            ViewMode::Gallery => {
                let (_, item) = self.view.portal_list(cx, ids!(filmstrip)).get_item(position)?;
                Some(item.text_input(cx, ids!(tile_edit)))
            }
            ViewMode::Columns => {
                let depth = self.rows.get(position)?.depth;
                let (_, col) = self.view.portal_list(cx, ids!(miller)).get_item(depth)?;
                let index = position - self.miller.ranges.get(depth)?.start;
                let (_, item) = col.portal_list(cx, ids!(rows)).get_item(index)?;
                Some(item.text_input(cx, ids!(row_edit)))
            }
            ViewMode::Treemap => None,
        }
    }

    /// The display position of the row being renamed.
    fn rename_position(&self) -> Option<usize> {
        let path = self.renaming.as_ref()?;
        self.rows.iter().position(|r| &r.entry.path == path)
    }

    // ---------------------------------------------------------- thumbnails

    /// Turn finished decodes into textures; true when a redraw is owed.
    pub fn drain_thumbs(&mut self, cx: &mut Cx) -> bool {
        if self.thumbs.drain(cx) {
            self.view.redraw(cx);
            return true;
        }
        false
    }

    /// Columns that fit in `width` at `tile_width`, at least one and never
    /// more than the row template carries.
    fn columns_for(width: f64, tile_width: f64) -> usize {
        (((width - 24.0) / tile_width).floor() as isize).clamp(1, GRID_MAX_COLUMNS as isize)
            as usize
    }

    // ---------------------------------------------------------------- draw

    fn draw_icons(&mut self, cx: &mut Cx2d, list: &mut PortalList) {
        let columns = self.grid_columns.max(1);
        let rows = self.rows.len().div_ceil(columns);
        let (tile_width, row_height, thumb_height) =
            ZOOM_LEVELS[self.zoom.min(ZOOM_LEVELS.len() - 1)];
        // The phone's names are 14 pt, two lines, 8 pt under the picture; two
        // lines at that size need a 44 pt slot (40 clips the second line's
        // descenders), and the row grows to hold them (10 + picture + 8 +
        // 44 + 6).
        let (name_size, name_gap, name_slot) = if self.phone { (10.5, 8.0, 48.0) } else { (9.5, 6.0, 40.0) };
        let row_height = if self.phone { row_height.max(thumb_height + 72.0) } else { row_height };
        // The picture never touches the tile's edges: the name below it needs
        // the same optical margin the small size already had.
        let thumb_width = (tile_width - 24.0).max(24.0);
        list.set_item_range(cx, 0, rows);
        while let Some(row) = list.next_visible_item(cx) {
            let item = list.item(cx, row, id!(GridRow));
            if let Some(mut view) = item.borrow_mut::<View>() { view.walk.height = Size::Fixed(row_height); }
            if row >= rows {
                // Past the last row: blank every cell rather than leave a
                // recycled one showing the previous folder.
                for column in 0..GRID_MAX_COLUMNS {
                    item.widget(cx, CELL_IDS[column]).set_visible(cx, false);
                }
                item.draw_all(cx, &mut Scope::empty());
                continue;
            }
            for column in 0..GRID_MAX_COLUMNS {
                let cell = item.widget(cx, CELL_IDS[column]);
                // Every column the width affords stays in the layout even when
                // the folder runs out, so a short last row keeps the same tile
                // size as a full one instead of stretching to fill it.
                cell.set_visible(cx, column < columns);
                if column >= columns {
                    continue;
                }
                let position = row * columns + column;
                // Both the slot and the picture inside it grow with the zoom:
                // sizing only the picture would draw it inside a box that is
                // still the small size, and clip it.
                let thumb = cell.widget(cx, ids!(tile_thumb));
                if let Some(mut inner) = thumb.borrow_mut::<crate::thumbs::MpfThumb>() {
                    inner.walk.height = Size::Fixed(thumb_height);
                }
                if let Some(mut image) = thumb.image(cx, ids!(img)).borrow_mut() {
                    image.walk.width = Size::Fixed(thumb_width);
                    image.walk.height = Size::Fixed(thumb_height);
                }
                if let Some(mut body) = cell.view(cx, ids!(tile_body)).borrow_mut() {
                    body.layout.spacing = name_gap;
                }
                if let Some(mut slot) = cell.view(cx, ids!(tile_name_slot)).borrow_mut() {
                    slot.walk.height = Size::Fixed(name_slot);
                }
                if let Some(mut name) = cell.label(cx, ids!(tile_name)).borrow_mut() {
                    name.draw_text.text_style.font_size = name_size;
                }
                self.fill_tile(cx, &cell, position);
            }
            item.draw_all(cx, &mut Scope::empty());
            for column in 0..columns {
                let position = row * columns + column;
                if position >= self.rows.len() { break; }
                self.record_hit(&item.widget(cx, CELL_IDS[column]), position);
            }
        }
    }

    fn record_hit(&mut self, item: &WidgetRef, position: usize) {
        self.hit_rects.push(HitRect { position, area: item.area(), uid: item.widget_uid() });
    }

    fn fill_tile(&mut self, cx: &mut Cx, cell: &WidgetRef, position: usize) {
        let thumb = cell.widget(cx, ids!(tile_thumb));
        let entry = self.rows.get(position).map(|row| &row.entry);
        let picked = entry.is_some_and(|e| self.selected.contains(&e.path) || self.drop_folder.as_ref() == Some(&e.path));
        let editing = entry.is_some_and(|e| self.renaming.as_ref() == Some(&e.path));
        cell.widget(cx, ids!(tile_sel)).set_visible(cx, picked);
        cell.widget(cx, ids!(name_sel)).set_visible(cx, picked && !editing);
        cell.widget(cx, ids!(tile_name)).set_visible(cx, !editing);
        cell.widget(cx, ids!(tile_edit_box)).set_visible(cx, editing);
        let label = cell.label(cx, ids!(tile_name));
        label.set_text_color(cx, if picked { vec4(1., 1., 1., 1.) } else { self.text_color });
        let Some(entry) = entry else {
            label.set_text(cx, "");
            clear_thumb(cx, &thumb);
            return;
        };
        label.set_text(cx, &entry.name);
        if editing && self.rename_seeded.as_ref() != Some(&entry.path) {
            self.rename_seeded = Some(entry.path.clone());
            self.rename_focus = cx.new_next_frame();
            cell.text_input(cx, ids!(tile_edit)).set_text(cx, &entry.name);
        }
        fill_thumb(cx, &thumb, entry, &mut self.thumbs);
    }

    fn draw_rows(&mut self, cx: &mut Cx2d, list: &mut PortalList, range: std::ops::Range<usize>, template: LiveId) {
        let columns = self.mode == ViewMode::Columns;
        list.set_item_range(cx, 0, range.len());
        while let Some(index) = list.next_visible_item(cx) {
            let item = list.item(cx, index, template);
            let position = range.start + index;
            if position >= range.end {
                item.widget(cx, ids!(row_sel)).set_visible(cx, false);
                item.widget(cx, ids!(row_edit_box)).set_visible(cx, false);
                item.label(cx, ids!(row_name)).set_text(cx, "");
                item.label(cx, ids!(row_size)).set_text(cx, "");
                if columns { item.widget(cx, ids!(next_folder)).set_visible(cx, false); }
                let thumb = item.widget(cx, ids!(row_thumb));
                clear_thumb(cx, &thumb);
                item.draw_all(cx, &mut Scope::empty());
                continue;
            }
            let row = &self.rows[position];
            let entry = &row.entry;
            let editing = self.renaming.as_ref() == Some(&entry.path);
            let picked = self.selected.contains(&entry.path) || self.drop_folder.as_ref() == Some(&entry.path)
                || self.miller.folders.get(row.depth) == Some(&entry.path);
            let label = item.label(cx, ids!(row_name));
            label.set_text_color(cx, if picked { vec4(1., 1., 1., 1.) } else { self.text_color });
            label.set_text(cx, &entry.name);
            item.widget(cx, ids!(row_sel)).set_visible(cx, picked);
            item.widget(cx, ids!(row_name)).set_visible(cx, !editing);
            item.widget(cx, ids!(row_edit_box)).set_visible(cx, editing);
            if editing && self.rename_seeded.as_ref() != Some(&entry.path) {
                self.rename_seeded = Some(entry.path.clone());
                self.rename_focus = cx.new_next_frame();
                item.text_input(cx, ids!(row_edit)).set_text(cx, &entry.name);
            }
            if columns {
                item.widget(cx, ids!(next_folder)).set_visible(cx, entry.is_dir);
            } else {
                item.label(cx, ids!(row_size)).set_text(cx, &format_size(entry.size, entry.is_dir));
            }
            let thumb = item.widget(cx, ids!(row_thumb));
            fill_thumb(cx, &thumb, entry, &mut self.thumbs);
            item.draw_all(cx, &mut Scope::empty());
            self.record_hit(&item, position);
        }
    }

    fn draw_list(&mut self, cx: &mut Cx2d, grid: &mut DataGrid) {
        let columns = self.columns();
        if !self.grid_ready {
            self.grid_ready = true;
            self.apply_columns(grid);
        }
        // Name takes whatever the other columns leave, so the table fills the
        // window instead of ending in a band of empty background. This runs
        // when the width it was fitted to changes — never every frame, which
        // would undo a column drag while it is happening — and not at all
        // once the user has sized a column themselves.
        if !self.columns_user_sized && (self.last_width - self.fitted_width).abs() > 0.5 {
            self.fitted_width = self.last_width;
            let fixed: f64 = (1..columns.len()).map(|i| grid.col_width(i)).sum();
            let name_width = (self.last_width - fixed - SCROLL_BAR_ALLOWANCE).max(160.0);
            grid.set_col_width(0, name_width);
        }
        grid.set_grid_size(self.rows.len(), columns.len());
        grid.set_sort_indicator(
            columns
                .iter()
                .position(|c| *c == self.sort.key)
                .map(|col| (col, self.sort.ascending)),
        );
        let renaming = self.rename_position();
        let mut pill_row = None;
        while let Some(cell) = grid.next_cell(cx) {
            if cell.row >= self.rows.len() {
                continue;
            }
            let Some(column) = columns.get(cell.col).copied() else {
                continue;
            };
            let row = &self.rows[cell.row];
            let entry = &row.entry;
            let picked = self.selected.contains(&entry.path) || self.drop_folder.as_ref() == Some(&entry.path);
            if picked && pill_row != Some(cell.row) {
                if let Some(rect) = grid.row_rect(cell.row) {
                    self.selection_pill.color = self.colors.selection;
                    self.selection_pill.draw_abs(cx, rect);
                }
                pill_row = Some(cell.row);
            }
            let bg = picked.then_some(vec4(0., 0., 0., 0.));
            if column == SortKey::Name {
                // The name column carries the icon, the tree's indent and its
                // disclosure triangle.
                let Some(item) = grid.item(cx, cell.row, cell.col, id!(NameCell)) else {
                    continue;
                };
                let indent = row.depth as f64 * INDENT_STEP;
                if let Some(mut spacer) = item.view(cx, ids!(cell_indent)).borrow_mut() {
                    spacer.walk.width = Size::Fixed(indent);
                }
                item.widget(cx, ids!(twist_closed))
                    .set_visible(cx, row.expandable && !row.expanded);
                item.widget(cx, ids!(twist_open))
                    .set_visible(cx, row.expandable && row.expanded);
                let editing = renaming == Some(cell.row);
                item.widget(cx, ids!(cell_name)).set_visible(cx, !editing);
                item.widget(cx, ids!(cell_edit_box)).set_visible(cx, editing);
                let name = item.label(cx, ids!(cell_name));
                name.set_text(cx, &entry.name);
                name.set_text_color(cx, if picked { vec4(1., 1., 1., 1.) } else { self.text_color });
                if editing && self.rename_seeded.as_deref() != Some(entry.path.as_path()) {
                    self.rename_seeded = Some(entry.path.clone());
                    self.rename_focus = cx.new_next_frame();
                    item.text_input(cx, ids!(cell_edit)).set_text(cx, &entry.name);
                }
                let thumb = item.widget(cx, ids!(cell_thumb));
                fill_thumb(cx, &thumb, entry, &mut self.thumbs);
                grid.draw_item(cx, &cell, &item, bg);
                continue;
            }
            let (text, align) = (column.text(entry), column.align());
            grid.cell_text_styled(
                cx,
                &cell,
                &text,
                CellStyle {
                    align,
                    color: Some(if picked { vec4(1., 1., 1., 1.) } else { self.colors.dim }),
                    bg,
                    ..CellStyle::default()
                },
            );
        }
    }

    // -------------------------------------------------------------- events

    pub fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) -> Vec<FileContentsAction> {
        let mut out = Vec::new();
        if let Some(path) = self.miller.request.take() {
            if self.miller.folders.last() == Some(&path) && self.pending.insert(path.clone()) {
                out.push(FileContentsAction::NeedChildren(path));
            }
        }
        if let Some(entry) = self.pending_selection.take().filter(|e| self.anchor.as_ref() == Some(&e.path)) {
            out.push(FileContentsAction::Selected(entry));
        }
        if let Some(hit) = self.pending_context.take() {
            let entry = hit.off_list.clone().or_else(|| {
                hit.position
                    .and_then(|p| self.rows.get(p))
                    .map(|r| r.entry.clone())
            });
            out.push(FileContentsAction::Context { at: hit.at, entry });
            return out;
        }
        // The inline editor is read before anything else: Enter and Escape in
        // a field are never navigation.
        if let Some(position) = self.rename_position() {
            let path = self.renaming.clone().unwrap_or_default();
            if let Some(field) = self.rename_editor(cx, position) {
                if let Some((text, _)) = field.returned(actions) {
                    self.cancel_rename(cx);
                    out.push(FileContentsAction::Renamed(path, text));
                    return out;
                }
                if field.escaped(actions) {
                    self.cancel_rename(cx);
                    out.push(FileContentsAction::RenameCancelled);
                    return out;
                }
            }
        }

        match self.mode {
            ViewMode::Icons | ViewMode::Compact | ViewMode::Columns | ViewMode::Gallery => {
                if self.mode == ViewMode::Gallery {
                    let pane = self.view.quick_look_pane(cx, ids!(gallery_preview));
                    if let QuickLookAction::Open(path) = pane.action(actions) {
                        if let Some(entry) = self.selected_entry().filter(|e| e.path == path) {
                            out.push(FileContentsAction::Open(entry));
                        }
                    }
                }
                // Nested PortalLists have separate action groups. Resolve the
                // actual visible widget rather than assuming a group depth.
                for hit in &self.hit_rects {
                    let ViewAction::FingerDown(event) = actions.find_widget_action_cast(hit.uid) else { continue };
                    if hit.position < self.rows.len() && event.is_primary_hit() {
                        out.push(self.hit(cx, hit.position, event.tap_count >= 2, event.modifiers));
                    }
                    break;
                }
            }
            ViewMode::List => {
                // A click on the disclosure triangle opens the folder in
                // place; it must be read before the grid's own cell click so
                // it does not also count as "select this row".
                let grid = self.view.data_grid(cx, ids!(list_grid));
                let mut twisted = None;
                for (row, col, item) in grid.cell_widgets_with_actions(actions) {
                    if col != 0 || row >= self.rows.len() {
                        continue;
                    }
                    if item.view(cx, ids!(cell_twist)).finger_down(actions).is_some() {
                        twisted = Some(row);
                    }
                }
                if let Some(row) = twisted {
                    self.drag_origin = None;
                    if let Some(action) = self.toggle_expand(cx, row) {
                        out.push(action);
                    }
                    return out;
                }
                // The grid emits CellClicked *and then* CellDoubleClicked for
                // the second tap, so the whole batch has to be read before
                // deciding: acting on the first one would turn every
                // double-click into a plain select.
                let mut hit: Option<(usize, bool, KeyModifiers)> = None;
                let mut sorted = false;
                for action in grid.actions(actions) {
                    match action {
                        DataGridAction::CellClicked { row, modifiers, .. }
                            if row < self.rows.len() =>
                        {
                            hit = Some((row, false, modifiers));
                        }
                        DataGridAction::CellDoubleClicked { row, .. }
                            if row < self.rows.len() =>
                        {
                            let modifiers = hit.map(|h| h.2).unwrap_or_default();
                            hit = Some((row, true, modifiers));
                        }
                        DataGridAction::ColumnResized { .. } => {
                            self.columns_user_sized = true;
                        }
                        DataGridAction::HeaderClicked { col, .. } => {
                            let Some(key) = self.columns().get(col).copied() else {
                                continue;
                            };
                            let sort = if self.sort.key == key {
                                SortSpec {
                                    key,
                                    ascending: !self.sort.ascending,
                                }
                            } else {
                                SortSpec {
                                    key,
                                    ascending: true,
                                }
                            };
                            self.set_sort(cx, sort);
                            sorted = true;
                        }
                        _ => {}
                    }
                }
                if let Some((row, open, modifiers)) = hit {
                    out.push(self.hit(cx, row, open, modifiers));
                }
                if sorted {
                    out.push(FileContentsAction::Sorted);
                }
            }
            ViewMode::Treemap => {
                // Every action from the map, not just the first: a secondary
                // click emits its pick *and* its context request in one
                // batch, and dropping either would lose the menu or the
                // selection.
                let map_uid = self.treemap(cx).widget_uid();
                let map_actions: Vec<DiskMapAction> = actions
                    .iter()
                    .filter_map(|a| a.as_widget_action().filter(|wa| wa.widget_uid == map_uid))
                    .map(|wa| wa.cast::<DiskMapAction>())
                    .collect();
                for action in map_actions {
                    match action {
                    // Picking is picking. The old rule — anything not in the
                    // current listing means "go there" — made a single click
                    // on any rectangle below the top level throw the whole
                    // browser somewhere else, which is the opposite of what a
                    // map is for. Deeper picks resolve their metadata on the
                    // worker pool so the same shell actions can use them.
                    DiskMapAction::Selected(path) => {
                        self.map_entry = None;
                        self.map_entry_job = None;
                        self.map_entry_pending = (!self.rows.iter().any(|r| r.entry.path == path)).then(|| path.clone());
                        if self.map_entry_pending.is_some() {let _ = cx.new_next_frame();}
                        self.selected.clear();
                        self.selected.insert(path.clone());
                        self.anchor = Some(path.clone());
                        if let Some(entry) = self
                            .rows
                            .iter()
                            .find(|r| r.entry.path == path)
                            .map(|r| r.entry.clone())
                        {
                            out.push(FileContentsAction::Selected(entry));
                        } else {
                            // Below the listing, so there is no row to
                            // describe — but the status line still has to
                            // stop saying what the *last* pick was.
                            out.push(FileContentsAction::Restated);
                        }
                    }
                    // The map was showing something that is not there any
                    // more — deleted by something other than this app since
                    // the folder was measured. It has already dropped it; the
                    // listing should hear about it too.
                    DiskMapAction::Opened(_) => {}
                    DiskMapAction::Vanished(path) => {
                        self.selected.remove(&path);
                        out.push(FileContentsAction::Restated);
                    }
                    DiskMapAction::FilterCleared => {
                        out.push(FileContentsAction::MapFilterCleared);
                    }
                    // A secondary click that stayed a click: the menu opens
                    // exactly as it would have on the press, only now it is
                    // certain no pan was meant.
                    DiskMapAction::Context(at) => {
                        self.open_context(cx, at);
                    }
                    DiskMapAction::None => {}
                    }
                }
            }
        }
        out
    }

    /// A press landed on the row at `position`.
    fn hit(
        &mut self,
        cx: &mut Cx,
        position: usize,
        open: bool,
        modifiers: KeyModifiers,
    ) -> FileContentsAction {
        // A press anywhere else ends an inline rename, exactly as clicking
        // away from a field does in every file manager.
        if self.renaming.is_some() && self.rename_position() != Some(position) {
            self.cancel_rename(cx);
        }
        let entry = self.rows[position].entry.clone();
        let dragging_selection = self.drag_origin.is_some() && self.selected.len() > 1
            && self.selected.contains(&entry.path) && !open
            && !(modifiers.logo || modifiers.shift || modifiers.control);
        if !dragging_selection { self.click(cx, position, modifiers); }
        if open {
            FileContentsAction::Open(entry)
        } else {
            FileContentsAction::Selected(entry)
        }
    }

    fn position_at(&self, cx: &mut Cx, at: DVec2) -> Option<usize> {
        if !self.view.area().rect(cx).contains(at) { return None; }
        if self.mode == ViewMode::List {
            let grid = self.view.data_grid(cx, ids!(list_grid));
            let row = grid.row_at(at)?;
            return (row < self.rows.len() && grid.row_rect(row)?.contains(at)).then_some(row);
        }
        self.hit_rects.iter().find(|hit| {
            hit.position < self.rows.len() && hit.area.clipped_rect_union(cx).contains(at)
        }).map(|hit| hit.position)
    }

    pub fn drop_folder_at(&self, cx: &mut Cx, at: DVec2) -> Option<PathBuf> {
        let row = &self.rows[self.position_at(cx, at)?];
        row.entry.is_dir.then(|| row.entry.path.clone())
    }

    pub fn set_drop_folder(&mut self, cx: &mut Cx, path: Option<PathBuf>) {
        if path != self.drop_folder {
            self.drop_folder = path;
            self.view.redraw(cx);
        }
    }

    fn start_drag(&mut self, cx: &mut Cx, at: DVec2) {
        let Some((origin, _)) = &self.drag_origin else { return };
        if (at - *origin).length() < makepad_platform::event::TAP_COUNT_DISTANCE { return; }
        let Some((_, path)) = self.drag_origin.take() else { return };
        let internal_id = crate::vfs::is_demo().then_some(id!(files_demo));
        let paths = if self.selected.contains(&path) {
            self.selected_entries().into_iter().map(|e| e.path).collect()
        } else {
            vec![path.clone()]
        };
        // The drag wire accepts UTF-8. Never substitute a different path for
        // a non-UTF-8 filename.
        let Some(items) = paths.iter().map(|path| Some(DragItem::FilePath {
            path: path.to_str()?.to_owned(), internal_id,
        })).collect::<Option<Vec<_>>>() else {
            log!("files: drag needs UTF-8 file names");
            return;
        };
        if items.is_empty() { return; }
        let label = if items.len() > 1 {
            format!("{} items", items.len())
        } else {
            crate::model::display_name(&path)
        };
        let chip = cx.with_vm(|vm| WidgetRef::script_from_value(vm, self.drag_chip.as_object().into()));
        chip.label(cx, ids!(label)).set_text(cx, &label);
        cx.start_dragging_with(items, chip, dvec2(14., 10.));
    }

    /// Resolve a secondary press into a menu target, selecting what it landed
    /// on when that is not already part of the selection — which is what every
    /// file manager does, and what keeps a right-click on one of five selected
    /// files from throwing the other four away.
    fn open_context(&mut self, cx: &mut Cx, at: DVec2) {
        let mut off_list = None;
        let position = match self.mode {
            ViewMode::Treemap => {
                let path = self.treemap(cx).path_at(at);
                let position = path
                    .as_ref()
                    .and_then(|p| self.rows.iter().position(|r| r.entry.path == *p));
                if position.is_none() {
                    if let Some(path) = path {
                        if let Some(entry) = self.map_entry.as_ref().filter(|e| e.path == path) {
                            off_list = Some(entry.clone());
                        } else {
                            self.anchor = Some(path.clone());
                            self.selected.clear();
                            self.selected.insert(path.clone());
                            self.map_entry_pending = Some(path.clone());
                            self.pending_menu = Some((path, at));
                            let _ = cx.new_next_frame();
                            return;
                        }
                    }
                }
                position
            }
            _ => self.position_at(cx, at),
        };
        if let Some(position) = position {
            let path = self.rows[position].entry.path.clone();
            if !self.selected.contains(&path) {
                self.selected.clear();
                self.selected.insert(path.clone());
                self.anchor = Some(path);
                self.sync_selection(cx);
                self.view.redraw(cx);
            }
        }
        self.pending_context = Some(ContextHit {
            at,
            position,
            off_list,
        });
        let uid = self.widget_uid();
        cx.widget_action(uid, ContentsPing::Ping);
    }

    /// Open or close the folder on `row` in the List tree.
    fn toggle_expand(&mut self, cx: &mut Cx, row: usize) -> Option<FileContentsAction> {
        let path = self.rows.get(row)?.entry.path.clone();
        if !self.rows[row].expandable {
            return None;
        }
        if self.expanded.remove(&path) {
            self.reorder(cx);
            return None;
        }
        self.expanded.insert(path.clone());
        self.reorder(cx);
        if self.children.contains_key(&path) || !self.pending.insert(path.clone()) {
            return None;
        }
        Some(FileContentsAction::NeedChildren(path))
    }
}

/// `ids!` paths for the row template's cells, indexed by column.
const CELL_IDS: [&[LiveId]; GRID_MAX_COLUMNS] = [
    ids!(c0),
    ids!(c1),
    ids!(c2),
    ids!(c3),
    ids!(c4),
    ids!(c5),
    ids!(c6),
    ids!(c7),
    ids!(c8),
    ids!(c9),
    ids!(c10),
    ids!(c11),
];

impl Widget for FileContents {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        // The row template has a fixed cell count; how many of them are used
        // follows the width we are actually given and the icon size.
        let width = cx.turtle().rect().size.x;
        if width > 1.0 {
            self.last_width = width;
        }
        let tile_width = ZOOM_LEVELS[self.zoom.min(ZOOM_LEVELS.len() - 1)].0;
        self.grid_columns = Self::columns_for(self.last_width.max(tile_width), tile_width);
        if self.mode == ViewMode::Gallery {
            self.view.view(cx, ids!(summary)).set_visible(cx, width > 620. && self.preview_path.is_some());
        }
        if self.mode == ViewMode::Columns {
            let inspector = self.view.view(cx, ids!(column_inspector));
            inspector.set_visible(cx, width >= 480. && self.preview_path.is_some());
            if let Some(mut view) = inspector.borrow_mut() {
                view.walk.width = Size::Fixed((width * 0.41).clamp(240., 500.));
            };
        }
        self.hit_rects.clear();
        if self.mode.is_treemap() {
            self.treemap(cx)
                .apply_palette(Palette::for_cx(cx).map_palette());
        }
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            // Only the page for `mode` is visible, so whatever list this is,
            // `mode` says which one.
            match self.mode {
                ViewMode::Icons => {
                    if let Some(mut list) = step.borrow_mut::<PortalList>() {
                        self.draw_icons(cx, &mut list);
                    }
                }
                ViewMode::Compact => {
                    if let Some(mut list) = step.borrow_mut::<PortalList>() {
                        self.draw_rows(cx, &mut list, 0..self.rows.len(), id!(CompactRow));
                    }
                }
                ViewMode::Columns => {
                    if let Some(mut list) = step.borrow_mut::<PortalList>() {
                        self.draw_columns(cx, &mut list);
                    }
                }
                ViewMode::Gallery => {
                    if let Some(mut list) = step.borrow_mut::<PortalList>() {
                        self.draw_gallery(cx, &mut list);
                    }
                }
                ViewMode::List => {
                    if let Some(mut grid) = step.borrow_mut::<DataGrid>() {
                        self.draw_list(cx, &mut grid);
                    }
                }
                ViewMode::Treemap => {}
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.thumbs.video_ready(cx, event) { self.view.redraw(cx); }
        match event {
            Event::MouseDown(press) => {
                self.pending_menu = None;
                self.drag_origin = None;
                let secondary = press.button.is_secondary()
                    || (press.button.is_primary() && press.modifiers.control);
                // The map owns its pan gesture and emits a context request on release.
                if secondary && !self.mode.is_treemap() && self.view.area().rect(cx).contains(press.abs) {
                    self.open_context(cx, press.abs);
                } else if press.button.is_primary() && self.renaming.is_none() {
                    self.drag_origin = self.position_at(cx, press.abs)
                        .map(|i| (press.abs, self.rows[i].entry.path.clone()));
                }
            }
            Event::MouseMove(e) => {
                if self.drag_origin.is_some() { self.start_drag(cx, e.abs); }
                else if self.mode == ViewMode::List && self.position_at(cx, e.abs).is_some() {
                    cx.set_cursor(MouseCursor::Hand);
                }
            }
            Event::MouseUp(e) => {
                if let Some((_, path)) = self.drag_origin.take() {
                    if self.selected.len() > 1 && !e.modifiers.logo && !e.modifiers.shift && !e.modifiers.control {
                        if let Some(i) = self.position_at(cx, e.abs).filter(|i| self.rows[*i].entry.path == path) {
                            self.click(cx, i, KeyModifiers::default());
                            self.pending_selection = Some(self.rows[i].entry.clone());
                            cx.widget_action(self.widget_uid(), ContentsPing::Ping);
                        }
                    }
                }
            }
            Event::DragEnd | Event::ClearHover => self.drag_origin = None,
            _ => {}
        }
        self.view.handle_event(cx, event, scope);
        // A virtual row can take many frames to scroll into view. The
        // editor requests focus only once its own row has actually drawn.
        if self.rename_focus.is_event(event).is_some() {
            let Some(position) = self.rename_position() else { return };
            let Some(field) = self.rename_editor(cx, position) else { return };
            let entry = &self.rows[position].entry;
            field.take_key_focus(cx);
            let end = crate::rename::stem_end(&entry.name, entry.is_dir);
            field.set_selection(cx, Selection {
                anchor: Cursor { index: 0, prefer_next_row: false },
                cursor: Cursor { index: end, prefer_next_row: false },
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_follow_the_width_and_the_icon_size() {
        let medium = ZOOM_LEVELS[DEFAULT_ZOOM].0;
        assert_eq!(FileContents::columns_for(0.0, medium), 1);
        assert_eq!(FileContents::columns_for(200.0, medium), 1);
        assert_eq!(FileContents::columns_for(700.0, medium), 5);
        // Never more cells than the row template carries.
        assert_eq!(
            FileContents::columns_for(9000.0, medium),
            GRID_MAX_COLUMNS
        );
        // A bigger icon means fewer of them across the same window.
        let biggest = ZOOM_LEVELS[ZOOM_LEVELS.len() - 1].0;
        assert!(
            FileContents::columns_for(1200.0, biggest)
                < FileContents::columns_for(1200.0, medium)
        );
    }

    #[test]
    fn the_zoom_levels_only_ever_grow() {
        for pair in ZOOM_LEVELS.windows(2) {
            assert!(pair[1].0 > pair[0].0, "tile width");
            assert!(pair[1].1 > pair[0].1, "row height");
            assert!(pair[1].2 > pair[0].2, "thumbnail height");
        }
        assert!(DEFAULT_ZOOM < ZOOM_LEVELS.len());
    }
}
