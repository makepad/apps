//! The projector's page in the main window and its window of its own: their buttons, and which of the two
//! has the web page.
use super::presets::Preset;
use super::sink::NullSink;
use super::synth::MusicOut;
use super::view::{ProjectorView, Show, Speaker};
use super::{web, Made, ProjectorContent};
use makepad_widgets::*;
use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;

/// The buttons of [`Preset::ALL`].
const PRESETS: [&[LiveId]; Preset::ALL.len()] = [ids!(preset_film), ids!(preset_rocket), ids!(preset_badge), ids!(preset_music), ids!(preset_web)];
/// The same button in the main window and in the projector's own.
const PREV: [&[LiveId]; 2] = [ids!(slide_prev), ids!(out_prev)];
const PLAY: [&[LiveId]; 2] = [ids!(slide_play), ids!(out_play)];
const NEXT: [&[LiveId]; 2] = [ids!(slide_next), ids!(out_next)];
/// In a narrower middle of the main window there is room for the duck or for its projector.
const BOTH_WIDTH: f64 = 620.;

/// What the middle of the main window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Middle {
    #[default]
    Duck,
    Both,
    Projector,
}

impl Middle {
    const ALL: [Self; 3] = [Self::Duck, Self::Both, Self::Projector];

    /// Whether the duck and the projector are seen, in so much room.
    fn parts(self, width: f64) -> (bool, bool) {
        (self == Self::Duck || self == Self::Both && width >= BOTH_WIDTH, self != Self::Duck)
    }
}

/// The web page that is open, and where.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    slide: u64,
    /// In the projector's own window.
    out: bool,
    /// What was asked for, and whether somebody typed it.
    url: String,
    typed: bool,
}

pub struct Panel {
    pub show: Rc<RefCell<Show>>,
    middle: Middle,
    /// The projector's own window is there.
    out: bool,
    open: Option<Open>,
    /// Tunes go to the robot's loudspeaker.
    to_robot: bool,
    /// The program is shown, and the order that it is of.
    reads: bool,
    read: u64,
    words: String,
}

impl Panel {
    pub fn new() -> (Self, MusicOut) {
        let (show, out) = Show::new();
        // The robot's own projector takes this place once there is one.
        show.borrow_mut().projector.attach(Box::new(NullSink));
        (Self { show, middle: Middle::Duck, out: false, open: None, to_robot: false, reads: false, read: 0, words: String::new() }, out)
    }

    pub fn start(&self, cx: &mut Cx, ui: &WidgetRef) {
        for out in [false, true] {
            self.view(cx, ui, out, |_, view| view.set_show(self.show.clone()));
        }
    }

    fn view<R>(&self, cx: &mut Cx, ui: &WidgetRef, out: bool, with: impl FnOnce(&mut Cx, &mut ProjectorView) -> R) -> Option<R> {
        let widget = ui.widget(cx, if out { ids!(out_view) } else { ids!(slide_view) });
        let mut view = widget.borrow_mut::<ProjectorView>()?;
        Some(with(cx, &mut view))
    }

    /// Shows a slide, and the projector if nobody sees it. Returns the number of the order.
    pub fn project(&mut self, cx: &mut Cx, ui: &WidgetRef, content: ProjectorContent) -> u64 {
        if self.middle == Middle::Duck && !self.out {
            self.look_at(cx, ui, Middle::Both);
        }
        self.show.borrow_mut().projector.show(content)
    }

    fn look_at(&mut self, cx: &mut Cx, ui: &WidgetRef, middle: Middle) {
        self.middle = middle;
        ui.segmented_control(cx, ids!(middle)).set_selected(cx, middle as usize);
    }

    /// Takes the music off, as for an emergency stop.
    pub fn silence(&mut self) {
        let mut show = self.show.borrow_mut();
        if show.slide().is_some_and(|slide| matches!(slide.made, Made::Music(_))) {
            show.projector.head.plays = false;
        }
    }

    pub fn pop_out(&mut self, cx: &mut Cx, ui: &WidgetRef, out: bool) {
        if self.out == out {
            return;
        }
        self.out = out;
        let window = ui.window(cx, ids!(projector_window));
        if out { window.show(cx) } else { window.set_visible(cx, false) }
        self.redraw(cx, ui);
    }

    pub fn is_out(&self) -> bool {
        self.out
    }

    fn redraw(&self, cx: &mut Cx, ui: &WidgetRef) {
        if self.middle != Middle::Duck {
            ui.widget(cx, ids!(slide_view)).redraw(cx);
        }
        if self.out {
            ui.widget(cx, ids!(out_view)).redraw(cx);
        }
    }

    /// Goes on by a frame; `robot` and `send` as for [`Show::advance`].
    pub fn advance(&mut self, cx: &mut Cx, ui: &WidgetRef, now: f64, robot: Option<u32>, send: impl FnOnce(&[i16]) -> usize) {
        if self.show.borrow_mut().advance(cx, now, robot, send) {
            self.redraw(cx, ui);
        }
        self.place_page(cx, ui);
    }

    /// Opens the slide's page in the one view that shows it, and closes the one before.
    fn place_page(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        let is_there = {
            let show = self.show.borrow();
            let page = show.slide().filter(|slide| matches!(slide.made, Made::Page(_)));
            match (&self.open, page) {
                (None, None) => true,
                (Some(open), Some(slide)) => (open.slide, open.out) == (slide.id, self.out),
                _ => false,
            }
        };
        if is_there {
            return;
        }
        let was = self.open.take();
        let mut at = String::new();
        if let Some(was) = &was {
            self.view(cx, ui, was.out, |cx, view| {
                at = view.page().state().url;
                view.page().close(cx);
                view.hold_page(cx, false);
            });
        }
        let show = self.show.clone();
        let show = show.borrow();
        let Some(slide) = show.slide() else { return };
        let Made::Page(url) = &slide.made else { return };
        let typed = matches!(slide.content, ProjectorContent::Web { typed: true, .. });
        // From one window into the other it goes on where it was.
        let goes_on = was.is_some_and(|was| was.slide == slide.id) && !at.is_empty() && web::may_follow(url, typed, &at);
        let to = if goes_on { &at } else { url };
        self.view(cx, ui, self.out, |cx, view| {
            view.hold_page(cx, true);
            view.page().set_url(cx, to);
        });
        self.open = Some(Open { slide: slide.id, out: self.out, url: url.clone(), typed });
    }

    /// Ends the slide where its page breaks off or leads to a place that it may not show.
    fn watch_page(&mut self, cx: &mut Cx, ui: &WidgetRef, actions: &Actions) {
        let Some(open) = &self.open else { return };
        let Some(page) = self.view(cx, ui, open.out, |_, view| view.page().widget_uid()) else { return };
        for action in actions.filter_widget_actions(page) {
            let why = match action.cast() {
                WebViewAction::Url(url) if !url.is_empty() && !web::may_follow(&open.url, open.typed, &url) => "The page led to an address that is not public, so it was closed.".into(),
                WebViewAction::Crashed(why) => format!("The page broke off: {why}"),
                _ => continue,
            };
            self.show.borrow_mut().projector.withdraw(open.slide, why);
            break;
        }
        self.place_page(cx, ui);
    }

    pub fn handle_actions(&mut self, cx: &mut Cx, ui: &WidgetRef, actions: &Actions) {
        self.watch_page(cx, ui, actions);
        let clicked = |cx: &mut Cx, id: &[LiveId]| ui.button(cx, id).clicked(actions);
        let either = |cx: &mut Cx, both: [&[LiveId]; 2]| both.iter().any(|id| clicked(cx, id));
        let show = self.show.clone();
        if let Some(i) = ui.segmented_control(cx, ids!(middle)).selected(actions) {
            self.middle = Middle::ALL[i.min(2)];
        }
        if let Some(to_robot) = ui.check_box(cx, ids!(slide_robot)).changed(actions) {
            self.to_robot = to_robot;
            // The tune on the screen goes over to the other loudspeaker.
            let other = match show.borrow().projector.asked() {
                Some(ProjectorContent::Synth { title, splash_score, caption, .. }) => Some(ProjectorContent::Synth { title: title.clone(), splash_score: splash_score.clone(), caption: caption.clone(), to_robot }),
                _ => None,
            };
            if let Some(other) = other {
                show.borrow_mut().projector.show(other);
            }
        }
        if clicked(cx, ids!(pop_out)) {
            self.pop_out(cx, ui, !self.out);
        } else if clicked(cx, ids!(out_dock)) {
            self.pop_out(cx, ui, false);
        } else if clicked(cx, ids!(out_full)) {
            ui.window(cx, ids!(projector_window)).toggle_fullscreen(cx);
        } else if let Some((_, preset)) = PRESETS.iter().zip(Preset::ALL).find(|(id, _)| clicked(cx, id)) {
            self.project(cx, ui, preset.content(self.to_robot));
        } else if either(cx, PREV) {
            show.borrow_mut().projector.step(-1);
        } else if either(cx, NEXT) {
            show.borrow_mut().projector.step(1);
        } else if either(cx, PLAY) {
            show.borrow_mut().play_or_pause();
        } else if clicked(cx, ids!(slide_replay)) {
            show.borrow_mut().replay();
        } else if clicked(cx, ids!(slide_clear)) {
            show.borrow_mut().projector.clear();
        } else if clicked(cx, ids!(slide_wires)) {
            show.borrow_mut().wired ^= true;
            self.redraw(cx, ui);
        } else if clicked(cx, ids!(slide_source)) {
            self.reads = !self.reads;
        } else if clicked(cx, ids!(source_run)) {
            let text = ui.widget(cx, ids!(source_text)).text();
            show.borrow_mut().projector.rerun(&text);
        } else if clicked(cx, ids!(page_go)) || ui.text_input(cx, ids!(page_url)).returned(actions).is_some() {
            let url = ui.widget(cx, ids!(page_url)).text();
            show.borrow_mut().projector.show(typed_page(&url));
        } else if let Some(open) = &self.open {
            let act = [(ids!(page_back) as &[LiveId], -1), (ids!(page_forward), 1), (ids!(page_reload), 0)].into_iter().find(|(id, _)| clicked(cx, id));
            if let Some((_, by)) = act {
                self.view(cx, ui, open.out, |cx, view| if by == 0 { view.page().reload(cx) } else { view.page().history(cx, by) });
            }
        }
    }

    /// Puts the state on the screen. `duck`: the word for what it is doing.
    pub fn show(&mut self, cx: &mut Cx, ui: &WidgetRef, duck: &str) {
        let middle = ui.view(cx, ids!(middle_parts)).area().rect(cx).size;
        let (has_duck, has_projector) = self.middle.parts(middle.x);
        ui.view(cx, ids!(duck_pane)).set_visible(cx, has_duck);
        ui.view(cx, ids!(projector_pane)).set_visible(cx, has_projector);
        ui.view(cx, ids!(parts_rule)).set_visible(cx, has_duck && has_projector);
        let pop = ui.button(cx, ids!(pop_out));
        pop.set_text(cx, if self.out { "Dock Screen" } else { "Pop Out Screen" });
        pop.set_active(cx, self.out);

        let show = self.show.clone();
        let show = &mut *show.borrow_mut();
        show.words.clear();
        show.words.push_str(match (show.projector.is_building(), show.projector.fault()) {
            (true, _) => "One moment",
            (_, Some(_)) => "This cannot be shown",
            _ => "Elvis  ·  ",
        });
        if !show.projector.is_building() && show.projector.fault().is_none() {
            show.words.push_str(duck);
        }
        if !has_projector && !self.out {
            return;
        }
        let projector = &show.projector;
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        let asked = projector.asked().filter(|_| show.slide().is_some() || projector.is_building() || projector.fault().is_some());
        match asked {
            Some(content) => _ = write!(words, "{}  ·  {}", content.kind().name(), content.title()),
            None => words.push_str("Projector"),
        }
        for id in [ids!(slide_title) as &[LiveId], ids!(out_title)] {
            ui.label(cx, id).set_text(cx, &words);
        }
        words.clear();
        let (at, of) = projector.place();
        if of > 0 {
            let _ = write!(words, "{at} of {of}  ·  ");
        }
        words.push_str(match () {
            () if projector.is_building() => "Building",
            () if projector.fault().is_some() => "Failed",
            () if show.slide().is_none() => "Standing by",
            () if !show.can_pause() => "Open",
            () if projector.head.plays => "Playing",
            () => "Paused",
        });
        if let Some(ProjectorContent::Synth { to_robot: true, .. }) = asked {
            words.push_str(if matches!(show.speaker, Speaker::Robot(_)) { " on the robot" } else { " here: no robot takes it" });
        }
        ui.label(cx, ids!(slide_state)).set_text(cx, &words);
        let caption = asked.map_or("", ProjectorContent::caption);
        for id in [ids!(slide_caption) as &[LiveId], ids!(out_caption)] {
            let label = ui.label(cx, id);
            label.set_text(cx, caption);
            label.set_visible(cx, !caption.is_empty());
        }
        let fault = projector.fault();
        ui.view(cx, ids!(slide_fault)).set_visible(cx, fault.is_some());
        ui.label(cx, ids!(slide_why)).set_text(cx, fault.unwrap_or_default());

        let (is_shown, plays) = (show.slide().is_some(), projector.head.plays);
        for (both, can) in [(PREV, projector.can_step(-1)), (NEXT, projector.can_step(1)), (PLAY, show.can_pause())] {
            both.iter().for_each(|id| ui.button(cx, id).set_enabled(cx, can));
        }
        for id in PLAY {
            ui.button(cx, id).set_text(cx, if plays && show.can_pause() { "Pause" } else { "Play" });
        }
        ui.button(cx, ids!(slide_replay)).set_enabled(cx, of > 0);
        ui.button(cx, ids!(slide_clear)).set_enabled(cx, is_shown || projector.is_building() || fault.is_some());
        let is = |of: fn(&ProjectorContent) -> bool| asked.is_some_and(of);
        let (is_model, is_page) = (is(|content| matches!(content, ProjectorContent::Model3d { .. })), is(|content| matches!(content, ProjectorContent::Web { .. })));
        let wires = ui.button(cx, ids!(slide_wires));
        wires.set_visible(cx, is_model);
        wires.set_active(cx, show.wired);
        ui.widget(cx, ids!(slide_robot)).set_visible(cx, is(|content| matches!(content, ProjectorContent::Synth { .. })));

        let reads = self.reads && projector.asked().is_some_and(|content| !matches!(content, ProjectorContent::Web { .. }));
        let source = ui.button(cx, ids!(slide_source));
        source.set_active(cx, reads);
        source.set_enabled(cx, of > 0 && !is_page);
        ui.view(cx, ids!(source_box)).set_visible(cx, reads);
        if reads && self.read != projector.last_order() {
            self.read = projector.last_order();
            ui.widget(cx, ids!(source_text)).set_text(cx, projector.asked().map_or("", ProjectorContent::source));
        }

        ui.view(cx, ids!(page_bar)).set_visible(cx, is_page);
        if let Some(open) = &self.open {
            if let Some(page) = self.view(cx, ui, open.out, |_, view| view.page().state()) {
                ui.button(cx, ids!(page_back)).set_enabled(cx, page.can_go_back);
                ui.button(cx, ids!(page_forward)).set_enabled(cx, page.can_go_forward);
                let input = ui.text_input(cx, ids!(page_url));
                // Not while somebody writes there.
                if !input.key_focus(cx) {
                    input.set_text(cx, if page.url.is_empty() { &open.url } else { &page.url });
                }
            }
        }
        self.words = words;

        // The picture leaves room for what is above and below it.
        let taken = [ids!(slide_head) as &[LiveId], ids!(slide_rest)].into_iter().map(|id| ui.view(cx, id).area().rect(cx).size.y).sum::<f64>();
        self.view(cx, ui, false, |cx, view| view.set_spare(cx, taken + 40.));
    }
}

/// A slide of the page that somebody typed, named after its host.
fn typed_page(url: &str) -> ProjectorContent {
    let url = url.trim();
    let name = url.split_once("://").map_or(url, |(_, rest)| rest);
    let name = &name[..name.find(['/', '?', '#']).unwrap_or(name.len())];
    ProjectorContent::Web { title: if name.is_empty() { url } else { name }.into(), url: url.into(), caption: String::new(), typed: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_middle_shows_one_thing_at_a_time() {
        assert_eq!([Middle::Duck, Middle::Both, Middle::Projector].map(|middle| middle.parts(400.)), [(true, false), (false, true), (false, true)]);
        assert_eq!([Middle::Duck, Middle::Both, Middle::Projector].map(|middle| middle.parts(900.)), [(true, false), (true, true), (false, true)]);
        assert!(Middle::ALL.iter().enumerate().all(|(i, middle)| *middle as usize == i));
    }

    #[test]
    fn a_typed_page_is_named_after_its_host() {
        for (typed, name) in [(" https://example.com/a?b ", "example.com"), ("example.com", "example.com"), ("localhost:8010/x", "localhost:8010"), ("file:///a", "file:///a"), ("", "")] {
            let page = typed_page(typed);
            assert_eq!((page.title(), page.source()), (name, typed.trim()));
            assert!(matches!(page, ProjectorContent::Web { typed: true, .. }));
        }
    }
}
