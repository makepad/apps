//! Window caption shared by the mailbox, writer, message inspector and settings.
//! The mailbox supplies the presentation state. Only the search field's focus
//! and transition live here.
use makepad_widgets::{tip::TipWidgetExt, *};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    mod.widgets.MailCaptionBarBase = #(MailCaptionBar::register_widget(vm))
    let muted = mix(#(crate::view::secondary_text_color(vm)), theme.color_text, 0.23)
    let ink = mix(theme.color_text, theme.color_bg_app, 0.10)
    let face = mix(theme.color_bg_app, theme.color_text, 0.08)
    let edge = mix(theme.color_bg_app, theme.color_text, 0.16)
    let hover = mix(theme.color_bg_app, theme.color_text, 0.15)
    let active = mix(theme.color_bg_app, theme.color_focus, 0.24)
    let accent = mix(theme.color_focus, theme.color_text, 0.13)
    let CaptionLine = Label{width: Fill height: Fit padding: 0 max_lines: 1 text_overflow: Ellipsis
        draw_text +: {color: muted text_style: theme.font_regular{font_size: 8.25}}
    }
    let CaptionTitle = CaptionLine{draw_text +: {color: theme.color_text text_style: theme.font_bold{font_size: 9.75}}}
    let Capsule = RoundedView{width: Fit height: 30 flow: Right align: Align{y: 0.5} padding: 0 spacing: 0
        draw_bg +: {color: face border_radius: 15 border_size: 1 border_color: edge}
    }
    let Divider = SolidView{width: 1 height: 16 draw_bg.color: mix(theme.color_bg_app, theme.color_text, 0.21)}
    let Circle = ButtonFlat{
        width: 30 height: 30 margin: 0 padding: 0 spacing: 0 text: "" align: Align{x: 0.5 y: 0.5}
        icon_walk: Walk{width: 18 height: 18}
        draw_icon.color: ink
        draw_bg +: {
            color: face color_hover: hover color_down: active color_focus: face color_disabled: face
            border_size: 1 border_radius: 15 border_color: edge border_color_hover: edge
            border_color_down: accent border_color_focus: accent border_color_disabled: edge
            loading_color: accent loading_inset: 1.5 loading_stroke: 1.5
        }
    }
    let Segment = Circle{width: 38 draw_bg +: {border_size: 0 color: #0000 color_focus: active color_disabled: #0000}}
    let SmallSegment = Segment{icon_walk: Walk{width: 17 height: 17}}
    let CaptionButton = Circle{
        width: Fit padding: Inset{left: 11 right: 11} spacing: 5
        icon_walk: Walk{width: 16 height: 16}
        draw_text +: {color: theme.color_text color_hover: theme.color_text color_down: theme.color_text color_focus: theme.color_text text_style: theme.font_regular{font_size: 9.75}}
    }
    let BareInput = WellInput{
        is_multiline: false empty_text: "Search · account:<email>"
        draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 9.75}}
    }

    mod.widgets.MailCaptionBar = set_type_default() do mod.widgets.MailCaptionBarBase{
        width: Fill height: 36 flow: Right align: Align{y: 0.5} padding: 0 spacing: 0
        icon_ink: ink
        accent_ink: accent
        active_face: active
        idle_face: face
        connected_face: mix(theme.color_bg_app, theme.color_success, 0.14)
        warning_face: mix(theme.color_bg_app, theme.color_warning, 0.14)
        flag_on: crate_resource("self:resources/icons/flag.svg")
        flag_off: crate_resource("self:resources/icons/outline_flag.svg")
        inbox_bar := View{width: Fill height: Fill flow: Right align: Align{y: 0.5}
            sidebar_header := View{width: 136 height: Fill flow: Right align: Align{x: 1.0 y: 0.5} spacing: 8 padding: Inset{right: 14}
                Tip{text: "Check Mail"
                    refresh := Circle{a11y_name: "Check Mail" draw_icon.svg: crate_resource("self:resources/icons/outline_mail.svg")}
                }
                sidebar_tip := Tip{text: "Hide Sidebar"
                    toggle_sidebar := Circle{a11y_name: "Toggle Sidebar" draw_icon.svg: crate_resource("self:resources/icons/outline_sidebar.svg")}
                }
            }
            list_header := View{width: 330 height: Fill flow: Right align: Align{y: 0.5} padding: Inset{left: 14 right: 12} spacing: 6
                heading := View{width: Fill height: Fill flow: Down align: Align{y: 0.5} spacing: 0
                    title := CaptionTitle{text: "Inbox"}
                    counts := CaptionLine{}
                }
                Capsule{
                    Tip{text: "Filter Unread"
                        filter_unread := SmallSegment{a11y_name: "Filter Unread" draw_icon.svg: crate_resource("self:resources/icons/outline_filter.svg")}
                    }
                    Divider{}
                    Tip{text: "Search Tips"
                        help_button := SmallSegment{a11y_name: "Search Tips" draw_icon.svg: crate_resource("self:resources/icons/outline_more.svg")}
                    }
                }
            }
            reader_header := View{width: Fill height: Fill flow: Right align: Align{y: 0.5} spacing: 8 padding: Inset{left: 12 right: 12}
                // On narrow windows, search and settings stay pinned while
                // the action groups can scroll without shrinking their icons.
                actions_strip := ScrollXView{width: Fill height: Fill flow: Right align: Align{y: 0.5} spacing: 8
                    Tip{text: "Compose"
                        write_btn := Circle{a11y_name: "Compose" draw_icon.svg: crate_resource("self:resources/icons/outline_compose.svg")}
                    }
                    answers := Capsule{
                        Tip{text: "Reply"
                            reply := Segment{a11y_name: "Reply" draw_icon.svg: crate_resource("self:resources/icons/outline_reply.svg")}
                        }
                        all_divider := Divider{}
                        Tip{text: "Reply All"
                            reply_all := Segment{a11y_name: "Reply All" draw_icon.svg: crate_resource("self:resources/icons/outline_reply_all.svg")}
                        }
                        forward_divider := Divider{}
                        Tip{text: "Forward"
                            forward := Segment{a11y_name: "Forward" draw_icon.svg: crate_resource("self:resources/icons/outline_forward.svg")}
                        }
                    }
                    filing := Capsule{
                        Tip{text: "Archive"
                            archive := Segment{a11y_name: "Archive" draw_icon.svg: crate_resource("self:resources/icons/outline_archive.svg")}
                        }
                        Divider{}
                        Tip{text: "Trash"
                            trash := Segment{a11y_name: "Trash" draw_icon.svg: crate_resource("self:resources/icons/outline_trash.svg")}
                        }
                        Divider{}
                        Tip{text: "Move to Spam"
                            junk := Segment{a11y_name: "Move to Spam" draw_icon.svg: crate_resource("self:resources/icons/outline_junk.svg")}
                        }
                    }
                    marks := Capsule{
                        star_tip := Tip{text: "Flag"
                            toggle_star := Segment{a11y_name: "Toggle Flag" draw_icon.svg: crate_resource("self:resources/icons/outline_flag.svg")}
                        }
                        Divider{}
                        read_tip := Tip{text: "Mark Unread"
                            toggle_read := Segment{a11y_name: "Mark Read or Unread"
                                draw_icon +: {
                                    svg: crate_resource("self:resources/icons/outline_unread.svg")
                                    badge: uniform(ink)
                                    // The SVG's black fill marks the badge, its white stroke the envelope.
                                    get_color: fn() {
                                        let mask = self.eval_gradient()
                                        return (self.badge * mask.a + (self.color - self.badge) * mask.r) * self.opacity
                                    }
                                }
                            }
                        }
                    }
                    open_mail := CaptionButton{visible: false text: "Open in Mail" draw_icon.svg: crate_resource("self:resources/icons/outline_open.svg")}
                    inspector_close := CaptionButton{visible: false text: "Close"}
                    mailbox := CaptionLine{visible: false}
                    send_btn := CaptionButton{
                        visible: false text: "Send"
                        draw_icon +: {svg: crate_resource("self:resources/icons/outline_sent.svg") color: #xffffff}
                        draw_text +: {color: #xffffff color_hover: #xffffff color_down: #xffffff color_focus: #xffffff text_style: theme.font_bold{font_size: 9.75}}
                        draw_bg +: {color: theme.color_focus color_hover: mix(theme.color_focus, theme.color_text, 0.12) color_down: theme.color_focus color_focus: theme.color_focus border_size: 0}
                    }
                    Tip{text: "Keep in Drafts"
                        keep_draft := CaptionButton{visible: false text: "Keep in Drafts" a11y_name: "Keep in Drafts" draw_icon.svg: crate_resource("self:resources/icons/outline_drafts.svg")}
                    }
                    Tip{text: "Discard"
                        discard_draft := CaptionButton{visible: false text: "Discard" a11y_name: "Discard" draw_icon.svg: crate_resource("self:resources/icons/outline_trash.svg")}
                    }
                    draft_state := CaptionLine{visible: false}
                }
                search_shell := Capsule{width: 30 clip_x: true
                    Tip{text: "Search Mail"
                        search_button := SmallSegment{width: 30 a11y_name: "Search Mail" grab_key_focus: false hide_keyboard_on_tap: false draw_icon.svg: crate_resource("self:resources/icons/search.svg")}
                    }
                    search := BareInput{visible: false}
                    clear_search := Segment{visible: false width: 28 a11y_name: "Clear Search" icon_walk: Walk{width: 12 height: 12} draw_icon.svg: crate_resource("self:resources/icons/outline_clear.svg")}
                }
                Tip{text: "Mail Settings"
                    settings_button := Circle{a11y_name: "Mail Settings" draw_icon.svg: crate_resource("self:resources/icons/outline_settings.svg")}
                }
            }
        }
        settings_bar := View{visible: false width: Fill height: Fill flow: Right align: Align{y: 0.5} padding: Inset{right: 14}
            settings_left := View{width: 140 height: Fill flow: Right align: Align{x: 1.0 y: 0.5} padding: Inset{right: 12}
                back_inbox := CaptionButton{text: "Back to Inbox" draw_icon.svg: crate_resource("self:resources/icons/outline_back.svg")}
            }
            CaptionTitle{width: Fit text: "Mail Settings" margin: Inset{left: 14 right: 12}}
            CaptionLine{text: "Accounts, local cache, fonts, Auto-Dark & Bookkeeping"}
            status_badge := Capsule{height: 24 margin: Inset{left: 12} padding: Inset{left: 10 right: 10} spacing: 6
                draw_bg +: {color: uniform(face) border_size: 0}
                connected := RoundedView{width: 6 height: 6 draw_bg +: {color: theme.color_success border_radius: 3}}
                attention := RoundedView{visible: false width: 6 height: 6 draw_bg +: {color: theme.color_warning border_radius: 3}}
                status := CaptionLine{width: Fit{max: FitBound.Abs(280)} draw_text.color: theme.color_text}
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MailCaptionState {
    pub sidebar: f64,
    pub list: f64,
    pub narrow: bool,
    pub title: String,
    pub counts: String,
    pub mailbox: String,
    pub query: String,
    pub settings: bool,
    pub status: String,
    pub warning: bool,
    pub syncing: bool,
    pub unread_filter: bool,
    pub help_open: bool,
    pub can_write: bool,
    pub gmail: bool,
    pub selected: bool,
    pub starred: bool,
    pub unread: bool,
    pub open_mail: bool,
    pub inspector: bool,
    pub writer: bool,
    pub draft_state: String,
    pub discard_armed: bool,
    pub sending: bool,
    pub can_send: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum MailCaptionAction {
    #[default]
    None,
    Refresh,
    ToggleSidebar,
    FilterUnread,
    ToggleTips,
    Compose,
    Reply,
    ReplyAll,
    Forward,
    Archive,
    Trash,
    Junk,
    ToggleStar,
    ToggleRead,
    OpenMail,
    CloseInspector,
    Send,
    KeepDraft,
    Discard,
    Search(String),
    ToggleSettings,
}

#[derive(Script, ScriptHook, Widget)]
pub struct MailCaptionBar {
    #[deref]
    view: View,
    #[live]
    icon_ink: Vec4f,
    #[live]
    accent_ink: Vec4f,
    #[live]
    active_face: Vec4f,
    #[live]
    idle_face: Vec4f,
    #[live]
    connected_face: Vec4f,
    #[live]
    warning_face: Vec4f,
    #[live]
    flag_on: Option<ScriptHandleRef>,
    #[live]
    flag_off: Option<ScriptHandleRef>,
    #[rust]
    state: Option<MailCaptionState>,
    #[rust]
    editing: bool,
    #[rust]
    focus_requested: bool,
    #[rust]
    expansion: f64,
    #[rust]
    last_time: f64,
    #[rust]
    frame: NextFrame,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CaptionLayout {
    sidebar: f64,
    list: f64,
    search: f64,
}

impl MailCaptionState {
    fn layout(&self, x: f64, width: f64, expansion: f64) -> CaptionLayout {
        // The window already reserved room for its traffic lights. Align to
        // the actual column edges, even if the sidebar has folded away.
        let sidebar = (self.sidebar + 1.0 - x).max(88.0).min((width - 360.0).max(88.0));
        let eased = expansion * expansion * (3.0 - 2.0 * expansion);
        let search = 30.0 + ((width - sidebar - 300.0).clamp(90.0, 210.0) * eased).round();
        let tools = if self.inspector { 260.0 } else if self.writer || self.gmail { 365.0 } else { 190.0 };
        let room = (width - sidebar - tools - 70.0 - search).max(110.0);
        let list = if self.list <= 0.0 { 0.0 } else {
            (self.sidebar + self.list + 2.0 - x - sidebar).clamp(110.0, room)
        };
        CaptionLayout { sidebar, list, search }
    }

    fn expanded(&self, editing: bool) -> bool {
        !self.settings && (editing || !self.query.is_empty())
    }
}

impl MailCaptionBar {
    pub fn set_state(&mut self, cx: &mut Cx, state: MailCaptionState) {
        if self.state.as_ref() == Some(&state) {
            return;
        }
        let reader = !state.writer && !state.inspector;
        let groups = reader && state.gmail;
        let reply = reader && (state.gmail || state.selected);
        let sidebar = state.sidebar > 0.0;
        for (path, show) in [
            (ids!(settings_bar), state.settings),
            (ids!(inbox_bar), !state.settings),
            (ids!(status_badge), !state.status.is_empty()),
            (ids!(connected), !state.warning),
            (ids!(attention), state.warning),
            (ids!(write_btn), reader && (state.gmail || state.can_write)),
            (ids!(answers), reply),
            (ids!(reply), reply),
            (ids!(reply_all), groups),
            (ids!(all_divider), groups),
            (ids!(forward), groups),
            (ids!(forward_divider), groups),
            (ids!(filing), groups),
            (ids!(marks), groups),
            (ids!(open_mail), state.open_mail && !state.writer),
            (ids!(inspector_close), state.inspector),
            (ids!(mailbox), state.inspector),
            (ids!(draft_state), state.writer),
            (ids!(send_btn), state.writer),
            (ids!(keep_draft), state.writer),
            (ids!(discard_draft), state.writer),
        ] {
            self.view.widget(cx, path).set_visible(cx, show);
        }
        for path in [ids!(archive), ids!(trash), ids!(junk), ids!(toggle_star), ids!(toggle_read)] {
            let button = self.view.button(cx, path);
            button.set_visible(cx, groups);
            button.set_enabled(cx, state.selected);
        }
        for path in [ids!(reply), ids!(reply_all), ids!(forward)] {
            self.view.button(cx, path).set_enabled(cx, state.selected);
        }
        self.view.button(cx, ids!(write_btn)).set_enabled(cx, state.can_write);
        self.view.button(cx, ids!(send_btn)).set_enabled(cx, state.can_send);
        self.view.button(cx, ids!(keep_draft)).set_enabled(cx, !state.sending);
        self.view.button(cx, ids!(discard_draft)).set_enabled(cx, !state.sending);
        self.view.button(cx, ids!(refresh)).set_loading(cx, state.syncing && !state.settings);
        for (path, value) in [
            (ids!(title), &state.title),
            (ids!(counts), &state.counts),
            (ids!(mailbox), &state.mailbox),
            (ids!(draft_state), &state.draft_state),
            (ids!(status), &state.status),
        ] {
            self.view.label(cx, path).set_text(cx, value);
        }
        let buttons = match (state.narrow, state.discard_armed) {
            (true, false) => ("", ""),
            (true, true) => ("", "Confirm"),
            (false, false) => ("Keep in Drafts", "Discard"),
            (false, true) => ("Keep in Drafts", "Confirm Discard"),
        };
        self.view.button(cx, ids!(keep_draft)).set_text(cx, buttons.0);
        self.view.button(cx, ids!(discard_draft)).set_text(cx, buttons.1);

        let badge = if state.warning { self.warning_face } else { self.connected_face };
        self.view.view(cx, ids!(status_badge)).set_uniform(cx, id!(color), &[badge.x, badge.y, badge.z, badge.w]);
        for (path, on, idle) in [
            (ids!(toggle_sidebar), sidebar, self.idle_face),
            (ids!(filter_unread), state.unread_filter, Vec4f::default()),
            (ids!(help_button), state.help_open, Vec4f::default()),
        ] {
            if let Some(mut button) = self.view.button(cx, path).borrow_mut() {
                let fill = if on { self.active_face } else { idle };
                button.draw_bg.set_uniform(cx, id!(color), &[fill.x, fill.y, fill.z, fill.w]);
                button.draw_icon.color = if on { self.accent_ink } else { self.icon_ink };
            }
        }
        if let Some(mut button) = self.view.button(cx, ids!(toggle_star)).borrow_mut() {
            if self.state.as_ref().is_none_or(|old| state.starred != old.starred) {
                button.draw_icon.svg = if state.starred { self.flag_on.clone() } else { self.flag_off.clone() };
                button.draw_icon.color = if state.starred { vec4(1.0, 0.65, 0.08, 1.0) } else { self.icon_ink };
            }
        }
        if let Some(mut button) = self.view.button(cx, ids!(toggle_read)).borrow_mut() {
            let dot = if state.unread { self.accent_ink } else { self.icon_ink };
            button.draw_icon.draw_vars.set_uniform(cx, id!(badge), &[dot.x, dot.y, dot.z, dot.w]);
        }
        self.view.tip(cx, ids!(sidebar_tip)).set_text(cx, if sidebar { "Hide Sidebar" } else { "Show Sidebar" });
        self.view.tip(cx, ids!(read_tip)).set_text(cx, if state.unread { "Mark Read" } else { "Mark Unread" });
        self.view.tip(cx, ids!(star_tip)).set_text(cx, if state.starred { "Unflag" } else { "Flag" });

        let input = self.view.text_input(cx, ids!(search));
        if self.state.as_ref().is_none_or(|old| old.query != state.query) && input.text() != state.query {
            input.set_text(cx, &state.query);
        }
        if state.settings {
            self.editing = false;
            self.focus_requested = false;
        }
        if self.state.as_ref().is_some_and(|old| (old.writer, old.inspector) != (state.writer, state.inspector)) {
            self.view.view(cx, ids!(actions_strip)).set_scroll_pos(cx, dvec2(0., 0.));
        }
        self.state = Some(state);
        self.animate_search(cx);
        self.view.redraw(cx);
    }

    pub fn focus_search(&mut self, cx: &mut Cx) {
        self.editing = true;
        self.focus_requested = true;
        self.animate_search(cx);
        self.view.redraw(cx);
    }

    fn animate_search(&mut self, cx: &mut Cx) {
        let expanded = self.state.as_ref().is_some_and(|s| s.expanded(self.editing));
        let target = if expanded { 1.0 } else { 0.0 };
        if self.expansion != target && !cx.next_frame_is_pending(self.frame) {
            self.last_time = cx.seconds_since_app_start();
            self.frame = cx.new_next_frame();
        }
    }

    pub fn actions(&mut self, cx: &mut Cx, actions: &Actions) {
        use MailCaptionAction::*;
        let uid = self.widget_uid();
        let search = self.view.text_input(cx, ids!(search));
        if search.escaped(actions) || self.view.button(cx, ids!(clear_search)).clicked(actions) {
            if cx.has_key_focus(search.area()) {
                cx.revert_key_focus();
            }
            self.editing = false;
            self.focus_requested = false;
            search.set_text(cx, "");
            cx.widget_action(uid, Search(String::new()));
            self.animate_search(cx);
        } else if self.view.button(cx, ids!(search_button)).clicked(actions) {
            self.focus_search(cx);
        } else {
            if let Some(text) = search.changed(actions) {
                cx.widget_action(uid, Search(text));
            }
            for event in actions.filter_widget_actions_cast::<TextInputAction>(search.widget_uid()) {
                match event {
                    TextInputAction::KeyFocus => self.editing = true,
                    TextInputAction::KeyFocusLost => self.editing = false,
                    _ => continue,
                }
                self.animate_search(cx);
            }
        }
        if !actions.iter().any(|a| matches!(a.as_widget_action().cast(), ButtonAction::Clicked(_))) {
            return;
        }
        for (path, action) in [
            (ids!(refresh), Refresh),
            (ids!(toggle_sidebar), ToggleSidebar),
            (ids!(filter_unread), FilterUnread),
            (ids!(help_button), ToggleTips),
            (ids!(write_btn), Compose),
            (ids!(reply), Reply),
            (ids!(reply_all), ReplyAll),
            (ids!(forward), Forward),
            (ids!(archive), Archive),
            (ids!(trash), Trash),
            (ids!(junk), Junk),
            (ids!(toggle_star), ToggleStar),
            (ids!(toggle_read), ToggleRead),
            (ids!(open_mail), OpenMail),
            (ids!(inspector_close), CloseInspector),
            (ids!(send_btn), Send),
            (ids!(keep_draft), KeepDraft),
            (ids!(discard_draft), Discard),
            (ids!(settings_button), ToggleSettings),
            (ids!(back_inbox), ToggleSettings),
        ] {
            if self.view.button(cx, path).clicked(actions) {
                cx.widget_action(uid, action);
            }
        }
    }
}

impl Widget for MailCaptionBar {
    /// Its buttons and its field take the pointer, not the bar: the space between them
    /// drags the window.
    fn is_interactive(&self) -> bool {
        false
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.frame.is_event(event).is_some() {
            let now = cx.seconds_since_app_start();
            let step = (now - self.last_time).max(0.0) / 0.16;
            let expanded = self.state.as_ref().is_some_and(|s| s.expanded(self.editing));
            self.expansion = if expanded { (self.expansion + step).min(1.0) } else { (self.expansion - step).max(0.0) };
            self.animate_search(cx);
            self.view.redraw(cx);
        }
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            self.actions(cx, actions);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if let Some(state) = &self.state {
            let rect = cx.peek_walk_turtle(walk);
            let layout = state.layout(rect.pos.x, rect.size.x, self.expansion);
            for (path, w) in [
                (ids!(sidebar_header), layout.sidebar),
                (ids!(list_header), layout.list),
                (ids!(search_shell), layout.search),
                (ids!(settings_left), (220.0 - rect.pos.x).max(140.0)),
            ] {
                if let Some(mut view) = self.view.view(cx, path).borrow_mut() {
                    view.walk.width = Size::Fixed(w);
                }
            }
            self.view.widget(cx, ids!(list_header)).set_visible(cx, layout.list > 0.0);
            self.view.widget(cx, ids!(heading)).set_visible(cx, layout.list > 150.0);
            self.view.widget(cx, ids!(search)).set_visible(cx, layout.search >= 60.0);
            self.view.widget(cx, ids!(clear_search)).set_visible(cx, layout.search >= 90.0);
        }
        let step = self.view.draw_walk(cx, scope, walk);
        // Focus after the first real layout. Until it has an area the input
        // cannot receive keyboard events.
        if self.focus_requested {
            if let Some(mut input) = self.view.text_input(cx, ids!(search)).borrow_mut() {
                if input.visible() && input.area().is_valid(cx) {
                    self.focus_requested = false;
                    input.take_key_focus(cx);
                    input.select_all(cx);
                }
            }
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_tracks_the_field_and_query_without_moving_wide_columns() {
        let mut state = MailCaptionState { sidebar: 216.0, list: 350.0, ..Default::default() };
        assert!(!state.expanded(false));
        assert!(state.expanded(true));
        state.query = "account:person@example.test".into();
        assert!(state.expanded(false));
        let closed = state.layout(80.0, 1360.0, 0.0);
        let open = state.layout(80.0, 1360.0, 1.0);
        assert_eq!(closed, CaptionLayout { sidebar: 137.0, list: 351.0, search: 30.0 });
        assert_eq!(open, CaptionLayout { search: 240.0, ..closed });
        assert!(state.layout(80.0, 1360.0, 0.5).search > closed.search);
        state.sidebar = 0.0;
        let folded = state.layout(80.0, 1360.0, 0.0);
        assert_eq!(80.0 + folded.sidebar + folded.list, 352.0);
        state.settings = true;
        assert!(!state.expanded(true));
        state.settings = false;
        state.query.clear();
        assert!(!state.expanded(false));
    }

    #[test]
    fn reader_writer_inspector_and_settings_share_one_caption() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            let value = script_eval!(vm, {
                use mod.prelude.widgets.*
                use mod.widgets.*
                View{width: Fill height: 44 flow: Right align: Align{y: 0.5}
                    View{width: 80 height: 28}
                    caption := MailCaptionBar{}
                }
            });
            let root = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            root
        });
        let caption = root.child_by_path(ids!(caption));
        let mut state = MailCaptionState {
            sidebar: 216., list: 350., title: "All Inboxes".into(), gmail: true, can_write: true,
            selected: true, starred: true, ..Default::default()
        };
        caption.borrow_mut::<MailCaptionBar>().unwrap().set_state(&mut cx, state.clone());
        let mut target = makepad_widgets::ui_checks::UiCheckTarget::new(&mut cx);
        target.draw(&mut cx, &root, dvec2(1440., 44.));
        for path in [
            ids!(refresh), ids!(toggle_sidebar), ids!(filter_unread), ids!(help_button), ids!(write_btn),
            ids!(reply), ids!(reply_all), ids!(forward), ids!(archive), ids!(trash), ids!(junk),
            ids!(toggle_star), ids!(toggle_read), ids!(search_button), ids!(settings_button),
        ] {
            let control = caption.widget(&cx, path);
            let face = control.area().rect(&cx);
            let icon = control.borrow::<Button>().unwrap().draw_icon.area().rect(&cx);
            assert_eq!(face.size.y, 30., "{path:?}");
            assert!((17.0..=18.0).contains(&icon.size.x), "{path:?}: {icon:?}");
            assert!((icon.center().x - face.center().x).abs() <= 0.5, "{path:?}: {icon:?} in {face:?}");
            assert!((icon.center().y - 22.).abs() <= 0.5, "{path:?}: {icon:?} in {face:?}");
        }
        let mut bar = caption.borrow_mut::<MailCaptionBar>().unwrap();
        assert_eq!(bar.view.label(&cx, ids!(title)).text(), "All Inboxes");
        assert!(bar.view.widget(&cx, ids!(reply_all)).visible());
        assert!(!bar.view.widget(&cx, ids!(send_btn)).visible());
        let reply = bar.view.button(&cx, ids!(reply_all));
        let click = cx.capture_actions(|cx| cx.widget_action(reply.widget_uid(), ButtonAction::Clicked(KeyModifiers::default())));
        let actions = cx.capture_actions(|cx| bar.actions(cx, &click));
        assert_eq!(actions.filter_widget_actions_cast::<MailCaptionAction>(bar.widget_uid()).next(), Some(MailCaptionAction::ReplyAll));
        state.writer = true;
        state.discard_armed = true;
        bar.set_state(&mut cx, state.clone());
        assert!(!bar.view.widget(&cx, ids!(reply_all)).visible());
        assert!(bar.view.widget(&cx, ids!(send_btn)).visible());
        assert_eq!(bar.view.button(&cx, ids!(discard_draft)).text(), "Confirm Discard");
        state.writer = false;
        state.inspector = true;
        state.open_mail = true;
        bar.set_state(&mut cx, state.clone());
        assert!(bar.view.widget(&cx, ids!(open_mail)).visible());
        assert!(bar.view.widget(&cx, ids!(inspector_close)).visible());
        state.settings = true;
        state.status = "2 accounts · Connected".into();
        bar.set_state(&mut cx, state);
        assert!(bar.view.widget(&cx, ids!(settings_bar)).visible());
        assert!(!bar.view.widget(&cx, ids!(inbox_bar)).visible());
        assert_eq!(bar.view.label(&cx, ids!(status)).text(), "2 accounts · Connected");
    }

    /// The bar is the window's title bar: all of it drags the window but its controls.
    #[test]
    fn the_caption_drags_the_window_everywhere_but_on_its_controls() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::script_mod(vm);
            let value = script_eval!(vm, {
                use mod.prelude.widgets.*
                use mod.widgets.*
                Root{main_window := Window{
                    window.caption_bar_height_override: 44.0
                    caption_bar +: {caption_label +: {
                        flow: Right align: Align{x: 0.5 y: 0.5} spacing: 0 padding: 0
                        label +: {visible: false}
                        caption_icon +: {visible: false width: 0 height: 0 margin: 0}
                        View{width: 80 height: 28}
                        mail_caption := MailCaptionBar{}
                    }}
                }}
            });
            let root = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
            root
        });
        let window_id = cx.windows.id_iter().next().unwrap();
        cx.windows[window_id].window_geom.inner_size = dvec2(1440., 200.);
        cx.windows[window_id].window_geom.dpi_factor = 1.;
        let caption = root.widget(&cx, ids!(mail_caption));
        let show = |cx: &mut Cx, state: &MailCaptionState| {
            caption.borrow_mut::<MailCaptionBar>().unwrap().set_state(cx, state.clone());
            for _ in 0..3 {
                cx.redraw_all();
                let draw = Event::Draw(std::mem::take(&mut cx.new_draw_event));
                root.handle_event(cx, &draw, &mut Scope::empty());
            }
        };
        let check = |cx: &mut Cx, what: &str, at: Vec2d, drags: bool| {
            let response = std::rc::Rc::new(std::cell::Cell::new(WindowDragQueryResponse::NoAnswer));
            let query = Event::WindowDragQuery(WindowDragQueryEvent { window_id, abs: at, response: response.clone() });
            root.handle_event(cx, &query, &mut Scope::empty());
            let answered = if drags {
                matches!(response.get(), WindowDragQueryResponse::Caption)
            } else {
                matches!(response.get(), WindowDragQueryResponse::Client)
            };
            assert!(answered, "{what} at {at:?}: should drag: {drags}");
        };
        let rect = |cx: &Cx, path: &[LiveId]| {
            let rect = caption.widget(cx, path).area().rect(cx);
            assert!(rect.size.x > 0. && rect.size.y > 0., "{path:?} was not drawn");
            rect
        };
        let mut state = MailCaptionState {
            sidebar: 216., list: 350., title: "Inbox".into(), counts: "580 messages · 362 unread".into(),
            gmail: true, can_write: true, selected: true, ..Default::default()
        };
        show(&mut cx, &state);
        for path in [
            ids!(refresh), ids!(toggle_sidebar), ids!(filter_unread), ids!(help_button), ids!(write_btn),
            ids!(reply), ids!(reply_all), ids!(forward), ids!(archive), ids!(trash), ids!(junk),
            ids!(toggle_star), ids!(toggle_read), ids!(search_button), ids!(settings_button),
        ] {
            let at = rect(&cx, path).center();
            check(&mut cx, &format!("{path:?}"), at, false);
        }
        for path in [ids!(title), ids!(counts)] {
            let r = rect(&cx, path);
            check(&mut cx, &format!("{path:?}"), dvec2(r.pos.x + 12., r.center().y), true);
        }
        let bar = rect(&cx, ids!(inbox_bar));
        let mid = bar.center().y;
        let first = rect(&cx, ids!(refresh));
        check(&mut cx, "before Check Mail", dvec2((bar.pos.x + first.pos.x) * 0.5, mid), true);
        for (left, right) in [
            (ids!(refresh), ids!(toggle_sidebar)),
            (ids!(toggle_sidebar), ids!(heading)),
            (ids!(help_button), ids!(write_btn)),
            (ids!(write_btn), ids!(answers)),
            (ids!(answers), ids!(filing)),
            (ids!(filing), ids!(marks)),
            (ids!(marks), ids!(search_shell)),
            (ids!(search_shell), ids!(settings_button)),
        ] {
            let (from, to) = (rect(&cx, left), rect(&cx, right).pos.x);
            let from = from.pos.x + from.size.x;
            assert!(to - from >= 4., "{left:?} to {right:?}: {from}..{to}");
            check(&mut cx, &format!("{left:?} to {right:?}"), dvec2((from + to) * 0.5, mid), true);
        }
        // The strips over and under the 30 px buttons.
        for y in [2., 42.] {
            check(&mut cx, "the bar's edge", dvec2(first.center().x, y), true);
        }

        // The open search field takes its presses.
        state.query = "invoice".into();
        caption.borrow_mut::<MailCaptionBar>().unwrap().expansion = 1.0;
        show(&mut cx, &state);
        for path in [ids!(search), ids!(clear_search)] {
            let at = rect(&cx, path).center();
            check(&mut cx, &format!("{path:?}"), at, false);
        }

        state.query.clear();
        state.writer = true;
        state.can_send = true;
        show(&mut cx, &state);
        for path in [ids!(send_btn), ids!(keep_draft), ids!(discard_draft)] {
            let at = rect(&cx, path).center();
            check(&mut cx, &format!("{path:?}"), at, false);
        }

        state.writer = false;
        state.settings = true;
        state.status = "2 accounts · Connected".into();
        show(&mut cx, &state);
        let (back, badge) = (rect(&cx, ids!(back_inbox)), rect(&cx, ids!(status_badge)));
        check(&mut cx, "Back to Inbox", back.center(), false);
        check(&mut cx, "the status", badge.center(), true);
        check(&mut cx, "the settings bar's text", dvec2(back.pos.x + back.size.x + 40., mid), true);
        check(&mut cx, "the settings bar's space", dvec2(badge.pos.x - 6., mid), true);
    }

    #[test]
    fn mail_icons_have_drawable_geometry_in_a_shared_viewbox() {
        use makepad_widgets::makepad_draw::svg;
        macro_rules! icons {
            ($($name:literal),*) => { [$(($name, include_str!(concat!("../resources/icons/", $name, ".svg")))),*] };
        }
        for (name, source) in icons!(
            "outline_mail", "outline_sidebar", "outline_filter", "outline_more", "outline_compose",
            "outline_reply", "outline_reply_all", "outline_forward", "outline_archive", "outline_trash",
            "outline_junk", "outline_flag", "flag", "outline_unread", "search", "outline_settings",
            "outline_clear", "outline_back", "outline_star", "outline_inbox", "outline_sent",
            "outline_drafts", "outline_projects", "outline_attachment", "outline_open"
        ) {
            let doc = svg::parse_svg_with(source, &svg::SvgParseOptions::compat()).expect(name);
            let vb = doc.viewbox.expect(name);
            assert_eq!((vb.x, vb.y, vb.width, vb.height), (0., 0., 24., 24.), "{name}");
            let (left, top, right, bottom) = doc.compute_bounds().expect(name);
            assert!(left < right && top < bottom && left >= 0. && top >= 0. && right <= 24. && bottom <= 24., "{name}");
        }
    }
}
