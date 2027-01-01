//! The home's page: its scenes and lights, the places that have a name, and whom the duck knows.
//!
//! It shows what it is given and tells what was pressed; [`crate::App`] does it.
use crate::ai::room::Place;
use crate::home::{Backend, HomeView};
use crate::people::Known;
use makepad_widgets::*;
use std::fmt::Write;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.DuckHomeBase = #(DuckHome::register_widget(vm))
    let Row = View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}}
    let Stack = View{width: Fill height: Fit flow: Down spacing: 8}
    let Info = Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 10.5}}}
    let Name = Info{max_lines: 1 text_overflow: Ellipsis draw_text.text_style.font_size: 11}
    let Caption = Label{width: Fill height: Fit padding: 0. margin: 0. draw_text +: {color: #x95bcb9 text_style: theme.font_bold{font_size: 10}}}
    let Action = ButtonFlat{
        width: Fit height: 28 margin: 0. padding: Inset{left: 11 right: 11}
        draw_bg +: {color_active: #x1d7c74}
        draw_text +: {color_active: #xffffff text_style.font_size: 10.5}
    }
    let Switch = ToggleFlat{width: 34 height: 22 margin: 0. padding: 0. text: "" align: Align{y: 0.5} draw_bg +: {size: 20 pill_aspect: 1.7 border_size: 0 border_radius: 5 knob_inset: 2 color_active: #x1d7c74}}
    let Level = SliderFlat{
        width: Fill height: 26 min: 0 max: 100 step: 1 precision: 0 default: 100. text: ""
        draw_bg +: {handle_color: #x86c5c0 handle_color_hover: #xb3e3d9 handle_color_drag: #xc3f1dc}
        text_input +: {draw_text +: {color: #xdfe8ea}}
    }
    // One of the colours to choose from.
    let Swatch = ButtonFlat{width: 20 height: 20 margin: 0. padding: 0. text: "" draw_bg +: {border_radius: 10 border_size: 0}}
    let Card = RoundedView{width: Fill height: Fit flow: Down spacing: 6 padding: 10 draw_bg +: {color: #x1a2329 border_radius: 9.0}}
    let Field = TextInput{width: Fill height: 28 margin: 0. draw_text.text_style.font_size: 10.5}

    mod.widgets.DuckHome = set_type_default() do mod.widgets.DuckHomeBase{
        width: Fill height: Fit flow: Down spacing: 12
        Stack{
            Caption{text: "Scenes"}
            View{
                width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6 align: Align{y: 0.5}
                morning := Action{text: "Morning"}
                cozy := Action{text: "Cozy"}
                movie := Action{text: "Movie Night"}
                party := Action{text: "Party"}
                all_off := Action{text: "All Off"}
            }
        }
        Stack{
            Caption{text: "Lights"}
            no_lights := Info{text: "No lights yet. Switch on the Art-Net rig or pair a Hue bridge below."}
            lights := FlatList{
                width: Fill height: Fit flow: Down spacing: 6
                Room := Row{
                    margin: Inset{top: 4}
                    name := Name{draw_text +: {color: #xf5f5e9}}
                    on := Action{height: 24 text: "On"}
                    off := Action{height: 24 text: "Off"}
                }
                Light := Card{
                    Row{
                        name := Name{}
                        colors := View{
                            width: Fit height: Fit flow: Right spacing: 5 align: Align{y: 0.5}
                            warm := Swatch{draw_bg +: {color: #xffb46b color_hover: #xffc890}}
                            white := Swatch{draw_bg +: {color: #xf2f4ff color_hover: #xffffff}}
                            red := Swatch{draw_bg +: {color: #xe5352c color_hover: #xff5a50}}
                            green := Swatch{draw_bg +: {color: #x2fc45a color_hover: #x5fe085}}
                            blue := Swatch{draw_bg +: {color: #x2f6df0 color_hover: #x6596ff}}
                            purple := Swatch{draw_bg +: {color: #xa03ff0 color_hover: #xbe74ff}}
                        }
                        on := Switch{}
                    }
                    level := Level{}
                }
            }
        }
        Stack{
            Caption{text: "Connections"}
            Card{
                Row{artnet_name := Name{text: "Art-Net rig"} artnet := Switch{}}
                artnet_status := Info{max_lines: 2 text_overflow: Ellipsis}
            }
            Card{
                Row{Name{text: "Philips Hue"} hue := Switch{}}
                hue_status := Info{max_lines: 2 text_overflow: Ellipsis}
                Row{
                    hue_address := Field{empty_text: "The bridge's address"}
                    pair := Action{text: "Pair Hue Bridge"}
                }
            }
        }
        Stack{
            Caption{text: "Named places"}
            Row{
                place_name := Field{empty_text: "A name, such as desk"}
                save_place := Action{text: "Save place"}
            }
            no_places := Info{text: "Walk the duck somewhere and give the place a name. Then say \"Hey Elvis, go to the desk!\""}
            places := FlatList{
                width: Fill height: Fit flow: Down spacing: 6
                Place := Row{
                    name := Name{}
                    go := Action{height: 24 text: "Go there"}
                    forget := Action{height: 24 text: "Forget"}
                }
            }
        }
        Stack{
            Caption{text: "People"}
            no_people := Info{text: "Say \"Hey Elvis, my name is …\" and it remembers your face and voice. They stay on this computer."}
            people := FlatList{
                width: Fill height: Fit flow: Down spacing: 6
                Person := Row{
                    name := Name{}
                    by := Info{width: Fit draw_text +: {color: #x8fa3a8}}
                    forget := Action{height: 24 text: "Forget"}
                }
            }
        }
    }
}

const SCENES: [(&[LiveId], &str); 5] = [(ids!(morning), "Morning"), (ids!(cozy), "Cozy"), (ids!(movie), "Movie Night"), (ids!(party), "Party"), (ids!(all_off), "All Off")];
const BACKENDS: [(&[LiveId], &[LiveId], Backend); 2] = [(ids!(artnet), ids!(artnet_status), Backend::ArtNet), (ids!(hue), ids!(hue_status), Backend::Hue)];
const COLORS: [(&[LiveId], [u8; 3]); 6] = [
    (ids!(warm), [255, 170, 87]),
    (ids!(white), [242, 244, 255]),
    (ids!(red), [255, 30, 20]),
    (ids!(green), [30, 220, 70]),
    (ids!(blue), [30, 90, 255]),
    (ids!(purple), [160, 40, 255]),
];

/// What was pressed.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DuckHomeAction {
    #[default]
    None,
    Scene(&'static str),
    /// All lights of a room.
    Room(String, bool),
    /// One light, by its number: whether it is on, its level from 0 to 1, or its colour.
    Switch(String, bool),
    Level(String, f32),
    Color(String, [u8; 3]),
    Enable(Backend, bool),
    Address(String),
    /// With the address typed so far.
    Pair(String),
    SavePlace(String),
    GoTo(String),
    ForgetPlace(String),
    ForgetPerson(String),
}

/// Which line of a list a widget shows, by what the action names it.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Room(String),
    Light(String),
    Place(String),
    Person(String),
}

#[derive(Script, ScriptHook, Widget)]
pub struct DuckHome {
    #[deref] view: View,
    #[rust] lines: Vec<(Line, WidgetRef)>,
    /// The bridge's address as it was shown last: what is typed meanwhile stays.
    #[rust] address: String,
    #[rust] words: String,
}

impl DuckHome {
    /// Shows it so. Every setter skips a value that it already shows; new lines are laid out anew.
    pub fn show<'a>(&mut self, cx: &mut Cx, home: Option<&HomeView>, places: impl Iterator<Item = &'a Place>, people: &[Known]) {
        let mut lines = Vec::with_capacity(self.lines.len());
        self.show_lights(cx, home, &mut lines);
        let is_empty = self.fill(cx, ids!(places), id!(Place), places, &mut lines, |view, cx, place, item| {
            view.words.clear();
            view.words.push_str(&place.name);
            if !place.is_sure {
                view.words.push_str("  ·  the robot was away since");
            }
            item.label(cx, ids!(name)).set_text(cx, &view.words);
            item.button(cx, ids!(go)).set_enabled(cx, place.is_sure);
            Line::Place(place.name.clone())
        });
        self.view.widget(cx, ids!(no_places)).set_visible(cx, is_empty);
        let is_empty = self.fill(cx, ids!(people), id!(Person), people.iter(), &mut lines, |_, cx, person, item| {
            item.label(cx, ids!(name)).set_text(cx, &person.name);
            item.label(cx, ids!(by)).set_text(cx, match (person.faces > 0, person.voices > 0) {
                (true, true) => "face and voice",
                (true, false) => "face",
                _ => "voice",
            });
            Line::Person(person.name.clone())
        });
        self.view.widget(cx, ids!(no_people)).set_visible(cx, is_empty);
        let is_same = self.lines.len() == lines.len() && self.lines.iter().zip(&lines).all(|((a, _), (b, _))| a == b);
        self.lines = lines;
        if !is_same {
            self.view.redraw(cx);
        }
    }

    fn show_lights(&mut self, cx: &mut Cx, home: Option<&HomeView>, lines: &mut Vec<(Line, WidgetRef)>) {
        let list = self.view.flat_list(cx, ids!(lights));
        let Some(mut list) = list.borrow_mut() else { return };
        if let Some(home) = home {
            for (toggle, status, backend) in BACKENDS {
                let Some(shown) = home.backends.iter().find(|view| view.backend == backend) else { continue };
                self.view.check_box(cx, toggle).set_active(cx, shown.enabled, Animate::No);
                self.view.label(cx, status).set_text(cx, if shown.enabled || !shown.status.is_empty() { &shown.status } else { "Off: nothing is sent." });
            }
            if self.address != home.hue_address {
                self.address.clone_from(&home.hue_address);
                self.view.text_input(cx, ids!(hue_address)).set_text(cx, &home.hue_address);
            }
            let pair = self.view.button(cx, ids!(pair));
            pair.set_text(cx, if home.is_pairing { "Press its button…" } else { "Pair Hue Bridge" });
            pair.set_enabled(cx, !home.is_pairing);
            let is_shown = |i: &usize| home.is_enabled(home.devices[*i].backend);
            let homeless: Vec<usize> = (0..home.devices.len()).filter(|i| home.devices[*i].room.is_empty()).collect();
            let rooms = home.rooms.iter().map(|room| (Some(room.name.as_str()), &room.devices)).chain(std::iter::once((None, &homeless)));
            for (room, devices) in rooms {
                if !devices.iter().any(is_shown) {
                    continue;
                }
                if let Some((name, item)) = room.and_then(|name| Some((name, list.item(cx, LiveId::from_str(name), id!(Room))?))) {
                    item.label(cx, ids!(name)).set_text(cx, name);
                    lines.push((Line::Room(name.into()), item));
                }
                for i in devices.iter().copied().filter(is_shown) {
                    let device = &home.devices[i];
                    let Some(item) = list.item(cx, LiveId::from_str(&device.id), id!(Light)) else { continue };
                    self.words.clear();
                    let _ = write!(self.words, "{}  ·  {}", device.name, device.backend.name());
                    item.label(cx, ids!(name)).set_text(cx, &self.words);
                    item.check_box(cx, ids!(on)).set_active(cx, device.is_on, Animate::No);
                    item.view(cx, ids!(colors)).set_visible(cx, device.kind.has_color());
                    let level = item.slider(cx, ids!(level));
                    level.set_visible(cx, device.kind.has_level());
                    if !level.has_text_focus(cx) {
                        level.set_value(cx, f64::from(device.level * 100.).round());
                    }
                    lines.push((Line::Light(device.id.clone()), item));
                }
            }
        }
        list.items.retain_visible();
        self.view.widget(cx, ids!(no_lights)).set_visible(cx, lines.is_empty());
    }

    /// Fills one list. Returns whether it stays empty.
    fn fill<T>(&mut self, cx: &mut Cx, list: &[LiveId], template: LiveId, things: impl Iterator<Item = T>, lines: &mut Vec<(Line, WidgetRef)>, bind: impl Fn(&mut Self, &mut Cx, T, &WidgetRef) -> Line) -> bool {
        let list = self.view.flat_list(cx, list);
        let Some(mut list) = list.borrow_mut() else { return true };
        let before = lines.len();
        for (i, thing) in things.enumerate() {
            let Some(item) = list.item(cx, LiveId(i as u64 + 1), template) else { continue };
            let line = bind(self, cx, thing, &item);
            lines.push((line, item));
        }
        list.items.retain_visible();
        lines.len() == before
    }

    fn pressed(&self, cx: &mut Cx, actions: &Actions) -> Option<DuckHomeAction> {
        use DuckHomeAction::*;
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.view.button(cx, id).clicked(actions);
        if let Some((_, scene)) = SCENES.iter().find(|(id, _)| clicked(cx, id)) {
            return Some(Scene(scene));
        }
        for (toggle, _, backend) in BACKENDS {
            if let Some(on) = self.view.check_box(cx, toggle).changed(actions) {
                return Some(Enable(backend, on));
            }
        }
        let address = self.view.text_input(cx, ids!(hue_address));
        if clicked(cx, ids!(pair)) {
            return Some(Pair(address.text().trim().into()));
        }
        if let Some((text, _)) = address.returned(actions) {
            return Some(Address(text.trim().into()));
        }
        let place = self.view.text_input(cx, ids!(place_name));
        if clicked(cx, ids!(save_place)) || place.returned(actions).is_some() {
            let name = place.text().trim().to_string();
            place.set_text(cx, "");
            return Some(SavePlace(name));
        }
        self.lines.iter().find_map(|(line, item)| {
            let clicked = |cx: &mut Cx, id: &[LiveId]| item.button(cx, id).clicked(actions);
            match line {
                Line::Room(name) if clicked(cx, ids!(on)) => Some(Room(name.clone(), true)),
                Line::Room(name) if clicked(cx, ids!(off)) => Some(Room(name.clone(), false)),
                Line::Light(id) => {
                    if let Some(on) = item.check_box(cx, ids!(on)).changed(actions) {
                        return Some(Switch(id.clone(), on));
                    }
                    if let Some(level) = item.slider(cx, ids!(level)).slided(actions) {
                        return Some(Level(id.clone(), (level / 100.) as f32));
                    }
                    COLORS.iter().find(|(swatch, _)| clicked(cx, swatch)).map(|(_, rgb)| Color(id.clone(), *rgb))
                }
                Line::Place(name) if clicked(cx, ids!(go)) => Some(GoTo(name.clone())),
                Line::Place(name) if clicked(cx, ids!(forget)) => Some(ForgetPlace(name.clone())),
                Line::Person(name) if clicked(cx, ids!(forget)) => Some(ForgetPerson(name.clone())),
                _ => Option::None,
            }
        })
    }
}

impl Widget for DuckHome {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            if let Some(action) = self.pressed(cx, actions) {
                cx.widget_action(self.widget_uid(), action);
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let [lights, places, people] = [ids!(lights), ids!(places), ids!(people)].map(|id| self.view.flat_list(cx, id).widget_uid());
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let list = step.widget_uid();
            for (line, item) in &self.lines {
                let of = match line {
                    Line::Room(_) | Line::Light(_) => lights,
                    Line::Place(_) => places,
                    Line::Person(_) => people,
                };
                if of == list {
                    item.draw_all(cx, scope);
                }
            }
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::room::Places;
    use crate::home::Room;
    use crate::home::{DeviceKind, HomeDevice};
    use crate::types::DuckSource;

    #[test]
    fn the_page_shows_what_there_is_and_nothing_that_is_switched_off() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            let value = script_eval!(vm, {use mod.widgets.* DuckHome{}});
            let root = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            root
        });
        let mut page = root.borrow_mut::<DuckHome>().unwrap();
        let mut home = crate::home::view_for_tests();
        let device = |id: &str, backend, kind| HomeDevice { id: id.into(), name: id.into(), room: "Den".into(), kind, is_on: true, level: 0.4, color: None, backend };
        home.devices = vec![device("hue:1", Backend::Hue, DeviceKind::Color), device("hue:2", Backend::Hue, DeviceKind::Switch), device("artnet:1", Backend::ArtNet, DeviceKind::Dimmer)];
        home.rooms = vec![Room { name: "Den".into(), devices: vec![0, 1, 2] }];
        let mut places = Places::default();
        places.set("desk", [1., 0.], DuckSource::Sim).unwrap();
        let known = [Known { name: "Mia".into(), faces: 1, voices: 0 }];
        page.show(&mut cx, Some(&home), places.of(DuckSource::Sim), &known);
        assert_eq!(page.lines.iter().map(|(line, _)| line.clone()).collect::<Vec<_>>(), [Line::Place("desk".into()), Line::Person("Mia".into())]);
        assert!(page.view.widget(&cx, ids!(no_lights)).visible() && !page.view.widget(&cx, ids!(no_people)).visible());
        home.backends.iter_mut().for_each(|view| view.enabled = view.backend == Backend::Hue);
        page.show(&mut cx, Some(&home), places.of(DuckSource::LiveLink), &[]);
        assert_eq!(page.lines.iter().map(|(line, _)| line.clone()).collect::<Vec<_>>(), [Line::Room("Den".into()), Line::Light("hue:1".into()), Line::Light("hue:2".into())]);
        let (_, light) = &page.lines[1];
        assert_eq!((light.slider(&cx, ids!(level)).value(), light.check_box(&cx, ids!(on)).active(&cx)), (Some(40.), true));
        let (_, switch) = &page.lines[2];
        assert!(!switch.widget(&cx, ids!(level)).visible() && !switch.widget(&cx, ids!(colors)).visible(), "it has neither");
    }
}
