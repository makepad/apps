//! Navigation and drop routing use the same mounted-volume snapshot.
use super::*;

#[derive(Clone, PartialEq)]
pub(super) enum Target {
    Folder(PathBuf),
    Body(PathBuf),
    Trash,
    Pin(usize),
}

impl FilesView {
    pub(super) fn style_glass(&self, cx: &mut Cx) {
        let dark = Palette::vec4(&Palette::for_cx(cx).fg).x > 0.5;
        let mut profile = GlassProfile::panel(dark);
        profile.corner_radius = 0.;
        profile.displacement = 0.;
        profile.tint = if dark { vec4(24., 24., 28., 255.) } else { vec4(221., 221., 237., 255.) } / 255.;
        profile.tint_alpha = if dark { 0.32 } else { 0.20 };
        profile.shadow.w = 0.;
        profile.seal_width = 1.;
        profile.seal_alpha = if dark { 0.10 } else { 0.55 };
        for id in [ids!(glass_side), ids!(props_panel)] {
            self.view.gauss_rounded_view(cx, id).apply_profile(cx, &profile);
        }
    }

    pub(super) fn refresh_topology(&mut self, cx: &mut Cx) {
        if self.dormancy.is_dormant() { return; }
        if self.topology_pending {
            self.topology_dirty = true;
            return;
        }
        self.topology_pending = true;
        self.background(cx, || {
            let folders = vfs().mounts();
            let trash = vfs().trash_count().ok();
            (folders, trash)
        }, |view, cx, (mounts, count)| {
            view.topology_pending = false;
            if std::mem::take(&mut view.topology_dirty) {
                view.refresh_topology(cx);
            }
            if let Some(count) = count { view.set_trash_count(cx, count); }
            if mounts == view.volumes { return; }
            let was_locked = view.locked();
            view.volumes = mounts;
            view.update_volumes(cx);
            view.update_sidebar(cx);
            view.update_count(cx);
            if was_locked && !view.locked() {
                view.request_directory(cx);
            } else if !was_locked && view.locked() {
                view.close_preview(cx);
                view.set_props(cx, false);
                view.request_directory(cx);
            }
        });
    }

    pub(super) fn set_trash_count(&self, cx: &mut Cx, count: usize) {
        let badge = self.view.label(cx, ids!(trash_item.side_badge));
        badge.set_text(cx, &if count == 0 { "Empty".to_string() } else { count.to_string() });
        badge.set_visible(cx, true);
    }

    fn update_volumes(&mut self, cx: &mut Cx) {
        let external: Vec<_> = self.volumes.iter().filter(|m| m.removable).collect();
        let container = self.view.view(cx, ids!(volumes));
        if let Some(mut list) = container.borrow_mut() {
            if self.volume_rows.len() != external.len() || list.children.len() != external.len() {
                self.volume_rows.truncate(external.len());
                list.children.clear();
                for index in 0..external.len() {
                    if index == self.volume_rows.len() {
                        self.volume_rows.push(cx.with_vm(|vm| {
                            let value = script_eval!(vm, { use mod.widgets.* FilesVolume{} });
                            WidgetRef::script_from_value(vm, value)
                        }));
                    }
                    list.children.push((LiveId::from_str(&format!("volume_{index}")), self.volume_rows[index].clone()));
                }
                cx.widget_tree_mark_dirty(list.widget_uid());
            }
        }
        for (row, mount) in self.volume_rows.iter().zip(external) {
            row.label(cx, ids!(side_title)).set_text(cx, &mount.label);
            row.label(cx, ids!(side_badge)).set_text(cx, "⏏");
            row.widget(cx, ids!(side_badge)).set_visible(cx, true);
            let mut detail = mount.kind.clone();
            if mount.read_only { detail.push_str(" · RO"); }
            if mount.total_bytes != 0 {
                detail.push_str(&format!(" · {} free", model::format_size(mount.free_bytes, false)));
                let used = mount.total_bytes.saturating_sub(mount.free_bytes);
                row.view(cx, ids!(used)).set_walk(cx, Walk {
                    width: Size::Fixed(178. * used as f64 / mount.total_bytes as f64),
                    height: Size::Fixed(4.), ..Walk::default()
                });
            }
            row.widget(cx, ids!(track)).set_visible(cx, mount.total_bytes > 0);
            row.label(cx, ids!(detail)).set_text(cx, &detail);
        }
        self.view.redraw(cx);
    }

    pub(super) fn update_sidebar(&mut self, cx: &mut Cx) {
        let current = self.current_dir();
        let recent = self.recent();
        let locked = self.locked();
        self.view.widget(cx, ids!(vault_card)).set_visible(cx, locked);
        self.view.widget(cx, ids!(map_row)).set_visible(cx, !locked);
        self.view.widget(cx, ids!(trash_banner)).set_visible(cx, self.in_trash());
        if locked { self.view.widget(cx, ids!(empty_label)).set_visible(cx, false); }
        let palette = Palette::for_cx(cx);
        let lit = Palette::vec4(&palette.hover_soft);
        for (id, name) in PLACES {
            let mut item = self.view.view(cx, id);
            let path = self.place_path(name);
            let active = if recent { name == "recent" } else { name != "recent" && path == current };
            if name.starts_with('/') {
                let mount = self.volumes.iter().find(|m| m.path == path);
                item.set_visible(cx, mount.is_some());
                if let Some(m) = mount {
                    item.label(cx, ids!(side_title)).set_text(cx, &m.label);
                    let badge = if m.locked { "🔒" } else if m.overlay { "Overlay" }
                        else if m.read_only { "RO" } else { name };
                    item.label(cx, ids!(side_badge)).set_text(cx, badge);
                    item.widget(cx, ids!(side_badge)).set_visible(cx, true);
                }
            }
            let color = if active { lit } else { Vec4f::default() };
            script_apply_eval!(cx, item, {draw_bg.color: #(color)});
        }
        for (row, mount) in self.volume_rows.iter().zip(self.volumes.iter().filter(|m| m.removable)) {
            let color = if mount.path == current { lit } else { Vec4f::default() };
            let mut row = row.clone();
            script_apply_eval!(cx, row, {draw_bg.color: #(color)});
        }
        self.refresh_bookmarks(cx);
    }

    pub(super) fn sidebar_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        for (id, name) in PLACES {
            if self.view.view(cx, id).finger_down(actions).is_some() {
                if name == "recent" { return self.visit(cx, Location::Recents, true); }
                return self.navigate(cx, self.place_path(name), true);
            }
        }
        for (row, mount) in self.volume_rows.iter().zip(self.volumes.iter().filter(|m| m.removable)) {
            let Some(press) = row.view(cx, ids!(volume)).finger_down(actions).or_else(|| row.as_view().finger_down(actions)) else { continue };
            let path = mount.path.clone();
            if press.abs.x < row.area().rect(cx).pos.x + row.area().rect(cx).size.x - 32. {
                return self.navigate(cx, path, true);
            }
            self.status(cx, "Ejecting volume…");
            return self.background(cx, move || (vfs().eject(&path), path), |view, cx, (result, path)| {
                match result {
                    Ok(()) if view.current_dir().starts_with(&path) => view.navigate(cx, view.home.clone(), true),
                    Ok(()) => view.status(cx, "Volume ejected"),
                    Err(error) => view.status(cx, &error),
                }
                view.refresh_topology(cx);
            });
        }
        for (index, id) in BOOKMARK_IDS.iter().enumerate() {
            if index >= self.bookmarks.list().len() { break; }
            let row = self.view.view(cx, id);
            if row.finger_hover_in(actions).is_some() {
                self.hovered_bookmark = Some(index);
                row.widget(cx, ids!(bm_remove)).set_visible(cx, true);
            } else if row.finger_hover_out(actions).is_some_and(|e| !row.area().rect(cx).contains(e.abs)) {
                if self.hovered_bookmark == Some(index) { self.hovered_bookmark = None; }
                row.widget(cx, ids!(bm_remove)).set_visible(cx, false);
            }
            let down = row.finger_down(actions);
            if row.view(cx, ids!(bm_remove)).finger_down(actions).is_some()
                || down.as_ref().is_some_and(|e| e.device.mouse_button().is_some_and(|b| b.is_secondary())
                    || e.modifiers.control || (self.hovered_bookmark == Some(index)
                        && self.pressed_on(cx, id, ids!(bm_remove), e.abs))) {
                self.bookmark_press = None;
                self.hovered_bookmark = None;
                let path = self.bookmarks.list()[index].clone();
                return self.change_bookmarks(cx, move |marks| {
                    marks.remove(&path);
                    format!("Removed the {} bookmark", display_name(&path))
                });
            }
            if down.is_some() { self.bookmark_press = Some(index); }
            if self.bookmark_press != Some(index) { continue; }
            if row.finger_move(actions).is_some_and(|e| e.move_distance() > 5.) {
                self.bookmark_press = None;
                let path = &self.bookmarks.list()[index];
                let Some(name) = path.to_str() else { return };
                let chip = cx.with_vm(|vm| {
                    let value = script_eval!(vm, { use mod.widgets.* DragChip{} });
                    WidgetRef::script_from_value(vm, value)
                });
                chip.label(cx, ids!(label)).set_text(cx, &display_name(path));
                cx.start_dragging_with(vec![DragItem::FilePath {
                    path: name.to_owned(), internal_id: Some(live_id!(files_bookmark)),
                }], chip, dvec2(14., 10.));
            } else if let Some(up) = row.finger_up(actions) {
                self.bookmark_press = None;
                if up.is_over && !up.cancelled {
                    return self.navigate(cx, self.bookmarks.list()[index].clone(), true);
                }
            }
        }
    }

    pub(super) fn change_bookmarks(&mut self, cx: &mut Cx, change: impl FnOnce(&mut Bookmarks) -> String + Send + 'static) {
        let mut marks = self.bookmarks.clone();
        self.background(cx, move || {
            // Ordered with previous saves even if their UI replies are pending.
            if !vfs::is_demo() { marks = Bookmarks::load(&model::makepad_home()); }
            let message = change(&mut marks);
            (marks, message)
        }, |view, cx, (marks, message)| {
            view.bookmarks = marks;
            view.refresh_bookmarks(cx);
            view.status(cx, &message);
        });
    }

    fn target_at(&mut self, cx: &mut Cx, at: DVec2, reorder: bool) -> Option<(Target, Rect)> {
        let sidebar = self.view.view(cx, ids!(sidebar));
        if sidebar.visible() && sidebar.area().rect(cx).contains(at) {
            let paths = self.bookmarks.list();
            for (index, (id, path)) in BOOKMARK_IDS.iter().zip(paths).enumerate() {
                let mut rect = self.view.widget(cx, id).area().rect(cx);
                if !rect.contains(at) { continue; }
                let y = at.y - rect.pos.y;
                if reorder || y < 5. || y > rect.size.y - 5. {
                    let after = y > rect.size.y * 0.5;
                    if after { rect.pos.y += rect.size.y; }
                    rect.size.y = 2.;
                    return Some((Target::Pin(index + usize::from(after)), rect));
                }
                return Some((Target::Folder(path.clone()), rect));
            }
            for (id, index) in [(ids!(bookmark_heading), 0), (ids!(pin_space), paths.len())] {
                let mut rect = self.view.widget(cx, id).area().rect(cx);
                if rect.contains(at) {
                    if index == 0 { rect.pos.y += rect.size.y; }
                    rect.size.y = 2.;
                    return Some((Target::Pin(index), rect));
                }
            }
            if reorder { return None; }
            for (id, name) in PLACES {
                let row = self.view.widget(cx, id);
                let rect = row.area().rect(cx);
                if !row.visible() || !rect.contains(at) || name == "recent" { continue; }
                return Some((if name == "trash" { Target::Trash } else { Target::Folder(self.place_path(name)) }, rect));
            }
            for (row, mount) in self.volume_rows.iter().zip(self.volumes.iter().filter(|m| m.removable)) {
                let rect = row.area().rect(cx);
                if rect.contains(at) { return Some((Target::Folder(mount.path.clone()), rect)); }
            }
            return None;
        }
        if reorder { return None; }
        if self.tabs.len() > 1 {
            for (id, tab) in TAB_IDS.iter().zip(&self.tabs) {
                let rect = self.view.widget(cx, id).area().rect(cx);
                if let Location::Folder(dir) = &tab.location {
                    if rect.contains(at) { return Some((Target::Folder(dir.clone()), rect)); }
                }
            }
        }
        if !self.recent() {
            let widget = self.view.widget(cx, ids!(bottom_path));
            if widget.area().rect(cx).contains(at) {
                if let Some(crumbs) = widget.borrow::<Breadcrumbs>() {
                    for (id, path) in CRUMB_IDS.iter().zip(&crumbs.paths) {
                        let rect = crumbs.view.widget(cx, id).area().rect(cx);
                        if rect.contains(at) { return Some((Target::Folder(path.clone()), rect)); }
                    }
                }
            }
        }
        let rect = self.view.widget(cx, ids!(contents)).area().rect(cx);
        if rect.contains(at) && !self.locked() {
            if let Some(dir) = self.with_contents(cx, |c, cx| c.drop_folder_at(cx, at)).flatten() {
                return Some((Target::Body(dir), rect));
            }
            if !self.recent() {
                return Some((Target::Folder(self.destination(cx)), rect));
            }
        }
        None
    }

    fn drop_hover(&mut self, cx: &mut Cx, hit: Option<(Target, Rect)>) {
        if self.drop_target.as_ref() == hit.as_ref().map(|(target, _)| target) { return; }
        cx.stop_timer(self.spring);
        self.spring = Timer::empty();
        let mark = self.view.view(cx, ids!(drop_mark));
        let folder = match &hit {
            Some((Target::Body(path), _)) => {
                self.spring = cx.start_timeout(0.6);
                mark.set_visible(cx, false);
                Some(path.clone())
            }
            Some((_, rect)) => {
                let parent = self.view.area().rect(cx);
                mark.set_walk(cx, Walk {
                    abs_pos: Some(rect.pos - parent.pos),
                    width: Size::Fixed(rect.size.x), height: Size::Fixed(rect.size.y), ..Walk::default()
                });
                mark.set_visible(cx, true);
                None
            }
            None => { mark.set_visible(cx, false); None }
        };
        self.with_contents(cx, |c, cx| c.set_drop_folder(cx, folder));
        self.drop_target = hit.map(|(target, _)| target);
        self.view.redraw(cx);
    }

    pub(super) fn drag_event(&mut self, cx: &mut Cx, event: &Event) {
        if self.spring.is_event(event).is_some() {
            if let Some(Target::Body(path)) = self.drop_target.clone() {
                self.drop_hover(cx, None);
                self.navigate(cx, path, true);
            }
            return;
        }
        if !matches!(event, Event::Drag(_) | Event::Drop(_) | Event::DragEnd) { return; }
        let (items, at, copy, response) = match event.drag_hits(cx, self.view.area()) {
            DragHit::Drag(d) if d.state != DragState::Out => (d.items, d.abs, d.modifiers.alt, Some(d.response)),
            DragHit::Drop(d) => (d.items, d.abs, d.modifiers.alt, None),
            _ => return self.drop_hover(cx, None),
        };
        let mut reorder = false;
        let paths: Vec<_> = items.iter().filter_map(|item| {
            let DragItem::FilePath { path, internal_id } = item else { return None };
            if *internal_id == Some(live_id!(files_bookmark)) { reorder = true; }
            else if vfs::is_demo() != (*internal_id == Some(live_id!(files_demo))) { return None; }
            let path = PathBuf::from(path);
            path.is_absolute().then_some(path)
        }).collect();
        let mut hit = self.target_at(cx, at, reorder);
        if let Some((target, _)) = &mut hit {
            if matches!(target, Target::Folder(dir) | Target::Body(dir) if *dir == trash_dir(&self.home)) {
                *target = Target::Trash;
            }
        }
        let hit = hit.filter(|(target, _)| !paths.is_empty() && match target {
            Target::Folder(dir) | Target::Body(dir) => !self.protected(dir)
                && paths.iter().all(|p| !dir.starts_with(p) && (copy || !p.starts_with(trash_dir(&self.home)))),
            Target::Trash => paths.iter().all(|p| self.can_trash(p)),
            Target::Pin(_) => true,
        });
        if let Some(response) = response {
            let operation = match hit.as_ref().map(|(target, _)| target) {
                None => DragResponse::None,
                Some(Target::Pin(_)) => DragResponse::Link,
                Some(Target::Trash) => DragResponse::Move,
                Some(_) if copy || paths.iter().any(|path| self.protected(path)) => DragResponse::Copy,
                _ => DragResponse::Move,
            };
            if let Ok(mut response) = response.lock() { *response = operation; }
            self.drop_hover(cx, hit);
            return;
        }
        self.drop_hover(cx, None);
        match hit.map(|(target, _)| target) {
            Some(Target::Pin(at)) => self.change_bookmarks(cx, move |marks| {
                let count = paths.into_iter().rev().filter(|path| vfs().is_dir(path) && marks.insert(path, at)).count();
                if count == 0 { "Only folders with a free bookmark slot can be pinned".into() }
                else { format!("Updated {count} bookmark(s)") }
            }),
            Some(Target::Trash) => self.submit(cx, OpKind::Trash, paths, None),
            Some(Target::Folder(dir) | Target::Body(dir)) => {
                self.submit_to(cx, if copy { OpKind::Copy } else { OpKind::Drop }, paths, dir, None, Vec::new());
            }
            None => {}
        }
    }
}
