//! The device's security phrase on the Remote page. Only a tap on the instrument shows or
//! replaces it, and it is never written anywhere else.
use super::*;
use crate::device_key::{Port, Refusal, Revealed};
use makepad_os_core::ota_phrase::OtaKeyText;

const SHOWN_FOR: Duration = Duration::from_secs(60);
/// A second tap on Rotate within this time replaces the phrase.
const CONFIRM_FOR: Duration = Duration::from_secs(8);
const HIDDEN: &str = "••••• ••••• ••••• ••••• ••••• •••••";

/// What this visit to the page has asked for. Leaving the page drops it, and the words with it.
#[derive(Default)]
pub(super) struct Draft {
    shown: Option<(Revealed, Instant)>,
    confirm: Option<Instant>,
    /// The words that a running task brings are still wanted.
    awaited: bool,
    note: &'static str,
}

#[derive(Default)]
pub(super) struct State {
    port: Option<Port>,
    /// The key store is read, and a phrase replaced, beside the UI thread.
    task: Option<TaskHandle<Result<OtaKeyText, Refusal>>>,
    rotating: bool,
    /// What the page last drew: the words, and the note under the name.
    drawn: (bool, String),
}

impl Panel {
    fn ask_phrase(&mut self, pool: &TaskPool, rotate: bool) {
        let Some(port) = self.phrase.port.filter(|_| self.phrase.task.is_none()) else { return; };
        self.draft.phrase = Draft { awaited: true, ..Default::default() };
        match pool.submit(Class::Background, move || if rotate { port.rotate() } else { port.read() }) {
            Ok(task) => (self.phrase.task, self.phrase.rotating) = (Some(task), rotate),
            Err(_) => self.draft.phrase.note = Refusal::Busy.describe(),
        }
    }

    fn tap_phrase(&mut self, pool: &TaskPool, rotate: bool, now: Instant) {
        if self.phrase.task.is_some() { return; }
        let confirmed = self.draft.phrase.confirm.is_some_and(|at| now.saturating_duration_since(at) < CONFIRM_FOR);
        if rotate && !confirmed { self.draft.phrase.confirm = Some(now); }
        else if !rotate && self.draft.phrase.shown.is_some() { self.draft.phrase = Default::default(); }
        else { self.ask_phrase(pool, rotate); }
    }

    /// Takes a finished answer and hides what was shown long enough.
    fn poll_phrase(&mut self, now: Instant) {
        if let Some(done) = self.phrase.task.as_mut().and_then(|t| t.try_take()) {
            self.phrase.task = None;
            let draft = &mut self.draft.phrase;
            if self.open && std::mem::take(&mut draft.awaited) {
                match done.unwrap_or(Err(Refusal::Failed)) {
                    Ok(text) => draft.shown = Some((Revealed::new(text), now)),
                    Err(why) => draft.note = why.describe(),
                }
            }
        }
        let draft = &mut self.draft.phrase;
        if !self.open || draft.shown.as_ref().is_some_and(|(_, at)| now.saturating_duration_since(*at) >= SHOWN_FOR) { draft.shown = None; }
        if draft.confirm.is_some_and(|at| now.saturating_duration_since(at) >= CONFIRM_FOR) { draft.confirm = None; }
    }

    fn phrase_note(&self, now: Instant) -> String {
        let draft = &self.draft.phrase;
        if self.phrase.task.is_some() { return if self.phrase.rotating { "Making a new phrase…" } else { "Reading…" }.into(); }
        if draft.confirm.is_some() { return "Tap again to replace it. The old phrase then opens nothing.".into(); }
        match &draft.shown {
            Some((_, at)) => format!("Hides in {} s", (SHOWN_FOR.saturating_sub(now.saturating_duration_since(*at))).as_secs_f64().ceil()),
            None if !draft.note.is_empty() => draft.note.into(),
            None => "Reveal shows it for a minute".into(),
        }
    }
}

impl App {
    /// Runs on every tick, also with the page closed: hidden words leave the panel too.
    pub(super) fn tick_phrase(&self, cx: &mut Cx) {
        let now = Instant::now();
        let s = inst(cx);
        let p = &mut s.network;
        if p.open && p.local && p.phrase.port.is_none() { p.phrase.port = Port::find(); }
        p.poll_phrase(now);
        let drawn = (p.draft.phrase.shown.is_some(), p.phrase_note(now));
        if p.phrase.drawn == drawn { return; }
        let hide = p.phrase.drawn.0 && !drawn.0;
        p.phrase.drawn = drawn;
        s.dirty = true;
        if hide { self.panel.ui(cx).text(id!(phrase_words), HIDDEN); }
    }

    pub(super) fn show_phrase(&self, cx: &mut Cx) {
        let p = &inst(cx).network;
        let offered = p.local && p.phrase.port.is_some();
        let open = offered && p.tab == Tab::Phrase;
        let idle = p.phrase.task.is_none();
        let note = p.phrase_note(Instant::now());
        let draft = &p.draft.phrase;
        // A hyphen joins the words where they are typed; a space lets a narrow panel break them.
        let words = draft.shown.as_ref().map(|(text, _)| text.text().replace('-', " "));
        let (shown, confirm) = (words.is_some(), draft.confirm.is_some());
        self.panel.ui(cx).show(id!(remote_phrase), offered)
            .active(id!(remote_phrase), open)
            .show(id!(phrase_section), open)
            .text(id!(phrase_words), words.as_deref().unwrap_or(HIDDEN))
            .text(id!(phrase_note), note)
            .text(id!(phrase_show), if shown { "Hide" } else { "Reveal" })
            .text(id!(phrase_rotate), if confirm { "Confirm" } else { "Rotate" })
            .active(id!(phrase_show), shown)
            .active(id!(phrase_rotate), confirm)
            .enable(id!(phrase_show), idle)
            .enable(id!(phrase_rotate), idle);
    }

    pub(super) fn phrase_click(&self, cx: &mut Cx, id: LiveId) -> bool {
        if !matches!(id, id!(phrase_show) | id!(phrase_rotate)) { return false; }
        if !inst(cx).network.local { return true; }
        let pool = cx.task_pool();
        if self.accepts_network_tap(cx, id) {
            inst(cx).network.tap_phrase(&pool, id == id!(phrase_rotate), Instant::now());
        } else {
            inst(cx).network.draft.phrase.note = "Tap the key on the scope touchscreen itself";
        }
        edit(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device_key::tests::{answer, NEXT, PHRASE};

    fn panel() -> Panel {
        let mut p = Panel::default();
        p.visibility(true);
        p.local = true;
        p.phrase.port = Some(Port { read: |room| answer(PHRASE, room), rotate: |room| answer(NEXT, room) });
        p
    }

    /// Waits for the task, as the ticks of the panel do.
    fn finish(p: &mut Panel, now: Instant) {
        for _ in 0..2000 {
            p.poll_phrase(now);
            if p.phrase.task.is_none() { return; }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no answer");
    }

    fn words(p: &Panel) -> Option<&str> { p.draft.phrase.shown.as_ref().map(|(text, _)| text.text()) }

    #[test]
    fn the_phrase_shows_for_a_minute_and_only_on_its_page() {
        let (cx, _app) = panels::panel_app();
        let (pool, now) = (cx.task_pool(), Instant::now());
        let mut p = panel();
        p.tap_phrase(&pool, false, now);
        finish(&mut p, now);
        assert_eq!(words(&p), Some(PHRASE));
        assert!(crate::device_key::revealed());
        assert_eq!(p.phrase_note(now + Duration::from_secs(20)), "Hides in 40 s");
        p.poll_phrase(now + Duration::from_secs(59));
        assert!(words(&p).is_some());
        p.poll_phrase(now + SHOWN_FOR);
        assert!(words(&p).is_none());
        // A second tap hides it at once.
        p.tap_phrase(&pool, false, now);
        finish(&mut p, now);
        p.tap_phrase(&pool, false, now);
        assert!(words(&p).is_none() && p.phrase.task.is_none());
        // Leaving the page hides it, and an answer that comes later stays hidden.
        p.tap_phrase(&pool, false, now);
        finish(&mut p, now);
        p.visibility(false);
        assert!(words(&p).is_none());
        p.visibility(true);
        p.tap_phrase(&pool, false, now);
        p.visibility(false);
        p.visibility(true);
        finish(&mut p, now);
        assert!(words(&p).is_none());
    }

    #[test]
    fn rotating_takes_two_taps_and_shows_the_new_words() {
        let (cx, _app) = panels::panel_app();
        let (pool, now) = (cx.task_pool(), Instant::now());
        let mut p = panel();
        p.tap_phrase(&pool, true, now);
        assert!(p.phrase.task.is_none() && p.phrase_note(now).starts_with("Tap again"));
        // Too late: the tap asks once more.
        p.tap_phrase(&pool, true, now + CONFIRM_FOR);
        assert!(p.phrase.task.is_none());
        p.tap_phrase(&pool, true, now + CONFIRM_FOR + Duration::from_secs(1));
        assert_eq!(p.phrase_note(now), "Making a new phrase…");
        finish(&mut p, now);
        assert_eq!(words(&p), Some(NEXT));
        p.phrase.port = Some(Port { read: |_| -2, rotate: |_| -16 });
        p.ask_phrase(&pool, true);
        finish(&mut p, now);
        assert!(words(&p).is_none());
        assert_eq!(p.phrase_note(now), Refusal::Busy.describe());
    }

    #[test]
    fn only_a_touch_on_the_scope_reveals_it() {
        let (mut cx, mut app) = panels::panel_app();
        inst(&mut cx).network_menu(true);
        app.load_visible_panels(&mut cx);
        app.show_network(&mut cx);
        assert!(!app.panel.widget(&cx, ids!(remote_phrase)).visible(), "another screen has no phrase to show");
        inst(&mut cx).network.local = true;
        app.tick_phrase(&mut cx);
        app.network_click(&mut cx, id!(remote_phrase));
        assert!(app.phrase_click(&mut cx, id!(phrase_show)));
        app.show_phrase(&mut cx);
        let text = |cx: &Cx, id: LiveId| app.panel.widget(cx, &[id]).text();
        assert!(app.panel.widget(&cx, ids!(phrase_section)).visible());
        assert_eq!((text(&cx, id!(phrase_words)).as_str(), text(&cx, id!(phrase_note)).as_str()), (HIDDEN, "Tap the key on the scope touchscreen itself"));
        assert!(inst(&mut cx).network.phrase.task.is_none());
        // Words on the panel go with the page.
        let shown = OtaKeyText::clone(&makepad_os_core::ota_phrase::normalize_ota_phrase(PHRASE).unwrap());
        inst(&mut cx).network.draft.phrase.shown = Some((Revealed::new(shown), Instant::now()));
        app.tick_phrase(&mut cx);
        app.show_phrase(&mut cx);
        assert_eq!(text(&cx, id!(phrase_words)), PHRASE.replace('-', " "));
        app.network_click(&mut cx, id!(remote_lan));
        app.tick_phrase(&mut cx);
        assert_eq!(text(&cx, id!(phrase_words)), HIDDEN);
    }
}
