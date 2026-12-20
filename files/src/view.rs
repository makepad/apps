//! The files surface: the browser chrome and the folder views.
//!
//! Everything the standalone window's `App` used to own — tabs, the listing
//! worker, thumbnails, file operations, the treemap, the ask panel — lives
//! on [`FilesView`], so a module host gets the same browser a window does.
//! [`FilesView::ensure_started`] seeds it on the first event or draw,
//! whichever the host gives it first: a window has a `Startup` event, a
//! module instance does not.


#[path = "jobs.rs"]
mod jobs;
#[path = "sidebar.rs"]
mod sidebar;

use makepad_file_preview::*;
use makepad_print_ui::{is_print_shortcut, PrintRequest, PrintSheetWidgetExt};
use makepad_file_preview::quarantine::Provenance;
use makepad_widgets::makepad_platform::thread::SignalToUI;
use makepad_widgets::*;

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

#[cfg(not(target_arch = "wasm32"))]
use std::process::Command;


use crate::{
    bookmarks,
    bookmarks::Bookmarks,
    chat_tools,
    contents,
    contents::{FileContents, FileContentsAction, ViewMode, DEFAULT_ZOOM, ZOOM_LEVELS},
    demo,
    menu,
    menu::{MenuAction, MenuRow},
    model,
    model::{display_name, trash_dir, FileEntry},
    ops::{Journal, OpKind, OpRequest, OpUpdate, Ops, Undo},
    preview,
    preview::PreviewHost,
    rename,
    rename::BatchMode,
    theme::Palette,
    vfs,
    vfs::vfs,
};
use makepad_diskmap::{treemap, MapProjection};

#[cfg(feature = "chat")]
use crate::{
    chat_agent,
    chat_agent::{ChatAgent, ChatEvent},
    chat_panel::{ChatState, ChatVoice},
    chat_tools::{ToolJob, ToolRunner},
};
use crate::ai_service::{ServiceReply, ServiceRunner};
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::{ServiceCall, ToolResult};
use makepad_app_module::{ExecOutcome, ReplySink};

#[cfg(not(feature = "chat"))]
pub(crate) mod no_chat {
    use makepad_widgets::*;

    script_mod! {
        use mod.prelude.widgets.*
        mod.widgets.MpfChatPanel = View{visible: false width: 0 height: 0}
    }
}

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let ToolButton = RoundedView{
        draw_bg +: {color: #0000 border_size: 0 border_radius: 7.0}
        width: 30
        height: 30
        flow: Overlay
        align: Align{x: 0.5 y: 0.5}
        cursor: MouseCursor.Hand
        btn_sel := RoundedView{
            visible: false
            width: Fill
            height: Fill
            draw_bg +: {color: mod.mpf.sel_soft border_radius: 6.0}
        }
    }

    // One segment of the phone's view switch: a 48 pt hit row around a
    // 40 pt pill, lit (`seg_pill` colour) when its view is on screen.
    // The three share the control's width, so the row fits a 360 pt phone
    // with every label whole.
    let PhoneSegment = View{
        width: Fill
        height: 48
        align: Align{y: 0.5}
        cursor: MouseCursor.Hand
        seg_pill := RoundedView{
            width: Fill
            height: 40
            padding: Inset{left: 6 right: 6}
            align: Align{x: 0.5 y: 0.5}
            draw_bg +: {color: #0000 border_size: 0 border_radius: 10.0}
            seg_label := Label{
                padding: 0
                draw_text +: {
                    color: mod.theme.color_text
                    text_style: theme.font_regular{font_size: 10.5}
                }
            }
        }
    }

    let SideItem = RoundedView{
        width: Fill
        height: 32
        flow: Right spacing: 9
        padding: Inset{left: 10 right: 8}
        align: Align{y: 0.5}
        cursor: MouseCursor.Hand
        draw_bg +: {color: #0000 border_radius: 7.0}
        side_icon := Icon{
            icon_walk: Walk{width: 16 height: 16}
            draw_icon +: {color: theme.color_focus}
        }
        side_title := Label{
            width: Fill
            max_lines: 1
            text_overflow: TextOverflow.Ellipsis
            draw_text +: {
                color: mod.theme.color_text
                text_style: theme.font_regular{font_size: 10.0}
            }
        }
        side_badge := Label{
            visible: false
            padding: 0
            draw_text +: {color: mod.mpf.fg_dim text_style: theme.font_bold{font_size: 8.5}}
        }
    }

    mod.widgets.FilesVolume = RoundedView{
        width: Fill height: 62
        flow: Down
        padding: Inset{left: 10 right: 8 bottom: 6}
        cursor: MouseCursor.Hand
        draw_bg +: {color: #0000 border_radius: 7.0}
        volume := SideItem{
            padding: 0
            side_icon.draw_icon.svg: crate_resource("self://resources/icons/network.svg")
        }
        detail := Label{
            width: Fill height: 20 max_lines: 1 text_overflow: TextOverflow.Ellipsis
            padding: Inset{left: 3}
            draw_text +: {color: mod.mpf.fg_dim text_style: theme.font_regular{font_size: 8.5}}
        }
        track := RoundedView{
            width: Fill height: 4
            draw_bg +: {color: theme.color_bevel_outset_2 border_radius: 2.0}
            used := RoundedView{
                width: 0 height: 4 draw_bg +: {color: theme.color_focus border_radius: 2.0}
            }
        }
    }

    let BookmarkItem = RoundedView{
        visible: false
        width: Fill height: 32
        flow: Right spacing: 10
        padding: Inset{left: 11 right: 8}
        align: Align{y: 0.5}
        cursor: MouseCursor.Hand
        draw_bg +: {color: #0000 border_radius: 7.0}
        bm_icon := Icon{
            icon_walk: Walk{width: 13 height: 13}
            draw_icon +: {
                svg: crate_resource("self://resources/icons/bookmark.svg")
                color: mod.mpf.fg_dim
            }
        }
        bm_title := Label{
            width: Fill
            max_lines: 1
            text_overflow: TextOverflow.Ellipsis
            draw_text +: {
                color: mod.theme.color_text
                text_style: theme.font_regular{font_size: 10.0}
            }
        }
        bm_remove := View{
            visible: false
            width: 18
            height: 18
            align: Align{x: 0.5 y: 0.5}
            cursor: MouseCursor.Hand
            Icon{
                icon_walk: Walk{width: 9 height: 9}
                draw_icon +: {
                    svg: crate_resource("self://resources/icons/close.svg")
                    color: mod.mpf.fg_dim
                }
            }
        }
    }

    let SectionLabel = Label{
        height: 26
        padding: Inset{left: 10 top: 8}
        draw_text +: {
            color: mod.mpf.fg_dim
            text_style: theme.font_regular{font_size: 8.5}
        }
    }

    let Divider = View{
        width: Fill
        height: 13
        align: Align{y: 0.5}
        SolidView{
            width: Fill
            height: 1
            margin: Inset{left: 16 right: 16}
            draw_bg +: {color: mod.theme.color_bevel_outset_2}
        }
    }

    let MenuRow = View{
        width: Fill
        height: 28
        flow: Right
        spacing: 8
        padding: Inset{left: 14 right: 14}
        align: Align{y: 0.5}
        cursor: MouseCursor.Hand
        // A tick is an icon like every other mark in this app: the UI font
        // draws U+2713 as something closer to a radical sign.
        menu_check := View{
            visible: false
            width: 10
            height: 10
            align: Align{x: 0.5 y: 0.5}
            Icon{
                icon_walk: Walk{width: 9 height: 9}
                draw_icon +: {
                    svg: crate_resource("self://resources/icons/check.svg")
                    color: mod.theme.color_focus
                }
            }
        }
        menu_gap := View{
            width: 10
            height: 1
        }
        menu_label := Label{
            width: Fill
            draw_text +: {
                color: mod.theme.color_text
                text_style: theme.font_regular{font_size: 10.0}
            }
        }
    }

    /** One row of the filter popup's legend: swatch, kind, live bytes.
     * Clicking it IS the filter toggle for that kind. */
    let LegendRow = SolidView{
        width: Fill
        height: 22
        flow: Right
        spacing: 8
        padding: Inset{left: 8 right: 8}
        align: Align{y: 0.5}
        cursor: MouseCursor.Hand
        draw_bg +: {color: #00000000}
        lg_swatch := SolidView{
            width: 10
            height: 10
            draw_bg +: {color: #x565f89}
        }
        lg_name := Label{
            width: Fill
            draw_text +: {
                color: mod.theme.color_text
                text_style: theme.font_regular{font_size: 9.5}
            }
        }
        lg_bytes := Label{
            draw_text +: {
                color: mod.mpf.fg_dim
                text_style: theme.font_regular{font_size: 9.5}
            }
        }
    }

    /** One "modified within" choice. The box is the text plus the same
     * padding on every side, so the highlight is centred by construction —
     * a fixed height had the label riding low in it. */
    let AgeChip = SolidView{
        width: Fit
        height: Fit
        padding: Inset{left: 5 right: 5 top: 3 bottom: 3}
        cursor: MouseCursor.Hand
        draw_bg +: {color: #00000000}
        chip_label := Label{
            draw_text +: {
                color: mod.mpf.fg_dim
                text_style: theme.font_regular{font_size: 9.0}
            }
        }
    }

    let Crumb = View{
        width: Fit
        height: 24
        padding: Inset{left: 8 right: 8}
        align: Align{y: 0.5}
        cursor: MouseCursor.Hand
        crumb_title := Label{
            max_lines: 1
            draw_text +: {
                color: mod.theme.color_text
                text_style: theme.font_regular{font_size: 10.0}
            }
        }
    }

    let CrumbSep = Label{
        text: "›"
        draw_text +: {
            color: mod.mpf.fg_dim
            text_style: theme.font_regular{font_size: 10.0}
        }
    }

    let TabItem = RoundedView{
        visible: false
        width: Fill height: 26
        flow: Right spacing: 4
        padding: Inset{left: 12 right: 6}
        align: Align{y: 0.5}
        cursor: MouseCursor.Hand
        draw_bg +: {color: #0000 border_radius: 7.0}
        tab_title := Label{
            width: Fill
            max_lines: 1
            text_overflow: TextOverflow.Ellipsis
            draw_text +: {
                color: mod.theme.color_text
                text_style: theme.font_regular{font_size: 9.5}
            }
        }
        tab_close := View{
            width: 18
            height: 18
            align: Align{x: 0.5 y: 0.5}
            cursor: MouseCursor.Hand
            Icon{
                icon_walk: Walk{width: 9 height: 9}
                draw_icon +: {
                    svg: crate_resource("self://resources/icons/close.svg")
                    color: mod.mpf.fg_dim
                }
            }
        }
    }

    // One line of the properties panel: a quiet key over its value.
    let PropRow = View{
        width: Fill
        height: Fit
        flow: Down
        spacing: 2
        padding: Inset{left: 16 right: 16 top: 3 bottom: 3}
        prop_key := Label{
            draw_text +: {
                color: mod.mpf.fg_dim
                text_style: theme.font_regular{font_size: 8.5}
            }
        }
        prop_value := Label{
            width: Fill
            draw_text +: {
                color: mod.theme.color_text_hover
                text_style: theme.font_regular{font_size: 9.5}
            }
        }
    }

    let CtxRow = View{
        visible: false
        width: Fill
        height: Fit
        flow: Down
        ctx_line := SolidView{
            visible: false
            width: Fill
            height: 1
            margin: Inset{left: 10 right: 10 top: 4 bottom: 4}
            draw_bg +: {color: mod.theme.color_bevel_outset_2}
        }
        ctx_body := RoundedView{
            width: Fill
            height: 24
            flow: Right
            spacing: 12
            padding: Inset{left: 14 right: 14}
            align: Align{y: 0.5}
            cursor: MouseCursor.Hand
            draw_bg +: {color: #0000 border_radius: 5.0}
            ctx_label := Label{
                width: Fill
                max_lines: 1
                text_overflow: TextOverflow.Ellipsis
                draw_text +: {
                    color: mod.theme.color_text
                    text_style: theme.font_regular{font_size: 9.5}
                }
            }
            ctx_hint := Label{
                draw_text +: {
                    color: mod.mpf.fg_dim
                    text_style: theme.font_regular{font_size: 8.5}
                }
            }
        }
    }

    let CtxPanel = GaussRoundedView{
        width: 268
        height: Fit
        flow: Down
        padding: Inset{left: 5 right: 5 top: 5 bottom: 5}
        draw_bg +: {
            corner_radius: 5.0
            border_width: 1.0 border_alpha: 0.10 border_color: theme.color_text
            tint_color: theme.color_bg_app tint_alpha: 0.86 fallback_color: theme.color_bg_app
        }
    }

    let DialogButton = RectView{
        width: Fit
        height: 28
        padding: Inset{left: 16 right: 16}
        align: Align{x: 0.5 y: 0.5}
        cursor: MouseCursor.Hand
        draw_bg +: {
            color: mod.theme.color_fg_app
            border_color: mod.theme.color_bevel_outset_2
            border_size: 1.0
        }
        dlg_label := Label{
            draw_text +: {
                color: mod.theme.color_text_hover
                text_style: theme.font_regular{font_size: 9.5}
            }
        }
    }

    let DialogField = View{
        width: Fill
        height: Fit
        flow: Down
        spacing: 4
        padding: Inset{top: 6 bottom: 6}
        field_key := Label{
            draw_text +: {
                color: mod.mpf.fg_dim
                text_style: theme.font_regular{font_size: 8.5}
            }
        }
        field_box := View{
            width: Fill
            height: 26
            field_input := MpfInput{}
        }
    }

    mod.widgets.BreadcrumbsBase = #(Breadcrumbs::register_widget(vm))
    mod.widgets.Breadcrumbs = set_type_default() do mod.widgets.BreadcrumbsBase{
        width: Fit
        height: Fill
        flow: Right
        spacing: 1
        align: Align{y: 0.5}
        clip_x: true
        c0 := Crumb{}
        s0 := CrumbSep{}
        c1 := Crumb{}
        s1 := CrumbSep{}
        c2 := Crumb{}
        s2 := CrumbSep{}
        c3 := Crumb{}
        s3 := CrumbSep{}
        c4 := Crumb{}
        s4 := CrumbSep{}
        c5 := Crumb{}
    }

    mod.widgets.PrintSheetRegistered = #(makepad_print_ui::register(vm))
    mod.widgets.FilesViewBase = #(FilesView::register_widget(vm))
    mod.widgets.FilesView = set_type_default() do mod.widgets.FilesViewBase{
        width: Fill
        height: Fill
        flow: Overlay
                    app_bg := SolidView{
                        width: Fill
                        height: Fill
                        flow: Down
                        draw_bg +: {color: mod.theme.color_bg_app}

                        top_bar := SolidView{
                            width: Fill
                            height: 46
                            flow: Right
                            spacing: 4
                            padding: Inset{left: 12 right: 12}
                            align: Align{y: 0.5}
                            draw_bg +: {color: theme.color_outset}

                            back_button := ToolButton{
                                a11y: {role: "button" label: "Back"}
                                tool_icon := Icon{
                                    icon_walk: Walk{width: 18 height: 18}
                                    draw_icon +: {
                                        svg: crate_resource("self://resources/icons/back.svg")
                                        color: mod.theme.color_text
                                    }
                                }
                            }
                            forward_button := ToolButton{
                                a11y: {role: "button" label: "Forward"}
                                tool_icon := Icon{
                                    icon_walk: Walk{width: 18 height: 18}
                                    draw_icon +: {
                                        svg: crate_resource("self://resources/icons/forward.svg")
                                        color: mod.theme.color_text
                                    }
                                }
                            }

                            path_box := RoundedView{
                                width: Fill
                                height: 34
                                flow: Right
                                margin: Inset{left: 4 right: 8}
                                padding: Inset{left: 5 right: 5}
                                align: Align{y: 0.5}
                                draw_bg +: {
                                    color: mod.theme.color_bg_app
                                    border_color: theme.color_bevel_outset_2
                                    border_size: 0.75
                                    border_radius: theme.corner_radius
                                }
                                // Click the folder title to edit the path.
                                crumb_box := View{
                                    width: Fill
                                    height: Fill
                                    align: Align{y: 0.5}
                                    cursor: MouseCursor.Text
                                    folder_title := Label{
                                        width: Fill max_lines: 1 text_overflow: TextOverflow.Ellipsis
                                        padding: Inset{left: 8}
                                        draw_text +: {color: theme.color_text text_style: theme.font_bold{font_size: 11.5}}
                                    }
                                }
                                path_edit_box := View{
                                    visible: false
                                    width: Fill
                                    height: Fill
                                    path_edit := MpfInput{
                                        empty_text: "Type a path"
                                        draw_bg +: {
                                            border_size: uniform(0.0)
                                        }
                                    }
                                }
                                search_box := View{
                                    visible: false
                                    width: Fill
                                    height: Fill
                                    search_input := MpfInput{
                                        empty_text: "Search this folder"
                                        draw_bg +: {
                                            border_size: uniform(0.0)
                                        }
                                    }
                                }
                            }

                            view_modes := RoundedView{
                                width: Fit height: 34 flow: Right spacing: 2
                                align: Align{y: 0.5}
                                padding: Inset{left: 2 right: 2}
                                draw_bg +: {color: theme.color_inset border_radius: 7.0}
                                margin: Inset{left: 4 right: 4}
                                icons_button := ToolButton{
                                    a11y: {role: "button" label: "Icon view"}
                                    Icon{
                                        icon_walk: Walk{width: 18 height: 18}
                                        draw_icon +: {
                                            svg: crate_resource("self://resources/icons/grid.svg")
                                            color: mod.theme.color_text
                                        }
                                    }
                                }
                                list_button := ToolButton{
                                    a11y: {role: "button" label: "List view"}
                                    Icon{
                                        icon_walk: Walk{width: 18 height: 18}
                                        draw_icon +: {
                                            svg: crate_resource("self://resources/icons/list.svg")
                                            color: mod.theme.color_text
                                        }
                                    }
                                }
                                columns_button := ToolButton{
                                    a11y: {role: "button" label: "Columns view"}
                                    Icon{
                                        icon_walk: Walk{width: 18 height: 18}
                                        draw_icon +: {
                                            svg: crate_resource("self://resources/icons/compact.svg")
                                            color: mod.theme.color_text
                                        }
                                    }
                                }
                                gallery_button := ToolButton{
                                    a11y: {role: "button" label: "Gallery view"}
                                    Icon{
                                        icon_walk: Walk{width: 18 height: 18}
                                        draw_icon +: {
                                            svg: crate_resource("self://resources/icons/image.svg")
                                            color: mod.theme.color_text
                                        }
                                    }
                                }
                                proj_flat := ToolButton{
                                    a11y: {role: "button" label: "Flat map"}
                                    Icon{
                                        icon_walk: Walk{width: 18 height: 18}
                                        draw_icon +: {
                                            svg: crate_resource("self://resources/icons/treemap.svg")
                                            color: mod.theme.color_text
                                        }
                                    }
                                }
                                proj_ortho := ToolButton{
                                    a11y: {role: "button" label: "Tilted map"}
                                    Icon{
                                        icon_walk: Walk{width: 18 height: 18}
                                        draw_icon +: {
                                            svg: crate_resource("self://resources/icons/treemap25.svg")
                                            color: mod.theme.color_text
                                        }
                                    }
                                }
                                proj_persp := ToolButton{
                                    a11y: {role: "button" label: "3D map"}
                                    Icon{
                                        icon_walk: Walk{width: 18 height: 18}
                                        draw_icon +: {
                                            svg: crate_resource("self://resources/icons/treemap3d.svg")
                                            color: mod.theme.color_text
                                        }
                                    }
                                }

                            }
                            search_button := ToolButton{
                                a11y: {role: "button" label: "Search"}
                                tool_icon := Icon{
                                    icon_walk: Walk{width: 18 height: 18}
                                    draw_icon +: {
                                        svg: crate_resource("self://resources/icons/search.svg")
                                        color: mod.theme.color_text
                                    }
                                }
                            }
                            storage_button := ToolButton{
                                a11y: {role: "button" label: "Storage options"}
                                visible: false
                                tool_icon := Icon{
                                    icon_walk: Walk{width: 18 height: 18}
                                    draw_icon +: {
                                        svg: crate_resource("self://resources/icons/filter.svg")
                                        color: mod.theme.color_text
                                    }
                                }
                            }
                            menu_button := ToolButton{
                                a11y: {role: "button" label: "Menu"}
                                tool_icon := Icon{
                                    icon_walk: Walk{width: 18 height: 18}
                                    draw_icon +: {
                                        svg: crate_resource("self://resources/icons/menu-dots.svg")
                                        color: mod.theme.color_text
                                    }
                                }
                            }
                        }

                        // Browse is its own action; the three views are one
                        // segmented control whose current segment is lit.
                        phone_navigation := View{
                            visible: false width: Fill height: Fit
                            flow: Right spacing: 8 padding: Inset{left: 16 right: 16 bottom: 8}
                            align: Align{y: 0.5}
                            phone_places := Button{text: "Browse" height: 48 padding: Inset{left: 12 right: 12} draw_text.text_style.font_size: 10.5}
                            phone_modes := RoundedView{
                                width: Fill height: 48 flow: Right spacing: 0 padding: Inset{left: 4 right: 4} align: Align{y: 0.5}
                                draw_bg +: {color: theme.color_inset border_size: 0 border_radius: 12.0}
                                phone_icons := PhoneSegment{seg_pill.seg_label.text: "Icons"}
                                phone_list := PhoneSegment{seg_pill.seg_label.text: "List"}
                                phone_map := PhoneSegment{seg_pill.seg_label.text: "Storage"}
                            }
                        }
                        tab_strip := SolidView{
                            visible: false
                            width: Fill
                            height: 32
                            flow: Right spacing: 3
                            align: Align{y: 0.5}
                            padding: Inset{left: 8 right: 8}
                            draw_bg +: {color: mod.theme.color_bg_app}
                            tab0 := TabItem{}
                            tab1 := TabItem{}
                            tab2 := TabItem{}
                            tab3 := TabItem{}
                            tab4 := TabItem{}
                            tab5 := TabItem{}
                            tab6 := TabItem{}
                            tab7 := TabItem{}
                        }

                        body_row := View{
                            width: Fill
                            height: Fill
                            flow: Right
                            align: Align{y: 0.5}

                            sidebar := View{
                                width: 212 height: Fill
                                glass_side := GaussRoundedView{
                                    width: Fill height: Fill
                                    draw_bg +: {corner_radius: 0.0 tint_alpha: 0.32 fallback_color: theme.color_bg_container}
                                    side_scroll := ScrollYView{
                                        width: Fill height: Fill flow: Down
                                        padding: Inset{left: 8 right: 8 top: 8 bottom: 12}
                                        SectionLabel{text: "FAVORITES"}
                                        recent_item := SideItem{
                                            a11y: {role: "button" label: "Recents"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/clock.svg")}}
                                            side_title +: {text: "Recents"}
                                        }
                                        desktop_item := SideItem{
                                            a11y: {role: "button" label: "Desktop"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/folder.svg")}}
                                            side_title +: {text: "Desktop"}
                                        }
                                        documents_item := SideItem{
                                            a11y: {role: "button" label: "Documents"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/file.svg")}}
                                            side_title +: {text: "Documents"}
                                        }
                                        downloads_item := SideItem{
                                            a11y: {role: "button" label: "Downloads"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/folder.svg")}}
                                            side_title +: {text: "Downloads"}
                                        }
                                        projects_item := SideItem{
                                            a11y: {role: "button" label: "Projects"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/code.svg")}}
                                            side_title +: {text: "Projects"}
                                        }
                                        home_item := SideItem{
                                            a11y: {role: "button" label: "Home"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/home.svg")}}
                                            side_title +: {text: "Home"}
                                        }
                                        trash_item := SideItem{
                                            a11y: {role: "button" label: "Trash"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/trash.svg")}}
                                            side_title +: {text: "Trash"}
                                        }
                                        Divider{}
                                        SectionLabel{text: "LOCATIONS"}
                                        root_item := SideItem{
                                            a11y: {role: "button" label: "MakepadOS"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/network.svg")}}
                                            side_title +: {text: "MakepadOS"}
                                        }
                                        source_item := SideItem{
                                            a11y: {role: "button" label: "Source"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/code.svg")}}
                                            side_title +: {text: "Source"}
                                        }
                                        vault_item := SideItem{
                                            a11y: {role: "button" label: "Vault"}
                                            side_icon +: {draw_icon +: {svg: crate_resource("self://resources/icons/bookmark.svg")}}
                                            side_title +: {text: "Vault"}
                                        }
                                        volumes := View{width: Fill height: Fit flow: Down}
                                        bookmark_heading := View{
                                            width: Fill height: Fit flow: Down
                                            Divider{}
                                            SectionLabel{text: "BOOKMARKS"}
                                        }
                                        bm0 := BookmarkItem{}
                                        bm1 := BookmarkItem{}
                                        bm2 := BookmarkItem{}
                                        bm3 := BookmarkItem{}
                                        bm4 := BookmarkItem{}
                                        bm5 := BookmarkItem{}
                                        bm6 := BookmarkItem{}
                                        bm7 := BookmarkItem{}
                                        bm8 := BookmarkItem{}
                                        bm9 := BookmarkItem{}
                                        bm10 := BookmarkItem{}
                                        bm11 := BookmarkItem{}
                                        pin_space := Label{
                                            width: Fill height: 32 padding: Inset{left: 10}
                                            align: Align{y: 0.5} text: "Drag folders here"
                                            draw_text +: {color: mod.mpf.fg_dim text_style: theme.font_regular{font_size: 9}}
                                        }
                                    }
                                }
                            }

                            content_bg := SolidView{
                                width: Fill
                                height: Fill
                                flow: Down
                                draw_bg +: {color: mod.mpf.canvas}

                                trash_banner := GaussRoundedView{
                                    visible: false width: Fill height: 46 flow: Right spacing: 8
                                    align: Align{y: 0.5}
                                    padding: Inset{left: 16 right: 12}
                                    draw_bg +: {corner_radius: 8.0 tint_alpha: 0.32 fallback_color: theme.color_bg_container}
                                    Label{text: "Trash" width: Fill draw_text.text_style: theme.font_bold{font_size: 12}}
                                    put_back := Button{text: "Put Back" height: 28}
                                    empty_trash := Button{text: "Empty…" height: 28}
                                }
                                vault_card := View{
                                    visible: false width: Fill height: Fill flow: Down
                                    align: Align{x: 0.5 y: 0.5} spacing: 12
                                    Label{text: "Vault is locked" draw_text.text_style: theme.font_bold{font_size: 16}}
                                    Label{text: "Unlock to view your private files."}
                                    unlock := Button{text: "Unlock Vault"}
                                }
                                empty_label := Label{
                                    visible: false
                                    width: Fill
                                    height: 46
                                    padding: Inset{left: 20}
                                    text: "This folder is empty"
                                    draw_text +: {
                                        color: mod.mpf.fg_dim
                                        text_style: theme.font_regular{font_size: 10.0}
                                    }
                                }

                                map_row := View{
                                    width: Fill
                                    height: Fill
                                    flow: Right
                                    align: Align{y: 0.5}
                                    contents := mod.widgets.FileContents{}
                                    // The filter, docked: everything in it
                                    // applies live, and the map tweens right
                                    // beside it while you fiddle.
                                    map_side := SolidView{
                                        visible: false
                                        width: 258
                                        height: Fill
                                        draw_bg +: {color: mod.theme.color_bg_container}
                                        ScrollYView{
                                            width: Fill
                                            height: Fill
                                            flow: Down
                                            spacing: 6
                                            padding: Inset{left: 10 right: 10 top: 10 bottom: 10}
                                            Label{
                                                text: "FILTER"
                                                draw_text +: {
                                                    color: mod.mpf.fg_dim
                                                    text_style: theme.font_regular{font_size: 8.5}
                                                }
                                            }
                                            filter_query := MpfInput{
                                                width: Fill
                                                height: 26
                                                empty_text: "name, .ext, >100mb, <7d"
                                            }
                                            View{
                                                width: Fill
                                                height: Fit
                                                flow: Right
                                                spacing: 8
                                                align: Align{y: 0.5}
                                                filter_size_label := Label{
                                                    width: 96
                                                    text: "any size"
                                                    draw_text +: {
                                                        color: mod.mpf.fg_dim
                                                        text_style: theme.font_regular{font_size: 9.0}
                                                    }
                                                }
                                                filter_size := Slider{
                                                    width: Fill
                                                    height: 18
                                                    text: ""
                                                }
                                            }
                                            filter_age_row := View{
                                                width: Fill
                                                height: Fit
                                                flow: Right
                                                spacing: 2
                                                align: Align{y: 0.5}
                                                filter_age_hint := Label{
                                                    margin: Inset{right: 4}
                                                    text: "new:"
                                                    draw_text +: {
                                                        color: mod.mpf.fg_dim
                                                        text_style: theme.font_regular{font_size: 9.0}
                                                    }
                                                }
                                                filter_age0 := AgeChip{chip_label +: {text: "any"}}
                                                filter_age1 := AgeChip{chip_label +: {text: "1d"}}
                                                filter_age2 := AgeChip{chip_label +: {text: "3d"}}
                                                filter_age3 := AgeChip{chip_label +: {text: "1w"}}
                                                filter_age4 := AgeChip{chip_label +: {text: "1mo"}}
                                                filter_age5 := AgeChip{chip_label +: {text: "1y"}}
                                            }
                                            Hr{}
                                            filter_kind0 := LegendRow{}
                                            filter_kind1 := LegendRow{}
                                            filter_kind2 := LegendRow{}
                                            filter_kind3 := LegendRow{}
                                            filter_kind4 := LegendRow{}
                                            filter_kind5 := LegendRow{}
                                            filter_kind6 := LegendRow{}
                                            filter_clear := View{
                                                width: Fill
                                                height: 20
                                                align: Align{x: 1.0 y: 0.5}
                                                cursor: MouseCursor.Hand
                                                clear_label := Label{
                                                    text: "clear all"
                                                    draw_text +: {
                                                        color: mod.theme.color_focus
                                                        text_style: theme.font_regular{font_size: 9.0}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }

                                progress_row := SolidView{
                                    visible: false
                                    width: Fill
                                    height: 30
                                    flow: Right
                                    spacing: 12
                                    padding: Inset{left: 16 right: 12}
                                    align: Align{y: 0.5}
                                    draw_bg +: {color: mod.theme.color_fg_app}
                                    progress_track := SolidView{
                                        width: 150
                                        height: 6
                                        draw_bg +: {color: mod.theme.color_bevel_outset_2}
                                        progress_fill := SolidView{
                                            width: 0
                                            height: Fill
                                            draw_bg +: {color: mod.theme.color_focus}
                                        }
                                    }
                                    progress_label := Label{
                                        width: Fill
                                        max_lines: 1
                                        text_overflow: TextOverflow.Ellipsis
                                        draw_text +: {
                                            color: mod.theme.color_text
                                            text_style: theme.font_regular{font_size: 8.5}
                                        }
                                    }
                                    progress_cancel := View{
                                        width: Fit
                                        height: 22
                                        padding: Inset{left: 10 right: 10}
                                        align: Align{y: 0.5}
                                        cursor: MouseCursor.Hand
                                        Label{
                                            text: "Cancel"
                                            draw_text +: {
                                                color: mod.theme.color_focus
                                                text_style: theme.font_regular{font_size: 8.5}
                                            }
                                        }
                                    }
                                }

                                path_bar := SolidView{
                                    width: Fill height: 32 flow: Right spacing: 8
                                    padding: Inset{left: 8 right: 12}
                                    align: Align{y: 0.5}
                                    draw_bg +: {color: theme.color_bg_container}
                                    bottom_path := mod.widgets.Breadcrumbs{width: Fill}
                                    lock_badge := RoundedView{
                                        visible: false width: Fit height: 21
                                        align: Align{y: 0.5} padding: Inset{left: 8 right: 8}
                                        draw_bg +: {color: theme.color_inset border_radius: 8.0}
                                        Label{text: "🔒 Read only" draw_text.text_style.font_size: 9}
                                    }
                                    item_count := Label{draw_text +: {color: mod.mpf.fg_dim text_style: theme.font_regular{font_size: 9}}}
                                    icon_zoom := SliderFader{width: 94 height: 22 margin: 0 text: "" cap_size: 12.0}
                                }
                                status_bar := SolidView{
                                    width: Fill
                                    height: 24
                                    padding: Inset{left: 16 right: 16}
                                    align: Align{y: 0.5}
                                    draw_bg +: {color: mod.theme.color_bg_container}
                                    status_label := Label{
                                        width: Fill
                                        max_lines: 1
                                        text_overflow: TextOverflow.Ellipsis
                                        text: "Loading…"
                                        draw_text +: {
                                            color: mod.mpf.fg_dim
                                            text_style: theme.font_regular{font_size: 9}
                                        }
                                    }
                                }
                            }

                            props_panel := GaussRoundedView{
                                visible: false
                                width: 306
                                height: Fill
                                flow: Down
                                draw_bg +: {corner_radius: 0.0 tint_alpha: 0.32 fallback_color: theme.color_bg_container}
                                props_header := SolidView{
                                    width: Fill
                                    height: 36
                                    flow: Right
                                    padding: Inset{left: 16 right: 10}
                                    align: Align{y: 0.5}
                                    draw_bg +: {color: mod.theme.color_fg_app}
                                    Label{
                                        width: Fill
                                        text: "Inspector"
                                        draw_text +: {
                                            color: mod.theme.color_text_hover
                                            text_style: theme.font_bold{font_size: 10.0}
                                        }
                                    }
                                    props_close := View{
                                        width: 20
                                        height: 20
                                        align: Align{x: 0.5 y: 0.5}
                                        cursor: MouseCursor.Hand
                                        Icon{
                                            icon_walk: Walk{width: 10 height: 10}
                                            draw_icon +: {
                                                svg: crate_resource("self://resources/icons/close.svg")
                                                color: mod.mpf.fg_dim
                                            }
                                        }
                                    }
                                }
                                props_scroll := ScrollYView{
                                    width: Fill
                                    height: Fill
                                    flow: Down
                                    inspector := QuickLookPane{
                                        width: Fill height: 220
                                        enable_playback: false
                                        glass.header.close_file.visible: false
                                    }
                                    prop_volume := PropRow{visible: false prop_key.text: "VOLUME"}
                                    prop_origin := PropRow{
                                        visible: false prop_key.text: "QUARANTINE ORIGIN"
                                        clear_quarantine := Button{text: "Clear Quarantine" height: 28}
                                    }
                                    prop_name := PropRow{prop_key +: {text: "NAME"}}
                                    prop_kind := PropRow{prop_key +: {text: "KIND"}}
                                    prop_size := PropRow{
                                        prop_key +: {text: "SIZE"}
                                        prop_spinner := LoadingSpinner{
                                            visible: false
                                            width: 18
                                            height: 18
                                        }
                                    }
                                    prop_modified := PropRow{prop_key +: {text: "MODIFIED"}}
                                    prop_created := PropRow{prop_key +: {text: "CREATED"}}
                                    prop_permissions := PropRow{prop_key +: {text: "PERMISSIONS"}}
                                    prop_path := PropRow{prop_key +: {text: "WHERE"}}
                                    prop_opens := PropRow{prop_key +: {text: "OPEN WITH"}}
                                }
                            }

                            chat_panel := mod.widgets.MpfChatPanel{}
                        }
                    }

                    column_menu := View{
                        visible: false
                        width: Fill
                        height: Fill
                        align: Align{x: 1.0 y: 0.0}
                        padding: Inset{top: 50 right: 10}
                        menu_panel := RectView{
                            width: 210
                            height: Fit
                            flow: Down
                            padding: Inset{top: 6 bottom: 6}
                            draw_bg +: {
                                color: mod.theme.color_bg_container
                                border_color: mod.theme.color_bevel_outset_2
                                border_size: 1.0
                            }
                            menu_title := Label{
                                height: 26
                                padding: Inset{left: 14}
                                text: "COLUMNS"
                                draw_text +: {
                                    color: mod.mpf.fg_dim
                                    text_style: theme.font_regular{font_size: 8.5}
                                }
                            }
                            menu_size := MenuRow{}
                            menu_kind := MenuRow{}
                            menu_modified := MenuRow{}
                            menu_created := MenuRow{}
                            menu_permissions := MenuRow{}
                        }
                    }

                    context_menu := View{
                        visible: false
                        width: Fill
                        height: Fill
                        align: Align{x: 0.0 y: 0.0}
                        padding: Inset{left: 0 top: 0}
                        ctx_panel := CtxPanel{
                            ctx0 := CtxRow{}
                            ctx1 := CtxRow{}
                            ctx2 := CtxRow{}
                            ctx3 := CtxRow{}
                            ctx4 := CtxRow{}
                            ctx5 := CtxRow{}
                            ctx6 := CtxRow{}
                            ctx7 := CtxRow{}
                            ctx8 := CtxRow{}
                            ctx9 := CtxRow{}
                            ctx10 := CtxRow{}
                            ctx11 := CtxRow{}
                            ctx12 := CtxRow{}
                            ctx13 := CtxRow{}
                        }
                    }

                    context_submenu := View{
                        visible: false
                        width: Fill
                        height: Fill
                        align: Align{x: 0.0 y: 0.0}
                        padding: Inset{left: 0 top: 0}
                        ctx_sub_panel := CtxPanel{
                            sub0 := CtxRow{}
                            sub1 := CtxRow{}
                            sub2 := CtxRow{}
                            sub3 := CtxRow{}
                        }
                    }

                    batch_dialog := SolidView{
                        visible: false
                        width: Fill
                        height: Fill
                        align: Align{x: 0.5 y: 0.5}
                        draw_bg +: {color: #x0b0b10cc}
                        batch_panel := RectView{
                            width: 540
                            height: Fit
                            flow: Down
                            padding: Inset{left: 20 right: 20 top: 16 bottom: 16}
                            draw_bg +: {
                                color: mod.theme.color_bg_container
                                border_color: mod.theme.color_bevel_outset_2
                                border_size: 1.0
                            }
                            batch_title := Label{
                                text: "Rename 0 files"
                                draw_text +: {
                                    color: mod.theme.color_text_hover
                                    text_style: theme.font_regular{font_size: 11.0}
                                }
                            }
                            batch_find := DialogField{
                                field_key +: {text: "FIND"}
                                field_box +: {field_input +: {empty_text: "text in the current names"}}
                            }
                            batch_replace := DialogField{
                                field_key +: {text: "REPLACE WITH"}
                                field_box +: {field_input +: {empty_text: "what to put there instead"}}
                            }
                            batch_pattern := DialogField{
                                field_key +: {text: "OR A PATTERN — {name} IS THE OLD NAME, ### THE NUMBER"}
                                field_box +: {field_input +: {empty_text: "shot-###"}}
                            }
                            batch_preview := Label{
                                width: Fill
                                height: Fit
                                margin: Inset{top: 10 bottom: 10}
                                draw_text +: {
                                    color: mod.mpf.fg_dim
                                    text_style: theme.font_code{font_size: 8.5}
                                }
                            }
                            batch_buttons := View{
                                width: Fill
                                height: Fit
                                flow: Right
                                spacing: 10
                                align: Align{x: 1.0}
                                batch_cancel := DialogButton{dlg_label +: {text: "Cancel"}}
                                batch_apply := DialogButton{
                                    dlg_label +: {text: "Rename"}
                                    draw_bg +: {
                                        color: mod.theme.color_bg_highlight
                                        border_color: mod.theme.color_focus
                                    }
                                }
                            }
                        }
                    }

                    drop_mark := RoundedView{
                        visible: false width: 1 height: 1
                        draw_bg +: {color: #x0a84ff26 border_color: #x0a84ff border_radius: 7.0 border_size: 1.5}
                    }

                    confirm_layer := SolidView{
                        visible: false width: Fill height: Fill
                        draw_bg +: {color: #x00000055}
                        align: Align{x: 0.5 y: 0.5}
                        confirm_card := RoundedView{
                            width: 320 height: Fit flow: Down spacing: 12 padding: 18
                            draw_bg +: {color: theme.color_bg_app border_radius: 14.0 border_size: 1.0 border_color: theme.color_bevel_outset_2}
                            confirm_title := Label{width: Fill draw_text.text_style: theme.font_bold{font_size: 13}}
                            Label{width: Fill text: "This action can’t be undone."}
                            View{
                                width: Fill height: Fit flow: Right spacing: 10
                                align: Align{x: 1.0 y: 0.5}
                                cancel_delete := Button{text: "Cancel"}
                                confirm_delete := Button{text: "Delete" draw_text.color: theme.color_error}
                            }
                        }
                    }

                    quick_look := QuickLookSheet{}
                    demo_look := SolidView{
                        visible: false
                        width: Fill
                        height: Fill
                        align: Align{x: 0.5 y: 0.5}
                        draw_bg +: {color: #x0b0b10cc}
                        ql_panel := RectView{
                            width: 780
                            height: 560
                            flow: Down
                            draw_bg +: {
                                color: mod.theme.color_bg_container
                                border_color: mod.theme.color_bevel_outset_2
                                border_size: 1.0
                            }
                            ql_header := SolidView{
                                width: Fill
                                height: 36
                                flow: Right
                                padding: Inset{left: 14 right: 14}
                                align: Align{y: 0.5}
                                draw_bg +: {color: mod.theme.color_fg_app}
                                ql_title := Label{
                                    width: Fill
                                    max_lines: 1
                                    text_overflow: TextOverflow.Ellipsis
                                    text: "Preview"
                                    draw_text +: {
                                        color: mod.theme.color_text_hover
                                        text_style: theme.font_bold{font_size: 10.0}
                                    }
                                }
                                ql_hint := Label{
                                    text: "Space or Esc to close"
                                    draw_text +: {
                                        color: mod.mpf.fg_dim
                                        text_style: theme.font_regular{font_size: 8.5}
                                    }
                                }
                            }
                            ql_scroll := ScrollYView{
                                width: Fill
                                height: Fill
                                padding: Inset{left: 14 right: 14 top: 10 bottom: 10}
                                ql_text := Label{
                                    width: Fill
                                    draw_text +: {
                                        color: mod.theme.color_text
                                        text_style: theme.font_code{font_size: 8.5}
                                    }
                                }
                            }
                        }
                    }

        print_sheet := mod.widgets.PrintSheet{}
    }
}

/// The 6 crumb slots of the path bar; deeper paths show their tail.
const CRUMB_IDS: [&[LiveId]; 6] = [
    ids!(c0),
    ids!(c1),
    ids!(c2),
    ids!(c3),
    ids!(c4),
    ids!(c5),
];
const CRUMB_TITLE_IDS: [&[LiveId]; 6] = [
    ids!(c0.crumb_title),
    ids!(c1.crumb_title),
    ids!(c2.crumb_title),
    ids!(c3.crumb_title),
    ids!(c4.crumb_title),
    ids!(c5.crumb_title),
];
const CRUMB_SEP_IDS: [&[LiveId]; 5] =
    [ids!(s0), ids!(s1), ids!(s2), ids!(s3), ids!(s4)];

/// The path bar: the tail of the current path, each part clickable.
#[derive(Script, ScriptHook, Widget)]
pub struct Breadcrumbs {
    #[deref]
    view: View,
    #[rust]
    paths: Vec<PathBuf>,
}

impl Breadcrumbs {
    fn set_path(&mut self, cx: &mut Cx, path: &Path, home: &Path, recent: bool) {
        let mut paths: Vec<PathBuf> = path.ancestors().map(Path::to_path_buf).collect();
        paths.reverse();
        if recent {
            paths = vec![path.to_owned()];
        } else if path.starts_with(home) {
            paths.retain(|part| part.parent().is_none() || part.starts_with(home));
        }
        if paths.len() > CRUMB_IDS.len() {
            paths = paths.split_off(paths.len() - CRUMB_IDS.len());
        }
        self.paths = paths;
        for (index, crumb) in CRUMB_IDS.iter().enumerate() {
            let visible = index < self.paths.len();
            self.view.view(cx, *crumb).set_visible(cx, visible);
            if visible {
                let title = if recent { "Recents".into() }
                    else if model::is_makepados() && self.paths[index] == Path::new("/") { "MakepadOS".into() }
                    else { display_name(&self.paths[index]) };
                self.view
                    .label(cx, CRUMB_TITLE_IDS[index])
                    .set_text(cx, &title);
            }
            if let Some(sep) = CRUMB_SEP_IDS.get(index) {
                self.view
                    .widget(cx, *sep)
                    .set_visible(cx, index + 1 < self.paths.len());
            }
        }
        self.view.redraw(cx);
    }

    fn clicked_path(&self, cx: &mut Cx, actions: &Actions) -> Option<PathBuf> {
        for (index, crumb) in CRUMB_IDS.iter().enumerate() {
            if self.view.view(cx, *crumb).finger_down(actions).is_some() {
                return self.paths.get(index).cloned();
            }
        }
        None
    }
}

impl Widget for Breadcrumbs {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.view.draw_walk(cx, scope, walk)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Location {
    Folder(PathBuf),
    Recents,
}

impl Location {
    fn title(&self) -> String {
        match self {
            Self::Folder(path) => display_name(path),
            Self::Recents => "Recents".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Tab {
    location: Location,
    back: Vec<Location>,
    forward: Vec<Location>,
    mode: ViewMode,
    /// The view to return to on leaving the Trash, which opens as a list.
    before_trash: Option<ViewMode>,
}

impl Tab {
    fn new(location: Location, mode: ViewMode) -> Self {
        Self { location, back: Vec::new(), forward: Vec::new(), mode, before_trash: None }
    }
}

/// Path, receipt id and bytes. Items outside the Trash have no receipt.
type TrashItems = Vec<(PathBuf, String, u64)>;

struct Confirmation {
    kind: OpKind,
    items: TrashItems,
}

/// The sheet's title and its button. The count and bytes are of exactly the
/// items the button will act on.
fn confirmation_text(kind: OpKind, items: &TrashItems) -> (String, &'static str) {
    let count = items.len();
    let plural = if count == 1 { "" } else { "s" };
    let size = model::format_size(items.iter().map(|item| item.2).sum(), false);
    match kind {
        OpKind::EmptyTrash => (
            format!("Empty Trash and permanently delete {count} item{plural} ({size})?"), "Empty Trash"),
        OpKind::Shred => {
            let what = match items.as_slice() {
                [(path, ..)] => format!("“{}”", display_name(path)),
                _ => format!("{count} items"),
            };
            (format!("Shred Secret Permanently… {what}"), "Shred")
        }
        OpKind::DeleteImmediately => (format!("Delete {count} item{plural} immediately?"), "Delete"),
        _ => (format!("Permanently delete {count} selected item{plural} ({size})?"), "Delete"),
    }
}

fn provenance_text(mark: &Provenance) -> String {
    let mut text = if mark.url.is_empty() { mark.origin.clone() } else { mark.url.clone() };
    if !text.is_empty() { text.push('\n'); }
    text.push_str(&format!("Host: {}", mark.host()));
    if let Some(referrer) = &mark.referrer {
        text.push_str(&format!("\nReferrer: {referrer}"));
    }
    if let Some(ms) = mark.timestamp_ms {
        text.push_str(&format!("\nDownloaded: {}", model::format_stamp(ms / 1000)));
    }
    text
}

/// Which field should take the keyboard once it has been drawn. A widget that
/// was hidden a moment ago has no area yet, and `take_key_focus` on an empty
/// area focuses nothing — so every reveal-then-focus goes through here and
/// lands one frame later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FocusTarget {
    #[default]
    None,
    Path,
    Search,
    Batch,
    #[cfg(feature = "chat")]
    Chat,
    Filter,
}

/// The sidebar places, in order: (widget id, what it navigates to).
const PLACES: [(&[LiveId], &str); 10] = [
    (ids!(recent_item), "recent"),
    (ids!(desktop_item), "Desktop"),
    (ids!(documents_item), "Documents"),
    (ids!(downloads_item), "Downloads"),
    (ids!(projects_item), "Projects"),
    (ids!(home_item), "home"),
    (ids!(trash_item), "trash"),
    (ids!(root_item), "/"),
    (ids!(source_item), "/src"),
    (ids!(vault_item), "/secrets"),
];

/// The column picker's rows: (row id, the column it toggles).
/// Name is the row's identity and is not offered.
const COLUMN_ROWS: [(&[LiveId], model::SortKey); 5] = [
    (ids!(menu_size), model::SortKey::Size),
    (ids!(menu_kind), model::SortKey::Kind),
    (ids!(menu_modified), model::SortKey::Modified),
    (ids!(menu_created), model::SortKey::Created),
    (ids!(menu_permissions), model::SortKey::Permissions),
];

const MODE_BUTTONS: [(&[LiveId], ViewMode); 4] = [
    (ids!(icons_button), ViewMode::Icons),
    (ids!(list_button), ViewMode::List),
    (ids!(columns_button), ViewMode::Columns),
    (ids!(gallery_button), ViewMode::Gallery),
];

/// The tile view. Each button opens the treemap in that projection: flat
/// 2D, extruded 2.5D, perspective. The scan, camera and pick are shared.
const PROJ_BUTTONS: [(&[LiveId], MapProjection); 3] = [
    (ids!(proj_flat), MapProjection::Flat),
    (ids!(proj_ortho), MapProjection::Ortho),
    (ids!(proj_persp), MapProjection::Persp),
];

/// The phone's view switch: its three segments and the view each opens.
const PHONE_SEGMENTS: [(&[LiveId], ViewMode); 3] = [
    (ids!(phone_icons), ViewMode::Icons),
    (ids!(phone_list), ViewMode::Compact),
    (ids!(phone_map), ViewMode::Treemap),
];

/// The tab strip's slots. More tabs than this and the strip would be a
/// horizontal scroll problem instead of a tab strip.
const TAB_IDS: [&[LiveId]; 8] = [
    ids!(tab0),
    ids!(tab1),
    ids!(tab2),
    ids!(tab3),
    ids!(tab4),
    ids!(tab5),
    ids!(tab6),
    ids!(tab7),
];

/// The sidebar's bookmark slots — as many as [`bookmarks::MAX_BOOKMARKS`].
const BOOKMARK_IDS: [&[LiveId]; bookmarks::MAX_BOOKMARKS] = [
    ids!(bm0),
    ids!(bm1),
    ids!(bm2),
    ids!(bm3),
    ids!(bm4),
    ids!(bm5),
    ids!(bm6),
    ids!(bm7),
    ids!(bm8),
    ids!(bm9),
    ids!(bm10),
    ids!(bm11),
];

/// The context menu's row slots — as many as [`menu::MAX_ROWS`].
const CTX_IDS: [&[LiveId]; menu::MAX_ROWS] = [
    ids!(ctx0),
    ids!(ctx1),
    ids!(ctx2),
    ids!(ctx3),
    ids!(ctx4),
    ids!(ctx5),
    ids!(ctx6),
    ids!(ctx7),
    ids!(ctx8),
    ids!(ctx9),
    ids!(ctx10),
    ids!(ctx11),
    ids!(ctx12),
    ids!(ctx13),
];

/// The Open With submenu's slots.
const CTX_SUB_IDS: [&[LiveId]; menu::MAX_APPS] =
    [ids!(sub0), ids!(sub1), ids!(sub2), ids!(sub3)];

/// One menu row's height, and the space a separator adds above it — the two
/// numbers the panel's own height is made of, so it can be kept on screen.
const CTX_ROW_H: f64 = 24.0;
const CTX_SEP_H: f64 = 9.0;
const CTX_PANEL_W: f64 = 268.0;

/// The warm-pool dormancy state machine (see `makepad_wm_api::warm_start` /
/// `WmEvent::Adopted`). wm pre-spawns hidden warm instances of this app
/// (`MAKEPAD_WM_WARM_START=1`); a cached file browser must not scan a directory or
/// decode thumbnails for a window nobody is looking at. A warm instance
/// starts `Dormant` — no initial directory scan — and wakes exactly once:
/// either wm adopts it into a real tile (`WmEvent::Adopted` on the studio
/// `Custom` channel), or, defensively, a human touches the window directly
/// (a key or pointer/touch event, in case an `Adopted` message is ever
/// lost). A non-warm instance is never dormant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dormancy {
    /// Not a warm-pool instance: the initial scan happens immediately.
    #[default]
    Active,
    /// A warm-pool instance, still idling.
    Dormant,
    /// A warm-pool instance that has woken up.
    Woken,
}

impl Dormancy {
    /// `warm` is `makepad_wm_api::warm_start()`, read once at startup.
    pub fn start(warm: bool) -> Self {
        if warm { Dormancy::Dormant } else { Dormancy::Active }
    }

    pub fn is_dormant(&self) -> bool {
        *self == Dormancy::Dormant
    }

    /// Transition `Dormant` -> `Woken`. Returns `true` the one time this
    /// actually wakes it (the caller should run the deferred scan then);
    /// `false` when it was already active or already woken, so `Adopted`
    /// arriving after an input wake (or twice) never rescans.
    pub fn wake(&mut self) -> bool {
        if *self == Dormancy::Dormant {
            *self = Dormancy::Woken;
            true
        } else {
            false
        }
    }
}

fn print_request(path: &Path) -> Option<PrintRequest> {
    Some(match menu::printable(path)? {
        menu::Printable::Pdf => PrintRequest::pdf_file(path),
        menu::Printable::Image => PrintRequest::image_file(path),
        menu::Printable::Text => PrintRequest::text_file(path),
    })
}

/// A raw input event a human — not the WM protocol — could only have sent:
/// the defensive wake path for a lost `WmEvent::Adopted`.
fn is_wake_input(event: &Event) -> bool {
    matches!(
        event,
        Event::KeyDown(_) | Event::MouseDown(_) | Event::TouchUpdate(_)
    )
}

#[derive(Script, ScriptHook, Widget)]
pub struct FilesView {
    #[deref]
    view: View,
    #[rust] phone_layout: bool,
    #[rust] phone_places_open: bool,
    #[rust] layout_width: f64,
    #[rust]
    started: bool,
    #[rust]
    tabs: Vec<Tab>,
    #[rust]
    tab: usize,
    #[rust]
    home: PathBuf,
    #[rust] files: jobs::Jobs,
    #[rust] background: jobs::Jobs,
    #[rust] inspector_jobs: jobs::Jobs,
    #[rust] directory_cancel: Option<Arc<AtomicBool>>,
    #[rust] before_recents: Option<model::SortSpec>,
    #[rust] before_trash: Option<model::SortSpec>,
    #[rust] volumes: Vec<vfs::MountInfo>,
    #[rust] volume_rows: Vec<WidgetRef>,
    #[rust] topology_pending: bool,
    #[rust] topology_dirty: bool,
    #[rust] trash_items: TrashItems,
    #[rust] confirmation: Option<Confirmation>,
    #[rust] inspected: Option<PathBuf>,
    #[rust] drop_target: Option<sidebar::Target>,
    #[rust] spring: Timer,
    #[rust] bookmark_press: Option<usize>,
    #[rust] available_apps: Vec<String>,
    #[rust]
    size_cancel: Option<Arc<AtomicBool>>,
    #[rust]
    request_id: u64,
    #[rust]
    show_hidden: bool,
    #[rust]
    search_visible: bool,
    #[rust]
    path_edit_open: bool,
    #[rust]
    preview: PreviewHost,
    #[rust]
    column_menu_open: bool,
    /// The filter sidebar, docked to the right of the map. The name kept its
    /// popup days; the state is the same choice.
    #[rust]
    filter_popup_open: bool,
    /// How the block view renders — flat, extruded, perspective. A property
    /// of the view, not a view of its own; saved across launches.
    #[rust]
    projection: MapProjection,
    /// The "modified within" choice: an index into [`AGE_MINUTES`].
    #[rust]
    filter_age: usize,
    /// Which legend kinds are toggled into the filter.
    #[rust]
    filter_kinds: [bool; 7],
    /// Which kind class each legend row currently shows (rows are sorted by
    /// bytes, so the mapping moves).
    #[rust]
    legend_rows: [usize; 7],
    #[rust]
    props_open: bool,
    #[rust]
    batch_open: bool,
    #[rust]
    bookmarks: Bookmarks,
    #[rust]
    hovered_bookmark: Option<usize>,
    #[rust]
    focus_next: NextFrame,
    #[rust]
    focus_target: FocusTarget,
    #[rust]
    focus_tries: usize,
    /// Copy and cut share one clipboard; `clipboard_cut` says which it was.
    #[rust]
    clipboard: Vec<PathBuf>,
    #[rust]
    clipboard_cut: bool,
    #[rust]
    ops: Option<Ops>,
    #[rust]
    journal: Journal,
    #[rust]
    op_id: u64,
    /// The job the progress row is showing, so Cancel knows what to stop.
    #[rust]
    active_op: Option<u64>,
    /// What each running job will mean for the size map once it lands. The
    /// map is expensive to build and cheap to correct, so every operation the
    /// app performs itself is folded straight into it — a scan of a full home
    /// directory is minutes, and moving one file should not cost them.
    #[rust]
    map_jobs: Vec<MapJob>,
    /// A file to select, and maybe rename, once the folder is re-listed.
    #[rust]
    pending_select: Vec<PathBuf>,
    #[rust]
    pending_rename: Option<PathBuf>,
    /// What an operation said it did. The re-listing that follows would
    /// overwrite the status line with the folder's resting state, and a
    /// cancelled copy or an undo the user never sees is one they cannot trust.
    #[rust]
    pending_status: Option<String>,
    /// The paths the batch dialog is about to rename.
    #[rust]
    batch_targets: Vec<PathBuf>,
    /// The context menu: what it offers, what it is about, and which row the
    /// pointer is on.
    #[rust]
    menu_open: bool,
    #[rust]
    menu_rows: Vec<MenuRow>,
    #[rust]
    menu_target: Option<FileEntry>,
    #[rust]
    menu_hover: Option<usize>,
    #[rust]
    submenu_open: bool,
    #[rust]
    submenu_apps: Vec<AppChoice>,
    #[rust]
    submenu_hover: Option<usize>,
    /// Warm-pool dormancy — see `Dormancy`.
    #[rust]
    dormancy: Dormancy,

    // ---------------------------------------------------------------- chat
    /// The ask-about-these-files panel. Everything below it stays `None` until
    /// the panel is opened for the first time: a file browser must not load
    /// nine billion parameters for a panel nobody asked for.
    #[cfg(feature = "chat")]
    #[rust]
    chat_open: bool,
    #[cfg(feature = "chat")]
    #[rust]
    chat: ChatState,
    #[cfg(feature = "chat")]
    #[rust]
    agent: Option<ChatAgent>,
    #[cfg(feature = "chat")]
    #[rust]
    tool_runner: Option<ToolRunner>,
    /// True between sending a question and the answer being finished.
    #[cfg(feature = "chat")]
    #[rust]
    chat_busy: bool,
    #[cfg(feature = "chat")]
    #[rust]
    chat_ready: bool,
    /// How many tool results the model is still owed for this turn, and the
    /// ones that have come back so far — they go over in call order, together.
    #[cfg(feature = "chat")]
    #[rust]
    chat_awaiting_tools: usize,
    #[cfg(feature = "chat")]
    #[rust]
    chat_tool_replies: Vec<ToolReply>,
    /// Tool rounds spent on the current question, so a model that decides to
    /// keep looking forever is stopped rather than left running.
    #[cfg(feature = "chat")]
    #[rust]
    chat_tool_rounds: usize,
    /// The status line under the panel header.
    #[cfg(feature = "chat")]
    #[rust]
    chat_status: String,
    /// The last "about:" chip and map-strip hint that were pushed into the UI,
    /// so the per-signal refresh only touches a widget when something changed.
    #[cfg(feature = "chat")]
    #[rust]
    chat_about: String,
    #[rust]

    // ------------------------------------------------------------- AI bus
    /// The app's service on the desktop's AI bus: open while the window
    /// manager hosts this process, `None` standalone (see ai_service.rs).
    #[rust]
    ai_port: Option<AiServicePort>,
    /// Module-host replies: the same worker answers, through the host's sink.
    #[rust]
    ai_sink: Option<ReplySink>,
    /// The bus's tool worker, made on the first call.
    #[rust]
    ai_runner: Option<ServiceRunner>,
    /// The context line last sent over the bus, so a selection that did not
    /// change sends nothing.
    #[rust]
    ai_context: String,
}

/// One finished tool call, waiting for its turn-mates.
#[cfg(feature = "chat")]
pub struct ToolReply {
    text: String,
    is_error: bool,
}

/// One row of the Open With submenu: the app's id (empty = the desktop's own
/// opener) and the sentence the row shows.
#[derive(Clone, Debug, Default)]
pub struct AppChoice {
    id: String,
    label: String,
}

impl FilesView {
    // ----------------------------------------------------------------- tabs

    fn recent(&self) -> bool {
        self.tabs.get(self.tab).is_some_and(|tab| tab.location == Location::Recents)
    }

    fn current_dir(&self) -> PathBuf {
        match self.tabs.get(self.tab).map(|t| &t.location) {
            Some(Location::Folder(dir)) => dir.clone(),
            _ => self.home.clone(),
        }
    }

    fn destination(&mut self, cx: &mut Cx) -> PathBuf {
        self.with_contents(cx, |contents, _| contents.column_dir())
            .flatten().unwrap_or_else(|| self.current_dir())
    }

    fn in_trash(&self) -> bool {
        self.current_dir() == trash_dir(&self.home)
    }

    fn protected(&self, path: &Path) -> bool {
        model::inside_trash(path, &model::trash_root(&self.home)) || vfs::read_only(&self.volumes, path)
    }

    fn can_trash(&self, path: &Path) -> bool {
        // A Vault item is accepted here: the worker answers with a shred request.
        !self.protected(path) && !path.starts_with("/src")
            && !self.volumes.iter().any(|m| m.path == path)
            && !vfs::read_only(&self.volumes, &trash_dir(&self.home))
    }

    fn locked(&self) -> bool {
        vfs::stat_mount(&self.volumes, &self.current_dir()).is_some_and(|m| m.locked)
    }

    fn background<T: Send + 'static>(
        &mut self,
        cx: &mut Cx,
        work: impl FnOnce() -> T + Send + 'static,
        apply: impl FnOnce(&mut FilesView, &mut Cx, T) + Send + 'static,
    ) {
        if vfs().is_instant() {
            apply(self, cx, work());
        } else {
            self.background.run(cx, work, apply);
        }
    }

    fn tab_mut(&mut self) -> &mut Tab {
        let index = self.tab.min(self.tabs.len().saturating_sub(1));
        &mut self.tabs[index]
    }

    fn new_tab(&mut self, cx: &mut Cx) {
        if self.tabs.len() >= TAB_IDS.len() {
            self.status(cx, "That is as many tabs as the strip holds");
            return;
        }
        let dir = self.tabs[self.tab].location.clone();
        let current = &self.tabs[self.tab];
        let mode = current.before_trash.unwrap_or(current.mode);
        self.tabs.insert(self.tab + 1, Tab::new(dir, mode));
        self.tab += 1;
        self.enter_tab(cx);
    }

    /// Close the active tab. The last tab has nothing behind it, so closing
    /// it closes the window — which is what Cmd+W means everywhere else.
    fn close_tab(&mut self, cx: &mut Cx) {
        if self.tabs.len() <= 1 {
            cx.quit();
            return;
        }
        self.tabs.remove(self.tab);
        self.tab = self.tab.min(self.tabs.len() - 1);
        self.enter_tab(cx);
    }

    fn switch_tab(&mut self, cx: &mut Cx, delta: isize) {
        if self.tabs.len() < 2 {
            return;
        }
        let count = self.tabs.len() as isize;
        self.tab = ((self.tab as isize + delta).rem_euclid(count)) as usize;
        self.enter_tab(cx);
    }

    /// Make the active tab's state the window's state.
    fn enter_tab(&mut self, cx: &mut Cx) {
        let mode = self.tabs[self.tab].mode;
        self.apply_mode(cx, mode);
        self.refresh_tab_strip(cx);
        self.request_directory(cx);
    }

    fn refresh_tab_strip(&mut self, cx: &mut Cx) {
        // One tab is not a tab strip: it is a window, and a strip over it is
        // just a bar that says nothing.
        let many = self.tabs.len() > 1;
        self.view.widget(cx, ids!(tab_strip)).set_visible(cx, many);
        let palette = &Palette::for_cx(cx);
        let (on, off) = (
            Palette::vec4(&palette.bg_light),
            Palette::vec4(&palette.bg_dark),
        );
        for (index, id) in TAB_IDS.iter().enumerate() {
            let shown = many && index < self.tabs.len();
            let mut item = self.view.view(cx, *id);
            item.set_visible(cx, shown);
            if !shown {
                continue;
            }
            let title = self.tabs[index].location.title();
            item.label(cx, ids!(tab_title)).set_text(cx, &title);
            let color = if index == self.tab { on } else { off };
            script_apply_eval!(cx, item, {
                draw_bg +: {color: #(color)}
            });
        }
    }

    // --------------------------------------------------------------- status

    /// Give the keyboard to `target` on the next frame, once it has been drawn
    /// and has an area to focus.
    fn focus_soon(&mut self, cx: &mut Cx, target: FocusTarget) {
        self.focus_target = target;
        self.focus_tries = 0;
        self.focus_next = cx.new_next_frame();
    }

    fn apply_focus(&mut self, cx: &mut Cx) {
        let field = match self.focus_target {
            FocusTarget::Path if self.path_edit_open => self.view.text_input(cx, ids!(path_edit)),
            FocusTarget::Search if self.search_visible => self.view.text_input(cx, ids!(search_input)),
            FocusTarget::Batch if self.batch_open => self
                .view
                .view(cx, ids!(batch_find))
                .text_input(cx, ids!(field_input)),
            #[cfg(feature = "chat")]
            FocusTarget::Chat if self.chat_open => self.view.text_input(cx, ids!(chat_input)),
            FocusTarget::Filter if self.filter_popup_open && self.tabs[self.tab].mode.is_treemap() => {
                self.view.text_input(cx, ids!(filter_query))
            }
            _ => {
                self.focus_target = FocusTarget::None;
                return;
            }
        };
        // `take_key_focus` focuses the field's *area*, and a field that has
        // not been drawn since it was revealed has none — focusing it would
        // quietly focus nothing. Wait for the frame that gives it one.
        let drawn = field.area().rect(cx).size.x >= 1.0;
        if !drawn {
            if self.focus_tries < 8 {
                self.focus_tries += 1;
                self.focus_next = cx.new_next_frame();
            }
            drop(field);
            return;
        }
        self.focus_target = FocusTarget::None;
        self.focus_tries = 0;
        field.take_key_focus(cx);
        {
            // The borrow has to end before `field` does.
            if let Some(mut inner) = field.borrow_mut() {
                inner.select_all(cx);
            }
        }
        drop(field);
    }

    fn status(&mut self, cx: &mut Cx, text: &str) {
        self.view.label(cx, ids!(status_label)).set_text(cx, text);
    }

    /// True when a press at `at` landed on `child` *inside this row*.
    ///
    /// A clickable row that contains a clickable button is one press, not two:
    /// the row is what reports it, and the button inside never sees a
    /// `FingerDown` of its own. So which of the two was meant is decided by
    /// geometry — where the finger actually went down. The lookup has to start
    /// at the row, because every row in a list carries the same child id and a
    /// search from the root would always answer with the first one.
    fn pressed_on(&mut self, cx: &mut Cx, row: &[LiveId], child: &[LiveId], at: DVec2) -> bool {
        let rect = self
            .view
            .view(cx, row)
            .widget(cx, child)
            .area()
            .rect(cx);
        rect.size.x > 0.0 && rect.contains(at)
    }

    fn with_contents<R>(
        &mut self,
        cx: &mut Cx,
        f: impl FnOnce(&mut FileContents, &mut Cx) -> R,
    ) -> Option<R> {
        let widget = self.view.widget(cx, ids!(contents));
        let mut contents = widget.borrow_mut::<FileContents>()?;
        Some(f(&mut contents, cx))
    }

    // ---------------------------------------------------------- navigation

    fn navigate(&mut self, cx: &mut Cx, path: PathBuf, add_history: bool) {
        self.visit(cx, Location::Folder(path), add_history);
    }

    fn visit(&mut self, cx: &mut Cx, location: Location, add_history: bool) {
        if self.phone_layout && self.phone_places_open {
            self.phone_places_open=false;
            self.view.view(cx,ids!(sidebar)).set_visible(cx,false);
            self.view.view(cx,ids!(content_bg)).set_visible(cx,true);
        }
        let current = self.tabs[self.tab].location.clone();
        if add_history && current != location {
            let tab = self.tab_mut();
            tab.back.push(current);
            tab.forward.clear();
        }
        self.tab_mut().location = location;
        self.request_directory(cx);
    }

    fn request_directory(&mut self, cx: &mut Cx) {
        if self.props_open { self.clear_inspection(cx); }
        if let Some(cancel) = self.directory_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.request_id = self.request_id.wrapping_add(1);
        let path = self.current_dir();
        let in_trash = self.in_trash();
        if !in_trash {
            if let Some(old) = self.before_trash.take() {
                self.with_contents(cx, |c, cx| c.set_sort(cx, old));
            }
            if let Some(mode) = self.tabs[self.tab].before_trash.take() {
                self.tab_mut().mode = mode;
                self.apply_mode(cx, mode);
            }
        }
        if self.recent() && self.before_recents.is_none() {
            self.before_recents = self.with_contents(cx, |c, cx| {
                let old = c.sort();
                c.set_sort(cx, model::SortSpec { key: model::SortKey::Modified, ascending: false });
                old
            });
        } else if !self.recent() {
            if let Some(old) = self.before_recents.take() {
                self.with_contents(cx, |c, cx| c.set_sort(cx, old));
            }
        }
        if in_trash {
            if self.before_trash.is_none() {
                self.before_trash = self.with_contents(cx, |c, cx| {
                    let old = c.sort();
                    c.set_sort(cx, model::SortSpec { key: model::SortKey::Deleted, ascending: false });
                    old
                });
            }
            if self.tabs[self.tab].before_trash.is_none() {
                let tab = self.tab_mut();
                tab.before_trash = Some(tab.mode);
                tab.mode = ViewMode::List;
                self.apply_mode(cx, ViewMode::List);
            }
        }
        self.trash_items.clear();
        self.with_contents(cx, |c, cx| {
            c.set_trash_columns(cx, in_trash);
            c.set_entries(cx, Vec::new());
        });
        self.view.widget(cx, ids!(empty_label)).set_visible(cx, false);
        if self.recent() && self.tabs[self.tab].mode.is_treemap() {
            self.set_mode(cx, ViewMode::Icons);
        }
        self.refresh_topology(cx);
        self.update_path_ui(cx);
        self.refresh_tab_strip(cx);
        if self.locked() {
            self.status(cx, "Vault is locked");
            return;
        }
        self.status(cx, &format!("Loading {}…", self.tabs[self.tab].location.title()));
        if self.tabs[self.tab].mode.is_treemap() {
            self.with_contents(cx, |c, cx| c.treemap(cx).set_root(cx, &path));
        }
        self.directory_cancel = Some(Arc::new(AtomicBool::new(false)));
        self.read_entries(cx, None);
    }

    fn request_children(&mut self, cx: &mut Cx, folder: PathBuf) {
        self.read_entries(cx, Some(folder));
    }

    fn read_entries(&mut self, cx: &mut Cx, parent: Option<PathBuf>) {
        let Some(cancel) = self.directory_cancel.clone() else { return };
        let request_id = self.request_id;
        let path = parent.clone().unwrap_or_else(|| self.current_dir());
        let recent = self.recent() && parent.is_none();
        let hidden = self.show_hidden || self.in_trash();
        let work = move || {
            if cancel.load(Ordering::Relaxed) { return None; }
            let listing = if recent { vfs().recents(&cancel) } else { vfs().read_dir(&path, hidden) };
            Some(Arc::new(listing))
        };
        let apply = move |view: &mut Self, cx: &mut Cx, result: Option<Arc<Result<Vec<FileEntry>, String>>>| {
            if view.request_id != request_id || view.locked() { return; }
            let Some(listing) = result.and_then(Arc::into_inner) else { return };
            if let Some(folder) = parent {
                view.with_contents(cx, |c, cx| c.set_children(cx, &folder, listing.unwrap_or_default()));
                view.update_count(cx);
                return;
            }
            match listing {
                Ok(entries) => {
                    let count = entries.len();
                    if view.in_trash() {
                        let items: TrashItems = entries.iter().filter_map(|e| {
                            Some((e.path.clone(), e.trash_id.clone()?, e.size))
                        }).collect();
                        view.trash_items = items;
                        view.set_trash_count(cx, count);
                    }
                    view.with_contents(cx, |c, cx| c.set_entries(cx, entries));
                    let empty = view.view.label(cx, ids!(empty_label));
                    empty.set_visible(cx, count == 0);
                    empty.set_text(cx, if view.in_trash() { "Trash is empty" }
                        else if recent { "No recent files" } else { "This folder is empty" });
                    view.report(cx);
                    view.apply_pending(cx);
                    view.refresh_props(cx);
                    view.update_count(cx);
                }
                Err(error) => {
                    view.view.widget(cx, ids!(empty_label)).set_visible(cx, true);
                    view.view.label(cx, ids!(empty_label)).set_text(cx, "Folder unavailable");
                    view.status(cx, &error);
                }
            }
        };
        if vfs().is_instant() {
            apply(self, cx, work());
        } else {
            self.files.run(cx, work, apply);
        }
    }

    /// Select (and maybe start renaming) what an operation just created, now
    /// that the folder has been re-listed and the file is on screen.
    fn apply_pending(&mut self, cx: &mut Cx) {
        let select = std::mem::take(&mut self.pending_select);
        if !select.is_empty() {
            self.with_contents(cx, |contents, cx| contents.select_paths(cx, &select));
        }
        if let Some(path) = self.pending_rename.take() {
            self.with_contents(cx, |contents, cx| contents.begin_rename(cx, &path));
        }
        if let Some(message) = self.pending_status.take() {
            self.status(cx, &message);
        }
    }

    /// The status line's resting state: where we are and how it is sorted.
    fn report(&mut self, cx: &mut Cx) {
        // Whatever changed, the chat's "about:" chip and the map strip are
        // about the same selection this line is — so they follow it here.
        self.refresh_chat(cx);
        let mode = self.tabs[self.tab].mode;
        if mode.is_treemap() {
            let text = self
                .with_contents(cx, |contents, cx| contents.treemap(cx).status())
                .unwrap_or_default();
            self.status(cx, &text);
            return;
        }
        let (sort, picked) = self
            .with_contents(cx, |contents, _| (contents.sort(), contents.selection_count()))
            .unwrap_or_default();
        let key = sort.key.label().to_lowercase();
        let selection = match picked {
            0 => String::new(),
            1 => " · 1 selected".to_string(),
            n => format!(" · {n} selected"),
        };
        let text = format!(
            "{} · sorted by {key} {}{selection}",
            mode.label(),
            if sort.ascending { "↑" } else { "↓" }
        );
        self.status(cx, &text);
    }

    fn update_path_ui(&mut self, cx: &mut Cx) {
        let palette=Palette::for_cx(cx);
        for (id,enabled) in [(ids!(back_button),!self.tabs[self.tab].back.is_empty()),(ids!(forward_button),!self.tabs[self.tab].forward.is_empty())] {
            let mut icon=self.view.widget(cx,id).widget(cx,ids!(tool_icon));
            let color=Palette::vec4(if enabled {&palette.fg}else{&palette.muted});
            script_apply_eval!(cx,icon,{draw_icon +: {color: #(color)}});
        }
        self.update_sidebar(cx);
        self.update_count(cx);
    }

    fn place_path(&self, name: &str) -> PathBuf {
        match name {
            "home" | "recent" => self.home.clone(),
            "trash" => trash_dir(&self.home),
            folder => self.home.join(folder),
        }
    }

    fn update_count(&mut self, cx: &mut Cx) {
        let path = self.destination(cx);
        let count = self.with_contents(cx, |c, _| c.total()).unwrap_or_default();
        let mut summary = format!("{count} item{}", if count == 1 { "" } else { "s" });
        if let Some(mount) = vfs::stat_mount(&self.volumes, &path).filter(|m| m.total_bytes > 0) {
            if !self.phone_layout {
                summary.push_str(&format!(" · {} available", model::format_size(mount.free_bytes, false)));
            }
        }
        self.view.label(cx, ids!(item_count)).set_text(cx, &summary);
        self.view.widget(cx, ids!(lock_badge)).set_visible(cx, vfs::read_only(&self.volumes, &path));
        let title = if self.in_trash() { "Trash".into() } else { self.tabs[self.tab].location.title() };
        self.view.label(cx, ids!(folder_title)).set_text(cx, &title);
        if let Some(mut crumbs) = self.view.widget(cx, ids!(bottom_path)).borrow_mut::<Breadcrumbs>() {
            crumbs.set_path(cx, &path, &self.home, self.recent());
        }
    }

    /// Splash reapplies the widget defaults on an OS/theme change. Restore
    /// the live navigation and view state on top of those themed defaults.
    fn restore_presentation(&mut self, cx: &mut Cx) {
        if self.tabs.is_empty() {return;}
        let width = self.layout_width;
        self.layout_width = 0.0;
        self.responsive_layout(cx, width);
        self.update_path_ui(cx);
        self.apply_mode(cx, self.tabs[self.tab].mode);
        self.view.widget(cx,ids!(crumb_box)).set_visible(cx,!self.search_visible && !self.path_edit_open);
        self.view.widget(cx,ids!(search_box)).set_visible(cx,self.search_visible);
        self.view.widget(cx,ids!(path_edit_box)).set_visible(cx,self.path_edit_open);
        self.view.widget(cx,ids!(search_button)).widget(cx,ids!(btn_sel)).set_visible(cx,self.search_visible);
        self.view.widget(cx,ids!(props_panel)).set_visible(cx,self.props_open);
        #[cfg(feature = "chat")]
        self.view.widget(cx,ids!(chat_panel)).set_visible(cx,self.chat_open);
        self.style_glass(cx);
        self.close_menu(cx);
        self.set_column_menu(cx,false);
        let palette=Palette::for_cx(cx);
        let colors = contents::Colors { dim: palette.metadata(), selection: palette.choice() };
        self.with_contents(cx, |contents,cx|contents.set_colors(cx,colors));
        self.refresh_tab_strip(cx);
        self.report(cx);
    }

    fn responsive_layout(&mut self, cx: &mut Cx, width: f64) {
        if width < 1.0 || self.layout_width == width {return;}
        let narrow = width < 620.0;
        self.layout_width = width;
        self.phone_layout = narrow;
        let mobile=cx.with_vm(makepad_widgets::desktop_style::current_style).mobile();
        let bar_height=if mobile {56.0}else{46.0};
        let field_height=if mobile {44.0}else{34.0};
        // The phone's bar: 56 pt, 16 pt sides, 24 pt glyphs in 48 pt targets.
        let side_pad=if mobile {16.0}else{12.0};
        let mut bar=self.view.view(cx,ids!(top_bar));
        script_apply_eval!(cx,bar,{height: #(bar_height) padding.left: #(side_pad) padding.right: #(side_pad)});
        let hit_size=if mobile {48.0}else{30.0};
        let glyph=if mobile {24.0}else{18.0};
        for id in [ids!(back_button),ids!(forward_button),ids!(search_button),ids!(storage_button),ids!(menu_button)] {
            let mut button=self.view.view(cx,id);
            script_apply_eval!(cx,button,{width: #(hit_size) height: #(hit_size)});
            let mut icon=self.view.widget(cx,id).widget(cx,ids!(tool_icon));
            script_apply_eval!(cx,icon,{icon_walk.width: #(glyph) icon_walk.height: #(glyph)});
        }
        let mut field=self.view.view(cx,ids!(path_box));
        script_apply_eval!(cx,field,{height: #(field_height)});
        self.phone_places_open = false;
        self.view.view(cx,ids!(content_bg)).set_visible(cx,true);
        let mut side=self.view.view(cx,ids!(sidebar));
        script_apply_eval!(cx,side,{width: 212});
        self.view.view(cx, ids!(phone_navigation)).set_visible(cx, narrow);
        self.view.view(cx, ids!(sidebar)).set_visible(cx, !narrow);
        self.view.view(cx, ids!(view_modes)).set_visible(cx, !narrow);
        for path in [ids!(forward_button),ids!(icons_button),ids!(list_button),ids!(columns_button),ids!(gallery_button),ids!(proj_flat),ids!(proj_ortho),ids!(proj_persp)] {
            self.view.widget(cx,path).set_visible(cx,!narrow);
        }
        self.style_projection_buttons(cx);
        self.view.widget(cx, ids!(icon_zoom)).set_visible(cx, !narrow && self.tabs[self.tab].mode == ViewMode::Icons);
        if narrow {self.with_contents(cx,|contents,cx|contents.set_zoom(cx,0));}
        self.with_contents(cx,|contents,cx|contents.set_phone(cx,narrow));
        if let Some(mode)=self.tabs.get(self.tab).map(|t|t.mode) {self.style_phone_segments(cx,mode);}
        if narrow && !self.tabs.is_empty() && self.tabs[self.tab].mode==ViewMode::Treemap {
            self.set_mode(cx,ViewMode::Icons);
        }
        self.view.redraw(cx);
    }

    fn go_back(&mut self, cx: &mut Cx) {
        let current = self.tabs[self.tab].location.clone();
        let tab = self.tab_mut();
        if let Some(path) = tab.back.pop() {
            tab.forward.push(current);
            tab.location = path;
            self.request_directory(cx);
        }
    }

    fn go_forward(&mut self, cx: &mut Cx) {
        let current = self.tabs[self.tab].location.clone();
        let tab = self.tab_mut();
        if let Some(path) = tab.forward.pop() {
            tab.back.push(current);
            tab.location = path;
            self.request_directory(cx);
        }
    }

    fn go_up(&mut self, cx: &mut Cx) {
        if self.recent() { return self.navigate(cx, self.home.clone(), true); }
        if let Some(parent) = self.current_dir().parent() {
            self.navigate(cx, parent.to_path_buf(), true);
        }
    }

    // ---------------------------------------------------------- view modes

    fn set_mode(&mut self, cx: &mut Cx, mode: ViewMode) {
        if mode.is_treemap() && self.recent() {
            self.navigate(cx, self.home.clone(), true);
        }
        self.tab_mut().mode = mode;
        self.apply_mode(cx, mode);
        self.update_count(cx);
        self.report(cx);
        self.view.redraw(cx);
    }

    /// Push a mode into the body and the toolbar without touching history.
    fn apply_mode(&mut self, cx: &mut Cx, mode: ViewMode) {
        let dir = self.current_dir();
        let projection = self.projection;
        self.with_contents(cx, |contents, cx| {
            contents.set_mode(cx, mode);
            let map = contents.treemap(cx);
            // Scanning a tree is expensive: it only runs while the map is the
            // thing on screen.
            if mode.is_treemap() {
                if map.root() != dir {
                    map.set_root(cx, &dir);
                }
                map.set_projection(cx, projection);
            } else {
                map.stop(cx);
            }
        });
        for (id, button_mode) in MODE_BUTTONS {
            self.view
                .widget(cx, id)
                .widget(cx, ids!(btn_sel))
                .set_visible(cx, button_mode == mode);
        }
        self.view.widget(cx, ids!(icon_zoom)).set_visible(cx, mode == ViewMode::Icons && !self.phone_layout);
        self.style_projection_buttons(cx);
        self.style_phone_segments(cx, mode);
        // Storage options share the main toolbar. Preserve the map's pick
        // and filter sidebar when changing views.
        self.view
            .widget(cx, ids!(storage_button))
            .set_visible(cx, mode.is_treemap());
        if !mode.is_treemap() && self.filter_is_typing(cx) {
            cx.set_key_focus(Area::Empty);
        }
        self.view
            .widget(cx, ids!(map_side))
            .set_visible(cx, mode.is_treemap() && self.filter_popup_open);
        if mode.is_treemap() && self.filter_popup_open {
            // Entering the map with the sidebar already open (a pref, or a
            // mode round-trip): the legend fills now, not on the next toggle.
            self.refresh_filter_popup(cx);
        }
        self.refresh_chat(cx);
    }

    /// Choose how the block view renders, remember it, and light the right
    /// button. Never changes which view is open.
    fn set_projection_choice(&mut self, cx: &mut Cx, projection: MapProjection) {
        self.projection = projection;
        self.background(cx, move || model::pref_set(
            "projection",
            match projection {
                MapProjection::Flat => "flat",
                MapProjection::Ortho => "ortho",
                MapProjection::Persp => "persp",
            },
        ), |_, _, _| {});
        self.with_contents(cx, |contents, cx| {
            contents.treemap(cx).set_projection(cx, projection);
        });
        self.style_projection_buttons(cx);
        self.report(cx);
        self.view.redraw(cx);
    }

    /// Light the phone's view segment that matches the view on screen:
    /// the selection colour behind it and its label in bold.
    fn style_phone_segments(&mut self, cx: &mut Cx, mode: ViewMode) {
        let palette = Palette::for_cx(cx);
        let lit = Palette::vec4(&palette.sel);
        for (id, segment_mode) in PHONE_SEGMENTS {
            // The phone's List shows the compact rows, but a List chosen on
            // a wider window stays lit when the window narrows.
            let on = segment_mode == mode
                || (segment_mode.is_treemap() && mode.is_treemap())
                || (segment_mode == ViewMode::Compact && mode == ViewMode::List);
            let color = if on { lit } else { Vec4f::default() };
            let mut pill = self.view.widget(cx, id).widget(cx, ids!(seg_pill));
            script_apply_eval!(cx, pill, {draw_bg +: {color: #(color)}});
        }
    }

    /// Light the tile-view button that matches the projection on screen.
    /// The other folder views leave all three dark.
    fn style_projection_buttons(&mut self, cx: &mut Cx) {
        let on_map = self
            .tabs
            .get(self.tab)
            .is_some_and(|tab| tab.mode.is_treemap());
        for (id, projection) in PROJ_BUTTONS {
            self.view.widget(cx, id).set_visible(cx, !self.phone_layout && (on_map || projection == MapProjection::Flat));
            self.view
                .widget(cx, id)
                .widget(cx, ids!(btn_sel))
                .set_visible(cx, on_map && projection == self.projection);
        }
    }

    fn zoom(&mut self, cx: &mut Cx, delta: isize) {
        if self.tabs[self.tab].mode != ViewMode::Icons {
            self.status(cx, "Icon sizes are for the Icons view — Cmd+1 switches to it");
            return;
        }
        let level = self
            .with_contents(cx, |contents, _| contents.zoom())
            .unwrap_or(DEFAULT_ZOOM) as isize;
        let next = (level + delta).clamp(0, ZOOM_LEVELS.len() as isize - 1) as usize;
        let width = self
            .with_contents(cx, |contents, cx| contents.set_zoom(cx, next))
            .unwrap_or_default();
        self.view.slider(cx, ids!(icon_zoom)).set_value(cx, next as f64 / (ZOOM_LEVELS.len() - 1) as f64);
        self.status(
            cx,
            &format!(
                "Icon size {} of {} — {:.0}pt tiles",
                next + 1,
                ZOOM_LEVELS.len(),
                width
            ),
        );
    }

    // -------------------------------------------------------------- search

    fn set_search(&mut self, cx: &mut Cx, visible: bool) {
        if visible {
            self.set_path_edit(cx, false);
        }
        self.search_visible = visible;
        self.view
            .widget(cx, ids!(crumb_box))
            .set_visible(cx, !visible && !self.path_edit_open);
        self.view.widget(cx, ids!(search_box)).set_visible(cx, visible);
        self.view
            .widget(cx, ids!(search_button))
            .widget(cx, ids!(btn_sel))
            .set_visible(cx, visible);
        if visible {
            self.focus_soon(cx, FocusTarget::Search);
        } else {
            self.view.text_input(cx, ids!(search_input)).set_text(cx, "");
            self.with_contents(cx, |contents, cx| contents.set_filter(cx, String::new()));
            self.view.text_input(cx,ids!(filter_query)).set_text(cx, "");
            if self.tabs[self.tab].mode.is_treemap() {self.rebuild_filter(cx);}
            cx.set_key_focus(Area::Empty);
        }
        self.view.redraw(cx);
    }

    // ----------------------------------------------------------- path bar

    /// Ctrl+L, or a click in the empty part of the path plate: the crumbs
    /// become the path, editable.
    fn set_path_edit(&mut self, cx: &mut Cx, open: bool) {
        if open && self.search_visible {
            self.set_search(cx, false);
        }
        self.path_edit_open = open;
        self.view
            .widget(cx, ids!(crumb_box))
            .set_visible(cx, !open && !self.search_visible);
        self.view.widget(cx, ids!(path_edit_box)).set_visible(cx, open);
        let field = self.view.text_input(cx, ids!(path_edit));
        if open {
            let text = self.current_dir().display().to_string();
            field.set_text(cx, &text);
            self.focus_soon(cx, FocusTarget::Path);
            self.status(cx, "Type a path and press Enter — Esc puts the crumbs back");
        } else {
            cx.set_key_focus(Area::Empty);
            self.report(cx);
        }
        self.view.redraw(cx);
    }

    /// `~` and `~/x` mean the home directory, the way every shell and every
    /// file manager's path box does.
    fn expand_path(&self, text: &str) -> PathBuf {
        let text = text.trim();
        if text == "~" {
            return self.home.clone();
        }
        if let Some(tail) = text.strip_prefix("~/") {
            return self.home.join(tail);
        }
        PathBuf::from(text)
    }

    fn commit_path_edit(&mut self, cx: &mut Cx, text: &str) {
        let path = self.expand_path(text);
        self.background(cx, move || vfs().stat(&path), |view, cx, result| match result {
            Ok(entry) => {
                view.set_path_edit(cx, false);
                view.open_entry(cx, entry);
            }
            Err(error) => view.status(cx, &error),
        });
    }

    // ------------------------------------------------------------ bookmarks

    fn refresh_bookmarks(&mut self, cx: &mut Cx) {
        let list = self.bookmarks.list();
        let current = self.current_dir();
        let palette = &Palette::for_cx(cx);
        let (on, off) = (Palette::vec4(&palette.hover_soft), Vec4f::default());
        for (index, id) in BOOKMARK_IDS.iter().enumerate() {
            let mut item = self.view.view(cx, *id);
            let Some(path) = list.get(index) else {
                item.set_visible(cx, false);
                continue;
            };
            item.set_visible(cx, true);
            let title = display_name(path);
            item.label(cx, ids!(bm_title)).set_text(cx, &title);
            item.widget(cx, ids!(bm_remove))
                .set_visible(cx, self.hovered_bookmark == Some(index));
            let color = if *path == current { on } else { off };
            script_apply_eval!(cx, item, {
                draw_bg +: {color: #(color)}
            });
        }
    }

    fn bookmark_current(&mut self, cx: &mut Cx) {
        let path = self.current_dir();
        self.bookmark(cx, path);
    }

    fn bookmark(&mut self, cx: &mut Cx, path: PathBuf) {
        self.change_bookmarks(cx, move |marks| {
            let name = display_name(&path);
            if !vfs().is_dir(&path) {
                "Only folders can be bookmarked".to_string()
            } else if marks.add(&path) {
                format!("Bookmarked {name}")
            } else if marks.contains(&path) {
                format!("{name} is already bookmarked")
            } else {
                "The sidebar has no room for another bookmark".to_string()
            }
        });
    }

    // ------------------------------------------------------------- preview

    fn toggle_preview(&mut self, cx: &mut Cx) {
        if self.preview.showing().is_some() || self.preview.hosted_showing().is_some() {
            return self.close_preview(cx);
        }
        let Some(entry) = self.with_contents(cx, |c, _| c.selected_entry()).flatten() else {
            return self.status(cx, "Select a file or folder to preview");
        };
        self.preview.open(&entry.path);
        self.present_preview(cx, &entry);
    }

    fn present_preview(&mut self, cx: &mut Cx, entry: &FileEntry) {
        if preview::demo_preview(vfs().as_ref()).is_some() {
            // The closed demo never gives a virtual path to a native reader.
            let text = if entry.kind.is_textual() {
                model::read_head(&entry.path, 200, 512 * 1024).unwrap_or_else(|e| e)
            } else {
                format!("{} · {}", entry.kind_text(), entry.size_text())
            };
            self.view.label(cx, ids!(ql_title)).set_text(cx, &entry.name);
            self.view.label(cx, ids!(ql_text)).set_text(cx, &text);
            self.view.widget(cx, ids!(demo_look)).set_visible(cx, true);
        } else {
            self.view.quick_look_sheet(cx, ids!(quick_look)).set_path(cx, &entry.path);
        }
        self.view.redraw(cx);
    }

    fn close_preview(&mut self, cx: &mut Cx) {
        if self.preview.hosted_showing().is_some() {
            makepad_wm_api::send(cx, &makepad_wm_api::WmRequest::PreviewClose);
        }
        self.preview.close();
        self.view.quick_look_sheet(cx, ids!(quick_look)).close(cx);
        self.view.widget(cx, ids!(demo_look)).set_visible(cx, false);
        self.report(cx);
        self.view.redraw(cx);
    }

    /// The column picker: which columns the list view shows. The grid does
    /// not deliver right-clicks, so the menu button carries it.
    fn set_column_menu(&mut self, cx: &mut Cx, open: bool) {
        self.column_menu_open = open;
        self.view.widget(cx, ids!(column_menu)).set_visible(cx, open);
        if open {
            self.refresh_column_menu(cx);
        }
        self.view.redraw(cx);
    }

    fn refresh_column_menu(&mut self, cx: &mut Cx) {
        let shown = self
            .with_contents(cx, |contents, _| contents.columns())
            .unwrap_or_default();
        for (id, column) in COLUMN_ROWS {
            let on = shown.contains(&column);
            let mut row = self.view.view(cx, id);
            row.widget(cx, ids!(menu_check)).set_visible(cx, on);
            row.widget(cx, ids!(menu_gap)).set_visible(cx, !on);
            let text = column.label().to_string();
            let color = if on {
                Palette::vec4(&Palette::for_cx(cx).sel)
            } else {
                Palette::vec4(&Palette::for_cx(cx).bg_dark)
            };
            script_apply_eval!(cx, row, {
                draw_bg +: {color: #(color)}
            });
            row.label(cx, ids!(menu_label)).set_text(cx, &text);
        }
    }

    // --------------------------------------------------------------- AI bus

    /// Open the service toward the window manager. Nothing standalone (the
    /// port says no); nothing twice.
    fn open_ai_port(&mut self, cx: &mut Cx) {
        if self.ai_port.is_some() {
            return;
        }
        self.ai_port = AiServicePort::hosted(cx, chat_tools::service_manifest());
        if self.ai_port.is_some() {
            log!("files: AI service opened toward the window manager");
        }
    }

    fn on_ai_port_events(&mut self, cx: &mut Cx, events: Vec<PortEvent>) {
        for event in events {
            match event {
                PortEvent::Registered(endpoint) => {
                    log!("files: AI service registered as {}", endpoint.as_str());
                    // A (re)registration starts the context afresh.
                    self.ai_context.clear();
                    self.refresh_ai_context(cx);
                }
                PortEvent::Call(call) => {
                    if let ExecOutcome::Done(result) = self.ai_execute(cx, &call) {
                        if let Some(port) = self.ai_port.as_ref() {
                            port.reply(result);
                        }
                    }
                }
                PortEvent::Cancel { call_id } => {
                    if let Some(runner) = self.ai_runner.as_mut() {
                        runner.cancel(&call_id);
                    }
                }
                PortEvent::Subscribe { .. } | PortEvent::Unsubscribe { .. } => {}
                PortEvent::ChatOpen { open } => {
                    // The desktop's pane is the chat now: the app's own panel
                    // steps aside (Cmd+K brings it back on purpose).
                    #[cfg(feature = "chat")]
                    if open && self.chat_open {
                        self.toggle_chat(cx);
                    }
                    #[cfg(not(feature = "chat"))]
                    let _ = open;
                }
            }
        }
    }

    /// The worker's answers and progress go back over the port, or the
    /// module host's reply sink when this view is seated in-process.
    fn drain_ai_replies(&mut self, cx: &mut Cx) {
        let Some(runner) = self.ai_runner.as_mut() else {
            return;
        };
        let replies = runner.drain();
        if replies.is_empty() {
            return;
        }
        let mut refresh = false;
        for reply in replies {
            match reply {
                ServiceReply::Result { result, mutated, trash } => {
                    self.journal.forget_trash(&trash.retired);
                    if !trash.trashed.is_empty() {
                        self.journal.push(Undo::Trashed { entries: trash.trashed });
                    }
                    if let Some(port) = self.ai_port.as_ref() {
                        port.reply(result);
                    } else if let Some(sink) = self.ai_sink.as_ref() {
                        sink.reply(result);
                    }
                    refresh |= mutated;
                }
                ServiceReply::Progress {
                    call_id,
                    note,
                    permille,
                } => {
                    if let Some(port) = self.ai_port.as_ref() {
                        port.progress(&call_id, &note, permille);
                    }
                }
            }
        }
        if refresh {
            self.request_directory(cx);
        }
    }

    pub fn set_reply_sink(&mut self, sink: ReplySink) {
        self.ai_sink = Some(sink);
    }

    pub fn ai_summary(&mut self, cx: &mut Cx) -> String {
        self.ai_context_line(cx)
    }

    pub fn ai_execute(&mut self, cx: &mut Cx, call: &ServiceCall) -> ExecOutcome {
        if let Some(result) = self.ai_window_call(cx, call) {
            return ExecOutcome::Done(result);
        }
        let (cwd, home) = (self.current_dir(), self.home.clone());
        let spawner = cx.thread_spawner();
        self.ai_runner
            .get_or_insert_with(|| ServiceRunner::new(&spawner))
            .submit(call, cwd, home);
        ExecOutcome::Pending
    }

    /// The calls that read or drive the window; `None` for a file tool,
    /// which belongs to the worker.
    fn ai_window_call(&mut self, cx: &mut Cx, call: &ServiceCall) -> Option<ToolResult> {
        use makepad_strict_json::{self as json, Value};
        if !matches!(call.tool.as_str(), "state" | "get_selection" | "navigate" | "select" | "quick_look" | "open") {
            return None;
        }
        let id = call.call_id.as_str();
        let Ok(args) = json::parse(call.args.as_bytes()) else {
            return Some(ToolResult::refused(id, "arguments must be a JSON object"));
        };
        self.ensure_started(cx);
        if self.locked() || chat_tools::is_private(&self.current_dir()) {
            return Some(ToolResult::refused(id, "EACCES: the private vault is on screen"));
        }
        let selected = self.with_contents(cx, |c, _| c.selected_entries()).unwrap_or_default();
        let path = args.get("path").and_then(Value::as_str).filter(|p| !p.trim().is_empty());
        let resolve = |view: &Self, raw: &str| {
            let cwd = view.current_dir();
            chat_tools::resolve_read(raw, &view.home, &cwd, &view.volumes, vfs().as_ref())
                // Navigation keeps the name the person knows, not a link's target.
                .map(|_| chat_tools::expand(raw, &view.home, &cwd))
        };
        Some(match call.tool.as_str() {
            "state" => {
                let Some(tab) = self.tabs.get(self.tab) else {
                    return Some(ToolResult::unavailable(id, "the window is not ready"));
                };
                let data = json::obj(vec![
                    ("folder", json::s(self.current_dir().display().to_string())),
                    ("view", json::s(tab.mode.label())),
                    ("tabs", Value::Int(self.tabs.len() as i64)),
                    ("tab", Value::Int(self.tab as i64 + 1)),
                    ("can_go_back", Value::Bool(!tab.back.is_empty())),
                    ("search_open", Value::Bool(self.search_visible)),
                    ("selected", Value::Int(selected.len() as i64)),
                ])
                .to_json();
                ToolResult::ok(id, data.clone(), "").with_data(data)
            }
            "get_selection" => {
                let items = selected.iter().take(50).map(|entry| json::obj(vec![
                    ("path", json::s(entry.path.display().to_string())),
                    ("kind", json::s(entry.kind_text())),
                    ("folder", Value::Bool(entry.is_dir)),
                    ("size", json::s(entry.size_text())),
                ])).collect();
                let data = json::obj(vec![
                    ("total", Value::Int(selected.len() as i64)),
                    ("items", Value::Arr(items)),
                ])
                .to_json();
                ToolResult::ok(id, data.clone(), "").with_data(data)
            }
            "select" => {
                let Some(Value::Arr(wanted)) = args.get("paths") else {
                    return Some(ToolResult::refused(id, "paths must be a list of paths"));
                };
                let mut paths = Vec::new();
                for value in wanted.iter().take(200) {
                    let Some(raw) = value.as_str() else {
                        return Some(ToolResult::refused(id, "paths must be a list of paths"));
                    };
                    match resolve(self, raw) {
                        Ok(path) if vfs().exists(&path) => paths.push(path),
                        Ok(path) => return Some(ToolResult::failed(id, format!("there is nothing at {}", path.display()))),
                        Err(error) => return Some(ToolResult::refused(id, error)),
                    }
                }
                let Some(parent) = paths.first().and_then(|p| p.parent()).map(Path::to_owned) else {
                    return Some(ToolResult::refused(id, "name at least one item"));
                };
                if paths.iter().any(|p| p.parent() != Some(parent.as_path())) {
                    return Some(ToolResult::refused(id, "the items must share one folder"));
                }
                let count = paths.len();
                if parent == self.current_dir() {
                    self.with_contents(cx, |c, cx| c.select_paths(cx, &paths));
                } else {
                    self.pending_select = paths;
                    self.navigate(cx, parent, true);
                }
                ToolResult::ok(id, format!("selected {count} item(s)"), "")
            }
            "navigate" | "open" => {
                let Some(raw) = path else {
                    return Some(ToolResult::refused(id, "path is required"));
                };
                let path = match resolve(self, raw) {
                    Ok(path) => path,
                    Err(error) => return Some(ToolResult::refused(id, error)),
                };
                let shown = chat_tools::short(&path, &self.home);
                if vfs().is_dir(&path) {
                    self.navigate(cx, path, true);
                    ToolResult::ok(id, format!("showing {shown}"), "")
                } else if call.tool == "navigate" {
                    ToolResult::failed(id, format!("{shown} is not a folder"))
                } else if !vfs().exists(&path) {
                    ToolResult::failed(id, format!("there is nothing at {shown}"))
                } else if !vfs::is_demo() && makepad_wm_api::send(cx,
                    &makepad_wm_api::WmRequest::Open { app: None, path: path.display().to_string() })
                {
                    ToolResult::ok(id, format!("opening {shown}"), "")
                } else {
                    // Never the native opener: it would run an executable.
                    ToolResult::unavailable(id, "there is no window manager to open this file")
                }
            }
            "quick_look" => {
                let entry = match path {
                    Some(raw) => match resolve(self, raw).and_then(|path| vfs().stat(&path)) {
                        Ok(entry) => entry,
                        Err(error) => return Some(ToolResult::refused(id, error)),
                    },
                    None => match selected.first() {
                        Some(entry) => entry.clone(),
                        None => return Some(ToolResult::failed(id, "nothing is selected")),
                    },
                };
                self.preview.open(&entry.path);
                self.present_preview(cx, &entry);
                ToolResult::ok(id, format!("previewing {}", entry.name), "")
            }
            _ => return None,
        })
    }

    pub fn ai_cancel(&mut self, call_id: &str) {
        if let Some(runner) = self.ai_runner.as_mut() {
            runner.cancel(call_id);
        }
    }

    pub fn shutdown(&mut self, _cx: &mut Cx) {
        if let Some(cancel) = &self.directory_cancel { cancel.store(true, Ordering::Relaxed); }
        if let Some(cancel) = &self.size_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(runner) = self.ai_runner.as_mut() {
            for reply in runner.drain() {
                if let ServiceReply::Result { result, .. } = reply {
                    if let Some(sink) = self.ai_sink.as_ref() {
                        sink.reply(result);
                    }
                }
            }
        }
    }

    /// What the assistant is told about where the person is — the folder,
    /// the view and the selection — whenever that changes. This is how
    /// "my downloads" means the folder on screen.
    fn refresh_ai_context(&mut self, cx: &mut Cx) {
        if self.ai_port.is_none() {
            return;
        }
        let text = self.ai_context_line(cx);
        if text == self.ai_context {
            return;
        }
        self.ai_context = text.clone();
        if let Some(port) = self.ai_port.as_ref() {
            port.set_context(&text);
        }
    }

    fn ai_context_line(&mut self, cx: &mut Cx) -> String {
        let Some(tab) = self.tabs.get(self.tab) else {
            return String::new();
        };
        let mode = tab.mode;
        let dir = self.current_dir();
        if chat_tools::is_private(&dir) {
            return "The person is looking at the private vault; its contents are not shared.".into();
        }
        let mut out = format!(
            "The person is looking at {} in the {} view.",
            chat_tools::short(&dir, &self.home),
            mode.label(),
        );
        let selected = self
            .with_contents(cx, |contents, _| contents.selected_entries())
            .unwrap_or_default();
        if selected.is_empty() {
            out.push_str(" Nothing is selected.");
        } else {
            out.push_str(&format!(" Selected ({}):", selected.len()));
            for entry in selected.iter().take(12) {
                out.push_str(&format!(
                    " {} ({}, {});",
                    entry.name,
                    entry.kind_text(),
                    entry.size_text()
                ));
            }
            if selected.len() > 12 {
                out.push_str(&format!(" …and {} more", selected.len() - 12));
            }
        }
        out
    }

    /// The window manager's side of the conversation.
    fn handle_wm_event(&mut self, cx: &mut Cx, event: &makepad_wm_api::WmEvent) {
        if matches!(event, makepad_wm_api::WmEvent::Adopted) {
            self.wake(cx);
            // Adopted into a real tile: now it is a running Files.
            self.open_ai_port(cx);
        }
        if let makepad_wm_api::WmEvent::Reveal { path } = event {
            self.wake(cx);
            self.reveal(cx, PathBuf::from(path));
            return;
        }
        if matches!(event, makepad_wm_api::WmEvent::Focus { focused: true }) {
            self.refresh_topology(cx);
        }
        if !self.preview.on_wm_event(event) {
            return;
        }
        let showing = self.preview.hosted_showing().is_some();

        if !showing {
            self.report(cx);
        }
    }


    // ------------------------------------------------------- context menu

    /// Open the menu at `at`. `entry` is what the press landed on; `None`
    /// means the empty space, which is a menu about the folder itself.
    fn open_menu(&mut self, cx: &mut Cx, at: DVec2, entry: Option<FileEntry>) {
        let mut rows = match &entry {
            Some(entry) => {
                let count = self
                    .with_contents(cx, |contents, _| contents.selection_count())
                    .unwrap_or(1)
                    .max(1);
                let mut rows = menu::entry_menu(count, entry.is_dir);
                if count == 1 && !entry.is_dir && !vfs::is_demo() {
                    menu::add_print(&mut rows, &entry.path);
                }
                rows
            }
            None => {
                let mode = self.tabs[self.tab].mode;
                menu::empty_menu(mode, self.clipboard.len(), self.show_hidden)
            }
        };
        let dir = self.destination(cx);
        let path = entry.as_ref().map_or(dir.as_path(), |e| e.path.as_path());
        let in_trash = self.in_trash();
        let selection = if entry.is_some() {
            self.with_contents(cx, |c, _| {
                if c.selection_count() > 1 { c.selected_entries() } else { Vec::new() }
            }).unwrap_or_default()
        } else { Vec::new() };
        let locked = |p: &Path| vfs::read_only(&self.volumes, p) || (!in_trash && self.protected(p));
        let ro = locked(path) || (self.recent() && entry.is_none())
            || selection.iter().any(|e| locked(&e.path));
        menu::restrict(&mut rows, ro, in_trash);
        if !in_trash && (!self.can_trash(path) || selection.iter().any(|e| !self.can_trash(&e.path))) {
            rows.retain(|row| row.action != MenuAction::Trash);
        }
        self.menu_target = entry;
        self.menu_rows = rows;
        self.menu_hover = None;
        self.menu_open = true;
        self.close_submenu(cx);
        self.fill_menu(cx);
        self.place_menu(cx, ids!(context_menu), at, self.menu_rows.len(), &self.menu_rows.clone());
        self.view.widget(cx, ids!(context_menu)).set_visible(cx, true);
        self.view.redraw(cx);
    }

    fn open_toolbar_menu(&mut self, cx: &mut Cx, at: DVec2, storage: bool) {
        self.close_menu(cx);
        self.set_column_menu(cx, false);
        self.menu_target = None;
        self.menu_rows = if storage {
            menu::storage_menu(self.projection, self.filter_popup_open, model::scan_all())
        } else {
            menu::toolbar_menu(self.tabs[self.tab].mode, self.show_hidden, cfg!(feature = "chat"), !vfs().is_demo() || makepad_wm_api::hosted(cx))
        };
        let dir = self.destination(cx);
        let ro = self.recent() || vfs::read_only(&self.volumes, &dir) || (!self.in_trash() && self.protected(&dir));
        let in_trash = self.in_trash();
        menu::restrict(&mut self.menu_rows, ro, in_trash);
        self.menu_open = true;
        self.fill_menu(cx);
        self.place_menu(cx, ids!(context_menu), at, self.menu_rows.len(), &self.menu_rows.clone());
        self.view.widget(cx, ids!(context_menu)).set_visible(cx, true);
        self.view.redraw(cx);
    }

    fn close_menu(&mut self, cx: &mut Cx) {
        if !self.menu_open {
            return;
        }
        self.menu_open = false;
        self.menu_rows.clear();
        self.menu_target = None;
        self.menu_hover = None;
        self.view.widget(cx, ids!(context_menu)).set_visible(cx, false);
        self.close_submenu(cx);
        self.view.redraw(cx);
    }

    fn close_submenu(&mut self, cx: &mut Cx) {
        self.submenu_open = false;
        self.submenu_hover = None;
        self.view
            .widget(cx, ids!(context_submenu))
            .set_visible(cx, false);
    }

    /// Push a card's top-left corner to `at`, kept inside the window. The
    /// overlay fills the window and its padding is the position — which is
    /// how a card gets placed without a custom layout pass.
    fn place_menu(&mut self, cx: &mut Cx, overlay: &[LiveId], at: DVec2, count: usize, rows: &[MenuRow]) {
        // The padding is measured from the overlay's own corner, and the
        // overlay starts under the window's caption bar — a press is in window
        // coordinates, so the difference has to come off. The measurement is
        // taken from the app's background, which shares the overlay's origin
        // and, unlike the overlay, has always been drawn.
        let host = self.view.view(cx, ids!(app_bg)).area().rect(cx);
        let separators = rows.iter().take(count).filter(|r| r.separator).count() as f64;
        let height = count as f64 * CTX_ROW_H + separators * CTX_SEP_H + 10.0;
        let left = (at.x - host.pos.x)
            .min(host.size.x - CTX_PANEL_W - 6.0)
            .max(0.0);
        let top = (at.y - host.pos.y).min(host.size.y - height - 6.0).max(0.0);
        // The overlay fills the window and its padding is the card's corner.
        // Set component by component: `Inset` is a name the widget prelude
        // brings in, and a runtime `script_apply_eval!` has no prelude.
        let mut panel = self.view.view(cx, overlay);
        script_apply_eval!(cx, panel, {
            padding.left: #(left)
            padding.top: #(top)
        });
    }

    /// Paint the rows the menu is currently offering into the slots.
    fn fill_menu(&mut self, cx: &mut Cx) {
        let rows = self.menu_rows.clone();
        let palette = &Palette::for_cx(cx);
        for (index, id) in CTX_IDS.iter().enumerate() {
            let slot = self.view.view(cx, *id);
            let Some(row) = rows.get(index) else {
                slot.set_visible(cx, false);
                continue;
            };
            slot.set_visible(cx, true);
            slot.widget(cx, ids!(ctx_line))
                .set_visible(cx, row.separator);
            let label = if row.submenu {
                format!("{}  ›", row.label)
            } else {
                row.label.clone()
            };
            slot.label(cx, ids!(ctx_label)).set_text(cx, &label);
            slot.label(cx, ids!(ctx_hint)).set_text(cx, row.hint);
            let hovered = self.menu_hover == Some(index);
            let bg = if hovered {
                Palette::vec4("#007aff")
            } else {
                Vec4f::default()
            };
            let text = if hovered {
                Palette::vec4("#ffffff")
            } else {
                Palette::vec4(&palette.fg)
            };
            let mut body = slot.view(cx, ids!(ctx_body));
            script_apply_eval!(cx, body, {
                draw_bg +: {color: #(bg)}
            });
            let mut label_widget = slot.label(cx, ids!(ctx_label));
            script_apply_eval!(cx, label_widget, {
                draw_text +: {color: #(text)}
            });
        }
    }

    fn fill_submenu(&mut self, cx: &mut Cx) {
        let apps = self.submenu_apps.clone();
        let palette = &Palette::for_cx(cx);
        for (index, id) in CTX_SUB_IDS.iter().enumerate() {
            let slot = self.view.view(cx, *id);
            let Some(app) = apps.get(index) else {
                slot.set_visible(cx, false);
                continue;
            };
            slot.set_visible(cx, true);
            slot.widget(cx, ids!(ctx_line)).set_visible(cx, false);
            slot.label(cx, ids!(ctx_label)).set_text(cx, &app.label);
            slot.label(cx, ids!(ctx_hint)).set_text(cx, "");
            let hovered = self.submenu_hover == Some(index);
            let bg = if hovered {
                Palette::vec4("#007aff")
            } else {
                Vec4f::default()
            };
            let text = if hovered {
                Palette::vec4("#ffffff")
            } else {
                Palette::vec4(&palette.fg)
            };
            let mut body = slot.view(cx, ids!(ctx_body));
            script_apply_eval!(cx, body, {
                draw_bg +: {color: #(bg)}
            });
            let mut label_widget = slot.label(cx, ids!(ctx_label));
            script_apply_eval!(cx, label_widget, {
                draw_text +: {color: #(text)}
            });
        }
    }

    /// Open the Open With list beside its row.
    fn open_submenu(&mut self, cx: &mut Cx, row: usize) {
        let Some(entry) = self.menu_target.clone() else {
            return;
        };
        let hosted = makepad_wm_api::hosted(cx);
        let available = |app: &str| !vfs::is_demo() && (hosted || self.available_apps.iter().any(|id| id == app));
        self.submenu_apps = menu::open_with_apps(&entry.path, &available)
            .into_iter()
            .map(|(id, label)| AppChoice { id, label })
            .collect();
        if self.submenu_apps.is_empty() {
            return;
        }
        self.submenu_open = true;
        self.submenu_hover = None;
        self.fill_submenu(cx);
        // Beside the row it belongs to, so the eye does not have to look for
        // it: the card's own left edge plus its width, at the row's height.
        let card = self.view.widget(cx, ids!(ctx_panel)).area().rect(cx);
        let separators = self.menu_rows[..row].iter().filter(|r| r.separator).count() as f64;
        let at = dvec2(
            card.pos.x + CTX_PANEL_W - 8.0,
            card.pos.y + 5.0 + row as f64 * CTX_ROW_H + separators * CTX_SEP_H,
        );
        let rows: Vec<MenuRow> = Vec::new();
        self.place_menu(cx, ids!(context_submenu), at, self.submenu_apps.len(), &rows);
        self.view
            .widget(cx, ids!(context_submenu))
            .set_visible(cx, true);
        self.view.redraw(cx);
    }

    /// Do what a row says. Every arm is a thing this app already does — a row
    /// with nothing behind it would be a lie, so there are none.
    fn fire_menu(&mut self, cx: &mut Cx, action: MenuAction) {
        let target = self.menu_target.clone();
        self.close_menu(cx);
        match action {
            MenuAction::Open => {
                if let Some(entry) = target {
                    self.open_entry(cx, entry);
                }
            }
            MenuAction::OpenWith => {}
            MenuAction::Preview => self.toggle_preview(cx),
            MenuAction::Print => {
                if let Some(entry) = target {
                    self.print_path(cx, &entry.path);
                }
            }
            MenuAction::Trash => self.trash_selection(cx),
            MenuAction::RestoreFromTrash => self.trash_action(cx, OpKind::RestoreFromTrash),
            MenuAction::DeletePermanent => self.trash_action(cx, OpKind::DeletePermanent),
            MenuAction::EmptyTrash => self.trash_action(cx, OpKind::EmptyTrash),
            MenuAction::NewFolder => self.new_folder(cx),
            MenuAction::Rename => self.begin_rename(cx),
            MenuAction::Duplicate => self.duplicate(cx),
            MenuAction::Copy => self.copy_selection(cx, false),
            MenuAction::Cut => self.copy_selection(cx, true),
            MenuAction::Paste => self.paste(cx),
            MenuAction::SelectAll => {
                self.with_contents(cx, |contents, cx| contents.select_all(cx));
                self.refresh_props(cx);
                self.report(cx);
            }
            MenuAction::ShowInFileManager => self.show_in_file_manager(cx, target),
            MenuAction::RevealInTreemap => self.reveal_in_treemap(cx, target),
            MenuAction::Properties => self.set_props(cx, true),
            MenuAction::OpenInTerminal => self.open_terminal(cx),
            MenuAction::ShowHidden => self.toggle_hidden(cx),
            MenuAction::SetMode(mode) => self.set_mode(cx, mode),
            MenuAction::SetProjection(projection) => self.set_projection_choice(cx, projection),
            MenuAction::StorageFilter => self.set_filter_popup(cx, !self.filter_popup_open),
            MenuAction::ScanSystem => {
                self.background(cx, || model::set_scan_all(!model::scan_all()), |view, cx, _| {
                    view.with_contents(cx, |contents, cx| contents.treemap(cx).remap(cx));
                });
            }
            MenuAction::Rescan => { self.with_contents(cx, |contents, cx| contents.treemap(cx).rescan(cx)); }
            MenuAction::Columns => self.set_column_menu(cx, true),
            MenuAction::EditPath => self.set_path_edit(cx, true),
            MenuAction::Chat => {
                #[cfg(feature = "chat")]
                self.toggle_chat(cx);
            }
            MenuAction::OpenWithApp(index) => {
                let (Some(entry), Some(app)) = (target, self.submenu_apps.get(index).cloned())
                else {
                    return;
                };
                self.open_path(cx, entry.path, Some(app.id));
            }
        }
    }

    /// Copy the selection into the folder it is already in — which the
    /// collision rule turns into "name (2)".
    fn duplicate(&mut self, cx: &mut Cx) {
        let paths = self.target_paths(cx);
        if paths.is_empty() {
            self.status(cx, "Nothing selected to duplicate");
            return;
        }
        self.submit(cx, OpKind::Copy, paths, None);
    }

    /// Measure the folder again and replace the map that was read back from
    /// the cache. The one thing that makes a remembered map safe: it is never
    /// more than a keystroke from being made true.
    fn rescan_map(&mut self, cx: &mut Cx) {
        if !self.tabs[self.tab].mode.is_treemap() {
            self.status(cx, "Rescanning is for the map — Cmd+5 shows it");
            return;
        }
        self.with_contents(cx, |contents, cx| contents.treemap(cx).rescan(cx));
        self.report(cx);
    }

    /// Show the entry on the map. The map is of the folder we are in, so this
    /// is a view change plus a highlight — not a search.
    fn reveal_in_treemap(&mut self, cx: &mut Cx, entry: Option<FileEntry>) {
        if !self.tabs[self.tab].mode.is_treemap() {
            self.set_mode(cx, ViewMode::Treemap);
        }
        let Some(entry) = entry else {
            return;
        };
        let name = entry.name.clone();
        let map = self.with_contents(cx, |contents, cx| contents.treemap(cx));
        if let Some(map) = map {
            map.set_selected(cx, Some(entry.path));
        }
        self.status(cx, &format!("{name} is highlighted on the map"));
    }

    /// Hand the item to the platform's own file manager — the item under the
    /// pointer, else the first of the selection, else the folder being shown.
    fn show_in_file_manager(&mut self, cx: &mut Cx, entry: Option<FileEntry>) {
        let path = match entry {
            Some(entry) => entry.path,
            None => self
                .target_paths(cx)
                .into_iter()
                .next()
                .unwrap_or_else(|| self.current_dir()),
        };
        if vfs::is_demo() || !makepad_wm_api::reveal(cx, &path) {
            if model::is_makepados() || vfs::is_demo() {
                self.reveal(cx, path);
            } else {
                self.background(cx, move || preview::show_in_file_manager(&path),
                    |view, cx, text| view.status(cx, &text));
            }
        }
    }

    fn reveal(&mut self, cx: &mut Cx, path: PathBuf) {
        if self.search_visible { self.set_search(cx, false); }
        let dir = path.parent().unwrap_or(&path).to_owned();
        if path.file_name().is_some_and(|s| s.as_encoded_bytes().starts_with(b".")) {
            self.show_hidden = true;
        }
        self.pending_select = vec![path];
        self.navigate(cx, dir, true);
    }

    fn toggle_hidden(&mut self, cx: &mut Cx) {
        self.show_hidden = !self.show_hidden;
        self.request_directory(cx);
    }

    // ---------------------------------------------------------- properties

    fn set_props(&mut self, cx: &mut Cx, open: bool) {
        self.props_open = open;
        self.view.widget(cx, ids!(props_panel)).set_visible(cx, open);
        if open {
            self.refresh_props(cx);
        } else {
            self.clear_inspection(cx);
        }
        self.view.redraw(cx);
    }

    fn set_prop(&mut self, cx: &mut Cx, id: &[LiveId], value: &str) {
        let row = self.view.view(cx, id);
        row.label(cx, ids!(prop_value)).set_text(cx, value);
    }

    fn clear_inspection(&mut self, cx: &mut Cx) {
        if let Some(cancel) = self.size_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.inspected = None;
        self.view.quick_look_pane(cx, ids!(inspector)).clear(cx);
        for id in [ids!(prop_spinner), ids!(prop_origin), ids!(prop_volume)] {
            self.view.widget(cx, id).set_visible(cx, false);
        }
    }

    fn refresh_props(&mut self, cx: &mut Cx) {
        // Every selection change comes through here.
        self.refresh_trash_bar(cx);
        if !self.props_open { return; }
        self.clear_inspection(cx);
        let mut picked = self.with_contents(cx, |c, _| c.selected_entries()).unwrap_or_default();
        let many = picked.len() > 1 || (picked.is_empty() && self.recent());
        self.view.widget(cx, ids!(inspector)).set_visible(cx, !many && !vfs::is_demo());
        if many {
            let bytes = picked.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            self.set_prop(cx, ids!(prop_name), &format!("{} selected", picked.len()));
            self.set_prop(cx, ids!(prop_kind), "Selection");
            self.set_prop(cx, ids!(prop_size), &format!("{} excluding folders", model::format_size(bytes, false)));
            for id in [ids!(prop_modified), ids!(prop_created), ids!(prop_permissions), ids!(prop_opens), ids!(prop_path)] {
                self.set_prop(cx, id, "—");
            }
            return;
        }
        let entry = picked.pop();
        let path = entry.as_ref().map(|e| e.path.clone()).unwrap_or_else(|| self.current_dir());
        self.inspected = Some(path.clone());
        if !vfs::is_demo() {
            self.view.quick_look_pane(cx, ids!(inspector)).set_path(cx, &path);
        }
        self.set_prop(cx, ids!(prop_name), &display_name(&path));
        self.set_prop(cx, ids!(prop_path), &path.parent().unwrap_or(&path).display().to_string());
        if let Some(mount) = vfs::stat_mount(&self.volumes, &path) {
            let badge = format!("{}{}{}", mount.kind, if mount.read_only { " · Read only" } else { "" },
                if mount.overlay { " · Overlay" } else { "" });
            self.set_prop(cx, ids!(prop_volume), &badge);
            self.view.widget(cx, ids!(prop_volume)).set_visible(cx, true);
        }
        for id in [ids!(prop_kind), ids!(prop_modified), ids!(prop_created), ids!(prop_permissions), ids!(prop_opens)] {
            self.set_prop(cx, id, "—");
        }
        self.set_prop(cx, ids!(prop_size), "Measuring…");
        self.view.widget(cx, ids!(prop_spinner)).set_visible(cx, true);
        let cancel = Arc::new(AtomicBool::new(false));
        self.size_cancel = Some(cancel.clone());
        let work = move || {
            if cancel.load(Ordering::Relaxed) { return None; }
            let entry = entry.or_else(|| vfs().stat(&path).ok());
            Some((path.clone(), entry, octal_mode(&path), vfs().quarantine(&path), cancel))
        };
        let apply = |view: &mut Self, cx: &mut Cx, result: Option<(PathBuf, Option<FileEntry>, String, Option<Provenance>, Arc<AtomicBool>)>| {
            let Some((path, entry, mode, origin, cancel)) = result else { return };
            if cancel.load(Ordering::Relaxed) { return; }
            if let Some(mark) = origin {
                view.set_prop(cx, ids!(prop_origin), &provenance_text(&mark));
                view.view.widget(cx, ids!(prop_origin)).set_visible(cx, true);
                view.view.widget(cx, ids!(clear_quarantine)).set_visible(cx, !view.protected(&path));
            }
            if let Some(e) = entry {
                view.set_prop(cx, ids!(prop_name), &e.name);
                view.set_prop(cx, ids!(prop_kind), &e.kind_text());
                view.set_prop(cx, ids!(prop_modified), &e.modified_text());
                view.set_prop(cx, ids!(prop_created), &e.created_text());
                view.set_prop(cx, ids!(prop_permissions), &format!("{mode}  {}", e.permissions));
                view.set_prop(cx, ids!(prop_opens), if e.is_dir { "Files" } else { makepad_wm_api::viewer_for(&path) });
                if !e.is_dir {
                    view.display_bytes(cx, e.size);
                    return;
                }
            }
            if vfs().is_instant() {
                view.display_bytes(cx, vfs().total_bytes(&path, &cancel));
                return;
            }
            view.inspector_jobs.run(cx, move || {
                let bytes = vfs().total_bytes(&path, &cancel);
                (bytes, cancel)
            }, |view, cx, (bytes, cancel)| {
                if !cancel.load(Ordering::Relaxed) { view.display_bytes(cx, bytes); }
            });
        };
        if vfs().is_instant() { apply(self, cx, work()); }
        else { self.inspector_jobs.run(cx, work, apply); }
    }

    fn display_bytes(&mut self, cx: &mut Cx, bytes: u64) {
        self.view.widget(cx, ids!(prop_spinner)).set_visible(cx, false);
        self.set_prop(cx, ids!(prop_size), &format!("{} ({bytes} bytes)", model::format_size(bytes, false)));
    }

    // ------------------------------------------------------ file operations

    fn next_op_id(&mut self) -> u64 {
        self.op_id = self.op_id.wrapping_add(1);
        self.op_id
    }

    fn trash_selection(&mut self, cx: &mut Cx) {
        if self.in_trash() {
            return self.trash_action(cx, OpKind::DeletePermanent);
        }
        let paths = self.target_paths(cx);
        if paths.is_empty() { return self.status(cx, "Select an item to move to Trash"); }
        if paths.iter().any(|p| !self.can_trash(p)) {
            return self.status(cx, "Trash is unavailable for this selection");
        }
        self.submit(cx, OpKind::Trash, paths, None);
    }

    fn trash_action(&mut self, cx: &mut Cx, kind: OpKind) {
        if !self.in_trash() || self.locked() { return; }
        let items = if kind == OpKind::EmptyTrash {
            self.trash_items.clone()
        } else {
            self.trash_picked(cx)
        };
        if items.is_empty() { return self.status(cx, "No Trash items to process"); }
        if kind == OpKind::RestoreFromTrash {
            return self.run_trash(cx, Confirmation { kind, items });
        }
        self.confirm(cx, kind, items);
    }

    fn trash_picked(&mut self, cx: &mut Cx) -> TrashItems {
        self.with_contents(cx, |c, _| c.selected_entries()).unwrap_or_default()
            .into_iter().filter_map(|e| Some((e.path, e.trash_id?, e.size))).collect()
    }

    fn refresh_trash_bar(&mut self, cx: &mut Cx) {
        if !self.in_trash() { return; }
        let picked = !self.trash_picked(cx).is_empty();
        self.view.button(cx, ids!(put_back)).set_enabled(cx, picked);
        self.view.button(cx, ids!(empty_trash)).set_enabled(cx, !self.trash_items.is_empty());
    }

    /// Ask before anything that cannot be undone.
    fn confirm(&mut self, cx: &mut Cx, kind: OpKind, items: TrashItems) {
        let (title, button) = confirmation_text(kind, &items);
        self.view.label(cx, ids!(confirm_title)).set_text(cx, &title);
        self.view.button(cx, ids!(confirm_delete)).set_text(cx, button);
        self.confirmation = Some(Confirmation { kind, items });
        self.view.widget(cx, ids!(confirm_layer)).set_visible(cx, true);
        self.view.redraw(cx);
    }

    /// Delete without the Trash, after confirmation. In the Trash this is the
    /// same deletion its menu offers.
    fn delete_immediately(&mut self, cx: &mut Cx) {
        if self.in_trash() {
            return self.trash_action(cx, OpKind::DeletePermanent);
        }
        let paths = self.target_paths(cx);
        if paths.is_empty() { return self.status(cx, "Select an item to delete"); }
        if paths.iter().any(|p| !self.can_trash(p) && !p.starts_with("/secrets")) {
            return self.status(cx, "These items cannot be deleted here");
        }
        let kind = if paths.iter().all(|p| p.starts_with("/secrets")) { OpKind::Shred } else { OpKind::DeleteImmediately };
        self.confirm(cx, kind, paths.into_iter().map(|p| (p, String::new(), 0)).collect());
    }

    fn finish_confirmation(&mut self, cx: &mut Cx, confirmed: bool) {
        self.view.widget(cx, ids!(confirm_layer)).set_visible(cx, false);
        if let Some(action) = self.confirmation.take().filter(|_| confirmed) {
            self.run_trash(cx, action);
        }
        self.view.redraw(cx);
    }

    fn run_trash(&mut self, cx: &mut Cx, action: Confirmation) {
        let receipts = !matches!(action.kind, OpKind::DeleteImmediately | OpKind::Shred);
        let (paths, ids): (Vec<_>, Vec<_>) = action.items.into_iter().map(|(path, id, _)| (path, id)).unzip();
        let ids = if receipts { ids } else { Vec::new() };
        self.submit_to(cx, action.kind, paths, self.current_dir(), None, ids);
    }

    fn submit(&mut self, cx: &mut Cx, kind: OpKind, sources: Vec<PathBuf>, new_name: Option<String>) {
        if self.recent() && matches!(kind, OpKind::NewFolder | OpKind::Copy | OpKind::Move) {
            return self.status(cx, "Choose a destination folder first");
        }
        let dest = self.destination(cx);
        self.submit_to(cx, kind, sources, dest, new_name, Vec::new());
    }

    fn submit_to(&mut self, cx: &mut Cx, kind: OpKind, sources: Vec<PathBuf>, dest_dir: PathBuf,
        new_name: Option<String>, trash_ids: Vec<String>) {
        let writes_dest = matches!(kind, OpKind::NewFolder | OpKind::Copy | OpKind::Move | OpKind::Drop);
        let writes_source = matches!(kind, OpKind::Rename | OpKind::Move | OpKind::Trash | OpKind::DeleteImmediately);
        let uses_trash = kind.is_trash() && !matches!(kind, OpKind::DeleteImmediately | OpKind::Shred);
        if (writes_dest && self.protected(&dest_dir))
            || (writes_source && sources.iter().any(|p| self.protected(p)))
            || (uses_trash && vfs::read_only(&self.volumes, &trash_dir(&self.home))) {
            return self.status(cx, "This location is read only");
        }
        let id = self.next_op_id();
        // Remembered now, applied when the job reports back: the size map can
        // be corrected by arithmetic instead of another walk of the disk, but
        // only if it knows what went where, and `OpUpdate::Done` says only
        // where things landed.
        self.remember_for_map(id, MapEffect::of(kind), sources.clone());
        let request = OpRequest {
            id,
            kind,
            sources,
            trash_ids,
            dest_dir,
            new_name,
        };
        // An in-memory tree changes at once: sending it to a worker would only
        // buy a progress bar for work that is already finished.
        if vfs().is_instant() {
            let update = match vfs().perform(&request) {
                Ok(outcome) => OpUpdate::Done {
                    id,
                    kind,
                    message: outcome.message,
                    undo: outcome.undo,
                    retired_ids: request.trash_ids,
                    touched: outcome.touched,
                },
                Err(message) => OpUpdate::Failed { id, kind, message },
            };
            self.apply_op_update(cx, update);
            return;
        }
        let Some(engine) = self.ops.as_ref() else {
            return;
        };
        engine.submit(request);
        self.active_op = Some(id);
        self.show_progress(cx, true, 0.0, &format!("{}…", kind.verb()));
    }

    fn show_progress(&mut self, cx: &mut Cx, on: bool, fraction: f64, text: &str) {
        self.view.widget(cx, ids!(progress_row)).set_visible(cx, on);
        if on {
            self.view.label(cx, ids!(progress_label)).set_text(cx, text);
            let width = (fraction.clamp(0.0, 1.0) * 150.0).round();
            let mut fill = self.view.view(cx, ids!(progress_fill));
            script_apply_eval!(cx, fill, {
                width: #(width)
            });
        }
        self.view.redraw(cx);
    }

    /// Put the progress row away once the engine has nothing left to do. A
    /// batch rename is many jobs; hiding the row on the first `Done` would
    /// make the rest of them invisible.
    fn finish_op(&mut self, cx: &mut Cx) {
        let busy = self.ops.as_ref().map(|engine| engine.busy()).unwrap_or(false);
        if !busy {
            self.show_progress(cx, false, 0.0, "");
        }
    }

    fn drain_ops(&mut self, cx: &mut Cx) {
        let updates = self
            .ops
            .as_ref()
            .map(|engine| engine.drain())
            .unwrap_or_default();
        for update in updates {
            self.apply_op_update(cx, update);
        }
    }

    /// One finished (or progressing) operation, whichever filesystem did it.
    fn apply_op_update(&mut self, cx: &mut Cx, update: OpUpdate) {
        {
            match update {
                OpUpdate::Progress {
                    id,
                    kind,
                    done,
                    total,
                    current,
                } => {
                    if self.active_op != Some(id) {
                        return;
                    }
                    let fraction = if total == 0 {
                        0.0
                    } else {
                        done as f64 / total as f64
                    };
                    let text = if kind.is_trash() {
                        format!("{} {} · {done} of {total} items", kind.verb(), current)
                    } else { format!(
                        "{} {} — {} of {}",
                        kind.verb(),
                        current,
                        model::format_size(done, false),
                        model::format_size(total, false)
                    ) };
                    self.show_progress(cx, true, fraction, &text);
                }
                OpUpdate::Done {
                    id,
                    kind,
                    message,
                    undo,
                    touched,
                    retired_ids,
                } => {
                    if let Some(undo) = undo {
                        self.journal.push(undo);
                    }
                    if self.active_op == Some(id) {
                        self.active_op = None;
                    }
                    self.finish_op(cx);
                    self.journal.forget_trash(&retired_ids);
                    if kind == OpKind::NewFolder {
                        self.pending_rename = touched.first().cloned();
                    }
                    if (kind.is_trash() || kind == OpKind::Drop) && self.tabs[self.tab].mode.is_treemap() {
                        self.with_contents(cx, |c, cx| c.treemap(cx).rescan(cx));
                    }
                    self.map_absorb(cx, id, &touched);
                    self.pending_select = touched;
                    self.status(cx, &message);
                    self.pending_status = Some(message);
                    self.request_directory(cx);
                }
                OpUpdate::ShredRequired { id, paths } => {
                    self.map_jobs.retain(|job| job.id != id);
                    if self.active_op == Some(id) {
                        self.active_op = None;
                    }
                    self.finish_op(cx);
                    self.confirm(cx, OpKind::Shred, paths.into_iter().map(|p| (p, String::new(), 0)).collect());
                }
                OpUpdate::Failed { id, kind, message } => {
                    // Nothing happened, so the map is still right.
                    self.map_jobs.retain(|job| job.id != id);
                    if self.active_op == Some(id) {
                        self.active_op = None;
                    }
                    self.finish_op(cx);
                    let text = format!("{} failed — {message}", kind.verb());
                    self.status(cx, &text);
                    self.pending_status = Some(text);
                    self.request_directory(cx);
                }
            }
        }
    }

    fn copy_selection(&mut self, cx: &mut Cx, cut: bool) {
        let paths = self.target_paths(cx);
        if paths.is_empty() {
            self.status(cx, "Nothing selected to copy");
            return;
        }
        if cut && (self.in_trash() || paths.iter().any(|p| self.protected(p))) {
            return self.status(cx, "These items can only be copied");
        }
        let count = paths.len();
        self.clipboard = paths;
        self.clipboard_cut = cut;
        self.status(
            cx,
            &format!(
                "{} {} item{} — Cmd+V pastes {} here or in another tab",
                if cut { "Cut" } else { "Copied" },
                count,
                if count == 1 { "" } else { "s" },
                if count == 1 { "it" } else { "them" }
            ),
        );
    }

    fn paste(&mut self, cx: &mut Cx) {
        if self.clipboard.is_empty() {
            self.status(cx, "The clipboard is empty");
            return;
        }
        let dir = self.destination(cx);
        if self.recent() || self.protected(&dir) {
            return self.status(cx, "Choose a writable folder first");
        }
        let sources = self.clipboard.clone();
        let kind = if self.clipboard_cut {
            OpKind::Move
        } else {
            OpKind::Copy
        };
        // A cut is spent once it is pasted; a copy stays on the clipboard the
        // way it does everywhere else.
        if self.clipboard_cut {
            self.clipboard.clear();
        }
        self.submit(cx, kind, sources, None);
    }

    /// The paths a file operation starts from.
    ///
    /// Normally that is the listing's selection. On the treemap it usually
    /// cannot be: nearly everything the map draws lives below the folder being
    /// listed, so the map's own pick is the answer instead. Telling somebody
    /// mid-cleanup that nothing is selected while a 6 GB rectangle sits
    /// outlined in front of them would be a lie.
    fn target_paths(&mut self, cx: &mut Cx) -> Vec<PathBuf> {
        let paths: Vec<PathBuf> = self
            .with_contents(cx, |contents, _| contents.selected_entries())
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.path)
            .collect();
        if !paths.is_empty() || !self.tabs[self.tab].mode.is_treemap() {
            return paths;
        }
        self.with_contents(cx, |contents, cx| contents.treemap(cx).selection())
            .flatten()
            .map(|path| vec![path])
            .unwrap_or_default()
    }

    fn new_folder(&mut self, cx: &mut Cx) {
        if self.tabs[self.tab].mode.is_treemap() {self.set_mode(cx, ViewMode::Icons);}
        self.submit(cx, OpKind::NewFolder, Vec::new(), Some("untitled folder".into()));
    }

    fn undo(&mut self, cx: &mut Cx) {
        let Some(undo) = self.journal.pop() else {
            self.status(cx, "Nothing to undo");
            return;
        };
        let id = self.next_op_id();
        // An undo is a move backwards, and both sides of it are already known
        // — so the map follows it without a rescan too.
        if let Undo::Moved { pairs } = &undo {
            let sources = pairs.iter().map(|(_, to)| to.clone()).collect();
            self.remember_for_map(id, MapEffect::Move, sources);
        }
        let description = undo.describe();
        if vfs().is_instant() {
            let update = match vfs().perform_undo(&undo) {
                Ok(outcome) => OpUpdate::Done {
                    id,
                    kind: OpKind::Move,
                    message: outcome.message,
                    undo: None,
                    retired_ids: Vec::new(),
                    touched: outcome.touched,
                },
                Err(message) => OpUpdate::Failed {
                    id,
                    kind: OpKind::Move,
                    message,
                },
            };
            self.apply_op_update(cx, update);
            self.status(cx, &description);
            return;
        }
        let Some(engine) = self.ops.as_ref() else {
            return;
        };
        engine.submit_undo(id, undo);
        self.active_op = Some(id);
        self.show_progress(cx, true, 0.0, &description);
        let left = self.journal.len();
        self.status(
            cx,
            &format!(
                "{description} — {left} step{} left to undo",
                if left == 1 { "" } else { "s" }
            ),
        );
    }

    // -------------------------------------------------------------- rename

    fn begin_rename(&mut self, cx: &mut Cx) {
        let picked = self
            .with_contents(cx, |contents, _| contents.selected_entries())
            .unwrap_or_default();
        if self.in_trash() || picked.iter().any(|entry| self.protected(&entry.path)) {
            return self.status(cx, "These items cannot be renamed here");
        }
        match picked.len() {
            0 => self.status(cx, "Select a file first — F2 renames it"),
            1 => {
                let path = picked[0].path.clone();
                if self.tabs[self.tab].mode.is_treemap() {
                    self.status(cx, "Renaming needs a list view — Cmd+1, 2 or 3");
                    return;
                }
                self.with_contents(cx, |contents, cx| contents.begin_rename(cx, &path));
                self.status(cx, "Type the new name, Enter to rename, Esc to leave it");
            }
            _ => self.open_batch(cx, picked.into_iter().map(|e| e.path).collect()),
        }
    }

    fn commit_rename(&mut self, cx: &mut Cx, path: PathBuf, name: String) {
        if let Some(problem) = rename::name_error(&name) {
            self.status(cx, problem);
            return;
        }
        if name == display_name(&path) {
            self.report(cx);
            return;
        }
        self.pending_select = vec![path.with_file_name(&name)];
        self.submit(cx, OpKind::Rename, vec![path], Some(name));
    }

    // -------------------------------------------------------- batch rename

    fn open_batch(&mut self, cx: &mut Cx, targets: Vec<PathBuf>) {
        self.batch_targets = targets;
        self.batch_open = true;
        let count = self.batch_targets.len();
        self.view.label(cx, ids!(batch_title)).set_text(
            cx,
            &format!("Rename {} item{}", count, if count == 1 { "" } else { "s" }),
        );
        for id in [ids!(batch_find), ids!(batch_replace), ids!(batch_pattern)] {
            let row = self.view.view(cx, id);
            row.text_input(cx, ids!(field_input)).set_text(cx, "");
        }
        self.view.widget(cx, ids!(batch_dialog)).set_visible(cx, true);
        self.refresh_batch_preview(cx);
        self.focus_soon(cx, FocusTarget::Batch);
        self.view.redraw(cx);
    }

    fn close_batch(&mut self, cx: &mut Cx) {
        self.batch_open = false;
        self.batch_targets.clear();
        self.view.widget(cx, ids!(batch_dialog)).set_visible(cx, false);
        cx.set_key_focus(Area::Empty);
        self.report(cx);
        self.view.redraw(cx);
    }

    fn batch_field(&mut self, cx: &mut Cx, id: &[LiveId]) -> String {
        self.view.view(cx, id).text_input(cx, ids!(field_input)).text()
    }

    /// What the dialog's fields would do, computed by the same function that
    /// will do it — so the preview cannot drift from the result.
    fn batch_plan(&mut self, cx: &mut Cx) -> Vec<(PathBuf, String)> {
        let find = self.batch_field(cx, ids!(batch_find));
        let replace = self.batch_field(cx, ids!(batch_replace));
        let pattern = self.batch_field(cx, ids!(batch_pattern));
        let mode = BatchMode::from_fields(&find, &replace, &pattern);
        let names: Vec<String> = self
            .batch_targets
            .iter()
            .map(|p| display_name(p))
            .collect();
        let renamed = rename::batch_rename(&names, &mode, 1);
        if rename::is_noop(&names, &renamed) {
            return Vec::new();
        }
        self.batch_targets
            .iter()
            .cloned()
            .zip(renamed)
            .filter(|(path, name)| &display_name(path) != name)
            .collect()
    }

    fn refresh_batch_preview(&mut self, cx: &mut Cx) {
        let plan = self.batch_plan(cx);
        let text = if plan.is_empty() {
            "Nothing would change yet.".to_string()
        } else {
            let mut lines: Vec<String> = plan
                .iter()
                .take(6)
                .map(|(path, name)| format!("{}  →  {}", display_name(path), name))
                .collect();
            if plan.len() > lines.len() {
                lines.push(format!("…and {} more", plan.len() - lines.len()));
            }
            lines.join("\n")
        };
        self.view.label(cx, ids!(batch_preview)).set_text(cx, &text);
    }

    fn apply_batch(&mut self, cx: &mut Cx) {
        let plan = self.batch_plan(cx);
        if plan.is_empty() {
            self.status(cx, "That pattern would not change any name");
            return;
        }
        let count = plan.len();
        self.close_batch(cx);
        // One rename job per file: the engine's Rename takes a single source,
        // and a failure on one name must not abandon the rest.
        let mut selected = Vec::with_capacity(count);
        for (path, name) in plan {
            selected.push(path.with_file_name(&name));
            self.submit(cx, OpKind::Rename, vec![path], Some(name));
        }
        self.pending_select = selected;
        self.status(cx, &format!("Renaming {count} items"));
    }

    // ------------------------------------------------------------ terminal

    fn open_terminal(&mut self, cx: &mut Cx) {
        if vfs().is_demo() {
            // The WM supplies its generated demo home to an unqualified
            // terminal launch; a virtual /Demo path is not a disk directory.
            let request=makepad_wm_api::WmRequest::Launch {app: "terminal".into(),args: Vec::new()};
            let sent=makepad_wm_api::send(cx,&request);
            self.status(cx,if sent {"Opening Terminal"} else {"Open this demo in the window manager to use Terminal"});
            return;
        }
        let dir = self.current_dir();
        let request = makepad_wm_api::WmRequest::Launch {
            app: "terminal".to_string(),
            args: vec!["--cwd".to_string(), dir.display().to_string()],
        };
        if makepad_wm_api::send(cx, &request) {
            self.status(cx, &format!("Opening a terminal in {}", dir.display()));
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.background(cx, move || {
            let Some(bin) = preview::sibling_bin("terminal") else {
                return "Terminal is unavailable".to_string();
            };
            match Command::new(&bin).arg("--cwd").arg(&dir).spawn() {
                Ok(_) => format!("Opening a terminal in {}", dir.display()),
                Err(error) => format!("Could not start terminal: {error}"),
            }
        }, |view, cx, message| view.status(cx, &message));
        #[cfg(target_arch = "wasm32")]
        {
            self.status(cx, "Terminal is not in this demo");
        }
    }

    // ---------------------------------------------------------------- open

    fn open_entry(&mut self, cx: &mut Cx, entry: FileEntry) {
        if entry.is_dir {
            self.navigate(cx, entry.path, true);
            return;
        }
        self.open_path(cx, entry.path, None);
    }

    fn open_path(&mut self, cx: &mut Cx, path: PathBuf, app: Option<String>) {
        if vfs::is_demo() {
            self.status(cx, "Opening external applications is unavailable in the demo");
            return;
        }
        if !app.as_ref().is_some_and(String::is_empty) && makepad_wm_api::send(cx,
            &makepad_wm_api::WmRequest::Open { app: app.clone(), path: path.display().to_string() }) {
            self.status(cx, &format!("Opening {}", display_name(&path)));
            return;
        }
        self.background(cx, move || preview::open_native(&path, app.as_deref()), |view, cx, text| view.status(cx, &text));
    }

    fn describe(&mut self, cx: &mut Cx, entry: &FileEntry) {
        // The listing's selection is what "this" means outside the map, so the
        // ask panel's chip follows it here the same way it follows the pick.
        self.refresh_chat(cx);
        let picked = self
            .with_contents(cx, |contents, _| contents.selection_count())
            .unwrap_or(1);
        // An open Quick Look panel follows the selection, the way Finder's
        // does: the same viewer is retargeted, so arrow keys dial through
        // previews without this window ever losing the keyboard.
        if self.preview.retarget(&entry.path) {
            self.present_preview(cx, entry);
        }
        if picked > 1 {
            self.report(cx);
            self.refresh_props(cx);
            return;
        }
        if self.tabs[self.tab].mode == ViewMode::Columns { self.update_count(cx); }
        let text = if entry.is_dir {
            format!("{} — folder", entry.name)
        } else {
            format!(
                "{} — {} — {} — {} — opens with {}",
                entry.name,
                entry.kind.label(),
                model::format_size(entry.size, false),
                entry.modified_text(),
                makepad_wm_api::viewer_for(&entry.path),
            )
        };
        self.status(cx, &text);
        self.refresh_props(cx);
    }

    // ------------------------------------------------------------ printing

    fn print_path(&mut self, cx: &mut Cx, path: &Path) {
        if vfs::is_demo() {
            return;
        }
        if let Some(request) = print_request(path) {
            self.view.print_sheet(cx, ids!(print_sheet)).open(cx, request);
        }
    }

    // ------------------------------------------------------------ keyboard

    fn handle_key(&mut self, cx: &mut Cx, event: &KeyEvent) {
        let command = event.modifiers.control || event.modifiers.logo;
        let shift = event.modifiers.shift && self.preview.showing().is_none();

        if self.preview.showing().is_some() && !matches!(event.key_code,
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::ArrowUp | KeyCode::ArrowDown) {
            if !event.is_repeat && matches!(event.key_code, KeyCode::Space | KeyCode::Escape) {
                self.close_preview(cx);
            }
            return;
        }

        // Escape unwinds whatever is on top, innermost first.
        if event.key_code == KeyCode::Escape {
            // The caret in the filter's query field first: Escape clears what
            // is typed there, and only an already-empty field lets Escape
            // mean anything bigger. The sidebar itself is the funnel's to
            // close, never Escape's — a surprise-closing panel loses work.
            if self.filter_popup_open && self.filter_is_typing(cx) {
                let field = self.view.text_input(cx, ids!(filter_query));
                if !field.text().is_empty() {
                    field.set_text(cx, "");
                    self.rebuild_filter(cx);
                    return;
                }
            }
            if self.menu_open {
                return self.close_menu(cx);
            }
            // Only while the caret is actually in the ask field: Escape on the
            // map still means "zoom back out", panel or no panel.
            #[cfg(feature = "chat")]
            if self.chat_open && self.chat_is_typing(cx) {
                return self.toggle_chat(cx);
            }
            // A zoomed treemap is one of the things Escape is on top of: it
            // steps back out one folder before Escape means anything else.
            if self.tabs[self.tab].mode.is_treemap()
                && self
                    .with_contents(cx, |contents, cx| contents.treemap(cx).zoom_out(cx))
                    .unwrap_or(false)
            {
                return self.report(cx);
            }
            if self.batch_open {
                return self.close_batch(cx);
            }
            if self.column_menu_open {
                return self.set_column_menu(cx, false);
            }
            if self.path_edit_open {
                return self.set_path_edit(cx, false);
            }
            if self
                .with_contents(cx, |contents, _| contents.is_renaming())
                .unwrap_or(false)
            {
                self.with_contents(cx, |contents, cx| contents.cancel_rename(cx));
                return self.report(cx);
            }
            if self.preview.hosted_showing().is_some() || self.preview.showing().is_some() {
                self.close_preview(cx);
            } else if self.search_visible {
                self.set_search(cx, false);
            } else {
                self.with_contents(cx, |contents, cx| contents.clear_selection(cx));
                self.refresh_props(cx);
                self.report(cx);
            }
            return;
        }

        // A key is text while the key focus takes typed text, whichever field
        // has it; the field's panel drops that focus when it closes.
        // Backspace typed in the filter once fell through to "go up", navigated
        // away and started a new scan mid-keystroke.
        let editing = cx.key_focus_takes_text() && self.preview.showing().is_none();

        if !editing && is_print_shortcut(event) {
            let picked = self.with_contents(cx, |c, _| (c.selection_count(), c.selected_entry()));
            if let Some((count, Some(entry))) = picked {
                if count <= 1 && !entry.is_dir {
                    self.print_path(cx, &entry.path);
                }
            }
            return;
        }

        if command {
            match event.key_code {
                #[cfg(feature = "chat")]
                KeyCode::KeyK => return self.toggle_chat(cx),
                KeyCode::KeyT if !shift => return self.new_tab(cx),
                KeyCode::KeyW => return self.close_tab(cx),
                KeyCode::LBracket if shift => return self.switch_tab(cx, -1),
                KeyCode::RBracket if shift => return self.switch_tab(cx, 1),
                KeyCode::KeyL => return self.set_path_edit(cx, !self.path_edit_open),
                KeyCode::KeyD if !editing => return self.bookmark_current(cx),
                KeyCode::KeyN if shift => return self.new_folder(cx),
                KeyCode::KeyI if !editing => {
                    let open = !self.props_open;
                    return self.set_props(cx, open);
                }
                KeyCode::KeyZ if !editing => return self.undo(cx),
                KeyCode::KeyC if !editing => return self.copy_selection(cx, false),
                KeyCode::KeyX if !editing => return self.copy_selection(cx, true),
                KeyCode::KeyV if !editing => return self.paste(cx),
                KeyCode::KeyA if !editing => {
                    self.with_contents(cx, |contents, cx| contents.select_all(cx));
                    self.refresh_props(cx);
                    self.report(cx);
                    return;
                }
                KeyCode::Backspace if !editing && !event.is_repeat && event.modifiers.alt => {
                    return self.delete_immediately(cx);
                }
                KeyCode::Backspace if !editing && !event.is_repeat => return self.trash_selection(cx),
                KeyCode::KeyO if !editing => {
                    if let Some(entry) = self.with_contents(cx, |c, _| c.selected_entry()).flatten() {
                        self.open_entry(cx, entry);
                    }
                    return;
                }
                KeyCode::Equals | KeyCode::NumpadAdd if !editing => return self.zoom(cx, 1),
                KeyCode::Minus | KeyCode::NumpadSubtract if !editing => return self.zoom(cx, -1),
                KeyCode::KeyH => return self.toggle_hidden(cx),
                KeyCode::KeyF => {
                    self.set_search(cx, !self.search_visible);
                    return;
                }
                KeyCode::KeyR if !editing => return self.rescan_map(cx),
                KeyCode::Key1 => return self.set_mode(cx, ViewMode::Icons),
                KeyCode::Key2 => return self.set_mode(cx, ViewMode::List),
                KeyCode::Key3 => return self.set_mode(cx, ViewMode::Columns),
                KeyCode::Key4 => return self.set_mode(cx, ViewMode::Gallery),
                KeyCode::Key5 => return self.set_mode(cx, ViewMode::Treemap),
                _ => {}
            }
        }
        // Ctrl+Tab cycles tabs even on macOS, where Cmd+Tab belongs to the OS.
        if event.key_code == KeyCode::Tab && event.modifiers.control {
            return self.switch_tab(cx, if shift { -1 } else { 1 });
        }
        if event.key_code == KeyCode::F2 && !editing {
            return self.begin_rename(cx);
        }
        if event.key_code == KeyCode::F5 && !editing {
            return self.rescan_map(cx);
        }
        if event.key_code == KeyCode::Delete && !editing && !event.is_repeat {
            return self.trash_selection(cx);
        }
        if editing {
            return;
        }
        // On the map, Enter zooms into the picked folder and Backspace steps
        // back out of one — the same pair the list view uses for open and go
        // up, meaning the same two things one level in.
        if self.tabs[self.tab].mode.is_treemap() {
            match event.key_code {
                KeyCode::ReturnKey | KeyCode::NumpadEnter => {
                    if self
                        .with_contents(cx, |contents, cx| {
                            contents.treemap(cx).zoom_into_selection(cx)
                        })
                        .unwrap_or(false)
                    {
                        return self.report(cx);
                    }
                }
                KeyCode::Backspace => {
                    if self
                        .with_contents(cx, |contents, cx| contents.treemap(cx).zoom_out(cx))
                        .unwrap_or(false)
                    {
                        return self.report(cx);
                    }
                }
                // Q and E step the orbit, the keyboard's version of the
                // left-drag. A no-op on the flat map.
                KeyCode::KeyQ => {
                    self.with_contents(cx, |contents, cx| {
                        contents.treemap(cx).orbit_by(cx, -0.26, 0.0);
                    });
                    return;
                }
                KeyCode::KeyE => {
                    self.with_contents(cx, |contents, cx| {
                        contents.treemap(cx).orbit_by(cx, 0.26, 0.0);
                    });
                    return;
                }
                _ => {}
            }
        }
        match event.key_code {
            KeyCode::Space => self.toggle_preview(cx),
            KeyCode::Backspace => self.go_up(cx),
            // Cmd/Ctrl+Up is the desktop's "open parent folder".
            KeyCode::ArrowUp if command => self.go_up(cx),
            KeyCode::ReturnKey | KeyCode::NumpadEnter => self.begin_rename(cx),
            KeyCode::ArrowLeft | KeyCode::ArrowRight if self.tabs[self.tab].mode == ViewMode::Columns
                && self.preview.showing().is_none() => {
                let right = event.key_code == KeyCode::ArrowRight;
                if let Some(action) = self.with_contents(cx, |c, cx| c.move_column(cx, right)).flatten() {
                    self.handle_contents_action(cx, action);
                }
            }
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::ArrowUp | KeyCode::ArrowDown => {
                let stride = self
                    .with_contents(cx, |contents, _| contents.row_stride())
                    .unwrap_or(1);
                let amount = match event.key_code {
                    KeyCode::ArrowLeft => -1,
                    KeyCode::ArrowRight => 1,
                    KeyCode::ArrowUp => -stride,
                    _ => stride,
                };
                let selected = self
                    .with_contents(cx, |contents, cx| contents.move_selection(cx, amount, shift))
                    .flatten();
                if let Some(entry) = selected {
                    self.describe(cx, &entry);
                }
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------- events

    /// Note what a job will do to the size map, so its completion can be
    /// folded in rather than triggering a rescan. Bounded: a job that never
    /// reports back must not leave a record here forever.
    fn remember_for_map(&mut self, id: u64, effect: MapEffect, sources: Vec<PathBuf>) {
        if matches!(effect, MapEffect::Nothing) || sources.is_empty() {
            return;
        }
        if self.map_jobs.len() >= 32 {
            self.map_jobs.remove(0);
        }
        self.map_jobs.push(MapJob {
            id,
            effect,
            sources,
        });
    }

    /// Correct the size map for a job that just finished. `touched` is where
    /// things ended up, in the same order as the sources that produced them.
    fn map_absorb(&mut self, cx: &mut Cx, id: u64, touched: &[PathBuf]) {
        let Some(index) = self.map_jobs.iter().position(|job| job.id == id) else {
            return;
        };
        let job = self.map_jobs.remove(index);
        let map = self.with_contents(cx, |contents, cx| contents.treemap(cx));
        let Some(map) = map else { return };
        match job.effect {
            MapEffect::Nothing => {}
            MapEffect::Move => {
                // A job that reported fewer destinations than sources did not
                // move all of them; the ones it cannot account for are treated
                // as gone from where they were, which is the one thing that is
                // certainly true.
                let moves: Vec<(PathBuf, Option<PathBuf>)> = job
                    .sources
                    .into_iter()
                    .enumerate()
                    .map(|(i, from)| (from, touched.get(i).cloned()))
                    .collect();
                map.absorb_moves(cx, &moves);
            }
            MapEffect::Copy => {
                let copies: Vec<(PathBuf, PathBuf)> = job
                    .sources
                    .into_iter()
                    .zip(touched.iter().cloned())
                    .collect();
                map.absorb_copies(cx, &copies);
            }
        }
    }

    fn handle_contents_action(&mut self, cx: &mut Cx, action: FileContentsAction) {
        match action {
            FileContentsAction::Open(entry) => self.open_entry(cx, entry),
            // On the map the status line belongs to the map: it says what is
            // on screen and what was picked, which is more than one entry's
            // description and never goes stale behind it.
            FileContentsAction::Selected(entry) => {
                if self.tabs[self.tab].mode.is_treemap() {
                    self.report(cx)
                } else {
                    self.describe(cx, &entry)
                }
            }
            FileContentsAction::Sorted | FileContentsAction::Restated => self.report(cx),
            FileContentsAction::MapFilterCleared => self.reset_filter_controls(cx),
            FileContentsAction::Renamed(path, name) => self.commit_rename(cx, path, name),
            FileContentsAction::RenameCancelled => self.report(cx),
            FileContentsAction::NeedChildren(folder) => self.request_children(cx, folder),
            FileContentsAction::Context { at, entry } => self.open_menu(cx, at, entry),
        }
    }
}

/// What a finished operation does to the size map.
#[derive(Clone, Copy, PartialEq)]
enum MapEffect {
    /// The sources end up somewhere else, which may or may not be on the map.
    Move,
    /// The sources stay and are duplicated.
    Copy,
    /// Nothing worth correcting: a new empty folder is no bytes.
    Nothing,
}

impl MapEffect {
    fn of(kind: OpKind) -> MapEffect {
        match kind {
            OpKind::Move | OpKind::Rename => MapEffect::Move,
            OpKind::Copy => MapEffect::Copy,
            OpKind::NewFolder | OpKind::Drop | OpKind::Trash | OpKind::RestoreFromTrash
                | OpKind::DeletePermanent | OpKind::EmptyTrash | OpKind::DeleteImmediately
                | OpKind::Shred => MapEffect::Nothing,
        }
    }
}

/// One submitted job, remembered until it reports back.
struct MapJob {
    id: u64,
    effect: MapEffect,
    sources: Vec<PathBuf>,
}

/// The mode as `755`, next to the `rwx` letters the listing already shows.
fn octal_mode(path: &Path) -> String {
    vfs().unix_mode(path).map(|mode| format!("{mode:o}")).unwrap_or_else(|_| "—".to_string())
}

impl FilesView {
    /// The menu's own pointer handling. Returns true when the event was the
    /// menu's, so nothing behind it also acts on the same click.
    fn handle_menu_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        // The submenu is on top, so it is asked first.
        if self.submenu_open {
            for index in 0..self.submenu_apps.len() {
                let row = self.view.view(cx, CTX_SUB_IDS[index]).view(cx, ids!(ctx_body));
                if row.finger_hover_in(actions).is_some() && self.submenu_hover != Some(index) {
                    self.submenu_hover = Some(index);
                    self.fill_submenu(cx);
                    self.view.redraw(cx);
                }
                if row.finger_down(actions).is_some() {
                    self.fire_menu(cx, MenuAction::OpenWithApp(index));
                    return true;
                }
            }
        }
        let rows = self.menu_rows.clone();
        for (index, row) in rows.iter().enumerate() {
            let body = self.view.view(cx, CTX_IDS[index]).view(cx, ids!(ctx_body));
            if body.finger_hover_in(actions).is_some() && self.menu_hover != Some(index) {
                self.menu_hover = Some(index);
                self.fill_menu(cx);
                // Moving onto another row puts away a submenu that belonged to
                // the one before it.
                if row.action != MenuAction::OpenWith {
                    self.close_submenu(cx);
                } else {
                    self.open_submenu(cx, index);
                }
                self.view.redraw(cx);
            }
            if body.finger_down(actions).is_some() {
                if row.action == MenuAction::OpenWith {
                    self.open_submenu(cx, index);
                } else {
                    self.fire_menu(cx, row.action);
                }
                return true;
            }
        }
        // Anywhere else closes it, which is what clicking outside a menu means.
        if self
            .view
            .view(cx, ids!(context_menu))
            .finger_down(actions)
            .is_some()
        {
            self.close_menu(cx);
            return true;
        }
        false
    }

    /// Wakes a dormant warm instance: `WmEvent::Adopted`, or defensively the
    /// first real key/pointer input in case that message was lost. A no-op
    /// past the first call (`Dormancy::wake` only fires once), so input
    /// arriving after `Adopted` already woke it never rescans.
    fn wake(&mut self, cx: &mut Cx) {
        if self.dormancy.wake() {
            log!("files: warm instance woken, scanning now");
            self.start_browsing(cx);
        }
    }

    // ------------------------------------------------------------------ chat

    /// Open or close the ask panel. Opening it for the first time is what
    /// starts the model loading — until then this app has no idea a language
    /// model exists, which is the only way a file browser is allowed to have
    /// one. Cmd+K, or the speech-bubble button in the toolbar.
    #[cfg(feature = "chat")]
    fn toggle_chat(&mut self, cx: &mut Cx) {
        if vfs().is_demo() {
            self.status(cx, "Chat is not in this demo");
            return;
        }
        let open = !self.chat_open;
        self.chat_open = open;
        self.view.widget(cx, ids!(chat_panel)).set_visible(cx, open);
        if !open {
            let area = self.view.text_input(cx, ids!(chat_input)).area();
            if !area.is_empty() && cx.has_key_focus(area) {
                cx.set_key_focus(Area::Empty);
            }
            return;
        }
        if self.agent.is_none() {
            self.start_chat(cx);
        }
        self.refresh_chat(cx);
        self.focus_soon(cx, FocusTarget::Chat);
    }

    /// Load the model, once. A machine without the weights on it says so and
    /// carries on being a file browser.
    #[cfg(feature = "chat")]
    fn start_chat(&mut self, cx: &mut Cx) {
        let Some(model) = chat_agent::model_path() else {
            self.chat.push(
                ChatVoice::Info,
                format!(
                    "No local model on this machine. Put a Qwen GGUF at {} (or point {} at one) and reopen this panel.",
                    chat_agent::MODEL_FILE,
                    chat_agent::MODEL_ENV,
                ),
            );
            self.set_chat_status(cx, "no model — the rest of the app is unaffected");
            self.redraw_chat(cx);
            return;
        };
        self.agent = Some(ChatAgent::start(
            model.clone(),
            CHAT_SYSTEM_PROMPT.to_string(),
            chat_tools::tools(),
        ));
        self.tool_runner = Some(ToolRunner::new(&cx.thread_spawner()));
        self.chat.push(
            ChatVoice::Info,
            format!("Loading {}…", display_name(&model)),
        );
        self.set_chat_status(cx, "loading the model…");
        self.redraw_chat(cx);
    }

    #[cfg(feature = "chat")]
    fn set_chat_status(&mut self, cx: &mut Cx, text: &str) {
        if self.chat_status == text {
            return;
        }
        self.chat_status = text.to_string();
        self.view.label(cx, ids!(chat_status)).set_text(cx, text);
    }

    #[cfg(feature = "chat")]
    fn redraw_chat(&mut self, cx: &mut Cx) {
        let list = self.view.portal_list(cx, ids!(chat_list));
        list.set_tail_range(true);
        list.redraw(cx);
    }

    /// Where the user is, as the model reads it: the folder, the view, and
    /// what is picked. This rides in front of every question and never appears
    /// in the transcript — "what is this?" is the whole of what was asked.
    #[cfg(feature = "chat")]
    fn chat_where(&mut self, cx: &mut Cx) -> String {
        let mode = self.tabs[self.tab].mode;
        let dir = self.current_dir();
        let mut out = format!(
            "[where the user is]\nhome: {}\nfolder: {}\nview: {}\n",
            self.home.display(),
            dir.display(),
            mode.label(),
        );
        if mode.is_treemap() {
            let map = self.with_contents(cx, |contents, cx| {
                let map = contents.treemap(cx);
                (map.selection(), map.status())
            });
            let (picked, status) = map.unwrap_or_default();
            out.push_str(&format!("map: {status}\n"));
            match picked {
                Some(path) => out.push_str(&format!("selected: {}\n", describe_path(&path))),
                None => out.push_str("selected: nothing on the map is picked\n"),
            }
            return out;
        }
        let selected = self
            .with_contents(cx, |contents, _| contents.selected_entries())
            .unwrap_or_default();
        if selected.is_empty() {
            out.push_str("selected: nothing — the question is about the folder itself\n");
            return out;
        }
        out.push_str(&format!("selected: {} item(s)\n", selected.len()));
        for entry in selected.iter().take(12) {
            out.push_str(&format!(
                "  {} — {}, {}\n",
                entry.path.display(),
                entry.kind_text(),
                entry.size_text(),
            ));
        }
        if selected.len() > 12 {
            out.push_str(&format!("  …and {} more\n", selected.len() - 12));
        }
        out
    }

    /// Keep the chat context on the current folder or selection.
    fn refresh_chat(&mut self, cx: &mut Cx) {
        self.refresh_ai_context(cx);
        #[cfg(feature = "chat")]
        let picked = self.chat_subject(cx);
        #[cfg(feature = "chat")]
        if self.chat_open {
            let about = match &picked {
                Some(path) => format!("about: {}", describe_path(path)),
                None => format!("about: {} (this folder)", self.current_dir().display()),
            };
            if about != self.chat_about {
                self.chat_about = about.clone();
                self.view
                    .label(cx, ids!(chat_about_label))
                    .set_text(cx, &about);
            }
        }

    }

    /// Is the caret in the ask field? The panel stays open while its answer is
    /// read, so "open" cannot be what decides whether a key is text.
    #[cfg(feature = "chat")]
    fn chat_is_typing(&mut self, cx: &mut Cx) -> bool {
        if !self.chat_open {
            return false;
        }
        let area = self.view.text_input(cx, ids!(chat_input)).area();
        !area.is_empty() && cx.has_key_focus(area)
    }

    /// Whether the caret is in the filter sidebar's query field.
    fn filter_is_typing(&mut self, cx: &mut Cx) -> bool {
        let area = self.view.text_input(cx, ids!(filter_query)).area();
        !area.is_empty() && cx.has_key_focus(area)
    }

    /// What "this" means right now: the map's pick on the map, the listing's
    /// selection anywhere else.
    #[cfg(feature = "chat")]
    fn chat_subject(&mut self, cx: &mut Cx) -> Option<PathBuf> {
        if self.tabs[self.tab].mode.is_treemap() {
            return self
                .with_contents(cx, |contents, cx| contents.treemap(cx).selection())
                .flatten();
        }
        self.with_contents(cx, |contents, _| contents.selected_entry())
            .flatten()
            .map(|entry| entry.path)
    }

    #[cfg(feature = "chat")]
    fn send_chat(&mut self, cx: &mut Cx) {
        let field = self.view.text_input(cx, ids!(chat_input));
        let text = field.text().trim().to_string();
        drop(field);
        if text.is_empty() {
            return;
        }
        if self.agent.is_none() {
            self.start_chat(cx);
            if self.agent.is_none() {
                return;
            }
        }
        if !self.chat_ready {
            self.chat
                .push(ChatVoice::Info, "The model is still loading — one moment.");
            self.redraw_chat(cx);
            return;
        }
        if self.chat_busy {
            // A second question while the first is running is an override, not
            // a queue: stop the old one and ask the new one.
            self.stop_chat(cx);
        }
        self.view.text_input(cx, ids!(chat_input)).set_text(cx, "");
        self.chat.push(ChatVoice::User, text.clone());
        let prompt = format!("{}\n[question]\n{text}", self.chat_where(cx));
        if let Some(agent) = &self.agent {
            agent.send_user_turn(prompt);
        }
        self.chat_busy = true;
        self.chat_tool_rounds = 0;
        self.chat_awaiting_tools = 0;
        self.chat_tool_replies.clear();
        self.set_chat_status(cx, "thinking…");
        self.set_chat_running(cx, true);
        self.redraw_chat(cx);
    }

    #[cfg(feature = "chat")]
    fn stop_chat(&mut self, cx: &mut Cx) {
        if !self.chat_busy {
            return;
        }
        if let Some(agent) = &self.agent {
            agent.cancel();
        }
        self.chat.commit_pending();
        self.chat.push(ChatVoice::Info, "stopped");
        self.chat_busy = false;
        self.chat_awaiting_tools = 0;
        self.chat_tool_replies.clear();
        self.set_chat_status(cx, "ready");
        self.set_chat_running(cx, false);
        self.redraw_chat(cx);
    }

    /// Swap the Ask button for Stop while a turn is running.
    #[cfg(feature = "chat")]
    fn set_chat_running(&mut self, cx: &mut Cx, running: bool) {
        self.view
            .widget(cx, ids!(chat_send))
            .set_visible(cx, !running);
        self.view.widget(cx, ids!(chat_stop)).set_visible(cx, running);
    }

    /// Everything the model and the tool worker have said since the last frame.
    #[cfg(feature = "chat")]
    fn drain_chat(&mut self, cx: &mut Cx) {
        let events = match &self.agent {
            Some(agent) => agent.poll(),
            None => Vec::new(),
        };
        for event in events {
            self.on_chat_event(cx, event);
        }
        let replies = match &self.tool_runner {
            Some(runner) => runner.drain(),
            None => Vec::new(),
        };
        let mut refresh = false;
        for reply in replies {
            refresh |= reply.mutated;
            self.chat.push(
                ChatVoice::Tool,
                if reply.is_error {
                    format!("⚠ {}", reply.note)
                } else {
                    reply.note.clone()
                },
            );
            self.chat_tool_replies.push(ToolReply {
                text: reply.text,
                is_error: reply.is_error,
            });
            if self.chat_tool_replies.len() >= self.chat_awaiting_tools.max(1) {
                let results: Vec<(String, bool)> = self
                    .chat_tool_replies
                    .drain(..)
                    .map(|reply| (reply.text, reply.is_error))
                    .collect();
                self.chat_awaiting_tools = 0;
                if let Some(agent) = &self.agent {
                    agent.send_tool_results(results);
                }
                self.set_chat_status(cx, "reading…");
            }
            self.redraw_chat(cx);
        }
        if refresh {
            self.request_directory(cx);
        }
    }

    #[cfg(feature = "chat")]
    fn on_chat_event(&mut self, cx: &mut Cx, event: ChatEvent) {
        match event {
            ChatEvent::Loading { phase, fraction } => {
                let text = format!("loading — {phase} {:.0}%", fraction * 100.0);
                self.set_chat_status(cx, &text);
            }
            ChatEvent::Ready {
                prefill_tokens,
                secs,
            } => {
                self.chat_ready = true;
                self.chat.push(
                    ChatVoice::Info,
                    format!("Ready — {prefill_tokens} tokens of prompt in {secs:.1}s."),
                );
                self.set_chat_status(cx, "ready — ask about the folder or the selection");
                self.redraw_chat(cx);
            }
            ChatEvent::Failed(error) => {
                self.chat_ready = false;
                self.chat_busy = false;
                self.agent = None;
                self.chat.push(ChatVoice::Info, format!("⚠ {error}"));
                self.set_chat_status(cx, "the model could not be loaded");
                self.set_chat_running(cx, false);
                self.redraw_chat(cx);
            }
            ChatEvent::Delta(text) => {
                self.chat.pending.push_str(&text);
                self.redraw_chat(cx);
            }
            ChatEvent::ToolCall { name, args } => {
                self.chat.commit_pending();
                self.chat_awaiting_tools += 1;
                let job = ToolJob {
                    name,
                    args,
                    cwd: self.current_dir(),
                    home: self.home.clone(),
                };
                match (&self.tool_runner, self.chat_tool_rounds < MAX_TOOL_ROUNDS) {
                    (Some(runner), true) => runner.submit(job),
                    // Enough. The turn ends with the truth rather than with
                    // another lap of the same three folders.
                    _ => {
                        self.chat_awaiting_tools = self.chat_awaiting_tools.saturating_sub(1);
                        if let Some(agent) = &self.agent {
                            agent.send_tool_results(vec![(
                                "that is enough looking around — answer from what you already have"
                                    .to_string(),
                                true,
                            )]);
                        }
                    }
                }
                self.redraw_chat(cx);
            }
            ChatEvent::TurnDone {
                tool_calls,
                tokens,
                secs,
                context_used,
                context_max,
            } => {
                if tool_calls > 0 {
                    // The tools drive the next round; the turn is not over.
                    self.chat_tool_rounds += 1;
                    self.set_chat_status(cx, "looking…");
                    return;
                }
                self.chat.commit_pending();
                self.chat_busy = false;
                self.set_chat_running(cx, false);
                let rate = tokens as f64 / secs.max(0.001);
                self.set_chat_status(
                    cx,
                    &format!(
                        "{tokens} tokens in {secs:.1}s ({rate:.1} tok/s) · context {context_used}/{context_max}"
                    ),
                );
                self.redraw_chat(cx);
            }
            ChatEvent::Working(_) => {}
            ChatEvent::ContextFull => {
                self.chat.commit_pending();
                self.chat_busy = false;
                self.set_chat_running(cx, false);
                self.chat.push(
                    ChatVoice::Info,
                    "⚠ this conversation has filled the model's context — reopen the app to start a fresh one",
                );
                self.set_chat_status(cx, "context full");
                self.redraw_chat(cx);
            }
        }
    }

    // ------------------------------------------------------- the map filter

    fn set_filter_popup(&mut self, cx: &mut Cx, open: bool) {
        self.filter_popup_open = open;
        self.background(cx, move || model::pref_set("filter_side", if open { "1" } else { "0" }), |_, _, _| {});
        self.view.widget(cx, ids!(map_side)).set_visible(
            cx,
            open && self.tabs[self.tab].mode.is_treemap(),
        );
        if open {
            self.refresh_filter_popup(cx);
            // The field has no area until the sidebar's first frame; focus
            // lands on the frame that gives it one.
            self.focus_soon(cx, FocusTarget::Filter);
        } else {
            let area = self.view.text_input(cx, ids!(filter_query)).area();
            if !area.is_empty() && cx.has_key_focus(area) {
                cx.set_key_focus(Area::Empty);
            }
        }
        self.view.redraw(cx);
    }

    /// The legend half of the popup: swatches in the map's own hues, live
    /// byte totals per kind, heaviest first, zero kinds dimmed but present —
    /// it doubles as the map's colour key.
    fn refresh_filter_popup(&mut self, cx: &mut Cx) {
        let totals = self
            .with_contents(cx, |contents, cx| contents.treemap(cx).kind_totals(cx))
            .unwrap_or([0; 16]);
        let mut classes: Vec<(usize, u64)> = (0..7)
            .map(|class| {
                let bytes = class_kind_values(class)
                    .iter()
                    .map(|&kind| totals[kind as usize])
                    .sum();
                (class, bytes)
            })
            .collect();
        classes.sort_by(|a, b| b.1.cmp(&a.1));
        let palette = &Palette::for_cx(cx);
        for (row, &(class, bytes)) in classes.iter().enumerate() {
            self.legend_rows[row] = class;
            let mut widget = self.view.widget(cx, FILTER_KIND_IDS[row]);
            let selected = self.filter_kinds[class];
            let swatch = palette.kind_color(class);
            let row_bg = if selected {
                let mut tint = Palette::vec4(&palette.accent);
                tint.w = 0.22;
                tint
            } else {
                Vec4f::default()
            };
            let ink = if bytes == 0 && !selected {
                Palette::vec4(&palette.fg_dim)
            } else {
                Palette::vec4(&palette.fg)
            };
            script_apply_eval!(cx, widget, {
                draw_bg +: { color: #(row_bg) }
            });
            let mut swatch_view = widget.widget(cx, ids!(lg_swatch));
            script_apply_eval!(cx, swatch_view, {
                draw_bg +: { color: #(swatch) }
            });
            let mut name = widget.label(cx, ids!(lg_name));
            name.set_text(cx, CLASS_NAMES[class]);
            script_apply_eval!(cx, name, {
                draw_text +: { color: #(ink) }
            });
            widget
                .label(cx, ids!(lg_bytes))
                .set_text(cx, &treemap::format_bytes(bytes));
        }
        self.style_filter_age(cx);
    }

    fn style_filter_age(&mut self, cx: &mut Cx) {
        let palette = &Palette::for_cx(cx);
        for (index, id) in FILTER_AGE_IDS.iter().enumerate() {
            let mut widget = self.view.widget(cx, id);
            let on = index == self.filter_age;
            let bg = if on {
                let mut tint = Palette::vec4(&palette.accent);
                tint.w = 0.22;
                tint
            } else {
                Vec4f::default()
            };
            let ink = if on {
                Palette::vec4(&palette.fg_bright)
            } else {
                Palette::vec4(&palette.fg_dim)
            };
            script_apply_eval!(cx, widget, {
                draw_bg +: { color: #(bg) }
            });
            let mut label = widget.label(cx, ids!(chip_label));
            script_apply_eval!(cx, label, {
                draw_text +: { color: #(ink) }
            });
        }
    }

    /// Everything the popup says, folded into one query and applied live.
    fn rebuild_filter(&mut self, cx: &mut Cx) {
        let text = self.view.text_input(cx, ids!(filter_query)).text();
        let now_min = now_minutes();
        let mut query = treemap::Query::parse(&text, now_min);
        let slid = self.view.slider(cx, ids!(filter_size)).value().unwrap_or(0.0);
        match slider_bytes(slid) {
            Some(bytes) => {
                query.min_size = Some(query.min_size.map_or(bytes, |q| q.max(bytes)));
                self.view.label(cx, ids!(filter_size_label)).set_text(
                    cx,
                    &format!("bigger than {}", treemap::format_bytes(bytes)),
                );
            }
            None => {
                self.view
                    .label(cx, ids!(filter_size_label))
                    .set_text(cx, "any size");
            }
        }
        if self.filter_age > 0 {
            let cutoff = now_min.saturating_sub(AGE_MINUTES[self.filter_age]);
            query.newer_than = Some(query.newer_than.map_or(cutoff, |q| q.max(cutoff)));
        }
        if self.filter_kinds.iter().any(|&on| on) {
            let mask = (0..7)
                .filter(|&class| self.filter_kinds[class])
                .fold(0u16, |mask, class| mask | class_kinds_mask(class));
            query.kinds = Some(mask);
        }
        self.view.widget(cx,ids!(storage_button)).widget(cx,ids!(btn_sel)).set_visible(cx,!query.is_empty());
        self.with_contents(cx, |contents, cx| {
            contents.treemap(cx).set_filter(cx, Some(query));
        });
    }

    /// Show every control cleared — the map itself is already unfiltered.
    fn reset_filter_controls(&mut self, cx: &mut Cx) {
        self.filter_age = 0;
        self.filter_kinds = [false; 7];
        self.view.text_input(cx, ids!(filter_query)).set_text(cx, "");
        self.view.text_input(cx, ids!(search_input)).set_text(cx, "");
        self.with_contents(cx, |contents,cx|contents.set_filter(cx,String::new()));
        self.view.widget(cx,ids!(storage_button)).widget(cx,ids!(btn_sel)).set_visible(cx,false);
        self.view.slider(cx, ids!(filter_size)).set_value(cx, 0.0);
        self.view
            .label(cx, ids!(filter_size_label))
            .set_text(cx, "any size");
        if self.filter_popup_open {
            self.refresh_filter_popup(cx);
        }
    }

    fn handle_filter_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if !self.filter_popup_open {
            return;
        }
        let mut dirty = false;
        if let Some(text)=self.view.text_input(cx, ids!(filter_query)).changed(actions) {
            self.view.text_input(cx,ids!(search_input)).set_text(cx,&text);
            self.with_contents(cx, |contents,cx|contents.set_filter(cx,text));
            dirty = true;
        }
        if self.view.slider(cx, ids!(filter_size)).slided(actions).is_some() {
            dirty = true;
        }
        for (index, id) in FILTER_AGE_IDS.iter().enumerate() {
            if self.view.view(cx, id).finger_down(actions).is_some() {
                self.filter_age = index;
                self.style_filter_age(cx);
                dirty = true;
            }
        }
        for row in 0..FILTER_KIND_IDS.len() {
            if self
                .view
                .view(cx, FILTER_KIND_IDS[row])
                .finger_down(actions)
                .is_some()
            {
                let class = self.legend_rows[row];
                self.filter_kinds[class] = !self.filter_kinds[class];
                self.refresh_filter_popup(cx);
                dirty = true;
            }
        }
        if self.view.view(cx, ids!(filter_clear)).finger_down(actions).is_some() {
            self.reset_filter_controls(cx);
            self.with_contents(cx, |contents, cx| {
                contents.treemap(cx).set_filter(cx, None);
            });
            return;
        }
        if dirty {
            self.rebuild_filter(cx);
        }
    }
}

/// The filter popup's row slots.
const FILTER_AGE_IDS: [&[LiveId]; 6] = [
    ids!(filter_age0),
    ids!(filter_age1),
    ids!(filter_age2),
    ids!(filter_age3),
    ids!(filter_age4),
    ids!(filter_age5),
];
const FILTER_KIND_IDS: [&[LiveId]; 7] = [
    ids!(filter_kind0),
    ids!(filter_kind1),
    ids!(filter_kind2),
    ids!(filter_kind3),
    ids!(filter_kind4),
    ids!(filter_kind5),
    ids!(filter_kind6),
];
/// "modified within", in minutes; index 0 is "any age".
const AGE_MINUTES: [u32; 6] = [0, 1_440, 4_320, 10_080, 43_200, 525_600];
const CLASS_NAMES: [&str; 7] =
    ["Video", "Images", "Audio", "Code", "Docs", "Archives", "Other"];

/// The `FileKind`s behind one legend class — the exact inverse of
/// `makepad_diskmap::kind_class`, asserted so in a test below.
fn class_kind_values(class: usize) -> &'static [crate::model::FileKind] {
    use crate::model::FileKind::*;
    match class {
        0 => &[Video],
        1 => &[Image],
        2 => &[Audio],
        3 => &[Code],
        4 => &[Text, Pdf],
        5 => &[Archive],
        _ => &[Generic, Folder],
    }
}

fn class_kinds_mask(class: usize) -> u16 {
    class_kind_values(class)
        .iter()
        .fold(0u16, |mask, &kind| mask | 1 << (kind as u16))
}

/// The size slider's sweep: off at the left edge, then a logarithmic run
/// from 1 KB to 10 GB — the range disk questions actually live in.
fn slider_bytes(value: f64) -> Option<u64> {
    if value <= 0.02 {
        return None;
    }
    let t = ((value - 0.02) / 0.98).clamp(0.0, 1.0);
    Some((1_000.0 * 10f64.powf(7.0 * t)) as u64)
}

/// Now, in whole minutes since the epoch — the clock the age filter runs on.
fn now_minutes() -> u32 {
    (vfs::now_secs() / 60).min(u32::MAX as u64) as u32
}

/// How many times the model may go round the look-then-think loop for one
/// question before it has to answer with what it has.
#[cfg(feature = "chat")]
const MAX_TOOL_ROUNDS: usize = 6;

/// One path, as a sentence: what it is and how big. Reads off the disk, so it
/// is the truth at the moment it is asked rather than whatever a listing
/// remembered.
#[cfg(feature = "chat")]
fn describe_path(path: &Path) -> String {
    match model::entry_at(path) {
        Some(entry) => format!(
            "{} — {}, {}",
            path.display(),
            entry.kind_text(),
            entry.size_text()
        ),
        None => path.display().to_string(),
    }
}

/// What the model is told it is, once, in front of everything else.
#[cfg(feature = "chat")]
const CHAT_SYSTEM_PROMPT: &str = "\
You are the assistant inside files, a file browser. You answer questions \
about the files the person is looking at right now.

Every question arrives behind a [where the user is] block: the folder they \
have open and what they have selected. \"this\", \"it\", \"here\" and \"that\" \
mean whatever is selected — and the folder itself when nothing is.

list_dir, read_file, stat, treemap_summary, search and volumes look. mkdir \
makes a folder and rename renames one item, both only in the home folder; \
use them only when asked. You have no tool that deletes or moves to the \
Trash, so if you are asked for that, say so and tell them what to click. \
/secrets is private and cannot be read.

Look before you answer. Never guess what a folder holds or how big it is: \
call a tool and say what it said. One or two calls is usually enough, and \
treemap_summary is the one that answers \"what is taking up the space\".

Answer in a couple of short sentences, or a short list. Sizes in human units. \
No markdown headings and no preamble — say the thing.";

impl FilesView {
    /// Start on the first event or draw, whichever comes first: a window
    /// seats this view before its `Startup` event, a module host after
    /// `create` mints it — either way before anything else reaches it.
    pub fn ensure_started(&mut self, cx: &mut Cx) {
        if self.started {
            return;
        }
        self.started = true;
        // Checked once: a warm-pool instance stays dormant until
        // `WmEvent::Adopted` or a real input wakes it (see `Dormancy`).
        self.dormancy = Dormancy::start(makepad_wm_api::warm_start());
        // The feature build and the native switch install the same closed
        // filesystem before preferences or paths can consult a backend.
        if vfs::demo_requested() {
            vfs::install(Arc::new(demo::DemoVfs::new()));
        }
        self.ops = if vfs().is_instant() {
            None
        } else {
            Some(Ops::new(Box::new(SignalToUI::set_ui_signal), &cx.thread_spawner()))
        };
        self.home = vfs().home();
        // The desktop's assistant hears about this instance now — unless it
        // is a warm-pool standby, which waits for `Adopted` so a dormant
        // process never shows up as a running Files.
        if !makepad_wm_api::warm_start() {
            self.open_ai_port(cx);
        }
        self.style_glass(cx);
        self.view.slider(cx, ids!(icon_zoom)).set_value(cx, DEFAULT_ZOOM as f64 / (ZOOM_LEVELS.len() - 1) as f64);
        let palette = &Palette::for_cx(cx);
        let colors = contents::Colors {
            dim: palette.metadata(),
            selection: palette.choice(),
        };
        self.with_contents(cx, |contents, cx| {
            contents.set_colors(cx, colors);
            contents.set_zoom(cx, DEFAULT_ZOOM);
        });
        self.tabs = vec![Tab::new(Location::Folder(self.home.clone()), ViewMode::Icons)];
        self.tab = 0;
        // Warm and still dormant: no disk scan and no thumbnails until
        // `wake` runs it — see `Dormancy`.
        if self.dormancy.is_dormant() {
            log!("files: warm-start dormant, deferring the initial scan");
        } else {
            self.start_browsing(cx);
        }
    }

    fn start_browsing(&mut self, cx: &mut Cx) {
        let arg = if cfg!(feature = "standalone") {
            std::env::args().skip(1).find(|a| !a.starts_with('-')).map(PathBuf::from)
        } else { None };
        let request = self.request_id;
        self.background(cx, move || {
            let _ = model::scan_all();
            let _ = model::local_utc_offset_secs();
            let projection = match model::pref_get("projection").as_deref() {
                Some("flat") => MapProjection::Flat,
                Some("ortho") => MapProjection::Ortho,
                Some("persp") => MapProjection::Persp,
                _ => MapProjection::default(),
            };
            let filter = model::pref_get("filter_side").as_deref() == Some("1");
            let mut apps = Vec::new();
            let bookmarks = if vfs::is_demo() {
                Bookmarks::in_memory(Vec::new())
            } else {
                for app in ["image", "video", "pdf", "sheets", "browser", "terminal"] {
                    if preview::sibling_bin(app).is_some() { apps.push(app.to_owned()); }
                }
                Bookmarks::load(&model::makepad_home())
            };
            let start = arg.filter(|path| vfs().is_dir(path));
            (projection, filter, bookmarks, start, apps)
        }, move |view, cx, (projection, filter, marks, start, apps)| {
            view.projection = projection;
            view.filter_popup_open = filter;
            view.bookmarks = marks;
            view.available_apps = apps;
            if view.request_id == request {
                if let Some(path) = start { view.tab_mut().location = Location::Folder(path); }
                view.enter_tab(cx);
            } else {
                view.refresh_bookmarks(cx);
            }
        });
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        for (action, sheet) in [
            (self.view.quick_look_sheet(cx, ids!(quick_look)).action(actions), true),
            (self.view.quick_look_pane(cx, ids!(inspector)).action(actions), false),
        ] {
            match action {
                QuickLookAction::Open(path) => {
                    if sheet { self.close_preview(cx); }
                    self.background(cx, move || vfs().stat(&path), |view, cx, result| match result {
                        Ok(entry) => view.open_entry(cx, entry),
                        Err(error) => view.status(cx, &error),
                    });
                    return;
                }
                QuickLookAction::Closed if sheet => return self.close_preview(cx),
                QuickLookAction::Closed => return self.set_props(cx, false),
                QuickLookAction::None => {}
            }
        }
        if self.view.button(cx, ids!(put_back)).clicked(actions) {
            return self.trash_action(cx, OpKind::RestoreFromTrash);
        }
        if self.view.button(cx, ids!(empty_trash)).clicked(actions) {
            return self.trash_action(cx, OpKind::EmptyTrash);
        }
        if self.view.button(cx, ids!(unlock)).clicked(actions) {
            self.status(cx, "Unlocking Vault…");
            return self.background(cx, || vfs().unlock_vault(), |view, cx, result| {
                if let Err(message) = result { view.status(cx, &message); }
                view.refresh_topology(cx);
            });
        }
        if self.view.button(cx, ids!(clear_quarantine)).clicked(actions) {
            if let Some(path) = self.inspected.clone() {
                self.background(cx, move || vfs().clear_quarantine(&path), |view, cx, result| match result {
                    Ok(()) => view.refresh_props(cx),
                    Err(message) => view.status(cx, &message),
                });
            }
        }
        if let Some(value) = self.view.slider(cx, ids!(icon_zoom)).slided(actions) {
            let level = (value * (ZOOM_LEVELS.len() - 1) as f64).round() as usize;
            self.with_contents(cx, |c, cx| c.set_zoom(cx, level));
        }
        for id in [ids!(back_button),ids!(forward_button),ids!(icons_button),ids!(list_button),ids!(columns_button),ids!(gallery_button),ids!(proj_flat),ids!(proj_ortho),ids!(proj_persp),ids!(search_button),ids!(storage_button),ids!(menu_button)] {
            let mut button=self.view.view(cx,id);
            let hover=button.finger_hover_in(actions).is_some();
            if hover || button.finger_hover_out(actions).is_some() {
                let color=if hover {Palette::vec4(&Palette::for_cx(cx).hover_soft)}else{Vec4f::default()};
                script_apply_eval!(cx,button,{draw_bg +: {color: #(color)}});
            }
        }
        for (path,mode) in PHONE_SEGMENTS {
            if self.view.view(cx,path).finger_up(actions).is_some_and(|fe|fe.is_over && !fe.cancelled) {self.set_mode(cx,mode);}
        }
        if self.view.button(cx,ids!(phone_places)).clicked(actions) {
            self.phone_places_open=!self.phone_places_open;
            self.view.view(cx,ids!(sidebar)).set_visible(cx,self.phone_places_open);
            self.view.view(cx,ids!(content_bg)).set_visible(cx,!self.phone_places_open);
            let mut side=self.view.view(cx,ids!(sidebar));
            let width=self.layout_width;
            script_apply_eval!(cx,side,{width: #(width)});
        }
        if self.menu_open && self.handle_menu_actions(cx, actions) {
            return;
        }
        if self.view.view(cx, ids!(back_button)).finger_down(actions).is_some() {
            self.go_back(cx);
        }
        if self
            .view
            .view(cx, ids!(forward_button))
            .finger_down(actions)
            .is_some()
        {
            self.go_forward(cx);
        }
        if self.view.view(cx, ids!(search_button)).finger_down(actions).is_some() {
            self.set_search(cx, !self.search_visible);
        }
        if self.view.view(cx, ids!(props_close)).finger_down(actions).is_some() {
            self.set_props(cx, false);
        }

        // ---- the ask panel
        #[cfg(feature = "chat")]
        {
            if self.chat_open {
                if self.view.view(cx, ids!(chat_close)).finger_down(actions).is_some() {
                    self.toggle_chat(cx);
                    return;
                }
                if self.view.view(cx, ids!(chat_stop)).finger_down(actions).is_some() {
                    self.stop_chat(cx);
                    return;
                }
                let field = self.view.text_input(cx, ids!(chat_input));
                let returned = field.returned(actions).is_some();
                drop(field);
                if returned || self.view.view(cx, ids!(chat_send)).finger_down(actions).is_some() {
                    self.send_chat(cx);
                    return;
                }
            }
        }
        self.handle_filter_actions(cx, actions);
        for (id, mode) in MODE_BUTTONS {
            if self.view.view(cx, id).finger_down(actions).is_some() {
                self.set_mode(cx, mode);
            }
        }
        if !self.tabs.is_empty() {
            for (id, projection) in PROJ_BUTTONS {
                if self.view.view(cx, id).finger_down(actions).is_some() {
                    self.set_projection_choice(cx, projection);
                    self.set_mode(cx, ViewMode::Treemap);
                }
            }
        }
        for (id, storage) in [(ids!(menu_button), false), (ids!(storage_button), true)] {
            if self.view.view(cx, id).finger_down(actions).is_some() {
                let at = self.view.view(cx, id).area().rect(cx);
                self.open_toolbar_menu(cx, dvec2(at.pos.x + at.size.x - CTX_PANEL_W, at.pos.y + at.size.y), storage);
            }
        }
        if self.column_menu_open {
            for (id, column) in COLUMN_ROWS {
                if self.view.view(cx, id).finger_down(actions).is_some() {
                    self.with_contents(cx, |contents, cx| contents.toggle_column(cx, column));
                    self.refresh_column_menu(cx);
                    self.report(cx);
                    return;
                }
            }
            if self.view.view(cx, ids!(column_menu)).finger_down(actions).is_some() {
                self.set_column_menu(cx, false);
            }
        }
        if self.view.view(cx, ids!(demo_look)).finger_down(actions).is_some() {
            self.close_preview(cx);
        }

        // ---- tabs
        for (index, id) in TAB_IDS.iter().enumerate() {
            if index >= self.tabs.len() {
                continue;
            }
            let item = self.view.view(cx, *id);
            let on_button = item.view(cx, ids!(tab_close)).finger_down(actions).is_some();
            let row_press = item.finger_down(actions);
            if !on_button && row_press.is_none() {
                continue;
            }
            let on_close = on_button
                || row_press
                    .map(|press| self.pressed_on(cx, *id, ids!(tab_close), press.abs))
                    .unwrap_or(false);
            self.tab = index;
            if on_close {
                self.close_tab(cx);
            } else {
                self.enter_tab(cx);
            }
            return;
        }

        // ---- progress row
        if self
            .view
            .view(cx, ids!(progress_cancel))
            .finger_down(actions)
            .is_some()
        {
            if let (Some(engine), Some(id)) = (self.ops.as_ref(), self.active_op) {
                engine.cancel(id);
                self.status(cx, "Stopping…");
            }
        }

        // ---- batch dialog
        if self.batch_open {
            if self.view.view(cx, ids!(batch_cancel)).finger_down(actions).is_some() {
                return self.close_batch(cx);
            }
            if self.view.view(cx, ids!(batch_apply)).finger_down(actions).is_some() {
                return self.apply_batch(cx);
            }
            let mut changed = false;
            for id in [ids!(batch_find), ids!(batch_replace), ids!(batch_pattern)] {
                let field = self.view.view(cx, id).text_input(cx, ids!(field_input));
                if field.changed(actions).is_some() {
                    changed = true;
                }
                if field.returned(actions).is_some() {
                    return self.apply_batch(cx);
                }
            }
            if changed {
                self.refresh_batch_preview(cx);
            }
        }

        self.sidebar_actions(cx, actions);

        let crumb = self.view.widget(cx, ids!(bottom_path)).borrow::<Breadcrumbs>()
            .and_then(|b| b.clicked_path(cx, actions));
        if let Some(path) = crumb {
            self.navigate(cx, path, true);
        } else if !self.search_visible
            && self.view.view(cx, ids!(crumb_box)).finger_down(actions).is_some()
        {
            self.set_path_edit(cx, true);
        }
        let path_field = self.view.text_input(cx, ids!(path_edit));
        if let Some((text, _)) = path_field.returned(actions) {
            self.commit_path_edit(cx, &text);
        }
        if path_field.escaped(actions) && self.path_edit_open {
            self.set_path_edit(cx, false);
        }

        if let Some(filter) = self.view.text_input(cx, ids!(search_input)).changed(actions) {
            self.view.text_input(cx,ids!(filter_query)).set_text(cx,&filter);
            self.with_contents(cx, |contents, cx| contents.set_filter(cx, filter));
            if self.tabs[self.tab].mode.is_treemap() {self.rebuild_filter(cx);}
        }

        let body = self
            .with_contents(cx, |contents, cx| contents.handle_actions(cx, actions))
            .unwrap_or_default();
        for action in body {
            self.handle_contents_action(cx, action);
        }
    }
}

impl Widget for FilesView {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        self.ensure_started(cx);
        if self.view.print_sheet(cx, ids!(print_sheet)).intercept(cx, event) {
            return;
        }
        if self.confirmation.is_some() {
            if let Event::Actions(actions) = event {
                let yes = self.view.button(cx, ids!(confirm_delete)).clicked(actions);
                if yes || self.view.button(cx, ids!(cancel_delete)).clicked(actions) {
                    self.finish_confirmation(cx, yes);
                }
                return;
            }
            if matches!(event, Event::KeyDown(key) if key.key_code == KeyCode::Escape) {
                return self.finish_confirmation(cx, false);
            }
            if !matches!(event, Event::Signal | Event::Custom(_) | Event::WindowGeomChange(_)) {
                self.view.widget(cx, ids!(confirm_layer)).handle_event(cx, event, &mut Scope::empty());
                return;
            }
        }
        if matches!(event, Event::WindowGotFocus(_)) { self.refresh_topology(cx); }
        if self.preview.showing().is_none() {
            self.drag_event(cx, event);
        } else if !matches!(event, Event::Signal | Event::Custom(_) | Event::Actions(_) | Event::KeyDown(_)
            | Event::WindowGeomChange(_) | Event::NextFrame(_) | Event::AudioDevices(_)) {
            let id = if vfs::is_demo() { ids!(demo_look) } else { ids!(quick_look) };
            self.view.widget(cx, id).handle_event(cx, event, &mut Scope::empty());
            return;
        }
        if matches!(event,Event::LiveEdit) {self.restore_presentation(cx);}
        if self.with_contents(cx, |contents,cx|contents.poll_map_entry(cx)).unwrap_or(false) {
            self.refresh_props(cx);
            self.report(cx);
        }
        if let Event::WindowGeomChange(e)=event {self.responsive_layout(cx,e.new_geom.inner_size.x);}
        if matches!(event,Event::BackPressed{..}) {
            let can_back=self.menu_open || self.search_visible || self.phone_places_open || self.tabs.get(self.tab).is_some_and(|t|!t.back.is_empty());
            if can_back && event.back_pressed() {
                if self.menu_open {self.close_menu(cx);}
                else if self.search_visible {self.set_search(cx,false);}
                else if self.phone_places_open {self.phone_places_open=false;self.view.view(cx,ids!(sidebar)).set_visible(cx,false);self.view.view(cx,ids!(content_bg)).set_visible(cx,true);}
                else {self.go_back(cx);}
                return;
            }
        }
        if let Event::Actions(actions) = event {
            self.handle_actions(cx, actions);
        }
        // Defensive fallback: a lost `Adopted` message must not leave a
        // visibly-adopted, actually-being-used instance dark and unscanned.
        if self.dormancy.is_dormant() && is_wake_input(event) {
            self.wake(cx);
        }
        // A press anywhere outside the context menu's cards closes it. The
        // raw event, on purpose: the widgets underneath swallow presses
        // differently in every view, and the full-window overlay the menu
        // sits in has no background of its own, so it never hits — waiting
        // for a bubbled press is how the menu got stuck open.
        if let Event::MouseDown(press) = event {
            if self.menu_open {
                let card = self.view.widget(cx, ids!(ctx_panel)).area().rect(cx);
                let sub = self.view.widget(cx, ids!(ctx_sub_panel)).area().rect(cx);
                let inside = card.contains(press.abs)
                    || (self.submenu_open && sub.contains(press.abs));
                if !inside {
                    self.close_menu(cx);
                }
            }
        }
        if let Event::Signal = event {
            while let Some(apply) = self.background.next() { apply(self, cx); }
            while let Some(apply) = self.files.next() { apply(self, cx); }
            while let Some(apply) = self.inspector_jobs.next() { apply(self, cx); }
            self.drain_ops(cx);
            let map_moved = self
                .with_contents(cx, |contents, cx| {
                    contents.drain_thumbs(cx);
                    contents.treemap(cx).drain(cx)
                })
                .unwrap_or(false);
            if self.tabs.get(self.tab).is_some_and(|t| t.mode.is_treemap()) {
                self.report(cx);
                // The legend's byte totals follow the scan in — this is also
                // what fills a sidebar that came back open from the prefs,
                // which otherwise sat as bare swatches until the first toggle.
                if map_moved && self.filter_popup_open {
                    self.refresh_filter_popup(cx);
                }
            }
            #[cfg(feature = "chat")]
            self.drain_chat(cx);
            self.drain_ai_replies(cx);
        }
        if let Event::Custom(json) = event {
            if let Some(wm) = makepad_wm_api::WmEvent::parse(json) {
                self.handle_wm_event(cx, &wm);
            }
        }
        // The bus's frames ride the same channel under their own envelope.
        let port_events = match self.ai_port.as_mut() {
            Some(port) => port.handle_event(cx, event),
            None => Vec::new(),
        };
        if !port_events.is_empty() {
            self.on_ai_port_events(cx, port_events);
        }
        if self.focus_next.is_event(event).is_some() {
            self.apply_focus(cx);
        }
        if let Event::KeyDown(key) = event {
            let preview = self.preview.showing().is_some();
            self.handle_key(cx, key);
            if preview || self.preview.showing().is_some() { return; }
        }
        // The transcript draws from the chat state, so it rides down the tree
        // as the scope — every other widget in this window ignores it.
        #[cfg(feature = "chat")]
        self.view.handle_event(cx, event, &mut Scope::with_data(&mut self.chat));
        #[cfg(not(feature = "chat"))]
        self.view.handle_event(cx, event, &mut Scope::empty());
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.ensure_started(cx);
        let width = cx.turtle().rect().size.x;
        if width >= 1.0 {
            self.responsive_layout(cx, width);
        }
        self.view.draw_walk(cx, scope, walk)
    }
}

#[cfg(test)]
mod dormancy_tests {
    use super::*;

    #[test]
    fn print_takes_the_file_as_what_it_is() {
        use makepad_print_ui::SourceKind;
        for (name, kind) in [("a.pdf", SourceKind::Pdf), ("a.png", SourceKind::Image), ("a.md", SourceKind::Text)] {
            let request = print_request(Path::new(name)).unwrap();
            assert_eq!((request.title.as_str(), request.source.kind()), (name, kind));
        }
        assert!(print_request(Path::new("a.mp4")).is_none());
    }

    #[test]
    fn non_warm_starts_active() {
        let dormancy = Dormancy::start(false);
        assert_eq!(dormancy, Dormancy::Active);
        assert!(!dormancy.is_dormant());
    }

    #[test]
    fn warm_starts_dormant_and_adopted_wakes_exactly_once() {
        let mut dormancy = Dormancy::start(true);
        assert!(dormancy.is_dormant());
        // Adopted wakes it...
        assert!(dormancy.wake());
        assert!(!dormancy.is_dormant());
        assert_eq!(dormancy, Dormancy::Woken);
        // ...and a second Adopted (or a stray input) never fires again.
        assert!(!dormancy.wake());
        assert_eq!(dormancy, Dormancy::Woken);
    }

    #[test]
    fn waking_an_already_active_instance_is_a_no_op() {
        let mut dormancy = Dormancy::start(false);
        assert!(!dormancy.wake());
        assert_eq!(dormancy, Dormancy::Active);
    }

    #[test]
    fn key_and_pointer_events_are_wake_input() {
        assert!(is_wake_input(&Event::KeyDown(KeyEvent::default())));
        assert!(is_wake_input(&Event::MouseDown(MouseDownEvent {
            abs: dvec2(0.0, 0.0),
            button: MouseButton::PRIMARY,
            window_id: WindowId(0, 0),
            modifiers: KeyModifiers::default(),
            handled: std::cell::Cell::new(Area::default()),
            time: 0.0,
        })));
        // Touch ("finger") input wakes it too — same match arm as the mouse
        // and keyboard cases above; `TouchUpdateEvent` is not part of the
        // widgets crate's public re-export surface so it is not
        // constructible from an app crate's test.
        // A timer tick or a signal drain is not a human touching the app.
        assert!(!is_wake_input(&Event::Signal));
    }

    // The legend's classes and the map's kind_class must be exact inverses,
    // or a chip would tint tiles it cannot filter.
    #[test]
    fn every_kind_belongs_to_the_class_that_claims_it() {
        use crate::model::FileKind;
        for kind in [
            FileKind::Folder,
            FileKind::Image,
            FileKind::Text,
            FileKind::Code,
            FileKind::Audio,
            FileKind::Video,
            FileKind::Archive,
            FileKind::Pdf,
            FileKind::Generic,
        ] {
            let class = makepad_diskmap::kind_class(kind) as usize;
            assert!(
                class_kind_values(class).contains(&kind),
                "{kind:?} paints as class {class} but the legend chip for it filters {:?}",
                class_kind_values(class),
            );
            assert!(class_kinds_mask(class) & (1 << (kind as u16)) != 0);
        }
    }
}
