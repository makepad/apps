use crate::App;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let Row = View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}}
    let Page = ScrollYView{visible: false width: Fill height: Fill flow: Down spacing: 10 padding: Inset{left: 12 right: 12 top: 10 bottom: 12}}
    let Caption = Label{width: 64 height: Fit padding: 0. margin: 0. draw_text +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 10}}}
    let Value = Label{width: Fit height: Fit padding: 0. margin: 0. draw_text +: {color: #xe4f3f4 text_style: theme.font_bold{font_size: 11}}}
    let Unit = Value{draw_text +: {color: #x8fa3a8 text_style: theme.font_regular{font_size: 9}}}
    let Pair = View{width: Fit height: 26 flow: Right spacing: 5 align: Align{y: 0.5}}
    let Pill = RoundedView{width: Fit height: 26 flow: Right align: Center padding: Inset{left: 12 right: 12} draw_bg +: {color: #x26343a border_radius: 13.0}}
    let Action = ButtonFlat{
        width: Fill height: 38 margin: 0. padding: Inset{left: 11 right: 11}
        draw_bg +: {color: #x2a373d color_hover: #x35464d color_down: #x1f4d5c border_radius: 5.0}
        draw_text +: {color: #xe4f3f4 text_style.font_size: 11}
    }
    let Tabs = SegmentedControlFlat{
        width: Fill equal_width: true segment_height: 34 segment_padding: 6
        draw_bg +: {color: #x172227 border_color: #x435458 radius: 12.0}
        draw_pill +: {color: #x385452 radius: 10.0}
        draw_text +: {color: #xb8c9ca text_style: theme.font_regular{font_size: 10.5}}
        draw_text_selected +: {color: #xeff7ef text_style: theme.font_bold{font_size: 10.5}}
    }
    let Dial = SliderFlat{
        width: Fill height: 36 min: -25 max: 25 step: 1 precision: 0 default: 0.
        draw_bg +: {handle_color: #x86c5c0 handle_color_hover: #xb3e3d9 handle_color_drag: #xc3f1dc}
        text_input +: {draw_text +: {color: #xdfe8ea}}
    }

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "MicroDuck Remote"
                window.inner_size: vec2(1280, 800)
                pass +: {clear_color: #x151d21}
                body +: {
                    padding: Inset{top: mod.widgets.SAFE_INSET_PAD_TOP right: mod.widgets.SAFE_INSET_PAD_RIGHT bottom: mod.widgets.SAFE_INSET_PAD_BOTTOM left: mod.widgets.SAFE_INSET_PAD_LEFT}
                    deck := RemoteDeck{
                        strip := View{
                            flow: Flow.Right{wrap: true} align: Align{y: 0.5} spacing: 14 padding: Inset{left: 12 right: 4 top: 8 bottom: 6}
                            Pill{link_word := Value{text: "Reconnecting"}}
                            Pill{mode := Value{text: "–"}}
                            Pair{Unit{text: "Battery"} battery := Value{text: "–"} volts := Value{text: "–"}}
                            Pair{Unit{text: "Servos"} hottest := Value{text: "–"}}
                        }
                        estop_box := View{
                            estop := Action{
                                height: Fill text: "E-STOP"
                                draw_bg +: {color: #xb52a2a color_hover: #xd13838 color_down: #x8a1f1f}
                                draw_text +: {color: #xffffff color_hover: #xffffff text_style: theme.font_bold{font_size: 13}}
                            }
                        }
                        camera_box := View{camera := RemoteCamera{}}
                        tabs_box := View{align: Align{y: 0.5} tabs := Tabs{options: ["View" "Drive" "Moods" "Voice" "World" "Servos"]}}
                        left_box := View{left_stick := RemoteStick{}}
                        right_box := View{right_stick := RemoteStick{}}
                        gear_box := View{align: Align{y: 0.5} gear := Tabs{options: ["Slow" "Normal" "Fast"]}}
                        head_box := View{align: Align{y: 0.5} right_does := Tabs{options: ["Turn" "Head"]}}
                        panel := RoundedView{
                            flow: Overlay draw_bg +: {color: #x20292e border_radius: 5.0}
                            page_drive := Page{
                                stances := RemoteChips{columns: 4 words: ["Stand" "Sit" "Relax" "Wake"]}
                                Row{Caption{text: "Idle"} idle := Tabs{options: ["Head" "Full" "Still"]}}
                                Row{roll := Dial{text: "Head roll °"} center_head := Action{width: 108 text: "Center head"}}
                            }
                            page_moods := Page{
                                emotes := RemoteChips{columns: 3 words: ["Quack" "Wave" "Happy" "Curious" "Nod" "Shake"]}
                                Row{Caption{text: "Headlight"} lamp := Tabs{options: ["Off" "White" "Amber" "Blue"]}}
                                beak := Dial{min: 0 max: 100 text: "Beak open %"}
                            }
                            page_voice := Page{
                                phrases := RemoteChips{words: ["Hello!" "I'm Elvis" "Follow me" "Thank you" "Yes" "No" "Look at that!" "Good night"]}
                                words := TextInput{width: Fill height: 38 margin: 0. empty_text: "Say something, or ask Elvis" draw_text.text_style.font_size: 12}
                                Row{say := Action{text: "Say"} ask := Action{text: "Ask Elvis" draw_bg +: {color: #x1d7c74 color_hover: #x26958b}}}
                                answer := Label{width: Fill height: Fit padding: 0. margin: 0. text: "What Elvis answers is shown here." draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 11}}}
                            }
                            page_world := Page{
                                floor := RemoteFloor{}
                                Unit{text: "Tap the map to send the duck there."}
                                home_all := RemoteChips{columns: 2 words: ["All lights on" "All lights off"]}
                                rooms := RemoteChips{}
                                scenes := RemoteChips{}
                                no_home := Unit{text: "No lights are connected to the Duck app."}
                            }
                            page_servos := Page{servos := RemoteServos{}}
                        }
                    }
                }
            }
        }
    }
}
