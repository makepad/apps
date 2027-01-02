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
    let Note = Info{draw_text +: {color: #x8fa3a8 text_style.font_size: 9}}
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
    // What one control of the game controller does.
    let Bind = Row{
        width: 234 height: 24
        key := RoundedView{
            width: 84 height: 20 align: Center
            draw_bg +: {color: #x2c3d44 border_radius: 5.0}
            name := Label{height: Fit padding: 0. margin: 0. draw_text +: {color: #xe4f3f4 text_style: theme.font_bold{font_size: 9}}}
        }
        does := Info{width: Fill max_lines: 1 text_overflow: Ellipsis draw_text +: {text_style.font_size: 10}}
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
                        width: Fill height: Fit flow: Flow.Right{wrap: true} align: Align{y: 0.5} spacing: 10
                        padding: Inset{left: 18 right: 14 top: 8 bottom: 8} draw_bg.color: #x1b2529
                        // Two groups, each with its own middle line: in a narrow window the second goes below.
                        Group{
                            padding: 0. height: 36 spacing: 10
                            Label{text: "Elvis" draw_text +: {color: #xf5f5e9 text_style: theme.font_bold{font_size: 17}}}
                            // These first, so that a narrow window never hides them.
                            estop := Action{
                                width: 128 height: 36 text: "E-STOP (Esc)"
                                draw_bg +: {color: #xb52a2a color_focus: #xb52a2a color_hover: #xd13838 color_down: #x8a1f1f}
                                draw_text +: {color: #xffffff color_focus: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 12}}
                            }
                            // In its place while the duck is stopped.
                            resume := Action{
                                visible: false width: 128 height: 36 text: "Resume"
                                draw_bg +: {color: #x1f8a4c color_focus: #x1f8a4c color_hover: #x27a65c color_down: #x176a3a}
                                draw_text +: {color: #xffffff color_focus: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 12}}
                            }
                            RoundedView{
                                width: 118 height: 26 align: Center
                                draw_bg +: {color: #x10181c border_radius: 13.0}
                                state := Label{height: Fit padding: 0. margin: 0. text: "Idle" draw_text +: {text_style: theme.font_bold{font_size: 10.5}}}
                            }
                            mode := Tabs{options: ["Live" "Train"]}
                            source := Tabs{options: ["Sim 500 Hz" "MakepadOS Link"]}
                            host := TextInput{width: 190 height: 32 margin: 0. empty_text: "Robot IP (e.g. 192.0.2.2)" draw_text.text_style.font_size: 11}
                            connect := Action{width: 98 text: "Connect"}
                        }
                        Group{
                            padding: 0. height: 36 spacing: 10
                            vitals := Info{width: Fit}
                            web_open := Action{text: "Remote"}
                        }
                    }
                    Rule{}
                    agent_banner := RectView{
                        visible: false width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 12
                        padding: Inset{left: 18 right: 14 top: 6 bottom: 6} draw_bg.color: #x8f1266
                        agent_note := Info{draw_text +: {color: #xffffff text_style: theme.font_bold{font_size: 12}}}
                        agent_end := Action{
                            text: "Take back"
                            draw_bg +: {color: #x5c0a41 color_hover: #x74105a color_down: #x42062e}
                            draw_text +: {color: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 11}}
                        }
                    }
                    training_bar := RectView{visible: false width: Fill height: Fit flow: Down draw_bg.color: #x1a2329 DuckTrainingBar{} Rule{}}
                    View{
                        width: Fill height: Fill flow: Right
                        RectView{
                            width: Fill height: Fill flow: Down draw_bg.color: #x1a2329
                            live_tools := View{
                                width: Fill height: Fit flow: Flow.Right{wrap: true} align: Align{y: 0.5} spacing: 6 padding: Inset{left: 14 right: 14 top: 7 bottom: 7}
                                middle := Tabs{options: ["Duck" "Duck + Projector" "Projector"]}
                                pop_out := Action{
                                    text: "Pop Out"
                                    draw_bg +: {color: #x1f4d5c color_hover: #x286476 color_down: #x173c48}
                                    draw_text +: {color: #xe6fbff color_hover: #xffffff text_style: theme.font_bold{font_size: 11}}
                                }
                                speed := Tabs{options: ["Pause" "0.25×" "1×"]}
                                shove := Action{text: "Shove"}
                                drop_front := Action{text: "Drop Front"}
                                drop_back := Action{text: "Drop Back"}
                                reset := Action{text: "Reset"}
                                camera := Tabs{options: ["Follow" "Studio" "Front" "Top" "Head"]}
                                colors := Tabs{options: ["Cream" "Yellow" "Graphite" "Lavender" "Sky"]}
                                map := Action{text: "SLAM Overlay"}
                                click_go := Action{text: "Click to Go"}
                                animate := Action{
                                    text: "Animate"
                                    draw_bg +: {color: #x4d3f1f color_hover: #x655228 color_down: #x3a2f16 color_active: #xd9952b}
                                    draw_text +: {color: #xfff3d6 color_hover: #xffffff color_active: #x1b2529 text_style: theme.font_bold{font_size: 11}}
                                }
                            }
                            middle_parts := View{
                                width: Fill height: Fill flow: Right
                                duck_pane := View{width: Fill height: Fill beam_view := ProjectorView{width: 0 height: 0 off_screen: true} scene := DuckScene{width: Fill height: Fill}}
                                parts_rule := RectView{visible: false width: 1 height: Fill draw_bg.color: #x394349}
                                projector_pane := RectView{visible: false width: Fill height: Fill draw_bg.color: #x141c21 ScrollYView{
                                    width: Fill height: Fill flow: Down spacing: 8 padding: Inset{left: 12 right: 12 top: 8 bottom: 6}
                                    slide_head := View{
                                        width: Fill height: Fit flow: Down spacing: 8
                                        Row{
                                            slide_title := Caption{width: Fill max_lines: 1 text_overflow: Ellipsis draw_text +: {color: #xe4f3f4 text_style.font_size: 12}}
                                            slide_state := Info{width: Fit max_lines: 1 draw_text +: {text_style.font_size: 10}}
                                        }
                                        page_bar := Row{
                                            visible: false
                                            page_back := Action{text: "Back"}
                                            page_forward := Action{text: "Forward"}
                                            page_reload := Action{text: "Reload"}
                                            page_url := TextInput{width: Fill height: 32 margin: 0. empty_text: "Address" draw_text.text_style.font_size: 11}
                                            page_go := Action{text: "Go"}
                                        }
                                    }
                                    slide_view := ProjectorView{width: Fill height: Fit}
                                    slide_rest := View{
                                        width: Fill height: Fit flow: Down spacing: 8
                                        slide_fault := RoundedView{
                                            visible: false width: Fill height: Fit padding: Inset{left: 12 right: 12 top: 8 bottom: 8}
                                            draw_bg +: {color: #x4a2326 border_radius: 6.0}
                                            slide_why := Info{max_lines: 5 text_overflow: Ellipsis draw_text +: {color: #xffd9d4 text_style.font_size: 10}}
                                        }
                                        slide_caption := Info{max_lines: 2 text_overflow: Ellipsis}
                                        Tools{
                                            slide_prev := Action{text: "Prev"}
                                            // Wide enough for both of its words.
                                            slide_play := Action{width: 62 padding: 0. text: "Play"}
                                            slide_next := Action{text: "Next"}
                                            slide_replay := Action{text: "Replay"}
                                            slide_clear := Action{text: "Clear"}
                                            slide_source := Action{text: "Source"}
                                            slide_wires := Action{visible: false text: "Wireframe"}
                                            slide_robot := CheckBoxFlat{visible: false text: "Robot speaker"}
                                        }
                                        Tools{
                                            Row{width: Fit Caption{text: "Try"} preset_film := Action{text: "Solar System"}}
                                            preset_rocket := Action{text: "Rocket"}
                                            preset_badge := Action{text: "Duck Badge"}
                                            preset_music := Action{text: "Robot Parade"}
                                            preset_web := Action{text: "Web"}
                                        }
                                        source_box := View{
                                            visible: false width: Fill height: Fit flow: Down spacing: 6
                                            source_text := TextInput{
                                                width: Fill height: 180 margin: 0. is_multiline: true empty_text: "The program of this slide"
                                                draw_text.text_style: theme.font_code{font_size: 10}
                                            }
                                            source_run := Action{text: "Run as a new slide"}
                                        }
                                    }
                                }}
                            }
                            training_replay := View{visible: false width: Fill height: Fit DuckTrainingScrub{}}
                            pad_card := RectView{
                                visible: false width: Fill height: Fit flow: Flow.Right{wrap: true} align: Align{y: 0.5} spacing: 6
                                padding: Inset{left: 18 right: 14 top: 8 bottom: 8} draw_bg.color: #x162025
                                Bind{key.name.text: "Left stick" does.text: "Walk and side-step"}
                                Bind{key.name.text: "Right stick" does.text: "Turn, look up and down"}
                                Bind{key.name.text: "LB + sticks" does.text: "Head: look, tilt, height"}
                                Bind{key.name.text: "L2 / R2" does.text: "Tilt the head"}
                                Bind{key.name.text: "A / Cross" does.text: "Stand, or get up"}
                                Bind{key.name.text: "B / Circle" does.text: "Stop, or sit and stand"}
                                Bind{key.name.text: "X / Square" does.text: "Play the emote"}
                                Bind{key.name.text: "Y / Triangle" does.text: "Hold to talk"}
                                Bind{key.name.text: "RB" does.text: "Quack"}
                                Bind{key.name.text: "D-pad ↑" does.text: "Speed, three gears"}
                                Bind{key.name.text: "D-pad ↓" does.text: "Idle life on and off"}
                                Bind{key.name.text: "D-pad ← →" does.text: "Other emotes"}
                                Bind{key.name.text: "LB + ↑" does.text: "Centre the pose"}
                                Bind{key.name.text: "LB + ←" does.text: "Home lights on and off"}
                                Bind{key.name.text: "LB + →" does.text: "Next lamp colour"}
                                Bind{key.name.text: "Start" does.text: "Relax, stand, reset"}
                                Bind{key.name.text: "Select + Start" does.text: "E-STOP (Home, L3+R3)"}
                            }
                            View{
                                width: Fill height: Fit spacing: 12 align: Align{y: 0.5} padding: Inset{left: 14 right: 8 top: 2 bottom: 2}
                                notice := Info{}
                                View{
                                    width: 172 height: 28 flow: Overlay align: Align{y: 0.5}
                                    pad_open := Action{
                                        width: Fill height: 28 text: "No controller" align: Align{x: 0. y: 0.5} padding: Inset{left: 76 right: 8}
                                        draw_bg +: {color: #x10181c color_hover: #x1a272c color_down: #x0c1215 color_active: #x24393d border_radius: 14.0}
                                        draw_text +: {text_style.font_size: 10}
                                    }
                                    pad_sticks := DuckPadSticks{margin: Inset{left: 10}}
                                }
                            }
                        }
                        RectView{width: 1 height: Fill draw_bg.color: #x394349}
                        training_panel := RectView{visible: false width: Fill{weight: 90 min: 520 max: 760} height: Fill draw_bg.color: #x20292e DuckTrainingPanel{}}
                        live_panel := RectView{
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
                                    Caption{text: "Voice"}
                                    ai_voice := DropDown{width: 170 labels: ["Fable (en-GB)"]}
                                    ai_voice_test := Action{height: 28 text: "Test"}
                                    ai_voice_from := Note{max_lines: 1 text_overflow: Ellipsis}
                                }
                                Row{
                                    Caption{text: "Mind"}
                                    ai_mind := Tabs{segment_padding: 4 options: ["Local AI Hub" "Local Deep" "Embodied Agent" "Omni Voice"]}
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
                                    pose_note := Note{visible: false text: "Head roll, body pose and beak: Sim / MakepadOS only"}
                                    drop_rate := Pose{text: "Lost packets on the servo bus ‰" min: 0 max: 50 step: 1 precision: 0}
                                }
                            }
                        }
                    }
                    Rule{}
                    live_controls := RectView{
                        width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 20
                        padding: Inset{left: 14 right: 14 top: 11 bottom: 11} draw_bg.color: #x1b2529
                        View{
                            width: Fit height: Fit flow: Down spacing: 6
                            Row{width: Fit key_q := Key{text: "Q ↺"} key_w := Key{text: "W ↑"} key_e := Key{text: "E ↻"}}
                            Row{width: Fit key_a := Key{text: "A ←"} key_s := Key{text: "S ↓"} key_d := Key{text: "D →"}}
                            drive_note := Note{visible: false width: Fit text: "Sim / MakepadOS only"}
                        }
                        View{
                            width: Fill height: Fit flow: Down spacing: 6
                            // Groups wrap as wholes, each with its own middle line.
                            Tools{
                                Group{
                                    stand_up := Action{
                                        width: 104 text: "Get Up"
                                        draw_bg +: {color: #x1d7c74 color_focus: #x1d7c74 color_hover: #x26958b color_down: #x166159}
                                        draw_text +: {color: #xffffff color_focus: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 12}}
                                    }
                                    relax := Action{text: "Relax"}
                                }
                                Group{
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
                    web_sheet := DuckRemoteSheet{}
                }
            }
            projector_window := Window{
                create_on_start: false
                window.title: "Elvis Projector"
                window.inner_size: vec2(1120, 700)
                body +: {
                    flow: Down
                    out_view := ProjectorView{width: Fill height: Fill}
                    RectView{
                        width: Fill height: 48 flow: Right align: Align{y: 0.5} spacing: 8 padding: Inset{left: 16 right: 12} draw_bg.color: #x11181c
                        out_title := Caption{max_lines: 1 draw_text +: {color: #xe4f3f4 text_style.font_size: 12}}
                        out_caption := Info{max_lines: 1 text_overflow: Ellipsis}
                        View{width: Fill height: 1}
                        out_prev := Action{text: "Prev"}
                        out_play := Action{width: 62 padding: 0. text: "Play"}
                        out_next := Action{text: "Next"}
                        out_full := Action{text: "Full Screen"}
                        out_dock := Action{text: "Dock Screen"}
                    }
                }
            }
        }
    }
}
