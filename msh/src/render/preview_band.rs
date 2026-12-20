//! `preview <path>`: the shared Quick Look pane, inline at a bounded height.

use makepad_file_preview::QuickLookPaneWidgetRefExt;
use makepad_widgets::*;
use std::{collections::HashMap, path::PathBuf};

pub const PREVIEW_HEIGHT: f64 = 360.0;

/// Which file each recycled pane is showing, so drawing does not reload it.
#[derive(Default)]
pub struct Previews {
    /// Item to its pane and that pane's file.
    shown: HashMap<WidgetUid, (WidgetUid, PathBuf)>,
}

impl Previews {
    pub fn show(&mut self, cx: &mut Cx, item: &WidgetRef, path: &std::path::Path) {
        let pane = item.quick_look_pane(cx, ids!(pane));
        if self.shown.get(&item.widget_uid()).is_some_and(|(_, shown)| shown == path) {
            return;
        }
        // An inline preview is part of the scrollback: it has nothing to close.
        item.widget(cx, ids!(pane.close_file)).set_visible(cx, false);
        self.shown.insert(item.widget_uid(), (item.widget(cx, ids!(pane)).widget_uid(), path.to_path_buf()));
        pane.set_path(cx, path);
    }

    /// A pane dismissed by Escape or Space loads its file again.
    pub fn forget(&mut self, pane: WidgetUid) {
        self.shown.retain(|_, (shown, _)| *shown != pane);
    }

    pub fn clear(&mut self) {
        self.shown.clear();
    }
}
