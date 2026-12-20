//! Fab's docked AI assistant editor (`Editor::Ai`): wraps `AiChatPanel`'s engine, transcript and
//! composer inside Fab's native dock chrome (`FabEditorBar` tab toolbar + `FabAreaNotches` spark
//! nub + `fab.color_editor` surface), replacing the standalone app-shell splitter & header bar
//! used in other Makepad apps.

use crate::api::{AppState, ShellAction};
use crate::ui::popover::{dropdown_clicked, menu_picked, open_menu, MenuItem, MenuPlace};
use makepad_app_aichat::AiChatPanel;
use makepad_widgets_core::*;

/// Owner id for the AI model / provider selector popover menu.
const MODEL_MENU: LiveId = live_id!(fab_ai_model);
const MODEL_ROW_TAG: u64 = 0x6169_6d64_0000_0000;

fn model_row_id(index: usize) -> LiveId {
    LiveId(MODEL_ROW_TAG | index as u64)
}

fn model_row_index(id: LiveId) -> Option<usize> {
    if id.0 & !0xffff_ffff == MODEL_ROW_TAG {
        Some((id.0 & 0xffff_ffff) as usize)
    } else {
        None
    }
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.widgets.FabAiPanelBase = #(FabAiPanel::register_widget(vm))
    mod.widgets.FabAiPanel = set_type_default() do mod.widgets.FabAiPanelBase{
        width: Fill
        height: Fill
        flow: Down
        show_bg: true
        draw_bg +: { color: fab.color_editor }
        a11y: {role: "group" label: "AI assistant"}

        editor_bar := mod.widgets.FabEditorBar{
            status_dot := StatusDot{
                width: 9
                height: 9
                status: StatusKind.Success
            }
            model_tip := FabTip{ text: "AI model or provider"
                model_btn := mod.widgets.FabDropdownButton{
                    height: 24
                    tag: @fab_ai_model
                    owner: @fab_ai_model
                    a11y: {label: "AI model"}
                    label +: { text: "Model" }
                }
            }
            Filler{}
            FabTip{ text: "Follow AI: bring up what the assistant edits"
                follow_ai := mod.widgets.FabSegmentTab{
                    height: 22
                    independent: true
                    padding: Inset{left: 8 right: 8 top: 0 bottom: 0}
                    text: "Follow"
                    a11y: {label: "Follow AI"}
                    draw_bg +: { color_active: fab.color_button_active }
                    draw_text +: {
                        color_active: fab.color_text_on_accent
                        text_style: theme.font_regular{font_size: fab.font_size_small}
                    }
                }
            }
            FabTip{ text: "New conversation (clears this one)"
                new_chat := mod.widgets.FabActionButton{
                    icon_walk: Walk{ width: 13 height: 13 }
                    a11y: {label: "New conversation"}
                    draw_icon +: {
                        svg: crate_resource("self://resources/icons/plus.svg")
                    }
                }
            }
        }

        // Embed only the transcript + composer body of AiChatPanel; its own non-Fab header and
        // rule stay hidden because FabEditorBar owns the toolbar chrome in Fab's Dock.
        chat := AiChatPanel{
            width: Fill
            height: Fill
            draw_bg +: { color: fab.color_editor }
            header +: { visible: false }
            header_rule +: { visible: false }
            composer +: {
                input +: {
                    draw_text +: {
                        color_empty: fab.color_text_input_placeholder
                        color_empty_hover: fab.color_text_input_placeholder
                        color_empty_focus: fab.color_text_input_placeholder
                    }
                }
            }
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabAiPanel {
    #[deref]
    view: View,
    #[rust]
    model_shown: Option<String>,
    #[rust]
    status_shown: Option<StatusKind>,
    #[rust]
    follow_shown: Option<bool>,
}

impl FabAiPanel {
    /// The underlying `AiChatPanel` widget hosted inside this dock panel.
    pub fn chat(&self, cx: &Cx) -> WidgetRef {
        self.view.widget(cx, ids!(chat))
    }

    /// Give keyboard focus to the chat composer input field.
    pub fn focus_input(&self, cx: &mut Cx) {
        let chat = self.chat(cx);
        if let Some(panel) = chat.borrow::<AiChatPanel>() {
            panel.focus_input(cx);
        };
    }

    fn sync_toolbar(&mut self, cx: &mut Cx, follow_ai: bool) {
        let chat = self.view.widget(cx, ids!(chat));
        let (dot, active_label) = if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
            let dot = panel.status_kind();
            let (rows, active) = panel.provider_menu();
            let label = rows
                .get(active)
                .map(|(_, label, _)| label.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Model".to_string());
            (dot, label)
        } else {
            (StatusKind::Success, "Model".to_string())
        };
        if self.status_shown != Some(dot) {
            self.status_shown = Some(dot);
            self.view.widget(cx, ids!(editor_bar.status_dot)).set_text(cx, dot.name());
        }
        if self.model_shown.as_deref() != Some(active_label.as_str()) {
            self.model_shown = Some(active_label.clone());
            self.view.label(cx, ids!(editor_bar.model_btn.label)).set_text(cx, &active_label);
            if let Some(mut tip) = self.view.widget(cx, ids!(editor_bar.model_tip)).borrow_mut::<makepad_widgets_core::tip::Tip>() {
                tip.text = format!("AI model: {active_label}");
            }
        }
        if self.follow_shown != Some(follow_ai) {
            self.follow_shown = Some(follow_ai);
            self.view.radio_button(cx, ids!(editor_bar.follow_ai)).set_active(cx, follow_ai, Animate::No);
        }
    }
}

impl Widget for FabAiPanel {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            if let Some(anchor) = dropdown_clicked(actions, MODEL_MENU) {
                let chat = self.view.widget(cx, ids!(chat));
                if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
                    let (rows, active) = panel.provider_menu();
                    let items: Vec<MenuItem> = rows
                        .into_iter()
                        .enumerate()
                        .map(|(i, (_, label, unavailable))| {
                            MenuItem::new(model_row_id(i), &label)
                                .radio(i == active)
                                .enabled_if(unavailable.is_none())
                        })
                        .collect();
                    open_menu(cx, MODEL_MENU, items, anchor, MenuPlace::Below);
                };
            }
            if let Some(pick) = menu_picked(actions, MODEL_MENU) {
                if let Some(at) = model_row_index(pick) {
                    let chat = self.view.widget(cx, ids!(chat));
                    if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
                        panel.select_provider_row(cx, at);
                    }
                    self.model_shown = None;
                    self.view.redraw(cx);
                }
            }
            if self.view.radio_button(cx, ids!(editor_bar.follow_ai)).clicked(actions) {
                let next = scope.data.get::<AppState>().is_none_or(|s| !s.ui.follow_ai);
                cx.action(ShellAction::FollowAi(next));
            }
            if self.view.button(cx, ids!(editor_bar.new_chat)).clicked(actions) {
                let chat = self.view.widget(cx, ids!(chat));
                if let Some(mut panel) = chat.borrow_mut::<AiChatPanel>() {
                    panel.new_chat(cx);
                };
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let follow = scope.data.get::<AppState>().is_some_and(|s| s.ui.follow_ai);
        self.sync_toolbar(cx.cx, follow);
        self.view.draw_walk(cx, scope, walk)
    }
}
