//! The living book: a page of formulas with their pictures, a rail of names beside it, and a bench for what should stay
//! in sight.

use crate::ai::{self, Tutor};
use crate::controls::{defined_value, Bar, Dial, FormulaAction, FormulaView, Pill, SliderAction, StepDots, StepDotsAction, ValueSlider};
use crate::course::Course;
use crate::edit::{Editor, Verb};
use crate::engine::{word, Answer, Engine, News, Proof, Shown, Symbol};
use crate::figure_view::{FigureAction, FigureView};
use crate::kernels::Stats;
use crate::palette;
use crate::progress::Progress;
use crate::showcases::SHOWCASES;
use crate::steps::{self, Step};
use makepad_maths_core::doc::{Block, BlockId, BlockKind};
use makepad_maths_core::expr::Evidence;
use makepad_maths_core::syntax::typeset;
use makepad_widgets::*;
use std::collections::HashMap;
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let IconBtn = ButtonFlat{
        width: 28 height: 28 margin: 0 padding: 0 spacing: 0 text: ""
        align: Align{x: 0.5 y: 0.5}
        label_walk: Walk{width: 0 height: 0}
        icon_walk: Walk{width: 14 height: 14}
        draw_icon +: {color: mod.maths.faint color_hover: mod.maths.ink color_down: mod.maths.ink}
        draw_bg +: {color: #0000 color_hover: mod.maths.raised color_down: mod.maths.line color_focus: #0000 border_size: 0.0 border_radius: 6.0}
    }
    let TextBtn = ButtonFlat{
        width: Fit height: 28 margin: 0 padding: Inset{left: 10 right: 10} spacing: 6
        align: Align{x: 0.5 y: 0.5}
        icon_walk: Walk{width: 13 height: 13}
        draw_icon +: {color: mod.maths.ink_dim color_hover: mod.maths.ink color_down: mod.maths.ink}
        draw_text +: {color: mod.maths.ink color_hover: mod.maths.ink color_down: mod.maths.ink color_focus: mod.maths.ink text_style: theme.font_regular{font_size: 10}}
        draw_bg +: {color: mod.maths.raised color_hover: mod.maths.line color_down: mod.maths.line color_focus: mod.maths.raised border_size: 0.0 border_radius: 6.0}
    }
    let AccentBtn = TextBtn{
        height: 34 padding: Inset{left: 16 right: 16}
        draw_text +: {color: mod.maths.on_accent color_hover: mod.maths.on_accent color_down: mod.maths.on_accent color_focus: mod.maths.on_accent text_style: theme.font_bold{font_size: 10.5}}
        draw_bg +: {color: mod.maths.cyan color_hover: mod.maths.teal color_down: mod.maths.teal color_focus: mod.maths.cyan border_radius: 8.0}
    }
    let Tabs = SegmentedControlFlat{
        segment_height: 24 segment_padding: 11
        draw_bg +: {color: mod.maths.bg border_color: mod.maths.line radius: 12.0}
        draw_pill +: {color: mod.maths.raised radius: 10.0}
        draw_text +: {color: mod.maths.ink_dim text_style: theme.font_regular{font_size: 9.5}}
        draw_text_selected +: {color: mod.maths.ink text_style: theme.font_bold{font_size: 9.5}}
    }
    // Headings with formulas in them.
    let Rich = Markdown{
        width: Fill height: Fit padding: 0
        use_math_widget: true
        flow: Flow.Right{wrap: true row_align: RowAlign.Baseline}
        font_color: mod.maths.ink
        draw_text +: {color: mod.maths.ink}
    }
    let MenuBtn = TextBtn{
        width: Fill align: Align{x: 0.0 y: 0.5}
        draw_bg +: {color: #0000 color_focus: #0000}
    }
    let Hit = ButtonFlat{
        width: Fill height: Fill margin: 0 padding: 0 text: ""
        draw_bg +: {color: #0000 color_hover: mod.maths.raised color_down: mod.maths.line color_focus: #0000 border_size: 0.0 border_radius: 6.0}
    }
    let Text = Label{
        padding: 0
        draw_text +: {color: mod.maths.ink text_style: theme.font_regular{font_size: 10}}
    }
    let Dim = Text{draw_text +: {color: mod.maths.ink_dim text_style: theme.font_regular{font_size: 9}}}

    // The width of a page that reads well, in the middle of what there is.
    let Row = View{
        width: Fill height: Fit flow: Right
        padding: Inset{left: 28 right: 28 top: 5 bottom: 5}
        align: Align{x: 0.5}
    }
    let Card = RoundedView{
        width: Fill{max: 860} height: Fit flow: Down spacing: 10
        padding: Inset{left: 18 right: 12 top: 10 bottom: 12}
        draw_bg +: {color: mod.maths.card border_radius: 10.0 border_size: 1.0 border_color: mod.maths.line}
    }

    mod.widgets.BookViewBase = #(BookView::register_widget(vm))
    mod.widgets.BookView = set_type_default() do mod.widgets.BookViewBase{
        width: Fill height: Fill flow: Overlay
        show_bg: true
        draw_bg +: {color: mod.maths.bg}
        cyan: mod.maths.cyan
        amber: mod.maths.amber
        teal: mod.maths.teal
        coral: mod.maths.coral
        ink_dim: mod.maths.ink_dim

        page := View{
            width: Fill height: Fill flow: Down

            toolbar := SolidView{
                width: Fill height: 48 flow: Right spacing: 8
                padding: Inset{left: 12 right: 12}
                align: Align{y: 0.5}
                draw_bg +: {color: mod.maths.card}
                rail_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/rail.svg")}}
                brand := Text{text: "Makepad Maths" draw_text +: {text_style: theme.font_bold{font_size: 12}}}
                View{width: 1 height: 18 margin: Inset{left: 6 right: 6} show_bg: true draw_bg +: {color: mod.maths.line}}
                book_title := Text{width: Fill max_lines: 1 text_overflow: Ellipsis draw_text +: {color: mod.maths.ink_dim text_style: theme.font_regular{font_size: 11}}}
                engine := Pill{}
                mode := Tabs{options: ["Steps" "Scroll"]}
                tutor_btn := TextBtn{
                    text: "Tutor" draw_icon +: {svg: crate_resource("self:resources/icons/tutor.svg") color: mod.maths.on_accent color_hover: mod.maths.on_accent color_down: mod.maths.on_accent}
                    draw_text +: {color: mod.maths.on_accent color_hover: mod.maths.on_accent color_down: mod.maths.on_accent color_focus: mod.maths.on_accent text_style: theme.font_bold{font_size: 10}}
                    draw_bg +: {color: mod.maths.cyan color_hover: mod.maths.teal color_down: mod.maths.teal color_focus: mod.maths.cyan}
                }
                run_btn := TextBtn{text: "Run" draw_icon +: {svg: crate_resource("self:resources/icons/run.svg")}}
                reset_btn := TextBtn{text: "Reset" draw_icon +: {svg: crate_resource("self:resources/icons/reset.svg")}}
                theme_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/theme.svg")}}
                bench_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/bench.svg")}}
            }
            View{width: Fill height: 1 show_bg: true draw_bg +: {color: mod.maths.line}}

            body := View{
                width: Fill height: Fill flow: Right

                rail := SolidView{
                    width: 252 height: Fill flow: Down
                    draw_bg +: {color: mod.maths.card}
                    tab_row := View{
                        width: Fill height: 46 align: Align{x: 0.5 y: 0.5}
                        tabs := Tabs{options: ["Course" "Showcases"] selected: 1 equal_width: true}
                    }
                    rail_list := PortalList{
                        width: Fill height: Fill flow: Down drag_scrolling: false
                        padding: Inset{top: 0 bottom: 12}
                        Summary := View{
                            width: Fill height: Fit flow: Down spacing: 9 padding: Inset{left: 16 right: 16 top: 8 bottom: 8}
                            name := Text{width: Fill draw_text +: {wrap: Words text_style: theme.font_bold{font_size: 11}}}
                            meter := Meter{}
                            about := Dim{}
                        }
                        Folder := View{
                            width: Fill height: 38 padding: Inset{left: 16 right: 16} align: Align{y: 0.5}
                            folder_btn := TextBtn{width: Fill text: "Open Course Folder…" draw_icon +: {svg: crate_resource("self:resources/icons/folder.svg")}}
                        }
                        Trouble := View{
                            width: Fill height: Fit padding: Inset{left: 16 right: 16 top: 4 bottom: 4}
                            text := Text{width: Fill draw_text +: {wrap: Words color: mod.maths.coral text_style: theme.font_regular{font_size: 9}}}
                        }
                        Chapter := View{
                            width: Fill height: 32 flow: Overlay padding: Inset{left: 8 right: 8}
                            hit := Hit{}
                            text := View{
                                width: Fill height: Fill flow: Right align: Align{y: 0.5} spacing: 8 padding: Inset{left: 8 right: 6}
                                mark := Bar{height: 18}
                                tick := Tick{}
                                name := Text{width: Fill max_lines: 1 text_overflow: Ellipsis}
                                count := Dim{draw_text +: {text_style: theme.font_regular{font_size: 8}}}
                            }
                        }
                        Section := View{
                            width: Fill height: 32 flow: Right align: Align{y: 1.0} padding: Inset{left: 16 bottom: 5}
                            label := Dim{draw_text +: {text_style: theme.font_bold{font_size: 9}}}
                        }
                        Show := View{
                            width: Fill height: 42 flow: Overlay padding: Inset{left: 8 right: 8}
                            hit := Hit{}
                            text := View{
                                width: Fill height: Fill flow: Right align: Align{y: 0.5} spacing: 8 padding: Inset{left: 8 right: 6}
                                mark := Bar{height: 24}
                                lines := View{
                                    width: Fill height: Fit flow: Down spacing: 2
                                    name := Text{width: Fill max_lines: 1 text_overflow: Ellipsis}
                                    about := Dim{width: Fill max_lines: 1 text_overflow: Ellipsis draw_text +: {text_style: theme.font_regular{font_size: 8}}}
                                }
                            }
                        }
                        Insert := View{
                            width: Fill height: 30 flow: Overlay padding: Inset{left: 8 right: 8}
                            hit := Hit{}
                            text := View{
                                width: Fill height: Fill flow: Right align: Align{y: 0.5} spacing: 8 padding: Inset{left: 8 right: 8}
                                name := Text{width: 76}
                                about := Dim{width: Fill max_lines: 1 text_overflow: Ellipsis}
                            }
                        }
                        Name := View{
                            width: Fill height: 46 flow: Overlay padding: Inset{left: 8 right: 8}
                            hit := Hit{}
                            text := View{
                                width: Fill height: Fill flow: Down align: Align{y: 0.5} spacing: 3 padding: Inset{left: 8 right: 8}
                                top := View{
                                    width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 8
                                    name := Text{draw_text +: {color: mod.maths.cyan text_style: theme.font_code{font_size: 9.5}}}
                                    value := Text{width: Fill max_lines: 1 text_overflow: Ellipsis draw_text +: {text_style: theme.font_code{font_size: 9}}}
                                }
                                about := Dim{width: Fill max_lines: 1 text_overflow: Ellipsis draw_text +: {text_style: theme.font_regular{font_size: 8}}}
                            }
                        }
                    }
                }
                rail_line := View{width: 1 height: Fill show_bg: true draw_bg +: {color: mod.maths.line}}

                center := View{
                width: Fill height: Fill flow: Down
                book := PortalList{
                    width: Fill height: Fill flow: Down drag_scrolling: false
                    Title := Row{
                        padding: Inset{left: 28 right: 28 top: 26 bottom: 8}
                        column := View{
                            width: Fill{max: 860} height: Fit flow: Right align: Align{y: 0.5}
                            text := Text{width: Fill draw_text +: {wrap: Words text_style: theme.font_bold{font_size: 24}}}
                            rich := View{width: Fill height: Fit visible: false words := Rich{
                                font_size: 24.0
                                text_style_normal: theme.font_bold{font_size: 24}
                                inline_math := MathView{inline: true baseline_offset: 0.0 font_size: 23.0 color: mod.maths.ink}
                            }}
                            edit_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/edit.svg")}}
                        }
                    }
                    Heading := Row{
                        padding: Inset{left: 28 right: 28 top: 20 bottom: 4}
                        column := View{
                            width: Fill{max: 860} height: Fit flow: Right align: Align{y: 0.5}
                            text := Text{width: Fill draw_text +: {wrap: Words text_style: theme.font_bold{font_size: 16}}}
                            rich := View{width: Fill height: Fit visible: false words := Rich{
                                font_size: 16.0
                                text_style_normal: theme.font_bold{font_size: 16}
                                inline_math := MathView{inline: true baseline_offset: 0.0 font_size: 15.0 color: mod.maths.ink}
                            }}
                            edit_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/edit.svg")}}
                        }
                    }
                    Prose := Row{
                        column := View{
                            width: Fill{max: 860} height: Fit flow: Right align: Align{y: 0.0} spacing: 8
                            text := Markdown{
                                width: Fill height: Fit padding: 0
                                use_math_widget: true
                                flow: Flow.Right{wrap: true row_align: RowAlign.Baseline}
                                font_size: 12.0
                                font_color: mod.maths.ink
                                draw_text +: {color: mod.maths.ink}
                                text_style_normal: theme.font_regular{font_size: 12 line_spacing: 1.5}
                                inline_math := MathView{inline: true baseline_offset: 0.0 font_size: 11.0 color: mod.maths.ink}
                                display_math := MathView{width: Fill font_size: 12.0 color: mod.maths.ink}
                            }
                            edit_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/edit.svg")}}
                        }
                    }
                    Formula := Row{
                        card := Card{
                            head := View{
                                width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                                formula := FormulaView{}
                                proof := View{width: Fit height: Fit margin: Inset{left: 6 right: 6} pill := Pill{}}
                                pin_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/pin.svg")}}
                                edit_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/edit.svg")}}
                            }
                            figure_box := View{width: Fill height: Fit new_batch: true figure := FigureView{}}
                            answer := View{
                                width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 10
                                equals := Text{text: "=" draw_text +: {color: mod.maths.cyan text_style: theme.font_regular{font_size: 14}}}
                                formula := FormulaView{font_size: 14.0}
                            }
                            text := Text{width: Fill draw_text +: {wrap: Words color: mod.maths.ink_dim}}
                            notes := Dim{width: Fill draw_text +: {wrap: Words text_style: theme.font_regular{font_size: 10}}}
                            trouble := Text{width: Fill draw_text +: {wrap: Words color: mod.maths.coral}}
                        }
                    }
                    Slide := Row{
                        padding: Inset{left: 28 right: 28 top: 3 bottom: 3}
                        card := Card{
                            padding: Inset{left: 14 right: 10 top: 5 bottom: 5}
                            head := View{
                                width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 10
                                formula := FormulaView{width: 150 font_size: 15.0}
                                slider := ValueSlider{}
                                edit_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/edit.svg")}}
                            }
                            trouble := Text{width: Fill draw_text +: {wrap: Words color: mod.maths.coral}}
                        }
                    }
                    Step := Row{
                        padding: Inset{left: 28 right: 28 top: 1 bottom: 1}
                        card := RoundedView{
                            width: Fill{max: 860} height: Fit flow: Right align: Align{y: 0.5} spacing: 12
                            padding: Inset{left: 10 right: 12 top: 9 bottom: 9}
                            draw_bg +: {color: mod.maths.card border_radius: 8.0 border_size: 1.0 border_color: mod.maths.line}
                            bar := Bar{height: 26}
                            sign := Text{width: 14 draw_text +: {color: mod.maths.ink_dim text_style: theme.font_regular{font_size: 14}}}
                            lines := View{
                                width: Fill height: Fit flow: Down spacing: 5
                                formula := FormulaView{}
                                notes := Dim{width: Fill draw_text +: {wrap: Words text_style: theme.font_regular{font_size: 10}}}
                            }
                            reason := Dim{draw_text +: {text_style: theme.font_italic{font_size: 10}}}
                            pill_box := View{width: 74 height: Fit align: Align{x: 1.0} shown := View{width: Fit height: Fit pill := Pill{}}}
                            edit_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/edit.svg")}}
                        }
                    }
                    Source := Row{
                        card := Card{
                            input := TextInput{
                                width: Fill height: Fit
                                is_multiline: true
                                submit_on_enter: true
                                padding: Inset{left: 10 right: 10 top: 8 bottom: 8}
                                draw_text +: {color: mod.maths.ink text_style: theme.font_code{font_size: 11 line_spacing: 1.45}}
                                draw_bg +: {color: mod.maths.bg color_focus: mod.maths.bg color_hover: mod.maths.bg border_size: 1.0 border_radius: 6.0 border_color: mod.maths.line border_color_focus: mod.maths.cyan}
                            }
                            Dim{text: "Return applies the change, Shift+Return starts a line, Escape leaves it as it was"}
                        }
                    }
                    Knob := Row{
                        padding: Inset{left: 28 right: 28 top: 1 bottom: 1}
                        card := RoundedView{
                            width: Fill{max: 860} height: Fit padding: Inset{left: 18 right: 18 top: 4 bottom: 4}
                            draw_bg +: {color: mod.maths.card border_radius: 8.0 border_size: 1.0 border_color: mod.maths.line}
                            slider := ValueSlider{}
                        }
                    }
                    End := View{width: Fill height: 120}
                }
                nav := View{
                    width: Fill height: Fit flow: Down
                    View{width: Fill height: 1 show_bg: true draw_bg +: {color: mod.maths.line}}
                    bar := SolidView{
                        width: Fill height: 62 flow: Right spacing: 12 align: Align{y: 0.5} padding: Inset{left: 18 right: 18}
                        draw_bg +: {color: mod.maths.card}
                        prev_btn := TextBtn{text: "← Previous" height: 34 padding: Inset{left: 14 right: 14} draw_bg +: {border_radius: 8.0}}
                        middle := View{
                            width: Fill height: Fit flow: Down spacing: 6 align: Align{x: 0.5 y: 0.5}
                            dots := StepDots{}
                            label := Dim{width: Fill max_lines: 1 text_overflow: Ellipsis align: Align{x: 0.5} draw_text +: {text_style: theme.font_regular{font_size: 9.5}}}
                        }
                        next_btn := AccentBtn{text: "✓ Got it · Next →"}
                    }
                }
                }

                bench := View{
                    width: 440 height: Fill flow: Right visible: false
                    grip := View{width: 5 height: Fill show_bg: true draw_bg +: {color: mod.maths.line}}
                    side := SolidView{
                        width: Fill height: Fill flow: Down
                        draw_bg +: {color: mod.maths.card}
                        head := View{
                            width: Fill height: 40 flow: Right align: Align{y: 0.5} padding: Inset{left: 14 right: 8}
                            side_tabs := Tabs{options: ["Live Bench" "AI Tutor"]}
                            side_title := Text{visible: false text: "Live Bench" draw_text +: {text_style: theme.font_bold{font_size: 11}}}
                            View{width: Fill height: 1}
                            close_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/close.svg")}}
                        }
                        let Gauge = View{
                            width: Fill height: Fit flow: Down spacing: 3
                            value := Text{draw_text +: {text_style: theme.font_bold{font_size: 13}}}
                            label := Dim{}
                        }
                        live := View{
                        width: Fill height: Fill flow: Down
                        gauges := RoundedView{
                            width: Fill height: Fit flow: Down spacing: 12 margin: Inset{left: 12 right: 12 bottom: 8} padding: 12
                            draw_bg +: {color: mod.maths.raised border_radius: 8.0}
                            one := View{
                                width: Fill height: Fit flow: Right spacing: 8
                                engine := Gauge{width: 150 label.text: "engine"}
                                compiled := Gauge{label.text: "kernels compiled"}
                                again := Gauge{label.text: "recompiles"}
                            }
                            two := View{
                                width: Fill height: Fit flow: Right spacing: 8
                                compile := Gauge{width: 150 label.text: "last compile"}
                                link := Gauge{label.text: "last link"}
                                speed := Gauge{label.text: "per sample"}
                            }
                        }
                        pins := PortalList{
                            width: Fill height: Fill flow: Down drag_scrolling: false
                            Slider := View{
                                width: Fill height: 34 padding: Inset{left: 14 right: 6} align: Align{y: 0.5}
                                slider := ValueSlider{}
                            }
                            Pinned := View{
                                width: Fill height: Fit padding: Inset{left: 12 right: 12 top: 6 bottom: 6}
                                card := RoundedView{
                                    width: Fill height: Fit flow: Down padding: Inset{left: 10 right: 6 top: 6 bottom: 10} spacing: 6
                                    draw_bg +: {color: mod.maths.card border_radius: 8.0 border_size: 1.0 border_color: mod.maths.line}
                                    head := View{
                                        width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                                        formula := FormulaView{font_size: 10.0}
                                        unpin_btn := IconBtn{draw_icon +: {svg: crate_resource("self:resources/icons/close.svg")}}
                                    }
                                    figure_box := View{width: Fill height: Fit new_batch: true figure := FigureView{alone: true}}
                                    answer := FormulaView{}
                                }
                            }
                            Hint := View{
                                width: Fill height: Fit padding: Inset{left: 16 right: 16 top: 14}
                                text := Dim{width: Fill draw_text +: {wrap: Words text_style: theme.font_regular{font_size: 10}} text: "Pin a picture from the book and it stays here while you read on. Every slider of the page is at hand above it."}
                            }
                        }
                        }
                        tutor := TutorView{visible: false}
                    }
                }
            }
        }

        menu_layer := View{
            width: Fill height: Fill visible: false
            menu := RoundedView{
                width: 168 height: Fit flow: Down padding: 5 new_batch: true
                draw_bg +: {color: mod.maths.raised border_radius: 8.0 border_size: 1.0 border_color: mod.maths.line}
                simplify := MenuBtn{text: "Simplify"}
                expand := MenuBtn{text: "Expand"}
                factor := MenuBtn{text: "Factor"}
                differentiate := MenuBtn{text: "Differentiate"}
                plot := MenuBtn{text: "Plot"}
                View{width: Fill height: 9 align: Align{y: 0.5} View{width: Fill height: 1 show_bg: true draw_bg +: {color: mod.maths.line}}}
                latex := MenuBtn{text: "Copy LaTeX"}
            }
        }
    }
}

/// What the rail puts into the book.
const INSERTS: [(&str, &str, &str); 6] = [
    ("Formula", "an answer below it", "  Sin[x]^2 + Cos[x]^2"),
    ("Plot", "a curve", "  Plot[Sin[x] Exp[-x/6], {x, 0, 20}, GridLines -> True, AspectRatio -> 0.45]"),
    ("3D Surface", "to turn by hand", "  Plot3D[Sin[x] Cos[y], {x, -4, 4}, {y, -4, 4}, BoxRatios -> {1, 1, 0.4}]"),
    ("Claim", "proved or refuted", "> (a + b)^2 == a^2 + 2 a b + b^2"),
    ("Units", "converted", "  60 km/h -> m/s"),
    ("Note", "words and formulas", "Words, with a formula like $x^2$ in them."),
];

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Title(BlockId),
    Heading(BlockId),
    Prose(BlockId),
    Formula(BlockId),
    Step(BlockId, usize),
    /// A control of a `Manipulate`.
    Knob(BlockId, usize),
    Source(BlockId),
    End,
}

impl Row {
    fn block(&self) -> Option<BlockId> {
        match self {
            Row::Title(b) | Row::Heading(b) | Row::Prose(b) | Row::Formula(b) | Row::Step(b, _) | Row::Knob(b, _) | Row::Source(b) => Some(*b),
            Row::End => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum RailRow {
    /// The course and how much of it is done.
    Summary,
    Folder,
    Trouble,
    Section(String),
    Chapter(usize, usize),
    Show(usize),
    Insert(usize),
    Name(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum BenchRow {
    Slider(BlockId),
    Pinned(BlockId),
    Hint,
}

/// What is open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Show(usize),
    /// A chapter of the course: its stage and its place there.
    Chapter(usize, usize),
}


/// A slider that runs by itself.
pub struct Playing {
    block: BlockId,
    /// Where in its run it was at `since`.
    from: f64,
    since: Option<f64>,
    /// Comes round again rather than back: an angle.
    round: bool,
}

/// Seconds a slider takes from end to end.
const PLAY_TIME: f64 = 6.0;

#[derive(Script, ScriptHook, Widget)]
pub struct BookView {
    #[source]
    source: ScriptObjectRef,
    #[deref]
    pub view: View,
    #[live]
    cyan: Vec4f,
    #[live]
    amber: Vec4f,
    #[live]
    teal: Vec4f,
    #[live]
    coral: Vec4f,
    #[live]
    ink_dim: Vec4f,
    #[rust]
    pub engine: Option<Engine>,
    #[rust(Editor::new(""))]
    pub editor: Editor,
    #[rust(Page::Show(0))]
    pub open: Page,
    #[rust(Course::built_in())]
    pub course: Course,
    /// Why the last folder did not open.
    #[rust]
    course_trouble: Option<String>,
    #[rust]
    course_job: Option<FrameJob<Result<Course, String>>>,
    #[rust]
    pub progress: Progress,
    /// Chapters and showcases the reader has changed, by the names of their marks.
    #[rust]
    drafts: HashMap<String, String>,
    /// One step at a time rather than the whole page.
    #[rust(true)]
    pub paged: bool,
    #[rust]
    pub steps: Vec<Step>,
    #[rust]
    pub step: usize,
    /// The rail shows the course rather than the showcases.
    #[rust]
    on_course: bool,
    /// The bench shows the tutor.
    #[rust]
    on_tutor: bool,
    #[rust]
    tutor: Tutor,
    /// Counts the opened books, to tell their blocks apart.
    #[rust]
    book: u64,
    #[rust]
    pub shown: HashMap<BlockId, Arc<Shown>>,
    #[rust]
    prose: HashMap<BlockId, (Arc<Block>, String)>,
    #[rust]
    pub symbols: Vec<Symbol>,
    #[rust]
    stats: Stats,
    /// Nanoseconds for each sample of the last evaluation.
    #[rust]
    speed: Option<f64>,
    /// How many kernels there were when the page last changed other than by dragging.
    #[rust]
    settled: u64,
    #[rust]
    pub structural: bool,
    #[rust]
    rows: Vec<Row>,
    #[rust]
    rail_rows: Vec<RailRow>,
    #[rust]
    bench_rows: Vec<BenchRow>,
    #[rust]
    pins: Vec<BlockId>,
    /// Pins the first picture of the book once it is there.
    #[rust]
    pin_first: bool,
    #[rust]
    editing: Option<BlockId>,
    /// The text being typed: its field goes when it scrolls out of the list.
    #[rust]
    draft: String,
    #[rust]
    focus_source: bool,
    /// The block last touched, where new ones go.
    #[rust]
    pub here: Option<BlockId>,
    #[rust]
    menu_for: Option<(BlockId, usize)>,
    #[rust]
    pub playing: Option<Playing>,
    #[rust]
    next_frame: NextFrame,
    #[rust(440.0)]
    bench_width: f64,
}

fn milliseconds(ms: f64) -> String {
    match ms {
        ms if ms <= 0.0 => "0 ms".into(),
        ms if ms < 10.0 => format!("{ms:.2} ms"),
        ms => format!("{ms:.0} ms"),
    }
}

fn per_sample(ns: f64) -> String {
    if ns < 1000.0 { format!("{ns:.1} ns") } else { format!("{:.1} µs", ns / 1000.0) }
}

/// Prose as Markdown, its formulas in TeX.
fn markdown(block: &Block) -> String {
    let BlockKind::Prose { text, formulas } = &block.kind else { return String::new() };
    let (mut out, mut at) = (String::new(), text.start);
    for f in formulas {
        out += &block.text[at..f.span.start];
        match &f.syntax {
            // A formula that ends in a space is none to Markdown.
            Ok(syntax) => out += typeset::latex(&typeset::syntax(syntax)).trim(),
            Err(_) => out += &block.text[f.span.clone()],
        }
        at = f.span.end;
    }
    out + &block.text[at..text.end]
}

impl BookView {
    fn ensure_started(&mut self, cx: &mut Cx) {
        if self.engine.is_some() {
            return;
        }
        self.engine = Some(Engine::new(cx));
        self.progress = Progress::open(cx);
        self.set_bench(cx, true);
        for tabs in [ids!(tutor_btn), ids!(side_tabs)] {
            self.view.widget(cx, tabs).set_visible(cx, ai::HERE);
        }
        self.view.widget(cx, ids!(side_title)).set_visible(cx, !ai::HERE);
        self.open(cx, Page::Show(0));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut args = std::env::args_os().skip_while(|a| a != "--course").skip(1);
            if let Some(folder) = args.next().or_else(|| std::env::var_os("MAKEPAD_MATHS_COURSE")).filter(|f| !f.is_empty()) {
                self.open_folder(cx, folder.into());
            }
        }
    }

    /// Reads a folder of chapters, and opens the first one that is not done.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_folder(&mut self, cx: &mut Cx, folder: std::path::PathBuf) {
        match cx.task_pool().submit_frame_job(Class::Visible, move || Course::read(&folder)) {
            Ok(job) => self.course_job = Some(job),
            Err(e) => self.course_trouble = Some(format!("the folder was not read: {e:?}")),
        }
        self.next_frame = cx.new_next_frame();
        self.lay_rows(cx);
    }

    fn take_course(&mut self, cx: &mut Cx) {
        let Some(job) = &mut self.course_job else { return };
        let Some(read) = job.try_take() else {
            self.next_frame = cx.new_next_frame();
            return;
        };
        self.course_job = None;
        match read.unwrap_or_else(|e| Err(format!("the folder was not read: {e:?}"))) {
            Ok(course) => {
                self.keep_draft();
                self.course = course;
                self.course_trouble = None;
                self.show_course(cx, true);
                let next = self.course.places().find(|p| !self.is_complete(*p)).unwrap_or((0, 0));
                self.open_kept(cx, Page::Chapter(next.0, next.1));
            }
            Err(why) => {
                self.course_trouble = Some(why);
                self.lay_rows(cx);
            }
        }
    }

    /// Puts the course into the rail, or the showcases.
    pub(crate) fn show_course(&mut self, cx: &mut Cx, course: bool) {
        self.on_course = course;
        self.view.portal_list(cx, ids!(rail_list)).set_first_id_and_scroll(0, 0.0);
        self.lay_rows(cx);
    }

    fn source_of(&self, page: Page) -> Option<&str> {
        match page {
            Page::Show(k) => SHOWCASES.get(k).map(|s| s.source),
            Page::Chapter(i, k) => self.course.chapter((i, k)).map(|c| &*c.source),
        }
    }

    pub(crate) fn title_of(&self, page: Page) -> String {
        match page {
            Page::Show(k) => SHOWCASES.get(k).map_or_else(String::new, |s| s.title.into()),
            Page::Chapter(i, k) => self.course.chapter((i, k)).map_or_else(String::new, |c| c.title.clone()),
        }
    }

    /// What the marks and the changes of a page are kept under.
    fn mark_of(&self, page: Page) -> String {
        match page {
            Page::Show(k) => format!("showcase/{}", SHOWCASES[k].title),
            Page::Chapter(i, k) => self.course.chapter((i, k)).map_or_else(String::new, |c| self.course.mark(c)),
        }
    }

    pub(crate) fn is_complete(&self, at: (usize, usize)) -> bool {
        self.progress.is_complete(&self.mark_of(Page::Chapter(at.0, at.1)))
    }

    pub(crate) fn keep_draft(&mut self) {
        let mark = self.mark_of(self.open);
        if self.source_of(self.open).is_some_and(|s| s != self.editor.document.source()) {
            self.drafts.insert(mark, self.editor.document.source().into());
        } else {
            self.drafts.remove(&mark);
        }
    }

    /// Leaves the open page, whose changes are kept, for another.
    pub fn open(&mut self, cx: &mut Cx, page: Page) {
        if !self.editor.document.source().is_empty() {
            self.keep_draft();
        }
        self.open_kept(cx, page);
    }

    pub(crate) fn open_kept(&mut self, cx: &mut Cx, page: Page) {
        let Some(source) = self.source_of(page).map(str::to_string) else { return };
        self.open = page;
        let mark = self.mark_of(page);
        let source = self.drafts.get(&mark).cloned().unwrap_or(source);
        self.step = 0;
        self.open_source(cx, &source);
        // A chapter goes on where the reader left it.
        if let Page::Chapter(..) = page {
            let next = (0..self.steps.len()).find(|k| !self.progress.has(&mark, *k)).unwrap_or(0);
            self.step = next;
        }
        self.view.label(cx, ids!(book_title)).set_text(cx, &self.title_of(page));
        self.lay_rows(cx);
        self.to_top(cx);
    }

    fn to_top(&mut self, cx: &mut Cx) {
        self.view.portal_list(cx, ids!(book)).set_first_id_and_scroll(0, 0.0);
    }

    fn open_source(&mut self, cx: &mut Cx, source: &str) {
        self.editor = Editor::new(source);
        self.shown.clear();
        self.prose.clear();
        self.symbols.clear();
        self.pin_first = true;
        self.pins.clear();
        (self.editing, self.here, self.playing) = (None, None, None);
        self.tutor.still();
        self.close_menu(cx);
        self.structural = true;
        if let Some(engine) = &mut self.engine {
            self.book = engine.open(cx, self.editor.document.clone());
        }
        self.lay_rows(cx);
    }

    /// Turns to a step.
    pub fn go(&mut self, cx: &mut Cx, step: usize) {
        if step >= self.steps.len() {
            return;
        }
        if self.editing.is_some() {
            let text = std::mem::take(&mut self.draft);
            self.end_edit(cx, Some(text));
        }
        self.close_menu(cx);
        self.here = None;
        self.step = step;
        self.lay_rows(cx);
        if self.paged {
            self.to_top(cx);
        } else {
            let first = self.steps[step].blocks.start;
            let id = self.editor.document.blocks().nth(first).map(|b| b.1.id);
            if let Some(id) = id {
                self.reveal(cx, id);
            }
        }
    }

    /// The step is understood: on to the next, and behind the last one to the next chapter.
    fn got_it(&mut self, cx: &mut Cx) {
        let mark = self.mark_of(self.open);
        self.progress.got(cx, &mark, self.step);
        if self.step + 1 < self.steps.len() {
            return self.go(cx, self.step + 1);
        }
        self.progress.complete(cx, &mark);
        match self.after() {
            Some(next) => self.open(cx, next),
            None => self.lay_rows(cx),
        }
    }

    fn after(&self) -> Option<Page> {
        match self.open {
            Page::Show(k) => (k + 1 < SHOWCASES.len()).then_some(Page::Show(k + 1)),
            Page::Chapter(i, k) => self.course.after((i, k)).map(|p| Page::Chapter(p.0, p.1)),
        }
    }

    pub(crate) fn set_paged(&mut self, cx: &mut Cx, paged: bool) {
        if self.paged != paged {
            self.paged = paged;
            self.go(cx, self.step);
        }
    }

    /// The bar below the page: where the reader is, and the ways on.
    fn show_nav(&mut self, cx: &mut Cx) {
        let nav = self.view.view(cx, ids!(center.nav));
        let chapter = matches!(self.open, Page::Chapter(..));
        nav.set_visible(cx, self.paged && (chapter || self.steps.len() > 1));
        let (n, k) = (self.steps.len(), self.step);
        let mark = self.mark_of(self.open);
        if let Some(mut dots) = nav.widget(cx, ids!(dots)).borrow_mut::<StepDots>() {
            dots.set(cx, (0..n).map(|k| self.progress.has(&mark, k)).collect(), k);
        }
        let title = self.steps.get(k).map_or("", |s| s.title.as_str());
        nav.label(cx, ids!(middle.label)).set_text(cx, &format!("Step {} of {n} · {title}", k + 1));
        nav.button(cx, ids!(prev_btn)).set_enabled(cx, k > 0);
        let next = match (k + 1 < n, chapter, self.after()) {
            (true, ..) => "✓ Got it · Next →",
            (false, true, Some(_)) => "✓ Complete Chapter → Next Chapter",
            (false, true, None) => "✓ Complete the Course",
            (false, false, Some(_)) => "✓ Done · Next Showcase →",
            (false, false, None) => "✓ Done",
        };
        nav.button(cx, ids!(next_btn)).set_text(cx, next);
    }

    /// The document is another: evaluate it, and show its text at once.
    pub(crate) fn changed(&mut self, cx: &mut Cx) {
        if let Some(engine) = &mut self.engine {
            engine.update(cx, self.editor.document.clone());
        }
        self.lay_rows(cx);
    }

    fn lay_rows(&mut self, cx: &mut Cx) {
        self.steps = steps::partition(&self.editor.document);
        self.step = self.step.min(self.steps.len() - 1);
        self.show_nav(cx);
        let document = &self.editor.document;
        self.rows.clear();
        let page = if self.paged { self.steps[self.step].blocks.clone() } else { 0..document.blocks().len() };
        for (_, b) in document.blocks().skip(page.start).take(page.len()) {
            if self.editing == Some(b.id) {
                self.rows.push(Row::Source(b.id));
                continue;
            }
            match &b.kind {
                BlockKind::Heading { level: 1, .. } => self.rows.push(Row::Title(b.id)),
                BlockKind::Heading { .. } => self.rows.push(Row::Heading(b.id)),
                BlockKind::Prose { .. } => self.rows.push(Row::Prose(b.id)),
                BlockKind::Definition(_) | BlockKind::Manipulate(_) | BlockKind::Equation(_) => {
                    self.rows.push(Row::Formula(b.id));
                    let knobs = self.shown.get(&b.id).map_or(0, |s| s.knobs.len());
                    self.rows.extend((0..knobs).map(|k| Row::Knob(b.id, k)));
                }
                BlockKind::Claim(steps) => self.rows.extend((0..steps.len()).map(|i| Row::Step(b.id, i))),
            }
        }
        self.rows.push(Row::End);
        self.shown.retain(|id, _| document.block(*id).is_some());
        self.pins.retain(|id| document.block(*id).is_some());

        self.rail_rows.clear();
        if self.on_course {
            self.rail_rows.push(RailRow::Summary);
            self.rail_rows.extend((!cfg!(target_arch = "wasm32")).then_some(RailRow::Folder));
            self.rail_rows.extend(self.course_trouble.is_some().then_some(RailRow::Trouble));
            for (i, stage) in self.course.stages.iter().enumerate() {
                self.rail_rows.push(RailRow::Section(stage.title.clone()));
                self.rail_rows.extend((0..stage.chapters.len()).map(|k| RailRow::Chapter(i, k)));
            }
        } else {
            self.rail_rows.extend((0..SHOWCASES.len()).map(RailRow::Show));
        }
        self.rail_rows.push(RailRow::Section("INSERT".into()));
        self.rail_rows.extend((0..INSERTS.len()).map(RailRow::Insert));
        if !self.symbols.is_empty() {
            self.rail_rows.push(RailRow::Section("SYMBOLS".into()));
            self.rail_rows.extend((0..self.symbols.len()).map(RailRow::Name));
        }

        self.bench_rows.clear();
        self.bench_rows.extend(document.blocks().filter(|(_, b)| b.control().is_some() && defined_value(b).is_some()).map(|(_, b)| BenchRow::Slider(b.id)));
        self.bench_rows.extend(self.pins.iter().map(|id| BenchRow::Pinned(*id)));
        if self.pins.is_empty() {
            self.bench_rows.push(BenchRow::Hint);
        }
        self.redraw(cx);
    }

    fn take(&mut self, cx: &mut Cx, news: News) {
        for (id, shown) in news.changed {
            // Step by step the picture is on the page already.
            if self.pin_first && !self.paged && self.pins.is_empty() && matches!(shown.answer, Answer::Figure(_)) {
                self.pin_first = false;
                self.pins.push(id);
            }
            self.shown.insert(id, shown);
        }
        self.symbols = news.symbols;
        let samples = news.stats.samples - self.stats.samples.min(news.stats.samples);
        if samples > 0 {
            self.speed = Some((news.stats.eval_ms - self.stats.eval_ms) * 1e6 / samples as f64);
        }
        self.stats = news.stats;
        if self.structural {
            self.settled = self.stats.compiled;
            self.structural = !news.done;
        }
        self.show_stats(cx);
        self.lay_rows(cx);
    }

    fn show_stats(&mut self, cx: &mut Cx) {
        let s = self.stats;
        let speed = self.speed.map(per_sample);
        let text = match &speed {
            Some(speed) => format!("{} · {speed} a sample", s.engine_name()),
            None => s.engine_name().into(),
        };
        let color = self.teal;
        if let Some(mut pill) = self.view.widget(cx, ids!(toolbar.engine)).borrow_mut::<Pill>() {
            pill.set(cx, &text, color);
        }
        let gauges = self.view.view(cx, ids!(bench.side.gauges));
        for (gauge, value) in [
            (ids!(one.engine.value), s.engine_name().to_string()),
            (ids!(one.compiled.value), s.compiled.to_string()),
            (ids!(one.again.value), (s.compiled - self.settled.min(s.compiled)).to_string()),
            (ids!(two.compile.value), milliseconds(s.compile_ms)),
            (ids!(two.link.value), milliseconds(s.link_ms)),
            (ids!(two.speed.value), speed.unwrap_or_else(|| "none yet".into())),
        ] {
            gauges.label(cx, gauge).set_text(cx, &value);
        }
    }

    fn set_bench(&mut self, cx: &mut Cx, open: bool) {
        let bench = self.view.view(cx, ids!(bench));
        bench.set_visible(cx, open);
        if let Some(mut v) = bench.borrow_mut() {
            v.walk.width = Size::Fixed(self.bench_width);
        }
        self.redraw(cx);
    }

    fn close_menu(&mut self, cx: &mut Cx) {
        if self.menu_for.take().is_some() {
            self.view.view(cx, ids!(menu_layer)).set_visible(cx, false);
            self.redraw(cx);
        }
    }

    fn open_menu(&mut self, cx: &mut Cx, block: BlockId, formula: usize, at: Vec2d) {
        self.menu_for = Some((block, formula));
        let layer = self.view.view(cx, ids!(menu_layer));
        layer.set_visible(cx, true);
        let whole = self.view.area().rect(cx);
        // Inside the window, below the pointer or above it.
        let size = dvec2(168.0, 200.0);
        let x = (at.x - whole.pos.x).min(whole.size.x - size.x - 8.0).max(8.0);
        let below = at.y - whole.pos.y + 14.0;
        let y = if below + size.y > whole.size.y { (below - size.y - 28.0).max(8.0) } else { below };
        if let Some(mut menu) = layer.view(cx, ids!(menu)).borrow_mut() {
            menu.walk.margin = Inset { left: x, top: y, ..Inset::default() };
        }
        self.redraw(cx);
    }

    fn edit(&mut self, cx: &mut Cx, block: BlockId) {
        self.editor.finish();
        self.draft = self.editor.text(block).unwrap_or("").to_string();
        self.editing = Some(block);
        self.here = Some(block);
        self.focus_source = true;
        self.lay_rows(cx);
    }

    fn end_edit(&mut self, cx: &mut Cx, text: Option<String>) {
        let Some(block) = self.editing.take() else { return };
        if text.is_some_and(|t| self.editor.rewrite(block, &t)) {
            self.structural = true;
            self.changed(cx);
        } else {
            self.lay_rows(cx);
        }
    }

    fn insert(&mut self, cx: &mut Cx, text: &str) -> Option<BlockId> {
        // On a page of one step new things stay on it.
        let end = self.steps.get(self.step).filter(|_| self.paged).and_then(|s| self.editor.document.blocks().nth(s.blocks.end.checked_sub(1)?)).map(|b| b.1.id);
        let id = self.editor.insert(self.here.or(end), text)?;
        self.here = Some(id);
        self.structural = true;
        self.changed(cx);
        self.reveal(cx, id);
        Some(id)
    }

    /// The step a block is part of.
    pub(crate) fn step_of(&self, block: BlockId) -> Option<usize> {
        let at = self.editor.document.blocks().position(|b| b.1.id == block)?;
        self.steps.iter().position(|s| s.blocks.contains(&at))
    }

    pub(crate) fn reveal(&mut self, cx: &mut Cx, block: BlockId) {
        if let Some(step) = self.step_of(block).filter(|s| self.paged && *s != self.step) {
            self.go(cx, step);
        }
        if let Some(row) = self.rows.iter().position(|r| r.block() == Some(block)) {
            self.view.portal_list(cx, ids!(book)).smooth_scroll_to(cx, row, 80.0, None, 24.0);
        }
    }

    fn act(&mut self, cx: &mut Cx, verb: Option<Verb>) {
        let Some((id, formula)) = self.menu_for else { return };
        self.close_menu(cx);
        let Some((_, block)) = self.editor.document.block(id) else { return };
        match verb {
            Some(verb) => if let Some(line) = self.editor.line(block, formula, verb) {
                self.here = Some(id);
                self.insert(cx, &line);
            },
            None => if let Some(Ok(syntax)) = block.formulas().get(formula).map(|f| &f.syntax) {
                cx.copy_to_clipboard(&typeset::latex(&typeset::syntax(syntax)));
            },
        }
    }

    fn play(&mut self, cx: &mut Cx, block: BlockId) {
        self.editor.finish();
        if self.playing.take().is_some_and(|p| p.block == block) {
            return self.lay_rows(cx);
        }
        let Some((_, b)) = self.editor.document.block(block) else { return };
        let (Some(c), Some((value, _))) = (b.control(), defined_value(b)) else { return };
        let round = ((c.max - c.min) / std::f64::consts::TAU - 1.0).abs() < 0.01;
        self.playing = Some(Playing { block, from: ((value - c.min) / (c.max - c.min)).clamp(0.0, 1.0), since: None, round });
        self.next_frame = cx.new_next_frame();
        self.lay_rows(cx);
    }

    fn play_on(&mut self, cx: &mut Cx, time: f64) {
        let Some(p) = &mut self.playing else { return };
        let since = *p.since.get_or_insert(time);
        let part = p.from + (time - since) / PLAY_TIME;
        let part = if p.round { part.fract() } else { 1.0 - (part % 2.0 - 1.0).abs() };
        let block = p.block;
        self.next_frame = cx.new_next_frame();
        // One picture after the other: the next value when the last one is drawn.
        if self.engine.as_ref().is_some_and(|e| e.busy) {
            return;
        }
        let Some(c) = self.editor.document.block(block).and_then(|b| b.1.control()) else {
            self.playing = None;
            return;
        };
        if self.editor.slide(block, c.min + part * (c.max - c.min), false) {
            self.changed(cx);
        }
    }

    fn knob_action(&mut self, cx: &mut Cx, block: BlockId, index: usize, action: SliderAction) {
        let SliderAction::Slide { value, done } = action else { return };
        let Some(text) = self.shown.get(&block).and_then(|s| s.knobs.get(index)).map(|k| k.text(value)) else { return };
        self.here = Some(block);
        if self.editor.knob(block, index, &text, done) {
            self.changed(cx);
        }
    }

    /// Shows the tutor in place of the bench, or the bench.
    pub(crate) fn show_tutor(&mut self, cx: &mut Cx, tutor: bool) {
        self.view.view(cx, ids!(bench.side.live)).set_visible(cx, !tutor);
        self.view.widget(cx, ids!(bench.side.tutor)).set_visible(cx, tutor);
        self.on_tutor = tutor;
        self.set_bench(cx, true);
    }

    fn slider_action(&mut self, cx: &mut Cx, block: BlockId, action: SliderAction) {
        match action {
            SliderAction::Slide { value, done } => {
                self.playing = None;
                self.tutor.still();
                self.here = Some(block);
                if self.editor.slide(block, value, done) {
                    self.changed(cx);
                }
            }
            SliderAction::Play => self.play(cx, block),
            SliderAction::None => {}
        }
    }

    fn formula_action(&mut self, cx: &mut Cx, block: BlockId, formula: usize, action: FormulaAction) {
        self.here = Some(block);
        match action {
            FormulaAction::Scrub { occ, text, done } => if self.editor.scrub(block, formula, occ, &text, done) {
                self.playing = None;
                self.changed(cx);
            },
            FormulaAction::Slide { value, done } => self.slider_action(cx, block, SliderAction::Slide { value, done }),
            FormulaAction::Tap(at) => self.open_menu(cx, block, formula, at),
            FormulaAction::Edit => {
                self.close_menu(cx);
                self.edit(cx, block);
            }
            FormulaAction::None => {}
        }
    }

    fn figure_action(&mut self, cx: &mut Cx, action: FigureAction) {
        let FigureAction::Moved { name, at, done } = action else { return };
        self.playing = None;
        if self.editor.locate(&name, at, done) {
            self.changed(cx);
        }
    }

    fn undo(&mut self, cx: &mut Cx, back: bool) {
        self.playing = None;
        if if back { self.editor.undo() } else { self.editor.redo() } {
            self.structural = true;
            self.changed(cx);
        }
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let button = |view: &View, cx: &mut Cx, path: &[LiveId]| view.button(cx, path).clicked(actions);
        if button(&self.view, cx, ids!(toolbar.rail_btn)) {
            for id in [ids!(body.rail), ids!(body.rail_line)] {
                let v = self.view.view(cx, id);
                let open = !v.visible();
                v.set_visible(cx, open);
            }
            self.redraw(cx);
        }
        let bench_open = self.view.view(cx, ids!(bench)).visible();
        if button(&self.view, cx, ids!(toolbar.bench_btn)) {
            self.set_bench(cx, !bench_open);
        }
        if button(&self.view, cx, ids!(bench.side.head.close_btn)) {
            self.set_bench(cx, false);
        }
        if button(&self.view, cx, ids!(toolbar.theme_btn)) {
            palette::toggle(cx);
        }
        if button(&self.view, cx, ids!(toolbar.run_btn)) {
            // The same text once more, from nothing.
            let pins = self.pins.clone();
            self.structural = true;
            if let Some(engine) = &mut self.engine {
                self.book = engine.open(cx, self.editor.document.clone());
            }
            self.pins = pins;
        }
        if button(&self.view, cx, ids!(toolbar.reset_btn)) {
            self.drafts.remove(&self.mark_of(self.open));
            let step = self.step;
            self.open_kept(cx, self.open);
            self.go(cx, step);
        }
        if let Some(k) = self.view.segmented_control(cx, ids!(toolbar.mode)).selected(actions) {
            self.set_paged(cx, k == 0);
        }
        if let Some(k) = self.view.segmented_control(cx, ids!(rail.tabs)).selected(actions) {
            self.show_course(cx, k == 0);
        }
        if let Some(k) = self.view.segmented_control(cx, ids!(side_tabs)).selected(actions) {
            self.show_tutor(cx, k == 1);
        }
        if button(&self.view, cx, ids!(toolbar.tutor_btn)) {
            if bench_open && self.view.widget(cx, ids!(bench.side.tutor)).visible() {
                self.set_bench(cx, false);
            } else {
                self.show_tutor(cx, true);
            }
        }
        if button(&self.view, cx, ids!(center.nav.prev_btn)) {
            self.go(cx, self.step.saturating_sub(1));
        }
        if button(&self.view, cx, ids!(center.nav.next_btn)) {
            self.got_it(cx);
        }
        let dots = self.view.widget(cx, ids!(center.nav.dots)).widget_uid();
        for action in actions.filter_widget_actions_cast::<StepDotsAction>(dots) {
            if let StepDotsAction::Go(k) = action {
                self.go(cx, k);
            }
        }
        for (path, verb) in [
            (ids!(menu.simplify), Some(Verb::Simplify)),
            (ids!(menu.expand), Some(Verb::Expand)),
            (ids!(menu.factor), Some(Verb::Factor)),
            (ids!(menu.differentiate), Some(Verb::Differentiate)),
            (ids!(menu.plot), Some(Verb::Plot)),
            (ids!(menu.latex), None),
        ] {
            if button(&self.view, cx, path) {
                self.act(cx, verb);
            }
        }

        for (i, item) in self.view.portal_list(cx, ids!(rail_list)).items_with_actions(actions) {
            #[cfg(not(target_arch = "wasm32"))]
            if item.button(cx, ids!(folder_btn)).clicked(actions) {
                cx.open_select_folder_dialog(FileDialog::new().set_title("Open a folder of .maths files".into()));
            }
            if !item.button(cx, ids!(hit)).clicked(actions) {
                continue;
            }
            match self.rail_rows.get(i) {
                Some(RailRow::Show(k)) => self.open(cx, Page::Show(*k)),
                Some(RailRow::Chapter(i, k)) => self.open(cx, Page::Chapter(*i, *k)),
                Some(RailRow::Insert(k)) => {
                    let id = self.insert(cx, INSERTS[*k].2);
                    if let Some(id) = id {
                        self.edit(cx, id);
                    }
                }
                Some(RailRow::Name(k)) => if let Some(block) = self.symbols.get(*k).map(|s| s.block) {
                    self.reveal(cx, block);
                },
                _ => {}
            }
        }

        for (i, item) in self.view.portal_list(cx, ids!(book)).items_with_actions(actions) {
            let Some(row) = self.rows.get(i).cloned() else { continue };
            let Some(block) = row.block() else { continue };
            if let Row::Source(_) = row {
                let input = item.text_input(cx, ids!(card.input));
                if let Some(text) = input.changed(actions) {
                    self.draft = text;
                }
                if let Some((text, _)) = input.returned(actions) {
                    self.end_edit(cx, Some(text));
                } else if input.escaped(actions) {
                    self.end_edit(cx, None);
                } else if input.key_focus_lost(actions) {
                    let text = std::mem::take(&mut self.draft);
                    self.end_edit(cx, Some(text));
                }
                return;
            }
            if let Row::Knob(_, index) = row {
                for action in actions.filter_widget_actions_cast::<SliderAction>(item.widget(cx, ids!(card.slider)).widget_uid()) {
                    self.knob_action(cx, block, index, action);
                }
                continue;
            }
            let (formula, index) = match row {
                Row::Step(_, i) => (item.widget(cx, ids!(card.lines.formula)), i),
                _ => (item.widget(cx, ids!(card.head.formula)), 0),
            };
            for action in actions.filter_widget_actions_cast::<FormulaAction>(formula.widget_uid()) {
                self.formula_action(cx, block, index, action);
            }
            for action in actions.filter_widget_actions_cast::<SliderAction>(item.widget(cx, ids!(card.head.slider)).widget_uid()) {
                self.slider_action(cx, block, action);
            }
            for action in actions.filter_widget_actions_cast::<FigureAction>(item.widget(cx, ids!(card.figure_box.figure)).widget_uid()) {
                self.figure_action(cx, action);
            }
            if item.button(cx, ids!(edit_btn)).clicked(actions) {
                self.edit(cx, block);
                return;
            }
            if item.button(cx, ids!(pin_btn)).clicked(actions) {
                if let Some(k) = self.pins.iter().position(|p| *p == block) {
                    self.pins.remove(k);
                } else {
                    self.pins.push(block);
                    self.set_bench(cx, true);
                }
                self.lay_rows(cx);
            }
        }

        for (i, item) in self.view.portal_list(cx, ids!(pins)).items_with_actions(actions) {
            match self.bench_rows.get(i).cloned() {
                Some(BenchRow::Slider(block)) => {
                    for action in actions.filter_widget_actions_cast::<SliderAction>(item.widget(cx, ids!(slider)).widget_uid()) {
                        self.slider_action(cx, block, action);
                    }
                }
                Some(BenchRow::Pinned(block)) => {
                    for action in actions.filter_widget_actions_cast::<FigureAction>(item.widget(cx, ids!(card.figure_box.figure)).widget_uid()) {
                        self.figure_action(cx, action);
                    }
                    for action in actions.filter_widget_actions_cast::<FormulaAction>(item.widget(cx, ids!(card.head.formula)).widget_uid()) {
                        if !matches!(action, FormulaAction::Edit) {
                            self.formula_action(cx, block, 0, action);
                        }
                    }
                    if item.button(cx, ids!(unpin_btn)).clicked(actions) {
                        self.pins.retain(|p| *p != block);
                        self.lay_rows(cx);
                    }
                }
                _ => {}
            }
        }
    }

    fn color_of(&self, e: Evidence) -> Vec4f {
        match e {
            Evidence::Proved => self.teal,
            Evidence::Enclosed => self.cyan,
            Evidence::Sampled => self.amber,
            Evidence::Refuted => self.coral,
            Evidence::Unknown => self.ink_dim,
        }
    }

    fn show_proof(&self, cx: &mut Cx, pill: WidgetRef, notes: LabelRef, proof: Option<&Proof>) {
        if let (Some(mut pill), Some(p)) = (pill.borrow_mut::<Pill>(), proof) {
            pill.set(cx, word(p.evidence), self.color_of(p.evidence));
        }
        let text = proof.map(|p| p.notes.join(", ")).filter(|t| !t.is_empty());
        notes.set_visible(cx, text.is_some());
        let lead = if proof.is_some_and(|p| p.evidence == Evidence::Refuted) { "" } else { "where " };
        notes.set_text(cx, &text.map_or_else(String::new, |t| format!("{lead}{t}")));
    }

    fn draw_book(&mut self, cx: &mut Cx2d, list: &mut PortalList) {
        list.set_item_range(cx, 0, self.rows.len());
        while let Some(i) = list.next_visible_item(cx) {
            let Some(row) = self.rows.get(i).cloned() else { continue };
            let block = row.block().and_then(|id| self.editor.document.block(id)).map(|b| b.1.clone());
            let shown = row.block().and_then(|id| self.shown.get(&id)).cloned();
            let item = match (&row, block) {
                (Row::Title(_) | Row::Heading(_), Some(b)) => {
                    let item = list.item(cx, i, if matches!(row, Row::Title(_)) { id!(Title) } else { id!(Heading) });
                    if let BlockKind::Heading { title, .. } = &b.kind {
                        let title = &b.text[title.clone()];
                        let rich = title.contains(['$', '`', '*']);
                        item.widget(cx, ids!(column.rich)).set_visible(cx, rich);
                        item.label(cx, ids!(column.text)).set_visible(cx, !rich);
                        if rich {
                            item.widget(cx, ids!(column.rich.words)).set_text(cx, title);
                        } else {
                            item.label(cx, ids!(column.text)).set_text(cx, title);
                        }
                    }
                    item
                }
                (Row::Prose(id), Some(b)) => {
                    let item = list.item(cx, i, id!(Prose));
                    let kept = self.prose.get(id).is_some_and(|(old, _)| Arc::ptr_eq(old, &b));
                    if !kept {
                        self.prose.insert(*id, (b.clone(), markdown(&b)));
                    }
                    item.widget(cx, ids!(column.text)).set_text(cx, &self.prose[id].1);
                    item
                }
                (Row::Formula(id), Some(b)) => {
                    let item = list.item(cx, i, if b.control().is_some() { id!(Slide) } else { id!(Formula) });
                    self.fill_formula(cx, &item, *id, &b, shown.as_deref());
                    item
                }
                (Row::Step(_, k), Some(b)) => {
                    let item = list.item(cx, i, id!(Step));
                    self.fill_step(cx, &item, *k, &b, shown.as_deref());
                    item
                }
                (Row::Knob(id, k), Some(_)) => {
                    let item = list.item(cx, i, id!(Knob));
                    if let (Some(knob), Some(mut s)) = (self.shown.get(id).and_then(|s| s.knobs.get(*k)), item.widget(cx, ids!(card.slider)).borrow_mut::<ValueSlider>()) {
                        s.set_knob(cx, knob);
                    }
                    item
                }
                (Row::Source(_), Some(_)) => {
                    let (item, kept) = list.item_with_existed(cx, i, id!(Source));
                    if std::mem::take(&mut self.focus_source) || !kept {
                        let input = item.text_input(cx, ids!(card.input));
                        input.set_text(cx, &self.draft);
                        // The keys go to an area, which a new field has once it is drawn.
                        item.draw_all(cx, &mut Scope::empty());
                        input.set_key_focus(cx);
                        continue;
                    }
                    item
                }
                _ => list.item(cx, i, id!(End)),
            };
            item.draw_all(cx, &mut Scope::empty());
        }
    }

    fn fill_formula(&mut self, cx: &mut Cx, item: &WidgetRef, id: BlockId, b: &Arc<Block>, shown: Option<&Shown>) {
        if let Some(mut f) = item.widget(cx, ids!(card.head.formula)).borrow_mut::<FormulaView>() {
            f.set_formula(cx, b, 0);
        }
        if let Some((control, (value, _))) = b.control().zip(defined_value(b)) {
            let playing = self.playing.as_ref().is_some_and(|p| p.block == id);
            if let Some(mut s) = item.widget(cx, ids!(card.head.slider)).borrow_mut::<ValueSlider>() {
                s.set(cx, "", value, control, playing);
            }
        }
        let answer = shown.map(|s| &s.answer);
        let figure = if let Some(Answer::Figure(f)) = answer { Some(f) } else { None };
        item.view(cx, ids!(card.figure_box)).set_visible(cx, figure.is_some());
        item.button(cx, ids!(card.head.pin_btn)).set_visible(cx, figure.is_some());
        if let (Some(f), Some(mut v)) = (figure, item.widget(cx, ids!(card.figure_box.figure)).borrow_mut::<FigureView>()) {
            v.set_figure(cx, self.key(id), f);
        }
        let node = if let Some(Answer::Formula(n, text)) = answer { Some((n, text)) } else { None };
        item.view(cx, ids!(card.answer)).set_visible(cx, node.is_some());
        if let (Some((node, text)), Some(mut v)) = (node, item.widget(cx, ids!(card.answer.formula)).borrow_mut::<FormulaView>()) {
            v.set_node(cx, node, text);
        }
        let text = if let Some(Answer::Text(t)) = answer { Some(t) } else { None };
        item.label(cx, ids!(card.text)).set_visible(cx, text.is_some());
        item.label(cx, ids!(card.text)).set_text(cx, text.map_or("", |t| t));
        let proof = shown.and_then(|s| s.proof.as_ref());
        item.view(cx, ids!(card.head.proof)).set_visible(cx, proof.is_some_and(|p| p.evidence != Evidence::Unknown));
        self.show_proof(cx, item.widget(cx, ids!(card.head.proof.pill)), item.label(cx, ids!(card.notes)), proof);
        let trouble = shown.and_then(|s| s.trouble.as_deref());
        item.label(cx, ids!(card.trouble)).set_visible(cx, trouble.is_some());
        item.label(cx, ids!(card.trouble)).set_text(cx, trouble.unwrap_or(""));
    }

    fn fill_step(&mut self, cx: &mut Cx, item: &WidgetRef, k: usize, b: &Arc<Block>, shown: Option<&Shown>) {
        let BlockKind::Claim(steps) = &b.kind else { return };
        let Some(step) = steps.get(k) else { return };
        if let Some(mut f) = item.widget(cx, ids!(card.lines.formula)).borrow_mut::<FormulaView>() {
            f.set_formula(cx, b, k);
        }
        item.label(cx, ids!(card.sign)).set_text(cx, if step.continues { "=" } else { "" });
        item.label(cx, ids!(card.reason)).set_text(cx, step.reason.clone().map_or("", |r| b.text[r].trim()));
        let proof = shown.and_then(|s| s.steps.get(k)).and_then(Option::as_ref);
        item.view(cx, ids!(card.pill_box.shown)).set_visible(cx, proof.is_some());
        self.show_proof(cx, item.widget(cx, ids!(card.pill_box.shown.pill)), item.label(cx, ids!(card.lines.notes)), proof);
        let color = proof.map_or(self.ink_dim, |p| self.color_of(p.evidence));
        if let Some(mut bar) = item.widget(cx, ids!(card.bar)).borrow_mut::<Bar>() {
            bar.set(cx, color);
        }
        // The pencil edits the whole derivation.
        item.button(cx, ids!(card.edit_btn)).set_visible(cx, k == 0);
    }

    /// Names a block's picture across books.
    fn key(&self, id: BlockId) -> u64 {
        self.book << 32 | u64::from(id.0)
    }

    fn draw_rail(&mut self, cx: &mut Cx2d, list: &mut PortalList) {
        list.set_item_range(cx, 0, self.rail_rows.len());
        while let Some(i) = list.next_visible_item(cx) {
            let Some(row) = self.rail_rows.get(i) else { continue };
            let item = match row {
                RailRow::Summary => {
                    let item = list.item(cx, i, id!(Summary));
                    let (done, all) = self.course.places().fold((0, 0), |n, p| (n.0 + usize::from(self.is_complete(p)), n.1 + 1));
                    item.label(cx, ids!(name)).set_text(cx, &self.course.title);
                    item.label(cx, ids!(about)).set_text(cx, &format!("{done} / {all} chapters completed"));
                    if let Some(mut meter) = item.widget(cx, ids!(meter)).borrow_mut::<Dial>() {
                        meter.set(cx, done as f64 / all.max(1) as f64);
                    }
                    item
                }
                RailRow::Folder => list.item(cx, i, id!(Folder)),
                RailRow::Trouble => {
                    let item = list.item(cx, i, id!(Trouble));
                    item.label(cx, ids!(text)).set_text(cx, self.course_trouble.as_deref().unwrap_or(""));
                    item
                }
                RailRow::Chapter(s, k) => {
                    let item = list.item(cx, i, id!(Chapter));
                    let page = Page::Chapter(*s, *k);
                    let mark = self.mark_of(page);
                    let (done, got) = (self.progress.is_complete(&mark), self.progress.count(&mark));
                    item.label(cx, ids!(text.name)).set_text(cx, &self.title_of(page));
                    item.label(cx, ids!(text.count)).set_text(cx, &if done || got == 0 { String::new() } else { format!("{got} done") });
                    if let Some(mut tick) = item.widget(cx, ids!(text.tick)).borrow_mut::<Dial>() {
                        tick.set(cx, f64::from(u8::from(done)));
                    }
                    if let Some(mut bar) = item.widget(cx, ids!(text.mark)).borrow_mut::<Bar>() {
                        bar.set(cx, if page == self.open { self.cyan } else { vec4(0.0, 0.0, 0.0, 0.0) });
                    }
                    item
                }
                RailRow::Section(name) => {
                    let item = list.item(cx, i, id!(Section));
                    item.label(cx, ids!(label)).set_text(cx, name);
                    item
                }
                RailRow::Show(k) => {
                    let item = list.item(cx, i, id!(Show));
                    item.label(cx, ids!(text.lines.name)).set_text(cx, SHOWCASES[*k].title);
                    item.label(cx, ids!(text.lines.about)).set_text(cx, SHOWCASES[*k].about);
                    let color = if self.open == Page::Show(*k) { self.cyan } else { vec4(0.0, 0.0, 0.0, 0.0) };
                    if let Some(mut mark) = item.widget(cx, ids!(text.mark)).borrow_mut::<Bar>() {
                        mark.set(cx, color);
                    }
                    item
                }
                RailRow::Insert(k) => {
                    let item = list.item(cx, i, id!(Insert));
                    item.label(cx, ids!(text.name)).set_text(cx, INSERTS[*k].0);
                    item.label(cx, ids!(text.about)).set_text(cx, INSERTS[*k].1);
                    item
                }
                RailRow::Name(k) => {
                    let item = list.item(cx, i, id!(Name));
                    if let Some(s) = self.symbols.get(*k) {
                        item.label(cx, ids!(text.top.name)).set_text(cx, &s.name);
                        item.label(cx, ids!(text.top.value)).set_text(cx, &s.value);
                        let mut about = s.kind.clone();
                        if !s.uses.is_empty() {
                            about += &format!(" · from {}", s.uses.join(", "));
                        }
                        if !s.used_by.is_empty() {
                            about += &format!(" · used by {}", s.used_by.join(", "));
                        }
                        item.label(cx, ids!(text.about)).set_text(cx, &about);
                    }
                    item
                }
            };
            item.draw_all(cx, &mut Scope::empty());
        }
    }

    fn draw_bench(&mut self, cx: &mut Cx2d, list: &mut PortalList) {
        list.set_item_range(cx, 0, self.bench_rows.len());
        while let Some(i) = list.next_visible_item(cx) {
            let Some(row) = self.bench_rows.get(i).cloned() else { continue };
            let item = match row {
                BenchRow::Slider(id) => {
                    let item = list.item(cx, i, id!(Slider));
                    if let Some((_, b)) = self.editor.document.block(id) {
                        let playing = self.playing.as_ref().is_some_and(|p| p.block == id);
                        if let (Some(c), Some((value, _)), Some(name), Some(mut s)) = (b.control(), defined_value(b), b.defines(), item.widget(cx, ids!(slider)).borrow_mut::<ValueSlider>()) {
                            s.set(cx, name.name(), value, c, playing);
                        }
                    }
                    item
                }
                BenchRow::Pinned(id) => {
                    let item = list.item(cx, i, id!(Pinned));
                    if let Some((_, b)) = self.editor.document.block(id) {
                        if let Some(mut f) = item.widget(cx, ids!(card.head.formula)).borrow_mut::<FormulaView>() {
                            f.set_formula(cx, b, 0);
                        }
                    }
                    if let Some(Answer::Figure(f)) = self.shown.get(&id).map(|s| &s.answer) {
                        if let Some(mut v) = item.widget(cx, ids!(card.figure_box.figure)).borrow_mut::<FigureView>() {
                            v.set_figure(cx, self.key(id), f);
                        }
                    }
                    item
                }
                BenchRow::Hint => list.item(cx, i, id!(Hint)),
            };
            item.draw_all(cx, &mut Scope::empty());
        }
    }
}

impl Widget for BookView {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        self.ensure_started(cx);
        // Another theme sets the tabs back.
        for (tabs, second) in [(ids!(rail.tabs), !self.on_course), (ids!(toolbar.mode), !self.paged), (ids!(bench.side_tabs), self.on_tutor)] {
            self.view.segmented_control(cx, tabs).set_selected(cx, usize::from(second));
        }
        if self.view.widget(cx, ids!(toolbar.engine)).borrow::<Pill>().is_some_and(|p| p.color() != self.teal) {
            self.show_stats(cx);
        }
        let pins = self.view.portal_list(cx, ids!(pins)).widget_uid();
        let (book, rail) = (self.view.portal_list(cx, ids!(book)).widget_uid(), self.view.portal_list(cx, ids!(rail_list)).widget_uid());
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let uid = step.widget_uid();
            if let Some(mut list) = step.as_portal_list().borrow_mut() {
                match uid {
                    u if u == book => self.draw_book(cx, &mut list),
                    u if u == rail => self.draw_rail(cx, &mut list),
                    u if u == pins => self.draw_bench(cx, &mut list),
                    _ => {}
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.ensure_started(cx);
        let news = self.engine.as_mut().map_or_else(Vec::new, |e| e.handle_event(cx, event));
        for n in news {
            self.take(cx, n);
        }
        if let Some(frame) = self.next_frame.is_event(event) {
            self.play_on(cx, frame.time);
            self.take_course(cx);
        }
        if self.progress.handle_event(event) {
            self.lay_rows(cx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Event::Actions(actions) = event {
            for action in actions {
                if let Some(FileDialogAction::FolderSelected(folder)) = action.downcast_ref() {
                    self.open_folder(cx, folder.into());
                }
            }
        }
        let mut tutor = std::mem::take(&mut self.tutor);
        tutor.handle_event(cx, self, event);
        self.tutor = tutor;
        if let Event::KeyDown(e) = event {
            match e.key_code {
                KeyCode::KeyZ if e.modifiers.is_primary() && self.editing.is_none() => return self.undo(cx, !e.modifiers.shift),
                KeyCode::Escape if self.menu_for.is_some() => return self.close_menu(cx),
                key @ (KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::PageUp | KeyCode::PageDown) if self.paged && self.editing.is_none() && !self.tutor.is_typing(cx, &self.view) => {
                    let arrow = matches!(key, KeyCode::ArrowLeft | KeyCode::ArrowRight);
                    if !arrow || e.modifiers.alt {
                        let on = matches!(key, KeyCode::ArrowRight | KeyCode::PageDown);
                        let step = if on { Some(self.step + 1) } else { self.step.checked_sub(1) };
                        if let Some(step) = step {
                            self.go(cx, step);
                        }
                        return;
                    }
                }
                _ => {}
            }
        }
        if self.menu_for.is_some() {
            if let Event::MouseDown(e) = event {
                if !self.view.view(cx, ids!(menu)).area().rect(cx).contains(e.abs) {
                    self.close_menu(cx);
                    return;
                }
            }
            // While it is open the page below rests.
            let actions = cx.capture_actions(|cx| self.view.view(cx, ids!(menu_layer)).handle_event(cx, event, scope));
            self.handle_actions(cx, &actions);
            if event.requires_visibility() {
                return;
            }
        }
        match event.hits(cx, self.view.view(cx, ids!(bench.grip)).area()) {
            Hit::FingerHoverIn(_) | Hit::FingerDown(_) => cx.set_cursor(MouseCursor::EwResize),
            Hit::FingerMove(e) => {
                let whole = self.view.area().rect(cx);
                self.bench_width = (whole.pos.x + whole.size.x - e.abs.x).clamp(300.0, (whole.size.x * 0.6).max(300.0));
                self.set_bench(cx, true);
            }
            _ => {}
        }
        let actions = cx.capture_actions(|cx| self.view.handle_event(cx, event, scope));
        let mut tutor = std::mem::take(&mut self.tutor);
        tutor.handle_actions(cx, &self.view, &actions);
        self.tutor = tutor;
        self.handle_actions(cx, &actions);
    }
}
