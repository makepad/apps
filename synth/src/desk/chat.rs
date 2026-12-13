//! What the chat is told of the desk: the open score, where it plays, the
//! voice the person is on and the batch's results; and what its chips offer.

use super::Desk;

impl Desk {
    /// What the person sees, for the model.
    pub fn chat_context(&self) -> String {
        let mut out = String::new();
        let title = if self.document.title.is_empty() { "Untitled" } else { self.document.title.as_str() };
        out.push_str(&format!("The score \"{title}\", revision {}{}.\n", self.revision, if self.document.edited(&self.source) { ", with changes not saved yet" } else { "" }));
        let status = &self.status;
        if status.playing {
            let bar = self.doc.as_ref().map_or(4.0, |doc| doc.beats_per_bar());
            let beat = self.song_beat().unwrap_or(status.beat);
            let bars = (beat / bar).floor();
            out.push_str(&format!("Playing at bar {}.{:.0} ({:.0} bpm){}.\n", bars as i64 + 1, (beat - bars * bar).floor() + 1.0, status.bpm, status.section.as_ref().map_or(String::new(), |section| format!(", section {section}"))));
        } else {
            out.push_str("Stopped.\n");
        }
        if let Some(voice) = &self.panel.selected {
            out.push_str(&format!("The person is on the voice `{voice}` in the editor panel.\n"));
        }
        if let Some(batch) = &self.batch.batch {
            let ready = batch.songs.iter().filter(|song| song.state == makepad_music_iter::batch::State::Ready).count();
            out.push_str(&format!("The newest batch b{:03}: {ready} of {} songs ready{}.\n", batch.id, batch.songs.len(), self.batch.selected.map_or(String::new(), |song| format!(", song {} selected for rating", song + 1))));
        }
        out
    }

    /// The chips' state: the batch card's starting markers, whether a batch
    /// has ratings to learn from, whether one is being written or learned.
    pub fn batch_chips(&mut self) -> (Vec<String>, bool, bool) {
        self.batch.load();
        let rated = self.batch.batch.as_ref().is_some_and(|batch| batch.songs.iter().any(|song| song.rated()));
        (self.batch.card_markers(), rated, self.batch.busy())
    }
}

use makepad_ai_services::state::Status;
use makepad_app_aichat::AiChatPanel;
use makepad_widgets::*;

impl Desk {
    pub(super) fn pump_composer(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        let (summary, measuring) = self.jobs.mix_check(self.revision);
        if self.side != super::Side::Chat { return; }
        ui.label(cx, ids!(mix_readout)).set_text(cx, summary);
        ui.button(cx, ids!(mix_check)).set_enabled(cx, !measuring && !self.typed);
        let panel = ui.widget(cx, ids!(chat_panel));
        let panel = panel.borrow::<AiChatPanel>();
        let state = panel.as_ref().and_then(|p| p.state());
        let (text, intent) = match state.map(|s| &s.status) {
            _ if measuring => ("Measuring", BadgeIntent::Info),
            _ if self.batch.learning.is_some() => ("Learning", BadgeIntent::Info),
            _ if self.batch.busy() => ("Composing", BadgeIntent::Info),
            Some(Status::Loading { .. }) => ("Loading", BadgeIntent::Info),
            Some(Status::Thinking) => ("Thinking", BadgeIntent::Info),
            Some(Status::Streaming) => ("Writing", BadgeIntent::Info),
            Some(Status::WaitingForTool) if self.jobs.busy() => ("Working", BadgeIntent::Info),
            Some(Status::WaitingForTool) => ("Waiting", BadgeIntent::Warning),
            Some(Status::Error(_)) => ("Error", BadgeIntent::Error),
            _ if self.vary.live.is_some() || self.batch.playing.is_some() => ("Audition", BadgeIntent::Success),
            _ => ("Idle", BadgeIntent::Neutral),
        };
        if let Some(mut badge) = ui.widget(cx, ids!(composer_badge)).as_badge().borrow_mut() {
            if badge.text != text {
                badge.set_text(cx, text);
            }
            badge.set_intent(cx, intent);
        }
    }
}
