//! Settings are a projection of the mailbox. Account actions carry an address
//! so an asynchronous change of the active account cannot redirect a click.
use crate::{
    credentials::{AccountsConfig, SavedAccount},
    gmail::Transport,
    preferences::{MailPreferences, ReadingFont, TextScale, READER_FROM_PT, READER_SUBJECT_PT},
};
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.MailSettingsViewBase = #(MailSettingsView::register_widget(vm))
    let muted = mix(#(crate::view::secondary_text_color(vm)), theme.color_text, 0.23)
    let rail = mix(theme.color_bg_app, theme.color_text, 0.035)
    let surface = mix(theme.color_bg_app, theme.color_text, 0.055)
    let line = mix(theme.color_bg_app, theme.color_text, 0.11)
    let hover = mix(theme.color_bg_app, theme.color_text, 0.16)
    let selected = mix(theme.color_bg_app, theme.color_focus, 0.25)
    let danger = mix(theme.color_error, theme.color_text, 0.22)
    let success = mix(#x24bb79, theme.color_text, 0.26)

    let Text = Label{width: Fill height: Fit padding: 0 draw_text +: {color: theme.color_text wrap: Words text_style: theme.font_regular{font_size: 9.75}}}
    let Detail = Text{draw_text +: {color: muted text_style: theme.font_regular{font_size: 9}}}
    let Strong = Text{draw_text.text_style: theme.font_bold{font_size: 9.75}}
    let Title = Strong{draw_text.text_style: theme.font_bold{font_size: 12.75}}
    let Small = Detail{width: Fit draw_text.text_style: theme.font_bold{font_size: 8.25}}
    let Row = View{width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 10}
    let Stack = View{width: Fill height: Fit flow: Down spacing: 3}
    let Rule = SolidView{width: Fill height: 1 draw_bg.color: line}
    let Card = RoundedView{width: Fill height: Fit flow: Down spacing: 8 padding: 12
        draw_bg +: {border_radius: 12 border_size: 1 border_color: line color: surface}
    }
    let InsetRow = RoundedView{width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 8
        padding: Inset{left: 10 right: 10 top: 8 bottom: 8} draw_bg +: {border_radius: 8 color: theme.color_bg_app}
    }
    let Badge = RoundedView{width: Fit height: 18 padding: Inset{left: 7 right: 7} align: Align{x: 0.5 y: 0.5}
        draw_bg +: {color: line border_radius: 9}
    }
    let Action = ButtonFlat{height: 26 width: Fit margin: 0 padding: Inset{left: 11 right: 11} align: Align{x: 0.5 y: 0.5}
        draw_text +: {color: theme.color_text color_hover: theme.color_text color_focus: theme.color_text text_style: theme.font_regular{font_size: 9}}
        draw_bg +: {border_size: 0 border_radius: 13 color: line color_hover: hover color_focus: selected color_down: selected}
    }
    let Primary = Action{
        draw_bg +: {color: theme.color_focus color_hover: mix(theme.color_focus, theme.color_text, 0.12) color_focus: theme.color_focus color_down: mix(theme.color_focus, #x000000, 0.15) color_disabled: mix(theme.color_focus, theme.color_bg_app, 0.3)}
        draw_text +: {color: #xffffff color_focus: #xffffff color_hover: #xffffff color_down: #xffffff color_disabled: #xffffff text_style: theme.font_bold{font_size: 9}}
    }
    let Segments = RoundedView{width: Fit height: 28 flow: Right align: Align{y: 0.5} spacing: 1 padding: 2
        draw_bg +: {color: theme.color_bg_app border_radius: 9 border_color: line border_size: 1}
    }
    let Segment = RadioButtonTabFlat{
        width: Fit height: 24 margin: 0 padding: Inset{left: 10 right: 10} align: Align{x: 0.5 y: 0.5}
        icon_walk: Walk{width: 0 height: 0} label_walk: Walk{width: Fit height: Fit margin: 0}
        draw_text +: {color: muted color_active: theme.color_text color_hover: theme.color_text color_focus: theme.color_text text_style: theme.font_regular{font_size: 9}}
        draw_bg +: {
            color: #0000 color_hover: line color_active: selected border_color_focus: theme.color_focus border_radius: 6
            // Disabled transports still identify the account's saved protocol.
            pixel: fn() {
                let sdf = Sdf2d.viewport(self.pos * self.rect_size)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, self.border_radius)
                sdf.fill_keep(self.color.mix(self.color_hover, self.hover).mix(self.color_active, self.active))
                sdf.stroke(self.border_color_focus * self.focus, 1.0)
                return sdf.result
            }
        }
    }
    let Tab = Segment{width: Fill height: 26 align: Align{x: 0.0 y: 0.5}
        draw_bg +: {border_radius: 7}
        draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 9.75}}
    }
    // One line under the Accounts title: what a sign-in is doing or came to.
    let Feedback = RoundedView{visible: false width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
        padding: Inset{left: 10 right: 3 top: 4 bottom: 4} draw_bg +: {border_radius: 8}
    }
    let FeedbackText = Text{max_lines: 2 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 9}}
    let FeedbackAction = Action{height: 22 padding: Inset{left: 9 right: 9}}
    let Switch = ToggleFlat{width: 34 height: 22 margin: 0 padding: 0 text: "" align: Align{y: 0.5}
        draw_bg +: {size: 20 pill_aspect: 1.7 border_size: 0 border_radius: 5 knob_inset: 2
            color: hover color_hover: mix(hover, theme.color_text, 0.1) color_active: theme.color_focus
            mark_color: #xffffff mark_color_hover: #xffffff mark_color_active: #xffffff mark_color_active_hover: #xffffff
        }
    }

    mod.widgets.MailSettingsView = set_type_default() do mod.widgets.MailSettingsViewBase{
        width: Fill height: Fill flow: Right spacing: 0 align: Align{y: 0.5}
        show_bg: true draw_bg.color: theme.color_bg_app
        reading_sans: theme.font_regular{}
        SolidView{width: 220 height: Fill flow: Down spacing: 4 padding: Inset{left: 10 right: 10 top: 12 bottom: 12} draw_bg.color: rail
            Small{text: "MAIL SETTINGS" margin: Inset{left: 10 bottom: 4} draw_text.text_style: theme.font_bold{font_size: 8.25}}
            View{width: Fill height: 26 flow: Overlay
                accounts_tab := Tab{text: "Accounts"}
                Row{height: 26 align: Align{x: 1.0 y: 0.5} padding: Inset{right: 6}
                    Badge{account_count := Small{draw_text.color: theme.color_text}}
                }
            }
            View{width: Fill height: 26 flow: Overlay
                sync_tab := Tab{text: "Sync & Local Cache"}
                Row{height: 26 align: Align{x: 1.0 y: 0.5} padding: Inset{right: 6}
                    Badge{index_count := Small{draw_text.color: theme.color_text}}
                }
            }
            appearance_tab := Tab{text: "Reading & Appearance"}
            tools_tab := Tab{text: "Bookkeeping & AI"}
            View{width: Fill height: Fill}
            Rule{}
            Stack{padding: Inset{left: 10 top: 6}
                Small{text: "Makepad Mail · Local-first"}
                Detail{text: "Zero cloud proxy · SQLite FTS5" draw_text.text_style: theme.font_regular{font_size: 8.25}}
            }
        }
        SolidView{width: 1 height: Fill draw_bg.color: line}
        canvas := ScrollYView{width: Fill height: Fill flow: Down padding: Inset{left: 32 right: 32 top: 22 bottom: 24}
            accounts_page := Stack{width: Fill{max: 760.} spacing: 12
                Row{
                    Stack{
                        Title{text: "Accounts"}
                        // The intro, or the sign-in's feedback in its place: the
                        // line keeps one height, so a click moves no account card.
                        View{width: Fill height: 38 flow: Overlay
                            accounts_intro := Detail{max_lines: 2 text_overflow: Ellipsis text: "Connect one or more Gmail or IMAP accounts into a single searchable unified inbox."}
                            auth_waiting := Feedback{draw_bg +: {color: mix(theme.color_bg_app, theme.color_focus, 0.14)}
                                FeedbackText{text: "Waiting for Google sign-in…"}
                                auth_copy := FeedbackAction{visible: false text: "Copy Link"}
                                auth_cancel := FeedbackAction{text: "Cancel"}
                            }
                            auth_success := Feedback{draw_bg +: {color: mix(theme.color_bg_app, #x24bb79, 0.14)}
                                auth_success_text := FeedbackText{draw_text +: {color: success}}
                                auth_dismiss_success := FeedbackAction{text: "Dismiss"}
                            }
                            auth_error := Feedback{draw_bg +: {color: mix(theme.color_bg_app, theme.color_error, 0.12)}
                                auth_error_text := FeedbackText{draw_text +: {color: danger}}
                                auth_dismiss_error := FeedbackAction{text: "Dismiss"}
                            }
                        }
                    }
                    add_account := Primary{text: "+ Add Account"}
                }
                empty_accounts := Card{Detail{text: "No mail accounts connected."}}
                account_cards := FlatList{width: Fill height: Fit flow: Down spacing: 10
                    Account := Card{
                        Row{
                            account_avatar := RoundedView{width: 34 height: 34 align: Align{x: 0.5 y: 0.5} draw_bg +: {color: selected border_radius: 17}
                                account_initials := Strong{width: Fit}
                            }
                            Stack{
                                Row{spacing: 8
                                    email := Strong{width: Fit{max: FitBound.Rel{base: Base.Parent factor: 0.6}} max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_bold{font_size: 9.75}}
                                    account_badge := Badge{draw_bg +: {color: mix(theme.color_bg_app, #x24bb79, 0.14)}
                                        account_state := Small{draw_text.color: success}
                                    }
                                    expired := Badge{draw_bg +: {color: mix(theme.color_bg_app, theme.color_warning, 0.14)}
                                        Small{text: "Session expired" draw_text.color: theme.color_warning}
                                    }
                                }
                                transport_detail := Detail{max_lines: 1 text_overflow: Ellipsis}
                            }
                            set_primary := Action{text: "Set Primary"}
                            sign_out := Action{text: "Sign out"
                                draw_bg +: {color: mix(theme.color_bg_app, theme.color_error, 0.10) color_hover: mix(theme.color_bg_app, theme.color_error, 0.20)}
                                draw_text +: {color: danger color_hover: danger color_focus: danger}
                            }
                        }
                        Rule{}
                        Row{
                            Stack{
                                Strong{text: "Mail Transport"}
                                Detail{text: "Changing transport requires signing in again."}
                            }
                            Segments{
                                gmail_rest := Segment{text: "Gmail API (REST)"}
                                smtp_imap := Segment{text: "SMTP & IMAP"}
                            }
                        }
                        InsetRow{
                            Stack{
                                Strong{text: "Google OAuth credentials" draw_text.text_style: theme.font_bold{font_size: 9.75}}
                                credentials := Detail{}
                            }
                            reauthorize := Action{text: "Re-authorize"}
                        }
                    }
                }
                unified_note := Detail{text: "All Inboxes searches the local caches of all your accounts. Use account: followed by an email address to narrow the results. Only one account syncs at a time. Opening a message switches sync to that account."}
            }
            sync_page := Stack{visible: false width: Fill{max: 760.} spacing: 12
                Title{text: "Sync & Local Cache"}
                Card{
                    Row{
                        Stack{
                            indexed := Strong{}
                            status := Detail{}
                        }
                        load_older := Primary{visible: false text: "Load all older"}
                    }
                    Rule{}
                    Stack{
                        Strong{text: "Cache location"}
                        cache_path := Detail{draw_text.text_style: theme.font_code{font_size: 9}}
                    }
                }
            }
            appearance_page := Stack{visible: false width: Fill{max: 760.} spacing: 12
                Title{text: "Reading & Appearance"}
                Card{
                    Row{
                        Stack{
                            Strong{text: "Auto-Dark HTML Emails"}
                            Detail{text: "Adapt bright email backgrounds to dark mode. Choose Original in the reader to switch back."}
                        }
                        auto_dark := Switch{}
                    }
                    Rule{}
                    Row{
                        Stack{
                            Strong{text: "Block External Tracking Images"}
                            Detail{text: "The offline reader cannot fetch remote images, even when this setting is off."}
                        }
                        block_images := Switch{}
                    }
                }
                Card{
                    Strong{text: "Typography"}
                    Row{
                        Text{text: "Message Font"}
                        Segments{
                            font_sans := Segment{text: "Sans"}
                            font_serif := Segment{text: "Serif"}
                            font_mono := Segment{text: "Mono"}
                        }
                    }
                    Row{
                        Text{text: "Text Size"}
                        Segments{
                            size_compact := Segment{text: "Compact"}
                            size_default := Segment{text: "Default"}
                            size_large := Segment{text: "Large"}
                            size_extra := Segment{text: "Extra Large"}
                        }
                    }
                    Rule{}
                    Small{text: "PREVIEW"}
                    InsetRow{flow: Down align: Align{x: 0.0} spacing: 5 padding: 12
                        preview_sender := Strong{text: "Morgan Chen"}
                        preview_subject := Title{text: "Photos from Saturday"}
                        preview_body := Html{width: Fill height: Fit padding: 0 paragraph_margin: Inset{} font_color: theme.color_text
                            text_style_serif: TextFlow.text_style_serif
                            body: "I found a few more photos from the trip. My favorite is the one of us waiting for the ferry in the rain."
                        }
                    }
                }
            }
            tools_page := Stack{visible: false width: Fill{max: 760.} spacing: 12
                Title{text: "Bookkeeping & AI"}
                Card{
                    Row{
                        Stack{
                            Strong{text: "Bookkeeping & VAT"}
                            Detail{text: "Review invoices and receipts in a separate window."}
                        }
                        open_books := Primary{text: "Open Bookkeeping & VAT"}
                    }
                    Rule{}
                    Strong{text: "AI Mailboxes"}
                    ai_summary := Detail{}
                }
            }
        }
    }
}

pub struct MailSettingsState<'a> {
    pub accounts: &'a AccountsConfig,
    pub active_email: &'a str,
    pub expired: bool,
    pub can_manage: bool,
    pub indexed: usize,
    pub status: &'a str,
    pub cache_path: &'a str,
    pub older_available: bool,
    pub loading_older: bool,
    pub preferences: MailPreferences,
    pub bookkeeping: bool,
    pub ai_mailboxes: usize,
    pub auth: AuthFeedback<'a>,
}

/// What the Accounts page says about a sign-in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthFeedback<'a> {
    #[default]
    Idle,
    /// Under way; `link` once its page can be copied for a browser.
    Waiting { link: bool },
    Success(&'a str),
    Error(&'a str),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MailSettingsAction {
    #[default]
    None,
    AddAccount,
    Transport(String, Transport),
    Reauthorize(String),
    SetPrimary(String),
    SignOut(String),
    LoadOlder,
    AutoDark(bool),
    ReadingFont(ReadingFont),
    TextScale(TextScale),
    BlockRemoteImages(bool),
    Bookkeeping,
    CancelAuth,
    CopyAuthLink,
    DismissAuthNotice,
}

impl MailSettingsAction {
    /// The sign-in feedback's buttons, which answer even while the mailbox reopens.
    pub fn is_sign_in_feedback(&self) -> bool {
        matches!(self, Self::CancelAuth | Self::CopyAuthLink | Self::DismissAuthNotice)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    Accounts,
    Sync,
    Appearance,
    Tools,
}

pub fn account_label(accounts: &[SavedAccount]) -> String {
    match accounts {
        [] => "No accounts".into(),
        [only] => only.email.clone(),
        many => format!("{} accounts", many.len()),
    }
}

/// How Settings and the sign-in feedback name a mail transport.
pub fn transport_label(transport: Transport) -> &'static str {
    match transport {
        Transport::GmailRest => "Gmail API",
        Transport::GmailSmtpImap => "SMTP & IMAP",
    }
}

/// Space adjacent accounts around the colour wheel without a fixed palette limit.
pub fn account_color(index: usize) -> Vec4f {
    let hue = (0.59 + index as f64 * 0.381_966_011_25).fract();
    Vec4f::from_hsva(vec4(hue as f32, 0.76, 0.85, 1.0))
}

const TABS: [(SettingsTab, &[LiveId], &[LiveId]); 4] = [
    (SettingsTab::Accounts, ids!(accounts_tab), ids!(accounts_page)),
    (SettingsTab::Sync, ids!(sync_tab), ids!(sync_page)),
    (SettingsTab::Appearance, ids!(appearance_tab), ids!(appearance_page)),
    (SettingsTab::Tools, ids!(tools_tab), ids!(tools_page)),
];
const FONTS: [(ReadingFont, &[LiveId]); 3] = [
    (ReadingFont::Sans, ids!(font_sans)),
    (ReadingFont::Serif, ids!(font_serif)),
    (ReadingFont::Mono, ids!(font_mono)),
];
const SIZES: [(TextScale, &[LiveId]); 4] = [
    (TextScale::Compact, ids!(size_compact)),
    (TextScale::Default, ids!(size_default)),
    (TextScale::Large, ids!(size_large)),
    (TextScale::ExtraLarge, ids!(size_extra)),
];

#[derive(Script, ScriptHook, Widget)]
pub struct MailSettingsView {
    #[deref]
    view: View,
    #[live]
    reading_sans: TextStyle,
    #[rust]
    tab: SettingsTab,
    #[rust]
    cards: Vec<(String, WidgetRef)>,
    #[rust]
    can_manage: bool,
}

impl MailSettingsView {
    pub fn show_tab(&mut self, cx: &mut Cx, tab: SettingsTab) {
        if self.tab != tab {
            self.view.view(cx, ids!(canvas)).set_scroll_pos(cx, dvec2(0.0, 0.0));
            self.tab = tab;
        }
        for (page, button, content) in TABS {
            let on = page == tab;
            self.view.radio_button(cx, button).set_active(cx, on, Animate::No);
            self.view.widget(cx, content).set_visible(cx, on);
        }
        self.view.redraw(cx);
    }

    pub fn set_state(&mut self, cx: &mut Cx, state: MailSettingsState<'_>) {
        self.can_manage = state.can_manage;
        if !self.view.radio_button(cx, ids!(accounts_tab)).active(cx) && self.tab == SettingsTab::Accounts {
            self.show_tab(cx, self.tab);
        }
        let accounts = &state.accounts.accounts;
        self.view.label(cx, ids!(account_count)).set_text(cx, &accounts.len().to_string());
        self.view.label(cx, ids!(index_count)).set_text(cx, &state.indexed.to_string());
        self.view.widget(cx, ids!(empty_accounts)).set_visible(cx, accounts.is_empty());
        self.view.widget(cx, ids!(unified_note)).set_visible(cx, accounts.len() > 1);
        let (waiting, link, success, error) = match state.auth {
            AuthFeedback::Idle => (false, false, "", ""),
            AuthFeedback::Waiting { link } => (true, link, "", ""),
            AuthFeedback::Success(text) => (false, false, text, ""),
            AuthFeedback::Error(text) => (false, false, "", text),
        };
        self.view.widget(cx, ids!(accounts_intro)).set_visible(cx, state.auth == AuthFeedback::Idle);
        self.view.widget(cx, ids!(auth_waiting)).set_visible(cx, waiting);
        self.view.widget(cx, ids!(auth_copy)).set_visible(cx, link);
        self.view.widget(cx, ids!(auth_success)).set_visible(cx, !success.is_empty());
        self.view.label(cx, ids!(auth_success_text)).set_text(cx, success);
        self.view.widget(cx, ids!(auth_error)).set_visible(cx, !error.is_empty());
        self.view.label(cx, ids!(auth_error_text)).set_text(cx, error);
        self.view.button(cx, ids!(add_account)).set_enabled(cx, state.can_manage && !waiting);
        self.cards.clear();
        if let Some(mut list) = self.view.flat_list(cx, ids!(account_cards)).borrow_mut() {
            for (index, account) in accounts.iter().enumerate() {
                let Some(card) = list.item(cx, LiveId::from_str(&account.email), id!(Account)) else { continue };
                Self::bind_account(cx, &card, &state, index, account);
                self.cards.push((account.email.clone(), card));
            }
            list.items.retain_visible();
        }
        self.view.label(cx, ids!(indexed)).set_text(cx, &format!("{} messages indexed", state.indexed));
        self.view.label(cx, ids!(status)).set_text(cx, state.status);
        self.view.label(cx, ids!(cache_path)).set_text(cx, if state.cache_path.is_empty() { "In memory" } else { state.cache_path });
        let older = self.view.button(cx, ids!(load_older));
        older.set_visible(cx, state.older_available);
        older.set_text(cx, if state.loading_older { "Stop loading" } else { "Load all older" });
        self.appearance(cx, state.preferences);
        self.view.button(cx, ids!(open_books)).set_enabled(cx, state.bookkeeping);
        let summary = match state.ai_mailboxes {
            0 => "Create a virtual mailbox with + New in the sidebar.".to_owned(),
            1 => "1 local virtual mailbox".to_owned(),
            n => format!("{n} local virtual mailboxes"),
        };
        self.view.label(cx, ids!(ai_summary)).set_text(cx, &summary);
        self.view.redraw(cx);
    }

    fn bind_account(cx: &mut Cx, card: &WidgetRef, state: &MailSettingsState<'_>, index: usize, account: &SavedAccount) {
        let active = account.email.eq_ignore_ascii_case(state.active_email);
        let primary = state.accounts.active_account.as_deref().is_some_and(|email| account.email.eq_ignore_ascii_case(email));
        let expired = active && state.expired;
        let color = account_color(index);
        if let Some(mut avatar) = card.view(cx, ids!(account_avatar)).borrow_mut() {
            avatar.draw_bg.set_dyn_instance(cx, id!(color), &[color.x, color.y, color.z, 0.18]);
        }
        let initials = account.email.split('@').next().unwrap_or("").chars().take(2).collect::<String>().to_uppercase();
        card.label(cx, ids!(account_initials)).set_text(cx, &initials);
        card.label(cx, ids!(account_initials)).set_text_color(cx, color);
        card.label(cx, ids!(email)).set_text(cx, &account.email);
        card.widget(cx, ids!(account_badge)).set_visible(cx, !expired);
        card.widget(cx, ids!(expired)).set_visible(cx, expired);
        let badge = match (active, primary) {
            (true, true) => "Connected · Primary",
            (true, false) => "Connected",
            (false, true) => "Primary",
            (false, false) => "Saved",
        };
        card.label(cx, ids!(account_state)).set_text(cx, badge);
        let transport = transport_label(account.transport);
        let detail = if active { format!("{transport} · {} local messages", state.indexed) } else { format!("{transport} · Sync paused") };
        card.label(cx, ids!(transport_detail)).set_text(cx, &detail);
        card.widget(cx, ids!(set_primary)).set_visible(cx, !primary && state.accounts.accounts.len() > 1);
        let credentials = if !state.can_manage {
            "Offline example · No credentials"
        } else if cfg!(target_os = "macos") {
            "Encrypted on this Mac · key in the login Keychain"
        } else {
            "Protected by the system credential store"
        };
        card.label(cx, ids!(credentials)).set_text(cx, credentials);
        for (path, mode) in [(ids!(gmail_rest), Transport::GmailRest), (ids!(smtp_imap), Transport::GmailSmtpImap)] {
            card.radio_button(cx, path).set_active(cx, mode == account.transport, Animate::No);
        }
        for path in [ids!(set_primary), ids!(sign_out), ids!(reauthorize), ids!(gmail_rest), ids!(smtp_imap)] {
            let widget = card.widget(cx, path);
            if widget.disabled(cx) == state.can_manage {
                widget.set_disabled(cx, !state.can_manage);
            }
        }
    }

    fn appearance(&mut self, cx: &mut Cx, prefs: MailPreferences) {
        for (path, on) in [(ids!(auto_dark), prefs.auto_dark), (ids!(block_images), prefs.block_remote_images)] {
            let toggle = self.view.check_box(cx, path);
            if toggle.active(cx) != on {
                toggle.set_active(cx, on, Animate::No);
            }
        }
        for (font, path) in FONTS {
            self.view.radio_button(cx, path).set_active(cx, prefs.reading_font == font, Animate::No);
        }
        for (size, path) in SIZES {
            self.view.radio_button(cx, path).set_active(cx, prefs.text_scale == size, Animate::No);
        }
        for (path, size) in [(ids!(preview_sender), READER_FROM_PT), (ids!(preview_subject), READER_SUBJECT_PT)] {
            if let Some(mut label) = self.view.label(cx, path).borrow_mut() {
                label.draw_text.text_style.font_size = size * prefs.text_scale.ui_scale();
            }
        }
        if let Some(mut html) = self.view.html(cx, ids!(preview_body)).borrow_mut() {
            prefs.apply_body(&mut html, &self.reading_sans);
        }
    }

    pub fn actions(&mut self, cx: &mut Cx, actions: &Actions) {
        for (tab, path, _) in TABS {
            if self.view.radio_button(cx, path).clicked(actions) {
                self.show_tab(cx, tab);
                return;
            }
        }
        let uid = self.widget_uid();
        match self.tab {
            SettingsTab::Accounts if self.can_manage => {
                if self.view.button(cx, ids!(add_account)).clicked(actions) {
                    cx.widget_action(uid, MailSettingsAction::AddAccount);
                }
                for (path, action) in [
                    (ids!(auth_cancel), MailSettingsAction::CancelAuth),
                    (ids!(auth_copy), MailSettingsAction::CopyAuthLink),
                    (ids!(auth_dismiss_success), MailSettingsAction::DismissAuthNotice),
                    (ids!(auth_dismiss_error), MailSettingsAction::DismissAuthNotice),
                ] {
                    if self.view.button(cx, path).clicked(actions) {
                        cx.widget_action(uid, action);
                    }
                }
                for (email, card) in &self.cards {
                    let action = if card.button(cx, ids!(sign_out)).clicked(actions) {
                        MailSettingsAction::SignOut(email.clone())
                    } else if card.button(cx, ids!(set_primary)).clicked(actions) {
                        MailSettingsAction::SetPrimary(email.clone())
                    } else if card.button(cx, ids!(reauthorize)).clicked(actions) {
                        MailSettingsAction::Reauthorize(email.clone())
                    } else if card.radio_button(cx, ids!(gmail_rest)).clicked(actions) {
                        // Keep showing the saved protocol until OAuth succeeds.
                        card.radio_button(cx, ids!(gmail_rest)).set_active(cx, false, Animate::No);
                        MailSettingsAction::Transport(email.clone(), Transport::GmailRest)
                    } else if card.radio_button(cx, ids!(smtp_imap)).clicked(actions) {
                        card.radio_button(cx, ids!(smtp_imap)).set_active(cx, false, Animate::No);
                        MailSettingsAction::Transport(email.clone(), Transport::GmailSmtpImap)
                    } else {
                        continue;
                    };
                    cx.widget_action(uid, action);
                    break;
                }
            }
            SettingsTab::Sync if self.view.button(cx, ids!(load_older)).clicked(actions) => {
                cx.widget_action(uid, MailSettingsAction::LoadOlder);
            }
            SettingsTab::Appearance => {
                if let Some(on) = self.view.check_box(cx, ids!(auto_dark)).changed(actions) {
                    cx.widget_action(uid, MailSettingsAction::AutoDark(on));
                }
                if let Some(on) = self.view.check_box(cx, ids!(block_images)).changed(actions) {
                    cx.widget_action(uid, MailSettingsAction::BlockRemoteImages(on));
                }
                for (font, path) in FONTS {
                    if self.view.radio_button(cx, path).clicked(actions) {
                        cx.widget_action(uid, MailSettingsAction::ReadingFont(font));
                    }
                }
                for (size, path) in SIZES {
                    if self.view.radio_button(cx, path).clicked(actions) {
                        cx.widget_action(uid, MailSettingsAction::TextScale(size));
                    }
                }
            }
            SettingsTab::Tools if self.view.button(cx, ids!(open_books)).clicked(actions) => {
                cx.widget_action(uid, MailSettingsAction::Bookkeeping);
            }
            _ => {}
        }
    }
}

impl Widget for MailSettingsView {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if !self.view.visible() {
            return;
        }
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            self.actions(cx, actions);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            if step.widget_uid() == self.view.flat_list(cx, ids!(account_cards)).widget_uid() {
                for (_, card) in &self.cards {
                    card.draw_all(cx, scope);
                }
            }
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(accounts: &AccountsConfig) -> MailSettingsState<'_> {
        MailSettingsState {
            accounts,
            active_email: "one@example.test",
            expired: false,
            can_manage: true,
            indexed: 25,
            status: "Synced",
            cache_path: "cache/mail.sqlite3",
            older_available: true,
            loading_older: false,
            preferences: MailPreferences::default(),
            bookkeeping: true,
            ai_mailboxes: 1,
            auth: AuthFeedback::Idle,
        }
    }

    #[test]
    fn account_cards_rebind_and_target_the_right_account() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            let value = script_eval!(vm, {use mod.widgets.* MailSettingsView{}});
            let root = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            root
        });
        let mut view = root.borrow_mut::<MailSettingsView>().unwrap();
        let mut config = AccountsConfig::default();
        assert_eq!(account_label(&config.accounts), "No accounts");
        view.set_state(&mut cx, state(&config));
        assert!(view.view.widget(&cx, ids!(empty_accounts)).visible());
        assert!(view.cards.is_empty());
        config.upsert_active(SavedAccount { email: "one@example.test".into(), ..Default::default() });
        assert_eq!(account_label(&config.accounts), "one@example.test");
        view.set_state(&mut cx, state(&config));
        assert_eq!(view.cards.len(), 1);
        assert!(!view.view.widget(&cx, ids!(unified_note)).visible());
        assert!(!view.cards[0].1.widget(&cx, ids!(set_primary)).visible());
        config.upsert_active(SavedAccount { email: "two@example.test".into(), ..Default::default() });
        assert_eq!(account_label(&config.accounts), "2 accounts");
        assert_ne!(account_color(0), account_color(1));
        view.set_state(&mut cx, MailSettingsState { expired: true, ..state(&config) });
        assert!(view.view.widget(&cx, ids!(unified_note)).visible());
        assert_eq!(view.cards.len(), 2);
        let first = &view.cards[0].1;
        assert!(first.widget(&cx, ids!(expired)).visible());
        assert!(first.widget(&cx, ids!(set_primary)).visible());
        assert!(!view.cards[1].1.widget(&cx, ids!(expired)).visible());
        let button = view.cards[1].1.button(&cx, ids!(sign_out));
        let click = cx.capture_actions(|cx| cx.widget_action(button.widget_uid(), ButtonAction::Clicked(KeyModifiers::default())));
        let actions = cx.capture_actions(|cx| view.actions(cx, &click));
        let expected = MailSettingsAction::SignOut("two@example.test".into());
        assert_eq!(actions.filter_widget_actions_cast::<MailSettingsAction>(view.widget_uid()).next(), Some(expected));
        config.remove("two@example.test");
        view.set_state(&mut cx, state(&config));
        assert!(cx.capture_actions(|cx| view.actions(cx, &click)).is_empty());

        // A sign-in's feedback takes the intro's line, and its buttons answer.
        assert!(view.view.widget(&cx, ids!(accounts_intro)).visible() && !view.view.widget(&cx, ids!(auth_waiting)).visible());
        let shown = [
            (AuthFeedback::Waiting { link: true }, ids!(auth_waiting), ids!(auth_cancel), MailSettingsAction::CancelAuth),
            (AuthFeedback::Waiting { link: true }, ids!(auth_waiting), ids!(auth_copy), MailSettingsAction::CopyAuthLink),
            (AuthFeedback::Success("Signed in as one@example.test (Gmail API)"), ids!(auth_success), ids!(auth_dismiss_success), MailSettingsAction::DismissAuthNotice),
            (AuthFeedback::Error("Sign-in cancelled"), ids!(auth_error), ids!(auth_dismiss_error), MailSettingsAction::DismissAuthNotice),
        ];
        for (auth, pill, path, expected) in shown {
            view.set_state(&mut cx, MailSettingsState { auth, ..state(&config) });
            assert!(view.view.widget(&cx, pill).visible() && !view.view.widget(&cx, ids!(accounts_intro)).visible(), "{auth:?}");
            let waiting = matches!(auth, AuthFeedback::Waiting { .. });
            assert_eq!(view.view.button(&cx, ids!(add_account)).borrow().unwrap().enabled(), !waiting, "{auth:?}");
            let button = view.view.button(&cx, path);
            let press = cx.capture_actions(|cx| cx.widget_action(button.widget_uid(), ButtonAction::Clicked(KeyModifiers::default())));
            let actions = cx.capture_actions(|cx| view.actions(cx, &press));
            let action = actions.filter_widget_actions_cast::<MailSettingsAction>(view.widget_uid()).next().unwrap();
            assert!(action.is_sign_in_feedback() && action == expected, "{auth:?}");
        }
        assert_eq!(view.view.label(&cx, ids!(auth_error_text)).text(), "Sign-in cancelled");
        assert_eq!(view.view.label(&cx, ids!(auth_success_text)).text(), "", "one outcome at a time");
        view.set_state(&mut cx, state(&config));
        assert!(view.view.widget(&cx, ids!(accounts_intro)).visible() && !view.view.widget(&cx, ids!(auth_error)).visible());

        let appearance = view.view.radio_button(&cx, ids!(appearance_tab));
        let click = cx.capture_actions(|cx| cx.widget_action(appearance.widget_uid(), RadioButtonAction::Clicked));
        view.actions(&mut cx, &click);
        let prefs = MailPreferences { reading_font: ReadingFont::Serif, text_scale: TextScale::Large, ..Default::default() };
        view.set_state(&mut cx, MailSettingsState { preferences: prefs, ..state(&config) });
        assert!(view.view.widget(&cx, ids!(appearance_page)).visible());
        assert!(!view.view.widget(&cx, ids!(accounts_page)).visible());
        assert!(view.view.radio_button(&cx, ids!(font_serif)).active(&cx));
        assert!(view.view.radio_button(&cx, ids!(size_large)).active(&cx));
        assert_eq!(view.view.html(&cx, ids!(preview_body)).borrow().unwrap().text_flow.font_size, prefs.text_scale.body_pt());
        cx.with_vm(|vm| {
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
        });
    }
}
