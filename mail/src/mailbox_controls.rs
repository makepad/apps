//! Window controls are projections of the mailbox. Only this view changes the
//! active account, query, selected row, draft or reading preferences.
use super::*;

pub(super) struct SwitchAccount {
    pub(super) email: String,
    pub(super) after: AfterSwitch,
}

pub(super) enum AfterSwitch {
    Read(Arc<MessageSummary>),
    Compose(LocalDraft),
    SetPrimary,
}

impl MailboxView {
    pub fn attach_caption(&mut self, cx: &mut Cx, caption: WidgetRef) {
        self.caption = caption;
        self.update_actions(cx);
    }

    pub(super) fn account_summary(&self) -> String {
        if self.apple.is_some() { "On this Mac".into() } else { account_label(&self.accounts.accounts) }
    }

    pub(super) fn update_actions(&mut self, cx: &mut Cx) {
        self.caption.set_visible(cx, self.screen == Screen::Mailbox);
        let Some(mut bar) = self.caption.borrow_mut::<MailCaptionBar>() else { return };
        let writer = matches!(self.rhs, RhsMode::Writer { .. });
        let inspector = self.center == CenterMode::VirtualSheet && !writer && self.rhs != RhsMode::Empty;
        let message = self.selected_message.as_ref().filter(|_| self.rhs == RhsMode::Reader);
        let (sidebar, list, narrow) = self.columns;
        let saving = match (self.sending_active(), self.draft_dirty, narrow) {
            (true, ..) => "Sending…",
            (false, true, false) => "Local draft · Saving…",
            (false, true, true) => "Saving…",
            (false, false, false) => "Local draft · Saved",
            (false, false, true) => "Saved",
        };
        let connection = if self.needs_reauth { "Session expired" }
            else if self.inbox_demo.is_some() { "Offline sample" }
            else if self.is_gmail() { "Connected" } else { "Local" };
        bar.set_state(cx, MailCaptionState {
            sidebar, list, narrow, writer, inspector,
            title: self.caption_title.clone(),
            counts: self.caption_counts.clone(),
            query: self.query.clone(),
            mailbox: if inspector { self.view.label(cx, ids!(mailbox)).text() } else { String::new() },
            settings: self.settings_open,
            status: format!("{} · {connection}", self.account_summary()),
            warning: self.needs_reauth,
            syncing: self.syncing || self.loading_older.is_some(),
            unread_filter: self.unread_filter,
            help_open: self.help_open,
            can_write: self.can_write(),
            gmail: self.is_gmail(),
            selected: message.is_some() && self.smart.inspected.is_none(),
            starred: message.is_some_and(|row| row.starred),
            unread: message.is_some_and(|row| row.unread),
            open_mail: (!self.is_gmail() || inspector) && message.is_some_and(|row| !row.message_id.is_empty() || inspector),
            draft_state: if writer { format!("{saving} · {NEVER_SYNCED}") } else { String::new() },
            discard_armed: self.discard_armed,
            sending: self.sending_active(),
            can_send: self.sending.is_none() && self.checking_sent.is_none() && self.inbox_demo.is_none(),
        });
    }

    pub fn caption_action(&mut self, cx: &mut Cx, action: MailCaptionAction) {
        use MailCaptionAction as A;
        if self.screen != Screen::Mailbox || self.signing_out.is_some() || self.auth.is_some()
            || self.switching.is_some() || self.opening.is_some() || self.restart.is_some()
            || self.view.modal(cx, ids!(sign_out_modal)).is_open() || self.view.modal(cx, ids!(smart_modal)).is_open()
            || self.view.modal(cx, ids!(ai_lan_modal)).is_open()
        {
            return;
        }
        if self.help_open && !matches!(action, A::ToggleTips) {
            self.help_open = false;
            self.view.widget(cx, ids!(help)).set_visible(cx, false);
        }
        match action {
            A::ToggleSettings => self.set_settings(cx, !self.settings_open),
            _ if self.settings_open => return,
            A::ToggleSidebar => {
                self.sidebar_closed = !self.sidebar_closed;
                self.layout_columns(cx);
            }
            A::Refresh => {
                self.pending.retain(|r| !matches!(r, Request::Refresh));
                self.pending.push_back(Request::Refresh);
                self.syncing = true;
            }
            A::ToggleTips => {
                self.help_open = !self.help_open;
                self.view.widget(cx, ids!(help)).set_visible(cx, self.help_open);
            }
            A::FilterUnread => {
                self.unread_filter = !self.unread_filter;
                self.reset_list = true;
                self.queue_search();
            }
            A::Search(query) => {
                self.query = query;
                self.reset_list = true;
                if self.drafts_selected() { self.drafts_changed(cx); } else { self.queue_search(); }
            }
            A::Compose => self.write_new(cx),
            A::Send if self.inbox_demo.is_none() => self.send_draft(cx),
            A::KeepDraft => self.keep_draft(cx),
            A::Discard => self.discard_draft(cx),
            A::CloseInspector => self.close_inspector(cx),
            A::OpenMail => {
                if let Some(open) = &self.smart.inspected {
                    let key = open.link.msg_key.clone();
                    self.leave_sheet(cx);
                    self.open_folder_row(cx, FolderItem::smart("all", "All Mail", "", id!(Archive), 0));
                    self.pending.push_back(Request::FindMessage(key));
                } else if let Some(message) = &self.selected_message {
                    cx.open_url(&format!("message:{}", uri_component(&message.message_id)), OpenUrlInPlace::Yes);
                }
            }
            _ if self.selected_message.is_none() || self.smart.inspected.is_some() => return,
            A::Reply => self.answer_selected(cx, DraftKind::Reply),
            A::ReplyAll => self.answer_selected(cx, DraftKind::ReplyAll),
            A::Forward => self.answer_selected(cx, DraftKind::Forward),
            A::Archive => self.modify_selected(MailMutation::Archive),
            A::Trash => self.modify_selected(MailMutation::Trash),
            A::Junk => self.modify_selected(MailMutation::Junk),
            A::ToggleStar => self.modify_selected(MailMutation::SetStarred(!self.selected_message.as_ref().unwrap().starred)),
            A::ToggleRead => self.modify_selected(MailMutation::SetUnread(!self.selected_message.as_ref().unwrap().unread)),
            A::None | A::Send => {}
        }
        self.update_actions(cx);
    }

    pub(super) fn set_settings(&mut self, cx: &mut Cx, open: bool) {
        if self.settings_open == open { return; }
        self.settings_open = open;
        self.view.widget(cx, ids!(chrome)).set_visible(cx, !open && self.screen == Screen::Mailbox);
        self.view.widget(cx, ids!(mail_settings)).set_visible(cx, open);
        if open {
            self.close_ac(cx);
        }
        self.show_auth_notice(cx);
        self.update_actions(cx);
    }

    pub(super) fn refresh_settings(&self, cx: &mut Cx) {
        if !self.settings_open { return; }
        let settings = self.view.widget(cx, ids!(mail_settings));
        let Some(mut view) = settings.borrow_mut::<MailSettingsView>() else { return };
        let cache = match (&self.gmail, &self.account) {
            (Some(env), Some(account)) => account.transport.cache_path(env.accounts.cache_path_for(&account.email)),
            _ => self.apple.as_ref().map(|cfg| cfg.cache.clone()).unwrap_or_default(),
        };
        view.set_state(cx, MailSettingsState {
            accounts: &self.accounts,
            active_email: &self.account_email(),
            expired: self.needs_reauth,
            can_manage: self.gmail.is_some() && self.inbox_demo.is_none(),
            indexed: self.page.active_indexed,
            status: if self.status.is_empty() { "Ready" } else { &self.status },
            cache_path: &cache.to_string_lossy(),
            older_available: self.older_available,
            loading_older: self.loading_older.is_some(),
            preferences: self.preferences,
            bookkeeping: self.bookkeeping,
            ai_mailboxes: self.smart.mailboxes.len(),
            auth: self.auth_feedback(),
        });
    }

    pub(super) fn open_books(&mut self, cx: &mut Cx) {
        if let Some(context) = self.bookkeeping_context() {
            cx.widget_action(self.widget_uid(), MailboxViewAction::OpenBookkeeping(context));
        }
    }

    pub(super) fn settings_action(&mut self, cx: &mut Cx, action: MailSettingsAction) {
        use MailSettingsAction as A;
        let mut prefs = self.preferences;
        match action {
            A::None => return,
            A::Bookkeeping => self.open_books(cx),
            A::AutoDark(on) => prefs.auto_dark = on,
            A::ReadingFont(font) => prefs.reading_font = font,
            A::TextScale(scale) => prefs.text_scale = scale,
            A::BlockRemoteImages(on) => prefs.block_remote_images = on,
            A::LoadOlder => self.toggle_older(cx),
            A::CancelAuth => self.cancel_sign_in(cx),
            A::CopyAuthLink => self.copy_sign_in_link(cx),
            A::DismissAuthNotice => self.dismiss_auth_notice(cx),
            _ if self.auth.is_some() || self.signing_out.is_some() || self.inbox_demo.is_some() => return,
            A::SignOut(email) => {
                let Some(account) = self.accounts.accounts.iter().find(|a| a.email == email) else { return };
                self.disconnecting = Some(account.clone());
                self.begin_sign_out(cx, false);
            }
            A::SetPrimary(email) => {
                if !self.accounts.accounts.iter().any(|a| a.email == email) { return; }
                self.switch_account(cx, SwitchAccount { email, after: AfterSwitch::SetPrimary });
            }
            // A sign-in started here stays here, where its feedback shows.
            A::AddAccount => {
                self.transport = Transport::GmailRest;
                self.authorize(cx, self.account.clone(), true);
            }
            A::Transport(ref email, _) | A::Reauthorize(ref email) => {
                let Some(account) = self.accounts.accounts.iter().find(|a| a.email == *email).cloned() else { return };
                self.transport = match action {
                    A::Transport(_, transport) if transport == account.transport => return,
                    A::Transport(_, transport) => transport,
                    _ => account.transport,
                };
                self.authorize(cx, Some(account), false);
            }
        }
        if prefs != self.preferences {
            let old = std::mem::replace(&mut self.preferences, prefs);
            self.preference_dirty = true;
            self.poll_preferences(cx);
            if prefs.reading_font != old.reading_font || prefs.text_scale != old.text_scale {
                self.apply_typography(cx);
                if let Some(rich) = self.shown_rich.clone() {
                    self.show_rich_body(cx, rich);
                }
            } else if prefs.auto_dark != old.auto_dark && self.shown_rich.is_some() {
                self.view.widget(cx, ids!(rich_body)).as_static_html_view().set_color_scheme(cx, self.paper_scheme());
            }
            self.refresh_settings(cx);
            self.view.redraw(cx);
        }
    }

    pub(super) fn paper_scheme(&self) -> ColorSchemeMode {
        if self.preferences.auto_dark { AUTO_DARK } else { ColorSchemeMode::Original }
    }

    pub(super) fn preference_dir(&self) -> Option<&Path> {
        self.gmail.as_ref().map(|env| env.accounts.mail_dir()).or_else(|| self.apple.as_ref()?.cache.parent())
    }

    // One writer in flight. A burst of shortcuts coalesces into the latest
    // value, so a slower earlier save cannot overwrite a later choice.
    pub(super) fn poll_preferences(&mut self, cx: &mut Cx) {
        if let Some(task) = &mut self.preference_write {
            let Some(result) = task.try_take() else { return };
            self.preference_write = None;
            if !matches!(result, Ok(Ok(()))) {
                self.status = "Could not save reading preferences".into();
                self.show_status(cx);
            }
        }
        if !self.preference_dirty { return; }
        let Some(dir) = self.preference_dir().map(Path::to_owned) else { return };
        let prefs = self.preferences;
        if let Ok(task) = cx.task_pool().submit_named(Class::Interactive, "mail-preferences", move || prefs.save(&dir)) {
            self.preference_write = Some(task);
            self.preference_dirty = false;
        }
    }

    pub(super) fn finish_preferences(&mut self) {
        if let Some(task) = self.preference_write.take() {
            self.preference_dirty |= !matches!(task.join(), Ok(Ok(())));
        }
        if let Some(dir) = self.preference_dir().filter(|_| self.preference_dirty) {
            if let Err(error) = self.preferences.save(dir) { log!("mail: could not save preferences ({error})"); }
        }
    }

    pub(super) fn apply_typography(&mut self, cx: &mut Cx) {
        let scale = self.preferences.text_scale.ui_scale();
        for (path, size) in [(ids!(from), READER_FROM_PT), (ids!(to), READER_META_PT), (ids!(subject), READER_SUBJECT_PT)] {
            if let Some(mut html) = self.view.html(cx, path).borrow_mut() {
                html.text_flow.font_size = size * scale;
            }
        }
        for path in [ids!(reader_date), ids!(reader_date_below)] {
            if let Some(mut label) = self.view.label(cx, path).borrow_mut() {
                label.draw_text.text_style.font_size = READER_META_PT * scale;
            }
        }
        if let Some(mut html) = self.view.html(cx, ids!(reader.body)).borrow_mut() {
            self.preferences.apply_body(&mut html, &self.reading_sans);
        }
    }

    pub(super) fn owns(&self, message: &MessageSummary) -> bool {
        message.account.as_deref().is_none_or(|email| self.account.as_ref().is_some_and(|a| a.email.eq_ignore_ascii_case(email)))
    }

    pub(super) fn include_saved_caches(&mut self, store: &AccountConfigStore, active: &str) {
        let caches: Vec<_> = self.accounts.accounts.iter().filter(|a| !a.email.eq_ignore_ascii_case(active)).map(|a| {
            (a.transport.cache_path(store.cache_path_for(&a.email)), a.transport.source_id(&a.email))
        }).collect();
        if !caches.is_empty() { self.pending.push_back(Request::IncludeCaches(caches)); }
    }

    pub(super) fn switch_account(&mut self, cx: &mut Cx, target: SwitchAccount) {
        if self.auth.is_some() || self.sending.is_some() || self.signing_out.is_some() || self.switching.is_some()
            || self.delivery_locked || !self.close_writer(cx, false)
        {
            self.status = "Finish the current operation before switching accounts.".into();
            self.show_status(cx);
            return;
        }
        self.set_settings(cx, false);
        self.switching = Some(target);
        self.set_older(cx, false);
        self.all_mail_total = None;
        self.mailbox_catalog = Default::default();
        self.local = None;
        self.seeder = None;
        self.contact_work.clear();
        self.close_inspector(cx);
        self.clear_rich_body(cx);
        self.draft_rows.clear();
        self.account = None;
        self.gmail_client = None;
        self.restart(cx, false);
    }

    pub(super) fn finish_switch(&mut self, cx: &mut Cx) {
        if let Some(target) = self.switching.take().filter(|target| target.email.eq_ignore_ascii_case(&self.account_email())) {
            match target.after {
                AfterSwitch::Read(message) => self.select(cx, message),
                AfterSwitch::Compose(draft) if self.can_write() => {
                    let empty = draft.to.is_empty() && draft.cc.is_empty() && draft.subject.is_empty() && draft.body_plain.is_empty();
                    self.open_draft(cx, draft, true);
                    self.draft_fresh = empty;
                }
                _ => {}
            }
        }
        self.show_status(cx);
    }

    pub(super) fn cycle_sender(&mut self, cx: &mut Cx) {
        let accounts = &self.accounts.accounts;
        if accounts.len() < 2 || self.delivery_locked { return; }
        let Some(index) = accounts.iter().position(|a| a.email == self.account_email()) else { return };
        let email = accounts[(index + 1) % accounts.len()].email.clone();
        self.sync_form(cx);
        let Some(mut draft) = self.active_draft.clone() else { return };
        let Ok(blank) = LocalDraft::new_blank(now_secs()) else { return };
        // A saved draft belongs to its original account. Carry the text,
        // never a provider's thread or submission ID, across that boundary.
        draft.id = blank.id;
        draft.thread_id.clear();
        self.switch_account(cx, SwitchAccount { email, after: AfterSwitch::Compose(draft) });
    }

    /// The sample uses the same worker, databases, query and reader as Gmail.
    /// No client, system credentials or network transport is created.
    pub fn configure_inbox_demo(&mut self, dir: PathBuf) {
        self.configure_gmail_with(GmailEnv {
            accounts: AccountConfigStore::new(dir.join("accounts.json")),
            credentials: Arc::new(MemoryCredentialStore::new()),
            api: GmailEndpoints::default(),
            oauth: OAuthEndpoints::default(),
        });
        self.inbox_demo = Some(dir);
    }

    pub(super) fn open_demo(&mut self, cx: &mut Cx) {
        let Some(env) = self.gmail.clone() else { return };
        let Some(account) = self.switching.as_ref().and_then(|target| self.accounts.accounts.iter().find(|a| a.email == target.email))
            .or_else(|| self.accounts.active()).cloned() else { return };
        self.screen = Screen::Mailbox;
        self.view.widget(cx, ids!(sign_in)).set_visible(cx, false);
        self.view.widget(cx, ids!(chrome)).set_visible(cx, true);
        let cache = env.accounts.cache_path_for(&account.email);
        let source = crate::inbox_demo::CachedSource(account.transport.source_id(&account.email));
        self.local = LocalComposeStore::open(&env.accounts.local_db_path_for(&account.email)).ok();
        self.account = Some(account.clone());
        self.reload_drafts(cx);
        self.include_saved_caches(&env.accounts, &account.email);
        self.install_worker(cx, |cx| MailWorker::spawn_source(cx, Box::new(source), cache));
        self.finish_switch(cx);
    }
}
