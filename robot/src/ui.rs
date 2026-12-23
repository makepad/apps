use makepad_widgets::*;
use crate::App;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let Row = View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}}
    let Column = View{width: Fill height: Fit flow: Down spacing: 10}
    let Rule = RectView{width: Fill height: 1 draw_bg.color: #x364047}
    let Info = Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 11}}}
    let Caption = Label{height: Fit padding: 0. margin: 0. draw_text +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 10}}}
    let Action = ButtonFlat{
        width: Fill height: 34 margin: 0. padding: Inset{left: 8 right: 8}
        draw_bg +: {color_active: #x1d7c74}
        draw_text +: {color_active: #xffffff text_style.font_size: 11}
    }
    let Choice = DropDown{width: Fill height: 34 margin: 0.}
    let Tabs = SegmentedControlFlat{
        segment_height: 32 segment_padding: 10
        draw_bg +: {color: #x172227 border_color: #x435458 radius: 14.0}
        draw_pill +: {color: #x385452 radius: 12.0}
        draw_text +: {color: #xb8c9ca text_style: theme.font_regular{font_size: 11}}
        draw_text_selected +: {color: #xeff7ef text_style: theme.font_bold{font_size: 11}}
    }
    let Joint = SliderFlat{
        width: Fill height: 34 min: -360 max: 360 step: 0.1 precision: 1
        draw_bg +: {handle_color: #x86c5c0 handle_color_hover: #xb3e3d9 handle_color_drag: #xc3f1dc}
        text_input +: {draw_text +: {color: #xdfe8ea}}
    }
    let PoseCard = RoundedView{
        width: Fill height: 50 flow: Right spacing: 6 align: Align{y: 0.5}
        padding: Inset{left: 10 right: 8}
        draw_bg +: {color: #x1a2328 border_color: #x36454d border_size: 1.0 border_radius: 6.0}
        badge := RoundedView{
            width: 26 height: 26 align: Center
            draw_bg +: {color: #x36454d border_radius: 6.0}
            number := Label{width: Fit height: Fit padding: 0. margin: 0. draw_text +: {color: #xf0f4f0 text_style: theme.font_bold{font_size: 11}}}
        }
        words := View{
            width: Fill height: Fit flow: Down spacing: 4
            title := Label{height: Fit padding: 0. margin: 0. draw_text +: {color: #xf0f4f0 text_style: theme.font_bold{font_size: 11}}}
            summary := Label{height: Fit padding: 0. margin: 0. text: "Not set" draw_text +: {color: #x9fb0b5 text_style: theme.font_regular{font_size: 10}}}
        }
        set_pose := Action{width: 46 height: 30 text: "Set"}
        go := Action{width: 42 height: 30 text: "Go"}
        clear := Action{width: 28 height: 30 padding: 0. text: "×"}
    }

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "Robot · UFACTORY 850"
                window.inner_size: vec2(1170, 766)
                body +: {
                    flow: Down
                    RectView{
                        width: Fill height: 52 flow: Right align: Align{y: 0.5} spacing: 10
                        padding: Inset{left: 18 right: 14} draw_bg.color: #x1b2529
                        Label{text: "Robot" draw_text +: {color: #xf5f5e9 text_style: theme.font_bold{font_size: 17}}}
                        Caption{text: "UF850"}
                        RoundedView{
                            width: Fit height: 26 align: Align{y: 0.5} padding: Inset{left: 12 right: 12}
                            draw_bg +: {color: #x10181c border_radius: 13.0}
                            status_pill := Label{height: Fit padding: 0. margin: 0. text: "Offline" draw_text +: {text_style: theme.font_bold{font_size: 10.5}}}
                        }
                        View{width: Fill height: 1}
                        host := TextInput{width: 150 height: 34 margin: 0. empty_text: "Controller IP" draw_text.text_style.font_size: 11}
                        connect := Action{width: 100 text: "Connect"}
                        stop := Action{
                            visible: false width: 92 text: "STOP"
                            draw_bg +: {color: #xb52a2a color_hover: #xd13838 color_down: #x8a1f1f}
                            draw_text +: {color: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 12}}
                        }
                    }
                    Rule{}
                    View{
                        width: Fill height: Fill flow: Right
                        RectView{
                            width: Fill height: Fill flow: Down draw_bg.color: #x1a2329
                            View{
                                width: Fill height: 48 flow: Right align: Align{y: 0.5} padding: Inset{left: 18 right: 14}
                                Caption{text: "Drag to orbit  ·  Scroll to zoom  ·  Shift-drag to pan"}
                                View{width: Fill height: 1}
                                camera_tabs := Tabs{options: ["Studio" "Front" "Top"]}
                            }
                            scene := RobotScene{width: Fill height: Fill}
                            problem_bar := RectView{
                                visible: false width: Fill height: Fit padding: Inset{left: 18 right: 18 top: 8 bottom: 8} draw_bg.color: #x43282a
                                problem := Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #xffc9bd text_style: theme.font_regular{font_size: 11}}}
                            }
                            View{
                                width: Fill height: 40 flow: Right align: Align{y: 0.5} padding: Inset{left: 18 right: 18} spacing: 18
                                tcp := Info{width: 230}
                                joints := Info{}
                            }
                        }
                        RectView{width: 1 height: Fill draw_bg.color: #x394349}
                        RectView{
                            width: 340 height: Fill flow: Down padding: 14 spacing: 12 draw_bg.color: #x20292e
                            tabs := Tabs{options: ["Poses" "Joints"]}
                            ScrollYView{
                                width: Fill height: Fill flow: Down
                                poses_page := Column{
                                    Row{
                                        free_drive := Action{text: "Free-drive"}
                                        lock := Action{text: "Lock"}
                                        power_off := Action{width: 62 text: "Off"}
                                    }
                                    RoundedView{
                                        width: Fill height: 52 align: Align{y: 0.5} padding: Inset{left: 12 right: 12}
                                        draw_bg +: {color: #x1a3a3a border_radius: 6.0}
                                        guide := Info{draw_text.color: #xdcefeb}
                                    }
                                    Column{
                                        spacing: 6
                                        pose1 := PoseCard{badge.number.text: "1" words.title.text: "Pose 1"}
                                        pose2 := PoseCard{badge.number.text: "2" words.title.text: "Pose 2"}
                                        pose3 := PoseCard{visible: false badge.number.text: "3" words.title.text: "Pose 3"}
                                        pose4 := PoseCard{visible: false badge.number.text: "4" words.title.text: "Pose 4"}
                                        pose5 := PoseCard{visible: false badge.number.text: "5" words.title.text: "Pose 5"}
                                        pose6 := PoseCard{visible: false badge.number.text: "6" words.title.text: "Pose 6"}
                                    }
                                    Row{
                                        add_pose := Action{height: 30 text: "+ Add Pose"}
                                        clear_all := Action{height: 30 text: "Clear all"}
                                    }
                                    play_loop := Action{
                                        height: 44 text: "▶ Play Loop"
                                        draw_bg +: {color: #x1d7c74 color_hover: #x25998f color_down: #x16615b}
                                        draw_text +: {color: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 13}}
                                    }
                                    play_stop := Action{
                                        visible: false height: 44 text: "■ Stop"
                                        draw_bg +: {color: #xb52a2a color_hover: #xd13838 color_down: #x8a1f1f}
                                        draw_text +: {color: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 13}}
                                    }
                                    Row{
                                        play_once := Action{text: "Play Once"}
                                        Caption{text: "Speed"}
                                        speed := Choice{width: 86 labels: ["10°/s" "30°/s" "60°/s" "120°/s" "180°/s"] selected_item: 4}
                                    }
                                    Row{
                                        Caption{text: "Flange button"}
                                        flange_mode := Choice{labels: ["Teach A-B & Loop" "Hold to move" "Off"]}
                                    }
                                }
                                joints_page := Column{
                                    visible: false
                                    preset := Choice{labels: ["Studio" "Extended" "Folded" "Custom"]}
                                    joint1 := Joint{text: "J1 · Base"}
                                    joint2 := Joint{text: "J2 · Shoulder" min: -132 max: 132}
                                    joint3 := Joint{text: "J3 · Elbow" min: -242 max: 3.5}
                                    joint4 := Joint{text: "J4 · Wrist roll"}
                                    joint5 := Joint{text: "J5 · Wrist pitch" min: -124 max: 124}
                                    joint6 := Joint{text: "J6 · Flange"}
                                    arm_only := Column{
                                        visible: false
                                        move_hint := Info{}
                                        Row{
                                            sync := Action{text: "Sync from Arm"}
                                            move_to := Action{text: "Move to Pose"}
                                        }
                                        Rule{}
                                        limits := Info{}
                                        slow := Action{text: "Apply slow limits (10 mm/s · 2°/s)"}
                                    }
                                }
                            }
                            Rule{}
                            RobotCameraView{}
                        }
                    }
                }
            }
        }
    }
}
