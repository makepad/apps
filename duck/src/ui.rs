use crate::App;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let Row = View{width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}}
    let Tools = View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6 align: Align{y: 0.5}}
    let Group = Row{width: Fit padding: Inset{right: 14}}
    let Rule = RectView{width: Fill height: 1 draw_bg.color: #x364047}
    let Info = Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 11}}}
    let Caption = Label{height: Fit padding: 0. margin: 0. draw_text +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 10}}}
    let Action = ButtonFlat{
        width: Fit height: 32 margin: 0. padding: Inset{left: 11 right: 11}
        draw_bg +: {color_active: #x1d7c74}
        draw_text +: {color_active: #xffffff text_style.font_size: 11}
    }
    let Key = Action{width: 38 padding: 0.}
    let Tabs = SegmentedControlFlat{
        segment_height: 30 segment_padding: 10
        draw_bg +: {color: #x172227 border_color: #x435458 radius: 14.0}
        draw_pill +: {color: #x385452 radius: 12.0}
        draw_text +: {color: #xb8c9ca text_style: theme.font_regular{font_size: 11}}
        draw_text_selected +: {color: #xeff7ef text_style: theme.font_bold{font_size: 11}}
    }
    let Pose = SliderFlat{
        width: Fill height: 32 min: -30 max: 30 step: 0.5 precision: 1 default: 0.
        draw_bg +: {handle_color: #x86c5c0 handle_color_hover: #xb3e3d9 handle_color_drag: #xc3f1dc}
        text_input +: {draw_text +: {color: #xdfe8ea}}
    }

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "Elvis the MicroDuck"
                window.inner_size: vec2(1400, 880)
                body +: {
                    flow: Down
                    RectView{
                        width: Fill height: 52 flow: Right align: Align{y: 0.5} spacing: 10
                        padding: Inset{left: 18 right: 14} draw_bg.color: #x1b2529
                        Label{text: "Elvis" draw_text +: {color: #xf5f5e9 text_style: theme.font_bold{font_size: 17}}}
                        // These first, so that a narrow window never hides them.
                        estop := Action{
                            width: 128 height: 36 text: "E-STOP (Esc)"
                            draw_bg +: {color: #xb52a2a color_hover: #xd13838 color_down: #x8a1f1f}
                            draw_text +: {color: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 12}}
                        }
                        RoundedView{
                            width: 118 height: 26 align: Center
                            draw_bg +: {color: #x10181c border_radius: 13.0}
                            state := Label{height: Fit padding: 0. margin: 0. text: "Idle" draw_text +: {text_style: theme.font_bold{font_size: 10.5}}}
                        }
                        source := Tabs{options: ["Sim 500 Hz" "MakepadOS Link"]}
                        host := TextInput{width: 170 height: 32 margin: 0. empty_text: "Robot's host:port" draw_text.text_style.font_size: 11}
                        connect := Action{width: 98 text: "Connect"}
                        vitals := Info{}
                    }
                    Rule{}
                    View{
                        width: Fill height: Fill flow: Right
                        RectView{
                            width: Fill height: Fill flow: Down draw_bg.color: #x1a2329
                            View{
                                width: Fill height: Fit flow: Flow.Right{wrap: true} align: Align{y: 0.5} spacing: 6 padding: Inset{left: 14 right: 14 top: 7 bottom: 7}
                                speed := Tabs{options: ["Pause" "0.25×" "1×"]}
                                shove := Action{text: "Shove"}
                                drop_front := Action{text: "Drop Front"}
                                drop_back := Action{text: "Drop Back"}
                                reset := Action{text: "Reset"}
                                camera := Tabs{options: ["Follow" "Studio" "Front" "Top" "Head"]}
                                colors := Tabs{options: ["Cream" "Yellow" "Graphite" "Lavender" "Sky"]}
                                map := Action{text: "SLAM Overlay"}
                                click_go := Action{text: "Click to Go"}
                                Group{
                                    padding: 0.
                                    Caption{text: "Desk Idle"}
                                    idle := Tabs{options: ["Head-Only" "Full" "Still"]}
                                }
                            }
                            scene := DuckScene{width: Fill height: Fill}
                            View{
                                width: Fill height: 28 align: Align{y: 0.5} padding: Inset{left: 14 right: 14}
                                notice := Info{}
                            }
                        }
                        RectView{width: 1 height: Fill draw_bg.color: #x394349}
                        RectView{
                            width: Fill{weight: 54 min: 470 max: 490} height: Fill flow: Down padding: Inset{left: 14 right: 4 top: 10 bottom: 6} spacing: 8 draw_bg.color: #x20292e
                            pages := Tabs{options: ["Status" "Sensors" "Pose" "AI" "Home"]}
                            ai_panel := View{
                                visible: false width: Fill height: Fill flow: Down spacing: 10 padding: Inset{right: 10 bottom: 8}
                                Row{
                                    RoundedView{
                                        width: Fill height: 26 align: Align{y: 0.5} padding: Inset{left: 12 right: 12}
                                        draw_bg +: {color: #x10181c border_radius: 13.0}
                                        ai_route := Info{max_lines: 1 text_overflow: Ellipsis}
                                    }
                                    ai_new := Action{height: 28 text: "New chat"}
                                }
                                ai_scroll := ScrollYView{
                                    width: Fill height: Fill flow: Down padding: Inset{right: 10}
                                    ai_log := Info{}
                                }
                                Row{
                                    spacing: 12
                                    ai_doing := Caption{width: Fill max_lines: 2 text_overflow: Ellipsis}
                                    ai_sees := CheckBoxFlat{text: "Vision" active: true}
                                    ai_speaks := CheckBoxFlat{text: "Speak" active: true}
                                }
                                Row{
                                    Caption{text: "Frontier Brain"}
                                    ai_big := Tabs{options: ["Auto (complex questions)" "Always" "Local only"]}
                                }
                                Row{
                                    Caption{text: "Asks"}
                                    ai_provider := Tabs{options: ["Claude" "Codex"]}
                                    Info{max_lines: 2 text_overflow: Ellipsis text: "Only the question leaves this house: no names, faces, voices or pictures." draw_text +: {color: #x8fa3a8 text_style.font_size: 9}}
                                }
                                Row{
                                    ai_talk := Action{width: Fill height: 36 text: "Hold to talk (Space)"}
                                    ai_open := Action{height: 36 text: "Hands-free"}
                                }
                                ai_text := TextInput{width: Fill height: 34 margin: 0. empty_text: "Ask Elvis something" draw_text.text_style.font_size: 11}
                                Row{
                                    ai_ask := Action{width: Fill text: "Ask"}
                                    ai_look := Action{width: Fill text: "Look and ask"}
                                    ai_stop := Action{width: Fill text: "Interrupt"}
                                }
                            }
                            home_panel := ScrollYView{
                                visible: false width: Fill height: Fill flow: Down padding: Inset{right: 10 bottom: 8}
                                home := DuckHome{}
                            }
                            policy_tools := Row{
                                height: 28 padding: Inset{right: 10}
                                policy_model := Label{
                                    width: Fit height: Fit padding: 0. margin: 0.
                                    draw_text +: {color: #x5fe0c8 text_style: theme.font_bold{font_size: 12}}
                                }
                                policy_state := Info{max_lines: 1 text_overflow: Ellipsis draw_text +: {text_style.font_size: 9.5}}
                                load_models := Action{height: 26 text: "Reload" draw_text +: {text_style.font_size: 10}}
                            }
                            inspector := ScrollYView{
                                width: Fill height: Fill flow: Down spacing: 8
                                padding: Inset{right: 10}
                                sensor_tools := View{
                                    visible: false width: Fill height: Fit flow: Down spacing: 6 margin: Inset{bottom: 6}
                                    Row{
                                        balance := Action{width: Fill text: "Show balance"}
                                        rays := Action{width: Fill text: "Show depth rays"}
                                    }
                                    Row{
                                        picture := Action{width: Fill text: "Save picture"}
                                        listen := Action{width: Fill text: "Listen to robot"}
                                    }
                                }
                                gauges := DuckGauges{}
                                pose := View{
                                    visible: false width: Fill height: Fit flow: Down spacing: 4
                                    Row{
                                        Caption{width: Fill text: "Pose"}
                                        centre := Action{height: 28 text: "Centre"}
                                    }
                                    neck := Pose{text: "Neck °"}
                                    nod := Pose{text: "Head pitch °"}
                                    look := Pose{text: "Head yaw °" min: -50 max: 50}
                                    tip := Pose{text: "Head roll °" min: -25 max: 25}
                                    lift := Pose{text: "Body height mm" min: -30 max: 8}
                                    bank := Pose{text: "Body roll °" min: -5 max: 5}
                                    bow := Pose{text: "Body pitch °" min: -7 max: 7}
                                    beak := Pose{text: "Beak open %" min: 0 max: 100 step: 1 precision: 0}
                                    drop_rate := Pose{text: "Lost packets on the servo bus ‰" min: 0 max: 50 step: 1 precision: 0}
                                }
                            }
                        }
                    }
                    Rule{}
                    RectView{
                        width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 20
                        padding: Inset{left: 14 right: 14 top: 11 bottom: 11} draw_bg.color: #x1b2529
                        View{
                            width: Fit height: Fit flow: Down spacing: 6
                            Row{width: Fit key_q := Key{text: "Q ↺"} key_w := Key{text: "W ↑"} key_e := Key{text: "E ↻"}}
                            Row{width: Fit key_a := Key{text: "A ←"} key_s := Key{text: "S ↓"} key_d := Key{text: "D →"}}
                        }
                        View{
                            width: Fill height: Fit flow: Down spacing: 6
                            // Groups wrap as wholes, each with its own middle line.
                            Tools{
                                Group{
                                    init := Action{text: "Init"}
                                    enable := Action{text: "Enable"}
                                    relax := Action{text: "Relax"}
                                }
                                Group{
                                    stand_up := Action{text: "Get Up"}
                                    sit := Action{text: "Sit/Stand"}
                                    pick := Action{text: "Ground Pick"}
                                }
                                Group{
                                    kick_left := Action{text: "Kick L"}
                                    kick_right := Action{text: "Kick R"}
                                    roulade := Action{text: "Roulade"}
                                }
                            }
                            Tools{
                                Group{
                                    quack := Action{text: "Quack"}
                                }
                                Group{
                                    happy := Action{text: "Happy"}
                                    curious := Action{text: "Curious"}
                                    alert := Action{text: "Alert"}
                                    excited := Action{text: "Excited"}
                                    sleepy := Action{text: "Sleepy"}
                                }
                                Group{
                                    Caption{text: "Lamp"}
                                    lamp := Tabs{options: ["Off" "White" "Amber" "Blue"]}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
