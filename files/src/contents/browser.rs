//! Columns and Gallery share the selection, preview and asynchronous directory
//! listings of the other views. A column is one contiguous run in the display
//! order. Replacing a branch keeps all earlier columns and their scroll state.

use super::*;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Miller {
    pub(super) folders: Vec<PathBuf>,
    pub(super) ranges: Vec<Range<usize>>,
    pub(super) request: Option<PathBuf>,
    pub(super) restore: Option<(Vec<PathBuf>, bool)>,
    enter: Option<PathBuf>,
}

impl Miller {
    pub(super) fn rebuild(
        &mut self,
        rows: &mut Vec<Row>,
        children: &HashMap<PathBuf, Vec<FileEntry>>,
        sort: SortSpec,
    ) {
        self.ranges.clear();
        self.ranges.push(0..rows.len());
        for (index, folder) in self.folders.iter().enumerate() {
            if !rows[self.ranges[index].clone()].iter().any(|row| &row.entry.path == folder) {
                break;
            }
            self.ranges.push(append(rows, children.get(folder), index + 1, sort));
        }
        self.folders.truncate(self.ranges.len() - 1);
    }

    fn truncate(&mut self, rows: &mut Vec<Row>, depth: usize) {
        self.folders.truncate(depth);
        self.ranges.truncate(depth + 1);
        if let Some(range) = self.ranges.last() { rows.truncate(range.end); }
        self.enter = None;
    }

    fn adjacent(&self, rows: &[Row], current: usize, right: bool) -> Option<usize> {
        let row = rows.get(current)?;
        if right {
            if !row.entry.is_dir { return None; }
            self.ranges.get(row.depth + 1)?.clone().next()
        } else {
            let parent = self.folders.get(row.depth.checked_sub(1)?)?;
            self.ranges[row.depth - 1].clone().find(|&i| &rows[i].entry.path == parent)
        }
    }
}

fn append(rows: &mut Vec<Row>, entries: Option<&Vec<FileEntry>>, depth: usize, sort: SortSpec) -> Range<usize> {
    let start = rows.len();
    if let Some(entries) = entries {
        let mut order: Vec<_> = (0..entries.len()).collect();
        crate::model::sort_indices(entries, &mut order, sort);
        rows.extend(order.into_iter().map(|i| Row {
            depth, entry: entries[i].clone(), expandable: false, expanded: false,
        }));
    }
    start..rows.len()
}

pub(super) fn next_item(range: Range<usize>, current: Option<usize>, step: isize) -> Option<usize> {
    if range.is_empty() { return None; }
    Some(match current {
        Some(i) => i.saturating_add_signed(step).clamp(range.start, range.end - 1),
        None if step < 0 => range.end - 1,
        None => range.start,
    })
}

impl FileContents {
    pub(super) fn anchor_position(&self) -> Option<usize> {
        let path = self.anchor.as_ref()?;
        if self.rows.get(self.anchor_index).is_some_and(|row| row.entry.path == *path) {
            return Some(self.anchor_index);
        }
        self.rows.iter().position(|row| &row.entry.path == path)
    }

    pub(super) fn selection_range(&self, current: Option<usize>) -> Range<usize> {
        if self.mode == ViewMode::Columns {
            let depth = current.and_then(|i| self.rows.get(i)).map_or(0, |row| row.depth);
            if let Some(range) = self.miller.ranges.get(depth) { return range.clone(); }
        }
        0..self.rows.len()
    }

    pub fn column_dir(&self) -> Option<PathBuf> {
        self.miller.folders.last().cloned()
    }

    /// A mutation refreshes the tab's root. Follow its resulting path back
    /// down the hierarchy, one asynchronous child listing at a time.
    pub(super) fn resume_branch(&mut self, cx: &mut Cx, paths: &[PathBuf]) -> bool {
        let Some(path) = paths.first() else { return false };
        let Some(i) = self.rows.iter().rposition(|r| path.starts_with(&r.entry.path)) else { return false };
        let parent = &self.rows[i].entry;
        if !parent.is_dir || parent.path == *path || self.children.contains_key(&parent.path) {
            return false;
        }
        self.click(cx, i, KeyModifiers::default());
        self.miller.restore = Some((paths.to_vec(), false));
        true
    }

    /// Left returns to the parent folder. Right enters the child column,
    /// remembering the keystroke if its listing has not arrived yet.
    pub fn move_column(&mut self, cx: &mut Cx, right: bool) -> Option<FileContentsAction> {
        if self.mode != ViewMode::Columns { return None; }
        let Some(current) = self.anchor_position() else {
            return self.move_selection(cx, 1, false).map(FileContentsAction::Selected);
        };
        let row = &self.rows[current];
        if right && row.entry.is_dir && (self.pending.contains(&row.entry.path)
            || self.miller.request.as_ref() == Some(&row.entry.path)) {
            self.miller.enter = Some(row.entry.path.clone());
            return None;
        }
        let next = self.miller.adjacent(&self.rows, current, right)?;
        self.click(cx, next, KeyModifiers::default());
        self.scroll_column(cx, next);
        Some(FileContentsAction::Selected(self.rows[next].entry.clone()))
    }

    pub(super) fn fill_column(&mut self, cx: &mut Cx, folder: &Path) {
        if self.miller.folders.last().map(PathBuf::as_path) != Some(folder) { return; }
        let depth = self.miller.folders.len();
        self.rows.truncate(self.miller.ranges[depth].start);
        self.miller.ranges[depth] = append(&mut self.rows, self.children.get(folder), depth, self.sort);
        if let Some((paths, rename)) = self.miller.restore.take() {
            self.select_paths(cx, &paths);
            if rename { self.begin_rename(cx, &paths[0]); }
            if self.miller.restore.is_none() {
                self.pending_selection = self.selected_entry();
                cx.widget_action(self.widget_uid(), ContentsPing::Ping);
            }
        } else if self.miller.enter.take().as_deref() == Some(folder) {
            if let Some(FileContentsAction::Selected(entry)) = self.move_column(cx, true) {
                self.pending_selection = Some(entry);
                cx.widget_action(self.widget_uid(), ContentsPing::Ping);
            }
        }
        self.view.redraw(cx);
    }

    pub(super) fn scroll_column(&self, cx: &mut Cx, position: usize) {
        let depth = self.rows[position].depth;
        let strip = self.view.portal_list(cx, ids!(miller));
        if let Some((_, column)) = strip.get_item(depth) {
            let index = position - self.miller.ranges[depth].start;
            column.portal_list(cx, ids!(rows)).smooth_scroll_to(cx, index, 90., None, 0.);
        }
    }

    fn update_branch(&mut self, cx: &mut Cx, depth: usize, folder: Option<&Path>) {
        if self.miller.ranges.is_empty() { self.miller.ranges.push(0..self.rows.len()); }
        let keep = self.miller.folders.get(depth).map(PathBuf::as_path) == folder;
        let retained = depth + usize::from(keep && folder.is_some());
        if self.miller.folders.len() == retained && keep { return; }
        for old in &self.miller.folders[retained..] {
            if !self.expanded.contains(old) { self.children.remove(old); }
        }
        self.miller.truncate(&mut self.rows, retained);
        if !keep {
            if let Some(folder) = folder {
                self.miller.folders.push(folder.to_owned());
                self.miller.ranges.push(append(&mut self.rows, self.children.get(folder), depth + 1, self.sort));
                if !self.children.contains_key(folder) && !self.pending.contains(folder) {
                    self.miller.request = Some(folder.to_owned());
                    cx.widget_action(self.widget_uid(), ContentsPing::Ping);
                }
                let strip = self.view.portal_list(cx, ids!(miller));
                if let Some((_, column)) = strip.get_item(depth + 1) {
                    column.portal_list(cx, ids!(rows)).set_first_id_and_scroll(0, 0.);
                }
            }
        }
        let strip = self.view.portal_list(cx, ids!(miller));
        let width = strip.area().rect(cx).size.x;
        let width = if width > 0. { width } else { self.last_width * 0.59 };
        let fits = (width / 236.).floor().max(1.) as usize;
        let first = self.miller.ranges.len().saturating_sub(fits).min(depth);
        strip.set_first_id_and_scroll(first, 0.);
    }

    pub(super) fn clear_panes(&mut self, cx: &mut Cx) {
        for id in [ids!(column_preview), ids!(gallery_preview)] {
            self.view.quick_look_pane(cx, id).clear(cx);
        }
    }

    pub(super) fn sync_browser(&mut self, cx: &mut Cx) {
        let position = self.anchor_position();
        let entry = position.map(|pos| self.rows[pos].entry.clone());
        let gallery = self.mode == ViewMode::Gallery;
        if !gallery {
            let depth = position.map_or(0, |pos| self.rows[pos].depth);
            let folder = entry.as_ref().filter(|e| e.is_dir).map(|e| e.path.as_path());
            self.update_branch(cx, depth, folder);
        }
        let path = entry.as_ref().map(|entry| &entry.path);
        if self.preview_path.as_ref() == path { return; }
        self.preview_path = path.cloned();
        let id = if gallery { ids!(gallery_preview) } else { ids!(column_preview) };
        let pane = self.view.quick_look_pane(cx, id);
        // A demo path may also exist on the user's actual disk.
        let demo = crate::vfs::is_demo();
        let fallback_id = if gallery { ids!(gallery_demo) } else { ids!(column_demo) };
        let fallback = self.view.widget(cx, fallback_id);
        fallback.set_visible(cx, demo && entry.is_some());
        self.view.widget(cx, id).set_visible(cx, !demo);
        if let Some(entry) = entry.as_ref().filter(|_| demo) {
            fill_thumb(cx, &fallback, entry, &mut self.thumbs);
        }
        if let Some(path) = path.filter(|_| !demo) {
            pane.set_path(cx, path);
        } else {
            pane.clear(cx);
        }
        if gallery {
            let size = entry.as_ref().map(FileEntry::size_text).unwrap_or_default();
            let kind = entry.as_ref().map(FileEntry::kind_text).unwrap_or_default();
            let date = entry.as_ref().map(|e| format!("Modified\n{}", e.modified_text())).unwrap_or_default();
            let name = entry.as_ref().map_or("", |e| e.name.as_str());
            self.view.label(cx, ids!(gallery_name)).set_text(cx, name);
            self.view.label(cx, ids!(gallery_size)).set_text(cx, &size);
            self.view.label(cx, ids!(gallery_kind)).set_text(cx, &kind);
            self.view.label(cx, ids!(gallery_date)).set_text(cx, &date);
        }
    }

    pub(super) fn draw_columns(&mut self, cx: &mut Cx2d, strip: &mut PortalList) {
        strip.set_item_range(cx, 0, self.miller.ranges.len());
        while let Some(depth) = strip.next_visible_item(cx) {
            let column = strip.item(cx, depth, id!(Column));
            let range = self.miller.ranges.get(depth).cloned().unwrap_or_default();
            let mut scope = Scope::empty();
            let walk = column.walk(cx);
            while let Some(step) = column.draw_walk(cx, &mut scope, walk).step() {
                if let Some(mut rows) = step.borrow_mut::<PortalList>() {
                    self.draw_rows(cx, &mut rows, range.clone(), id!(Item));
                }
            }
        }
    }

    pub(super) fn draw_gallery(&mut self, cx: &mut Cx2d, strip: &mut PortalList) {
        strip.set_item_range(cx, 0, self.rows.len());
        while let Some(position) = strip.next_visible_item(cx) {
            let item = strip.item(cx, position, id!(Frame));
            self.fill_tile(cx, &item, position);
            item.draw_all(cx, &mut Scope::empty());
            if position < self.rows.len() { self.record_hit(&item, position); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::kind_for;

    fn entry(name: &str, is_dir: bool) -> FileEntry {
        let path = PathBuf::from(name);
        FileEntry {
            kind: kind_for(&path, is_dir), trash_id: None, trashed: None, path,
            name: name.into(), is_dir, size: 0, modified_secs: 0, modified_ns: 0, created_secs: 0,
            permissions: String::new(), child_count: None,
        }
    }

    #[test]
    fn miller_keeps_each_directory_contiguous_and_drops_other_branches() {
        let top = vec![entry("A", true), entry("B", true)];
        let children = HashMap::from([
            (PathBuf::from("A"), vec![entry("A/z", false), entry("A/c", true)]),
            (PathBuf::from("A/c"), vec![entry("A/c/report", false)]),
        ]);
        let mut rows = vec![];
        append(&mut rows, Some(&top), 0, SortSpec::default());
        let mut columns = Miller { folders: vec!["A".into(), "A/c".into()], ..Default::default() };
        columns.rebuild(&mut rows, &children, SortSpec::default());
        assert_eq!(columns.ranges, [0..2, 2..4, 4..5]);
        assert_eq!(columns.adjacent(&rows, 0, true), Some(2));
        assert_eq!(columns.adjacent(&rows, 2, true), Some(4));
        assert_eq!(columns.adjacent(&rows, 4, false), Some(2));
        assert_eq!(next_item(columns.ranges[1].clone(), Some(2), -1), Some(2));
        columns.truncate(&mut rows, 0);
        assert!(columns.folders.is_empty());
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn gallery_filmstrip_stays_inside_the_listing_and_handles_empty_folders() {
        assert_eq!(next_item(0..0, None, 1), None);
        assert_eq!(next_item(0..4, None, 1), Some(0));
        assert_eq!(next_item(0..4, Some(0), -1), Some(0));
        assert_eq!(next_item(0..4, Some(3), 1), Some(3));
        assert_eq!(next_item(0..4, Some(2), -1), Some(1));
    }
}
