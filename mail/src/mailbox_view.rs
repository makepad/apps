//! The mailbox window. Gmail by default: sign-in in the system browser, the
//! account's mail through the worker-owned index, message actions, and an
//! Email Writer in the same window: reading and writing take turns in the
//! right-hand column, and drafts stay on this computer. A folder of Apple
//! Mail opens read-only on request.
//!
//! The same window holds the AI virtual mailboxes: one takes the list's
//! place with its spreadsheet, the email of a row is read beside it, and a
//! PDF attachment is read in the reader's place. Nothing here opens a
//! second window.
use crate::{
    ai_mailbox_ui::{
        self, attachment_index, cached_pdf, key_of, resolve_click, rule_lines, Inspected, RowClick, SmartForm, SmartUi, SAVE_DEBOUNCE_MS, SMART_HEADING,
        SMART_KEY_PREFIX, SMART_NEW_KEY,
    },
    ai_scanner::{
        date_range::DateRangePreset,
        rules::{RuleScope, RuleState},
        store::AiScannerStore,
        templates::QueryTemplateId,
        worker::AiScanWorker,
        workbook_bridge::{MailRowLink, MailboxBook, SendWorkbook},
        AiScanReply, AiScanRequest, ScanScope,
    },
    attachment_cache::{is_pdf_attachment, AttachmentCache},
    bookkeeping_window::BookkeepingContext,
    caption_bar::{MailCaptionAction, MailCaptionBar, MailCaptionState},
    preferences::{MailPreferences, TextScale, READER_FROM_PT, READER_META_PT, READER_SUBJECT_PT},
    settings_view::{account_color, account_label, transport_label, AuthFeedback, MailSettingsAction, MailSettingsState, MailSettingsView},
    pdf_preview_ui::{PdfLoadEvent, PdfPreview},
    compose_ai::{self, AiPhase, ApplyMode, ComposeAiAction, ComposeAiBackend, ComposeAiInput, ComposeAiRun, HubComposeAi, UndoSnapshot},
    contacts::{self, ContactObservation, ContactSeedMsg, ContactSuggestion, ContactTier, SentContactSeeder},
    drafts::{Submission, DraftKind, LocalComposeStore, LocalDraft, LocalDraftSummary, AUTOSAVE_DEBOUNCE_MS},
    credentials::{
        default_credential_store, env_client_credentials,
        AccountConfigStore, AccountsConfig, CredentialStore, MemoryCredentialStore, SavedAccount, SecretString,
    },
    gmail::{
        client::{GmailClient, GmailEndpoints},
        oauth::{
            exchange_authorization_code, revoke_token, unix_now, OAuthClientConfig,
            OAuthEndpoints, PendingAuthFlow, TokenManager, CALLBACK_TIMEOUT,
        },
        parse::is_system_place, Transport,
    },
    mail_index::{mailbox_kind, MailIndex, MailboxSummary, MessageSummary, RichBody, SearchPage},
    mail_worker::{attachment_dir, may_open_attachment, MailWorker, Reply, Request},
    oauth_sheet::{OAuthSheetAction, OAuthSheetWidgetRefExt},
    source::{LocalConfig, MailMutation, SendOutcome},
};
use makepad_app_sheets::view::{MpSheetsAction, MpSheetsRef, MpSheetsWidgetRefExt};
use makepad_network::blocking_http::CancelToken;
use makepad_web_static_html::{ColorSchemeMode, InlineResources, StaticHtmlPolicy, StaticHtmlViewWidgetRefExt};
use makepad_widgets::makepad_draw::text::selection::Cursor;
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, ThreadOptions};
use makepad_widgets::*;
use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};

#[path = "mailbox_controls.rs"]
mod controls;
use controls::{AfterSwitch, SwitchAccount};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    mod.widgets.MailboxViewBase = #(MailboxView::register_widget(vm))
    // One palette, derived from the theme's roles so light and dark both
    // follow the system appearance: a slightly shaded sidebar, content on
    // the app background, hairline rules, and selection as an accent tint
    // that keeps the normal text colour readable.
    let secondary = mix(#(crate::view::secondary_text_color(vm)), theme.color_text, 0.24)
    let sidebar_bg = mix(theme.color_bg_app, theme.color_text, 0.035)
    let selection = mix(theme.color_bg_app, theme.color_focus, 0.26)
    let field_bg = mix(theme.color_bg_app, theme.color_text, 0.07)
    let hairline = mix(theme.color_bg_app, theme.color_text, 0.10)
    let notice_bg = mix(theme.color_bg_app, theme.color_warning, 0.20)
    let success_bg = mix(theme.color_bg_app, #x24bb79, 0.18)
    let success_text = mix(#x24bb79, theme.color_text, 0.26)
    // The error role leaned toward the text colour: readable on a light and on a dark ground.
    let error_text = mix(theme.color_error, theme.color_text, 0.35)
    let Text = Label{width: Fill height: Fit padding: 0 draw_text +: {color: theme.color_text wrap: Words text_style: theme.font_regular{font_size: 9.75}}}
    let Muted = Text{draw_text +: {color: secondary}}
    let Selectable = Html{width: Fill height: Fit padding: 0 selectable: true font_size: 9.75 font_color: theme.color_text paragraph_margin: Inset{top: 0 bottom: 0}}
    let Strong = Text{draw_text +: {text_style: theme.font_bold{font_size: 9.75}}}
    let Rule = SolidView{width: Fill height: 1 draw_bg.color: hairline}
    let VRule = SolidView{width: 1 height: Fill draw_bg.color: hairline}
    let Glyph = Icon{width: 15 height: 15 icon_walk: Walk{width: 15 height: 15} draw_icon +: {color: secondary}}
    let QuietButton = ButtonFlat{
        margin: 0 padding: Inset{left: 7 right: 7 top: 3 bottom: 3} height: 26 spacing: 5
        draw_text +: {color: secondary color_hover: theme.color_text color_focus: theme.color_text text_style: theme.font_regular{font_size: 9}}
        draw_icon +: {color: secondary color_hover: theme.color_text}
        icon_walk: Walk{width: 14 height: 14}
        draw_bg +: {border_size: 0 border_radius: 5 color: #0000 color_hover: field_bg color_down: selection color_focus: #0000}
    }
    let PaperMode = RoundedView{width: 76 height: 22 align: Align{x: 0.5 y: 0.5} draw_bg +: {color: selection border_radius: 11}
        name := Strong{width: Fit draw_text.text_style: theme.font_bold{font_size: 9}}
    }
    let AttachmentRow = QuietButton{
        visible: false width: Fill height: 26 align: Align{x: 0.0 y: 0.5}
        draw_text +: {color: theme.color_text}
        draw_icon.svg: crate_resource("self:resources/icons/outline_attachment.svg")
    }
    let MailScrollBar = ScrollBar{bar_size: 8 bar_side_margin: 2 draw_bg +: {size: 4 border_size: 0 border_radius: 2 color: mix(theme.color_bg_app, theme.color_text, 0.22) color_hover: secondary color_drag: secondary}}
    let Hit = ButtonFlat{
        width: Fill height: Fill text: "" margin: 0 padding: 0
        draw_bg +: {pixel: fn() {return vec4(0.0, 0.0, 0.0, 0.0)}}
    }
    let Field = TextInput{width: Fill height: 30 is_multiline: false}
    let FieldName = Muted{draw_text.text_style: theme.font_bold{font_size: 8.25}}
    // A text field without a frame of its own: the search box and the
    // writer's lines draw the ground it stands on.
    let BareInput = TextInput{width: Fill margin: 0 is_multiline: false draw_bg +: {border_size: 0 border_radius: 0 color: #0000 color_hover: #0000 color_focus: #0000 color_down: #0000 color_empty: #0000 color_disabled: #0000 color_2: #0000 color_2_hover: #0000 color_2_focus: #0000 color_2_down: #0000 color_2_empty: #0000 color_2_disabled: #0000 border_color: #0000 border_color_hover: #0000 border_color_focus: #0000 border_color_down: #0000 border_color_empty: #0000 border_color_disabled: #0000 border_color_2: #0000 border_color_2_hover: #0000 border_color_2_focus: #0000 border_color_2_down: #0000 border_color_2_empty: #0000 border_color_2_disabled: #0000} draw_text +: {color: theme.color_text text_style: theme.font_regular{font_size: 9.75}}}
    // Sidebar rows: a fixed disclosure slot (so every icon lines up at a
    // depth), an accent glyph at one optical size, the name, and a quiet
    // count on the right edge.
    let FolderRow = View{
        width: Fill height: 25 margin: Inset{bottom: 2} flow: Overlay
        selected_bg := RoundedView{visible: false width: Fill height: Fill draw_bg +: {color: selection border_radius: 7}}
        hit := Hit{}
        contents := View{width: Fill height: Fill flow: Right spacing: 5 align: Align{y: 0.5} padding: Inset{left: 6 right: 8 top: 1 bottom: 1}
            disclosure := View{width: 12 height: 22 flow: Overlay align: Align{x: 0.5 y: 0.5}
                toggle_closed := QuietButton{visible: false width: 12 height: 20 padding: 0 text: "" icon_walk: Walk{width: 9 height: 9} draw_icon +: {svg: crate_resource("self:resources/icons/chevron.svg")} draw_bg +: {color_hover: #0000 color_down: #0000}}
                toggle_open := QuietButton{visible: false width: 12 height: 20 padding: 0 text: "" icon_walk: Walk{width: 9 height: 9} draw_icon +: {svg: crate_resource("self:resources/icons/chevron_down.svg")} draw_bg +: {color_hover: #0000 color_down: #0000}}
            }
            glyph := Glyph{draw_icon +: {color: theme.color_focus svg: crate_resource("self:resources/icons/outline_inbox.svg")}}
            color_slot := View{visible: false width: 15 height: 15 align: Align{x: 0.5 y: 0.5}
                swatch := RoundedView{width: 7 height: 7 draw_bg +: {color: theme.color_focus border_radius: 3.5}}
            }
            name := Text{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 9.75}}
            count := Muted{width: Fit height: Fit draw_text.text_style: theme.font_regular{font_size: 8.25}}
            unread_badge := RoundedView{visible: false width: Fit height: 17 align: Align{y: 0.5} padding: Inset{left: 6 right: 6} draw_bg +: {color: #x2478ed border_radius: 8.5}
                unread_number := Strong{width: Fit draw_text +: {color: #fff text_style: theme.font_bold{font_size: 8.25}}}
            }
        }
    }
    let FolderHeading = View{width: Fill height: 23 flow: Down align: Align{y: 1.0} padding: Inset{left: 8 bottom: 2}
        name := Muted{draw_text.text_style: theme.font_bold{font_size: 8.25}}
    }
    // One text edge for read and unread mail. The row grows with the reading scale.
    let MessageRow = View{
        width: Fill height: 80 flow: Overlay
        sel := RoundedView{visible: false width: Fill height: Fill margin: Inset{left: 6 right: 6 top: 1 bottom: 1} draw_bg +: {color: selection border_radius: 9}}
        hit := Hit{}
        View{width: Fill height: Fill flow: Right padding: Inset{left: 11 top: 13.5}
            dot := RoundedView{visible: false width: 6 height: 6 draw_bg +: {color: theme.color_focus border_radius: 3}}
        }
        contents := View{width: Fill height: Fill flow: Down margin: Inset{left: 6 right: 6 top: 1 bottom: 1} padding: Inset{left: 16 right: 10 top: 8 bottom: 5} spacing: 3
            top := View{width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
                sender := Strong{max_lines: 1 text_overflow: Ellipsis}
                star := View{visible: false width: 13 height: 13 Glyph{width: 13 height: 13 icon_walk: Walk{width: 13 height: 13} draw_icon +: {color: #xffa523 svg: crate_resource("self:resources/icons/flag.svg")}}}
                account_dot := RoundedView{visible: false width: 6 height: 6 draw_bg +: {color: theme.color_focus border_radius: 3}}
                account_tag := Muted{visible: false width: Fit{max: FitBound.Rel{base: Base.Parent factor: 0.35}} max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                date := Muted{width: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 8.25}}
            }
            subject := Text{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
            View{width: Fill height: Fit flow: Right spacing: 4 align: Align{y: 0.5}
                preview := Muted{height: Fit max_lines: 2 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                clip := View{visible: false width: 13 height: 13 Glyph{width: 13 height: 13 icon_walk: Walk{width: 13 height: 13} draw_icon.svg: crate_resource("self:resources/icons/outline_attachment.svg")}}
            }
        }
        View{width: Fill height: Fill flow: Down align: Align{y: 1.0} padding: Inset{left: 18}
            Rule{}
        }
    }
    // A local draft in the list, in the message rows' measure: who it goes
    // to, its subject, and the start of what was written.
    let DraftRow = View{
        width: Fill height: 80 flow: Overlay
        sel := RoundedView{visible: false width: Fill height: Fill margin: Inset{left: 6 right: 6 top: 1 bottom: 1} draw_bg +: {color: selection border_radius: 9}}
        hit := Hit{}
        contents := View{width: Fill height: Fill flow: Down margin: Inset{left: 6 right: 6 top: 1 bottom: 1} padding: Inset{left: 16 right: 10 top: 8 bottom: 5} spacing: 3
            top := View{width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
                recipient := Strong{max_lines: 1 text_overflow: Ellipsis}
                recipient_none := Muted{visible: false max_lines: 1 text: "(No recipient)"}
                date := Muted{width: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 8.25}}
            }
            View{width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
                subject := Text{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                subject_none := Muted{visible: false height: Fit max_lines: 1 text: "(No subject)" draw_text.text_style: theme.font_regular{font_size: 8.25}}
                kind := Muted{width: Fit height: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 8.25}}
            }
            snippet := Muted{height: Fit max_lines: 2 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
        }
        View{width: Fill height: Fill flow: Down align: Align{y: 1.0} padding: Inset{left: 18}
            Rule{}
        }
    }
    // The writer's lines: a quiet name, then the field.
    let WriterLine = View{width: Fill height: 30 flow: Right spacing: 8 align: Align{y: 0.5}}
    let WriterName = Muted{width: 50 height: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 9.75}}
    let WriterField = BareInput{height: 28 padding: Inset{left: 0 top: 6 right: 0 bottom: 6}}
    // One suggested recipient under a To or Cc field. A press on it leaves
    // the keyboard focus in the field.
    let AcRow = View{
        visible: false width: Fill height: 26 flow: Overlay
        ac_sel := RoundedView{visible: false width: Fill height: Fill draw_bg +: {color: selection border_radius: 5}}
        ac_hit := Hit{grab_key_focus: false}
        View{width: Fill height: Fill flow: Right spacing: 8 align: Align{y: 0.5} padding: Inset{left: 8 right: 6}
            ac_text := Text{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 9}}
            RoundedView{width: Fit height: Fit align: Align{x: 0.5 y: 0.5} padding: Inset{left: 6 right: 6 top: 1 bottom: 1} draw_bg +: {color: hairline border_radius: 7}
                ac_badge := Muted{width: Fit height: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 7.5}}
            }
        }
    }
    let AcPopup = RoundedView{
        visible: false width: Fill height: Fit flow: Down padding: 4 margin: Inset{left: 58 bottom: 6} draw_bg +: {color: field_bg border_radius: 6}
        ac0 := AcRow{}
        ac1 := AcRow{}
        ac2 := AcRow{}
        ac3 := AcRow{}
        ac4 := AcRow{}
        ac5 := AcRow{}
        ac6 := AcRow{}
        ac7 := AcRow{}
    }
    let Chip = QuietButton{height: 24 padding: Inset{left: 9 right: 9 top: 2 bottom: 2} draw_bg +: {color: field_bg color_hover: hairline color_focus: field_bg border_radius: 12}}
    // One choice among a few: the one taken stands on the selection tint.
    let Choice = View{width: Fit height: 24 flow: Right
        pick := Chip{}
        picked := Chip{visible: false draw_text +: {color: theme.color_text} draw_bg +: {color: selection color_hover: selection color_down: selection color_focus: selection}}
    }
    // The sidebar's heading over the AI virtual mailboxes, with the button that makes one.
    let SheetHeading = View{width: Fill height: 30 flow: Right spacing: 2 align: Align{y: 0.5} padding: Inset{left: 8 top: 6}
        name := Muted{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_bold{font_size: 8.25}}
        smart_new := QuietButton{height: 20 padding: Inset{left: 6 right: 6 top: 1 bottom: 1} text: "+ New" draw_text +: {color: theme.color_focus color_hover: theme.color_focus text_style: theme.font_bold{font_size: 8.25}}}
    }
    // One skip rule in the drawer: on or off, what it matches, why, and mail it skipped.
    let SkipRuleRow = View{width: Fill height: Fit flow: Down spacing: 1 padding: Inset{left: 12 right: 8 top: 4 bottom: 5}
        View{width: Fill height: 24 flow: Right spacing: 6 align: Align{y: 0.5}
            rule_toggle := CheckBox{text: ""}
            rule_pattern := Text{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 9}}
            rule_delete := QuietButton{height: 22 text: "Delete"}
        }
        rule_detail := Muted{height: Fit max_lines: 1 text_overflow: Ellipsis margin: Inset{left: 28} draw_text.text_style: theme.font_regular{font_size: 8.25}}
        rule_samples := Muted{visible: false height: Fit max_lines: 1 text_overflow: Ellipsis margin: Inset{left: 28} draw_text.text_style: theme.font_regular{font_size: 8.25}}
    }
    let FormRow = View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}}
    let FormChoices = View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 4}
    mod.widgets.MailboxView = set_type_default() do mod.widgets.MailboxViewBase{
        width: Fill height: Fill flow: Overlay show_bg: true draw_bg.color: theme.color_bg_app
        reading_sans: theme.font_regular{}
        mail_settings := MailSettingsView{visible: false}
        chrome := View{visible: false width: Fill height: Fill flow: Down
            account_notice := SolidView{visible: false width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}
                padding: Inset{left: 16 right: 12 top: 6 bottom: 6} draw_bg.color: notice_bg
                account_notice_text := Text{}
                dismiss_notice := QuietButton{text: "Dismiss"}
            }
            // Shown when Google no longer accepts the saved sign-in. The
            // cached mail below stays readable.
            auth_banner := SolidView{visible: false width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5} padding: Inset{left: 16 right: 12 top: 6 bottom: 6} show_bg: true draw_bg.color: notice_bg
                auth_banner_text := Text{text: "Gmail session expired — Sign in again"}
                reconnect_copy := QuietButton{visible: false text: "Copy Sign-In Link" draw_text +: {color: theme.color_text}}
                reconnect_cancel := Button{visible: false text: "Cancel Sign-In" height: 26}
                reconnect := Button{text: "Sign in again" height: 26}
            }
            permissions := View{visible: false width: Fill height: Fit flow: Down spacing: 8 padding: 16
                permission_text := Text{}
                View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}
                    settings := Button{text: "Open Privacy Settings" height: 28}
                    retry := Button{text: "Try Again" height: 28}
                    reimport := Button{text: "Reimport" height: 28}
                }
            }
            content := View{width: Fill height: Fill flow: Right
                sidebar := View{width: 216 height: Fill flow: Down show_bg: true draw_bg.color: sidebar_bg
                    folders := PortalList{scroll_bar: MailScrollBar{} width: Fill height: Fill margin: Inset{left: 6 right: 6 top: 2} Folder := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_projects.svg")}}}}
                        Inbox := FolderRow{}
                        AllMail := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_mail.svg")}}}}
                        Sent := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_sent.svg")}}}}
                        Drafts := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_drafts.svg")}}}}
                        Archive := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_archive.svg")}}}}
                        Trash := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_trash.svg")}}}}
                        Spam := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_junk.svg")}}}}
                        Starred := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_star.svg")}}}}
                        Unread := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_unread.svg")}}}}
                        Attachment := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_attachment.svg")}}}}
                        Sheet := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/outline_projects.svg")}}}}
                        SheetNew := FolderRow{contents +: {glyph +: {draw_icon +: {svg: crate_resource("self:resources/icons/compose.svg")}}}}
                        SheetHeading := SheetHeading{}
                        Heading := FolderHeading{}}
                    Rule{}
                    sidebar_footer := View{width: Fill height: 40 flow: Overlay
                        View{width: Fill height: Fill flow: Right align: Align{y: 0.5} padding: Inset{left: 14 right: 14} spacing: 8
                            connection := RoundedView{width: 6 height: 6 draw_bg +: {color: #x31b678 border_radius: 3}}
                            View{width: Fill height: Fit flow: Down spacing: 1
                                account_status := Strong{text: "On this Mac" max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_bold{font_size: 9}}
                                sync_summary := Muted{max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                            }
                            Glyph{draw_icon.svg: crate_resource("self:resources/icons/outline_settings.svg")}
                        }
                        footer_settings := Hit{}
                    }
                }
                sidebar_rule := VRule{}
                list_column := View{width: 330 height: Fill flow: Down
                    messages := PortalList{scroll_bar: MailScrollBar{} width: Fill height: Fill
                        Message := MessageRow{}
                        MessageRead := MessageRow{contents +: {top +: {sender +: {draw_text +: {text_style: theme.font_regular{font_size: 9.75}}}}}}
                        MessageUnread := MessageRow{contents +: {subject +: {draw_text +: {text_style: theme.font_bold{font_size: 8.25}}}}}
                        Draft := DraftRow{}
                    }
                    list_empty := View{visible: false width: Fill height: Fit flow: Down padding: 18 spacing: 4
                        list_empty_title := Strong{text: "No messages found"}
                        list_empty_hint := Muted{text: "Try a different search or choose another mailbox."}
                    }
                }
                // An AI virtual mailbox, in the list's place: its banner, its
                // skip rules when asked for, and its spreadsheet, live.
                virtual_sheet_column := View{visible: false width: Fill height: Fill flow: Down
                    smart_banner := View{width: Fill height: Fit flow: Down spacing: 6 padding: Inset{left: 16 right: 12 top: 9 bottom: 9} show_bg: true draw_bg.color: sidebar_bg
                        View{width: Fill height: 22 flow: Right spacing: 8 align: Align{y: 0.5}
                            smart_title := Strong{width: Fit height: Fit max_lines: 1 draw_text.text_style: theme.font_bold{font_size: 11.25}}
                            RoundedView{width: Fit height: Fit align: Align{x: 0.5 y: 0.5} padding: Inset{left: 7 right: 7 top: 2 bottom: 2} draw_bg +: {color: selection border_radius: 8}
                                smart_badge := Text{width: Fit height: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 8.25}}
                            }
                            smart_file := Muted{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                            smart_state := Muted{width: Fit height: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 8.25}}
                        }
                        View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 4
                            smart_run := Chip{text: "Start" draw_text +: {color: theme.color_text color_hover: theme.color_text text_style: theme.font_bold{font_size: 9}} draw_bg +: {color: selection color_hover: mix(theme.color_bg_app, theme.color_focus, 0.38) color_down: mix(theme.color_bg_app, theme.color_focus, 0.5) color_focus: selection}}
                            smart_scan_new := Chip{text: "Scan New"}
                            smart_rules_btn := Chip{text: "Rules (0)"}
                            smart_copy_path := Chip{text: "Copy .xlsx Path"}
                            smart_reveal := Chip{text: "Reveal .xlsx"}
                            smart_edit := Chip{text: "Edit"}
                            smart_delete := Chip{text: "Delete"}
                        }
                        View{width: Fill height: 16 flow: Right spacing: 10 align: Align{y: 0.5}
                            smart_progress := ProgressBar{width: 150 height: 6}
                            smart_stats := Muted{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                        }
                        smart_notice := Text{visible: false height: Fit max_lines: 2 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 9}}
                    }
                    Rule{}
                    smart_rules_drawer := View{visible: false width: Fill height: 210 flow: Down
                        View{width: Fill height: 30 flow: Right spacing: 8 align: Align{y: 0.5} padding: Inset{left: 16 right: 8}
                            Strong{width: Fit height: Fit text: "Skip Rules"}
                            Muted{height: Fit max_lines: 1 text_overflow: Ellipsis text: "Mail a rule matches is skipped before the model reads it." draw_text.text_style: theme.font_regular{font_size: 8.25}}
                            smart_rule_rescan := CheckBox{text: "Re-scan what a rule skipped when it goes"}
                            smart_rules_close := QuietButton{text: "Close"}
                        }
                        Rule{}
                        smart_rules_empty := Muted{visible: false height: Fit padding: Inset{left: 16 right: 16 top: 10 bottom: 4} text: "No skip rules yet. The model proposes them while it scans, and you can add your own below."}
                        smart_rules := PortalList{scroll_bar: MailScrollBar{} width: Fill height: Fill
                            SkipRule := SkipRuleRow{}
                        }
                        Rule{}
                        View{width: Fill height: 38 flow: Right spacing: 6 align: Align{y: 0.5} padding: Inset{left: 16 right: 8}
                            smart_rule_field := Chip{text: "From"}
                            smart_rule_pattern := Field{height: 26 empty_text: "A pattern that mail to skip matches, e.g. newsletter@"}
                            smart_rule_shared := CheckBox{text: "All mailboxes"}
                            smart_rule_add := Button{text: "Add Rule" height: 26}
                        }
                        smart_rule_error := Text{visible: false height: Fit padding: Inset{left: 16 right: 16 bottom: 6} draw_text +: {color: error_text text_style: theme.font_regular{font_size: 9}}}
                        Rule{}
                    }
                    virtual_sheets := MpSheets{}
                }
                rhs_rule := VRule{}
                // The reader, the writer and the PDF take turns here; the link bar floats over
                // the reader's foot.
                reader_column := View{width: Fill height: Fill flow: Overlay align: Align{y: 1.0}
                    reader_placeholder := View{width: Fill height: Fill flow: Down align: Align{x: 0.5 y: 0.45} spacing: 8 padding: 28
                        Icon{width: 34 height: 34 icon_walk: Walk{width: 34 height: 34} draw_icon +: {svg: crate_resource("self:resources/icons/outline_inbox.svg") color: secondary}}
                        Strong{width: Fit text: "No Message Selected" draw_text.text_style: theme.font_bold{font_size: 11.25}}
                    }
                    reader := ScrollYView{scroll_bars +: {scroll_bar_y: MailScrollBar{}} visible: false width: Fill height: Fill flow: Down
                        reader_content := View{width: Fill height: Fit flow: Down spacing: 6 padding: Inset{left: 18 right: 18 top: 8 bottom: 16}
                            View{width: Fill height: Fit flow: Right spacing: 10 align: Align{y: 0.5}
                                avatar := RoundedView{width: 32 height: 32 align: Align{x: 0.5 y: 0.5} draw_bg +: {color: selection border_radius: 16}
                                    initials := Strong{width: Fit draw_text +: {color: theme.color_focus text_style: theme.font_bold{font_size: 9.75}}}
                                }
                                View{width: Fill height: Fit flow: Down spacing: 3
                                    View{width: Fill height: Fit flow: Right spacing: 10 align: Align{y: 0.5}
                                        from := Selectable{}
                                        reader_date := Muted{width: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 9}}
                                    }
                                    View{width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 6
                                        to := Selectable{font_size: 9 font_color: secondary}
                                        mailbox := Muted{width: Fit{max: FitBound.Abs(130)} max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 9}}
                                    }
                                    // A narrow reader puts the date on its own line (see
                                    // `layout_columns`), leaving the sender the row.
                                    reader_date_below := Muted{visible: false width: Fill max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 9}}
                                }
                            }
                            subject := Selectable{font_size: 11.25}
                            Rule{}
                            rich_tools := View{visible: false width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6 align: Align{y: 0.5}
                                RoundedView{width: Fit height: 22 flow: Right align: Align{y: 0.5} draw_bg +: {color: field_bg border_radius: 11}
                                    dark_active := PaperMode{name.text: "Auto Dark"}
                                    paper_toggle := Chip{width: 76 height: 22 text: "Original" align: Align{x: 0.5 y: 0.5} draw_text +: {color: theme.color_text}}
                                    original_active := PaperMode{visible: false name.text: "Original"}
                                }
                                blocked_pill := RoundedView{visible: false width: Fit height: 22 flow: Right align: Align{y: 0.5} padding: Inset{left: 9 right: 9} draw_bg +: {color: field_bg border_radius: 12}
                                    blocked_text := Muted{width: Fit draw_text.text_style: theme.font_regular{font_size: 8.25}}
                                }
                            }
                            // Plain-text mail (and HTML mail cached before it was kept as sent)
                            // in the theme's own colours.
                            plain_body := View{width: Fill height: Fit
                                body := Html{text_style_serif: TextFlow.text_style_serif selectable: true width: Fill height: Fit padding: 0 font_size: 9.75 font_color: theme.color_text paragraph_margin: Inset{top: 0.3 bottom: 0.5} draw_text.color: theme.color_text
                                    a := HtmlLink{color: theme.color_focus hover_color: theme.color_text pressed_color: theme.color_focus}
                                }
                            }
                            // Measure the HTML at its final width before showing its paper.
                            html_paper := RoundedView{visible: false show_bg: false width: Fill height: Fit padding: 10 draw_bg +: {border_radius: 8 border_size: 1}
                                rich_body := StaticHtmlView{width: Fill height: Fit}
                            }
                            attachments := View{visible: false width: Fill height: Fit flow: Down spacing: 6
                                Rule{}
                                Muted{text: "Attachments" draw_text.text_style: theme.font_bold{font_size: 8.25}}
                                RoundedView{width: Fill height: Fit flow: Down spacing: 0 padding: 4 draw_bg +: {color: field_bg border_radius: 6}
                                    att0 := AttachmentRow{}
                                    att1 := AttachmentRow{}
                                    att2 := AttachmentRow{}
                                    att3 := AttachmentRow{}
                                    att4 := AttachmentRow{}
                                    att5 := AttachmentRow{}
                                    att6 := AttachmentRow{}
                                    att7 := AttachmentRow{}
                                    att8 := AttachmentRow{}
                                    att9 := AttachmentRow{}
                                    att10 := AttachmentRow{}
                                    att11 := AttachmentRow{}
                                    att12 := AttachmentRow{}
                                    att13 := AttachmentRow{}
                                    att14 := AttachmentRow{}
                                    att15 := AttachmentRow{}
                                    attachment_more := Muted{visible: false padding: Inset{left: 8 top: 4 bottom: 4}}
                                }
                                attachment_status := Muted{visible: false}
                            }
                            coverage := Muted{visible: false draw_text.text_style: theme.font_regular{font_size: 9}}
                        }
                    }
                    // The Email Writer, in the reader's place: one window and
                    // no sheet over it. Its draft lives on this computer.
                    writer := View{visible: false width: Fill height: Fill flow: Down padding: Inset{left: 24 right: 24 top: 10 bottom: 14}
                        writer_error := RoundedView{visible: false width: Fill height: Fit padding: Inset{left: 10 right: 10 top: 7 bottom: 7} margin: Inset{bottom: 6} draw_bg +: {color: notice_bg border_radius: 6}
                            writer_error_text := Text{}
                        }
                        WriterLine{WriterName{text: "From"} compose_from := Muted{height: Fit max_lines: 1 text_overflow: Ellipsis}
                            next_sender := QuietButton{visible: false text: "Change account"}
                        }
                        Rule{}
                        WriterLine{WriterName{text: "To"} compose_to := WriterField{}}
                        ac_popup_to := AcPopup{}
                        Rule{}
                        WriterLine{WriterName{text: "Cc"} compose_cc := WriterField{}}
                        ac_popup_cc := AcPopup{}
                        Rule{}
                        WriterLine{WriterName{text: "Subject"} compose_subject := WriterField{}}
                        Rule{}
                        // The writing assistant: a local Qwen 3.8 through AI Hub.
                        // Its chips wrap when the column narrows.
                        compose_ai_bar := View{width: Fill height: Fit flow: Down
                            ai_row := View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 4 padding: Inset{top: 4 bottom: 4}
                                ai_toggle := QuietButton{height: 24 text: "AI Write · On this device" draw_text +: {color: theme.color_text}}
                                ai_draft_reply := Chip{visible: false text: "Draft Reply"}
                                ai_polish := Chip{text: "Polish"}
                                ai_shorter := Chip{text: "Shorter"}
                                ai_formal := Chip{text: "More Formal"}
                                ai_friendlier := Chip{text: "Friendlier"}
                                ai_undo := Chip{visible: false text: "Undo AI" draw_text +: {color: theme.color_text}}
                            }
                            ai_prompt_row := View{visible: false width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5} padding: Inset{bottom: 6}
                                compose_ai_prompt := Field{height: 28 empty_text: "What should the assistant write?"}
                                ai_lan := QuietButton{text: "Use LAN…"}
                                ai_generate := Button{text: "Generate" height: 28}
                                ai_cancel := Button{visible: false text: "Cancel" height: 28}
                            }
                            compose_ai_preview_box := RoundedView{visible: false width: Fill height: Fit flow: Down spacing: 6 padding: 10 margin: Inset{bottom: 6} draw_bg +: {color: field_bg border_radius: 6}
                                ai_status := Muted{draw_text.text_style: theme.font_regular{font_size: 8.25}}
                                ai_subject := Strong{visible: false}
                                ai_preview_scroll := ScrollYView{scroll_bars +: {scroll_bar_y: MailScrollBar{}} visible: false width: Fill height: 150 flow: Down
                                    compose_ai_preview_text := Text{}
                                }
                                View{width: Fill height: Fit flow: Right spacing: 6 align: Align{y: 0.5}
                                    ai_replace := Button{visible: false text: "Replace Draft" height: 26}
                                    ai_insert := Button{visible: false text: "Insert Below" height: 26}
                                    ai_discard := QuietButton{text: "Discard"}
                                }
                            }
                        }
                        Rule{}
                        compose_body := BareInput{height: Fill is_multiline: true submit_on_enter: false padding: Inset{left: 0 top: 10 right: 0 bottom: 6} empty_text: "Write your message" draw_text +: {text_style: theme.font_regular{font_size: 9.75}}}
                    }
                    // A PDF attachment, read here in the reader's place.
                    pdf_pane := View{visible: false width: Fill height: Fill flow: Down
                        View{width: Fill height: 36 flow: Right spacing: 6 align: Align{y: 0.5} padding: Inset{left: 10 right: 14}
                            pdf_back := QuietButton{text: "Back to Email" draw_text +: {color: theme.color_text} draw_icon.svg: crate_resource("self:resources/icons/back.svg")}
                            pdf_name := Strong{height: Fit max_lines: 1 text_overflow: Ellipsis}
                            pdf_pages := Muted{width: Fit height: Fit max_lines: 1 draw_text.text_style: theme.font_regular{font_size: 8.25}}
                        }
                        View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 4 padding: Inset{left: 14 right: 12 bottom: 8}
                            pdf_zoom_out := Chip{text: "−"}
                            pdf_zoom_reset := Chip{text: "100%"}
                            pdf_zoom_fit := Chip{text: "Fit"}
                            pdf_zoom_in := Chip{text: "+"}
                            pdf_open := Chip{text: "Open Externally"}
                            pdf_copy := Chip{text: "Copy Path"}
                        }
                        Rule{}
                        pdf_status := Muted{visible: false height: Fit padding: Inset{left: 16 right: 16 top: 12 bottom: 12}}
                        pdf_viewer := PdfView{}
                    }
                    // The whole address of the HTML mail link under the pointer, wrapped over
                    // as many lines as it takes and never cut short.
                    link_bar := RoundedView{visible: false width: Fill height: Fit margin: Inset{left: 12 right: 12 bottom: 10} padding: Inset{left: 10 right: 10 top: 6 bottom: 6} draw_bg +: {color: #x202124f0 border_radius: 6}
                        link_bar_text := Label{width: Fill height: Fit padding: 0 draw_text +: {color: #xf1f3f4 wrap: Words text_style: theme.font_regular{font_size: 9}}}
                    }
                }
            }
        }
        help := View{visible: false width: Fill height: Fill flow: Overlay
            dismiss_tips := Hit{a11y_name: "Dismiss Search Tips"}
            tips_card := RoundedView{width: 350 height: Fit margin: Inset{top: 4 left: 216} padding: 12 flow: Down spacing: 6
                draw_bg +: {color: sidebar_bg border_radius: 12 border_size: 1 border_color: hairline}
                View{width: Fill height: 22 flow: Right align: Align{y: 0.5}
                    Strong{text: "Search tips"}
                    close_tips := QuietButton{width: 22 height: 22 padding: 0 spacing: 0 text: "" a11y_name: "Close Search Tips" draw_icon.svg: crate_resource("self:resources/icons/outline_clear.svg")}
                }
                Text{text: "Search the selected mailbox. Combine filters to narrow the results."}
                Muted{text: "account:alex@example.com   from:alex   to:sam"}
                Muted{text: "subject:invoice   has:attachment   is:unread"}
                Muted{text: "is:starred   after:2026-01-01"}
                Rule{}
                Text{text: "Use quotes for an exact phrase or put a minus sign before a word to exclude it."}
            }
        }
        // Connect Gmail: shown until an account is signed in. The card hangs
        // from a fixed top edge and its messages come last, so a message
        // appearing moves nothing the pointer is on.
        sign_in := ScrollYView{visible: false width: Fill height: Fill flow: Down align: Align{x: 0.5 y: 0.0} padding: Inset{left: 14 right: 14 top: 36 bottom: 24}
            sign_in_card := RoundedView{width: Fill{max: 500.} height: Fit flow: Down spacing: 9 padding: 24 draw_bg +: {color: sidebar_bg border_radius: 10}
                View{width: Fill height: Fit flow: Right spacing: 10 align: Align{y: 0.5}
                    Icon{width: 22 height: 22 icon_walk: Walk{width: 22 height: 22} draw_icon +: {svg: crate_resource("self:resources/icons/outline_inbox.svg") color: theme.color_focus}}
                    Strong{text: "Connect Gmail" draw_text.text_style: theme.font_bold{font_size: 12.75}}
                }
                Muted{text: "Mail signs in with Google in your browser and keeps the sign-in in this computer's credential store. Your password never passes through Mail."}
                Rule{}
                FieldName{text: "One-time setup in Google Cloud Console"}
                Muted{text: "1. Create a project. Enable the Gmail API for REST only."}
                Muted{text: "2. Add your email as a Test user on the OAuth consent screen."}
                Muted{text: "3. Create a Desktop app OAuth Client ID and paste its Client ID and Client secret below."}
                View{width: Fill height: 4}
                FieldName{text: "Client ID"}
                oauth_client_id := Field{empty_text: "Ends in .apps.googleusercontent.com"}
                FieldName{text: "Client secret"}
                oauth_client_secret := Field{is_password: true empty_text: "Client secret"}
                transport_choice := Button{height: 28 text: "Gmail API (REST)"}
                transport_hint := Muted{text: "Click to switch to SMTP and IMAP for sending, syncing and scanning."}
                View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 8 align: Align{y: 0.5} margin: Inset{top: 4}
                    sign_in_google := Button{text: "Sign in with Google" height: 30}
                    sign_in_cancel := Button{visible: false text: "Cancel Sign-In" height: 30}
                    sign_in_copy := QuietButton{visible: false height: 30 text: "Copy Sign-In Link"}
                }
                sign_in_status := Muted{visible: false text: "Waiting for you to finish signing in in your browser…"}
                sign_in_error := Text{visible: false draw_text +: {color: error_text}}
            }
        }
        ai_lan_modal := Modal{
            content +: {
                RoundedView{width: 330 height: Fit flow: Down padding: 18 spacing: 12 draw_bg +: {color: theme.color_bg_app border_radius: 10}
                    Strong{text: "Allow network AI for one request?"}
                    Text{text: "AI Hub may send your request, email address, recipients, subject, draft and original message to another hub and its model provider. Only continue if you trust them."}
                    View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6 align: Align{y: 0.5}
                        ai_stay_local := Button{text: "Cancel"}
                        ai_lan_once := Button{text: "Allow once and generate"}
                    }
                }
            }
        }
        sign_out_modal := Modal{
            content +: {
                RoundedView{width: 330 height: Fit flow: Down padding: 18 spacing: 12 draw_bg +: {color: theme.color_bg_app border_radius: 10}
                    confirm_account := Strong{text: "Delete local drafts and sign out?"}
                    Text{text: "Signing out deletes all unsent drafts on this device. These drafts are not backed up in Gmail."}
                    View{width: Fill height: Fit flow: Flow.Right{wrap: true} spacing: 6 align: Align{y: 0.5}
                        keep_account := Button{text: "Cancel"}
                        delete_and_sign_out := Button{text: "Delete drafts and sign out"}
                    }
                }
            }
        }
        // Make or change an AI virtual mailbox: a dialog in this window.
        smart_modal := Modal{
            content +: {
                smart_card := RoundedView{width: 600 height: 620 flow: Down draw_bg +: {color: theme.color_bg_app border_radius: 10}
                    View{width: Fill height: 44 flow: Right spacing: 8 align: Align{y: 0.5} padding: Inset{left: 20 right: 10}
                        smart_modal_title := Strong{height: Fit max_lines: 1 text: "New AI Virtual Mailbox" draw_text.text_style: theme.font_bold{font_size: 11.25}}
                        smart_cancel_x := QuietButton{width: 26 padding: 0 text: "×"}
                    }
                    Rule{}
                    smart_form := ScrollYView{scroll_bars +: {scroll_bar_y: MailScrollBar{}} width: Fill height: Fill flow: Down
                        View{width: Fill height: Fit flow: Down spacing: 6 padding: Inset{left: 20 right: 20 top: 12 bottom: 16}
                            FieldName{text: "Template"}
                            FormChoices{
                                smart_tpl0 := Choice{}
                                smart_tpl1 := Choice{}
                                smart_tpl2 := Choice{}
                                smart_tpl3 := Choice{}
                                smart_tpl4 := Choice{}
                            }
                            smart_columns := Muted{height: Fit draw_text.text_style: theme.font_regular{font_size: 8.25}}
                            View{width: Fill height: 2}
                            FieldName{text: "Name"}
                            smart_name := Field{empty_text: "2023 Invoices"}
                            smart_file_preview := Muted{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                            View{width: Fill height: 2}
                            FieldName{text: "What to look for"}
                            smart_prompt := Field{empty_text: "In your own words: what belongs in this mailbox"}
                            View{width: Fill height: 2}
                            FieldName{text: "Date Range"}
                            FormChoices{
                                smart_all_time := Choice{pick +: {text: "All Time"} picked +: {text: "All Time"}}
                                smart_year0 := Choice{}
                                smart_year1 := Choice{}
                                smart_year2 := Choice{}
                                smart_year3 := Choice{}
                                smart_year4 := Choice{}
                                smart_last90 := Choice{pick +: {text: "Last 90d"} picked +: {text: "Last 90d"}}
                                smart_custom := Choice{pick +: {text: "Custom"} picked +: {text: "Custom"}}
                            }
                            smart_date_input := Field{empty_text: "all of 2023 · 2023 Q4 · 2023-06 · last 90 days · 2023-01-01 to 2023-06-30"}
                            FormRow{
                                Muted{width: Fit height: Fit text: "From"}
                                smart_date_from := Field{width: 116 empty_text: "YYYY-MM-DD"}
                                Muted{width: Fit height: Fit text: "To"}
                                smart_date_to := Field{width: 116 empty_text: "YYYY-MM-DD"}
                                smart_date_preview := Muted{height: Fit max_lines: 1 text_overflow: Ellipsis draw_text.text_style: theme.font_regular{font_size: 8.25}}
                            }
                            smart_date_error := Text{visible: false height: Fit draw_text +: {color: error_text text_style: theme.font_regular{font_size: 9}}}
                            View{width: Fill height: 2}
                            FieldName{text: "Scope"}
                            FormRow{
                                smart_scope_inbox := Choice{pick +: {text: "Inbox"} picked +: {text: "Inbox"}}
                                smart_scope_all := Choice{pick +: {text: "All Mail"} picked +: {text: "All Mail"}}
                                View{width: Fill height: 1}
                                smart_shared_rules := CheckBox{text: "Shared Mailing-List Skip Rules"}
                            }
                            View{width: Fill height: 2}
                            FormRow{
                                FieldName{height: Fit text: "Search Instructions for Qwen 3.8"}
                                smart_reset_prompt := QuietButton{text: "Reset to template default"}
                            }
                            smart_system_prompt := TextInput{width: Fill height: Fit is_multiline: true submit_on_enter: false}
                            smart_parallel := CheckBox{text: "Use all AI Hub GPUs in parallel"}
                        }
                    }
                    Rule{}
                    View{width: Fill height: 50 flow: Right spacing: 8 align: Align{y: 0.5} padding: Inset{left: 20 right: 14}
                        smart_form_error := Text{height: Fit max_lines: 2 text_overflow: Ellipsis draw_text +: {color: error_text text_style: theme.font_regular{font_size: 9}}}
                        smart_cancel := QuietButton{height: 30 text: "Cancel"}
                        smart_create := Button{text: "Create & Start Scan" height: 30}
                    }
                }
            }
        }
        // A finished sign-in, over the mailbox: it fades on its own and
        // moves nothing.
        auth_toast := View{visible: false width: Fill height: Fill align: Align{x: 0.5 y: 1.0} padding: Inset{bottom: 22}
            RoundedView{width: Fit height: Fit flow: Right spacing: 10 align: Align{y: 0.5} padding: Inset{left: 14 right: 6 top: 5 bottom: 5}
                draw_bg +: {color: success_bg border_radius: 9}
                auth_toast_text := Text{width: Fit draw_text +: {color: success_text}}
                dismiss_toast := QuietButton{text: "Dismiss"}
            }
        }
        // Last, so it draws over everything above.
        oauth_sheet := OAuthSheet{}
    }
}

/// Where a Gmail account's settings and secrets live, and the servers it
/// talks to. Tests point every part at a scratch folder, an in-memory
/// store and a loopback server.
pub struct GmailEnv {
    pub accounts: AccountConfigStore,
    pub credentials: Arc<dyn CredentialStore>,
    pub oauth: OAuthEndpoints,
    pub api: GmailEndpoints,
}

impl GmailEnv {
    /// The person's own: Mail's data folder, the system credential store
    /// and Google's servers.
    pub fn system() -> Result<Self, String> {
        Ok(Self {
            accounts: AccountConfigStore::new(AccountConfigStore::default_path()?),
            credentials: default_credential_store(),
            oauth: OAuthEndpoints::default(),
            api: GmailEndpoints::default(),
        })
    }
}

/// A Client ID as Google issues them, or what to do about the one typed.
pub fn validate_client_id(typed: &str) -> Result<String, String> {
    let id = typed.trim();
    if id.is_empty() {
        return Err("Paste the Client ID of your Desktop app OAuth client to sign in.".into());
    }
    let well_formed = id.strip_suffix(".apps.googleusercontent.com").is_some_and(|name| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    });
    if !well_formed {
        return Err(
            "A Google Client ID ends in .apps.googleusercontent.com. Copy it from the Desktop app client in Google Cloud Console."
                .into(),
        );
    }
    Ok(id.to_owned())
}

/// What the sign-in form starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefill {
    pub client_id: String,
    /// The secret field's placeholder: where the secret comes from when
    /// the field is left empty.
    pub secret_hint: &'static str,
}

impl Default for Prefill {
    fn default() -> Self {
        prefill(None, false, None, false)
    }
}

/// The environment's client wins over the saved one; a secret that is
/// already known is named, never shown.
pub fn prefill(env_id: Option<&str>, env_secret: bool, saved: Option<&SavedAccount>, stored_secret: bool) -> Prefill {
    Prefill {
        client_id: env_id.or(saved.map(|account| account.client_id.as_str())).unwrap_or("").to_owned(),
        secret_hint: if env_id.is_some() && env_secret {
            "From environment"
        } else if stored_secret {
            "Stored securely"
        } else {
            "Client secret"
        },
    }
}

fn matching_env_secret(client_id: &str, (env_id, secret): (Option<String>, Option<SecretString>)) -> Option<SecretString> {
    secret.filter(|_| env_id.as_deref() == Some(client_id))
}

/// Keep secrets supplied by the environment out of the persistent store.
fn client_config(
    env: &GmailEnv, client_id: &str, transport: Transport, typed: Option<SecretString>,
) -> Result<(OAuthClientConfig, Option<SecretString>), String> {
    let from_env = matching_env_secret(client_id, env_client_credentials());
    let saved = match typed.filter(|secret| !secret.is_empty()) {
        Some(secret) => Some(secret),
        None if from_env.is_some() => None,
        None => env.accounts.client_secret(&*env.credentials, client_id)?,
    };
    let config = OAuthClientConfig {
        transport, client_id: client_id.to_owned(), client_secret: saved.clone().or(from_env), endpoints: env.oauth.clone(),
    };
    Ok((config, saved))
}

pub fn open_account(env: &GmailEnv, account: &SavedAccount, cancel: CancelToken) -> Result<Option<Arc<GmailClient>>, String> {
    let Some(tokens) = env.accounts.load_tokens(&*env.credentials, account)? else {
        return Ok(None);
    };
    if !account.transport.granted(&tokens.scope) || contacts::validate_email_addr(&account.email).is_none() {
        return Err("The saved account needs a new sign-in for this mail transport.".into());
    }
    let (config, _) = client_config(env, &account.client_id, account.transport, None)?;
    let manager = TokenManager::for_account(&env.accounts, account, config, env.credentials.clone(), tokens);
    Ok(Some(Arc::new(GmailClient::new(env.api.clone(), Arc::new(manager), cancel))))
}

enum SignInTarget {
    Connect,
    Add,
    Reconnect(String),
}

/// Verify the address before saving. Keep the token manager alive across
/// the identity request, which may itself rotate the refresh token.
fn sign_in(
    env: &GmailEnv,
    client_id: &str,
    transport: Transport,
    typed_secret: Option<SecretString>,
    target: SignInTarget,
    cancel: &CancelToken,
    on_url: &mut dyn FnMut(&PendingAuthFlow),
) -> Result<SavedAccount, String> {
    if cancel.is_cancelled() {
        return Err("Sign-in cancelled".into());
    }
    let attempt = env.accounts.preflight(&*env.credentials)?;
    let (config, saved) = client_config(env, client_id, transport, typed_secret)?;
    if config.client_secret.as_ref().is_none_or(SecretString::is_empty) {
        return Err("Enter the client secret for this Desktop app client.".into());
    }
    if cancel.is_cancelled() {
        return Err("Sign-in cancelled".into());
    }
    let login_hint = match &target {
        SignInTarget::Reconnect(email) => Some(email.as_str()),
        _ => None,
    };
    let flow = PendingAuthFlow::start(&config, login_hint).map_err(|error| error.to_string())?;
    on_url(&flow);
    let (redirect_uri, verifier) = (flow.redirect_uri.clone(), flow.pkce.verifier.clone());
    let code = flow.wait_for_callback(cancel, CALLBACK_TIMEOUT).map_err(|error| error.to_string())?;
    let tokens = exchange_authorization_code(&config, &code, &redirect_uri, &verifier, unix_now(), cancel)
        .map_err(|error| error.to_string())?;
    let probe = Arc::new(TokenManager::new(String::new(), config, Arc::new(MemoryCredentialStore::new()), tokens));
    let client = GmailClient::new(env.api.clone(), probe.clone(), cancel.clone());
    let email = match transport {
        Transport::GmailRest => client.get_profile().map(|profile| profile.email),
        Transport::GmailSmtpImap => client.verified_email(),
    }.map_err(|error| error.to_string())?;
    let email = contacts::validate_email_addr(&email).ok_or("Google returned an invalid account address.")?;
    if login_hint.is_some_and(|expected| !expected.eq_ignore_ascii_case(&email)) {
        return Err("Google returned a different account. Reconnect with the original account.".into());
    }
    if matches!(target, SignInTarget::Add) && env.accounts.load()?.accounts.iter().any(|a| a.email.eq_ignore_ascii_case(&email)) {
        return Err("This account is already saved. Use Re-authorize in Mail Settings.".into());
    }
    let account = SavedAccount { email, client_id: client_id.to_owned(), transport, ..Default::default() };
    env.accounts.commit_sign_in(&*env.credentials, attempt, account, &probe.current_tokens(), saved.as_ref(), cancel)
}

/// Disconnect locally before revocation, fencing any late token writes.
/// A false result means remote revocation was not confirmed.
pub fn sign_out(env: &GmailEnv, account: &SavedAccount, cancel: &CancelToken) -> Result<bool, String> {
    let tokens = env.accounts.disconnect(&*env.credentials, account)?;
    let revoked = tokens.is_some_and(|tokens| revoke_token(&env.oauth, &tokens.refresh_token, cancel).is_ok());
    let path = env.accounts.cache_path_for(&account.email);
    let attachments = match std::fs::remove_dir_all(attachment_dir(&path)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(|e| e.to_string()),
    };
    let cache = MailIndex::remove_cache(&path);
    let local = LocalComposeStore::remove_db(&env.accounts.local_db_path_for(&account.email));
    // The scanner's own: what it queued and read, and the attachments it
    // kept. The spreadsheets it wrote are the person's documents and stay.
    let scan_path = env.accounts.ai_scan_db_path_for(&account.email);
    let scan = AiScannerStore::remove_db(&scan_path);
    let imap_scan = AiScannerStore::remove_db(&Transport::GmailSmtpImap.cache_path(scan_path));
    let scan_files = AttachmentCache::for_account(&env.accounts, &account.email).remove_all();
    let imap_path = Transport::GmailSmtpImap.cache_path(path);
    let imap_files = match std::fs::remove_dir_all(attachment_dir(&imap_path)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(|e| e.to_string()),
    };
    let imap = MailIndex::remove_cache(&imap_path);
    attachments.and(cache).and(imap_files).and(imap).and(local).and(scan).and(imap_scan).and(scan_files)
        .map_err(|_| "Disconnected locally, but some local files could not be removed.")?;
    Ok(revoked)
}

struct OpenAccount {
    email: String,
    make_primary: bool,
}

/// What the start of Gmail mode finds, read off the UI thread: the
/// credential store may ask the person before it answers.
struct Startup {
    accounts: AccountsConfig,
    opened: Option<(SavedAccount, Arc<GmailClient>)>,
    prefill: Prefill,
    error: Option<String>,
}

fn startup(env: &GmailEnv, requested: Option<&OpenAccount>, demo: bool) -> Startup {
    if demo {
        let dir = env.accounts.mail_dir();
        let error = if dir.join("accounts.json").is_file() { None } else { crate::inbox_demo::populate(dir).err() };
        return Startup { accounts: crate::inbox_demo::accounts(), opened: None, prefill: Prefill::default(), error };
    }
    let (env_id, env_secret) = env_client_credentials();
    let (mut accounts, mut error) = match env.accounts.recover(&*env.credentials).and_then(|_| env.accounts.load()) {
        Ok(accounts) => (accounts, None),
        Err(error) => (AccountsConfig::default(), Some(error)),
    };
    // Secrets an earlier Mail kept apart move into the vault before the
    // first read. A refusal leaves the accounts listed and asks nothing more.
    if let Err(failure) = env.credentials.import_legacy(&accounts.accounts) {
        error = Some(failure.to_string());
    }
    let saved = match requested {
        Some(target) => accounts.accounts.iter().find(|saved| saved.email.eq_ignore_ascii_case(&target.email)),
        None => accounts.active(),
    }.cloned();
    let mut opened = None;
    if let Some(account) = saved.as_ref().filter(|_| error.is_none()) {
        match open_account(env, account, CancelToken::new()) {
            Ok(Some(client)) => {
                if requested.is_some_and(|target| target.make_primary) {
                    match env.accounts.set_primary(account) {
                        Ok(config) => accounts = config,
                        Err(message) => error = Some(message),
                    }
                }
                opened = Some((account.clone(), client));
            }
            Ok(None) => {}
            Err(message) => error = Some(message),
        }
    }
    let client_id = env_id.clone().or_else(|| saved.as_ref().map(|account| account.client_id.clone()));
    let stored = match client_id {
        None => false,
        // Never a second request after a failed one: a refused Keychain
        // prompt is not asked again in the same start.
        Some(_) if error.is_some() => false,
        // Opening the account has read this client's secret already.
        Some(id) if opened.as_ref().is_some_and(|(account, _)| account.client_id == id) => {
            accounts.accounts.iter().any(|account| account.client_id == id && account.has_client_secret)
        }
        Some(id) => match env.accounts.client_secret(&*env.credentials, &id) {
            Ok(secret) => secret.is_some(),
            Err(message) => {
                error = Some(message);
                false
            }
        },
    };
    Startup { accounts, opened, prefill: prefill(env_id.as_deref(), env_secret.is_some(), saved.as_ref(), stored), error }
}

/// Only the opaque one-use loopback link may pass through the WM or
/// process arguments. Navigation is acknowledged by the listener.
fn browser_request(link: &str) -> makepad_wm_api::WmRequest {
    makepad_wm_api::WmRequest::Open { app: Some("browser".into()), path: link.to_owned() }
}

fn launch_browser(cx: &mut Cx, link: &str) -> Result<&'static str, &'static str> {
    let failed = "Could not open Makepad Browser. Copy the sign-in link on this device or cancel and try again.";
    if cfg!(test) {
        return Err(failed);
    }
    match open_in_browser(cx, link) {
        (Browser::Makepad, true) => Ok("Opening Makepad Browser…"),
        (Browser::Makepad, false) => Err(failed),
        (Browser::System, true) => Ok("Requesting the system browser…"),
        (Browser::System, false) => Err("Could not start the system browser. Copy the link on this device or cancel and try again."),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Browser {
    Makepad,
    System,
}

/// Opens a web address in a browser: Makepad Browser through the window manager when Mail is
/// hosted, else the Makepad Browser binary beside Mail's own, else the system's browser.
/// Which one it asked, and whether that started.
fn open_in_browser(cx: &mut Cx, url: &str) -> (Browser, bool) {
    if cfg!(makepad_os) || makepad_wm_api::hosted(cx) {
        return (Browser::Makepad, makepad_wm_api::send(cx, &browser_request(url)));
    }
    if let Some(path) = makepad_wm_api::sibling_app("browser") {
        use std::process::{Command, Stdio};
        let started = Command::new(path).arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        return (Browser::Makepad, started.is_ok());
    }
    (Browser::System, open_with_system(cx, url))
}

const AUTO_DARK: ColorSchemeMode = ColorSchemeMode::AutoDark {
    surface: [0x1b, 0x1f, 0x26], text: [0xe6, 0xed, 0xf3], accent: [0x58, 0xa6, 0xff],
};

/// Where a link of a message leads.
#[derive(Clone, Debug, PartialEq, Eq)]
enum LinkTarget {
    /// An `http:` or `https:` address, for a browser.
    Web(String),
    /// A `mailto:` link: a new message with what it fills in (RFC 6068).
    Mail { to: String, cc: String, subject: String, body: String },
}

/// What `url` leads to; `None` for anything but a web address or a `mailto:` link.
fn link_target(url: &str) -> Option<LinkTarget> {
    let url = url.trim();
    let scheme = |name: &str| url.get(..name.len()).is_some_and(|s| s.eq_ignore_ascii_case(name));
    if scheme("https://") || scheme("http://") {
        return Some(LinkTarget::Web(url.to_owned()));
    }
    if !scheme("mailto:") {
        return None;
    }
    let (to, query) = url["mailto:".len()..].split_once('?').unwrap_or((&url["mailto:".len()..], ""));
    let decode = |text: &str| String::from_utf8_lossy(&crate::mime::percent(text)).trim().to_owned();
    let (mut tos, mut ccs, mut subject, mut body) = (vec![decode(to)], Vec::new(), String::new(), String::new());
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key.to_ascii_lowercase().as_str() {
            "to" => tos.push(decode(value)),
            "cc" => ccs.push(decode(value)),
            "subject" => subject = decode(value),
            "body" => body = String::from_utf8_lossy(&crate::mime::percent(value)).replace("\r\n", "\n"),
            _ => {}
        }
    }
    let join = |list: Vec<String>| list.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    Some(LinkTarget::Mail { to: join(tos), cc: join(ccs), subject, body })
}

/// Hand `target` (a web address or a file) to the system's default
/// application. False when nothing could be started.
fn open_with_system(cx: &mut Cx, target: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        let _ = cx;
        use std::process::{Command, Stdio};
        Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        cx.open_url(target, OpenUrlInPlace::No);
        true
    }
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn attachment_url(path: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut url = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            url.push(b as char);
        } else {
            use std::fmt::Write;
            write!(url, "%{b:02X}").unwrap();
        }
    }
    url
}

pub(crate) fn open_attachment(cx: &mut Cx, path: &std::path::Path) {
    if !may_open_attachment(path) {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        open_with_system(cx, &attachment_url(path));
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(target) = path.to_str() { open_with_system(cx, target); }
}

/// Show a folder in the system's file browser.
pub(crate) fn open_folder(cx: &mut Cx, dir: &Path) {
    #[cfg(target_os = "macos")]
    {
        open_with_system(cx, &attachment_url(dir));
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(target) = dir.to_str() {
        open_with_system(cx, target);
    }
}

/// A worker restart that waits for the previous worker to release the cache.
struct Restart {
    /// Delete the cache before starting, so the source is imported again.
    wipe: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Screen {
    /// Gmail mode before the saved account has been looked up.
    #[default]
    Loading,
    SignIn,
    Mailbox,
}

enum AuthEvent {
    /// The page to sign in at: shown in the sign-in sheet, or by `link` in a browser.
    Url { link: String, authorize: String, launched: Arc<AtomicBool> },
    Done(Result<SavedAccount, String>),
}

/// A sign-in under way on its own thread.
struct AuthJob {
    cancel: CancelToken,
    events: Receiver<AuthEvent>,
    url: Option<String>,
    /// The one-use local link that opens the page in a browser, and whether it has been fetched.
    handoff: Option<(String, Arc<AtomicBool>)>,
    launching: Option<(Instant, Arc<AtomicBool>)>,
}

impl Drop for AuthJob {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

const SESSION_EXPIRED: &str = "Gmail session expired — Sign in again";

/// What the last sign-in came to: shown until dismissed or the next sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum AuthNotice {
    /// Fades after `SIGNED_IN_SHOWN`.
    Success(String),
    Error(String),
}

const SIGNED_IN_SHOWN: Duration = Duration::from_secs(6);

/// What a finished sign-in says, by the account list it changed.
fn signed_in_notice(before: &AccountsConfig, account: &SavedAccount) -> String {
    let via = transport_label(account.transport);
    match before.accounts.iter().find(|saved| saved.email.eq_ignore_ascii_case(&account.email)) {
        Some(saved) if saved.transport != account.transport => format!("{} now connects via {via}", account.email),
        Some(_) => format!("Re-authorized {} ({via})", account.email),
        None => format!("Signed in as {} ({via})", account.email),
    }
}

/// The sidebar key of the drafts kept on this computer.
pub const LOCAL_DRAFTS_KEY: &str = "__local_drafts__";
const LOCAL_DRAFTS_TITLE: &str = "Drafts (Local)";
const NEVER_SYNCED: &str = "Never synced to Gmail";

/// What the right-hand column shows. Mail has one window: reading and
/// writing take turns in this column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RhsMode {
    #[default]
    Empty,
    Reader,
    Writer {
        draft_id: String,
    },
    /// A PDF attachment, read in the reader's place.
    InlinePdfViewer,
}

/// What the centre column shows: the message list, or the spreadsheet of an
/// AI virtual mailbox in its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CenterMode {
    #[default]
    MessageList,
    VirtualSheet,
}

/// `MpSheets` keeps its desktop chrome down to 700 by 420; below that it
/// turns to its phone layout. A spreadsheet that would get less is put away
/// while the email, the PDF or the rules take its place.
const SHEET_MIN_W: f64 = 700.0;
const SHEET_MIN_H: f64 = 424.0;
/// The email or PDF beside a spreadsheet: as wide as the window allows, within these.
const INSPECTOR_W: (f64, f64) = (360.0, 440.0);
/// The heights the layout counts with: the toolbar with its rule, the
/// banner, a notice in it, and the skip rules drawer.
const BANNER_H: f64 = 93.0;
const NOTICE_H: f64 = 32.0;
const DRAWER_H: f64 = 210.0;
/// What the toolbar keeps right of a spreadsheet's title: Refresh and Tips.
const HEADER_TAIL: f64 = 112.0;
/// The window's size before its first frame says otherwise.
const START_WINDOW: (f64, f64) = (1360.0, 860.0);

/// How the parts beside the sidebar share the window, see `layout_columns`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Frame {
    sheet_mode: bool,
    /// The virtual mailbox's column (banner, rules, spreadsheet) shows.
    sheet_column: bool,
    /// The spreadsheet itself shows; the rules drawer may have its place.
    grid: bool,
    /// The right-hand column's width; 0 when it is put away.
    reader: f64,
    /// The virtual mailbox's column has a width of its own: the right-hand
    /// column shows beside it and takes the rest.
    sheet_fixed: bool,
    /// The rules drawer: closed, at its own height, or in the spreadsheet's place.
    drawer: Option<bool>,
    card: (f64, f64),
}

/// A recipient field of the writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AcField {
    To,
    Cc,
}

impl AcField {
    fn input(self) -> &'static [LiveId] {
        match self {
            AcField::To => ids!(compose_to),
            AcField::Cc => ids!(compose_cc),
        }
    }
    fn popup(self) -> &'static [LiveId] {
        match self {
            AcField::To => ids!(ac_popup_to),
            AcField::Cc => ids!(ac_popup_cc),
        }
    }
    /// The field's suggestion rows, from the top.
    fn rows(self) -> [&'static [LiveId]; 8] {
        match self {
            AcField::To => [
                ids!(ac_popup_to.ac0),
                ids!(ac_popup_to.ac1),
                ids!(ac_popup_to.ac2),
                ids!(ac_popup_to.ac3),
                ids!(ac_popup_to.ac4),
                ids!(ac_popup_to.ac5),
                ids!(ac_popup_to.ac6),
                ids!(ac_popup_to.ac7),
            ],
            AcField::Cc => [
                ids!(ac_popup_cc.ac0),
                ids!(ac_popup_cc.ac1),
                ids!(ac_popup_cc.ac2),
                ids!(ac_popup_cc.ac3),
                ids!(ac_popup_cc.ac4),
                ids!(ac_popup_cc.ac5),
                ids!(ac_popup_cc.ac6),
                ids!(ac_popup_cc.ac7),
            ],
        }
    }
}

/// The suggestions under the recipient field being typed in.
#[derive(Default)]
struct Autocomplete {
    /// The recipient field that has the keyboard.
    target: Option<AcField>,
    matches: Vec<ContactSuggestion>,
    index: usize,
}

/// The draft on its way out, with its recipients as they were sent.
struct Sending {
    draft_id: String,
    to: String,
    cc: String,
}

/// Addresses waiting to be counted into the contact index.
enum ContactWork {
    Batch(Vec<ContactObservation>),
    /// The account's sent mail was read to its end.
    SeedDone(usize),
}
const SIGNING_IN_IN_SHEET: &str = "Waiting for you to finish signing in with Google in the sign-in window…";
const WAITING_FOR_BROWSER: &str = "Waiting for you to finish signing in in your browser…";

/// What the mailbox view asks the window around it to do.
#[derive(Clone, Debug, Default)]
pub enum MailboxViewAction {
    #[default]
    None,
    /// Show the Bookkeeping & VAT window for the open mailbox.
    OpenBookkeeping(BookkeepingContext),
    /// Reconnect an already open workbook after changing mail transports.
    MailboxReopened(BookkeepingContext),
    /// The account is being signed out: whoever reads its mail lets go of
    /// it now, before its caches and attachments are deleted.
    SigningOut,
}

#[derive(Script, ScriptHook, Widget)]
pub struct MailboxView {
    #[deref]
    view: View,
    #[live]
    reading_sans: TextStyle,
    #[rust]
    caption: WidgetRef,
    #[rust]
    caption_title: String,
    #[rust]
    caption_counts: String,
    #[rust]
    sidebar_closed: bool,
    #[rust]
    unread_filter: bool,
    #[rust]
    syncing: bool,
    #[rust]
    settings_open: bool,
    #[rust]
    preferences: MailPreferences,
    #[rust]
    accounts: AccountsConfig,
    #[rust]
    switching: Option<SwitchAccount>,
    #[rust]
    disconnecting: Option<SavedAccount>,
    #[rust]
    inbox_demo: Option<PathBuf>,
    #[rust]
    preference_write: Option<TaskHandle<Result<(), String>>>,
    #[rust]
    preference_dirty: bool,
    /// Gmail mode's stores and servers. `None` in Apple Mail mode.
    #[rust]
    gmail: Option<Arc<GmailEnv>>,
    /// Why Gmail mode could not be set up on this system.
    #[rust]
    gmail_unavailable: Option<String>,
    /// Apple Mail mode: the folder to read and its cache.
    #[rust]
    apple: Option<LocalConfig>,
    #[rust]
    screen: Screen,
    #[rust]
    account: Option<SavedAccount>,
    #[rust]
    prefill: Prefill,
    /// The lookup of the saved account, running on the pool.
    #[rust]
    opening: Option<TaskHandle<Startup>>,
    #[rust]
    auth: Option<AuthJob>,
    #[rust]
    auth_notice: Option<(AuthNotice, Instant)>,
    /// Sign-out asked for: `None` inside while the worker lets go of the
    /// cache, then the task that revokes and deletes.
    #[rust]
    signing_out: Option<Option<TaskHandle<Result<bool, String>>>>,
    #[rust]
    transport: Transport,
    /// The scanner of the account that is signing out, told to end; the
    /// sign-out's thread takes it and waits for its end.
    #[rust]
    leaving_scanner: Option<AiScanWorker>,
    #[rust]
    needs_reauth: bool,
    #[rust]
    older_available: bool,
    #[rust]
    loading_older: Option<CancelToken>,
    /// What the right-hand column shows.
    #[rust]
    rhs: RhsMode,
    /// The account's drafts and contacts. Its database stays on this thread.
    #[rust]
    local: Option<LocalComposeStore>,
    /// Reads whom the account has sent mail to, once.
    #[rust]
    seeder: Option<SentContactSeeder>,
    #[rust]
    contact_work: VecDeque<ContactWork>,
    /// When the next slice of `contact_work` may be written.
    #[rust]
    contact_at: Option<Instant>,
    /// Every local draft, the last changed first, and which of them the
    /// search box leaves in the list.
    #[rust]
    draft_rows: Vec<LocalDraftSummary>,
    #[rust]
    draft_shown: Vec<usize>,
    /// The draft in the writer.
    #[rust]
    active_draft: Option<LocalDraft>,
    /// It has changes the store has not seen.
    #[rust]
    draft_dirty: bool,
    /// It was made by this visit to the writer and nothing was typed yet.
    #[rust]
    draft_fresh: bool,
    /// When the changes are written: a pause after the last key.
    #[rust]
    autosave_at: Option<Instant>,
    #[rust]
    sending: Option<Sending>,
    #[rust]
    checking_sent: Option<(String, String, TaskHandle<Result<Option<String>, String>>)>,
    #[rust]
    retry_submission: Option<(String, String)>,
    /// Freeze the exact submitted text until its disposition is known.
    #[rust]
    delivery_locked: bool,
    /// Discard was pressed once on a draft with text in it.
    #[rust]
    discard_armed: bool,
    #[rust]
    ac: Autocomplete,
    /// The field to give the keyboard once it has been drawn.
    #[rust]
    pending_focus: Option<&'static [LiveId]>,
    /// The writing assistant, started with its first request.
    #[rust]
    ai: Option<Box<dyn ComposeAiBackend>>,
    #[rust]
    ai_run: Option<ComposeAiRun>,
    #[rust]
    ai_open: bool,
    #[rust]
    ai_undo: Option<UndoSnapshot>,
    /// The text the reader shows for the selected message, for quoting.
    #[rust]
    shown_body: Option<(u64, Arc<String>)>,
    #[rust]
    shown_rich: Option<Arc<RichBody>>,
    #[rust]
    worker: Option<MailWorker>,
    /// Finished flag of the last retired worker; a restart waits on it.
    #[rust]
    retired: Option<Arc<AtomicBool>>,
    /// A restart waiting for the retired worker to release the cache.
    #[rust]
    restart: Option<Restart>,
    #[rust]
    pending: VecDeque<Request>,
    #[rust]
    page: Arc<SearchPage>,
    #[rust]
    selected: Option<u64>,
    #[rust]
    query: String,
    #[rust]
    generation: u64,
    #[rust]
    timer: Timer,
    #[rust]
    status: String,
    #[rust]
    started: bool,
    #[rust]
    reset_list: bool,
    #[rust]
    folder_rows: Vec<FolderItem>,
    #[rust]
    mailbox_catalog: Arc<Vec<MailboxSummary>>,
    #[rust]
    collapsed: BTreeSet<String>,
    #[rust]
    filter: String,
    #[rust]
    filter_title: String,
    #[rust]
    selected_folder: String,
    #[rust]
    selected_message: Option<Arc<MessageSummary>>,
    #[rust]
    help_open: bool,
    /// What the list shows for All Mail (no mailbox, no query), once a
    /// search has said so: the sidebar's All Mail count uses the same
    /// figure, not the raw number of indexed records.
    #[rust]
    all_mail_total: Option<usize>,
    /// The (sidebar, list) widths and the narrow-reader choice last
    /// applied, see `layout_columns`.
    #[rust]
    columns: (f64, f64, bool),
    /// What the centre column shows.
    #[rust]
    center: CenterMode,
    /// The account's AI virtual mailboxes and their scanner.
    #[rust]
    smart: SmartUi,
    /// The PDF the right-hand column shows.
    #[rust]
    pdf: PdfPreview,
    /// The first page the PDF pane showed when its label was last written.
    #[rust]
    pdf_first: usize,
    /// The reader's attachment (message, index) to show inline once the worker has saved it.
    #[rust]
    pdf_wanted: Option<(u64, usize)>,
    /// The window's size at its last frame.
    #[rust]
    window: (f64, f64),
    #[rust]
    frame: Option<Frame>,
    /// A sample virtual mailbox is shown offline, from this scratch folder.
    #[rust]
    ai_demo: Option<PathBuf>,
    /// The signed-in account's Gmail client, for the bookkeeping window.
    #[rust]
    gmail_client: Option<Arc<GmailClient>>,
    /// The app has a Bookkeeping & VAT window: the sidebar offers it.
    #[rust]
    bookkeeping: bool,
}

impl MailboxView {
    /// Gmail, with the person's own account list and credential store.
    pub fn configure_gmail(&mut self) {
        match GmailEnv::system() {
            Ok(env) => self.configure_gmail_with(env),
            Err(error) => self.gmail_unavailable = Some(error),
        }
    }
    pub fn configure_gmail_with(&mut self, env: GmailEnv) {
        self.gmail = Some(Arc::new(env));
        self.apple = None;
    }
    /// A folder of Apple Mail, read-only.
    pub fn configure_apple_mail(&mut self, config: LocalConfig) {
        self.apple = Some(config);
        self.gmail = None;
    }
    /// The AI virtual mailboxes with a sample one, offline: no account and
    /// no Google. `dir` is a scratch folder of this run; it holds an empty
    /// mail folder and the sample's files, and goes when the view shuts down.
    pub fn configure_ai_demo(&mut self, dir: PathBuf) {
        let root = dir.join("mail");
        if let Err(error) = std::fs::create_dir_all(&root) {
            log!("mail: the sample folder could not be made ({error})");
        }
        self.configure_apple_mail(LocalConfig::for_mail_root(root, Some(dir.join("search.sqlite3"))));
        self.ai_demo = Some(dir);
    }
    /// The app has a Bookkeeping & VAT window: offer it in the sidebar and
    /// send it [`MailboxViewAction::OpenBookkeeping`] when it is asked for.
    pub fn enable_bookkeeping(&mut self, cx: &mut Cx) {
        self.bookkeeping = true;
        self.rebuild_folders();
        self.view.redraw(cx);
    }
    /// Where the open mailbox keeps what the books read: its mail on this
    /// computer, its attachments and the spreadsheets of its AI mailboxes.
    fn bookkeeping_context(&self) -> Option<BookkeepingContext> {
        if !self.bookkeeping || self.screen != Screen::Mailbox || self.signing_out.is_some() {
            return None;
        }
        // The sample run keeps everything in its scratch folder.
        if let Some(dir) = &self.ai_demo {
            return Some(BookkeepingContext {
                transport: Transport::GmailRest,
                account_email: String::new(),
                gmail_client: None,
                mailboxes_dir: self.smart.mailboxes_dir.clone(),
                bookkeeping_dir: dir.join("bookkeeping"),
                attachment_cache: self.smart.cache_dir.clone(),
                scan_db: dir.join("ai-scan.sqlite3"),
                mail_db: dir.join("search.sqlite3"),
            });
        }
        let (system, email);
        let accounts = match (&self.gmail, &self.account) {
            (Some(env), Some(account)) => {
                email = account.email.clone();
                &env.accounts
            }
            // A folder of Apple Mail has no account: the books open without mail.
            _ => {
                email = String::new();
                system = AccountConfigStore::new(AccountConfigStore::default_path().ok()?);
                &system
            }
        };
        Some(BookkeepingContext {
            transport: self.account.as_ref().map_or(Transport::GmailRest, |a| a.transport),
            gmail_client: self.gmail_client.clone(),
            mailboxes_dir: accounts.mailboxes_dir(),
            bookkeeping_dir: accounts.bookkeeping_dir(),
            attachment_cache: accounts.attachment_cache_dir_for(&email),
            scan_db: accounts.ai_scan_db_path_for(&email),
            mail_db: accounts.cache_path_for(&email),
            account_email: email,
        })
    }
    /// Show the message `msg_key` in the reader, as the row of a
    /// spreadsheet does. False when no mailbox is open to read it from.
    pub fn focus_message_by_key(&mut self, cx: &mut Cx, msg_key: &str) -> bool {
        if msg_key.is_empty() || self.screen != Screen::Mailbox || self.signing_out.is_some() || self.smart.worker.is_none() {
            return false;
        }
        let link = MailRowLink {
            row_1based: 0,
            msg_key: msg_key.to_owned(),
            thread_id: String::new(),
            attachment_id: String::new(),
            attachment_name: String::new(),
            local_pdf_path: String::new(),
            email_subject: String::new(),
            reason: String::new(),
        };
        self.set_settings(cx, false);
        self.inspect_email(cx, &link, None);
        true
    }
    pub fn request_close(&mut self, cx: &mut Cx) -> bool {
        if self.sending.is_some() {
            self.status = "Waiting for Gmail to confirm the send. Try closing again when it finishes.".into();
            self.show_status(cx);
            return false;
        }
        self.sync_form(cx);
        self.flush_draft(cx)
    }

    /// Stop everything this view started: a sign-in waiting for its
    /// browser, the assistant, the sent-mail reader, the PDF being read, the
    /// AI scanner, and the worker with its requests in flight. What was
    /// typed, in a draft or in a spreadsheet, is on disk before this returns.
    pub fn shutdown(&mut self, cx: &mut Cx) {
        self.set_older(cx, false);
        // The scanner owns the last save: it writes the spreadsheet and the
        // rows of its store together. Edits it could not be sent are kept
        // aside, and written here once it has ended.
        let owed = self.smart.save_at.is_some().then(|| self.sheet_book(cx)).flatten();
        self.flush_sheet_edits(cx);
        let owed = owed.filter(|_| self.smart.worker.is_none() || self.smart.waiting() > 0);
        // The app is going, and this is the one place the view waits for
        // the scanner: for the last spreadsheet it writes and for the scan
        // it records as paused. Its mail request in flight is cancelled, so
        // the wait is what it still has queued plus one step of a scan.
        for scanner in [self.detach_smart(cx), self.leaving_scanner.take()].into_iter().flatten() {
            scanner.shutdown_and_join();
        }
        if let Some((path, mut book)) = owed {
            if let Err(error) = book.save(&path) {
                log!("mail: the last edits of a spreadsheet could not be saved ({error})");
            }
        }
        self.pdf.close();
        self.finish_preferences();
        self.gmail_client = None;
        if let Some(dir) = self.ai_demo.take() {
            // This run's own scratch folder, by the name `main` gave it.
            if dir.file_name().is_some_and(|name| name.to_string_lossy().starts_with("makepad-mail-ai-demo-")) {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
        self.auth = None;
        self.view.text_input(cx, ids!(oauth_client_secret)).set_text(cx, "");
        self.sync_form(cx);
        self.close_writer(cx, false);
        self.ai = None;
        self.seeder = None;
        self.contact_work.clear();
        self.local = None;
        self.worker = None;
        if let Some(dir) = self.inbox_demo.take() {
            if dir.file_name().is_some_and(|name| name.to_string_lossy().starts_with("makepad-mail-inbox-demo-")) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
    fn is_gmail(&self) -> bool {
        self.apple.is_none()
    }
    fn retire_worker(&mut self, cx: &mut Cx) {
        self.set_older(cx, false);
        if let Some(worker) = self.worker.take() {
            self.retired = Some(worker.retire());
        }
    }
    fn worker_gone(&self) -> bool {
        self.retired.as_ref().is_none_or(|finished| finished.load(Ordering::Acquire))
    }
    /// Stop the current worker and start a fresh one once it has let go of
    /// the cache. `wipe` deletes the cache first, so the source is imported
    /// again from scratch.
    fn restart(&mut self, cx: &mut Cx, wipe: bool) {
        if self.restart.is_some() {
            return;
        }
        self.retire_worker(cx);
        self.close_smart(cx);
        self.pending.clear();
        self.drop_send(cx, "The mailbox was reopened while sending.");
        self.restart = Some(Restart { wipe });
        self.status = if wipe { "Removing the search cache…".into() } else { "Opening mail…".into() };
        self.show_status(cx);
        self.poll_restart(cx);
    }
    fn poll_restart(&mut self, cx: &mut Cx) {
        let Some(restart) = &self.restart else { return };
        if !self.worker_gone() || !self.smart.gone() {
            return;
        }
        let wipe = restart.wipe;
        self.restart = None;
        self.retired = None;
        self.smart.retired = None;
        if wipe {
            if let Some(config) = &self.apple {
                if let Err(error) = MailIndex::remove_cache(&config.cache) {
                    self.show_error(cx, &format!("Cannot remove the search cache. {error}"));
                    return;
                }
                log!("mail: search cache removed for reimport");
            }
        }
        self.open_source(cx);
    }
    fn start(&mut self, cx: &mut Cx) {
        self.started = true;
        self.timer = cx.start_interval(0.05);
        let gmail = self.is_gmail();
        if let Some(dir) = self.preference_dir() {
            self.preferences = MailPreferences::load(dir);
        }
        self.apply_typography(cx);
        self.view.widget(cx, ids!(chrome)).set_visible(cx, !gmail);
        self.reset_mailbox(cx);
        self.open_source(cx);
    }
    /// Open what this view shows: the Apple Mail folder, or the saved
    /// Gmail account (looked up on the pool, see `poll_gmail`).
    fn open_source(&mut self, cx: &mut Cx) {
        if let Some(config) = self.apple.clone() {
            self.screen = Screen::Mailbox;
            self.install_worker(cx, |cx| MailWorker::spawn(cx, config));
            if let Some(dir) = self.ai_demo.clone() {
                match ai_mailbox_ui::spawn_demo(&dir, Some(Box::new(SignalToUI::set_ui_signal))) {
                    Ok((worker, cache_dir, mailboxes_dir)) => {
                        self.install_scanner(cx, worker, cache_dir, mailboxes_dir);
                        // The sample is what this run is for: it shows at once.
                        self.smart.select_new = true;
                    }
                    Err(error) => log!("mail: the sample mailbox could not be made ({error})"),
                }
            }
            return;
        }
        let Some(env) = self.gmail.clone() else {
            let error = self.gmail_unavailable.clone();
            self.show_sign_in(cx, error.as_deref());
            return;
        };
        let requested = self.switching.as_ref().map(|switch| OpenAccount {
            email: switch.email.clone(),
            make_primary: matches!(switch.after, AfterSwitch::SetPrimary),
        });
        let demo = self.inbox_demo.is_some();
        match cx.task_pool().submit_named(Class::Interactive, "mail-open-account", move || startup(&env, requested.as_ref(), demo)) {
            Ok(task) => self.opening = Some(task),
            Err(error) => self.show_sign_in(cx, Some(&error.to_string())),
        }
    }
    fn install_worker(&mut self, cx: &mut Cx, spawn: impl FnOnce(&mut Cx) -> Result<MailWorker, String>) {
        // Reading another account keeps the merged list and scroll position.
        self.reset_list = self.switching.is_none();
        self.rebuild_folders();
        match spawn(cx) {
            Ok(worker) => {
                self.worker = Some(worker);
                self.view.widget(cx, ids!(permissions)).set_visible(cx, false);
                self.queue_search();
            }
            Err(error) => self.show_error(cx, &error),
        }
    }
    /// Forget what the last source showed.
    fn reset_mailbox(&mut self, cx: &mut Cx) {
        self.gmail_client = None;
        self.page = Default::default();
        self.pending.clear();
        self.selected = None;
        self.selected_message = None;
        self.query.clear();
        self.mailbox_catalog = Default::default();
        self.all_mail_total = None;
        self.set_older(cx, false);
        self.needs_reauth = false;
        let (key, filter, title) = if self.is_gmail() { ("inbox", "kind:inbox", "Inbox") } else { ("", "", "All Mail") };
        self.selected_folder = key.into();
        self.filter = filter.into();
        self.filter_title = title.into();
        self.rebuild_folders();
        self.unread_filter = false;
        self.caption_title = title.into();
        self.caption_counts.clear();
        self.view.label(cx, ids!(mailbox)).set_text(cx, "");
        self.view.widget(cx, ids!(auth_banner)).set_visible(cx, false);
        // No draft is open and none is listed until an account's store is.
        self.active_draft = None;
        self.draft_dirty = false;
        self.draft_fresh = false;
        self.autosave_at = None;
        self.sending = None;
        self.checking_sent = None;
        self.retry_submission = None;
        self.shown_body = None;
        self.clear_rich_body(cx);
        self.draft_rows.clear();
        self.close_writer(cx, false);
        self.close_smart(cx);
    }
    fn show_sign_in(&mut self, cx: &mut Cx, error: Option<&str>) {
        self.set_settings(cx, false);
        self.screen = Screen::SignIn;
        self.caption.set_visible(cx, false);
        self.account = None;
        self.view.widget(cx, ids!(chrome)).set_visible(cx, false);
        self.view.widget(cx, ids!(sign_in)).set_visible(cx, true);
        self.view.text_input(cx, ids!(oauth_client_id)).set_text(cx, &self.prefill.client_id);
        let secret = self.view.text_input(cx, ids!(oauth_client_secret));
        secret.set_text(cx, "");
        secret.set_empty_text(cx, self.prefill.secret_hint.into());
        self.show_auth_state(cx, error);
        self.view.redraw(cx);
    }
    fn show_mailbox(&mut self, cx: &mut Cx, account: SavedAccount, client: Arc<GmailClient>) {
        let Some(env) = self.gmail.clone() else { return };
        self.screen = Screen::Mailbox;
        self.needs_reauth = false;
        self.view.widget(cx, ids!(sign_in)).set_visible(cx, false);
        // A sign-in started in Settings keeps Settings open over the reopened mailbox.
        self.view.widget(cx, ids!(chrome)).set_visible(cx, !self.settings_open);
        self.view.widget(cx, ids!(auth_banner)).set_visible(cx, false);
        self.account = Some(account.clone());
        let transport = account.transport;
        self.transport = transport;
        self.gmail_client = Some(client.clone());
        self.open_local(cx, &env, &account.email, &client);
        // The account's AI virtual mailboxes. Its scanner sleeps until asked.
        match AiScanWorker::for_gmail(&env.accounts, &account.email, &client, transport, Some(Box::new(SignalToUI::set_ui_signal))) {
            Ok(worker) => self.install_scanner(cx, worker, env.accounts.attachment_cache_dir_for(&account.email), env.accounts.mailboxes_dir()),
            Err(error) => log!("mail: the AI mailboxes could not be opened ({error})"),
        }
        self.include_saved_caches(&env.accounts, &account.email);
        self.install_worker(cx, |cx| MailWorker::spawn_gmail(cx, client, &env.accounts, transport));
        self.finish_switch(cx);
        if let Some(context) = self.bookkeeping_context() {
            cx.widget_action(self.widget_uid(), MailboxViewAction::MailboxReopened(context));
        }
        self.show_auth_notice(cx);
    }
    /// The sign-in controls of every place a sign-in starts from: the
    /// Connect Gmail screen, the reconnect banner and Settings.
    fn show_auth_state(&mut self, cx: &mut Cx, error: Option<&str>) {
        let waiting = self.auth.is_some();
        let link = self.auth.as_ref().is_some_and(|auth| auth.url.is_some());
        self.view.widget(cx, ids!(sign_in_error)).set_visible(cx, error.is_some());
        self.view.label(cx, ids!(sign_in_error)).set_text(cx, error.unwrap_or(""));
        self.view.button(cx, ids!(sign_in_google)).set_enabled(cx, !waiting);
        let choice = self.view.button(cx, ids!(transport_choice));
        choice.set_enabled(cx, !waiting);
        match self.transport {
            Transport::GmailRest => {
                choice.set_text(cx, "Gmail API (REST)");
                self.view.label(cx, ids!(transport_hint)).set_text(cx, "Click to switch to SMTP and IMAP for sending, syncing and scanning.");
            }
            Transport::GmailSmtpImap => {
                choice.set_text(cx, "SMTP and IMAP");
                self.view.label(cx, ids!(transport_hint)).set_text(cx, "Requests full mail access, including permanent deletion. Click to switch to the Gmail API.");
            }
        }
        self.view.widget(cx, ids!(sign_in_cancel)).set_visible(cx, waiting);
        self.view.widget(cx, ids!(sign_in_copy)).set_visible(cx, link);
        self.view.widget(cx, ids!(reconnect)).set_visible(cx, !waiting);
        self.view.widget(cx, ids!(reconnect_cancel)).set_visible(cx, waiting);
        self.view.widget(cx, ids!(reconnect_copy)).set_visible(cx, link);
        let banner = match error {
            Some(error) => error,
            None if waiting => WAITING_FOR_BROWSER,
            None => SESSION_EXPIRED,
        };
        self.view.label(cx, ids!(auth_banner_text)).set_text(cx, banner);
        if self.screen == Screen::Mailbox {
            self.view.widget(cx, ids!(auth_banner)).set_visible(cx, self.needs_reauth || waiting || error.is_some());
        }
        self.show_auth_notice(cx);
    }
    /// A sign-in that ended or could not start, said wherever the person is.
    fn auth_failed(&mut self, cx: &mut Cx, error: &str) {
        self.auth_notice = Some((AuthNotice::Error(error.to_owned()), Instant::now()));
        self.show_auth_state(cx, Some(error));
    }
    /// The person closed the outcome: its error goes from every place too.
    fn dismiss_auth_notice(&mut self, cx: &mut Cx) {
        self.auth_notice = None;
        self.show_auth_state(cx, None);
    }
    /// What Settings says about a sign-in.
    fn auth_feedback(&self) -> AuthFeedback<'_> {
        match (&self.auth, &self.auth_notice) {
            (Some(job), _) => AuthFeedback::Waiting { link: job.url.is_some() },
            (None, Some((AuthNotice::Success(text), _))) => AuthFeedback::Success(text),
            (None, Some((AuthNotice::Error(text), _))) => AuthFeedback::Error(text),
            (None, None) => AuthFeedback::Idle,
        }
    }
    /// The sign-in's progress and outcome in Settings and on the form, and
    /// over the mailbox a success that fades.
    fn show_auth_notice(&mut self, cx: &mut Cx) {
        let (waiting, success) = match self.auth_feedback() {
            AuthFeedback::Waiting { .. } => (true, String::new()),
            AuthFeedback::Success(text) => (false, text.to_owned()),
            AuthFeedback::Idle | AuthFeedback::Error(_) => (false, String::new()),
        };
        if !success.is_empty() {
            self.view.label(cx, ids!(sign_in_status)).set_text(cx, &success);
        }
        self.view.widget(cx, ids!(sign_in_status)).set_visible(cx, waiting || !success.is_empty());
        let shown = !success.is_empty() && self.screen == Screen::Mailbox && !self.settings_open;
        self.view.label(cx, ids!(auth_toast_text)).set_text(cx, &success);
        self.view.widget(cx, ids!(auth_toast)).set_visible(cx, shown);
        self.refresh_settings(cx);
        self.view.redraw(cx);
    }
    /// Start a sign-in: from the form, or (`reconnect`) for the account
    /// whose session expired, with the client it was set up with.
    fn begin_sign_in(&mut self, cx: &mut Cx, reconnect: bool) {
        self.authorize(cx, self.account.clone().filter(|_| reconnect), false);
    }

    fn authorize(&mut self, cx: &mut Cx, saved: Option<SavedAccount>, adding: bool) {
        if self.auth.is_some() {
            return;
        }
        let Some(env) = self.gmail.clone() else {
            let error = self.gmail_unavailable.clone();
            self.show_auth_state(cx, error.as_deref());
            return;
        };
        if self.sending.is_some() || self.signing_out.is_some() {
            return;
        }
        self.sync_form(cx);
        if !self.flush_draft(cx) {
            return;
        }
        let transport = self.transport;
        let (client_id, secret, target) = match saved {
            Some(account) if adding => (account.client_id, None, SignInTarget::Add),
            Some(account) => (account.client_id, None, SignInTarget::Reconnect(account.email)),
            None => {
                // Checked before a socket is bound or a browser opened.
                let client_id = match validate_client_id(&self.view.text_input(cx, ids!(oauth_client_id)).text()) {
                    Ok(client_id) => client_id,
                    Err(message) => {
                        self.show_auth_state(cx, Some(&message));
                        return;
                    }
                };
                let field = self.view.text_input(cx, ids!(oauth_client_secret));
                let secret = SecretString::new(field.text().trim().to_owned());
                (client_id, Some(secret), SignInTarget::Connect)
            }
        };
        let cancel = CancelToken::new();
        let (tx, events) = mpsc::channel();
        let thread_cancel = cancel.clone();
        let spawned = cx.thread_spawner().spawn_worker(
            ThreadOptions { name: Some("mail-sign-in".into()), ..Default::default() },
            move || {
                let url_tx = tx.clone();
                let result = sign_in(&env, &client_id, transport, secret, target, &thread_cancel, &mut |flow| {
                    let event = AuthEvent::Url {
                        link: flow.launch_url.clone(), authorize: flow.authorize_url.clone(), launched: flow.launched.clone(),
                    };
                    if url_tx.send(event).is_ok() {
                        SignalToUI::set_ui_signal();
                    }
                });
                if tx.send(AuthEvent::Done(result)).is_ok() {
                    SignalToUI::set_ui_signal();
                }
            },
        );
        match spawned {
            Ok(thread) => {
                thread.detach();
                self.auth = Some(AuthJob { cancel, events, url: None, handoff: None, launching: None });
                self.auth_notice = None;
                self.view.label(cx, ids!(sign_in_status)).set_text(cx, WAITING_FOR_BROWSER);
                self.show_auth_state(cx, None);
            }
            Err(error) => self.auth_failed(cx, &error.to_string()),
        }
    }
    fn cancel_sign_in(&mut self, cx: &mut Cx) {
        self.auth = None;
        self.auth_notice = None;
        self.view.widget(cx, ids!(oauth_sheet)).as_oauth_sheet().close(cx);
        self.view.text_input(cx, ids!(oauth_client_secret)).set_text(cx, "");
        self.show_auth_state(cx, None);
    }
    /// Hands the sign-in's one-use link to a browser; the status says how that went.
    fn launch_sign_in_browser(&mut self, cx: &mut Cx, link: &str, launched: Arc<AtomicBool>) {
        let result = launch_browser(cx, link);
        if let (Some(auth), Ok(_)) = (&mut self.auth, result) {
            auth.launching = Some((Instant::now(), launched));
        }
        self.show_auth_state(cx, result.err());
        self.view.label(cx, ids!(sign_in_status)).set_text(cx, result.unwrap_or("Waiting for manual sign-in…"));
    }
    fn copy_sign_in_link(&mut self, cx: &mut Cx) {
        if let Some(url) = self.auth.as_ref().and_then(|auth| auth.url.clone()) {
            cx.copy_to_clipboard(&url);
        }
    }
    /// Gmail's background work: the account lookup, a sign-in, a sign-out.
    fn poll_gmail(&mut self, cx: &mut Cx) {
        if let Some(result) = self.opening.as_mut().and_then(|task| task.try_take()) {
            self.opening = None;
            match result {
                Ok(startup) => {
                    self.prefill = startup.prefill;
                    self.accounts = startup.accounts;
                    if self.inbox_demo.is_some() && startup.error.is_none() {
                        self.open_demo(cx);
                    } else if startup.opened.is_none() && self.switching.take().is_some() {
                        self.show_notice(cx, startup.error.as_deref().unwrap_or("Re-authorize this account in Mail Settings."));
                        self.open_source(cx);
                    } else {
                        match startup.opened {
                            Some((account, client)) => {
                                self.show_mailbox(cx, account, client);
                                if let Some(message) = startup.error {
                                    self.show_notice(cx, &message);
                                }
                            }
                            None => self.show_sign_in(cx, startup.error.as_deref()),
                        }
                    }
                }
                Err(_) => self.show_sign_in(cx, Some("The saved account could not be opened.")),
            }
        }
        if let Some(auth) = &mut self.auth {
            if let Some((at, launched)) = &auth.launching {
                let ready = launched.load(Ordering::Acquire);
                if ready || at.elapsed() >= Duration::from_secs(8) {
                    auth.launching = None;
                    self.show_auth_state(cx, (!ready).then_some(
                        "The browser has not opened the link. Copy it on this device or cancel and try again."
                    ));
                    self.view.label(cx, ids!(sign_in_status)).set_text(cx, WAITING_FOR_BROWSER);
                }
            }
        }
        // The sheet lives as long as the sign-in does, however that ends.
        let sheet = self.view.widget(cx, ids!(oauth_sheet)).as_oauth_sheet();
        if self.auth.is_some() {
            sheet.poll(cx);
        } else if sheet.is_open() {
            sheet.close(cx);
        }
        let events: Vec<AuthEvent> =
            self.auth.as_ref().map(|auth| auth.events.try_iter().collect()).unwrap_or_default();
        for event in events {
            match event {
                AuthEvent::Url { link, authorize, launched } => {
                    // The page opens in the sheet, in this process: the full address crosses no
                    // process argument and no window-manager request. The one-use link is kept
                    // for the sheet's "Open in Browser".
                    let shown = self.view.widget(cx, ids!(oauth_sheet)).as_oauth_sheet().open(cx, &authorize);
                    if let Some(auth) = &mut self.auth {
                        auth.url = Some(authorize);
                        auth.handoff = Some((link.clone(), launched.clone()));
                    }
                    match shown {
                        Ok(()) => {
                            self.show_auth_state(cx, None);
                            self.view.label(cx, ids!(sign_in_status)).set_text(cx, SIGNING_IN_IN_SHEET);
                        }
                        Err(error) => {
                            log!("mail: the sign-in sheet could not open: {error}");
                            self.launch_sign_in_browser(cx, &link, launched);
                        }
                    }
                }
                AuthEvent::Done(result) => {
                    self.auth = None;
                    self.view.widget(cx, ids!(oauth_sheet)).as_oauth_sheet().close(cx);
                    self.view.text_input(cx, ids!(oauth_client_secret)).set_text(cx, "");
                    match result {
                        Ok(account) => {
                            log!("mail: Gmail account connected");
                            // Said at once, wherever the person is: Settings lists the
                            // account before the mailbox has reopened.
                            let notice = signed_in_notice(&self.accounts, &account);
                            self.accounts.upsert_active(account.clone());
                            self.auth_notice = Some((AuthNotice::Success(notice), Instant::now()));
                            if self.account.as_ref().is_some_and(|old| old.transport != account.transport || !old.email.eq_ignore_ascii_case(&account.email)) {
                                self.sync_form(cx);
                                if !self.close_writer(cx, false) {
                                    return;
                                }
                                self.local = None;
                                self.seeder = None;
                                self.contact_work.clear();
                                self.reset_mailbox(cx);
                            }
                            self.account = Some(account);
                            self.show_auth_state(cx, None);
                            // The saved account is opened as at start; a
                            // worker of the expired session goes first.
                            self.restart(cx, false);
                        }
                        Err(error) => self.auth_failed(cx, &error),
                    }
                }
            }
        }
        match self.signing_out.take() {
            None => {}
            // The worker still holds the cache, or the scanner its files:
            // look again on the next tick.
            Some(None) if !self.worker_gone() || !self.smart.gone() => self.signing_out = Some(None),
            Some(None) => {
                self.retired = None;
                self.smart.retired = None;
                let (Some(env), Some(account)) = (self.gmail.clone(), self.disconnecting.clone()) else { return };
                // The sign-out's own thread waits for the scanner's end: its store and
                // its attachments are deleted only once it has let go of them.
                let scanner = self.leaving_scanner.take();
                let task = cx.task_pool().submit_named(Class::Interactive, "mail-sign-out", move || {
                    if let Some(scanner) = scanner {
                        scanner.shutdown_and_join();
                    }
                    sign_out(&env, &account, &CancelToken::new())
                });
                match task {
                    Ok(task) => self.signing_out = Some(Some(task)),
                    Err(error) => self.show_sign_in(cx, Some(&error.to_string())),
                }
            }
            Some(Some(mut task)) => match task.try_take() {
                None => self.signing_out = Some(Some(task)),
                Some(result) => {
                    let (id, secret) = env_client_credentials();
                    self.prefill = prefill(id.as_deref(), secret.is_some(), None, false);
                    self.reset_mailbox(cx);
                    let error = match result {
                        Ok(Ok(true)) => None,
                        Ok(Ok(false)) => Some("Disconnected locally. Google did not confirm revocation.".to_string()),
                        Ok(Err(error)) => Some(format!("Sign-out could not complete. {error}")),
                        Err(_) => Some("The sign-out did not finish.".to_owned()),
                    };
                    if let Some(target) = self.disconnecting.take() {
                        self.accounts.remove(&target.email);
                    }
                    if self.accounts.accounts.is_empty() {
                        self.show_sign_in(cx, error.as_deref());
                    } else {
                        self.account = None;
                        if let Some(message) = error { self.show_notice(cx, &message); }
                        self.open_source(cx);
                    }
                }
            },
        }
    }
    fn begin_sign_out(&mut self, cx: &mut Cx, confirmed: bool) {
        if self.signing_out.is_some() || self.account.is_none() {
            return;
        }
        if self.sending.is_some() {
            self.status = "Wait for the current send before signing out.".into();
            self.show_status(cx);
            return;
        }
        self.sync_form(cx);
        if !self.flush_draft(cx) {
            return;
        }
        if self.disconnecting.is_none() {
            self.disconnecting = self.account.clone();
        }
        if !confirmed && (self.disconnecting != self.account || !matches!(self.local.as_mut().map(LocalComposeStore::draft_count), Some(Ok(0)))) {
            if let Some(target) = &self.disconnecting {
                self.view.label(cx, ids!(confirm_account)).set_text(cx, &format!("Sign out of {} and delete its local drafts?", target.email));
            }
            self.view.modal(cx, ids!(sign_out_modal)).open(cx);
            return;
        }
        self.set_settings(cx, false);
        // Said first: the account's caches and attachments are deleted a few
        // ticks from here, once the worker and the scanner have let go.
        self.gmail_client = None;
        cx.widget_action(self.widget_uid(), MailboxViewAction::SigningOut);
        self.auth = None;
        self.view.text_input(cx, ids!(oauth_client_secret)).set_text(cx, "");
        // Destructive cleanup follows the explicit decision above.
        self.active_draft = None;
        self.draft_dirty = false;
        self.draft_fresh = false;
        self.sending = None;
        self.checking_sent = None;
        self.retry_submission = None;
        self.close_writer(cx, false);
        self.ai = None;
        self.seeder = None;
        self.contact_work.clear();
        self.local = None;
        self.draft_rows.clear();
        self.drafts_changed(cx);
        self.retire_worker(cx);
        // The scanner is told to end now: it saves the edits it was sent and
        // drops its mail request. The sign-out's thread waits for its end.
        self.leaving_scanner = self.detach_smart(cx);
        if let Some(scanner) = &mut self.leaving_scanner {
            scanner.wind_down();
        }
        self.rebuild_folders();
        self.pending.clear();
        self.signing_out = Some(None);
        self.status = "Signing out…".into();
        self.show_status(cx);
    }
    fn show_notice(&mut self, cx: &mut Cx, message: &str) {
        self.view.label(cx, ids!(account_notice_text)).set_text(cx, message);
        self.view.widget(cx, ids!(account_notice)).set_visible(cx, true);
    }
    fn show_error(&mut self, cx: &mut Cx, error: &str) {
        log!("mail: displaying source access error");
        self.status = "Mail source unavailable".into();
        let apple = !self.is_gmail();
        self.view.widget(cx, ids!(permissions)).set_visible(cx, true);
        self.view.widget(cx, ids!(settings)).set_visible(cx, apple);
        self.view.widget(cx, ids!(reimport)).set_visible(cx, apple);
        self.view.label(cx, ids!(permission_text)).set_text(cx, error);
        self.show_status(cx);
    }
    fn set_older(&mut self, cx: &mut Cx, available: bool) {
        self.older_available = available;
        if !available {
            if let Some(cancel) = self.loading_older.take() { cancel.cancel(); }
            self.pending.retain(|r| !matches!(r, Request::LoadAllOlder(_) | Request::StopLoadOlder));
        } else if self.loading_older.as_ref().is_some_and(CancelToken::is_cancelled) {
            // A response to an earlier stop must not end a newer load.
            self.loading_older = None;
        }
        self.refresh_settings(cx);
        self.view.redraw(cx);
    }
    fn show_status(&mut self, cx: &mut Cx) {
        let summary = if self.status.is_empty() || self.status.contains(" indexed · ") {
            if self.inbox_demo.is_some() { "Offline sample" }
            else if self.is_gmail() { "Gmail · synced" } else { "Local cache · indexed" }
        } else if self.status.starts_with("Indexing") || self.status.starts_with("Opening search") {
            if self.is_gmail() { "Syncing with Gmail…" } else { "Indexing mail…" }
        } else {
            &self.status
        };
        self.view.label(cx, ids!(sync_summary)).set_text(cx, summary);
        self.view.label(cx, ids!(account_status)).set_text(cx, &self.account_summary());
        if let Some(mut dot) = self.view.view(cx, ids!(connection)).borrow_mut() {
            let color = if self.needs_reauth || self.syncing { [0.98, 0.66, 0.16, 1.0] } else { [0.19, 0.73, 0.46, 1.0] };
            dot.draw_bg.set_dyn_instance(cx, id!(color), &color);
        }
        self.refresh_settings(cx);
        self.update_actions(cx);
    }
    fn queue_search(&mut self) {
        self.generation += 1;
        if let Some(worker) = &self.worker {
            worker.generation.store(self.generation, Ordering::Release);
        }
        self.pending.retain(|r| !matches!(r, Request::Search { .. }));
        self.pending.push_back(Request::Search {
            generation: self.generation,
            text: format!("{} {}{}", self.filter, self.query, if self.unread_filter { " is:unread" } else { "" }).trim().to_owned(),
            // Every match: the list holds the whole result and draws only the
            // rows on screen. The page shares the index's summaries, so this
            // costs a pointer per message, not a copy.
            limit: usize::MAX,
        });
    }
    fn drain(&mut self, cx: &mut Cx) {
        while let Some(request) = self.pending.pop_front() {
            let Some(worker) = &self.worker else {
                self.pending.push_front(request);
                break;
            };
            if let Err(request) = worker.send(request) {
                // The queue is full: this one goes first on the next tick.
                self.pending.push_front(request);
                break;
            }
        }
        let replies: Vec<_> = self.worker.as_ref().map(|w| w.rx.try_iter().collect()).unwrap_or_default();
        for reply in replies {
            self.on_reply(cx, reply);
        }
    }
    /// One answer of the worker.
    fn on_reply(&mut self, cx: &mut Cx, reply: Reply) {
        if matches!(&reply, Reply::Status(_) | Reply::ScanDone(_) | Reply::AuthRequired(_) | Reply::Error(_)) {
            self.syncing = matches!(&reply, Reply::Status(_));
        }
        match reply {
            Reply::Status(status) | Reply::ScanDone(status) if !self.needs_reauth => {
                self.status = status;
                self.show_status(cx);
            }
            Reply::Error(error) => {
                self.retire_worker(cx);
                self.drop_send(cx, "The mailbox stopped while sending.");
                self.show_error(cx, &error);
            }
            Reply::FoundMessage(row) if self.rhs == RhsMode::Empty => self.select(cx, row),
            Reply::QueryError { generation, message } if generation == self.generation => {
                self.caption_counts = message;
                self.update_actions(cx);
            }
            Reply::Results { generation, page } if generation == self.generation => {
                let mut folder_change = !Arc::ptr_eq(&self.mailbox_catalog, &page.mailboxes) || self.page.inbox_unread != page.inbox_unread;
                self.page = page;
                if self.inbox_demo.is_some() && self.selected.is_none() && self.rhs == RhsMode::Empty && self.center == CenterMode::MessageList {
                    if let Some(row) = self.page.hits.first().cloned().filter(|row| self.owns(row)) {
                        self.select(cx, row);
                    }
                }
                if self.filter.is_empty() && self.query.is_empty() && self.all_mail_total != Some(self.page.total) {
                    self.all_mail_total = Some(self.page.total);
                    folder_change = true;
                }
                if folder_change {
                    self.mailbox_catalog = self.page.mailboxes.clone();
                    self.rebuild_folders();
                }
                // The drafts list and a virtual mailbox keep their own header while they show.
                if !self.drafts_selected() && self.center == CenterMode::MessageList {
                    self.show_mail_list(cx);
                }
                self.show_status(cx);
                if self.reset_list && !self.drafts_selected() {
                    if let Some(mut list) = self.view.portal_list(cx, ids!(messages)).borrow_mut() {
                        list.set_first_id_and_scroll(0, 0.0);
                    }
                    self.reset_list = false;
                }
                self.view.redraw(cx);
            }
            Reply::Body { id, text } if self.selected == Some(id) => {
                // By the reader's name: the spreadsheet in this window has a `body` of its own.
                self.view.html(cx, ids!(reader.body)).set_text(cx, &text);
                self.shown_body = Some((id, text));
                self.view.redraw(cx);
            }
            Reply::RichBody { id, rich } if self.selected == Some(id) => self.show_rich_body(cx, rich),
            Reply::Attachment { id, index, path } if self.selected == Some(id) => {
                let saved = format!("Saved as {}", path.display());
                if self.pdf_wanted.take() == Some((id, index)) {
                    // A PDF is read here, in the reader's place.
                    let name = self.selected_message.as_ref().and_then(|message| message.attachments.get(index)).cloned().unwrap_or_default();
                    self.open_pdf(cx, path, &name);
                } else {
                    open_attachment(cx, &path);
                }
                // The system can decline a handoff after our open call returns.
                self.view.widget(cx, ids!(attachment_status)).set_visible(cx, true);
                self.view.label(cx, ids!(attachment_status)).set_text(cx, &saved);
            }
            Reply::AttachmentError { id, message, .. } if self.selected == Some(id) => {
                self.view.widget(cx, ids!(attachment_status)).set_visible(cx, true);
                self.view.label(cx, ids!(attachment_status)).set_text(cx, &message);
            }
            Reply::MessageUpdated(row) => {
                // The list shows the change now; the next results
                // confirm it. The page is this view's own copy.
                let page = Arc::make_mut(&mut self.page);
                if let Some(hit) = page.hits.iter_mut().find(|hit| hit.id == row.id && hit.account == row.account) {
                    *hit = row.clone();
                }
                if self.selected == Some(row.id) {
                    self.selected_message = Some(row.clone());
                    self.show_message(cx, &row);
                }
                self.view.redraw(cx);
            }
            Reply::AuthRequired(_) => {
                self.needs_reauth = true;
                self.set_older(cx, false);
                self.status = "Sign in to resume syncing".into();
                self.show_status(cx);
                self.view.widget(cx, ids!(auth_banner)).set_visible(cx, true);
                self.show_auth_state(cx, None);
            }
            Reply::OlderAvailable(older) => {
                self.set_older(cx, older && !self.needs_reauth);
            }
            Reply::ActionError(error) => {
                self.status = error;
                self.show_status(cx);
            }
            Reply::SendError { draft_id, message } => self.send_failed(cx, draft_id.as_deref(), &message),
            Reply::Delivery { draft_id, outcome } => self.delivered(cx, draft_id.as_deref(), outcome),
            Reply::ContactsObserved(batch) => {
                if self.local.is_some() {
                    self.contact_work.push_back(ContactWork::Batch(batch));
                }
            }
            _ => {}
        }
    }
    /// The list's header and empty state for the mail the page holds.
    fn show_mail_list(&mut self, cx: &mut Cx) {
        let counts = format!(
            "{} {}{}",
            grouped(self.page.total),
            if self.page.total == 1 { "message" } else { "messages" },
            if self.query.is_empty() { "" } else { " found" }
        );
        self.caption_counts = format!("{counts} · {} unread", grouped(self.page.unread));
        self.caption_title = if !self.query.is_empty() { "Search Results".into() }
            else if self.selected_folder == "inbox" && self.accounts.accounts.len() > 1 { "All Inboxes".into() }
            else { self.filter_title.clone() };
        self.update_actions(cx);
        self.view.label(cx, ids!(list_empty_title)).set_text(cx, "No messages found");
        self.view.label(cx, ids!(list_empty_hint)).set_text(cx, "Try a different search or choose another mailbox.");
        self.view.widget(cx, ids!(list_empty)).set_visible(cx, self.page.hits.is_empty());
        self.view.widget(cx, ids!(messages)).set_visible(cx, !self.page.hits.is_empty());
    }
    /// The reader's header, attachments and actions for `message`. The
    /// body is left alone: `select` asks for it.
    fn show_message(&mut self, cx: &mut Cx, message: &MessageSummary) {
        self.view.label(cx, ids!(initials)).set_text(cx, &initials(&display_sender(&message.from)));
        self.view.html(cx, ids!(subject)).set_text(cx, &format!("<b>{}</b>", crate::presentation::plain(&message.subject)));
        self.view.html(cx, ids!(from)).set_text(cx, &format!("<b>{}</b>", crate::presentation::plain(&message.from)));
        self.view.html(cx, ids!(to)).set_text(cx, &crate::presentation::plain(&format!("To: {}", message.to)));
        let date = reader_date(message.date);
        self.view.label(cx, ids!(reader_date)).set_text(cx, &date);
        self.view.label(cx, ids!(reader_date_below)).set_text(cx, &date);
        let mut place = message.mailboxes.join(" / ");
        for label in &message.labels {
            place.push_str(" · ");
            place.push_str(label);
        }
        self.view.label(cx, ids!(mailbox)).set_text(cx, &place);
        self.view.widget(cx, ids!(attachments)).set_visible(cx, !message.attachments.is_empty());
        let rows = attachment_rows();
        for (i, row) in rows.iter().enumerate() {
            match message.attachments.get(i) {
                Some(name) => {
                    self.view.button(cx, row).set_text(cx, name);
                    self.view.widget(cx, row).set_visible(cx, true);
                }
                None => self.view.widget(cx, row).set_visible(cx, false),
            }
        }
        let extra = message.attachments.len().saturating_sub(rows.len());
        self.view.widget(cx, ids!(attachment_more)).set_visible(cx, extra > 0);
        let more = if self.is_gmail() {
            format!("{extra} more attachments are not listed here.")
        } else {
            format!("{extra} more. Open this message in Mail to see them all.")
        };
        self.view.label(cx, ids!(attachment_more)).set_text(cx, &more);
        self.view.widget(cx, ids!(coverage)).set_visible(cx, message.incomplete);
        let coverage = if self.is_gmail() {
            "Gmail's copy of this message could not be read in full."
        } else {
            "Some content hasn’t been downloaded. Open this message in Mail to download it."
        };
        self.view.label(cx, ids!(coverage)).set_text(cx, coverage);
        self.update_actions(cx);
    }
    /// The text view keeps the sanitized text for quoting. Only the HTML is drawn.
    fn show_rich_body(&mut self, cx: &mut Cx, rich: Arc<RichBody>) {
        let mut inline = InlineResources::new();
        for part in &rich.inline_parts {
            inline.insert_cid(&part.content_id, part.bytes.as_slice());
        }
        let color_scheme = self.paper_scheme();
        let policy = StaticHtmlPolicy { color_scheme, ..StaticHtmlPolicy::strict() };
        self.view.widget(cx, ids!(rich_body)).as_static_html_view().set_document(cx, &rich.html, &self.preferences.base_css(), &inline, &policy);
        self.shown_rich = Some(rich);
        self.view.widget(cx, ids!(plain_body)).set_visible(cx, false);
        self.view.widget(cx, ids!(html_paper)).set_visible(cx, true);
        self.update_paper(cx);
    }
    /// The theme's text view again: no paper, no link bar, no notice of blocked content.
    fn clear_rich_body(&mut self, cx: &mut Cx) {
        if self.shown_rich.take().is_some() {
            self.view.widget(cx, ids!(rich_body)).as_static_html_view().clear(cx);
            self.update_paper(cx);
        }
        self.view.widget(cx, ids!(plain_body)).set_visible(cx, true);
        self.view.widget(cx, ids!(html_paper)).set_visible(cx, false);
        self.show_link_bar(cx, None);
    }
    /// The link bar with the whole address under the pointer, or none.
    fn show_link_bar(&mut self, cx: &mut Cx, url: Option<&str>) {
        if let Some(url) = url {
            self.view.label(cx, ids!(link_bar_text)).set_text(cx, url);
        }
        self.view.widget(cx, ids!(link_bar)).set_visible(cx, url.is_some());
        self.view.redraw(cx);
    }
    /// The surround and controls follow the installed display list. Before its first
    /// layout only the reader backdrop shows, and a toggle keeps the old frame intact.
    fn update_paper(&mut self, cx: &mut Cx) {
        let rich = self.view.widget(cx, ids!(rich_body)).as_static_html_view();
        let mode = rich.color_scheme();
        let blocked = rich.blocked_remote_resources();
        self.view.widget(cx, ids!(rich_tools)).set_visible(cx, mode.is_some());
        self.view.widget(cx, ids!(blocked_pill)).set_visible(cx, blocked > 0);
        if blocked > 0 {
            let text = match blocked {
                1 => "1 external resource blocked".to_owned(),
                n => format!("{n} external resources blocked"),
            };
            self.view.label(cx, ids!(blocked_text)).set_text(cx, &text);
        }
        let original = matches!(mode, Some(ColorSchemeMode::Original));
        self.view.widget(cx, ids!(dark_active)).set_visible(cx, !original);
        self.view.widget(cx, ids!(original_active)).set_visible(cx, original);
        let toggle = self.view.button(cx, ids!(paper_toggle));
        if let Some(mut paper) = self.view.view(cx, ids!(html_paper)).borrow_mut() {
            paper.show_bg = mode.is_some();
            if let Some(mode) = mode {
                let (surface, border, action) = match mode {
                    ColorSchemeMode::AutoDark { surface: [r, g, b], .. } => ([r, g, b, 255], [255, 255, 255, 0x18], "Original"),
                    ColorSchemeMode::Original => ([255; 4], [0, 0, 0, 0x24], "Auto Dark"),
                };
                let channel = |v: u8| f32::from(v) / 255.0;
                paper.draw_bg.set_dyn_instance(cx, id!(color), &surface.map(channel));
                paper.draw_bg.set_dyn_instance(cx, id!(border_color), &border.map(channel));
                toggle.set_text(cx, action);
            }
        }
        self.view.redraw(cx);
    }
    /// A link clicked in a message: a web address goes to a browser, a `mailto:` to a new
    /// message (to the system's mail application in a mailbox that cannot send).
    fn follow_link(&mut self, cx: &mut Cx, url: &str) {
        match link_target(url) {
            Some(LinkTarget::Web(url)) => {
                if cfg!(test) {
                    return;
                }
                if !open_in_browser(cx, &url).1 {
                    self.status = "The link could not be opened in a browser.".into();
                    self.show_status(cx);
                }
            }
            Some(LinkTarget::Mail { to, cc, subject, body }) => {
                if !self.is_gmail() {
                    if !cfg!(test) {
                        open_with_system(cx, url);
                    }
                    return;
                }
                if !self.can_write() {
                    self.status = "Drafts cannot be kept on this computer, so nothing can be written here.".into();
                    self.show_status(cx);
                    return;
                }
                match LocalDraft::new_blank(now_secs()) {
                    Ok(draft) => self.open_draft(cx, LocalDraft { to, cc, subject, body_plain: body, ..draft }, true),
                    Err(error) => {
                        self.status = error;
                        self.show_status(cx);
                    }
                }
            }
            None => {}
        }
    }
    fn select(&mut self, cx: &mut Cx, message: Arc<MessageSummary>) {
        if !self.owns(&message) {
            if let Some(email) = message.account.as_deref() {
                self.switch_account(cx, SwitchAccount { email: email.into(), after: AfterSwitch::Read(message) });
            }
            return;
        }
        self.selected = Some(message.id);
        let parts: [&[LiveId]; 4] = [ids!(subject), ids!(from), ids!(to), ids!(reader.body)];
        for path in parts {
            if let Some(mut html) = self.view.html(cx, path).borrow_mut() {
                html.text_flow.clear_selection();
            }
        }
        self.selected_message = Some(message.clone());
        self.shown_body = None;
        self.clear_rich_body(cx);
        self.smart.inspected = None;
        self.pdf_wanted = None;
        self.rhs = RhsMode::Reader;
        self.show_rhs(cx);
        self.view.view(cx, ids!(reader)).set_scroll_pos(cx, dvec2(0.0, 0.0));
        self.show_message(cx, &message);
        self.view.widget(cx, ids!(attachment_status)).set_visible(cx, false);
        self.view.html(cx, ids!(reader.body)).set_text(cx, "Loading message…");
        self.pending.retain(|r| !matches!(r, Request::Read(_)));
        self.pending.push_back(Request::Read(message.id));
        // Opening a message reads it, here and at Gmail.
        if self.is_gmail() && message.unread && !self.needs_reauth && self.inbox_demo.is_none() {
            self.pending.push_back(Request::Modify { id: message.id, op: MailMutation::SetUnread(false) });
        }
        self.view.redraw(cx);
    }
    fn modify_selected(&mut self, op: MailMutation) {
        if let Some(id) = self.selected {
            self.pending.push_back(Request::Modify { id, op });
        }
    }
    fn drafts_selected(&self) -> bool {
        self.selected_folder == LOCAL_DRAFTS_KEY
    }
    fn account_email(&self) -> String {
        self.account.as_ref().map(|account| account.email.clone()).unwrap_or_default()
    }
    /// A draft can be written: a Gmail account is open and so is its store.
    fn can_write(&self) -> bool {
        self.is_gmail() && self.screen == Screen::Mailbox && self.local.is_some() && self.signing_out.is_none()
    }
    /// The open draft is the one on its way out.
    fn sending_active(&self) -> bool {
        self.sending.as_ref().zip(self.active_draft.as_ref()).is_some_and(|(sending, draft)| sending.draft_id == draft.id)
    }
    /// Open the account's drafts and contacts, and read whom it has sent
    /// mail to when that was never done.
    fn open_local(&mut self, cx: &mut Cx, env: &GmailEnv, email: &str, client: &Arc<GmailClient>) {
        self.sync_form(cx);
        if !self.flush_draft(cx) {
            return;
        }
        self.seeder = None;
        self.contact_work.clear();
        // The file has one owner: the old store closes before the new opens.
        self.local = None;
        match LocalComposeStore::open(&env.accounts.local_db_path_for(email)) {
            Ok(store) => {
                // IMAP inventories all Sent labels (or the Sent folder)
                // through the worker's regular ContactsObserved batches.
                if self.transport == Transport::GmailRest && !store.sent_seed_done() {
                    self.seeder = Some(SentContactSeeder::spawn(client.clone(), store.seen_message_keys_snapshot()));
                }
                self.local = Some(store);
            }
            Err(error) => {
                log!("mail: the local drafts could not be opened ({error})");
                self.status = format!("Drafts cannot be kept on this computer. {error}");
            }
        }
        self.update_actions(cx);
        self.reload_drafts(cx);
    }
    /// Read the list of drafts from the store.
    fn reload_drafts(&mut self, cx: &mut Cx) {
        self.draft_rows = match self.local.as_mut().map(|store| store.list_drafts()) {
            Some(Ok(rows)) => rows,
            Some(Err(error)) => {
                log!("mail: the drafts could not be listed ({error})");
                Vec::new()
            }
            None => Vec::new(),
        };
        self.drafts_changed(cx);
    }
    /// The drafts in memory changed: the sidebar's count, the rows the
    /// search box leaves, and the list's header follow.
    fn drafts_changed(&mut self, cx: &mut Cx) {
        let query = makepad_search::fold(self.query.trim());
        self.draft_shown = (0..self.draft_rows.len()).filter(|i| draft_matches(&self.draft_rows[*i], &query)).collect();
        self.rebuild_folders();
        if self.drafts_selected() {
            let (shown, all) = (self.draft_shown.len(), self.draft_rows.len());
            let noun = if all == 1 { "draft" } else { "drafts" };
            let counts = if query.is_empty() { format!("{} {noun}", grouped(all)) } else { format!("{} of {} {noun}", grouped(shown), grouped(all)) };
            self.caption_title = LOCAL_DRAFTS_TITLE.into();
            self.caption_counts = counts;
            self.update_actions(cx);
            let (title, hint) = if all == 0 {
                ("No drafts", "Messages you write are kept here, on this computer only.")
            } else {
                ("No drafts found", "Try a different search.")
            };
            self.view.label(cx, ids!(list_empty_title)).set_text(cx, title);
            self.view.label(cx, ids!(list_empty_hint)).set_text(cx, hint);
            self.view.widget(cx, ids!(list_empty)).set_visible(cx, shown == 0);
            self.view.widget(cx, ids!(messages)).set_visible(cx, shown > 0);
        }
        self.view.redraw(cx);
    }
    /// Show the mailbox or the drafts a sidebar row stands for.
    fn select_folder(&mut self, cx: &mut Cx, row: FolderItem) {
        let left_drafts = self.drafts_selected();
        self.selected_folder = row.key;
        self.filter_title = row.name;
        self.reset_list = true;
        if self.drafts_selected() {
            if let Some(mut list) = self.view.portal_list(cx, ids!(messages)).borrow_mut() {
                list.set_first_id_and_scroll(0, 0.0);
            }
            self.drafts_changed(cx);
        } else {
            self.filter = row.filter;
            if left_drafts {
                self.show_mail_list(cx);
            }
            self.queue_search();
        }
        self.view.redraw(cx);
    }
    /// Show what `self.rhs` says: the placeholder, the reader, the writer
    /// or a PDF, with the toolbar's actions for it.
    fn show_rhs(&mut self, cx: &mut Cx) {
        let writer = matches!(self.rhs, RhsMode::Writer { .. });
        let pdf = self.rhs == RhsMode::InlinePdfViewer;
        if !pdf && self.pdf.path.is_some() {
            // The PDF made way: its pages and the load of them go.
            self.pdf.close();
            self.view.widget(cx, ids!(pdf_viewer)).as_pdf_view().begin_load(cx, 0);
        }
        self.view.widget(cx, ids!(pdf_pane)).set_visible(cx, pdf);
        let sheet = self.center == CenterMode::VirtualSheet;
        self.view.widget(cx, ids!(reader_placeholder)).set_visible(cx, self.rhs == RhsMode::Empty);
        self.view.widget(cx, ids!(reader)).set_visible(cx, self.rhs == RhsMode::Reader);
        if self.rhs != RhsMode::Reader {
            self.view.widget(cx, ids!(link_bar)).set_visible(cx, false);
        }
        self.view.widget(cx, ids!(writer)).set_visible(cx, writer);
        self.update_actions(cx);
        // Beside a spreadsheet the column comes and goes with what it shows.
        if sheet {
            self.layout_columns(cx);
        }
        self.view.redraw(cx);
    }
    /// Where the draft is kept and whether it is saved, in the toolbar.
    fn show_draft_state(&mut self, cx: &mut Cx) {
        self.update_actions(cx);
        // A draft on its way out is not changed under the send.
        let locked = self.sending_active() || self.delivery_locked;
        for path in [ids!(compose_to), ids!(compose_cc), ids!(compose_subject), ids!(compose_body)] {
            self.view.text_input(cx, path).set_is_read_only(cx, locked);
        }
        self.view.widget(cx, ids!(next_sender)).set_visible(cx, self.accounts.accounts.len() > 1 && !locked);
        self.view.widget(cx, ids!(compose_ai_bar)).set_visible(cx, !self.delivery_locked);
        self.view.redraw(cx);
    }
    fn show_writer_error(&mut self, cx: &mut Cx, error: Option<&str>) {
        self.view.widget(cx, ids!(writer_error)).set_visible(cx, error.is_some());
        self.view.label(cx, ids!(writer_error_text)).set_text(cx, error.unwrap_or(""));
        self.view.redraw(cx);
    }
    /// The open draft changed: it is saved after a pause in the typing.
    fn touch_draft(&mut self, cx: &mut Cx) {
        if let Some(draft) = &mut self.active_draft {
            draft.updated_at_unix = now_secs();
        }
        self.draft_dirty = true;
        self.retry_submission = None;
        self.draft_fresh = false;
        self.autosave_at = Some(Instant::now() + Duration::from_millis(AUTOSAVE_DEBOUNCE_MS));
        if self.discard_armed {
            self.discard_armed = false;
            self.update_actions(cx);
        }
        self.show_draft_state(cx);
    }
    /// Take what the fields hold into the open draft.
    fn sync_form(&mut self, cx: &mut Cx) {
        if self.active_draft.is_none() {
            return;
        }
        let [to, cc, subject, body] =
            [ids!(compose_to), ids!(compose_cc), ids!(compose_subject), ids!(compose_body)].map(|path| self.view.text_input(cx, path).text());
        let Some(draft) = &mut self.active_draft else { return };
        if (&draft.to, &draft.cc, &draft.subject, &draft.body_plain) != (&to, &cc, &subject, &body) {
            (draft.to, draft.cc, draft.subject, draft.body_plain) = (to, cc, subject, body);
            self.touch_draft(cx);
        }
    }
    /// Write the open draft to the store when it has changes. False when
    /// it could not be written: the draft stays in the writer and is tried
    /// again shortly.
    fn flush_draft(&mut self, cx: &mut Cx) -> bool {
        let Some(draft) = self.active_draft.as_ref().filter(|_| self.draft_dirty) else {
            self.autosave_at = None;
            return true;
        };
        let saved = match self.local.as_mut() {
            Some(store) => store.save_draft(draft),
            None => Err("Its store is closed".to_owned()),
        };
        match saved {
            Ok(()) => {
                let summary = draft.summary();
                self.draft_dirty = false;
                self.autosave_at = None;
                // The last changed is first in the list.
                self.draft_rows.retain(|row| row.id != summary.id);
                self.draft_rows.insert(0, summary);
                self.drafts_changed(cx);
                self.show_draft_state(cx);
                true
            }
            Err(error) => {
                log!("mail: a draft could not be saved ({error})");
                self.autosave_at = Some(Instant::now() + Duration::from_secs(5));
                self.show_writer_error(cx, Some(&format!("This draft could not be saved yet. {error}")));
                false
            }
        }
    }
    /// Leave the writer. A draft made by this visit and never typed in goes
    /// again (unless `keep`); any other is saved. False, with the writer
    /// still open, when the draft could not be saved.
    fn close_writer(&mut self, cx: &mut Cx, keep: bool) -> bool {
        self.stop_ai(cx);
        let consent = self.view.modal(cx, ids!(ai_lan_modal));
        if consent.is_open() {
            consent.close(cx);
        }
        // What the fields hold decides whether the draft was typed in.
        if !self.sending_active() {
            self.sync_form(cx);
        }
        if let Some(id) = self.active_draft.as_ref().map(|draft| draft.id.clone()) {
            if self.draft_fresh && !self.draft_dirty && !keep && !self.sending_active() {
                if let Some(Err(error)) = self.local.as_mut().map(|store| store.delete_draft(&id)) {
                    log!("mail: an empty draft could not be removed ({error})");
                }
                self.draft_rows.retain(|row| row.id != id);
            } else if !self.flush_draft(cx) {
                return false;
            }
        }
        self.active_draft = None;
        self.retry_submission = None;
        self.delivery_locked = false;
        self.checking_sent = None;
        self.draft_dirty = false;
        self.draft_fresh = false;
        self.autosave_at = None;
        self.ai_undo = None;
        self.pending_focus = None;
        if self.discard_armed {
            self.discard_armed = false;
            self.update_actions(cx);
        }
        self.ac = Autocomplete::default();
        self.show_ac(cx);
        self.show_ai(cx);
        self.rhs = if self.selected_message.is_some() { RhsMode::Reader } else { RhsMode::Empty };
        self.drafts_changed(cx);
        self.show_rhs(cx);
        true
    }
    /// Show `draft` in the writer. A `fresh` one was just made: it is in
    /// the store at once.
    fn open_draft(&mut self, cx: &mut Cx, draft: LocalDraft, fresh: bool) {
        if !self.close_writer(cx, false) {
            return;
        }
        if fresh {
            if let Some(Err(error)) = self.local.as_mut().map(|store| store.save_draft(&draft)) {
                self.status = format!("The draft could not be kept. {error}");
                self.show_status(cx);
                return;
            }
            self.draft_rows.insert(0, draft.summary());
        }
        for (path, text) in [
            (ids!(compose_to), &draft.to),
            (ids!(compose_cc), &draft.cc),
            (ids!(compose_subject), &draft.subject),
            (ids!(compose_body), &draft.body_plain),
        ] {
            self.view.text_input(cx, path).set_text(cx, text);
        }
        // Typing starts above a quoted message.
        self.view.text_input(cx, ids!(compose_body)).set_cursor(cx, Cursor { index: 0, prefer_next_row: false }, false);
        self.view.label(cx, ids!(compose_from)).set_text(cx, &self.account_email());
        self.view.widget(cx, ids!(ai_draft_reply)).set_visible(cx, draft.reply_context.is_some());
        self.pending_focus = Some(if draft.to.trim().is_empty() { ids!(compose_to) } else { ids!(compose_body) });
        self.rhs = RhsMode::Writer { draft_id: draft.id.clone() };
        self.active_draft = Some(draft);
        self.draft_fresh = fresh;
        let notice = self.active_draft.as_ref().and_then(|draft| self.local.as_mut().map(|store| store.submission(&draft.id)));
        self.delivery_locked = matches!(notice, Some(Ok(Some(_))) | Some(Err(_)));
        self.show_writer_error(cx, match notice {
            Some(Ok(Some(Submission::Pending(_)))) => Some("Delivery unconfirmed. Send will check Sent before offering a retry."),
            Some(Ok(Some(Submission::Accepted { .. }))) => Some("Already accepted. Send will finish saving the receipt without sending again."),
            Some(Err(_)) => Some("Could not check the delivery record. Sending is blocked."),
            _ => None,
        });
        self.show_draft_state(cx);
        self.drafts_changed(cx);
        self.show_rhs(cx);
    }
    /// Open a draft of the list.
    fn open_saved_draft(&mut self, cx: &mut Cx, id: &str) {
        if self.active_draft.as_ref().is_some_and(|draft| draft.id == id) || !self.close_writer(cx, false) {
            return;
        }
        match self.local.as_mut().map(|store| store.get_draft(id)) {
            Some(Ok(Some(draft))) => self.open_draft(cx, draft, false),
            Some(Ok(None)) | None => self.reload_drafts(cx),
            Some(Err(error)) => {
                self.status = format!("The draft could not be opened. {error}");
                self.show_status(cx);
            }
        }
    }
    /// Write: a new local draft in the writer.
    fn write_new(&mut self, cx: &mut Cx) {
        if !self.can_write() {
            return;
        }
        match LocalDraft::new_blank(now_secs()) {
            Ok(draft) => self.open_draft(cx, draft, true),
            Err(error) => {
                self.status = error;
                self.show_status(cx);
            }
        }
    }
    /// Reply, Reply All or Forward of the message in the reader: a local
    /// draft, addressed and quoted, in the writer.
    fn answer_selected(&mut self, cx: &mut Cx, kind: DraftKind) {
        let Some(message) = self.selected_message.clone() else { return };
        // The summary's `to` ends with the Cc; a reply wants them apart.
        let to = Some(message.cc.as_str())
            .filter(|cc| !cc.is_empty())
            .and_then(|cc| message.to.strip_suffix(cc))
            .map_or(message.to.as_str(), |to| to.trim_end().trim_end_matches(',').trim_end());
        let body = match &self.shown_body {
            Some((id, html)) if *id == message.id => crate::mime::html_text(html),
            _ => message.preview.clone(),
        };
        let draft = LocalDraft::from_message(
            kind,
            &self.account_email(),
            &message.from,
            &message.reply_to,
            to,
            &message.cc,
            &message.subject,
            message.date,
            &message.thread_id,
            &message.message_id,
            &message.references,
            &body,
            now_secs(),
        );
        let draft = match draft {
            Ok(draft) => draft,
            Err(error) => {
                self.status = error;
                self.show_status(cx);
                return;
            }
        };
        if !self.is_gmail() {
            // Read-only: the reply is written in the system's mail application.
            let to: Vec<String> = contacts::parse_address_list(&draft.to).into_iter().map(|address| address.email).collect();
            let url = format!("mailto:{}?subject={}", uri_component(&to.join(",")), uri_component(&draft.subject));
            open_with_system(cx, &url);
            return;
        }
        if !self.can_write() {
            self.status = "Drafts cannot be kept on this computer, so nothing can be written here.".into();
            self.show_status(cx);
            return;
        }
        self.open_draft(cx, draft, true);
    }
    /// Keep in Drafts: save the draft as it is and leave the writer.
    fn keep_draft(&mut self, cx: &mut Cx) {
        self.sync_form(cx);
        if self.active_draft.is_none() {
            return;
        }
        self.draft_dirty = true;
        self.close_writer(cx, true);
    }
    /// Discard: at once when nothing was written, on a second press otherwise.
    fn discard_draft(&mut self, cx: &mut Cx) {
        self.sync_form(cx);
        let Some(draft) = self.active_draft.as_ref() else { return };
        if self.sending_active() {
            return;
        }
        if !draft.is_effectively_empty() && !self.discard_armed {
            self.discard_armed = true;
            self.update_actions(cx);
            self.view.redraw(cx);
            return;
        }
        let id = draft.id.clone();
        if let Some(Err(error)) = self.local.as_mut().map(|store| store.delete_draft(&id)) {
            self.show_writer_error(cx, Some(&format!("The draft could not be discarded. {error}")));
            return;
        }
        self.active_draft = None;
        self.draft_dirty = false;
        self.draft_rows.retain(|row| row.id != id);
        self.close_writer(cx, false);
    }
    /// Send the open draft. It stays a local draft until Gmail has
    /// accepted the message.
    fn send_draft(&mut self, cx: &mut Cx) {
        // One message at a time: Send stays off until Gmail answers.
        if self.sending.is_some() || self.checking_sent.is_some() || self.auth.is_some() || self.inbox_demo.is_some() {
            return;
        }
        self.sync_form(cx);
        let Some(draft) = self.active_draft.clone() else { return };
        let mut message = match draft.to_outgoing(&self.account_email()) {
            Ok(message) => message,
            Err(error) => {
                self.show_writer_error(cx, Some(&error));
                return;
            }
        };
        let Some(store) = self.local.as_mut() else { return };
        match store.submission(&draft.id) {
            Ok(Some(Submission::Accepted { key, .. })) => {
                self.sending = Some(Sending { draft_id: draft.id.clone(), to: draft.to, cc: draft.cc });
                self.sent(cx, Some(&draft.id), key.as_deref());
                return;
            }
            Ok(Some(Submission::Pending(id))) => {
                if self.retry_submission.take().is_some_and(|(key, checked)| key == draft.id && checked == id) {
                    // The previous attempt remains pending across the informed
                    // retry. A crash at any point still requires a Sent check.
                    message.message_id = id;
                } else {
                    let Some(client) = self.gmail_client.clone() else {
                        self.show_writer_error(cx, Some("Delivery unconfirmed. Reconnect and check Sent before retrying."));
                        return;
                    };
                    let query = id.clone();
                    let transport = self.account.as_ref().map_or(self.transport, |a| a.transport);
                    match cx.task_pool().submit_named(Class::Interactive, "mail-check-sent", move || {
                        match transport {
                            Transport::GmailRest => client.sent_key(&query),
                            Transport::GmailSmtpImap => crate::gmail::imap_source::sent_key(&client, &query),
                        }.map_err(|error| error.to_string())
                    }) {
                        Ok(task) => {
                            self.checking_sent = Some((draft.id, id, task));
                            self.show_draft_state(cx);
                            self.show_writer_error(cx, Some("Checking Sent for this Message-ID…"));
                        }
                        Err(_) => self.show_writer_error(cx, Some("Could not check Sent. The draft stays here.")),
                    }
                    return;
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.show_writer_error(cx, Some(&error));
                return;
            }
        }
        // What goes out is what the store holds, whatever happens next.
        self.draft_dirty = true;
        if !self.flush_draft(cx) {
            return;
        }
        if message.message_id.is_empty() {
            let prepared = crate::mime::new_message_id(&message.from).and_then(|id| {
                self.local.as_mut().ok_or("Draft store closed")?.begin_submission(&draft.id, &id)?;
                Ok(id)
            });
            match prepared {
                Ok(id) => message.message_id = id,
                Err(error) => {
                    self.show_writer_error(cx, Some(&format!("Could not record this send. {error}")));
                    return;
                }
            }
        }
        self.draft_fresh = false;
        self.delivery_locked = true;
        self.sending = Some(Sending { draft_id: draft.id.clone(), to: message.to.clone(), cc: message.cc.clone() });
        self.stop_ai(cx);
        // An open suggestion could still be put into the draft on its way out.
        self.close_ac(cx);
        self.show_writer_error(cx, None);
        self.show_draft_state(cx);
        self.pending.push_back(Request::Send { draft_id: Some(draft.id), message: Box::new(message) });
    }
    fn delivered(&mut self, cx: &mut Cx, draft_id: Option<&str>, outcome: SendOutcome) {
        let Some(id) = draft_id.filter(|id| self.sending.as_ref().is_some_and(|s| s.draft_id == *id)) else { return };
        match outcome {
            SendOutcome::Accepted { accepted, rejected, .. } if !rejected.is_empty() => {
                self.sending = None;
                let active = self.active_draft.as_ref().is_some_and(|draft| draft.id == id);
                let result = self.local.as_mut().ok_or_else(|| "Draft store closed".to_string())
                    .and_then(|store| store.keep_refused(id, &rejected));
                let note = match result {
                    Ok(draft) => {
                        if active {
                            self.view.text_input(cx, ids!(compose_to)).set_text(cx, &draft.to);
                            self.view.text_input(cx, ids!(compose_cc)).set_text(cx, "");
                            self.active_draft = Some(draft);
                            self.delivery_locked = false;
                        }
                        self.reload_drafts(cx);
                        "The draft now contains only refused recipients.".into()
                    }
                    Err(error) => format!("Could not update the draft. Check Sent. {error}"),
                };
                let warning = format!("Accepted for {}. Refused for {}. {note}", accepted.join(", "), rejected.join(", "));
                if active {
                    self.show_writer_error(cx, Some(&warning));
                }
                self.status = warning;
                self.show_draft_state(cx);
                self.show_status(cx);
            }
            SendOutcome::Accepted { key, .. } => self.sent(cx, draft_id, key.as_deref()),
            SendOutcome::Refused(error) => self.send_failed(cx, draft_id, &error),
            SendOutcome::Uncertain(reason) => self.drop_send(cx, &reason),
        }
    }

    /// Gmail accepted the message: its draft goes and its recipients are
    /// people the person writes to.
    fn sent(&mut self, cx: &mut Cx, draft_id: Option<&str>, key: Option<&str>) {
        self.status = "Email sent".into();
        // The answer to another send leaves this one's record in place.
        if let Some(sending) = self.sending.take_if(|sending| Some(sending.draft_id.as_str()) == draft_id) {
            if let Some(Err(error)) =
                self.local.as_mut().map(|store| {
                    store.accepted(&sending.draft_id, key)?;
                    store.finalize_sent_draft(&sending.draft_id, key.unwrap_or(""), &sending.to, &sending.cc, now_secs())
                })
            {
                log!("mail: a sent draft could not be removed ({error})");
                self.status = format!("Email sent, but its draft is still listed. {error}");
            }
            if self.active_draft.as_ref().is_some_and(|draft| draft.id == sending.draft_id) {
                // Sent as written: nothing of it is left to save.
                self.active_draft = None;
                self.draft_dirty = false;
                self.close_writer(cx, false);
            }
            self.reload_drafts(cx);
        }
        self.show_draft_state(cx);
        self.show_status(cx);
    }
    /// The message did not go out: its draft stays as written, to send
    /// again or change.
    fn send_failed(&mut self, cx: &mut Cx, draft_id: Option<&str>, error: &str) {
        let Some(sending) = self.sending.take_if(|sending| Some(sending.draft_id.as_str()) == draft_id) else {
            self.status = format!("Not sent. {error}");
            self.show_status(cx);
            return;
        };
        if let Some(Err(_)) = self.local.as_mut().map(|store| store.refused(&sending.draft_id)) {
            self.show_writer_error(cx, Some("Refused, but the delivery record could not be updated. Check Sent."));
            self.show_draft_state(cx);
            return;
        }
        if self.active_draft.as_ref().is_some_and(|draft| draft.id == sending.draft_id) {
            self.delivery_locked = false;
            self.show_writer_error(cx, Some(&format!("Not sent. {error}")));
        } else {
            self.status = format!("Not sent: the message is kept in {LOCAL_DRAFTS_TITLE}. {error}");
            self.show_status(cx);
        }
        self.show_draft_state(cx);
    }
    /// A send that will get no answer, because its worker went.
    fn drop_send(&mut self, cx: &mut Cx, why: &str) {
        if let Some(sending) = self.sending.take() {
            let warning = format!("Delivery unconfirmed. Check Sent before retrying. {why}");
            if self.active_draft.as_ref().is_some_and(|draft| draft.id == sending.draft_id) {
                self.show_writer_error(cx, Some(&warning));
            }
            self.status = warning;
            self.show_status(cx);
            self.show_draft_state(cx);
        }
    }

    /// The suggestions for what is being typed in `field`. `allow_empty`
    /// lists the people written to most when nothing is typed yet.
    fn update_ac(&mut self, cx: &mut Cx, field: AcField, allow_empty: bool) {
        let text = self.view.text_input(cx, field.input()).text();
        self.ac.target = Some(field);
        self.ac.index = 0;
        self.ac.matches = match &self.local {
            Some(store) => store.contacts().suggest_for_field(&text, allow_empty, now_secs(), contacts::DEFAULT_SUGGEST_LIMIT),
            None => Vec::new(),
        };
        if allow_empty {
            // Asked for with nothing typed: only the people written to.
            self.ac.matches.retain(|choice| choice.tier == ContactTier::Outgoing);
        }
        self.show_ac(cx);
    }
    /// The suggestion rows under the field being typed in; the other
    /// field's are hidden.
    fn show_ac(&mut self, cx: &mut Cx) {
        for field in [AcField::To, AcField::Cc] {
            let open = self.ac.target == Some(field) && !self.ac.matches.is_empty();
            self.view.widget(cx, field.popup()).set_visible(cx, open);
            if !open {
                continue;
            }
            for (i, path) in field.rows().into_iter().enumerate() {
                let row = self.view.widget(cx, path);
                row.set_visible(cx, i < self.ac.matches.len());
                let Some(choice) = self.ac.matches.get(i) else { continue };
                row.label(cx, ids!(ac_text)).set_text(cx, &choice.formatted);
                row.label(cx, ids!(ac_badge)).set_text(cx, if choice.tier == ContactTier::Outgoing { "Sent" } else { "Inbox" });
                row.widget(cx, ids!(ac_sel)).set_visible(cx, i == self.ac.index);
            }
        }
        self.view.redraw(cx);
    }
    fn close_ac(&mut self, cx: &mut Cx) {
        self.ac.matches.clear();
        self.ac.index = 0;
        self.show_ac(cx);
    }
    /// Put a suggestion in place of what was being typed.
    fn accept_ac(&mut self, cx: &mut Cx, index: usize) {
        // The draft on its way out is not changed.
        if self.sending_active() {
            self.close_ac(cx);
            return;
        }
        let (Some(field), Some(choice)) = (self.ac.target, self.ac.matches.get(index).cloned()) else { return };
        let input = self.view.text_input(cx, field.input());
        let text = contacts::apply_accepted_suggestion(&input.text(), &choice.formatted);
        input.set_text(cx, &text);
        input.set_cursor(cx, Cursor { index: text.len(), prefer_next_row: false }, false);
        if let Some(draft) = &mut self.active_draft {
            match field {
                AcField::To => draft.to = text,
                AcField::Cc => draft.cc = text,
            }
        }
        self.touch_draft(cx);
        self.close_ac(cx);
        // The next address is typed in the same field.
        self.pending_focus = Some(field.input());
    }
    /// The keys the suggestions take before the field sees them. True when
    /// the key was used here.
    fn writer_key(&mut self, cx: &mut Cx, key: KeyCode, modifiers: &KeyModifiers) -> bool {
        let (true, Some(field)) = (matches!(self.rhs, RhsMode::Writer { .. }), self.ac.target) else { return false };
        if self.sending_active() {
            return false;
        }
        if modifiers.logo || modifiers.control || modifiers.alt || modifiers.shift {
            return false;
        }
        let count = self.ac.matches.len();
        if count == 0 {
            // Arrow down where nothing is typed yet: whom the person writes to most.
            let text = self.view.text_input(cx, field.input()).text();
            if key != KeyCode::ArrowDown || !contacts::extract_active_token(&text).query.is_empty() {
                return false;
            }
            self.update_ac(cx, field, true);
            return !self.ac.matches.is_empty();
        }
        match key {
            KeyCode::ArrowDown => self.ac.index = (self.ac.index + 1) % count,
            KeyCode::ArrowUp => self.ac.index = (self.ac.index + count - 1) % count,
            KeyCode::Tab | KeyCode::ReturnKey | KeyCode::NumpadEnter => {
                self.accept_ac(cx, self.ac.index);
                return true;
            }
            KeyCode::Escape => {
                self.close_ac(cx);
                return true;
            }
            _ => return false,
        }
        self.show_ac(cx);
        true
    }
    /// Give the keyboard to the field that asked for it, once it is on screen.
    fn apply_focus(&mut self, cx: &mut Cx) {
        let Some(path) = self.pending_focus else { return };
        let input = self.view.text_input(cx, path);
        if !input.area().is_empty() {
            input.set_key_focus(cx);
            self.pending_focus = None;
        }
    }

    /// Stop the assistant's request, if one runs, and put its preview away.
    fn stop_ai(&mut self, cx: &mut Cx) {
        if self.ai_run.take().is_some_and(|run| run.is_streaming()) {
            if let Some(backend) = &mut self.ai {
                backend.cancel();
            }
        }
        self.show_ai(cx);
    }
    /// Ask the assistant for a suggestion. The draft is not touched: the
    /// answer streams into the preview.
    fn start_ai(&mut self, cx: &mut Cx, action: ComposeAiAction, allow_lan: bool) {
        self.sync_form(cx);
        self.stop_ai(cx);
        let Some(draft) = self.active_draft.as_ref().filter(|_| !self.sending_active() && !self.delivery_locked) else { return };
        let nothing_written = compose_ai::split_reply_body(&draft.body_plain).0.trim().is_empty();
        let problem = match &action {
            ComposeAiAction::Custom(text) if text.trim().is_empty() => Some("Say what to write, then press Generate."),
            ComposeAiAction::Custom(_) | ComposeAiAction::DraftReply => None,
            _ if nothing_written => Some("Write a few words first: there is no text of yours to rework yet."),
            _ => None,
        };
        if let Some(problem) = problem {
            self.ai_run = Some(ComposeAiRun::failed(&draft.id, problem));
            self.show_ai(cx);
            return;
        }
        let input = ComposeAiInput {
            action,
            to: draft.to.clone(),
            cc: draft.cc.clone(),
            subject: draft.subject.clone(),
            current_body: draft.body_plain.clone(),
            reply_context: draft.reply_context.clone(),
            account_email: self.account_email(),
        };
        let backend = self.ai.get_or_insert_with(|| {
            let wake: makepad_ai_hub::local_llm::WakeHook = Arc::new(SignalToUI::set_ui_signal);
            Box::new(HubComposeAi::new(None, Some(wake)))
        });
        if allow_lan {
            backend.allow_lan_once();
        }
        self.ai_run = Some(ComposeAiRun::start(backend.as_mut(), &draft.id, &input));
        self.show_ai(cx);
    }
    /// The assistant's bar: its prompt line, and the preview of a
    /// suggestion while it is written and until it is used or discarded.
    fn show_ai(&mut self, cx: &mut Cx) {
        let streaming = self.ai_run.as_ref().is_some_and(|run| run.is_streaming());
        let ready = self.ai_run.as_ref().is_some_and(|run| matches!(run.phase, AiPhase::Ready(_)));
        let undo = self.ai_undo.as_ref().zip(self.active_draft.as_ref()).is_some_and(|(undo, draft)| undo.draft_id == draft.id);
        self.view.widget(cx, ids!(ai_prompt_row)).set_visible(cx, self.ai_open);
        self.view.widget(cx, ids!(ai_generate)).set_visible(cx, !streaming);
        self.view.widget(cx, ids!(ai_lan)).set_visible(cx, !streaming);
        self.view.widget(cx, ids!(ai_cancel)).set_visible(cx, streaming);
        self.view.widget(cx, ids!(ai_undo)).set_visible(cx, undo);
        self.view.widget(cx, ids!(compose_ai_preview_box)).set_visible(cx, self.ai_run.is_some());
        self.view.widget(cx, ids!(ai_replace)).set_visible(cx, ready);
        self.view.widget(cx, ids!(ai_insert)).set_visible(cx, ready);
        if let Some(run) = &self.ai_run {
            let suggestion = run.suggestion();
            self.view.label(cx, ids!(ai_status)).set_text(cx, &run.status);
            self.view.widget(cx, ids!(ai_subject)).set_visible(cx, suggestion.suggested_subject.is_some());
            let subject = format!("Suggested subject: {}", suggestion.suggested_subject.as_deref().unwrap_or(""));
            self.view.label(cx, ids!(ai_subject)).set_text(cx, &subject);
            self.view.widget(cx, ids!(ai_preview_scroll)).set_visible(cx, !suggestion.suggested_body.is_empty());
            self.view.label(cx, ids!(compose_ai_preview_text)).set_text(cx, &suggestion.suggested_body);
        }
        self.view.redraw(cx);
    }
    /// Put the suggestion into the draft, keeping what the draft was for Undo.
    fn apply_ai(&mut self, cx: &mut Cx, mode: ApplyMode) {
        self.sync_form(cx);
        let Some(suggestion) = self.ai_run.as_ref().and_then(|run| match &run.phase {
            AiPhase::Ready(suggestion) => Some((run.draft_id.clone(), suggestion.clone())),
            _ => None,
        }) else {
            return;
        };
        let locked = self.sending_active() || self.delivery_locked;
        let Some(draft) = self.active_draft.as_mut().filter(|draft| draft.id == suggestion.0 && !locked) else { return };
        self.ai_undo = Some(compose_ai::apply_suggestion(draft, &suggestion.1, mode));
        self.ai_run = None;
        self.draft_to_form(cx);
    }
    fn undo_ai(&mut self, cx: &mut Cx) {
        // Kept for after the send, should it fail.
        if self.sending_active() {
            return;
        }
        let (Some(undo), Some(draft)) = (self.ai_undo.take(), self.active_draft.as_mut()) else { return };
        if undo.restore(draft) {
            self.draft_to_form(cx);
        }
    }
    /// The assistant changed the draft's subject and text: show and save them.
    fn draft_to_form(&mut self, cx: &mut Cx) {
        if let Some(draft) = &self.active_draft {
            self.view.text_input(cx, ids!(compose_subject)).set_text(cx, &draft.subject);
            self.view.text_input(cx, ids!(compose_body)).set_text(cx, &draft.body_plain);
        }
        self.touch_draft(cx);
        self.flush_draft(cx);
        self.show_ai(cx);
    }

    /// The writer's background work: the save after a pause in typing, the
    /// addresses other threads observed, and the assistant's stream. None
    /// of it waits.
    fn poll_local(&mut self, cx: &mut Cx) {
        if let Some(result) = self.checking_sent.as_mut().and_then(|(_, _, task)| task.try_take()) {
            if let Some((id, message_id, _)) = self.checking_sent.take() {
                self.show_draft_state(cx);
                if let Some(draft) = self.active_draft.as_ref().filter(|draft| draft.id == id) {
                    match result {
                        Ok(Ok(Some(key))) => {
                            self.sending = Some(Sending { draft_id: id.clone(), to: draft.to.clone(), cc: draft.cc.clone() });
                            self.sent(cx, Some(&id), Some(&key));
                        }
                        Ok(Ok(None)) => {
                            self.retry_submission = Some((id, message_id));
                            self.show_writer_error(cx, Some("No Sent copy found yet. Delivery is still possible. Press Send again only if you accept the risk of a duplicate."));
                        }
                        _ => self.show_writer_error(cx, Some("Could not verify Sent. Delivery remains unconfirmed.")),
                    }
                }
            }
        }
        if self.autosave_at.is_some_and(|at| Instant::now() >= at) {
            self.flush_draft(cx);
        }
        if let Some(seeder) = &self.seeder {
            // Read the flag first: what it sent before raising it is taken below.
            let finished = seeder.is_finished();
            for message in seeder.rx.try_iter() {
                match message {
                    ContactSeedMsg::Batch(batch) => self.contact_work.push_back(ContactWork::Batch(batch)),
                    ContactSeedMsg::Done { fetched } => self.contact_work.push_back(ContactWork::SeedDone(fetched)),
                    ContactSeedMsg::Stopped => {}
                }
            }
            if finished {
                self.seeder = None;
            }
        }
        self.count_contacts();
        if let (Some(run), Some(backend)) = (self.ai_run.as_mut(), self.ai.as_mut()) {
            if run.pump(backend.as_mut()) {
                self.show_ai(cx);
            }
        }
    }
    /// Count some of the observed addresses into the contact index. The
    /// store writes on this thread, so a turn writes at most one small
    /// transaction and the turns are spaced: typing never waits behind a
    /// mailbox being counted. Messages counted before cost no write.
    fn count_contacts(&mut self) {
        const SLICE: usize = 64;
        if self.contact_work.is_empty() || self.contact_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let Some(store) = self.local.as_mut() else {
            self.contact_work.clear();
            return;
        };
        for _ in 0..32 {
            let Some(work) = self.contact_work.front_mut() else { break };
            let wrote = match work {
                ContactWork::SeedDone(fetched) => {
                    let result = store.mark_sent_seed_done(*fetched).map(|()| 1);
                    self.contact_work.pop_front();
                    result
                }
                ContactWork::Batch(batch) => {
                    let slice: Vec<ContactObservation> = batch.drain(..batch.len().min(SLICE)).collect();
                    if batch.is_empty() {
                        self.contact_work.pop_front();
                    }
                    store.ingest_observations(&slice)
                }
            };
            match wrote {
                Ok(0) => {}
                Ok(_) => {
                    self.contact_at = Some(Instant::now() + Duration::from_millis(40));
                    break;
                }
                Err(error) => {
                    log!("mail: correspondents could not be counted ({error})");
                    break;
                }
            }
        }
    }
    /// How the window is shared. The sidebar and the list take a share of
    /// it within readable bounds and the reader the rest; the toolbar's
    /// parts follow so they sit over their columns. A virtual mailbox has
    /// the list's place, as wide as the window leaves: the email of a row
    /// or a PDF opens beside its spreadsheet where both keep a usable width,
    /// and in its place where they would not.
    fn layout_columns(&mut self, cx: &mut Cx) {
        let (width, height) = if self.window.0 > 0.0 { self.window } else { START_WINDOW };
        let sidebar = if self.sidebar_closed { 0.0 } else { (width * 0.2).clamp(170.0, 216.0).round() };
        let avail = width - sidebar - if self.sidebar_closed { 0.0 } else { 1.0 };
        let sheet_mode = self.center == CenterMode::VirtualSheet;
        let mut frame = Frame { sheet_mode, card: ((width - 40.0).clamp(320.0, 600.0), (height - 40.0).clamp(280.0, 660.0)), ..Default::default() };
        let list = if !sheet_mode {
            // With the sidebar folded, the caption shares this column with
            // the two window controls. Leave room for the mailbox name.
            let list = (width * 0.25).clamp(240.0, 350.0).round() + if self.sidebar_closed { 88.0 } else { 0.0 };
            frame.reader = avail - list - 1.0;
            list
        } else if self.rhs == RhsMode::Empty {
            frame.sheet_column = true;
            (avail - HEADER_TAIL).max(240.0)
        } else if avail >= SHEET_MIN_W + 1.0 + INSPECTOR_W.0 {
            (frame.sheet_column, frame.sheet_fixed) = (true, true);
            frame.reader = (avail - SHEET_MIN_W - 1.0).clamp(INSPECTOR_W.0, INSPECTOR_W.1).round();
            avail - 1.0 - frame.reader
        } else {
            frame.reader = avail;
            0.0
        };
        if frame.sheet_column {
            let above = BANNER_H + if self.smart_notice().is_empty() { 0.0 } else { NOTICE_H } + if self.needs_reauth { 40.0 } else { 0.0 };
            frame.drawer = self.smart.rules_open.then_some(height - above - DRAWER_H >= SHEET_MIN_H);
            frame.grid = frame.drawer != Some(false);
        }
        // A reader too narrow for its toolbar in words (Gmail has seven
        // actions, Apple Mail two) gives the full date its own line and
        // shows the actions as icons, so the sender and the mailbox path
        // keep their room.
        let room = if self.is_gmail() { 780.0 } else { 560.0 };
        let narrow = frame.reader < room;
        if self.columns == (sidebar, list, narrow) && self.frame == Some(frame) {
            return;
        }
        self.columns = (sidebar, list, narrow);
        if let Some(mut tips) = self.view.view(cx, ids!(tips_card)).borrow_mut() {
            tips.walk.margin.left = (sidebar + list - 350.0).clamp(6.0, (width - 356.0).max(6.0));
        }
        self.frame = Some(frame);
        for (path, w) in [(ids!(sidebar), sidebar), (ids!(list_column), list)] {
            if let Some(mut view) = self.view.view(cx, path).borrow_mut() {
                view.walk.width = Size::Fixed(w);
            }
        }
        let reader_shown = !sheet_mode || frame.reader > 0.0;
        for (path, visible) in [
            (ids!(sidebar), !self.sidebar_closed),
            (ids!(sidebar_rule), !self.sidebar_closed),
            (ids!(list_column), !sheet_mode),
            (ids!(virtual_sheet_column), frame.sheet_column),
            (ids!(rhs_rule), !sheet_mode || (frame.sheet_column && reader_shown)),
            (ids!(reader_column), reader_shown),
            (ids!(smart_rules_drawer), frame.drawer.is_some()),
            (ids!(virtual_sheets), frame.grid),
        ] {
            self.view.widget(cx, path).set_visible(cx, visible);
        }
        // The right-hand column is the last and takes what is left. With a
        // column that fills before one of a fixed width, the fixed one is
        // drawn first and moved to its place afterwards, and a PDF page's
        // vector shapes, drawn at exact window positions, do not move along.
        if let Some(mut view) = self.view.view(cx, ids!(virtual_sheet_column)).borrow_mut() {
            view.walk.width = if frame.sheet_fixed { Size::Fixed(list) } else { Size::fill() };
        }
        if let Some(mut view) = self.view.view(cx, ids!(smart_rules_drawer)).borrow_mut() {
            view.walk.height = if frame.drawer == Some(false) { Size::fill() } else { Size::Fixed(DRAWER_H) };
        }
        if let Some(mut view) = self.view.view(cx, ids!(smart_card)).borrow_mut() {
            (view.walk.width, view.walk.height) = (Size::Fixed(frame.card.0), Size::Fixed(frame.card.1));
        }
        self.view.widget(cx, ids!(reader_date)).set_visible(cx, !narrow);
        self.view.widget(cx, ids!(reader_date_below)).set_visible(cx, narrow);
        self.show_draft_state(cx);
        // A PDF shown to the pane's width follows it.
        self.show_pdf(cx);
        self.view.redraw(cx);
    }
    fn rebuild_folders(&mut self) {
        let kind_count = |key: &str| -> usize {
            self.mailbox_catalog
                .iter()
                .filter(|m| m.path.last().is_some_and(|p| mailbox_kind(p) == Some(key)))
                .map(|m| m.count)
                .sum()
        };
        let gmail = self.is_gmail();
        let mut rows = vec![FolderItem::heading("MAILBOXES")];
        if gmail {
            // Gmail's own places, in its order; the drafts are the ones
            // kept on this computer. Trash and Spam show only under their
            // own names, as at Gmail.
            for (key, name, filter, template) in [
                ("inbox", if self.accounts.accounts.len() > 1 { "All Inboxes" } else { "Inbox" }, "kind:inbox", id!(Inbox)),
                ("starred", "Starred", "is:starred", id!(Starred)),
                ("sent", "Sent", "kind:sent", id!(Sent)),
                (LOCAL_DRAFTS_KEY, "Drafts", "", id!(Drafts)),
                ("archive", "Archive", "-kind:inbox -kind:trash -kind:spam -kind:sent -kind:draft", id!(Archive)),
                ("spam", "Spam", "kind:spam", id!(Spam)),
                ("trash", "Trash", "kind:trash", id!(Trash)),
            ] {
                let count = match key {
                    LOCAL_DRAFTS_KEY => self.draft_rows.len(),
                    "inbox" => self.page.inbox_unread,
                    "archive" => 0,
                    _ => kind_count(key),
                };
                let multi = key == "inbox" && self.accounts.accounts.len() > 1;
                let mut row = FolderItem::smart(key, name, filter, template, count);
                row.expandable = multi;
                rows.push(row);
                if multi && !self.collapsed.contains(key) {
                    for account in &self.accounts.accounts {
                        let key = format!("account:{}", account.email);
                        let mut row = FolderItem::smart(&key, &account.email, &format!("kind:inbox {key}"), id!(Folder), 0);
                        row.depth = 1;
                        rows.push(row);
                    }
                }
            }
            rows.push(FolderItem::smart("unread", "Unread", "is:unread -kind:trash -kind:spam", id!(Unread), 0));
            rows.push(FolderItem::smart("attachments", "Attachments", "has:attachment", id!(Attachment), 0));
            rows.push(FolderItem::smart("all", "All Mail", "-kind:trash -kind:spam", id!(AllMail), 0));
        } else {
            rows.push(FolderItem::smart("", "All Mail", "", id!(Inbox), self.all_mail_total.unwrap_or(self.page.indexed)));
            for (key, name, filter, template) in [
                ("inbox", "All Inboxes", "kind:inbox", id!(Inbox)),
                ("sent", "All Sent", "kind:sent", id!(Sent)),
                ("draft", "All Drafts", "kind:draft", id!(Drafts)),
            ] {
                rows.push(FolderItem::smart(key, name, filter, template, kind_count(key)));
            }
            rows.push(FolderItem::smart("attachments", "Attachments", "has:attachment", id!(Attachment), 0));
        }
        let parents: BTreeSet<&[String]> =
            self.mailbox_catalog.iter().filter(|m| m.path.len() > 1).map(|m| &m.path[..m.path.len() - 1]).collect();
        let mut heading = Some(FolderItem::heading(if gmail { "LABELS" } else { "ON MY MAC" }));
        for mailbox in self.mailbox_catalog.iter() {
            let path = &mailbox.path;
            // Gmail's own places are the favorites above.
            if gmail && path.len() == 1 && is_system_place(&path[0]) {
                continue;
            }
            if (1..path.len()).any(|n| self.collapsed.contains(&path[..n].join(" / "))) {
                continue;
            }
            rows.extend(heading.take());
            let key = path.join(" / ");
            let name = path.last().cloned().unwrap_or_default();
            let expandable = parents.contains(path.as_slice());
            let template = match mailbox_kind(&name) {
                _ if gmail => id!(Folder),
                Some("inbox") => id!(Inbox),
                Some("sent") => id!(Sent),
                Some("draft") => id!(Drafts),
                Some("archive") => id!(Archive),
                Some("trash") | Some("spam") => id!(Trash),
                _ => id!(Folder),
            };
            rows.push(FolderItem {
                filter: format!("folder:{}", quote_query(&key)),
                key,
                name: pretty_folder(&name),
                count: mailbox.count,
                depth: path.len() - 1,
                expandable,
                heading: false,
                template,
            });
        }
        // An empty Apple Mail folder still names its section.
        if !gmail {
            rows.extend(heading.take());
        }
        // The AI virtual mailboxes, where an account's scanner is open.
        if self.smart.worker.is_some() {
            rows.push(FolderItem { template: id!(SheetHeading), ..FolderItem::heading(SMART_HEADING) });
            for mailbox in &self.smart.mailboxes {
                rows.push(FolderItem::smart(&key_of(&mailbox.config.id), &mailbox.config.name, "", id!(Sheet), mailbox.progress.extracted_rows as usize));
            }
            if self.smart.mailboxes.is_empty() {
                rows.push(FolderItem::smart(SMART_NEW_KEY, "New AI Mailbox…", "", id!(SheetNew), 0));
            }
        }
        if self.bookkeeping {
            rows.push(FolderItem::heading("TOOLS"));
            rows.push(FolderItem::smart("tool:books", "Bookkeeping & VAT", "", id!(Folder), 0));
        }
        self.folder_rows = rows;
    }
    fn toggle_older(&mut self, cx: &mut Cx) {
        if self.older_available {
            self.pending.retain(|r| !matches!(r, Request::LoadAllOlder(_) | Request::StopLoadOlder));
            if let Some(cancel) = self.loading_older.take() {
                cancel.cancel();
                self.pending.push_front(Request::StopLoadOlder);
                self.status = "Loading paused".into();
            } else {
                let cancel = CancelToken::new();
                self.pending.push_front(Request::LoadAllOlder(cancel.clone()));
                self.loading_older = Some(cancel);
                self.status = "Loading older messages…".into();
            }
            self.set_older(cx, true);
            self.show_status(cx);
        }
    }
    fn actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.view.button(cx, ids!(dismiss_notice)).clicked(actions) {
            self.view.widget(cx, ids!(account_notice)).set_visible(cx, false);
        }
        if self.view.button(cx, ids!(dismiss_toast)).clicked(actions) {
            self.dismiss_auth_notice(cx);
        }
        if self.help_open && (self.view.button(cx, ids!(dismiss_tips)).clicked(actions) || self.view.button(cx, ids!(close_tips)).clicked(actions)) {
            self.caption_action(cx, MailCaptionAction::ToggleTips);
            return;
        }
        for action in actions {
            if let Some(action) = action.as_widget_action() {
                if let HtmlLinkAction::Clicked { url, .. } = action.cast() {
                    self.follow_link(cx, &url);
                }
            }
        }
        let rich = self.view.widget(cx, ids!(rich_body)).as_static_html_view();
        if let Some(url) = rich.hover_url(actions) {
            self.show_link_bar(cx, url.as_deref());
        }
        if rich.loaded(actions).is_some() {
            self.update_paper(cx);
        }
        if self.view.button(cx, ids!(paper_toggle)).clicked(actions) && rich.color_scheme().is_some() {
            self.settings_action(cx, MailSettingsAction::AutoDark(!self.preferences.auto_dark));
        }
        if let Some(url) = rich.link_clicked(actions) {
            self.follow_link(cx, &url);
        }
        // Changing the grant starts a fresh consent flow, keeping the old
        // account and its drafts active until publication succeeds.
        if self.auth.is_none() && self.view.button(cx, ids!(transport_choice)).clicked(actions) {
            self.transport = match self.transport {
                Transport::GmailRest => Transport::GmailSmtpImap,
                Transport::GmailSmtpImap => Transport::GmailRest,
            };
            self.show_auth_state(cx, None);
        }
        // Connect Gmail, and the reconnect banner.
        if self.view.button(cx, ids!(sign_in_google)).clicked(actions)
            || self.view.text_input(cx, ids!(oauth_client_secret)).returned(actions).is_some()
        {
            self.begin_sign_in(cx, false);
        }
        if self.view.button(cx, ids!(reconnect)).clicked(actions) {
            if let Some(account) = &self.account {
                self.transport = account.transport;
            }
            self.begin_sign_in(cx, true);
        }
        if self.view.button(cx, ids!(sign_in_cancel)).clicked(actions) || self.view.button(cx, ids!(reconnect_cancel)).clicked(actions) {
            self.cancel_sign_in(cx);
        }
        if self.view.button(cx, ids!(sign_in_copy)).clicked(actions) || self.view.button(cx, ids!(reconnect_copy)).clicked(actions) {
            self.copy_sign_in_link(cx);
        }
        for action in self.view.widget(cx, ids!(oauth_sheet)).as_oauth_sheet().actions(actions) {
            match action {
                OAuthSheetAction::OpenInBrowser => {
                    let handoff = self.auth.as_ref().and_then(|auth| auth.handoff.clone());
                    if let Some((link, launched)) = handoff {
                        self.view.widget(cx, ids!(oauth_sheet)).as_oauth_sheet().close(cx);
                        self.launch_sign_in_browser(cx, &link, launched);
                    }
                }
                OAuthSheetAction::CopyLink => self.copy_sign_in_link(cx),
                OAuthSheetAction::Cancel => self.cancel_sign_in(cx),
                OAuthSheetAction::None => {}
            }
        }
        let confirm = self.view.modal(cx, ids!(sign_out_modal));
        if self.view.button(cx, ids!(keep_account)).clicked(actions) || confirm.dismissed(actions) {
            confirm.close(cx);
            self.disconnecting = None;
        } else if confirm.is_open() && self.view.button(cx, ids!(delete_and_sign_out)).clicked(actions) {
            confirm.close(cx);
            self.begin_sign_out(cx, true);
        }
        let busy = self.switching.is_some() || self.opening.is_some() || self.restart.is_some() || self.signing_out.is_some();
        let settings = self.view.widget(cx, ids!(mail_settings)).widget_uid();
        for action in actions.filter_widget_actions_cast::<MailSettingsAction>(settings) {
            if !busy || action.is_sign_in_feedback() {
                self.settings_action(cx, action);
            }
        }
        if busy {
            return;
        }
        if self.view.button(cx, ids!(footer_settings)).clicked(actions) {
            self.set_settings(cx, true);
        }
        if self.settings_open { return; }
        self.writer_actions(cx, actions);
        for (index, item) in self.view.portal_list(cx, ids!(folders)).items_with_actions(actions) {
            let Some(row) = self.folder_rows.get(index).cloned() else {
                continue;
            };
            if row.heading {
                if row.template == id!(SheetHeading) && item.button(cx, ids!(smart_new)).clicked(actions) {
                    self.open_form(cx, None);
                    break;
                }
                continue;
            }
            if row.expandable && (item.button(cx, ids!(toggle_closed)).clicked(actions) || item.button(cx, ids!(toggle_open)).clicked(actions)) {
                if !self.collapsed.remove(&row.key) {
                    self.collapsed.insert(row.key);
                }
                self.rebuild_folders();
                self.view.redraw(cx);
                break;
            }
            if item.button(cx, ids!(hit)).clicked(actions) {
                if row.key == "tool:books" {
                    self.open_books(cx);
                } else if row.key == SMART_NEW_KEY {
                    self.open_form(cx, None);
                } else if let Some(id) = row.key.strip_prefix(SMART_KEY_PREFIX) {
                    self.select_smart(cx, id);
                } else {
                    self.open_folder_row(cx, row);
                }
                break;
            }
        }
        self.smart_actions(cx, actions);
        if let Some(id) = self.selected {
            for (i, row) in attachment_rows().iter().enumerate() {
                if !self.view.button(cx, row).clicked(actions) {
                    continue;
                }
                let name = self.selected_message.as_ref().and_then(|m| m.attachments.get(i)).cloned().unwrap_or_default();
                let kind = self.selected_message.as_ref().and_then(|m| m.attachment_refs.get(i)).map(|att| att.mime_type.clone()).unwrap_or_default();
                // A PDF is read here; anything else goes to its own application.
                self.pdf_wanted = is_pdf_attachment(&name, &kind).then_some((id, i));
                self.view.widget(cx, ids!(attachment_status)).set_visible(cx, true);
                self.view.label(cx, ids!(attachment_status)).set_text(cx, &format!("Opening {name}…"));
                self.pending.retain(|r| !matches!(r, Request::Attachment { .. }));
                self.pending.push_back(Request::Attachment { id, index: i });
            }
        }
        if self.view.button(cx, ids!(retry)).clicked(actions) {
            self.restart(cx, false);
        }
        if self.view.button(cx, ids!(reimport)).clicked(actions) {
            self.restart(cx, true);
        }
        if self.view.button(cx, ids!(settings)).clicked(actions) {
            cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles", OpenUrlInPlace::Yes);
        }
        let list = self.view.portal_list(cx, ids!(messages));
        let pressed = list.items_with_actions(actions).into_iter().find_map(|(index, item)| item.button(cx, ids!(hit)).clicked(actions).then_some(index));
        if let Some(index) = pressed {
            if self.drafts_selected() {
                let id = self.draft_shown.get(index).and_then(|row| self.draft_rows.get(*row)).map(|row| row.id.clone());
                if let Some(id) = id {
                    self.open_saved_draft(cx, &id);
                }
            } else if let Some(message) = self.page.hits.get(index).cloned() {
                // A draft being written is saved before the reader takes its place.
                if self.close_writer(cx, false) {
                    self.select(cx, message);
                }
            }
        }
    }
    /// What happens in the writer: its fields, its suggestions, its
    /// toolbar and the assistant's bar.
    fn writer_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.view.button(cx, ids!(next_sender)).clicked(actions) {
            self.cycle_sender(cx);
        }
        // A press on a suggestion comes before the fields' focus changes,
        // so it is never lost to the blur it may cause.
        if let Some(field) = self.ac.target {
            let pressed = field.rows().into_iter().position(|path| self.view.widget(cx, path).button(cx, ids!(ac_hit)).clicked(actions));
            if let Some(index) = pressed {
                self.accept_ac(cx, index);
            }
        }
        for field in [AcField::To, AcField::Cc] {
            let input = self.view.text_input(cx, field.input());
            let focus = |wanted: TextInputAction| {
                actions
                    .filter_widget_actions_cast::<TextInputAction>(input.widget_uid())
                    .any(|action| std::mem::discriminant(&action) == std::mem::discriminant(&wanted))
            };
            if focus(TextInputAction::KeyFocus) && self.ac.target != Some(field) {
                self.ac.target = Some(field);
                self.close_ac(cx);
            }
            if let Some(text) = input.changed(actions) {
                if let Some(draft) = &mut self.active_draft {
                    match field {
                        AcField::To => draft.to = text,
                        AcField::Cc => draft.cc = text,
                    }
                }
                self.touch_draft(cx);
                self.update_ac(cx, field, false);
            }
            if focus(TextInputAction::KeyFocusLost) && self.ac.target == Some(field) {
                self.ac.target = None;
                self.close_ac(cx);
            }
        }
        if let Some(text) = self.view.text_input(cx, ids!(compose_subject)).changed(actions) {
            if let Some(draft) = &mut self.active_draft {
                draft.subject = text;
            }
            self.touch_draft(cx);
        }
        if let Some(text) = self.view.text_input(cx, ids!(compose_body)).changed(actions) {
            if let Some(draft) = &mut self.active_draft {
                draft.body_plain = text;
            }
            self.touch_draft(cx);
        }
        // The assistant.
        if self.view.button(cx, ids!(ai_toggle)).clicked(actions) {
            self.ai_open = !self.ai_open;
            self.show_ai(cx);
            if self.ai_open {
                self.pending_focus = Some(ids!(compose_ai_prompt));
            }
        }
        for (path, action) in [
            (ids!(ai_draft_reply), ComposeAiAction::DraftReply),
            (ids!(ai_polish), ComposeAiAction::Polish),
            (ids!(ai_shorter), ComposeAiAction::Shorter),
            (ids!(ai_formal), ComposeAiAction::MoreFormal),
            (ids!(ai_friendlier), ComposeAiAction::Friendlier),
        ] {
            if self.view.button(cx, path).clicked(actions) {
                self.start_ai(cx, action, false);
            }
        }
        let prompt = self.view.text_input(cx, ids!(compose_ai_prompt));
        let consent = self.view.modal(cx, ids!(ai_lan_modal));
        if consent.dismissed(actions) || self.view.button(cx, ids!(ai_stay_local)).clicked(actions) {
            consent.close(cx);
        } else if consent.is_open() && self.view.button(cx, ids!(ai_lan_once)).clicked(actions) {
            consent.close(cx);
            self.start_ai(cx, ComposeAiAction::Custom(prompt.text()), true);
        } else if self.view.button(cx, ids!(ai_lan)).clicked(actions) {
            consent.open(cx);
        } else if self.view.button(cx, ids!(ai_generate)).clicked(actions) || prompt.returned(actions).is_some() {
            self.start_ai(cx, ComposeAiAction::Custom(prompt.text()), false);
        }
        if self.view.button(cx, ids!(ai_cancel)).clicked(actions) || self.view.button(cx, ids!(ai_discard)).clicked(actions) {
            self.stop_ai(cx);
        }
        if self.view.button(cx, ids!(ai_replace)).clicked(actions) {
            self.apply_ai(cx, ApplyMode::Replace);
        }
        if self.view.button(cx, ids!(ai_insert)).clicked(actions) {
            self.apply_ai(cx, ApplyMode::InsertBelow);
        }
        if self.view.button(cx, ids!(ai_undo)).clicked(actions) {
            self.undo_ai(cx);
        }
    }
    /// Everything that arrives from other threads: taken without waiting.
    fn poll(&mut self, cx: &mut Cx) {
        if self.auth_notice.as_ref().is_some_and(|(notice, at)| matches!(notice, AuthNotice::Success(_)) && at.elapsed() >= SIGNED_IN_SHOWN) {
            self.auth_notice = None;
            self.show_auth_notice(cx);
        }
        self.poll_preferences(cx);
        self.poll_restart(cx);
        self.poll_gmail(cx);
        self.drain(cx);
        self.poll_local(cx);
        self.poll_smart(cx);
        self.poll_pdf(cx);
    }
}

// The AI virtual mailboxes: their scanner's replies, the spreadsheet in the
// list's place with its banner and skip rules, the dialog that makes one,
// and the email or the PDF of a row in the right-hand column.
impl MailboxView {
    fn sheets(&mut self, cx: &mut Cx) -> MpSheetsRef {
        self.view.widget(cx, ids!(virtual_sheets)).as_mp_sheets()
    }
    /// Take an account's scanner and ask it what it has.
    fn install_scanner(&mut self, cx: &mut Cx, worker: AiScanWorker, cache_dir: PathBuf, mailboxes_dir: PathBuf) {
        self.smart = SmartUi::open(worker, cache_dir, mailboxes_dir);
        self.smart.send(AiScanRequest::ListMailboxes);
        self.rebuild_folders();
        self.view.redraw(cx);
    }
    /// Forget the account's virtual mailboxes. The scanner ends once it has
    /// handled what it was sent, a last save included; `smart.gone()` says
    /// when it has let go of its files.
    fn close_smart(&mut self, cx: &mut Cx) {
        if let Some(scanner) = self.detach_smart(cx) {
            self.smart.retired = Some(scanner.retire());
        }
    }
    /// Forget the account's virtual mailboxes and hand their scanner back,
    /// sent everything the view had for it, for the caller to end.
    fn detach_smart(&mut self, cx: &mut Cx) -> Option<AiScanWorker> {
        self.flush_sheet_edits(cx);
        self.view.modal(cx, ids!(smart_modal)).close(cx);
        let was_sheet = self.center == CenterMode::VirtualSheet;
        if was_sheet {
            self.close_inspector(cx);
        }
        let scanner = self.smart.take_worker();
        self.smart = SmartUi::closed(self.smart.retired.take());
        self.center = CenterMode::MessageList;
        if was_sheet {
            self.layout_columns(cx);
        }
        scanner
    }
    /// What the banner says under its figures: the scanner's last word, or
    /// why the scan is where it is.
    fn smart_notice(&self) -> String {
        if !self.smart.notice.is_empty() {
            return self.smart.notice.clone();
        }
        self.smart.summary().map(|mailbox| mailbox.status_detail.trim().to_owned()).unwrap_or_default()
    }
    /// Show a virtual mailbox in the list's place.
    fn select_smart(&mut self, cx: &mut Cx, id: &str) {
        if self.center == CenterMode::VirtualSheet && self.smart.selected.as_deref() == Some(id) {
            return;
        }
        // A draft being written is saved before the spreadsheet takes the window.
        if !self.smart.mailboxes.iter().any(|mailbox| mailbox.config.id == id) || !self.close_writer(cx, false) {
            return;
        }
        self.flush_sheet_edits(cx);
        self.center = CenterMode::VirtualSheet;
        self.close_inspector(cx);
        self.smart.deselect();
        self.smart.selected = Some(id.to_owned());
        self.selected_folder = key_of(id);
        self.smart.send(AiScanRequest::OpenWorkbook { mailbox_id: id.to_owned() });
        self.smart.send(AiScanRequest::LoadRules { mailbox_id: id.to_owned() });
        self.show_smart(cx);
        self.layout_columns(cx);
        self.view.redraw(cx);
    }
    /// Back to the message list. The person's edits are sent to be saved first.
    fn leave_sheet(&mut self, cx: &mut Cx) {
        if self.center != CenterMode::VirtualSheet {
            return;
        }
        self.flush_sheet_edits(cx);
        self.close_inspector(cx);
        self.smart.deselect();
        self.center = CenterMode::MessageList;
        self.show_rhs(cx);
        self.layout_columns(cx);
    }
    /// Show the mailbox or the drafts of a sidebar row, leaving a virtual mailbox for it.
    fn open_folder_row(&mut self, cx: &mut Cx, row: FolderItem) {
        let was_sheet = self.center == CenterMode::VirtualSheet;
        self.leave_sheet(cx);
        self.select_folder(cx, row);
        if was_sheet && !self.drafts_selected() {
            self.show_mail_list(cx);
        }
    }
    /// Put away the email or the PDF beside a spreadsheet. A draft being written stays.
    fn close_inspector(&mut self, cx: &mut Cx) {
        self.smart.inspected = None;
        self.pdf_wanted = None;
        if matches!(self.rhs, RhsMode::Writer { .. }) {
            return;
        }
        self.selected = None;
        self.selected_message = None;
        self.shown_body = None;
        self.rhs = RhsMode::Empty;
        self.show_rhs(cx);
    }
    /// The banner of the shown mailbox: what it is, what its scan does, and
    /// what can be done about it. The spreadsheet is the scanner's to write
    /// while a scan runs, and the person's otherwise.
    fn show_smart(&mut self, cx: &mut Cx) {
        let Some(mailbox) = self.smart.summary().cloned() else { return };
        let (config, progress) = (&mailbox.config, &mailbox.progress);
        let scanning = self.smart.scanning();
        let file = config.xlsx_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        self.view.label(cx, ids!(smart_title)).set_text(cx, &config.name);
        self.view.label(cx, ids!(smart_badge)).set_text(cx, &ai_mailbox_ui::range_badge(config.date_range));
        self.view.label(cx, ids!(smart_file)).set_text(cx, &file);
        self.view.label(cx, ids!(smart_state)).set_text(cx, &ai_mailbox_ui::state_line(mailbox.status, "", self.smart.save_at.is_some()));
        let (word, enabled) = ai_mailbox_ui::run_button(mailbox.status, progress.errors);
        let run = self.view.button(cx, ids!(smart_run));
        run.set_text(cx, word);
        run.set_enabled(cx, enabled);
        self.view.button(cx, ids!(smart_scan_new)).set_enabled(cx, !scanning);
        self.view.button(cx, ids!(smart_edit)).set_enabled(cx, !scanning);
        self.view.button(cx, ids!(smart_delete)).set_text(cx, if self.smart.delete_armed { "Confirm Delete" } else { "Delete" });
        let rules = if self.smart.rules.is_empty() { progress.active_rules as usize } else { self.smart.rules.iter().filter(|rule| rule.state == RuleState::Enabled).count() };
        self.view.button(cx, ids!(smart_rules_btn)).set_text(cx, &format!("Rules ({rules})"));
        self.view.widget(cx, ids!(smart_progress)).as_progress_bar().set_value(cx, ai_mailbox_ui::fraction(progress));
        self.view.label(cx, ids!(smart_stats)).set_text(cx, &ai_mailbox_ui::stats_line(&mailbox));
        let notice = self.smart_notice();
        self.view.widget(cx, ids!(smart_notice)).set_visible(cx, !notice.is_empty());
        self.view.label(cx, ids!(smart_notice)).set_text(cx, &notice);
        // The toolbar names the mailbox where it named the list.
        self.caption_title.clone_from(&config.name);
        let rows = progress.extracted_rows;
        self.caption_counts = format!("AI virtual mailbox · {} {}", grouped(rows as usize), if rows == 1 { "row" } else { "rows" });
        self.update_actions(cx);
        if self.smart.loaded && self.smart.read_only != Some(scanning) {
            self.smart.read_only = Some(scanning);
            self.sheets(cx).set_read_only(cx, scanning);
        }
        self.show_rules(cx);
        // A notice coming or going moves the spreadsheet's share.
        self.layout_columns(cx);
        self.view.redraw(cx);
    }
    /// The skip rules drawer's own lines.
    fn show_rules(&mut self, cx: &mut Cx) {
        self.view.widget(cx, ids!(smart_rules_empty)).set_visible(cx, self.smart.rules.is_empty());
        self.view.button(cx, ids!(smart_rule_field)).set_text(cx, ai_mailbox_ui::rule_field_label(self.smart.rule_field));
        self.view.widget(cx, ids!(smart_rule_error)).set_visible(cx, !self.smart.rule_error.is_empty());
        self.view.label(cx, ids!(smart_rule_error)).set_text(cx, &self.smart.rule_error);
        // A rule for every mailbox needs a mailbox that takes those.
        let shared = self.smart.summary().is_some_and(|mailbox| mailbox.config.use_shared_list_rules);
        self.view.widget(cx, ids!(smart_rule_shared)).set_visible(cx, shared);
    }
    /// Send the person's edits of the shown spreadsheet to be saved, if any wait.
    fn flush_sheet_edits(&mut self, cx: &mut Cx) {
        if self.smart.save_at.take().is_none() {
            return;
        }
        let Some(id) = self.smart.selected.clone() else { return };
        let Some(workbook) = self.sheets(cx).workbook().map(|workbook| SendWorkbook::from_workbook(&workbook)) else { return };
        self.smart.send(AiScanRequest::SaveUserWorkbook { mailbox_id: id, workbook });
        self.show_smart(cx);
    }
    /// The shown spreadsheet with the person's edits, and its file: what
    /// `shutdown` writes itself when the scanner could not be sent it.
    fn sheet_book(&mut self, cx: &mut Cx) -> Option<(PathBuf, MailboxBook)> {
        let mailbox = self.smart.summary().cloned()?;
        let workbook = self.sheets(cx).workbook().map(|workbook| SendWorkbook::from_workbook(&workbook))?;
        Some((mailbox.config.xlsx_path.clone(), MailboxBook::from_user(&mailbox.config, self.smart.links.clone(), workbook)))
    }
    /// The scanner's replies and the save after a pause in the editing.
    /// Nothing here waits.
    fn poll_smart(&mut self, cx: &mut Cx) {
        self.smart.pump();
        if self.smart.save_at.is_some_and(|at| Instant::now() >= at) {
            self.flush_sheet_edits(cx);
        }
        let mut replies = Vec::new();
        if let Some(worker) = &self.smart.worker {
            while let Some(reply) = worker.poll() {
                replies.push(reply);
            }
        }
        if replies.is_empty() {
            return;
        }
        // A scan sends its spreadsheet after every row: only the newest is shown.
        let shown = |reply: &AiScanReply| matches!(reply, AiScanReply::WorkbookUpdated { mailbox_id, .. } if Some(mailbox_id.as_str()) == self.smart.selected.as_deref());
        let newest = replies.iter().rposition(shown);
        for (index, reply) in replies.into_iter().enumerate() {
            if matches!(reply, AiScanReply::WorkbookUpdated { .. }) && Some(index) != newest {
                continue;
            }
            self.on_smart_reply(cx, reply);
        }
    }
    fn on_smart_reply(&mut self, cx: &mut Cx, reply: AiScanReply) {
        match reply {
            AiScanReply::Mailboxes(mailboxes) => {
                let made = mailboxes.iter().find(|new| !self.smart.mailboxes.iter().any(|old| old.config.id == new.config.id)).map(|new| new.config.id.clone());
                self.smart.mailboxes = mailboxes;
                self.rebuild_folders();
                let gone = self.smart.selected.as_ref().is_some_and(|id| !self.smart.mailboxes.iter().any(|mailbox| mailbox.config.id == *id));
                if gone {
                    // The shown mailbox was deleted: the mail it was made from shows again.
                    self.smart.save_at = None;
                    let home = if self.is_gmail() { "inbox" } else { "" };
                    if let Some(row) = self.folder_rows.iter().find(|row| !row.heading && row.key == home).cloned() {
                        self.open_folder_row(cx, row);
                    } else {
                        self.leave_sheet(cx);
                    }
                } else if let Some(id) = made.filter(|_| std::mem::take(&mut self.smart.select_new)) {
                    self.select_smart(cx, &id);
                } else {
                    self.show_smart(cx);
                }
                self.view.redraw(cx);
            }
            AiScanReply::Progress { mailbox_id, status, detail, progress } => {
                let Some(mailbox) = self.smart.mailboxes.iter_mut().find(|mailbox| mailbox.config.id == mailbox_id) else { return };
                let rows_changed = mailbox.progress.extracted_rows != progress.extracted_rows;
                (mailbox.status, mailbox.status_detail, mailbox.progress) = (status, detail, progress);
                if rows_changed {
                    self.rebuild_folders();
                    self.view.redraw(cx);
                }
                if self.smart.selected.as_deref() == Some(mailbox_id.as_str()) {
                    self.show_smart(cx);
                }
            }
            AiScanReply::WorkbookUpdated { mailbox_id, workbook, links, xlsx_path } => {
                // The person's edits are newer than what the scanner read from disk.
                if self.smart.selected.as_deref() != Some(mailbox_id.as_str()) || self.smart.save_at.is_some() {
                    return;
                }
                if let Some(mailbox) = self.smart.mailboxes.iter_mut().find(|mailbox| mailbox.config.id == mailbox_id) {
                    mailbox.config.xlsx_path = xlsx_path;
                }
                let sheets = self.sheets(cx);
                let mut book = workbook.into_workbook();
                if self.smart.loaded {
                    // In place: the tab, the selection and the scroll position stay.
                    if let Some(mut shown) = sheets.workbook_mut() {
                        let active = Some(shown.active).filter(|active| book.sheets.get(*active).is_some_and(|sheet| !sheet.hidden));
                        book.active = active.or_else(|| book.sheets.iter().position(|sheet| !sheet.hidden)).unwrap_or(0);
                        *shown = book;
                    }
                    sheets.notify_workbook_changed(cx);
                } else {
                    sheets.set_embedded_mode(cx, true);
                    sheets.set_workbook(cx, book);
                    self.smart.loaded = true;
                }
                self.smart.links = links;
                self.show_smart(cx);
            }
            AiScanReply::Rules { mailbox_id, rules } => {
                if self.smart.selected.as_deref() == Some(mailbox_id.as_str()) {
                    self.smart.rules = rules.into_iter().filter(|rule| rule.state != RuleState::Dismissed).collect();
                    self.smart.rule_error.clear();
                    self.show_smart(cx);
                }
            }
            AiScanReply::RuleError { mailbox_id, message } => {
                if self.smart.selected.as_deref() == Some(mailbox_id.as_str()) {
                    self.smart.rule_error = message;
                    self.show_rules(cx);
                    self.view.redraw(cx);
                }
            }
            AiScanReply::MessageBody { msg_key, from, to, subject, date_unix, presentation_html, attachments } => {
                let Some(open) = self.smart.inspected.as_mut().filter(|open| open.link.msg_key == msg_key) else { return };
                (open.attachments, open.loaded) = (attachments.clone(), true);
                let summary = Arc::new(MessageSummary {
                    subject,
                    from,
                    to,
                    date: date_unix,
                    attachments: attachments.iter().map(|att| att.name.clone()).collect(),
                    has_attachment: !attachments.is_empty(),
                    body_fetched: true,
                    attachment_refs: attachments,
                    ..Default::default()
                });
                self.selected_message = Some(summary.clone());
                self.show_inspected(cx, &summary);
                let text = if presentation_html.trim().is_empty() { "This message has no text." } else { presentation_html.as_str() };
                self.view.html(cx, ids!(reader.body)).set_text(cx, text);
                self.request_wanted_pdf(cx);
                self.view.redraw(cx);
            }
            AiScanReply::MessageBodyError { msg_key, message } => {
                if self.smart.inspected.as_ref().is_some_and(|open| open.link.msg_key == msg_key) {
                    self.view.html(cx, ids!(reader.body)).set_text(cx, &crate::presentation::plain(&format!("This message could not be read. {message}")));
                    self.view.redraw(cx);
                }
            }
            AiScanReply::AttachmentSaved { msg_key, index, path } => {
                let Some(open) = self.smart.inspected.as_ref().filter(|open| open.link.msg_key == msg_key) else { return };
                let att = open.attachments.get(index).cloned().unwrap_or_default();
                self.view.widget(cx, ids!(attachment_status)).set_visible(cx, true);
                self.view.label(cx, ids!(attachment_status)).set_text(cx, &format!("Saved as {}", path.display()));
                if is_pdf_attachment(&att.name, &att.mime_type) {
                    self.open_pdf(cx, path, &att.name);
                } else {
                    open_attachment(cx, &path);
                }
            }
            AiScanReply::AttachmentError { msg_key, message, .. } => {
                if self.smart.inspected.as_ref().is_some_and(|open| open.link.msg_key == msg_key) {
                    self.view.widget(cx, ids!(attachment_status)).set_visible(cx, true);
                    self.view.label(cx, ids!(attachment_status)).set_text(cx, &message);
                    self.view.redraw(cx);
                }
            }
            AiScanReply::Notice(notice) => {
                log!("mail: AI scanner: {notice}");
                if self.center == CenterMode::VirtualSheet {
                    self.smart.notice = notice;
                    self.show_smart(cx);
                } else {
                    self.status = notice;
                    self.show_status(cx);
                }
            }
            AiScanReply::Matches { .. } => {}
        }
    }

    /// The reader's header for the email of a spreadsheet row.
    fn show_inspected(&mut self, cx: &mut Cx, message: &MessageSummary) {
        self.show_message(cx, message);
        if message.date == 0 {
            // Not read yet: no date is better than a wrong one.
            self.view.label(cx, ids!(reader_date)).set_text(cx, "");
            self.view.label(cx, ids!(reader_date_below)).set_text(cx, "");
        }
        let place = match (self.smart.summary(), &self.smart.inspected) {
            // (a message another window asked for is of no row)
            (Some(mailbox), Some(open)) if open.link.row_1based > 0 => format!("{} · row {}", mailbox.config.name, open.link.row_1based),
            _ => String::new(),
        };
        self.view.label(cx, ids!(mailbox)).set_text(cx, &place);
        self.update_actions(cx);
    }
    /// Read the email of a spreadsheet row in the right-hand column.
    /// `want_pdf` names an attachment to show in its place once it is here.
    fn inspect_email(&mut self, cx: &mut Cx, link: &MailRowLink, want_pdf: Option<(String, String)>) {
        // A draft being written is saved before the reader takes its place.
        if !self.close_writer(cx, false) {
            return;
        }
        if let Some(open) = self.smart.inspected.as_mut().filter(|open| open.link.msg_key == link.msg_key && open.loaded) {
            // Read already: the reader shows it again.
            (open.link, open.want_pdf) = (link.clone(), want_pdf);
            self.rhs = RhsMode::Reader;
            self.show_rhs(cx);
            self.request_wanted_pdf(cx);
            return;
        }
        let summary = Arc::new(MessageSummary {
            subject: link.email_subject.clone(),
            attachments: Some(link.attachment_name.clone()).filter(|name| !name.is_empty()).into_iter().collect(),
            ..Default::default()
        });
        self.smart.inspected = Some(Inspected { link: link.clone(), attachments: Vec::new(), loaded: false, want_pdf });
        self.selected = None;
        self.selected_message = Some(summary.clone());
        self.shown_body = None;
        self.clear_rich_body(cx);
        let parts: [&[LiveId]; 4] = [ids!(subject), ids!(from), ids!(to), ids!(reader.body)];
        for path in parts {
            if let Some(mut html) = self.view.html(cx, path).borrow_mut() {
                html.text_flow.clear_selection();
            }
        }
        self.rhs = RhsMode::Reader;
        self.show_rhs(cx);
        self.view.view(cx, ids!(reader)).set_scroll_pos(cx, dvec2(0.0, 0.0));
        self.show_inspected(cx, &summary);
        self.view.widget(cx, ids!(attachment_status)).set_visible(cx, false);
        self.view.html(cx, ids!(reader.body)).set_text(cx, "Loading message…");
        self.smart.send(AiScanRequest::ReadMessage { msg_key: link.msg_key.clone() });
        self.view.redraw(cx);
    }
    /// Ask for the attachment the row's click was for, once its message is read.
    fn request_wanted_pdf(&mut self, cx: &mut Cx) {
        let Some(open) = self.smart.inspected.as_mut().filter(|open| open.loaded) else { return };
        let Some((id, name)) = open.want_pdf.take() else { return };
        let found = attachment_index(&open.attachments, &id, &name).map(|index| (open.link.msg_key.clone(), open.attachments[index].clone(), index));
        self.view.widget(cx, ids!(attachment_status)).set_visible(cx, true);
        match found {
            Some((msg_key, att, index)) => {
                self.view.label(cx, ids!(attachment_status)).set_text(cx, &format!("Opening {}…", att.name));
                self.smart.send(AiScanRequest::OpenAttachment { msg_key, att, index });
            }
            None => self.view.label(cx, ids!(attachment_status)).set_text(cx, "This message no longer has that attachment."),
        }
    }
    /// A press on a cell of the spreadsheet.
    fn sheet_clicked(&mut self, cx: &mut Cx, click: RowClick) {
        match click {
            // Any cell stands for its row's email where the email has room
            // beside the spreadsheet; where it would take the spreadsheet's
            // place, only the Email cell does, so cells can still be edited.
            RowClick::Row(link) => {
                let avail = self.columns.0.max(1.0);
                let width = if self.window.0 > 0.0 { self.window.0 } else { START_WINDOW.0 };
                if width - avail - 1.0 >= SHEET_MIN_W + 1.0 + INSPECTOR_W.0 {
                    self.set_settings(cx, false);
        self.inspect_email(cx, &link, None);
                }
            }
            RowClick::Email(link) => self.inspect_email(cx, &link, None),
            RowClick::Attachment(link) => match cached_pdf(&link, &self.smart.cache_dir) {
                // The scanner kept the file: it shows at once.
                Some(path) => {
                    if !self.close_writer(cx, false) {
                        return;
                    }
                    if !self.smart.inspected.as_ref().is_some_and(|open| open.link.msg_key == link.msg_key) {
                        self.smart.inspected = Some(Inspected { link: link.clone(), attachments: Vec::new(), loaded: false, want_pdf: None });
                        self.selected = None;
                        self.selected_message = None;
                        self.shown_body = None;
                    }
                    self.open_pdf(cx, path, &link.attachment_name);
                }
                None => self.inspect_email(cx, &link, Some((link.attachment_id.clone(), link.attachment_name.clone()))),
            },
        }
    }

    /// Show a PDF in the reader's place. Its pages are parsed on the pool
    /// and arrive through `poll_pdf`.
    fn open_pdf(&mut self, cx: &mut Cx, path: PathBuf, name: &str) {
        let name = Some(name).filter(|name| !name.is_empty()).map(str::to_owned).or_else(|| path.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_default();
        self.pdf.open(cx, path, &name);
        self.pdf_first = 0;
        let viewer = self.view.widget(cx, ids!(pdf_viewer));
        viewer.as_pdf_view().begin_load(cx, 0);
        viewer.portal_list(cx, ids!(list)).set_first_id_and_scroll(0, 0.0);
        self.rhs = RhsMode::InlinePdfViewer;
        self.show_rhs(cx);
        self.show_pdf(cx);
    }
    /// The pane's width, as the last layout gave it.
    fn pdf_pane_width(&self) -> f64 {
        self.frame.map_or(0.0, |frame| frame.reader).max(INSPECTOR_W.0 * 0.5)
    }
    fn pdf_first_visible(&mut self, cx: &mut Cx) -> usize {
        self.view.widget(cx, ids!(pdf_viewer)).portal_list(cx, ids!(list)).first_id()
    }
    /// The PDF pane's bar and zoom for the document as it is now.
    fn show_pdf(&mut self, cx: &mut Cx) {
        if self.rhs != RhsMode::InlinePdfViewer {
            return;
        }
        self.pdf_first = self.pdf_first_visible(cx);
        let zoom = self.pdf.zoom_for(self.pdf_pane_width());
        self.view.widget(cx, ids!(pdf_viewer)).as_pdf_view().set_zoom(cx, zoom);
        self.view.label(cx, ids!(pdf_name)).set_text(cx, &self.pdf.name);
        let pages = self.pdf.page_label(self.pdf_first);
        let pages = if pages.is_empty() { String::new() } else { format!("{pages} · {:.0}%", zoom * 100.0) };
        self.view.label(cx, ids!(pdf_pages)).set_text(cx, &pages);
        let status = match &self.pdf.error {
            Some(error) => error.clone(),
            None if self.pdf.page_count == 0 && !self.pdf.done => "Opening the PDF…".to_owned(),
            None => String::new(),
        };
        self.view.widget(cx, ids!(pdf_status)).set_visible(cx, !status.is_empty());
        self.view.label(cx, ids!(pdf_status)).set_text(cx, &status);
        self.view.widget(cx, ids!(pdf_viewer)).set_visible(cx, self.pdf.error.is_none());
        self.view.redraw(cx);
    }
    /// The pages the pool has parsed since the last look.
    fn poll_pdf(&mut self, cx: &mut Cx) {
        let events = self.pdf.poll();
        if events.is_empty() {
            return;
        }
        let viewer = self.view.widget(cx, ids!(pdf_viewer)).as_pdf_view();
        for event in events {
            match event {
                PdfLoadEvent::Opened { page_count } => viewer.begin_load(cx, page_count),
                PdfLoadEvent::Pages(pages) => viewer.append_pages(cx, pages),
                PdfLoadEvent::Done | PdfLoadEvent::Failed(_) => {}
            }
        }
        self.show_pdf(cx);
    }
    /// Back to Email: the message the PDF came with, in the reader.
    fn pdf_back(&mut self, cx: &mut Cx) {
        if let Some(link) = self.smart.inspected.as_ref().map(|open| open.link.clone()) {
            self.set_settings(cx, false);
        self.inspect_email(cx, &link, None);
        } else {
            self.rhs = if self.selected_message.is_some() { RhsMode::Reader } else { RhsMode::Empty };
            self.show_rhs(cx);
        }
    }

    /// One of a few choices: its word, and whether it is the one taken.
    fn set_choice(&mut self, cx: &mut Cx, path: &[LiveId], text: Option<&str>, on: bool) {
        let choice = self.view.widget(cx, path);
        for (part, shown) in [(ids!(pick), !on), (ids!(picked), on)] {
            if let Some(text) = text {
                choice.button(cx, part).set_text(cx, text);
            }
            choice.widget(cx, part).set_visible(cx, shown);
        }
    }
    fn choice_clicked(&self, cx: &mut Cx, path: &[LiveId], actions: &Actions) -> bool {
        let choice = self.view.widget(cx, path);
        choice.button(cx, ids!(pick)).clicked(actions) || choice.button(cx, ids!(picked)).clicked(actions)
    }
    /// Open the dialog: for a new mailbox, or (`edit`) to change the shown one.
    fn open_form(&mut self, cx: &mut Cx, edit: Option<&str>) {
        if self.smart.worker.is_none() {
            return;
        }
        let today = makepad_civil_time::local_now().day_number();
        let form = match edit.and_then(|id| self.smart.mailboxes.iter().find(|mailbox| mailbox.config.id == id)) {
            Some(mailbox) => SmartForm::edit(&mailbox.config, today),
            None => SmartForm::new(today),
        };
        self.smart.form = Some(form);
        self.view.label(cx, ids!(smart_form_error)).set_text(cx, "");
        self.show_form(cx);
        self.view.view(cx, ids!(smart_form)).set_scroll_pos(cx, dvec2(0.0, 0.0));
        self.view.modal(cx, ids!(smart_modal)).open(cx);
    }
    /// The dialog's fields and choices for the form as it is. A field is
    /// written only where the form holds other text than it shows, so the
    /// one being typed in keeps its caret.
    fn show_form(&mut self, cx: &mut Cx) {
        let Some(form) = self.smart.form.clone() else { return };
        let editing = form.editing.is_some();
        self.view.label(cx, ids!(smart_modal_title)).set_text(cx, if editing { "Edit AI Virtual Mailbox" } else { "New AI Virtual Mailbox" });
        self.view.button(cx, ids!(smart_create)).set_text(cx, if editing { "Save Changes" } else { "Create & Start Scan" });
        for (id, path) in QueryTemplateId::ALL.iter().zip(template_choices()) {
            self.set_choice(cx, path, Some(id.template().label), form.template == *id);
        }
        self.view.label(cx, ids!(smart_columns)).set_text(cx, &form.columns_preview());
        for (path, text) in [
            (ids!(smart_name), &form.name),
            (ids!(smart_prompt), &form.prompt),
            (ids!(smart_date_input), &form.date_text),
            (ids!(smart_date_from), &form.from),
            (ids!(smart_date_to), &form.to),
            (ids!(smart_system_prompt), &form.system_prompt),
        ] {
            let field = self.view.text_input(cx, path);
            if field.text() != *text {
                field.set_text(cx, text);
            }
        }
        for (year, path) in form.year_choices().into_iter().zip(year_choices()) {
            self.set_choice(cx, path, Some(&year.to_string()), form.preset == DateRangePreset::Year(year));
        }
        self.set_choice(cx, ids!(smart_all_time), None, form.preset == DateRangePreset::AllTime);
        self.set_choice(cx, ids!(smart_last90), None, form.preset == DateRangePreset::Last90Days);
        self.set_choice(cx, ids!(smart_custom), None, form.preset == DateRangePreset::Custom);
        self.set_choice(cx, ids!(smart_scope_inbox), None, form.scope == ScanScope::Inbox);
        self.set_choice(cx, ids!(smart_scope_all), None, form.scope == ScanScope::AllMail);
        for (path, on) in [(ids!(smart_shared_rules), form.shared_rules), (ids!(smart_parallel), form.parallel_gpus)] {
            let check = self.view.check_box(cx, path);
            if check.active(cx) != on {
                check.set_active(cx, on, Animate::No);
            }
        }
        let file = match form.editing.as_ref().and_then(|id| self.smart.mailboxes.iter().find(|mailbox| mailbox.config.id == *id)) {
            Some(mailbox) => format!("Kept as {}", mailbox.config.xlsx_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()),
            None => {
                let taken: Vec<PathBuf> = self.smart.mailboxes.iter().map(|mailbox| mailbox.config.xlsx_path.clone()).collect();
                format!("Saved as {}", form.file_preview(&self.smart.mailboxes_dir, &taken))
            }
        };
        self.view.label(cx, ids!(smart_file_preview)).set_text(cx, &file);
        let range_error = form.range.as_ref().err().cloned();
        self.view.label(cx, ids!(smart_date_preview)).set_text(cx, &form.range_preview());
        self.view.widget(cx, ids!(smart_date_error)).set_visible(cx, range_error.is_some());
        self.view.label(cx, ids!(smart_date_error)).set_text(cx, range_error.as_deref().unwrap_or(""));
        self.view.button(cx, ids!(smart_reset_prompt)).set_enabled(cx, form.system_prompt_edited());
        // The range says its own problem beside its fields.
        let problem = form.problem().filter(|_| range_error.is_none());
        self.view.label(cx, ids!(smart_form_error)).set_text(cx, problem.as_deref().unwrap_or(""));
        self.view.button(cx, ids!(smart_create)).set_enabled(cx, form.problem().is_none());
        self.view.redraw(cx);
    }
    fn close_form(&mut self, cx: &mut Cx) {
        self.smart.form = None;
        self.view.modal(cx, ids!(smart_modal)).close(cx);
        self.view.redraw(cx);
    }
    /// Create & Start Scan, or Save Changes. A form with a problem stays open and says it.
    fn submit_form(&mut self, cx: &mut Cx) {
        let Some(form) = self.smart.form.clone() else { return };
        let spec = match form.spec() {
            Ok(spec) => spec,
            Err(problem) => {
                self.view.label(cx, ids!(smart_form_error)).set_text(cx, &problem);
                self.view.redraw(cx);
                return;
            }
        };
        match form.editing {
            Some(id) => {
                self.flush_sheet_edits(cx);
                self.smart.send(AiScanRequest::UpdateMailbox { id: id.clone(), spec });
                // Its name and definition are in the spreadsheet too.
                self.smart.send(AiScanRequest::OpenWorkbook { mailbox_id: id });
            }
            None => {
                // The new mailbox shows as soon as the scanner lists it.
                self.smart.select_new = true;
                self.smart.send(AiScanRequest::CreateMailbox { spec, start_immediately: true });
            }
        }
        self.close_form(cx);
    }
    /// What happens in the dialog.
    fn form_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.smart.form.is_none() {
            return;
        }
        let clicked = |view: &mut Self, cx: &mut Cx, path: &[LiveId]| view.view.button(cx, path).clicked(actions);
        if self.view.modal(cx, ids!(smart_modal)).dismissed(actions) || clicked(self, cx, ids!(smart_cancel)) || clicked(self, cx, ids!(smart_cancel_x)) {
            self.close_form(cx);
            return;
        }
        let template = QueryTemplateId::ALL.iter().zip(template_choices()).find(|(_, path)| self.choice_clicked(cx, path, actions)).map(|(id, _)| *id);
        let years = self.smart.form.as_ref().map(|form| form.year_choices()).unwrap_or_default();
        let mut preset = years.into_iter().zip(year_choices()).find(|(_, path)| self.choice_clicked(cx, path, actions)).map(|(year, _)| DateRangePreset::Year(year));
        for (path, choice) in [(ids!(smart_all_time), DateRangePreset::AllTime), (ids!(smart_last90), DateRangePreset::Last90Days), (ids!(smart_custom), DateRangePreset::Custom)] {
            if self.choice_clicked(cx, path, actions) {
                preset = Some(choice);
            }
        }
        let mut scope = None;
        for (path, choice) in [(ids!(smart_scope_inbox), ScanScope::Inbox), (ids!(smart_scope_all), ScanScope::AllMail)] {
            if self.choice_clicked(cx, path, actions) {
                scope = Some(choice);
            }
        }
        let typed = |view: &mut Self, cx: &mut Cx, path: &[LiveId]| view.view.text_input(cx, path).changed(actions);
        let (name, prompt, date_text) = (typed(self, cx, ids!(smart_name)), typed(self, cx, ids!(smart_prompt)), typed(self, cx, ids!(smart_date_input)));
        let (from, to, system_prompt) = (typed(self, cx, ids!(smart_date_from)), typed(self, cx, ids!(smart_date_to)), typed(self, cx, ids!(smart_system_prompt)));
        let shared_rules = self.view.check_box(cx, ids!(smart_shared_rules)).changed(actions);
        let parallel = self.view.check_box(cx, ids!(smart_parallel)).changed(actions);
        let reset = clicked(self, cx, ids!(smart_reset_prompt));
        let submit = clicked(self, cx, ids!(smart_create)) || self.view.text_input(cx, ids!(smart_name)).returned(actions).is_some();
        let Some(form) = self.smart.form.as_mut() else { return };
        let before = form.clone();
        if let Some(template) = template {
            form.pick_template(template);
        }
        if let Some(text) = name {
            form.set_name(&text);
        }
        if let Some(text) = prompt {
            form.set_prompt(&text);
        }
        if let Some(preset) = preset {
            form.pick_preset(preset);
        }
        if let Some(text) = date_text {
            form.set_date_text(&text);
        }
        if from.is_some() || to.is_some() {
            let (from, to) = (from.unwrap_or_else(|| form.from.clone()), to.unwrap_or_else(|| form.to.clone()));
            form.set_bounds(&from, &to);
        }
        if let Some(scope) = scope {
            form.scope = scope;
        }
        if let Some(on) = shared_rules {
            form.shared_rules = on;
        }
        if let Some(on) = parallel {
            form.parallel_gpus = on;
        }
        if let Some(text) = system_prompt {
            form.system_prompt = text;
        }
        if reset {
            form.reset_system_prompt();
        }
        if *form != before {
            self.show_form(cx);
        }
        if submit {
            self.submit_form(cx);
        }
    }

    /// What happens in a virtual mailbox: its banner, its rules, its
    /// spreadsheet, the dialog, and the PDF pane.
    fn smart_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        self.form_actions(cx, actions);
        let clicked = |view: &mut Self, cx: &mut Cx, path: &[LiveId]| view.view.button(cx, path).clicked(actions);
        // The PDF pane serves the reader's attachments too.
        if clicked(self, cx, ids!(pdf_back)) {
            self.pdf_back(cx);
        }
        let width = self.pdf_pane_width();
        for (path, steps) in [(ids!(pdf_zoom_in), 1), (ids!(pdf_zoom_out), -1)] {
            if clicked(self, cx, path) {
                self.pdf.step_zoom(steps, width);
                self.show_pdf(cx);
            }
        }
        if clicked(self, cx, ids!(pdf_zoom_reset)) {
            self.pdf.set_actual_size();
            self.show_pdf(cx);
        }
        if clicked(self, cx, ids!(pdf_zoom_fit)) {
            self.pdf.fit = true;
            self.show_pdf(cx);
        }
        if clicked(self, cx, ids!(pdf_open)) {
            if let Some(path) = self.pdf.path.clone() {
                open_attachment(cx, &path);
            }
        }
        if clicked(self, cx, ids!(pdf_copy)) {
            if let Some(path) = &self.pdf.path {
                cx.copy_to_clipboard(&path.to_string_lossy());
            }
        }
        // The attachments of a row's email come from the scanner's own cache.
        if let Some(msg_key) = self.smart.inspected.as_ref().map(|open| open.link.msg_key.clone()) {
            for (index, row) in attachment_rows().iter().enumerate() {
                if !clicked(self, cx, row) {
                    continue;
                }
                let att = self.smart.inspected.as_ref().and_then(|open| open.attachments.get(index)).cloned();
                self.view.widget(cx, ids!(attachment_status)).set_visible(cx, true);
                match att {
                    Some(att) => {
                        self.view.label(cx, ids!(attachment_status)).set_text(cx, &format!("Opening {}…", att.name));
                        self.smart.send(AiScanRequest::OpenAttachment { msg_key: msg_key.clone(), att, index });
                    }
                    None => self.view.label(cx, ids!(attachment_status)).set_text(cx, "The message is still loading."),
                }
            }
        }
        let Some(id) = self.smart.selected.clone().filter(|_| self.center == CenterMode::VirtualSheet) else { return };
        let Some(mailbox) = self.smart.summary().cloned() else { return };
        // The spreadsheet: a press on a row, or an edit to save after a pause.
        let sheets = self.sheets(cx);
        for action in sheets.actions(actions) {
            match action {
                MpSheetsAction::CellClicked { sheet, pos, .. } => {
                    let click = sheets.workbook().and_then(|workbook| resolve_click(&workbook, &self.smart.links, &sheet, pos));
                    if let Some(click) = click {
                        self.sheet_clicked(cx, click);
                    }
                }
                MpSheetsAction::WorkbookModified => {
                    if !self.smart.scanning() {
                        self.smart.save_at = Some(Instant::now() + Duration::from_millis(SAVE_DEBOUNCE_MS));
                        self.show_smart(cx);
                    }
                }
                MpSheetsAction::None => {}
            }
        }
        // The banner.
        let mut disarm = self.smart.delete_armed;
        if clicked(self, cx, ids!(smart_run)) {
            self.smart.notice.clear();
            if self.smart.scanning() {
                self.smart.send(AiScanRequest::Pause { mailbox_id: id.clone() });
            } else if ai_mailbox_ui::run_button(mailbox.status, mailbox.progress.errors).1 {
                // What was typed is in the file before the scanner writes to it.
                self.flush_sheet_edits(cx);
                self.smart.send(AiScanRequest::StartOrContinue { mailbox_id: id.clone() });
            }
        }
        if clicked(self, cx, ids!(smart_scan_new)) && !self.smart.scanning() {
            self.smart.notice.clear();
            self.flush_sheet_edits(cx);
            self.smart.send(AiScanRequest::ScanNew { mailbox_id: id.clone() });
        }
        if clicked(self, cx, ids!(smart_rules_btn)) {
            self.smart.rules_open = !self.smart.rules_open;
            if self.smart.rules_open {
                self.smart.send(AiScanRequest::LoadRules { mailbox_id: id.clone() });
            }
            self.show_smart(cx);
        }
        if clicked(self, cx, ids!(smart_copy_path)) {
            cx.copy_to_clipboard(&mailbox.config.xlsx_path.to_string_lossy());
        }
        if clicked(self, cx, ids!(smart_reveal)) {
            if let Some(dir) = mailbox.config.xlsx_path.parent() {
                open_folder(cx, dir);
            }
        }
        if clicked(self, cx, ids!(smart_edit)) && !self.smart.scanning() {
            self.open_form(cx, Some(&id));
        }
        if clicked(self, cx, ids!(smart_delete)) {
            if self.smart.delete_armed {
                // The mailbox goes; the spreadsheet it wrote is the person's and stays.
                self.smart.save_at = None;
                self.smart.send(AiScanRequest::DeleteMailbox { id: id.clone() });
                self.status = format!("{} stays in the mailboxes folder.", mailbox.config.xlsx_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
                self.show_status(cx);
            } else {
                self.smart.delete_armed = true;
                disarm = false;
                self.show_smart(cx);
            }
        }
        // Any other action takes the question back.
        if disarm && actions.iter().any(|action| action.as_widget_action().is_some_and(|action| matches!(action.cast::<ButtonAction>(), ButtonAction::Clicked(_)))) {
            self.smart.delete_armed = false;
            self.show_smart(cx);
        }
        // The skip rules.
        if clicked(self, cx, ids!(smart_rules_close)) {
            self.smart.rules_open = false;
            self.show_smart(cx);
        }
        if clicked(self, cx, ids!(smart_rule_field)) {
            self.smart.rule_field = ai_mailbox_ui::next_rule_field(self.smart.rule_field);
            self.show_rules(cx);
            self.view.redraw(cx);
        }
        let pattern = self.view.text_input(cx, ids!(smart_rule_pattern));
        if clicked(self, cx, ids!(smart_rule_add)) || pattern.returned(actions).is_some() {
            let text = pattern.text().trim().to_owned();
            if text.is_empty() {
                self.smart.rule_error = "Type what the mail to skip has in that field.".into();
            } else {
                let shared = mailbox.config.use_shared_list_rules && self.view.check_box(cx, ids!(smart_rule_shared)).active(cx);
                let scope = if shared { RuleScope::SharedList } else { RuleScope::Mailbox };
                self.smart.rule_error.clear();
                self.smart.send(AiScanRequest::AddManualRule { mailbox_id: id.clone(), scope, field: self.smart.rule_field, pattern: text, reason: String::new() });
                pattern.set_text(cx, "");
            }
            self.show_rules(cx);
            self.view.redraw(cx);
        }
        for (index, item) in self.view.portal_list(cx, ids!(smart_rules)).items_with_actions(actions) {
            if let Some(enabled) = item.check_box(cx, ids!(rule_toggle)).changed(actions) {
                self.change_rule(cx, index, Some(enabled));
            }
            if item.button(cx, ids!(rule_delete)).clicked(actions) {
                self.change_rule(cx, index, None);
            }
        }
    }
    /// Turn the drawer's `index`-th rule on or off, or (`None`) delete it.
    /// The mail it skipped is scanned again when the drawer's box says so.
    fn change_rule(&mut self, cx: &mut Cx, index: usize, enabled: Option<bool>) {
        let (Some(mailbox_id), Some(rule_id)) = (self.smart.selected.clone(), self.smart.rules.get(index).map(|rule| rule.id.clone())) else { return };
        let rescan_skipped = self.view.check_box(cx, ids!(smart_rule_rescan)).active(cx);
        self.smart.send(match enabled {
            Some(enabled) => AiScanRequest::SetRuleEnabled { mailbox_id, rule_id, enabled, rescan_skipped },
            None => AiScanRequest::DeleteRule { mailbox_id, rule_id, rescan_skipped },
        });
    }
}

/// The dialog's template choices, in `QueryTemplateId::ALL`'s order.
fn template_choices() -> [&'static [LiveId]; 5] {
    [ids!(smart_tpl0), ids!(smart_tpl1), ids!(smart_tpl2), ids!(smart_tpl3), ids!(smart_tpl4)]
}
/// Its year choices, the current year first.
fn year_choices() -> [&'static [LiveId]; 5] {
    [ids!(smart_year0), ids!(smart_year1), ids!(smart_year2), ids!(smart_year3), ids!(smart_year4)]
}

impl Widget for MailboxView {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if !self.started {
            return;
        }
        self.poll(cx);
        self.apply_focus(cx);
        if let Event::KeyDown(key) = event {
            let primary = key.modifiers.is_edit_primary();
            if self.screen == Screen::Mailbox && self.auth.is_none() && !self.view.modal(cx, ids!(sign_out_modal)).is_open()
                && !self.view.modal(cx, ids!(smart_modal)).is_open() && !self.view.modal(cx, ids!(ai_lan_modal)).is_open()
            {
                if key.key_code == KeyCode::Escape && self.help_open {
                    self.caption_action(cx, MailCaptionAction::ToggleTips);
                    return;
                }
                if key.key_code == KeyCode::Escape && self.settings_open {
                    self.set_settings(cx, false);
                    return;
                }
                if primary && !key.modifiers.alt {
                    let scale = self.preferences.text_scale;
                    let next = match key.key_code {
                        KeyCode::Equals | KeyCode::NumpadAdd => Some(scale.larger()),
                        KeyCode::Minus | KeyCode::NumpadSubtract => Some(scale.smaller()),
                        KeyCode::Key0 => Some(TextScale::Default),
                        _ => None,
                    };
                    if let Some(next) = next {
                        self.settings_action(cx, MailSettingsAction::TextScale(next));
                        return;
                    }
                }
                if !self.settings_open && ((key.key_code == KeyCode::KeyF && primary)
                    || (key.key_code == KeyCode::Slash && !cx.text_input_has_focus() && !key.modifiers.shift && !primary))
                {
                    if let Some(mut bar) = self.caption.borrow_mut::<MailCaptionBar>() {
                        bar.focus_search(cx);
                    }
                    return;
                }
            }
            // A new message, with the platform's own command key: Control+N
            // moves the caret in a text field on a Mac.
            if !self.settings_open && key.key_code == KeyCode::KeyN && key.modifiers.is_edit_primary() && !key.modifiers.shift && !key.modifiers.alt && self.can_write() {
                self.write_new(cx);
                return;
            }
            // The suggestions take their keys before the field under them does.
            if !self.settings_open && self.writer_key(cx, key.key_code, &key.modifiers) {
                return;
            }
        }
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            self.actions(cx, actions);
        }
        // The page the PDF pane names follows its scrolling.
        if self.rhs == RhsMode::InlinePdfViewer && self.pdf_first_visible(cx) != self.pdf_first {
            self.show_pdf(cx);
        }
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.started {
            self.start(cx);
        }
        let size = cx.turtle().inner_size();
        if size.x.is_finite() && size.x > 0.0 {
            self.window = (size.x, if size.y.is_finite() && size.y > 0.0 { size.y } else { START_WINDOW.1 });
            self.layout_columns(cx);
        }
        let rules_uid = self.view.portal_list(cx, ids!(smart_rules)).widget_uid();
        let messages_uid = self.view.portal_list(cx, ids!(messages)).widget_uid();
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            let uid = step.widget_uid();
            let is_folders = uid == self.view.portal_list(cx, ids!(folders)).widget_uid();
            if let Some(mut list) = step.as_portal_list().borrow_mut() {
                if uid == rules_uid {
                    list.set_item_range(cx, 0, self.smart.rules.len());
                    while let Some(index) = list.next_visible_item(cx) {
                        let Some(rule) = self.smart.rules.get(index) else {
                            continue;
                        };
                        let item = list.item(cx, index, id!(SkipRule));
                        let (pattern, detail, samples) = rule_lines(rule);
                        let toggle = item.check_box(cx, ids!(rule_toggle));
                        if toggle.active(cx) != (rule.state == RuleState::Enabled) {
                            toggle.set_active(cx, rule.state == RuleState::Enabled, Animate::No);
                        }
                        item.label(cx, ids!(rule_pattern)).set_text(cx, &pattern);
                        item.label(cx, ids!(rule_detail)).set_text(cx, &detail);
                        item.label(cx, ids!(rule_samples)).set_text(cx, &samples);
                        item.widget(cx, ids!(rule_samples)).set_visible(cx, !samples.is_empty());
                        item.draw_all(cx, &mut Scope::empty());
                    }
                    continue;
                }
                if !is_folders && uid != messages_uid {
                    // A list of a part that draws itself.
                    continue;
                }
                if is_folders {
                    list.set_item_range(cx, 0, self.folder_rows.len());
                    while let Some(index) = list.next_visible_item(cx) {
                        let Some(row) = self.folder_rows.get(index) else {
                            continue;
                        };
                        let item = list.item(cx, index, row.template);
                        // A narrow sidebar keeps the heading and its button apart.
                        let (roomy, wide) = (self.columns.0 >= 190.0, self.columns.0 >= 216.0);
                        let name = if row.template == id!(SheetHeading) {
                            if wide { "AI MAILBOXES" } else { "AI MAIL" }
                        } else { row.name.as_str() };
                        item.label(cx, ids!(name)).set_text(cx, name);
                        if row.template == id!(SheetHeading) {
                            item.button(cx, ids!(smart_new)).set_text(cx, if roomy { "+ New" } else { "+" });
                        }
                        if !row.heading {
                            let count = if row.count == 0 { String::new() } else { grouped(row.count) };
                            let badge = row.key == "inbox" && self.is_gmail();
                            item.label(cx, ids!(count)).set_text(cx, if badge { "" } else { &count });
                            item.widget(cx, ids!(unread_badge)).set_visible(cx, badge && row.count > 0);
                            if badge { item.label(cx, ids!(unread_number)).set_text(cx, &count); }
                            let color = row.key.strip_prefix("account:").and_then(|email| self.accounts.accounts.iter().position(|a| a.email == email))
                                .or_else(|| (self.is_gmail() && row.filter.starts_with("folder:")).then_some(index));
                            item.widget(cx, ids!(glyph)).set_visible(cx, color.is_none());
                            item.widget(cx, ids!(color_slot)).set_visible(cx, color.is_some());
                            if let Some(index) = color { tint_dot(cx, &item, ids!(swatch), index); }
                            item.widget(cx, ids!(selected_bg)).set_visible(cx, row.key == self.selected_folder);
                            if let Some(mut view) = item.view(cx, ids!(contents)).borrow_mut() {
                                view.layout.padding.left = 6.0 + row.depth as f64 * 14.0;
                            }
                            let sub_inbox = row.key.starts_with("account:");
                            item.widget(cx, ids!(disclosure)).set_visible(cx, !sub_inbox);
                            let collapsed = self.collapsed.contains(&row.key);
                            item.widget(cx, ids!(toggle_closed)).set_visible(cx, row.expandable && collapsed);
                            item.widget(cx, ids!(toggle_open)).set_visible(cx, row.expandable && !collapsed);
                        }
                        item.draw_all(cx, &mut Scope::empty());
                    }
                    continue;
                }
                let now = now_secs();
                if self.drafts_selected() {
                    list.set_item_range(cx, 0, self.draft_shown.len());
                    while let Some(index) = list.next_visible_item(cx) {
                        let Some(row) = self.draft_shown.get(index).and_then(|row| self.draft_rows.get(*row)) else {
                            continue;
                        };
                        let item = list.item(cx, index, id!(Draft));
                        style_row(cx, &item, self.preferences.text_scale, true);
                        let (no_recipient, no_subject) = (row.to_raw.trim().is_empty(), row.subject_display == "(No subject)");
                        item.label(cx, ids!(recipient)).set_text(cx, &row.recipient_display);
                        item.widget(cx, ids!(recipient)).set_visible(cx, !no_recipient);
                        item.widget(cx, ids!(recipient_none)).set_visible(cx, no_recipient);
                        item.label(cx, ids!(subject)).set_text(cx, &row.subject_display);
                        item.widget(cx, ids!(subject)).set_visible(cx, !no_subject);
                        item.widget(cx, ids!(subject_none)).set_visible(cx, no_subject);
                        let kind = match row.kind {
                            DraftKind::New => "",
                            DraftKind::Reply | DraftKind::ReplyAll => "Reply",
                            DraftKind::Forward => "Fwd",
                        };
                        item.label(cx, ids!(kind)).set_text(cx, kind);
                        item.label(cx, ids!(snippet)).set_text(cx, &row.snippet);
                        item.label(cx, ids!(date)).set_text(cx, &list_date(row.updated_at_unix, now));
                        item.widget(cx, ids!(sel)).set_visible(cx, matches!(&self.rhs, RhsMode::Writer { draft_id } if *draft_id == row.id));
                        item.draw_all(cx, &mut Scope::empty());
                    }
                    continue;
                }
                list.set_item_range(cx, 0, self.page.hits.len());
                let gmail = self.is_gmail();
                while let Some(index) = list.next_visible_item(cx) {
                    let Some(message) = self.page.hits.get(index) else {
                        continue;
                    };
                    // Apple Mail's rows carry no read state: one weight.
                    let template = match (gmail, message.unread) {
                        (false, _) => id!(Message),
                        (true, true) => id!(MessageUnread),
                        (true, false) => id!(MessageRead),
                    };
                    let item = list.item(cx, index, template);
                    style_row(cx, &item, self.preferences.text_scale, false);
                    let multi = self.accounts.accounts.len() > 1;
                    item.widget(cx, ids!(account_dot)).set_visible(cx, multi);
                    let tag = multi && self.selected_folder == "inbox" && self.columns.1 >= 320.0;
                    item.widget(cx, ids!(account_tag)).set_visible(cx, tag);
                    if multi {
                        if let Some(email) = message.account.as_deref() {
                            if let Some(i) = self.accounts.accounts.iter().position(|a| a.email.eq_ignore_ascii_case(email)) {
                                tint_dot(cx, &item, ids!(account_dot), i);
                            }
                            if tag {
                                let name = email.split('@').next().unwrap_or(email);
                                let account = if self.preferences.text_scale.ui_scale() > 1.0 { name.into() } else { format!("Inbox · {name}") };
                                item.label(cx, ids!(account_tag)).set_text(cx, &account);
                            }
                        }
                    }
                    item.label(cx, ids!(sender)).set_text(cx, &display_sender(&message.from));
                    item.label(cx, ids!(subject)).set_text(cx, &message.subject);
                    item.label(cx, ids!(preview)).set_text(cx, &message.preview);
                    item.label(cx, ids!(date)).set_text(cx, &list_date(message.date, now));
                    item.widget(cx, ids!(sel)).set_visible(cx, self.selected == Some(message.id) && self.owns(message));
                    item.widget(cx, ids!(dot)).set_visible(cx, message.unread);
                    item.widget(cx, ids!(star)).set_visible(cx, message.starred);
                    item.widget(cx, ids!(clip)).set_visible(cx, message.has_attachment || !message.attachments.is_empty());
                    item.draw_all(cx, &mut Scope::empty());
                }
            }
        }
        DrawStep::done()
    }
}

fn tint_dot(cx: &mut Cx, item: &WidgetRef, path: &[LiveId], index: usize) {
    if let Some(mut dot) = item.view(cx, path).borrow_mut() {
        let c = account_color(index);
        dot.draw_bg.set_dyn_instance(cx, id!(color), &[c.x, c.y, c.z, c.w]);
    }
}

/// A list row in Apple Mail's measure at the default scale: 80 px a row, the sender at 13 px,
/// the rest at 11 px and the preview's lines 14 px apart (a `font_size` is 3/4 of the pixels).
fn style_row(cx: &mut Cx, item: &WidgetRef, scale: TextScale, draft: bool) {
    let factor = scale.ui_scale();
    if let Some(mut row) = item.borrow_mut::<View>() {
        row.walk.height = Size::Fixed((64.0 * f64::from(factor)).ceil() + 16.0);
    }
    for (path, size, line_spacing) in [
        (if draft { ids!(recipient) } else { ids!(sender) }, 9.75, 1.0),
        (ids!(subject), 8.25, 1.0),
        (if draft { ids!(snippet) } else { ids!(preview) }, 8.25, 1.06),
        (ids!(date), 8.25, 1.0),
        (if draft { ids!(kind) } else { ids!(account_tag) }, 8.25, 1.0),
    ] {
        if let Some(mut label) = item.label(cx, path).borrow_mut() {
            label.draw_text.text_style.font_size = size * factor;
            label.draw_text.text_style.line_spacing = line_spacing;
        }
    }
}

#[derive(Clone)]
struct FolderItem {
    key: String,
    name: String,
    filter: String,
    count: usize,
    depth: usize,
    expandable: bool,
    heading: bool,
    template: LiveId,
}
impl FolderItem {
    fn heading(name: &str) -> Self {
        Self { heading: true, ..Self::smart(name, name, "", id!(Heading), 0) }
    }
    fn smart(key: &str, name: &str, filter: &str, template: LiveId, count: usize) -> Self {
        Self { key: key.into(), name: name.into(), filter: filter.into(), template, count, depth: 0, expandable: false, heading: false }
    }
}
/// Whether a draft has every word of the search box's (folded) text among
/// its recipients, its subject and the start of its text.
fn draft_matches(row: &LocalDraftSummary, folded_query: &str) -> bool {
    if folded_query.is_empty() {
        return true;
    }
    let text = makepad_search::fold(&format!("{} {} {} {} {}", row.to_raw, row.cc_raw, row.recipient_display, row.subject_display, row.snippet));
    folded_query.split_whitespace().all(|word| text.contains(word))
}
/// The reader's attachment rows, in attachment order.
fn attachment_rows() -> [&'static [LiveId]; 16] {
    [
        ids!(att0),
        ids!(att1),
        ids!(att2),
        ids!(att3),
        ids!(att4),
        ids!(att5),
        ids!(att6),
        ids!(att7),
        ids!(att8),
        ids!(att9),
        ids!(att10),
        ids!(att11),
        ids!(att12),
        ids!(att13),
        ids!(att14),
        ids!(att15),
    ]
}
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn pretty_folder(s: &str) -> String {
    match s.to_lowercase().as_str() {
        "inbox" => "Inbox".into(),
        "sent messages" => "Sent".into(),
        "deleted messages" => "Trash".into(),
        _ => s.into(),
    }
}
fn display_sender(s: &str) -> String {
    let name = s.split('<').next().unwrap_or(s).trim().trim_matches('"');
    if name.is_empty() {
        s.trim_matches(['<', '>']).into()
    } else {
        name.into()
    }
}
fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|w| w.chars().next()).take(2).flat_map(char::to_uppercase).collect()
}
/// A moment in local time (UTC where the host has no zone), with its local day number.
struct Civil {
    year: i32,
    month: usize,
    day: u32,
    hour: i64,
    minute: i64,
    /// Days since 1970-01-01 in local time.
    days: i64,
    /// False when the host had no local zone and this is UTC.
    zoned: bool,
}

fn civil(secs: i64) -> Civil {
    let t = makepad_civil_time::local_or_utc(secs);
    Civil { year: t.year, month: t.month as usize, day: t.day, hour: t.hour as i64, minute: t.minute as i64, days: t.day_number() as i64, zoned: t.zoned }
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn weekday(days: i64) -> &'static str {
    // 1970-01-01 was a Thursday.
    WEEKDAYS[(days + 4).rem_euclid(7) as usize]
}

fn month_name(month: usize) -> &'static str {
    MONTHS[month.clamp(1, 12) - 1]
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The message list's date, compact as Mail's: the time today, then
/// "Yesterday", the weekday within a week, day and month this year, and
/// the full date before that.
fn list_date(secs: i64, now: i64) -> String {
    let (date, today) = (civil(secs), civil(now));
    let age = today.days - date.days;
    match age {
        0 => format!("{:02}:{:02}", date.hour, date.minute),
        1 => "Yesterday".into(),
        2..=6 => weekday(date.days).into(),
        _ if date.year == today.year && age > 0 => format!("{} {}", date.day, &month_name(date.month)[..3]),
        _ => format!("{}/{}/{}", date.day, date.month, date.year % 100),
    }
}

/// The reader's date, in full.
fn reader_date(secs: i64) -> String {
    let date = civil(secs);
    let zone = if date.zoned { "" } else { " UTC" };
    format!("{} {} {} {} at {:02}:{:02}{zone}", weekday(date.days), date.day, month_name(date.month), date.year, date.hour, date.minute)
}

fn quote_query(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}
fn uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_scanner::{
        engine::testkit::{invoice_mail, plain_mail, Rig},
        rules::RuleField,
        ScanProgress, ScanRunStatus,
    };
    use crate::source::AttachmentRef;
    use crate::gmail::oauth::{save_tokens, OAuthTokens, GMAIL_SCOPES};
    use crate::credentials::{client_secret_store_key, token_store_key};
    use crate::compose_ai::MockComposeAi;
    use crate::gmail::testutil::{MockResponse, MockServer, TempDir};

    /// A Gmail environment in a scratch folder with an in-memory credential
    /// store; `server` stands in for Google.
    fn env(dir: &TempDir, server: Option<&str>) -> (GmailEnv, Arc<MemoryCredentialStore>) {
        let store = Arc::new(MemoryCredentialStore::new());
        // Port zero is rejected before dialing when there is no fixture.
        let base = server.unwrap_or("http://127.0.0.1:0").to_owned();
        let env = GmailEnv {
            accounts: AccountConfigStore::new(dir.path().join("accounts.json")),
            credentials: store.clone(),
            oauth: OAuthEndpoints {
                auth_url: format!("{base}/auth"),
                token_url: format!("{base}/token"),
                revoke_url: format!("{base}/revoke"),
            },
            api: GmailEndpoints { api_base: format!("{base}/gmail/v1/users/me") },
        };
        (env, store)
    }

    /// The widget as the app creates it, under one of the macOS sheets or
    /// (`None`) the plain theme, in Gmail mode with nobody signed in.
    fn root(dir: &TempDir, dark: Option<bool>) -> (Cx, WidgetRef) {
        root_with(env(dir, None).0, dark)
    }

    fn root_with(env: GmailEnv, dark: Option<bool>) -> (Cx, WidgetRef) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let (root, caption) = cx.with_vm(|vm| {
            if let Some(dark) = dark {
                desktop_style::install(vm, desktop_style::StyleSheet::load(desktop_style::DesktopStyle::Macos.sheet(dark)));
            }
            makepad_widgets::script_mod(vm);
            crate::script_mod(vm);
            let value = script_eval!(vm, {use mod.widgets.* MailboxView{}});
            let root = WidgetRef::script_from_value(vm, value);
            let value = script_eval!(vm, {use mod.widgets.* MailCaptionBar{}});
            let caption = WidgetRef::script_from_value(vm, value);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "dark {dark:?}: {errors:?}");
            (root, caption)
        });
        {
            let mut view = root.borrow_mut::<MailboxView>().unwrap();
            view.attach_caption(&mut cx, caption);
            view.configure_gmail_with(env);
            view.start(&mut cx);
            // The account lookup runs on the pool; the view takes its answer.
            let deadline = Instant::now() + Duration::from_secs(10);
            while view.screen == Screen::Loading {
                assert!(Instant::now() < deadline, "the saved account was never looked up");
                std::thread::sleep(Duration::from_millis(1));
                view.poll(&mut cx);
            }
        }
        (cx, root)
    }

    fn control(view: &MailboxView, cx: &Cx, id: &[LiveId]) -> WidgetRef {
        // Both the OAuth sheet and the window have a title.
        if id == ids!(title) { return view.caption.widget(cx, id); }
        let local = view.view.widget(cx, id);
        if local.is_empty() { view.caption.widget(cx, id) } else { local }
    }

    fn dispatch(view: &mut MailboxView, cx: &mut Cx, actions: &Actions) {
        let typed = cx.capture_actions(|cx| {
            view.caption.borrow_mut::<MailCaptionBar>().unwrap().actions(cx, actions);
            view.view.widget(cx, ids!(mail_settings)).borrow_mut::<MailSettingsView>().unwrap().actions(cx, actions);
        });
        for action in typed.filter_widget_actions_cast::<MailCaptionAction>(view.caption.widget_uid()) {
            view.caption_action(cx, action);
        }
        view.actions(cx, &typed);
        view.actions(cx, actions);
    }

    fn click(view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]) {
        let button = control(view, cx, id);
        assert!(!button.is_empty(), "missing {id:?}");
        let actions = cx.capture_actions(|cx| cx.widget_action(button.widget_uid(), ButtonAction::Clicked(KeyModifiers::default())));
        dispatch(view, cx, &actions);
    }

    /// A message as the worker observed it, for the contact index.
    fn seen(key: &str, is_sent: bool, from: &str, to: &str) -> ContactObservation {
        ContactObservation { msg_key: key.into(), is_sent, date_unix: now_secs() - 60, from: from.into(), reply_to: String::new(), to: to.into(), cc: String::new() }
    }

    /// Put the view in a signed-in Gmail mailbox whose drafts and contacts
    /// are in memory: no account lookup, no worker, nothing on disk.
    fn writing(view: &mut MailboxView, cx: &mut Cx, seen: &[ContactObservation]) {
        let mut store = LocalComposeStore::open_memory().unwrap();
        store.ingest_observations(seen).unwrap();
        view.account = Some(SavedAccount { email: "user@gmail.com".into(), client_id: "c.apps.googleusercontent.com".into(), has_client_secret: false, ..Default::default() });
        view.screen = Screen::Mailbox;
        view.local = Some(store);
        view.view.widget(cx, ids!(sign_in)).set_visible(cx, false);
        view.view.widget(cx, ids!(chrome)).set_visible(cx, true);
        view.accounts.upsert_active(view.account.clone().unwrap());
        view.update_actions(cx);
        view.reload_drafts(cx);
    }

    /// Type `text` into a field: what it holds, then the change it reports.
    fn type_into(view: &mut MailboxView, cx: &mut Cx, id: &[LiveId], text: &str) {
        let input = control(view, cx, id).as_text_input();
        input.set_text(cx, text);
        let actions = cx.capture_actions(|cx| cx.widget_action(input.widget_uid(), TextInputAction::Changed(text.to_owned())));
        dispatch(view, cx, &actions);
    }

    /// Give a field the keyboard, as a press on it does.
    fn focus(view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]) {
        let input = view.view.text_input(cx, id);
        let actions = cx.capture_actions(|cx| cx.widget_action(input.widget_uid(), TextInputAction::KeyFocus));
        view.actions(cx, &actions);
    }

    /// A plain key, as the writer sees it before its fields do.
    fn key(view: &mut MailboxView, cx: &mut Cx, code: KeyCode) -> bool {
        view.writer_key(cx, code, &KeyModifiers::default())
    }

    fn stored(view: &mut MailboxView, id: &str) -> Option<LocalDraft> {
        view.local.as_mut().unwrap().get_draft(id).unwrap()
    }

    fn stored_count(view: &mut MailboxView) -> usize {
        view.local.as_mut().unwrap().draft_count().unwrap()
    }

    /// The count the sidebar shows beside Drafts (Local).
    fn sidebar_drafts(view: &MailboxView) -> usize {
        view.folder_rows.iter().find(|row| row.key == LOCAL_DRAFTS_KEY).map(|row| row.count).unwrap()
    }

    /// The field that gets the keyboard at the next frame.
    fn focus_wanted(view: &MailboxView) -> &[LiveId] {
        view.pending_focus.unwrap_or(&[])
    }

    fn writer_id(view: &MailboxView) -> String {
        match &view.rhs {
            RhsMode::Writer { draft_id } => draft_id.clone(),
            other => panic!("the writer is not open: {other:?}"),
        }
    }

    fn tier_of(view: &MailboxView, typed: &str) -> Option<ContactTier> {
        let found = view.local.as_ref().unwrap().contacts().suggest_for_field(typed, false, now_secs(), contacts::DEFAULT_SUGGEST_LIMIT);
        found.first().map(|choice| choice.tier)
    }

    /// Take what the other threads send until `done`.
    fn pump(view: &mut MailboxView, cx: &mut Cx, what: &str, mut done: impl FnMut(&MailboxView) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(view) {
            assert!(Instant::now() < deadline, "{what} never happened (status: {})", view.status);
            std::thread::sleep(Duration::from_millis(1));
            view.poll(cx);
        }
    }

    /// One frame of the widget on a pass of its own.
    fn draw(cx: &mut Cx, view: &mut MailboxView) {
        draw_at(cx, view, dvec2(1100.0, 700.0));
    }

    /// The same in a window of `size`.
    fn draw_at(cx: &mut Cx, view: &mut MailboxView, size: Vec2d) {
        use makepad_widgets::makepad_draw::cx_draw::CxDraw;
        let pass = DrawPass::new(cx);
        pass.set_size(cx, size);
        let mut list = DrawList2d::new(cx);
        let overlay = Overlay { draw_list: DrawList::new(cx) };
        cx.redraw_all();
        let event = std::mem::take(&mut cx.new_draw_event);
        let mut draw = CxDraw::new(cx, &event);
        let mut cx2d = Cx2d::new(&mut draw);
        cx2d.begin_pass(&pass, Some(1.0));
        list.begin_always(&mut cx2d);
        overlay.begin(&mut cx2d);
        cx2d.begin_root_turtle(size, Layout::flow_overlay());
        assert!(view.draw_walk(&mut cx2d, &mut Scope::empty(), Walk::fill()).is_ok());
        cx2d.end_pass_sized_turtle();
        overlay.end(&mut cx2d);
        list.end(&mut cx2d);
        cx2d.end_pass(&pass);
    }

    const DESKTOP: Vec2d = Vec2d { x: 1280.0, y: 800.0 };
    const NARROW: Vec2d = Vec2d { x: 900.0, y: 640.0 };

    fn text(view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]) -> String {
        control(view, cx, id).text()
    }

    fn shown(view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]) -> bool {
        control(view, cx, id).visible()
    }

    fn enabled(view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]) -> bool {
        view.view.button(cx, id).borrow().is_some_and(|button| button.enabled())
    }

    /// Tick or clear a box: what it holds, then the change it reports.
    fn tick(view: &mut MailboxView, cx: &mut Cx, id: &[LiveId], on: bool) {
        let check = view.view.check_box(cx, id);
        check.set_active(cx, on, Animate::No);
        let actions = cx.capture_actions(|cx| cx.widget_action(check.widget_uid(), CheckBoxAction::Change(on)));
        view.actions(cx, &actions);
    }

    /// A signed-in mailbox on the rig's scanner: its mail and its models
    /// are in memory, and its files in the rig's own folder.
    fn scanning(view: &mut MailboxView, cx: &mut Cx, rig: &Arc<Rig>, gpus: usize) {
        writing(view, cx, &[]);
        let build = rig.clone();
        let worker = AiScanWorker::spawn(Some(rig.mail.clone()), move |emit| Ok(build.build(gpus, emit)), None).unwrap();
        view.install_scanner(cx, worker, rig.dir.path().join("attachments"), rig.dir.path().join("mailboxes"));
    }

    /// Wait for the shown mailbox's scan to end with `rows` rows in its spreadsheet.
    fn scanned(view: &mut MailboxView, cx: &mut Cx, rows: usize) -> String {
        pump(view, cx, "the scan and its spreadsheet", |view| {
            view.smart.loaded && view.smart.links.len() == rows && view.smart.summary().is_some_and(|mailbox| mailbox.status == ScanRunStatus::Completed)
        });
        view.smart.selected.clone().unwrap()
    }

    /// What the spreadsheet widget reports, as the view hears it.
    fn sheet_action(view: &mut MailboxView, cx: &mut Cx, action: MpSheetsAction) {
        let uid = view.sheets(cx).widget_uid();
        let actions = cx.capture_actions(|cx| cx.widget_action(uid, action));
        view.actions(cx, &actions);
    }

    /// The shown data sheet's name, and the cell of `msg_key`'s row under the column `header`.
    fn cell_of(view: &mut MailboxView, cx: &mut Cx, msg_key: &str, header: &str) -> (String, (usize, usize)) {
        let row = view.smart.links.iter().find(|link| link.msg_key == msg_key).unwrap().row_1based - 1;
        let sheets = view.sheets(cx);
        let workbook = sheets.workbook().unwrap();
        let data = workbook.sheets.iter().find(|sheet| !sheet.hidden).unwrap();
        let col = (0..40).find(|col| data.display((0, *col)) == header).unwrap();
        (data.name.clone(), (row, col))
    }

    /// A press on that cell.
    fn press_cell(view: &mut MailboxView, cx: &mut Cx, msg_key: &str, header: &str) {
        let (sheet, pos) = cell_of(view, cx, msg_key, header);
        sheet_action(view, cx, MpSheetsAction::CellClicked { sheet, pos, hyperlink: None });
    }

    /// Close the view as the app does, wait for its scanner to let go of
    /// its files, and see that no script error was raised on the way.
    fn finish(view: &mut MailboxView, cx: &mut Cx, what: &str) {
        view.shutdown(cx);
        pump(view, cx, "the scanner's end", |view| view.smart.gone());
        cx.with_vm(|vm| {
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{what}: {errors:?}");
        });
    }

    /// Apple Mail's rows at the default scale: 80 px each, a 13 px sender, all else at 11 px.
    /// Two lines of preview fit at every scale.
    #[test]
    fn rows_have_apple_mails_sizes_and_fit_their_text() {
        let dir = TempDir::new("rows");
        let (mut cx, root) = root(&dir, Some(true));
        let view = root.borrow_mut::<MailboxView>().unwrap();
        let long = "A long line of text that never fits the width of a list row. ".repeat(5);
        let mut target = makepad_widgets::ui_checks::UiCheckTarget::new(&mut cx);
        for (template, draft, texts) in [
            (id!(Message), false, [ids!(sender), ids!(subject), ids!(preview), ids!(date)]),
            (id!(MessageUnread), false, [ids!(sender), ids!(subject), ids!(preview), ids!(date)]),
            (id!(Draft), true, [ids!(recipient), ids!(subject), ids!(snippet), ids!(date)]),
        ] {
            let item = view.view.portal_list(&cx, ids!(messages)).item(&mut cx, 0, template);
            for path in texts {
                item.label(&cx, path).set_text(&mut cx, if path == ids!(date) { "16:57" } else { &long });
            }
            for scale in [TextScale::Default, TextScale::Compact, TextScale::Large, TextScale::ExtraLarge] {
                style_row(&mut cx, &item, scale, draft);
                target.draw(&mut cx, &item, dvec2(330., 120.));
                let runs = target.draw(&mut cx, &item, dvec2(330., 120.));
                let row = item.area().rect(&cx);
                if scale == TextScale::Default {
                    assert_eq!(row.size.y, 80.);
                }
                for (path, px) in texts.into_iter().zip([13.0, 11.0, 11.0, 11.0]) {
                    let label = item.label(&cx, path);
                    let run = runs.iter().find(|run| run.owner == label.widget_uid().0).unwrap_or_else(|| panic!("{path:?} was not drawn"));
                    assert!((run.font_size - px * scale.ui_scale()).abs() < 0.01, "{path:?} at {scale:?}: {} px", run.font_size);
                    let text = label.area().rect(&cx);
                    assert!(text.pos.y >= row.pos.y && text.pos.y + text.size.y <= row.pos.y + row.size.y - 4., "{path:?} at {scale:?}: {text:?} in {row:?}");
                }
            }
        }
    }

    #[test]
    fn unified_reader_switches_cache_and_preserves_preferences_and_sender_text() {
        use crate::preferences::ReadingFont;
        let dir = TempDir::new("unified-reader");
        let (mut cx, root) = root(&dir, Some(true));
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        let demo = dir.path().join("sample");
        view.configure_inbox_demo(demo.clone());
        view.reset_mailbox(&mut cx);
        view.open_source(&mut cx);
        pump(&mut view, &mut cx, "both caches", |v| v.page.total == 16 && v.shown_rich.is_some());
        assert_eq!((view.page.inbox_unread, view.page.active_indexed), (5, 8));
        let id = view.selected;
        view.caption_action(&mut cx, MailCaptionAction::FilterUnread);
        view.caption_action(&mut cx, MailCaptionAction::Search("account:personal@example.test".into()));
        pump(&mut view, &mut cx, "account filter", |v| v.page.total == 2);
        let row = view.page.hits[0].clone();
        assert_eq!(Some(row.id), id);
        assert!(!view.owns(&row));
        MailboxView::select(&mut view, &mut cx, row);
        assert_eq!(view.page.hits.len(), 2);
        pump(&mut view, &mut cx, "other reader", |v| v.shown_body.as_ref().is_some_and(|(_, text)| text.contains("flower stall")));
        assert_eq!(view.account_email(), "personal@example.test");
        assert_eq!(view.accounts.active().unwrap().email, "work@example.test");
        view.settings_action(&mut cx, MailSettingsAction::TextScale(TextScale::Large));
        view.settings_action(&mut cx, MailSettingsAction::ReadingFont(ReadingFont::Serif));
        view.settings_action(&mut cx, MailSettingsAction::BlockRemoteImages(false));
        assert_eq!(view.view.html(&cx, ids!(reader.body)).borrow().unwrap().text_flow.font_size, 11.25);
        view.caption_action(&mut cx, MailCaptionAction::Compose);
        let original = writer_id(&view);
        view.view.text_input(&cx, ids!(compose_subject)).set_text(&mut cx, "Market");
        view.cycle_sender(&mut cx);
        pump(&mut view, &mut cx, "sender change", |v| v.active_draft.is_some() && v.switching.is_none());
        assert_eq!(view.account_email(), "work@example.test");
        assert_ne!(writer_id(&view), original);
        assert_eq!(view.active_draft.as_ref().unwrap().subject, "Market");
        let prefs = view.preferences;
        view.shutdown(&mut cx);
        assert_eq!(MailPreferences::load(&demo), prefs);
    }

    #[test]
    fn reconnect_requires_the_original_identity_before_saving() {
        use std::{io::Write, net::{SocketAddrV4, TcpStream}};
        let dir = TempDir::new("identity");
        let server = MockServer::start(|req| match req.path() {
            "/token" => MockResponse::json(200, r#"{"access_token":"sample","refresh_token":"refresh","token_type":"Bearer","scope":"https://mail.google.com/ openid email"}"#),
            "/v1/userinfo" => MockResponse::json(200, r#"{"email":"other@example.test","email_verified":true}"#),
            _ => panic!("unexpected endpoint"),
        });
        let (env, _) = env(&dir, Some(&server.url));
        let mut browser = None;
        let mut attempt = |target| sign_in(&env, "fixture.apps.googleusercontent.com", Transport::GmailSmtpImap,
            Some(SecretString::new("sample-secret".into())), target, &CancelToken::new(), &mut |flow| {
                let address: SocketAddrV4 = flow.redirect_uri.trim_start_matches("http://").trim_end_matches("/callback").parse().unwrap();
                assert!(address.ip().is_loopback() && address.port() != 0);
                let mut stream = TcpStream::connect(address).unwrap();
                write!(stream, "GET /callback?code=example&state={} HTTP/1.1\r\nHost: {address}\r\n\r\n", flow.pkce.state.as_str()).unwrap();
                browser = Some(stream);
            });
        let result = attempt(SignInTarget::Reconnect("expected@example.test".into()));
        assert!(result.unwrap_err().contains("different account"));
        assert_eq!(server.requests().len(), 2);
        assert!(!dir.path().join("accounts.json").exists());
        let connected = attempt(SignInTarget::Connect).unwrap();
        assert!(attempt(SignInTarget::Add).unwrap_err().contains("already saved"));
        assert_eq!(env.accounts.load().unwrap().accounts, vec![connected.clone()]);
        assert!(env.accounts.load_tokens(&*env.credentials, &connected).unwrap().is_some());
    }

    #[test]
    fn native_browser_handoff_profile_rotation_and_restart() {
        use makepad_web_net::{NetTransport, NetLimits, NetError, RawHttpRequest, RawHttpResponse, TcpTransport};
        use makepad_web_runtime::{PageSession, RuntimeConfig, RuntimeEvent};
        use makepad_web_types::{PageCommand, PageEvent, Size, FixedTextMeasurer};
        use makepad_wm_api::WmRequest;

        // Two in-memory origins. Only the exact launch and callback links
        // can reach a socket, both on this attempt's ephemeral listener.
        struct Provider {
            launch: String,
            authorize: String,
            callback: String,
            steps: Arc<std::sync::Mutex<Vec<String>>>,
        }
        impl NetTransport for Provider {
            fn round_trip(&self, req: &RawHttpRequest, limits: &NetLimits) -> Result<RawHttpResponse, NetError> {
                let url = req.url.as_str();
                let header = |key: &str| req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str());
                let step = |path: &str| self.steps.lock().unwrap().push(path.into());
                if url == self.launch || url == self.callback {
                    assert!(crate::gmail::testutil::is_loopback(&url));
                    assert_eq!(req.method, "GET");
                    assert!(header("cookie").is_none() && header("authorization").is_none() && req.body.is_empty());
                    step(if url == self.launch { "launch" } else { "callback" });
                    return TcpTransport::default().round_trip(req, limits);
                }
                let mut reply = RawHttpResponse::new(200, Vec::new());
                if url == self.authorize {
                    step("choice");
                    reply.headers.push(("Set-Cookie".into(), "fixture=choice; Path=/; Secure; HttpOnly".into()));
                    reply.body = b"<body><form id=choice method=post action=/pick><input name=user id=user></form><script src=/choice.js></script></body>".to_vec();
                } else if url == "https://identity.example.test/choice.js" {
                    step("script");
                    reply.headers.push(("Content-Type".into(), "text/javascript".into()));
                    reply.body = b"document.getElementById('user').value='sample';".to_vec();
                    return Ok(reply);
                } else if url == "https://identity.example.test/pick" {
                    step("pick");
                    assert_eq!(req.method, "POST");
                    assert_eq!(req.body, b"user=sample");
                    assert_eq!(header("cookie"), Some("fixture=choice"));
                    reply.status = 302;
                    reply.headers.push(("Location".into(), "https://consent.example.test/step".into()));
                } else if url == "https://consent.example.test/step" {
                    step("step");
                    assert!(header("cookie").is_none() && req.body.is_empty());
                    reply.body = b"<body><form id=approve method=post action=/approve><input name=allow value=yes></form></body>".to_vec();
                } else if url == "https://consent.example.test/approve" {
                    step("approve");
                    assert_eq!(req.method, "POST");
                    assert_eq!(req.body, b"allow=yes");
                    reply.status = 303;
                    reply.headers.push(("Location".into(), self.callback.as_str().into()));
                } else {
                    return Err(NetError::NoMockRoute);
                }
                reply.headers.push(("Content-Type".into(), "text/html".into()));
                Ok(reply)
            }
        }

        let dir = TempDir::new("sign-in");
        let server = MockServer::start(|req| match req.path() {
            "/token" if req.field("grant_type").as_deref() == Some("authorization_code") =>
                MockResponse::json(200, r#"{"access_token":"initial","refresh_token":"original","token_type":"Bearer","scope":"https://mail.google.com/ openid email"}"#),
            "/token" if req.field("refresh_token").as_deref() == Some("original") =>
                MockResponse::json(200, r#"{"access_token":"latest","refresh_token":"rotated","token_type":"Bearer"}"#),
            "/v1/userinfo" if req.header("authorization") == Some("Bearer latest") =>
                MockResponse::json(200, r#"{"email":"sample@example.test","email_verified":true}"#),
            _ => MockResponse::json(401, "{}"),
        });
        let (mut env, _) = env(&dir, Some(&server.url));
        env.oauth.auth_url = "https://identity.example.test/auth".into();
        let cancel = CancelToken::new();
        let (tx, rx) = mpsc::channel();
        let steps = Arc::new(std::sync::Mutex::new(Vec::new()));
        let visited = steps.clone();
        struct StopOnExit(CancelToken);
        impl Drop for StopOnExit {
            fn drop(&mut self) { self.0.cancel(); }
        }
        let account = std::thread::scope(|scope| {
            let _stop = StopOnExit(cancel.clone());
            let job = scope.spawn(|| sign_in(&env, "fixture.apps.googleusercontent.com", Transport::GmailSmtpImap,
                Some(SecretString::new("client-value".into())), SignInTarget::Reconnect("sample@example.test".into()), &cancel, &mut |flow| {
                    let request = browser_request(&flow.launch_url).to_json();
                    let callback = format!("{}?code=a%2Bb%26c&state={}", flow.redirect_uri, flow.pkce.state.as_str());
                    tx.send((request, flow.authorize_url.clone(), callback)).unwrap();
                }));
            let (request, authorize, callback) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            let Some(WmRequest::Open { app, path }) = WmRequest::parse(&request) else { panic!("missing browser request") };
            assert_eq!(app.as_deref(), Some("browser"));
            assert!(!request.contains("state=") && !request.contains("client-value"));
            let provider = Provider { launch: path.clone(), authorize, callback, steps: visited };
            let config = RuntimeConfig { fetch_favicons: false, skip_service_worker: true, ..Default::default() };
            let mut page = PageSession::with_transport(Size::new(640., 400.), config, provider);
            // This guard includes cold JIT compilation of the native JS engine.
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut command = |cmd| {
                let events = page.handle_command(cmd, &mut FixedTextMeasurer);
                for event in events {
                    if let RuntimeEvent::Page(PageEvent::EvalResult { ok, .. }) = event {
                        assert!(ok, "Synthetic form could not be submitted");
                    }
                }
                page.poll_until_idle(&mut FixedTextMeasurer, deadline.saturating_duration_since(Instant::now()));
                assert!(!page.is_loading(), "Navigation stalled after {:?}", steps.lock().unwrap());
            };
            command(PageCommand::Navigate { url: path });
            for form in ["choice", "approve"] {
                command(PageCommand::EvalJs { id: 1, source: format!("document.getElementById('{form}').submit()") });
            }
            if steps.lock().unwrap().last().map(String::as_str) != Some("callback") {
                cancel.cancel();
            }
            let result = job.join().unwrap();
            assert_eq!(*steps.lock().unwrap(), ["launch", "choice", "script", "pick", "step", "approve", "callback"]);
            result.unwrap()
        });
        assert_eq!(server.count("POST", "/token"), 2);
        let requests = server.requests();
        assert_eq!(requests[0].field("code").as_deref(), Some("a+b&c"));
        assert_eq!(requests[0].field("client_secret").as_deref(), Some("client-value"));
        assert_eq!(server.count("GET", "/v1/userinfo"), 2);
        assert!(requests.iter().all(|req| matches!(req.path(), "/token" | "/v1/userinfo")));
        let restored = startup(&env, None, false).opened.unwrap();
        assert_eq!(restored.0, account);
        assert_eq!(restored.0.transport, Transport::GmailSmtpImap);
        assert_eq!(restored.1.tokens().current_tokens().refresh_token.as_str(), "rotated");
        let metadata = std::fs::read_to_string(dir.path().join("accounts.json")).unwrap();
        for secret in ["original", "rotated", "client-value", "latest"] {
            assert!(!metadata.contains(secret));
        }
    }

    use makepad_web_net::{NetError, NetLimits, NetTransport, RawHttpRequest, RawHttpResponse, TcpTransport};

    /// A multi-step identity provider in memory: cookies, script, form posts and redirects. Only
    /// the sign-in's own loopback callback reaches a socket.
    struct SheetProvider {
        steps: Arc<std::sync::Mutex<Vec<String>>>,
        callback: Arc<std::sync::Mutex<Option<String>>>,
    }

    impl SheetProvider {
        fn query(url: &str, key: &str) -> Option<String> {
            let query = url.split_once('?')?.1;
            query.split('&').filter_map(|pair| pair.split_once('=')).find(|(name, _)| *name == key)
                .and_then(|(_, value)| crate::gmail::encoding::percent_decode_query(value).ok())
        }
    }

    impl NetTransport for SheetProvider {
        fn round_trip(&self, req: &RawHttpRequest, limits: &NetLimits) -> Result<RawHttpResponse, NetError> {
            let url = req.url.as_str();
            let header = |key: &str| req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str());
            let step = |name: &str| self.steps.lock().unwrap().push(name.into());
            if crate::gmail::testutil::is_loopback(&url) {
                assert!(url.contains("/callback?code="), "only the callback may reach a socket: {url}");
                assert!(header("cookie").is_none() && header("authorization").is_none());
                step("callback");
                return TcpTransport::default().round_trip(req, limits);
            }
            let mut reply = RawHttpResponse::new(200, Vec::new());
            if url.starts_with("https://identity.example.test/auth?") {
                step("choice");
                let callback = format!("{}?code=a%2Bb%26c&state={}", Self::query(&url, "redirect_uri").unwrap(), Self::query(&url, "state").unwrap());
                *self.callback.lock().unwrap() = Some(callback);
                reply.headers.push(("Set-Cookie".into(), "fixture=choice; Path=/; Secure; HttpOnly".into()));
                reply.body = b"<body><form id=choice method=post action=/pick><input name=user id=user></form><script src=/choice.js></script></body>".to_vec();
            } else if url == "https://identity.example.test/choice.js" {
                step("script");
                reply.headers.push(("Content-Type".into(), "text/javascript".into()));
                reply.body = b"document.getElementById('user').value='sample';".to_vec();
                return Ok(reply);
            } else if url == "https://identity.example.test/pick" {
                step("pick");
                assert_eq!(req.method, "POST");
                assert_eq!(req.body, b"user=sample");
                assert_eq!(header("cookie"), Some("fixture=choice"));
                reply.status = 302;
                reply.headers.push(("Location".into(), "https://consent.example.test/step".into()));
            } else if url == "https://consent.example.test/step" {
                step("step");
                assert!(header("cookie").is_none() && req.body.is_empty());
                reply.body = b"<body><form id=approve method=post action=/approve><input name=allow value=yes></form></body>".to_vec();
            } else if url == "https://consent.example.test/approve" {
                step("approve");
                assert_eq!(req.body, b"allow=yes");
                reply.status = 303;
                let callback = self.callback.lock().unwrap().clone().expect("the sign-in's callback is known");
                reply.headers.push(("Location".into(), callback.into()));
            } else {
                return Err(NetError::NoMockRoute);
            }
            reply.headers.push(("Content-Type".into(), "text/html".into()));
            Ok(reply)
        }
    }

    /// Pumps the view for up to a minute: the page's script is compiled cold on a fresh machine.
    fn pump_slow(view: &mut MailboxView, cx: &mut Cx, what: &str, mut done: impl FnMut(&MailboxView) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(view) {
            assert!(Instant::now() < deadline, "{what} never happened (status: {})", view.status);
            std::thread::sleep(Duration::from_millis(1));
            view.poll(cx);
        }
    }

    #[test]
    fn sign_in_sheet_signs_in_through_a_multi_step_login_and_drops_its_session() {
        let dir = TempDir::new("sheet-sign-in");
        let server = MockServer::start(|req| match req.path() {
            "/token" if req.field("grant_type").as_deref() == Some("authorization_code") =>
                MockResponse::json(200, r#"{"access_token":"latest","refresh_token":"original","token_type":"Bearer","scope":"https://mail.google.com/ openid email"}"#),
            "/v1/userinfo" if req.header("authorization") == Some("Bearer latest") =>
                MockResponse::json(200, r#"{"email":"sample@example.test","email_verified":true}"#),
            _ => MockResponse::json(401, "{}"),
        });
        let (mut env, _) = env(&dir, Some(&server.url));
        env.oauth.auth_url = "https://identity.example.test/auth".into();
        let (mut cx, root) = root_with(env, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        let steps = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sheet = view.view.widget(&mut cx, ids!(oauth_sheet)).as_oauth_sheet();
        sheet.arm_transport(Box::new(SheetProvider { steps: steps.clone(), callback: Default::default() }));
        view.view.text_input(&mut cx, ids!(oauth_client_secret)).set_text(&mut cx, "client-value");
        view.view.text_input(&mut cx, ids!(oauth_client_id)).set_text(&mut cx, "fixture.apps.googleusercontent.com");
        view.transport = Transport::GmailSmtpImap;
        view.begin_sign_in(&mut cx, false);
        pump_slow(&mut view, &mut cx, "the sheet opening", |_| sheet.is_open());
        let probe = sheet.session_probe().unwrap();
        assert!(!probe.load(Ordering::Acquire));

        // Every header the person could see, at every step.
        let badges = std::cell::RefCell::new(Vec::<String>::new());
        let settle = |view: &mut MailboxView, cx: &mut Cx, what: &str, badge: &str| {
            pump_slow(view, cx, what, |_| {
                let shown = sheet.host_badge();
                if badges.borrow().last() != Some(&shown) {
                    badges.borrow_mut().push(shown.clone());
                }
                shown == badge && !sheet.is_loading()
            });
        };
        settle(&mut view, &mut cx, "the choice page", "https://identity.example.test");
        pump_slow(&mut view, &mut cx, "the page script", |_| steps.lock().unwrap().len() >= 2);
        let submit = |cx: &mut Cx, form: &str| {
            sheet.command(cx, makepad_web_types::PageCommand::EvalJs { id: 1, source: format!("document.getElementById('{form}').submit()") });
        };
        submit(&mut cx, "choice");
        settle(&mut view, &mut cx, "the consent page", "https://consent.example.test");
        submit(&mut cx, "approve");
        let deadline = Instant::now() + Duration::from_secs(60);
        while !(view.auth.is_none() && view.account.is_some()) {
            assert!(Instant::now() < deadline, "the sign-in never ended: steps {:?}, badge {:?}, loading {}, error {:?}", steps.lock().unwrap(), sheet.host_badge(), sheet.is_loading(), view.view.label(&mut cx, ids!(sign_in_error)).text());
            std::thread::sleep(Duration::from_millis(1));
            view.poll(&mut cx);
        }
        assert!(!sheet.is_open(), "the sheet closes when the sign-in is done");
        pump_slow(&mut view, &mut cx, "the page session's end", |_| probe.load(Ordering::Acquire));
        assert_eq!(*steps.lock().unwrap(), ["choice", "script", "pick", "step", "approve", "callback"]);
        assert_eq!(view.account.as_ref().unwrap().email, "sample@example.test");
        let requests = server.requests();
        assert_eq!(requests[0].field("code").as_deref(), Some("a+b&c"));
        assert_eq!(requests[0].field("client_secret").as_deref(), Some("client-value"));
        let badges = badges.into_inner();
        assert!(badges.iter().any(|badge| badge == "https://consent.example.test"), "{badges:?}");
        for badge in &badges {
            let rest = badge.split_once("://").map_or(badge.as_str(), |(_, rest)| rest);
            assert!(!badge.contains(['?', '#', '=']) && !rest.contains('/'), "the header leaked: {badge}");
            assert!(!badge.contains("code") && !badge.contains("state"), "the header leaked: {badge}");
        }
        view.shutdown(&mut cx);
    }

    #[test]
    fn sign_in_sheet_cancel_closes_it_and_drops_its_session() {
        let dir = TempDir::new("sheet-cancel");
        let server = MockServer::start(|_| MockResponse::json(401, "{}"));
        let (mut env, _) = env(&dir, Some(&server.url));
        env.oauth.auth_url = "https://identity.example.test/auth".into();
        let (mut cx, root) = root_with(env, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        let steps = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sheet = view.view.widget(&mut cx, ids!(oauth_sheet)).as_oauth_sheet();
        sheet.arm_transport(Box::new(SheetProvider { steps: steps.clone(), callback: Default::default() }));
        view.view.text_input(&mut cx, ids!(oauth_client_secret)).set_text(&mut cx, "client-value");
        view.view.text_input(&mut cx, ids!(oauth_client_id)).set_text(&mut cx, "fixture.apps.googleusercontent.com");
        view.begin_sign_in(&mut cx, false);
        let cancel = view.auth.as_ref().unwrap().cancel.clone();
        pump_slow(&mut view, &mut cx, "the sheet opening", |_| sheet.is_open());
        let probe = sheet.session_probe().unwrap();
        pump_slow(&mut view, &mut cx, "the choice page", |_| steps.lock().unwrap().len() >= 2 && !sheet.is_loading());
        assert_eq!(sheet.host_badge(), "https://identity.example.test");
        assert!(!probe.load(Ordering::Acquire), "the page lives while the sheet is open");
        let actions = cx.capture_actions(|cx| cx.widget_action(sheet.widget_uid(), OAuthSheetAction::Cancel));
        view.actions(&mut cx, &actions);
        assert!(!sheet.is_open() && view.auth.is_none() && cancel.is_cancelled());
        pump_slow(&mut view, &mut cx, "the page session's end", |_| probe.load(Ordering::Acquire));
        view.shutdown(&mut cx);
    }

    /// A sign-in started in Settings stays there and says how it went, on a
    /// line that never moves the account cards; a success also shows over
    /// the mailbox once Settings closes, and fades.
    #[test]
    fn sign_in_feedback_shows_in_settings_and_over_the_mailbox() {
        let dir = TempDir::new("auth-feedback");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        view.set_settings(&mut cx, true);
        let card_top = |view: &mut MailboxView, cx: &mut Cx| {
            draw_at(cx, view, DESKTOP);
            let card = view.view.flat_list(cx, ids!(account_cards)).item(cx, LiveId::from_str("user@gmail.com"), id!(Account)).unwrap();
            card.area().rect(cx).pos.y
        };
        let idle = card_top(&mut view, &mut cx);
        assert!(shown(&mut view, &mut cx, ids!(accounts_intro)));

        // + Add Account: Settings stays open and says it is waiting.
        click(&mut view, &mut cx, ids!(add_account));
        assert!(view.settings_open && view.auth.is_some());
        assert!(shown(&mut view, &mut cx, ids!(auth_waiting)) && !shown(&mut view, &mut cx, ids!(accounts_intro)));
        assert_eq!(card_top(&mut view, &mut cx), idle, "the feedback moves no card");
        // Without a client secret the sign-in fails, and says so in Settings, never behind it.
        pump(&mut view, &mut cx, "the failed sign-in", |view| view.auth.is_none());
        let failure = "Enter the client secret for this Desktop app client.";
        assert!(view.settings_open && shown(&mut view, &mut cx, ids!(auth_error)));
        assert_eq!(text(&mut view, &mut cx, ids!(auth_error_text)), failure);
        assert_eq!(text(&mut view, &mut cx, ids!(auth_banner_text)), failure);
        assert_eq!(card_top(&mut view, &mut cx), idle);
        click(&mut view, &mut cx, ids!(auth_dismiss_error));
        assert!(view.auth_notice.is_none() && shown(&mut view, &mut cx, ids!(accounts_intro)) && !shown(&mut view, &mut cx, ids!(auth_error)));

        // A success says who signed in, and the list has the account at once.
        let (tx, events) = mpsc::channel();
        view.auth = Some(AuthJob { cancel: CancelToken::new(), events, url: None, handoff: None, launching: None });
        let added = SavedAccount { email: "second@example.test".into(), ..view.account.clone().unwrap() };
        tx.send(AuthEvent::Done(Ok(added))).unwrap();
        view.poll_gmail(&mut cx);
        let said = "Signed in as second@example.test (Gmail API)";
        assert!(view.settings_open && shown(&mut view, &mut cx, ids!(auth_success)));
        assert_eq!(text(&mut view, &mut cx, ids!(auth_success_text)), said);
        assert_eq!(text(&mut view, &mut cx, ids!(account_count)), "2");
        assert_eq!(card_top(&mut view, &mut cx), idle);
        assert!(!shown(&mut view, &mut cx, ids!(auth_toast)), "the mailbox's note waits for Settings to close");
        view.set_settings(&mut cx, false);
        assert!(view.screen == Screen::Mailbox && shown(&mut view, &mut cx, ids!(auth_toast)));
        assert_eq!(text(&mut view, &mut cx, ids!(auth_toast_text)), said);
        draw(&mut cx, &mut view);
        view.auth_notice.as_mut().unwrap().1 = Instant::now().checked_sub(SIGNED_IN_SHOWN).unwrap();
        view.poll(&mut cx);
        assert!(view.auth_notice.is_none() && !shown(&mut view, &mut cx, ids!(auth_toast)), "a success fades");

        let before = AccountsConfig { active_account: None, accounts: vec![SavedAccount { email: "a@example.test".into(), ..Default::default() }] };
        let rest = SavedAccount { email: "A@example.test".into(), ..Default::default() };
        assert_eq!(signed_in_notice(&before, &rest), "Re-authorized A@example.test (Gmail API)");
        let imap = SavedAccount { transport: Transport::GmailSmtpImap, ..rest };
        assert_eq!(signed_in_notice(&before, &imap), "A@example.test now connects via SMTP & IMAP");
        view.shutdown(&mut cx);
    }

    /// A refused Keychain prompt ends the start after one request; once
    /// allowed, the start opens the account with one request too.
    #[test]
    fn a_refused_vault_key_stops_the_start_after_one_request() {
        use crate::credentials::{MasterKeyVault, TestKey, VAULT_FILE};
        let dir = TempDir::new("refused-start");
        let (mut env, _) = env(&dir, None);
        let key = Arc::new(TestKey::holding([3; 32]));
        let vault = MasterKeyVault::new(dir.path().join(VAULT_FILE), key.clone());
        let account = SavedAccount { email: "user@gmail.com".into(), client_id: "c.apps.googleusercontent.com".into(), has_client_secret: true, ..Default::default() };
        let tokens = OAuthTokens {
            access_token: SecretString::new("at".into()),
            refresh_token: SecretString::new("rt".into()),
            expires_at_unix: unix_now() + 3600,
            refresh_margin_secs: 300,
            scope: GMAIL_SCOPES.into(),
        };
        save_tokens(&vault, &account.email, &tokens).unwrap();
        vault.set(&client_secret_store_key(&account.client_id), b"client-secret").unwrap();
        let mut accounts = AccountsConfig::default();
        accounts.upsert_active(account);
        env.accounts.save(&accounts).unwrap();
        for refused in [true, false] {
            key.deny.store(refused, Ordering::SeqCst);
            env.credentials = Arc::new(MasterKeyVault::new(dir.path().join(VAULT_FILE), key.clone()));
            let asked = key.requests().0;
            let start = startup(&env, None, false);
            assert_eq!(key.requests().0, asked + 1, "refused {refused}: one request for the key");
            assert_eq!(start.opened.is_some(), !refused);
            assert_eq!(start.error.as_deref().is_some_and(|error| error.contains("refused access")), refused);
            assert_eq!(start.prefill.secret_hint, if refused { "Client secret" } else { "Stored securely" });
        }
    }

    /// A sign-in saved before the vault opens without a new browser sign-in.
    /// A refused item keeps the account listed with the error, and nothing
    /// more is asked in that run; the next start brings it over.
    #[test]
    fn a_start_brings_an_earlier_sign_in_into_the_vault() {
        use crate::credentials::{MasterKeyVault, TestKey, TestLegacy, VAULT_FILE};
        let dir = TempDir::new("legacy-start");
        let (mut env, _) = env(&dir, None);
        let account = SavedAccount { email: "user@gmail.com".into(), client_id: "c.apps.googleusercontent.com".into(), has_client_secret: true, ..Default::default() };
        let tokens = OAuthTokens {
            access_token: SecretString::new("at".into()),
            refresh_token: SecretString::new("rt".into()),
            expires_at_unix: unix_now() + 3600,
            refresh_margin_secs: 300,
            scope: GMAIL_SCOPES.into(),
        };
        let (token, secret) = (token_store_key(&account.email), client_secret_store_key(&account.client_id));
        let legacy = Arc::new(TestLegacy::holding(&[
            (token.as_str(), tokens.to_secret_json().as_str().as_bytes()),
            (secret.as_str(), b"client-secret"),
        ]));
        let mut accounts = AccountsConfig::default();
        accounts.upsert_active(account);
        env.accounts.save(&accounts).unwrap();
        let key = Arc::new(TestKey::default());
        let launch = |env: &mut GmailEnv| {
            env.credentials = Arc::new(MasterKeyVault::new(dir.path().join(VAULT_FILE), key.clone()).importing(legacy.clone()));
        };

        legacy.deny.store(true, Ordering::SeqCst);
        launch(&mut env);
        let start = startup(&env, None, false);
        assert!(start.opened.is_none() && start.error.as_deref().is_some_and(|error| error.contains("refused access")));
        assert_eq!(start.accounts, accounts, "the account stays listed");
        assert!(startup(&env, None, false).opened.is_none());
        assert_eq!((legacy.asked().len(), key.requests()), (1, (0, 0)), "one request in the run, and no vault");

        legacy.deny.store(false, Ordering::SeqCst);
        launch(&mut env);
        let start = startup(&env, None, false);
        assert!(start.opened.is_some() && start.error.is_none());
        assert_eq!(start.prefill.secret_hint, "Stored securely");
        assert_eq!((legacy.asked(), key.requests()), (vec![token.clone(), token, secret], (0, 1)));
    }

    #[test]
    fn older_button_stops_immediately_and_tracks_the_current_load() {
        let dir = TempDir::new("older-button");
        let (mut cx, root) = root(&dir, Some(false));
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        click(&mut view, &mut cx, ids!(footer_settings));
        assert!(view.settings_open && !shown(&mut view, &mut cx, ids!(chrome)));
        view.view.widget(&cx, ids!(mail_settings)).borrow_mut::<MailSettingsView>().unwrap().show_tab(&mut cx, crate::settings_view::SettingsTab::Sync);
        assert!(!shown(&mut view, &mut cx, ids!(load_older)));
        view.on_reply(&mut cx, Reply::OlderAvailable(true));
        for label in ["Load all older", "Stop loading"] {
            draw_at(&mut cx, &mut view, NARROW);
            assert!(shown(&mut view, &mut cx, ids!(load_older)));
            assert_eq!(text(&mut view, &mut cx, ids!(load_older)), label);
            let load = view.view.widget(&cx, ids!(load_older)).area().rect(&cx);
            let page = view.view.widget(&cx, ids!(sync_page)).area().rect(&cx);
            assert!(load.size.x > 0.0 && load.pos.x >= page.pos.x && load.pos.x + load.size.x <= page.pos.x + page.size.x);
            assert!(load.size.y > 0.0 && load.pos.y >= page.pos.y && load.pos.y + load.size.y <= page.pos.y + page.size.y);
            assert!(view.view.widget(&cx, ids!(sidebar_footer.load_older)).is_empty());
            click(&mut view, &mut cx, ids!(load_older));
        }
        assert!(view.loading_older.is_none() && view.older_available);
        assert!(matches!(view.pending.front(), Some(Request::StopLoadOlder)));
        assert_eq!(text(&mut view, &mut cx, ids!(status)), "Loading paused");
        click(&mut view, &mut cx, ids!(load_older));
        view.on_reply(&mut cx, Reply::OlderAvailable(true));
        let current = view.loading_older.clone().unwrap();
        assert!(!current.is_cancelled());
        view.on_reply(&mut cx, Reply::OlderAvailable(false));
        assert!(current.is_cancelled() && !shown(&mut view, &mut cx, ids!(load_older)));
        view.on_reply(&mut cx, Reply::OlderAvailable(true));
        click(&mut view, &mut cx, ids!(load_older));
        view.on_reply(&mut cx, Reply::AuthRequired("expired".into()));
        assert!(view.loading_older.is_none() && !shown(&mut view, &mut cx, ids!(load_older)));
        view.shutdown(&mut cx);
    }

    #[test]
    fn saved_account_opens_the_mailbox_marks_read_and_signs_out() {
        let (_mailbox, server) = crate::gmail::source::tests::mailbox(3, 25);
        let dir = TempDir::new("mailbox-gmail");
        let (env, store) = env(&dir, Some(&server.url));
        let account = SavedAccount { email: "user@gmail.com".into(), client_id: "c.apps.googleusercontent.com".into(), has_client_secret: false, ..Default::default() };
        let tokens = OAuthTokens {
            access_token: SecretString::new("at-1".into()),
            refresh_token: SecretString::new("rt-1".into()),
            expires_at_unix: unix_now() + 3600,
            refresh_margin_secs: 300,
            scope: GMAIL_SCOPES.into(),
        };
        save_tokens(&*env.credentials, &account.email, &tokens).unwrap();
        let mut accounts = env.accounts.load().unwrap();
        accounts.upsert_active(account.clone());
        env.accounts.save(&accounts).unwrap();
        let cache = env.accounts.cache_path_for(&account.email);
        let local = env.accounts.local_db_path_for(&account.email);
        let scan = env.accounts.ai_scan_db_path_for(&account.email);
        let saved = AccountConfigStore::new(dir.path().join("accounts.json"));
        let modify = "/gmail/v1/users/me/messages/m001/modify";

        // A saved sign-in opens the mailbox and syncs it; the frame draws.
        let (mut cx, root) = root_with(env, Some(true));
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        assert_eq!(view.screen, Screen::Mailbox, "a saved sign-in opens the mailbox");
        assert!(view.view.widget(&mut cx, ids!(chrome)).visible() && !view.view.widget(&mut cx, ids!(sign_in)).visible());
        pump(&mut view, &mut cx, "the first sync", |view| view.page.hits.len() == 3);
        assert!(view.page.hits.iter().all(|hit| hit.unread), "new mail is unread");
        assert!(cache.exists(), "the cache is this account's own");
        // Its drafts and contacts open beside it, and the synced mail names
        // the people who wrote.
        assert!(local.exists() && view.caption.widget(&cx, ids!(write_btn)).visible(), "the account can write");
        pump(&mut view, &mut cx, "the correspondents", |view| tier_of(view, "an").is_some());
        assert_eq!(tier_of(&view, "an"), Some(ContactTier::IncomingHuman), "Ann wrote, and was never written to");
        // Its AI mailboxes have their scanner, idle, and their place in the sidebar.
        pump(&mut view, &mut cx, "the scanner's database", |_| scan.exists());
        assert!(view.smart.worker.is_some() && view.folder_rows.iter().any(|row| row.heading && row.name == SMART_HEADING));
        draw(&mut cx, &mut view);

        // Opening a message fetches its body and marks it read, here and at Gmail.
        let message = view.page.hits.iter().find(|hit| hit.subject == "Subject m001").cloned().unwrap();
        MailboxView::select(&mut view, &mut cx, message.clone());
        pump(&mut view, &mut cx, "the opened message", |view| {
            view.selected_message.as_ref().is_some_and(|open| !open.unread && open.body_fetched)
        });
        pump(&mut view, &mut cx, "the change at Gmail", |_| server.count("POST", modify) == 1);
        let sent = server.requests().into_iter().find(|request| request.path() == modify).unwrap().body_text();
        assert!(sent.contains("removeLabelIds") && sent.contains("UNREAD"), "{sent}");
        let open = view.selected_message.clone().unwrap();
        assert_eq!(open.attachments, ["plan.pdf"], "the full message names its attachment");
        assert!(!view.page.hits.iter().find(|hit| hit.id == message.id).unwrap().unread, "the list shows it read");
        assert!(view.view.widget(&mut cx, ids!(reader)).visible());
        draw(&mut cx, &mut view);

        // A reply is written here, in the same column, and kept here.
        click(&mut view, &mut cx, ids!(reply));
        let id = writer_id(&view);
        assert!(view.view.widget(&mut cx, ids!(writer)).visible() && !view.view.widget(&mut cx, ids!(reader)).visible());
        assert_eq!(view.view.text_input(&mut cx, ids!(compose_to)).text(), "Ann <ann@example.test>");
        assert_eq!(stored(&mut view, &id).unwrap().subject, "Re: Subject m001", "the draft is on this computer at once");
        draw(&mut cx, &mut view);

        view.set_settings(&mut cx, true);
        let card = view.view.flat_list(&cx, ids!(account_cards)).item(&mut cx, LiveId::from_str(&view.account_email()), id!(Account)).unwrap();
        let sign_out = card.button(&cx, ids!(sign_out));
        assert!(!sign_out.is_empty());
        let actions = cx.capture_actions(|cx| cx.widget_action(sign_out.widget_uid(), ButtonAction::Clicked(KeyModifiers::default())));
        dispatch(&mut view, &mut cx, &actions);
        assert!(view.view.modal(&mut cx, ids!(sign_out_modal)).is_open());
        click(&mut view, &mut cx, ids!(keep_account));
        assert!(view.signing_out.is_none() && stored(&mut view, &id).is_some());
        assert_eq!(server.count("POST", "/revoke"), 0);
        dispatch(&mut view, &mut cx, &actions);
        click(&mut view, &mut cx, ids!(delete_and_sign_out));
        pump(&mut view, &mut cx, "the sign-out", |view| view.screen == Screen::SignIn);
        assert!(view.worker.is_none(), "nothing syncs after sign-out");
        assert!(view.local.is_none() && view.rhs == RhsMode::Empty && view.active_draft.is_none(), "nothing is written after sign-out");
        assert!(!local.exists(), "the drafts and contacts are gone");
        assert!(!scan.exists() && view.smart.worker.is_none() && view.smart.gone(), "the scanner and its database are gone");
        assert!(!view.folder_rows.iter().any(|row| row.name == SMART_HEADING));
        let remote_drafts: Vec<String> = server.requests().iter().map(|request| request.path().to_owned()).filter(|path| path.contains("/drafts")).collect();
        assert!(remote_drafts.is_empty(), "a draft never goes to Gmail: {remote_drafts:?}");
        assert!(view.view.widget(&mut cx, ids!(sign_in)).visible() && !view.view.widget(&mut cx, ids!(chrome)).visible());
        assert_eq!(server.count("POST", "/revoke"), 1);
        assert!(store.get(&token_store_key("user@gmail.com")).unwrap().is_none(), "the tokens are gone");
        assert!(!cache.exists(), "the cached mail is gone");
        assert!(saved.load().unwrap().accounts.is_empty(), "the account is forgotten");
        let (env_id, env_secret) = env_client_credentials();
        assert_eq!(view.prefill, prefill(env_id.as_deref(), env_secret.is_some(), None, false));
        draw(&mut cx, &mut view);
        view.shutdown(&mut cx);
        cx.with_vm(|vm| {
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
        });
    }

    #[test]
    fn unified_rhs_writer_and_ai_panel_evaluate_in_light_and_dark_themes() {
        let dir = TempDir::new("mailbox-themes");
        for dark in [false, true] {
            let (mut cx, root) = root(&dir, Some(dark));
            let mut view = root.borrow_mut::<MailboxView>().unwrap();
            assert_eq!(view.screen, Screen::SignIn, "dark {dark}: nobody is signed in");
            assert!(view.view.widget(&mut cx, ids!(sign_in)).visible(), "dark {dark}: Connect Gmail shows");
            assert!(!view.view.widget(&mut cx, ids!(chrome)).visible(), "dark {dark}: no mailbox before sign-in");
            assert!(view.worker.is_none() && view.auth.is_none(), "dark {dark}: nothing runs before sign-in");
            // Mail has one window and no dialog to write in.
            for path in [ids!(compose_modal), ids!(compose), ids!(compose_send), ids!(compose_cancel)] {
                assert!(view.view.widget(&mut cx, path).is_empty(), "dark {dark}: {path:?} is gone");
            }
            // Every id the code addresses exists in the tree.
            for path in [
                ids!(oauth_client_id), ids!(oauth_client_secret), ids!(sign_in_google), ids!(sign_in_cancel), ids!(sign_in_copy),
                ids!(reconnect), ids!(reconnect_cancel), ids!(reconnect_copy), ids!(auth_banner_text), ids!(write_btn), ids!(reply),
                ids!(reply_all), ids!(forward), ids!(archive), ids!(trash), ids!(toggle_read), ids!(toggle_star), ids!(refresh),
                ids!(load_older), ids!(account_cards), ids!(search), ids!(folders), ids!(messages), ids!(subject), ids!(list_empty_title),
                ids!(list_empty_hint), ids!(draft_state), ids!(send_btn), ids!(keep_draft), ids!(discard_draft), ids!(writer_error),
                ids!(writer_error_text), ids!(compose_from), ids!(compose_to), ids!(compose_cc), ids!(compose_subject), ids!(compose_body),
                ids!(ai_toggle), ids!(ai_draft_reply), ids!(ai_polish), ids!(ai_shorter), ids!(ai_formal), ids!(ai_friendlier), ids!(ai_undo),
                ids!(ai_prompt_row), ids!(compose_ai_prompt), ids!(ai_generate), ids!(ai_cancel), ids!(ai_status), ids!(ai_subject),
                ids!(ai_preview_scroll), ids!(compose_ai_preview_text), ids!(ai_replace), ids!(ai_insert), ids!(ai_discard),
            ] {
                assert!(!control(&view, &cx, path).is_empty(), "dark {dark}: {path:?} is missing");
            }
            assert!(!view.view.html(&mut cx, ids!(reader.body)).is_empty(), "dark {dark}: the reader's body is missing");
            for field in [AcField::To, AcField::Cc] {
                for path in field.rows() {
                    let row = view.view.widget(&mut cx, path);
                    assert!(!row.is_empty() && !row.widget(&mut cx, ids!(ac_hit)).is_empty(), "dark {dark}: {path:?} is missing");
                }
            }
            // The writer is part of the reader's column, and starts hidden:
            // the column shows its placeholder.
            let writer = view.view.widget(&mut cx, ids!(reader_column.writer));
            assert!(!writer.is_empty() && !writer.visible(), "dark {dark}: the writer starts hidden");
            assert!(!writer.widget(&mut cx, ids!(compose_ai_bar)).is_empty(), "dark {dark}: the assistant's bar is the writer's");
            let parts: [&[LiveId]; 3] =
                [ids!(reader_column.ac_popup_to), ids!(reader_column.ac_popup_cc), ids!(reader_column.compose_ai_bar.compose_ai_preview_box)];
            for path in parts {
                let part = view.view.widget(&mut cx, path);
                assert!(!part.is_empty() && !part.visible(), "dark {dark}: {path:?} starts hidden");
            }
            assert!(view.rhs == RhsMode::Empty && view.view.widget(&mut cx, ids!(reader_placeholder)).visible());
            // The Gmail sidebar, before any mail: its places in Gmail's
            // order, with the drafts of this computer.
            let names: Vec<&str> = view.folder_rows.iter().map(|row| row.name.as_str()).collect();
            assert_eq!(
                names,
                ["MAILBOXES", "Inbox", "Starred", "Sent", "Drafts", "Archive", "Spam", "Trash", "Unread", "Attachments", "All Mail"]
            );
            assert_eq!((view.filter.as_str(), view.filter_title.as_str()), ("kind:inbox", "Inbox"));

            // The writer with everything it can show draws without an
            // error: suggestions under To, the assistant's prompt line and a
            // suggestion in its preview; then the list of drafts.
            writing(&mut view, &mut cx, &[seen("s1", true, "user@gmail.com", "Ann Lee <ann@example.test>, Bob <bob@example.test>")]);
            click(&mut view, &mut cx, ids!(write_btn));
            assert!(writer.visible() && !view.view.widget(&mut cx, ids!(reader_placeholder)).visible(), "dark {dark}: the writer shows");
            focus(&mut view, &mut cx, ids!(compose_to));
            type_into(&mut view, &mut cx, ids!(compose_to), "b");
            assert!(view.view.widget(&mut cx, ids!(ac_popup_to)).visible() && !view.view.widget(&mut cx, ids!(ac_popup_cc)).visible());
            type_into(&mut view, &mut cx, ids!(compose_body), "see you friday");
            click(&mut view, &mut cx, ids!(ai_toggle));
            assert!(view.view.widget(&mut cx, ids!(ai_prompt_row)).visible(), "dark {dark}: the prompt line opens");
            view.ai = Some(MockComposeAi::replying("See you on Friday.").boxed());
            click(&mut view, &mut cx, ids!(ai_polish));
            draw(&mut cx, &mut view);
            for _ in 0..8 {
                view.poll(&mut cx);
            }
            assert!(view.view.widget(&mut cx, ids!(ai_replace)).visible(), "dark {dark}: the suggestion is ready");
            draw(&mut cx, &mut view);
            click(&mut view, &mut cx, ids!(keep_draft));
            let drafts = view.folder_rows.iter().find(|row| row.key == LOCAL_DRAFTS_KEY).cloned().unwrap();
            view.select_folder(&mut cx, drafts);
            assert!(!writer.visible() && view.draft_shown.len() == 1, "dark {dark}: the kept draft is listed");
            draw(&mut cx, &mut view);
            view.shutdown(&mut cx);
            cx.with_vm(|vm| {
                let errors = vm.take_errors();
                assert!(errors.is_empty(), "dark {dark}: {errors:?}");
            });
        }
    }

    /// A 4x4 PNG, every pixel `rgba(200, 30, 40, 255)`.
    const LOGO_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR4nGM4IafxHxkzkC4AAFaoINHFgNW/AAAAAElFTkSuQmCC";

    #[test]
    fn html_mail_reads_on_paper_with_whole_links_and_counted_blocked_content() {
        let dir = TempDir::new("rich-reader");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        let url = "https://safe.example/a/very/long/path/that/goes/on/and/on?campaign=spring&utm_source=newsletter&id=1234567890#section-2";
        MailboxView::select(&mut view, &mut cx, Arc::new(MessageSummary { id: 7, subject: "Spring news".into(), from: "news@example.test".into(), ..Default::default() }));
        view.on_reply(&mut cx, Reply::Body { id: 7, text: Arc::new("<p>Spring news</p>".into()) });
        assert!(shown(&mut view, &mut cx, ids!(plain_body)) && !shown(&mut view, &mut cx, ids!(html_paper)));
        let rich = Arc::new(RichBody {
            html: format!(r##"<table bgcolor="#ffeecc"><tr><td><a href="{url}">Read more</a></td></tr></table><img src="https://track.invalid/p.gif"><img src="cid:logo@test">"##),
            inline_parts: vec![crate::source::InlinePart { content_id: "logo@test".into(), bytes: makepad_base64::base64_decode(LOGO_PNG.as_bytes()).unwrap() }],
        });
        view.on_reply(&mut cx, Reply::RichBody { id: 7, rich: rich.clone() });
        assert!(shown(&mut view, &mut cx, ids!(html_paper)) && !shown(&mut view, &mut cx, ids!(plain_body)));
        assert!(text(&mut view, &mut cx, ids!(reader.body)).contains("Spring news"), "the sanitized text stays for quoting");

        // The view lays the message out off the UI thread once a frame gives it its width.
        let rich_view = view.view.widget(&mut cx, ids!(rich_body)).as_static_html_view();
        let paper = view.view.view(&mut cx, ids!(html_paper));
        let paper_color = |cx: &mut Cx| {
            let paper = paper.borrow().unwrap();
            paper.show_bg.then(|| {
                let mut color = [0.0; 4];
                paper.draw_bg.get_instance(cx, id!(color), &mut color);
                color.map(|v| (v * 255.0).round() as u8)
            })
        };
        let wait_for = |cx: &mut Cx, view: &mut MailboxView, mode| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while rich_view.color_scheme() != Some(mode) {
                assert!(Instant::now() < deadline, "the HTML mail was never laid out in {mode:?}");
                std::thread::sleep(Duration::from_millis(1));
                let actions = cx.capture_actions(|cx| view.view.handle_event(cx, &Event::Signal, &mut Scope::empty()));
                view.actions(cx, &actions);
            }
            assert!(shown(view, cx, ids!(rich_tools)));
        };
        draw(&mut cx, &mut view);
        assert_eq!(paper_color(&mut cx), None);
        assert!(!shown(&mut view, &mut cx, ids!(rich_tools)));
        wait_for(&mut cx, &mut view, AUTO_DARK);
        let dark = Some([0x1b, 0x1f, 0x26, 255]);
        assert_eq!(paper_color(&mut cx), dark);
        assert_eq!(text(&mut view, &mut cx, ids!(paper_toggle)), "Original");
        assert!(shown(&mut view, &mut cx, ids!(blocked_pill)));
        assert_eq!(text(&mut view, &mut cx, ids!(blocked_text)), "1 external resource blocked");
        assert_eq!(rich_view.blocked_remote_resources(), 1);

        let requests = view.pending.len();
        let prepared = rich_view.borrow().unwrap().document().unwrap().prepared.clone();
        click(&mut view, &mut cx, ids!(paper_toggle));
        assert_eq!(paper_color(&mut cx), dark, "no white surround until Original is ready");
        wait_for(&mut cx, &mut view, ColorSchemeMode::Original);
        assert_eq!(paper_color(&mut cx), Some([255; 4]));
        assert_eq!(text(&mut view, &mut cx, ids!(paper_toggle)), "Auto Dark");
        for _ in 0..3 {
            click(&mut view, &mut cx, ids!(paper_toggle));
        }
        wait_for(&mut cx, &mut view, AUTO_DARK);
        assert_eq!(paper_color(&mut cx), dark);
        assert_eq!(view.pending.len(), requests, "switching paper never requests mail");
        assert!(Arc::ptr_eq(&prepared, &rich_view.borrow().unwrap().document().unwrap().prepared));

        let uid = view.view.widget(&mut cx, ids!(rich_body)).widget_uid();
        let act = |view: &mut MailboxView, cx: &mut Cx, action: makepad_web_static_html::StaticHtmlAction| {
            let actions = cx.capture_actions(|cx| cx.widget_action(uid, action));
            view.actions(cx, &actions);
        };
        act(&mut view, &mut cx, makepad_web_static_html::StaticHtmlAction::HoverUrl(Some(url.into())));
        assert!(shown(&mut view, &mut cx, ids!(link_bar)));
        assert_eq!(text(&mut view, &mut cx, ids!(link_bar_text)), url, "the whole address, never shortened");
        act(&mut view, &mut cx, makepad_web_static_html::StaticHtmlAction::HoverUrl(None));
        assert!(!shown(&mut view, &mut cx, ids!(link_bar)));
        act(&mut view, &mut cx, makepad_web_static_html::StaticHtmlAction::LinkClicked(url.into()));
        assert!(!view.status.contains("could not be opened"), "{}", view.status);

        // The next message is plain text: no paper, link bar or notice is left of this one.
        act(&mut view, &mut cx, makepad_web_static_html::StaticHtmlAction::HoverUrl(Some(url.into())));
        click(&mut view, &mut cx, ids!(paper_toggle));
        MailboxView::select(&mut view, &mut cx, Arc::new(MessageSummary { id: 8, subject: "Plain".into(), ..Default::default() }));
        view.on_reply(&mut cx, Reply::Body { id: 8, text: Arc::new("<p>Just text</p>".into()) });
        view.on_reply(&mut cx, Reply::RichBody { id: 7, rich });
        act(&mut view, &mut cx, makepad_web_static_html::StaticHtmlAction::Loaded { blocked_remote_resources: 1, truncated: false });
        let expected: [(&[LiveId], bool); 5] = [(ids!(plain_body), true), (ids!(html_paper), false), (ids!(link_bar), false), (ids!(blocked_pill), false), (ids!(rich_tools), false)];
        for (id, visible) in expected {
            assert_eq!(shown(&mut view, &mut cx, id), visible, "{id:?}");
        }

        MailboxView::select(&mut view, &mut cx, Arc::new(MessageSummary { id: 9, ..Default::default() }));
        view.on_reply(&mut cx, Reply::RichBody { id: 9, rich: Arc::new(RichBody { html: "<p>Third</p>".into(), inline_parts: vec![] }) });
        assert_eq!(paper_color(&mut cx), None);
        draw(&mut cx, &mut view);
        wait_for(&mut cx, &mut view, ColorSchemeMode::Original);
        assert_eq!(paper_color(&mut cx), Some([255; 4]), "the last choice carries to the next message");
        view.settings_action(&mut cx, MailSettingsAction::AutoDark(true));
        wait_for(&mut cx, &mut view, AUTO_DARK);
        assert_eq!(paper_color(&mut cx), dark);
        assert!(!shown(&mut view, &mut cx, ids!(blocked_pill)));

        // A mailto: link writes a new message with what it fills in.
        act(&mut view, &mut cx, makepad_web_static_html::StaticHtmlAction::LinkClicked(
            "mailto:sales@example.test?subject=Spring%20order&cc=boss@example.test&body=Two%20boxes%0D%0Aplease".into()));
        let draft = view.active_draft.clone().expect("a new message");
        assert_eq!((draft.to.as_str(), draft.cc.as_str(), draft.subject.as_str(), draft.body_plain.as_str()),
            ("sales@example.test", "boss@example.test", "Spring order", "Two boxes\nplease"));
        assert!(matches!(view.rhs, RhsMode::Writer { .. }));
        view.shutdown(&mut cx);
    }

    #[test]
    fn message_links_go_to_a_browser_or_a_new_message_and_nothing_else() {
        let web = "https://safe.example/full/path?x=1&y=2#frag";
        assert_eq!(link_target(web), Some(LinkTarget::Web(web.into())));
        assert_eq!(link_target(" HTTP://a.example/ "), Some(LinkTarget::Web("HTTP://a.example/".into())));
        assert_eq!(link_target("mailto:a@example.test,b@example.test?to=c@example.test&subject=Hi%20there&bcc=hidden@example.test"),
            Some(LinkTarget::Mail { to: "a@example.test,b@example.test, c@example.test".into(), cc: String::new(), subject: "Hi there".into(), body: String::new() }));
        assert_eq!(link_target("MAILTO:?subject=x"), Some(LinkTarget::Mail { to: String::new(), cc: String::new(), subject: "x".into(), body: String::new() }));
        for refused in ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "ftp://a.example/", "//a.example/", "cid:logo"] {
            assert_eq!(link_target(refused), None, "{refused}");
        }
    }

    #[test]
    fn only_document_and_media_paths_are_opened() {
        use std::path::Path;
        for ext in ["exe", "CMD", "bat", "ps1", "vbs", "js", "msi", "lnk", "scr", "com",
                    "command", "sh", "scpt", "terminal", "pkg", "dmg", "desktop", "url", ""] {
            assert!(!may_open_attachment(Path::new(&format!("report.pdf.{ext}"))));
        }
        assert!(may_open_attachment(Path::new("report.PDF")));
        #[cfg(unix)]
        assert_eq!(attachment_url(Path::new("/Mail/Zoë #1%.pdf")), "file:///Mail/Zo%C3%AB%20%231%25.pdf");
    }

    #[test]
    fn replying_to_own_sent_mail_keeps_quoted_to_and_cc() {
        let json = br#"{"id":"sent","payload":{"headers":[{"name":"From","value":"user@gmail.com"},
            {"name":"To","value":"\"Doe, Jane\" <jane@example.test>"},{"name":"Cc","value":"bob@example.test"}]}}"#;
        let mail = crate::gmail::parse::parse_full_message(json, &Default::default()).unwrap();
        let dir = TempDir::new("own-reply");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        view.selected_message = Some(Arc::new(MessageSummary {
            from: mail.from, to: mail.to, cc: mail.cc, ..Default::default()
        }));
        view.answer_selected(&mut cx, DraftKind::ReplyAll);
        let draft = view.active_draft.as_ref().unwrap();
        assert_eq!(draft.to, r#""Doe, Jane" <jane@example.test>"#);
        assert_eq!(draft.cc, "bob@example.test");
        let outgoing = draft.to_outgoing("user@gmail.com").unwrap();
        let raw = String::from_utf8(crate::mime::build_rfc5322_message(&outgoing).unwrap()).unwrap();
        assert!(raw.contains(r#"To: "Doe, Jane" <jane@example.test>"#) && raw.contains("Cc: bob@example.test"));
        view.shutdown(&mut cx);
    }

    #[test]
    fn sign_in_validation_and_env_prefill() {
        // A Client ID is checked before anything is started.
        assert!(validate_client_id("  ").unwrap_err().contains("Paste the Client ID"));
        for wrong in ["my-client", "123 456.apps.googleusercontent.com", ".apps.googleusercontent.com", "https://x.apps.googleusercontent.com"] {
            assert!(validate_client_id(wrong).unwrap_err().contains(".apps.googleusercontent.com"), "{wrong}");
        }
        assert_eq!(
            validate_client_id(" 1234-ab_c9.apps.googleusercontent.com\n").as_deref(),
            Ok("1234-ab_c9.apps.googleusercontent.com")
        );

        // The form starts from the environment, then the saved account; a
        // known secret is named, never shown.
        let saved = SavedAccount { email: "user@gmail.com".into(), client_id: "saved.apps.googleusercontent.com".into(), has_client_secret: true, ..Default::default() };
        let from_env = prefill(Some("env.apps.googleusercontent.com"), true, Some(&saved), true);
        assert_eq!((from_env.client_id.as_str(), from_env.secret_hint), ("env.apps.googleusercontent.com", "From environment"));
        let from_saved = prefill(None, false, Some(&saved), true);
        assert_eq!((from_saved.client_id.as_str(), from_saved.secret_hint), ("saved.apps.googleusercontent.com", "Stored securely"));
        assert_eq!(prefill(None, false, None, false), Prefill { client_id: String::new(), secret_hint: "Client secret" });

        // In the widget: an empty Client ID says what to do and starts nothing.
        let dir = TempDir::new("mailbox-sign-in");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        view.view.text_input(&mut cx, ids!(oauth_client_id)).set_text(&mut cx, "");
        click(&mut view, &mut cx, ids!(sign_in_google));
        assert!(view.auth.is_none(), "no listener is bound and no browser opened");
        assert!(view.view.widget(&mut cx, ids!(sign_in_error)).visible());
        assert!(view.view.label(&mut cx, ids!(sign_in_error)).text().contains("Paste the Client ID"));
        assert!(!view.view.widget(&mut cx, ids!(sign_in_cancel)).visible(), "nothing to cancel");
        // The same for an id that is not Google's.
        view.view.text_input(&mut cx, ids!(oauth_client_id)).set_text(&mut cx, "not-a-client-id");
        click(&mut view, &mut cx, ids!(sign_in_google));
        assert!(view.auth.is_none());
        assert!(view.view.label(&mut cx, ids!(sign_in_error)).text().contains("Google Cloud Console"));
        assert!(!dir.path().join("accounts.json").exists(), "nothing was saved");
        for (id, matches) in [(Some("same"), true), (None, false), (Some("other"), false)] {
            let secret = Some(SecretString::new("test secret".into()));
            assert_eq!(matching_env_secret("same", (id.map(str::to_owned), secret)).is_some(), matches);
        }

        let secret = view.view.text_input(&mut cx, ids!(oauth_client_secret));
        secret.set_text(&mut cx, "typed secret");
        view.view.text_input(&mut cx, ids!(oauth_client_id)).set_text(&mut cx, "c.apps.googleusercontent.com");
        view.begin_sign_in(&mut cx, false);
        assert_eq!(secret.text(), "typed secret", "the secret remains available for a browser retry");
        let cancel = view.auth.as_ref().unwrap().cancel.clone();
        pump(&mut view, &mut cx, "the sign-in page", |v| v.auth.as_ref().is_some_and(|job| job.url.is_some()));
        let sheet = view.view.widget(&mut cx, ids!(oauth_sheet)).as_oauth_sheet();
        assert!(sheet.is_open(), "the sign-in opens in the sheet, not in a browser");
        assert!(!view.view.widget(&mut cx, ids!(sign_in_error)).visible());
        assert_eq!(view.view.label(&mut cx, ids!(sign_in_status)).text(), SIGNING_IN_IN_SHEET);
        assert!(view.view.widget(&mut cx, ids!(sign_in_copy)).visible());
        // Continuing in a browser closes the sheet; here the browser cannot start.
        let actions = cx.capture_actions(|cx| cx.widget_action(sheet.widget_uid(), OAuthSheetAction::OpenInBrowser));
        view.actions(&mut cx, &actions);
        assert!(!sheet.is_open());
        assert!(view.view.label(&mut cx, ids!(sign_in_error)).text().contains("Could not open"));
        assert!(view.view.widget(&mut cx, ids!(sign_in_copy)).visible());
        view.cancel_sign_in(&mut cx);
        assert!(cancel.is_cancelled() && secret.text().is_empty());
        assert!(!view.view.widget(&mut cx, ids!(sign_in_copy)).visible());

        // Reconnecting to a new account must invalidate old numeric row ids.
        writing(&mut view, &mut cx, &[]);
        let row = Arc::new(MessageSummary { id: 7, ..Default::default() });
        view.selected = Some(row.id);
        view.selected_message = Some(row);
        view.rhs = RhsMode::Reader;
        view.show_rhs(&mut cx);
        secret.set_text(&mut cx, "typed secret");
        let (tx, events) = mpsc::channel();
        let cancel = CancelToken::new();
        view.auth = Some(AuthJob { cancel: cancel.clone(), events, url: None, handoff: None, launching: None });
        let mut other = view.account.clone().unwrap();
        other.email = "other@example.test".into();
        tx.send(AuthEvent::Done(Ok(other))).unwrap();
        view.poll_gmail(&mut cx);
        assert!(cancel.is_cancelled() && secret.text().is_empty());
        assert!(view.selected.is_none() && view.selected_message.is_none() && view.rhs == RhsMode::Empty);
        assert!(!view.view.widget(&mut cx, ids!(reader)).visible());
        view.shutdown(&mut cx);
    }

    #[test]
    fn unconfirmed_send_checks_sent_and_never_queues_a_second_copy() {
        let dir = TempDir::new("unknown");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        view.write_new(&mut cx);
        type_into(&mut view, &mut cx, ids!(compose_to), "sample@example.test");
        type_into(&mut view, &mut cx, ids!(compose_body), "Once only.");
        view.send_draft(&mut cx);
        let id = writer_id(&view);
        let Some(Request::Send { message, .. }) = view.pending.pop_back() else { panic!("no submission") };
        let expected = message.message_id;
        assert_eq!(view.local.as_mut().unwrap().submission(&id).unwrap(), Some(Submission::Pending(expected.clone())));
        assert!(!view.request_close(&mut cx));
        view.begin_sign_out(&mut cx, true);
        assert!(view.signing_out.is_none());
        view.on_reply(&mut cx, Reply::Delivery {
            draft_id: Some(id.clone()), outcome: SendOutcome::Uncertain("Connection lost".into()),
        });
        let error = view.view.label(&mut cx, ids!(writer_error_text)).text();
        assert!(error.contains("unconfirmed") && !error.contains("Not sent"));
        let server = MockServer::start(move |request| {
            assert_eq!(request.field("q").unwrap(), format!("rfc822msgid:{}", expected.trim_matches(['<', '>'])));
            assert_eq!(request.field("labelIds").as_deref(), Some("SENT"));
            MockResponse::json(200, r#"{"messages":[{"id":"verified"}]}"#)
        });
        view.gmail_client = Some(crate::gmail::client::tests::test_client(&server.url, "a"));
        view.send_draft(&mut cx);
        view.send_draft(&mut cx);
        pump(&mut view, &mut cx, "check Sent", |view| view.sending.is_none() && view.checking_sent.is_none());
        assert_eq!(server.requests().len(), 1);
        assert!(view.pending.iter().all(|request| !matches!(request, Request::Send { .. })));
        assert!(stored(&mut view, &id).is_none());
        view.shutdown(&mut cx);
    }

    #[test]
    fn partial_delivery_keeps_only_refused_recipients_for_a_new_submission() {
        let dir = TempDir::new("partial");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        view.write_new(&mut cx);
        type_into(&mut view, &mut cx, ids!(compose_to), "a@example.test");
        type_into(&mut view, &mut cx, ids!(compose_cc), "b@example.test");
        type_into(&mut view, &mut cx, ids!(compose_body), "Once per recipient.");
        view.send_draft(&mut cx);
        let id = writer_id(&view);
        let Some(Request::Send { message, .. }) = view.pending.pop_back() else { panic!("no submission") };
        view.delivered(&mut cx, Some(&id), SendOutcome::Accepted {
            key: None, accepted: vec!["a@example.test".into()], rejected: vec!["b@example.test".into()],
        });
        let saved = stored(&mut view, &id).unwrap();
        assert_eq!(saved.to, "b@example.test");
        assert!(saved.cc.is_empty() && !view.delivery_locked && !view.sending_active());
        assert_eq!(saved.body_plain, "Once per recipient.");
        assert_eq!(view.local.as_mut().unwrap().submission(&id).unwrap(), None);
        assert!(view.pending.iter().all(|request| !matches!(request, Request::Send { .. })));
        view.send_draft(&mut cx);
        let Some(Request::Send { message: next, .. }) = view.pending.pop_back() else { panic!("no retry") };
        assert_eq!(next.recipients().unwrap(), ["b@example.test"]);
        assert_ne!(next.message_id, message.message_id);
        view.delivered(&mut cx, Some(&id), SendOutcome::Refused("Refused".into()));
        view.shutdown(&mut cx);
    }

    #[test]
    fn broader_ai_access_requires_disclosure_for_every_turn() {
        let dir = TempDir::new("ai-consent");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        let mock = MockComposeAi::replying("ok");
        view.ai = Some(mock.boxed());
        view.write_new(&mut cx);
        click(&mut view, &mut cx, ids!(ai_toggle));
        view.view.text_input(&mut cx, ids!(compose_ai_prompt)).set_text(&mut cx, "Rewrite");
        click(&mut view, &mut cx, ids!(ai_lan));
        assert!(view.view.modal(&mut cx, ids!(ai_lan_modal)).is_open());
        click(&mut view, &mut cx, ids!(ai_stay_local));
        assert!(mock.0.borrow().turns.is_empty());
        click(&mut view, &mut cx, ids!(ai_lan));
        click(&mut view, &mut cx, ids!(ai_lan_once));
        view.stop_ai(&mut cx);
        click(&mut view, &mut cx, ids!(ai_generate));
        assert_eq!(mock.0.borrow().lan_turns, [0]);
        assert_eq!(mock.0.borrow().turns.len(), 2);
        view.shutdown(&mut cx);
    }

    #[test]
    fn unsaved_draft_vetoes_polite_close_and_survives_recovery() {
        let dir = TempDir::new("polite-close");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        view.write_new(&mut cx);
        type_into(&mut view, &mut cx, ids!(compose_body), "Recover me");
        let id = writer_id(&view);
        let store = view.local.take();
        assert!(!view.request_close(&mut cx) && view.draft_dirty);
        assert_eq!(writer_id(&view), id);
        view.local = store;
        assert!(view.request_close(&mut cx));
        assert_eq!(stored(&mut view, &id).unwrap().body_plain, "Recover me");
        view.shutdown(&mut cx);
    }

    #[test]
    fn write_reply_autosave_and_send_lifecycle_state_machine() {
        let dir = TempDir::new("mailbox-writer");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        // Nobody is signed in: there is nothing to write on.
        click(&mut view, &mut cx, ids!(write_btn));
        assert!(view.rhs == RhsMode::Empty && view.active_draft.is_none(), "no draft without an account");
        writing(
            &mut view,
            &mut cx,
            &[
                seen("s1", true, "user@gmail.com", "Ann Lee <ann@example.test>, Bob <bob@example.test>"),
                seen("s2", true, "user@gmail.com", "Ann Lee <ann@example.test>"),
                seen("r1", false, "Andy Stone <andy@example.test>", "user@gmail.com"),
                seen("r2", false, "Cara <cara@example.test>", "user@gmail.com"),
            ],
        );
        let text = |view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]| view.view.text_input(cx, id).text();
        let label = |view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]| control(view, cx, id).text();
        let shows = |view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]| control(view, cx, id).visible();
        let sends = |view: &MailboxView| view.pending.iter().filter(|request| matches!(request, Request::Send { .. })).count();

        // Write: a draft in the store at once, and the writer where the
        // reader was. Writing again leaves no empty draft behind.
        click(&mut view, &mut cx, ids!(write_btn));
        let first = writer_id(&view);
        assert!(stored(&mut view, &first).is_some() && sidebar_drafts(&view) == 1, "the new draft is kept at once");
        assert!(shows(&mut view, &mut cx, ids!(writer)) && shows(&mut view, &mut cx, ids!(send_btn)) && !shows(&mut view, &mut cx, ids!(reader)));
        assert!(!shows(&mut view, &mut cx, ids!(ai_draft_reply)), "nothing to reply to");
        assert_eq!(label(&mut view, &mut cx, ids!(draft_state)), "Local draft · Saved · Never synced to Gmail");
        assert_eq!(label(&mut view, &mut cx, ids!(compose_from)), "user@gmail.com");
        assert_eq!(focus_wanted(&view), ids!(compose_to), "typing starts with the recipient");
        click(&mut view, &mut cx, ids!(write_btn));
        let id = writer_id(&view);
        assert!(id != first && stored(&mut view, &first).is_none() && stored_count(&mut view) == 1, "the untouched draft went");

        // Typing a name suggests the people written to first; the keys move
        // through them and take one, and the field keeps what was typed before.
        focus(&mut view, &mut cx, ids!(compose_to));
        type_into(&mut view, &mut cx, ids!(compose_to), "an");
        let emails: Vec<&str> = view.ac.matches.iter().map(|choice| choice.email.as_str()).collect();
        assert_eq!(emails, ["ann@example.test", "andy@example.test"], "written to comes before only heard from");
        assert!(shows(&mut view, &mut cx, ids!(ac_popup_to)) && !shows(&mut view, &mut cx, ids!(ac_popup_cc)));
        assert!(shows(&mut view, &mut cx, ids!(ac_popup_to.ac1)) && !shows(&mut view, &mut cx, ids!(ac_popup_to.ac2)), "a row per suggestion");
        assert_eq!(view.view.widget(&mut cx, ids!(ac_popup_to.ac0)).label(&mut cx, ids!(ac_badge)).text(), "Sent");
        assert_eq!(view.view.widget(&mut cx, ids!(ac_popup_to.ac1)).label(&mut cx, ids!(ac_badge)).text(), "Inbox");
        assert!(key(&mut view, &mut cx, KeyCode::ArrowDown) && view.ac.index == 1);
        assert!(key(&mut view, &mut cx, KeyCode::ArrowDown) && view.ac.index == 0, "past the last is the first");
        assert!(key(&mut view, &mut cx, KeyCode::ArrowUp) && view.ac.index == 1, "before the first is the last");
        assert!(!view.writer_key(&mut cx, KeyCode::ArrowDown, &KeyModifiers { shift: true, ..Default::default() }), "a selection key is the field's");
        assert!(key(&mut view, &mut cx, KeyCode::Escape) && view.ac.matches.is_empty() && !shows(&mut view, &mut cx, ids!(ac_popup_to)));
        assert!(!key(&mut view, &mut cx, KeyCode::ReturnKey), "with no suggestions the keys are the field's");
        type_into(&mut view, &mut cx, ids!(compose_to), "an");
        assert!(key(&mut view, &mut cx, KeyCode::Tab));
        assert_eq!(text(&mut view, &mut cx, ids!(compose_to)), "Ann Lee <ann@example.test>, ");
        assert!(view.ac.matches.is_empty() && focus_wanted(&view) == ids!(compose_to), "the next address is typed in the same field");
        // Arrow down where nothing is typed: whom the person writes to, less
        // who is in the field already. A press on a row wins over the blur
        // it arrives with.
        assert!(key(&mut view, &mut cx, KeyCode::ArrowDown));
        let emails: Vec<&str> = view.ac.matches.iter().map(|choice| choice.email.as_str()).collect();
        assert_eq!(emails, ["bob@example.test"], "only people written to, and not Ann again");
        let (field, hit) = (view.view.text_input(&mut cx, ids!(compose_to)), view.view.widget(&mut cx, ids!(ac_popup_to.ac0)).button(&mut cx, ids!(ac_hit)));
        let actions = cx.capture_actions(|cx| {
            cx.widget_action(field.widget_uid(), TextInputAction::KeyFocusLost);
            cx.widget_action(hit.widget_uid(), ButtonAction::Clicked(KeyModifiers::default()));
        });
        view.actions(&mut cx, &actions);
        assert_eq!(text(&mut view, &mut cx, ids!(compose_to)), "Ann Lee <ann@example.test>, Bob <bob@example.test>, ");
        // Cc has suggestions of its own, and only one field shows them.
        focus(&mut view, &mut cx, ids!(compose_cc));
        type_into(&mut view, &mut cx, ids!(compose_cc), "car");
        assert!(shows(&mut view, &mut cx, ids!(ac_popup_cc)) && !shows(&mut view, &mut cx, ids!(ac_popup_to)));
        assert_eq!(tier_of(&view, "car"), Some(ContactTier::IncomingHuman), "Cara was never written to");
        assert!(key(&mut view, &mut cx, KeyCode::ReturnKey));
        assert_eq!(text(&mut view, &mut cx, ids!(compose_cc)), "Cara <cara@example.test>, ");

        // What is typed is saved after a pause, not with every key.
        type_into(&mut view, &mut cx, ids!(compose_subject), "Plans");
        type_into(&mut view, &mut cx, ids!(compose_body), "Shall we meet on Friday?");
        assert!(view.draft_dirty && view.autosave_at.is_some(), "the save waits for a pause");
        assert_eq!(label(&mut view, &mut cx, ids!(draft_state)), "Local draft · Saving… · Never synced to Gmail");
        assert_eq!(stored(&mut view, &id).unwrap().subject, "", "nothing was written while typing");
        view.autosave_at = Some(Instant::now());
        view.poll(&mut cx);
        let saved = stored(&mut view, &id).unwrap();
        assert_eq!((saved.to.as_str(), saved.subject.as_str(), saved.body_plain.as_str()), (
            "Ann Lee <ann@example.test>, Bob <bob@example.test>, ",
            "Plans",
            "Shall we meet on Friday?"
        ));
        assert!(!view.draft_dirty && view.autosave_at.is_none());
        assert_eq!(label(&mut view, &mut cx, ids!(draft_state)), "Local draft · Saved · Never synced to Gmail");
        assert_eq!(view.draft_rows[0].subject_display, "Plans", "the list of drafts follows");

        // An address that is none stops the send, in words, in the writer.
        type_into(&mut view, &mut cx, ids!(compose_to), "Ann Lee <ann@example.test>, bob at example");
        click(&mut view, &mut cx, ids!(send_btn));
        assert!(sends(&view) == 0 && view.sending.is_none() && shows(&mut view, &mut cx, ids!(writer_error)), "nothing is sent to a wrong address");
        assert!(label(&mut view, &mut cx, ids!(writer_error_text)).contains("bob at example"), "{}", label(&mut view, &mut cx, ids!(writer_error_text)));
        // Send goes out once, however often it is pressed, with its draft's
        // id; the draft stays until Gmail has the message.
        type_into(&mut view, &mut cx, ids!(compose_to), "Ann Lee <ann@example.test>, Bob <bob@example.test>, ");
        click(&mut view, &mut cx, ids!(send_btn));
        click(&mut view, &mut cx, ids!(send_btn));
        assert!(sends(&view) == 1 && !shows(&mut view, &mut cx, ids!(writer_error)), "one send per draft");
        let Some(Request::Send { draft_id, message }) = view.pending.iter().find(|request| matches!(request, Request::Send { .. })) else { panic!() };
        assert_eq!((draft_id.as_deref(), message.from.as_str(), message.cc.as_str()), (Some(id.as_str()), "user@gmail.com", "Cara <cara@example.test>"));
        assert_eq!(label(&mut view, &mut cx, ids!(draft_state)), "Sending… · Never synced to Gmail");
        assert!(stored(&mut view, &id).is_some(), "a message on its way is still a draft");
        click(&mut view, &mut cx, ids!(discard_draft));
        assert!(stored(&mut view, &id).is_some() && view.active_draft.is_some(), "and cannot be discarded under the send");
        // Gmail refuses: the draft is as it was, the reason is in the
        // writer, and Send works again.
        view.pending.clear();
        view.on_reply(&mut cx, Reply::SendError { draft_id: Some(id.clone()), message: "Gmail is unreachable".into() });
        assert!(view.sending.is_none() && writer_id(&view) == id && stored(&mut view, &id).unwrap().subject == "Plans");
        assert_eq!(label(&mut view, &mut cx, ids!(writer_error_text)), "Not sent. Gmail is unreachable");
        assert_eq!(label(&mut view, &mut cx, ids!(draft_state)), "Local draft · Saved · Never synced to Gmail");
        // Gmail accepts: the draft goes, the writer closes, and the people
        // it went to are people the person writes to.
        click(&mut view, &mut cx, ids!(send_btn));
        assert!(sends(&view) == 1 && view.sending.is_some());
        view.on_reply(&mut cx, Reply::Delivery { draft_id: Some(id.clone()), outcome: SendOutcome::Accepted {
            key: Some("sent-1".into()), accepted: vec!["ann@example.test".into()], rejected: Vec::new(),
        }});
        assert!(stored(&mut view, &id).is_none() && stored_count(&mut view) == 0 && sidebar_drafts(&view) == 0, "a sent message is no draft");
        assert!(view.rhs == RhsMode::Empty && view.sending.is_none() && view.active_draft.is_none() && !shows(&mut view, &mut cx, ids!(writer)));
        assert_eq!(view.status, "Email sent");
        assert_eq!(tier_of(&view, "car"), Some(ContactTier::Outgoing), "Cara was written to now");

        // Reply All on the open message: the sender, the others in Cc
        // without the person, the subject with one Re:, the thread, and the
        // message quoted below.
        let message = MessageSummary {
            id: 7,
            message_id: "<m1@example.test>".into(),
            subject: "Re: Plans for Friday".into(),
            from: "Ann Lee <ann@example.test>".into(),
            to: "user@gmail.com, sam@example.test Cy <cy@example.test>".into(),
            cc: "Cy <cy@example.test>".into(),
            thread_id: "thread-1".into(),
            date: 1_733_300_000,
            ..Default::default()
        };
        view.selected = Some(message.id);
        view.selected_message = Some(Arc::new(message));
        view.shown_body = Some((7, Arc::new("<p>Can you come on Friday?</p>".to_owned())));
        view.rhs = RhsMode::Reader;
        view.show_rhs(&mut cx);
        assert!(shows(&mut view, &mut cx, ids!(reply_all)) && shows(&mut view, &mut cx, ids!(forward)) && !shows(&mut view, &mut cx, ids!(send_btn)));
        click(&mut view, &mut cx, ids!(reply_all));
        let reply = writer_id(&view);
        assert!(!shows(&mut view, &mut cx, ids!(reply_all)) && shows(&mut view, &mut cx, ids!(send_btn)), "the writer's actions took the reader's place");
        assert_eq!(text(&mut view, &mut cx, ids!(compose_to)), "Ann Lee <ann@example.test>");
        assert_eq!(text(&mut view, &mut cx, ids!(compose_cc)), "sam@example.test, Cy <cy@example.test>", "the others, each once, without the person");
        assert_eq!(text(&mut view, &mut cx, ids!(compose_subject)), "Re: Plans for Friday", "no second Re:");
        let quoted = text(&mut view, &mut cx, ids!(compose_body));
        assert!(quoted.starts_with("\n\n") && quoted.contains("Ann Lee <ann@example.test> wrote:\n> Can you come on Friday?"), "{quoted:?}");
        let draft = view.active_draft.clone().unwrap();
        assert_eq!((draft.kind, draft.thread_id.as_str(), draft.in_reply_to.as_str()), (DraftKind::ReplyAll, "thread-1", "<m1@example.test>"));
        assert_eq!(draft.reply_context.as_ref().map(|context| context.orig_body_excerpt.as_str()), Some("Can you come on Friday?"));
        assert!(stored(&mut view, &reply).is_some() && focus_wanted(&view) == ids!(compose_body), "addressed already: typing starts in the text");

        // The assistant drafts the reply beside the draft, never in it.
        let mock = MockComposeAi::replying("Yes, I will be there.");
        view.ai = Some(mock.boxed());
        assert!(shows(&mut view, &mut cx, ids!(ai_draft_reply)) && !shows(&mut view, &mut cx, ids!(compose_ai_preview_box)));
        click(&mut view, &mut cx, ids!(ai_polish));
        assert!(mock.0.borrow().turns.is_empty() && label(&mut view, &mut cx, ids!(ai_status)).contains("Write a few words first"), "nothing to polish yet");
        click(&mut view, &mut cx, ids!(ai_draft_reply));
        assert!(shows(&mut view, &mut cx, ids!(compose_ai_preview_box)) && shows(&mut view, &mut cx, ids!(ai_cancel)) && !shows(&mut view, &mut cx, ids!(ai_replace)));
        view.poll(&mut cx);
        assert_eq!(label(&mut view, &mut cx, ids!(compose_ai_preview_text)), "Yes, I will be", "the preview follows the stream");
        for _ in 0..8 {
            view.poll(&mut cx);
        }
        assert_eq!(label(&mut view, &mut cx, ids!(ai_status)), "Qwen 3.8 · qwen3.8-27b on 192.0.2.76");
        assert_eq!(label(&mut view, &mut cx, ids!(compose_ai_preview_text)), "Yes, I will be there.");
        assert!(shows(&mut view, &mut cx, ids!(ai_replace)) && shows(&mut view, &mut cx, ids!(ai_insert)) && !shows(&mut view, &mut cx, ids!(ai_cancel)));
        assert_eq!(text(&mut view, &mut cx, ids!(compose_body)), quoted, "the draft is untouched until a suggestion is taken");
        let prompt = mock.0.borrow().turns[0].1.clone();
        assert!(prompt.contains("<incoming_email>") && prompt.contains("Can you come on Friday?"), "{prompt}");
        // Taking it keeps the quoted message below and is saved at once;
        // Undo AI gives back exactly what was there.
        click(&mut view, &mut cx, ids!(ai_replace));
        let replaced = text(&mut view, &mut cx, ids!(compose_body));
        assert_eq!(replaced, format!("Yes, I will be there.{quoted}"));
        assert!(stored(&mut view, &reply).unwrap().body_plain == replaced && !view.draft_dirty, "taken and saved");
        assert!(shows(&mut view, &mut cx, ids!(ai_undo)) && !shows(&mut view, &mut cx, ids!(compose_ai_preview_box)));
        click(&mut view, &mut cx, ids!(ai_undo));
        assert_eq!(text(&mut view, &mut cx, ids!(compose_body)), quoted);
        assert!(stored(&mut view, &reply).unwrap().body_plain == quoted && !shows(&mut view, &mut cx, ids!(ai_undo)));
        // A request in flight is cancelled, with its preview, by Cancel.
        click(&mut view, &mut cx, ids!(ai_toggle));
        view.view.text_input(&mut cx, ids!(compose_ai_prompt)).set_text(&mut cx, "say I will bring cake");
        click(&mut view, &mut cx, ids!(ai_generate));
        assert!(mock.0.borrow().turns.len() == 2 && mock.0.borrow().turns[1].1.contains("say I will bring cake"));
        click(&mut view, &mut cx, ids!(ai_cancel));
        assert!(mock.0.borrow().cancels == 1 && view.ai_run.is_none() && !shows(&mut view, &mut cx, ids!(compose_ai_preview_box)));

        // Keep in Drafts goes back to the message; Forward starts unaddressed.
        click(&mut view, &mut cx, ids!(keep_draft));
        assert!(view.rhs == RhsMode::Reader && shows(&mut view, &mut cx, ids!(reader)) && stored(&mut view, &reply).is_some());
        click(&mut view, &mut cx, ids!(forward));
        assert!(writer_id(&view) != reply && view.active_draft.as_ref().is_some_and(|draft| draft.kind == DraftKind::Forward));
        assert_eq!(text(&mut view, &mut cx, ids!(compose_to)), "");
        assert_eq!(text(&mut view, &mut cx, ids!(compose_subject)), "Fwd: Re: Plans for Friday");
        assert!(text(&mut view, &mut cx, ids!(compose_body)).contains(crate::drafts::FORWARD_DIVIDER), "the message is below");
        // Discard asks once, in words, before text of one's own is lost.
        let forwarded = text(&mut view, &mut cx, ids!(compose_body));
        type_into(&mut view, &mut cx, ids!(compose_body), &format!("See below.{forwarded}"));
        click(&mut view, &mut cx, ids!(discard_draft));
        assert!(view.discard_armed && view.active_draft.is_some() && view.caption.button(&mut cx, ids!(discard_draft)).text() == "Confirm Discard");
        view.shutdown(&mut cx);
        cx.with_vm(|vm| {
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
        });
    }

    #[test]
    fn local_drafts_filter_and_keep_vs_discard() {
        let dir = TempDir::new("mailbox-drafts");
        let (mut cx, root) = root(&dir, None);
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        writing(&mut view, &mut cx, &[]);
        let label = |view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]| control(view, cx, id).text();
        let shows = |view: &mut MailboxView, cx: &mut Cx, id: &[LiveId]| control(view, cx, id).visible();

        // Keep in Drafts saves what the writer holds and closes it.
        let mut ids = Vec::new();
        for (to, subject, body) in [
            ("Ann Lee <ann@example.test>", "Budget review", "The numbers are attached."),
            ("bob@example.test", "Lunch", "Pasta on Tuesday?"),
            ("", "", "A loose thought about kayaks."),
        ] {
            click(&mut view, &mut cx, ids!(write_btn));
            ids.push(writer_id(&view));
            type_into(&mut view, &mut cx, ids!(compose_to), to);
            type_into(&mut view, &mut cx, ids!(compose_subject), subject);
            type_into(&mut view, &mut cx, ids!(compose_body), body);
            click(&mut view, &mut cx, ids!(keep_draft));
            assert!(view.rhs == RhsMode::Empty && !shows(&mut view, &mut cx, ids!(writer)) && shows(&mut view, &mut cx, ids!(reader_placeholder)));
            assert_eq!(stored(&mut view, ids.last().unwrap()).unwrap().body_plain, body, "kept as written");
        }
        assert!(stored_count(&mut view) == 3 && sidebar_drafts(&view) == 3);
        // A draft nobody typed in is kept too, when Keep in Drafts says so.
        click(&mut view, &mut cx, ids!(write_btn));
        let blank = writer_id(&view);
        click(&mut view, &mut cx, ids!(keep_draft));
        assert!(stored(&mut view, &blank).is_some() && sidebar_drafts(&view) == 4);

        // The drafts are a place in the sidebar; the search box filters
        // them here, by recipient, subject and text.
        let folder = view.folder_rows.iter().find(|row| row.key == LOCAL_DRAFTS_KEY).cloned().unwrap();
        view.pending.clear();
        view.select_folder(&mut cx, folder);
        assert_eq!((label(&mut view, &mut cx, ids!(title)).as_str(), label(&mut view, &mut cx, ids!(counts)).as_str()), ("Drafts (Local)", "4 drafts"));
        assert!(view.pending.is_empty(), "the drafts are not the worker's to search");
        let shown = |view: &MailboxView| -> Vec<String> { view.draft_shown.iter().map(|row| view.draft_rows[*row].id.clone()).collect() };
        assert_eq!(shown(&view), [blank.clone(), ids[2].clone(), ids[1].clone(), ids[0].clone()], "the last changed is first");
        for (query, found) in [("ANN", 0), ("lunch", 1), ("kayaks", 2), ("example.test", 0), ("bob pasta", 1)] {
            type_into(&mut view, &mut cx, ids!(search), query);
            let expected: Vec<String> = if query == "example.test" { vec![ids[1].clone(), ids[0].clone()] } else { vec![ids[found].clone()] };
            assert_eq!(shown(&view), expected, "{query}");
        }
        assert_eq!(label(&mut view, &mut cx, ids!(counts)), "1 of 4 drafts");
        draw(&mut cx, &mut view);
        type_into(&mut view, &mut cx, ids!(search), "zeppelin");
        assert!(shown(&view).is_empty() && shows(&mut view, &mut cx, ids!(list_empty)), "an empty list says so");
        assert_eq!(label(&mut view, &mut cx, ids!(list_empty_title)), "No drafts found");
        click(&mut view, &mut cx, ids!(clear_search));
        assert!(shown(&view).len() == 4 && !shows(&mut view, &mut cx, ids!(list_empty)) && view.pending.is_empty());
        draw(&mut cx, &mut view);

        // Opening another draft saves the one being written first.
        view.open_saved_draft(&mut cx, &ids[0]);
        assert_eq!(writer_id(&view), ids[0]);
        assert_eq!(view.view.text_input(&mut cx, ids!(compose_subject)).text(), "Budget review");
        type_into(&mut view, &mut cx, ids!(compose_body), "The numbers are attached. Page two matters.");
        assert!(view.draft_dirty);
        view.open_saved_draft(&mut cx, &ids[1]);
        assert_eq!(writer_id(&view), ids[1]);
        assert_eq!(stored(&mut view, &ids[0]).unwrap().body_plain, "The numbers are attached. Page two matters.");
        assert_eq!(view.view.text_input(&mut cx, ids!(compose_to)).text(), "bob@example.test");
        assert_eq!(shown(&view)[0], ids[0], "the changed draft moved to the top");
        draw(&mut cx, &mut view);

        // Discard asks once more when there is text to lose, and removes
        // only this draft.
        click(&mut view, &mut cx, ids!(discard_draft));
        assert!(view.discard_armed && writer_id(&view) == ids[1] && stored_count(&mut view) == 4, "the first press only asks");
        // The window drawn above leaves the reader's column narrow: its
        // toolbar keeps icons, the question, and where the draft is kept.
        assert!(view.columns.2, "a 1100 px window has a narrow reader");
        assert_eq!(view.caption.button(&mut cx, ids!(discard_draft)).text(), "Confirm");
        assert_eq!(view.caption.button(&mut cx, ids!(keep_draft)).text(), "");
        assert_eq!(label(&mut view, &mut cx, ids!(draft_state)), "Saved · Never synced to Gmail");
        // Typing on takes the question back.
        type_into(&mut view, &mut cx, ids!(compose_subject), "Lunch?");
        assert!(!view.discard_armed && view.caption.button(&mut cx, ids!(discard_draft)).text().is_empty());
        assert_eq!(label(&mut view, &mut cx, ids!(draft_state)), "Saving… · Never synced to Gmail");
        click(&mut view, &mut cx, ids!(discard_draft));
        click(&mut view, &mut cx, ids!(discard_draft));
        assert!(stored(&mut view, &ids[1]).is_none() && view.rhs == RhsMode::Empty && !shows(&mut view, &mut cx, ids!(writer)));
        assert!(stored_count(&mut view) == 3 && sidebar_drafts(&view) == 3 && label(&mut view, &mut cx, ids!(counts)) == "3 drafts");
        assert!(stored(&mut view, &ids[0]).is_some() && stored(&mut view, &ids[2]).is_some() && stored(&mut view, &blank).is_some());
        // A draft with nothing in it goes at the first press.
        view.open_saved_draft(&mut cx, &blank);
        click(&mut view, &mut cx, ids!(discard_draft));
        assert!(stored(&mut view, &blank).is_none() && view.rhs == RhsMode::Empty && sidebar_drafts(&view) == 2);

        // Leaving for the reader keeps a draft with text in it.
        view.open_saved_draft(&mut cx, &ids[2]);
        type_into(&mut view, &mut cx, ids!(compose_body), "A loose thought about kayaks and tides.");
        assert!(view.close_writer(&mut cx, false) && view.rhs == RhsMode::Empty);
        assert_eq!(stored(&mut view, &ids[2]).unwrap().body_plain, "A loose thought about kayaks and tides.");
        // Leaving the drafts shows the mail again.
        let inbox = view.folder_rows.iter().find(|row| row.key == "inbox").cloned().unwrap();
        view.select_folder(&mut cx, inbox);
        assert!(label(&mut view, &mut cx, ids!(title)) == "Inbox" && matches!(view.pending.back(), Some(Request::Search { .. })));
        view.shutdown(&mut cx);
        cx.with_vm(|vm| {
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{errors:?}");
        });
    }

    #[test]
    fn sign_out_deletes_local_drafts_and_contacts_database() {
        let server = MockServer::start(|request| match request.path() {
            "/revoke" if request.field("token").as_deref() == Some("rt-1") => MockResponse::json(200, "{}"),
            _ => MockResponse::json(400, r#"{"error":"invalid_token"}"#),
        });
        let dir = TempDir::new("mailbox-sign-out");
        let (env, store) = env(&dir, Some(&server.url));
        let account = |email: &str, refresh: &str| {
            let account = SavedAccount { email: email.into(), client_id: "shared.apps.googleusercontent.com".into(), has_client_secret: true, ..Default::default() };
            let tokens = OAuthTokens {
                access_token: SecretString::new("at-1".into()),
                refresh_token: SecretString::new(refresh.into()),
                expires_at_unix: unix_now() + 3600,
                refresh_margin_secs: 300,
                scope: GMAIL_SCOPES.into(),
            };
            save_tokens(&*env.credentials, email, &tokens).unwrap();
            env.credentials.set(&client_secret_store_key(&account.client_id), b"client-secret").unwrap();
            let mut accounts = env.accounts.load().unwrap();
            accounts.upsert_active(account.clone());
            env.accounts.save(&accounts).unwrap();
            let cache = env.accounts.cache_path_for(email);
            drop(MailIndex::open(&cache, &format!("gmail:{email}")).unwrap());
            // Its drafts and contacts, with the files SQLite keeps beside them.
            let local = env.accounts.local_db_path_for(email);
            let mut drafts = LocalComposeStore::open(&local).unwrap();
            drafts.save_draft(&LocalDraft { body_plain: "a private thought".into(), ..LocalDraft::new_blank(1).unwrap() }).unwrap();
            drafts.ingest_observations(&[seen("s1", true, email, "Ann Lee <ann@example.test>")]).unwrap();
            drop(drafts);
            let mut local_files = vec![local.clone()];
            for suffix in ["-journal", "-wal", "-shm"] {
                let mut name = local.as_os_str().to_owned();
                name.push(suffix);
                std::fs::write(&name, b"x").unwrap();
                local_files.push(name.into());
            }
            // Its scanner's database and the attachments the scanner kept.
            let scan = env.accounts.ai_scan_db_path_for(email);
            drop(AiScannerStore::open(&scan).unwrap());
            let imap_scan = Transport::GmailSmtpImap.cache_path(scan.clone());
            let imap_cache = Transport::GmailSmtpImap.cache_path(cache.clone());
            drop(AiScannerStore::open(&imap_scan).unwrap());
            drop(MailIndex::open(&imap_cache, &Transport::GmailSmtpImap.source_id(email)).unwrap());
            let kept = AttachmentCache::for_account(&env.accounts, email);
            std::fs::create_dir_all(kept.dir().join("m1")).unwrap();
            std::fs::write(kept.dir().join("m1").join("invoice.pdf"), b"fixture").unwrap();
            local_files.extend([scan.clone(), imap_scan, imap_cache, kept.dir().to_owned()]);
            assert!(cache.exists() && local.exists() && local != cache && scan.exists() && scan != local);
            (account, cache, local_files)
        };
        // A spreadsheet a scan wrote is the person's document.
        let sheet = env.accounts.mailboxes_dir().join("2023-invoices.xlsx");
        std::fs::create_dir_all(env.accounts.mailboxes_dir()).unwrap();
        std::fs::write(&sheet, b"fixture").unwrap();
        let (kept, kept_cache, kept_local) = account("other@gmail.com", "rt-other");
        let (gone, gone_cache, gone_local) = account("user@gmail.com", "rt-1");
        assert!(matches!(open_account(&env, &gone, CancelToken::new()), Ok(Some(_))), "signed in before");

        for path in [&kept_cache, &gone_cache] {
            let root = attachment_dir(path);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("private.pdf"), b"fixture").unwrap();
        }
        sign_out(&env, &gone, &CancelToken::new()).unwrap();
        assert!(!attachment_dir(&gone_cache).exists() && attachment_dir(&kept_cache).exists());
        assert_eq!(server.count("POST", "/revoke"), 1, "Google is told to forget the grant");
        assert_eq!(server.requests()[0].header("user-agent"), Some("MakepadMail/0.1"));
        assert!(store.get(&token_store_key("user@gmail.com")).unwrap().is_none(), "the tokens are gone");
        assert!(store.get(&client_secret_store_key(&gone.client_id)).unwrap().is_some(), "the other account still needs the client secret");
        assert!(!gone_cache.exists(), "the cached mail is gone");
        let left: Vec<_> = gone_local.iter().filter(|file| file.exists()).collect();
        assert!(left.is_empty(), "the drafts, the contacts, the scanner's database and its attachments are gone: {left:?}");
        assert!(matches!(open_account(&env, &gone, CancelToken::new()), Ok(None)), "signed out");
        let accounts = env.accounts.load().unwrap();
        assert_eq!(accounts.accounts, [kept.clone()], "only this account leaves the list");
        assert_eq!(accounts.active_account.as_deref(), Some("other@gmail.com"));
        // Another account on this computer is untouched.
        assert!(kept_cache.exists() && store.get(&token_store_key("other@gmail.com")).unwrap().is_some());
        assert!(kept_local.iter().all(|file| file.exists()), "and so are its drafts");
        let mut drafts = LocalComposeStore::open(&kept_local[0]).unwrap();
        assert!(drafts.draft_count().unwrap() == 1 && drafts.contacts().len() == 1);
        drop(drafts);

        // Google refusing (a grant revoked already) does not keep anything here.
        sign_out(&env, &kept, &CancelToken::new()).unwrap();
        assert_eq!(server.count("POST", "/revoke"), 2);
        assert!(store.get(&client_secret_store_key(&kept.client_id)).unwrap().is_none());
        assert!(!attachment_dir(&kept_cache).exists());
        assert!(store.get(&token_store_key("other@gmail.com")).unwrap().is_none() && !kept_cache.exists());
        assert!(kept_local.iter().all(|file| !file.exists()), "its drafts and its scanner's files go with it");
        assert!(sheet.is_file(), "the spreadsheets stay");
        let accounts = env.accounts.load().unwrap();
        assert_eq!((accounts.accounts.len(), accounts.active_account), (0, None), "the account list is empty");
        let on_disk = std::fs::read_to_string(dir.path().join("accounts.json")).unwrap();
        assert!(!on_disk.contains("rt-") && !on_disk.contains("client-secret") && !on_disk.contains("at-1"), "{on_disk}");
    }

    #[test]
    fn virtual_mailbox_and_pdf_widgets_evaluate_cleanly_in_light_and_dark_themes() {
        let dir = TempDir::new("mailbox-ai-themes");
        for dark in [false, true] {
            let (mut cx, root) = root(&dir, Some(dark));
            let mut view = root.borrow_mut::<MailboxView>().unwrap();
            // Every id the code addresses exists in the tree.
            for path in [
                ids!(virtual_sheet_column), ids!(virtual_sheets), ids!(smart_banner), ids!(smart_title), ids!(smart_badge), ids!(smart_file),
                ids!(smart_state), ids!(smart_run), ids!(smart_scan_new), ids!(smart_rules_btn), ids!(smart_copy_path), ids!(smart_reveal),
                ids!(smart_edit), ids!(smart_delete), ids!(smart_progress), ids!(smart_stats), ids!(smart_notice), ids!(smart_rules_drawer),
                ids!(smart_rule_rescan), ids!(smart_rules_close), ids!(smart_rules_empty), ids!(smart_rules), ids!(smart_rule_field),
                ids!(smart_rule_pattern), ids!(smart_rule_shared), ids!(smart_rule_add), ids!(smart_rule_error), ids!(sidebar_rule), ids!(rhs_rule),
                ids!(inspector_close), ids!(pdf_pane), ids!(pdf_viewer), ids!(pdf_back), ids!(pdf_name), ids!(pdf_pages), ids!(pdf_zoom_out),
                ids!(pdf_zoom_reset), ids!(pdf_zoom_fit), ids!(pdf_zoom_in), ids!(pdf_open), ids!(pdf_copy), ids!(pdf_status), ids!(smart_modal),
                ids!(smart_card), ids!(smart_modal_title), ids!(smart_cancel_x), ids!(smart_form), ids!(smart_columns), ids!(smart_name),
                ids!(smart_file_preview), ids!(smart_prompt), ids!(smart_all_time), ids!(smart_last90), ids!(smart_custom), ids!(smart_date_input),
                ids!(smart_date_from), ids!(smart_date_to), ids!(smart_date_preview), ids!(smart_date_error), ids!(smart_scope_inbox),
                ids!(smart_scope_all), ids!(smart_shared_rules), ids!(smart_reset_prompt), ids!(smart_system_prompt), ids!(smart_parallel),
                ids!(smart_form_error), ids!(smart_cancel), ids!(smart_create),
            ] {
                assert!(!control(&view, &cx, path).is_empty(), "dark {dark}: {path:?} is missing");
            }
            for path in template_choices().into_iter().chain(year_choices()) {
                let choice = view.view.widget(&mut cx, path);
                assert!(!choice.widget(&mut cx, ids!(pick)).is_empty() && !choice.widget(&mut cx, ids!(picked)).is_empty(), "dark {dark}: {path:?} is missing");
            }
            // The spreadsheet and the PDF pane are parts of the one window,
            // and start hidden: the window shows mail.
            assert!(!view.view.widget(&mut cx, ids!(content.virtual_sheet_column.virtual_sheets)).is_empty(), "dark {dark}: the spreadsheet is inline");
            assert!(!view.view.widget(&mut cx, ids!(reader_column.pdf_pane.pdf_viewer)).is_empty(), "dark {dark}: the PDF is read in the reader's column");
            assert!(view.center == CenterMode::MessageList && !shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && !shown(&mut view, &mut cx, ids!(pdf_pane)));
            assert!(!view.view.modal(&mut cx, ids!(smart_modal)).is_open() && view.smart.worker.is_none(), "dark {dark}: nothing scans before sign-in");
            assert!(!view.folder_rows.iter().any(|row| row.name == SMART_HEADING), "dark {dark}: no AI mailboxes before sign-in");

            // The sample mailbox: listed in the sidebar, then shown in the list's place.
            writing(&mut view, &mut cx, &[]);
            let (worker, cache_dir, mailboxes_dir) = ai_mailbox_ui::spawn_demo(&dir.path().join(format!("sample-{dark}")), None).unwrap();
            view.install_scanner(&mut cx, worker, cache_dir, mailboxes_dir);
            assert!(view.folder_rows.iter().any(|row| row.key == SMART_NEW_KEY), "dark {dark}: an account without one is offered a first");
            pump(&mut view, &mut cx, "the sample mailbox", |view| !view.smart.mailboxes.is_empty());
            let names: Vec<&str> = view.folder_rows.iter().map(|row| row.name.as_str()).collect();
            assert!(names.windows(2).any(|pair| pair == [SMART_HEADING, "2023 Invoices"]), "dark {dark}: {names:?}");
            draw_at(&mut cx, &mut view, DESKTOP);
            view.select_smart(&mut cx, "mb-demo");
            pump(&mut view, &mut cx, "its spreadsheet and rules", |view| view.smart.loaded && view.smart.links.len() == 3 && view.smart.rules.len() == 1);
            assert!(view.center == CenterMode::VirtualSheet && view.selected_folder == key_of("mb-demo"));
            assert!(shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && !shown(&mut view, &mut cx, ids!(list_column)), "dark {dark}: the sheet has the list's place");
            assert_eq!(
                [ids!(smart_title), ids!(smart_badge), ids!(smart_file), ids!(smart_run), ids!(smart_rules_btn), ids!(smart_state)].map(|path| text(&mut view, &mut cx, path)),
                ["2023 Invoices", "2023-01-01 .. 2023-12-31", "2023-invoices.xlsx", "Continue", "Rules (1)", "Paused"],
                "dark {dark}: the banner"
            );
            assert_eq!(text(&mut view, &mut cx, ids!(counts)), "AI virtual mailbox · 3 rows");
            for size in [DESKTOP, NARROW] {
                draw_at(&mut cx, &mut view, size);
                assert!(shown(&mut view, &mut cx, ids!(virtual_sheets)) && !shown(&mut view, &mut cx, ids!(reader_column)), "dark {dark}: the sheet has the window at {size:?}");
            }

            // The skip rules drawer: under the banner where the sheet keeps
            // a usable height, in the sheet's place where it would not.
            click(&mut view, &mut cx, ids!(smart_rules_btn));
            draw_at(&mut cx, &mut view, DESKTOP);
            assert!(shown(&mut view, &mut cx, ids!(smart_rules_drawer)) && shown(&mut view, &mut cx, ids!(virtual_sheets)), "dark {dark}: the drawer over the sheet");
            draw_at(&mut cx, &mut view, NARROW);
            assert!(shown(&mut view, &mut cx, ids!(smart_rules_drawer)) && !shown(&mut view, &mut cx, ids!(virtual_sheets)), "dark {dark}: the drawer for the sheet");
            click(&mut view, &mut cx, ids!(smart_rules_close));
            assert!(!shown(&mut view, &mut cx, ids!(smart_rules_drawer)) && shown(&mut view, &mut cx, ids!(virtual_sheets)));

            // The dialog for a new one opens in this window, at both sizes.
            view.open_form(&mut cx, None);
            assert!(view.view.modal(&mut cx, ids!(smart_modal)).is_open(), "dark {dark}: the dialog is open");
            type_into(&mut view, &mut cx, ids!(smart_date_input), "all of 2023");
            for size in [NARROW, DESKTOP] {
                draw_at(&mut cx, &mut view, size);
            }
            type_into(&mut view, &mut cx, ids!(smart_date_input), "not-a-date");
            draw_at(&mut cx, &mut view, DESKTOP);
            click(&mut view, &mut cx, ids!(smart_cancel));
            assert!(!view.view.modal(&mut cx, ids!(smart_modal)).is_open() && view.smart.form.is_none());

            // A row's email beside the sheet, then its PDF in the email's
            // place; in a narrow window both take the sheet's place.
            press_cell(&mut view, &mut cx, "demo-2", "Vendor");
            assert!(view.rhs == RhsMode::Reader && shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && shown(&mut view, &mut cx, ids!(reader_column)));
            pump(&mut view, &mut cx, "the row's email", |view| view.smart.inspected.as_ref().is_some_and(|open| open.loaded));
            draw_at(&mut cx, &mut view, DESKTOP);
            press_cell(&mut view, &mut cx, "demo-2", "Attachment");
            assert!(view.rhs == RhsMode::InlinePdfViewer && shown(&mut view, &mut cx, ids!(pdf_pane)) && !shown(&mut view, &mut cx, ids!(reader)));
            pump(&mut view, &mut cx, "the PDF's pages", |view| view.pdf.done);
            assert!(view.pdf.error.is_none() && text(&mut view, &mut cx, ids!(pdf_pages)).starts_with("Page 1 of "), "dark {dark}: {:?}", view.pdf.error);
            draw_at(&mut cx, &mut view, DESKTOP);
            assert!(shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && shown(&mut view, &mut cx, ids!(pdf_viewer)));
            draw_at(&mut cx, &mut view, NARROW);
            assert!(!shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && shown(&mut view, &mut cx, ids!(reader_column)), "dark {dark}: the PDF has the sheet's place");
            click(&mut view, &mut cx, ids!(pdf_back));
            draw_at(&mut cx, &mut view, NARROW);
            assert!(view.rhs == RhsMode::Reader && shown(&mut view, &mut cx, ids!(reader)) && !shown(&mut view, &mut cx, ids!(pdf_pane)));
            finish(&mut view, &mut cx, if dark { "dark" } else { "light" });
        }
    }

    #[test]
    fn clicking_virtual_sheet_row_opens_email_and_pdf_inline() {
        let rig = Arc::new(Rig::new(
            "mailbox-ai-rows",
            vec![
                invoice_mail("inv-a", "2023-05-14", "Hetzner Online GmbH", "INV-1", "100.00", "21.00", "121.00"),
                invoice_mail("inv-b", "2023-07-02", "Boekhandel Noord B.V.", "INV-2", "50.00", "10.50", "60.50"),
                plain_mail("lunch", "2023-04-04", "Alice <alice@company.example>", "Lunch?"),
            ],
        ));
        let (mut cx, root) = root(&rig.dir, Some(false));
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        scanning(&mut view, &mut cx, &rig, 1);
        view.smart.select_new = true;
        view.smart.send(AiScanRequest::CreateMailbox { spec: rig.spec(QueryTemplateId::Invoices, "all of 2023", false), start_immediately: true });
        scanned(&mut view, &mut cx, 2);
        assert_eq!(view.smart.read_only, Some(false), "a finished scan leaves the sheet to the person");
        let cache = rig.dir.path().join("attachments");
        draw_at(&mut cx, &mut view, DESKTOP);

        // Any cell of a data row opens its email beside the sheet, read only.
        press_cell(&mut view, &mut cx, "inv-a", "Vendor");
        assert!(view.rhs == RhsMode::Reader && view.center == CenterMode::VirtualSheet);
        assert_eq!(view.smart.inspected.as_ref().map(|open| open.link.msg_key.as_str()), Some("inv-a"));
        assert!(shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && shown(&mut view, &mut cx, ids!(reader_column)) && shown(&mut view, &mut cx, ids!(inspector_close)));
        // The sheet keeps its desktop width and the reader fills the rest:
        // the last column is never one placed after its draw.
        assert_eq!(view.frame.map(|frame| (frame.sheet_fixed, frame.reader, view.columns.1)), Some((true, DESKTOP.x - 216.0 - 2.0 - SHEET_MIN_W, SHEET_MIN_W)));
        let width_of = |view: &mut MailboxView, cx: &mut Cx, path: &[LiveId]| view.view.view(cx, path).borrow().map(|column| column.walk.width);
        assert!(width_of(&mut view, &mut cx, ids!(virtual_sheet_column)) == Some(Size::Fixed(SHEET_MIN_W)) && width_of(&mut view, &mut cx, ids!(reader_column)) == Some(Size::fill()));
        for path in [ids!(reply), ids!(reply_all), ids!(forward), ids!(archive), ids!(trash), ids!(toggle_read), ids!(toggle_star)] {
            assert!(!shown(&mut view, &mut cx, path), "{path:?} is not offered for a row's email");
        }
        assert!(text(&mut view, &mut cx, ids!(mailbox)).starts_with("Invoices · row "), "{}", text(&mut view, &mut cx, ids!(mailbox)));
        pump(&mut view, &mut cx, "the row's email", |view| view.smart.inspected.as_ref().is_some_and(|open| open.loaded));
        let open = view.selected_message.clone().unwrap();
        assert_eq!((open.subject.as_str(), open.from.as_str(), &open.attachments[..]), ("Invoice INV-1", "Billing <billing@vendor.example>", &["INV-1.pdf".to_owned()][..]));
        assert!(text(&mut view, &mut cx, ids!(reader.body)).contains("Invoice INV-1"), "{}", text(&mut view, &mut cx, ids!(reader.body)));
        draw_at(&mut cx, &mut view, DESKTOP);

        // Its Attachment cell shows the PDF the scanner kept, in the email's place.
        press_cell(&mut view, &mut cx, "inv-a", "Attachment");
        assert!(view.rhs == RhsMode::InlinePdfViewer && shown(&mut view, &mut cx, ids!(pdf_pane)) && !shown(&mut view, &mut cx, ids!(reader)));
        assert!(view.pdf.path.as_ref().is_some_and(|path| path.starts_with(&cache)), "{:?}", view.pdf.path);
        assert_eq!(text(&mut view, &mut cx, ids!(pdf_name)), "INV-1.pdf");
        pump(&mut view, &mut cx, "the PDF's page", |view| view.pdf.done);
        let fit = view.pdf.zoom_for(view.pdf_pane_width());
        assert_eq!((view.pdf.page_count, view.pdf.error.as_ref(), view.pdf.fit), (1, None, true));
        assert_eq!(text(&mut view, &mut cx, ids!(pdf_pages)), format!("Page 1 of 1 · {:.0}%", fit * 100.0));
        draw_at(&mut cx, &mut view, DESKTOP);
        click(&mut view, &mut cx, ids!(pdf_zoom_in));
        assert!(!view.pdf.fit && (view.pdf.zoom - fit * 1.25).abs() < 1e-9, "Zoom + steps from what is shown");
        click(&mut view, &mut cx, ids!(pdf_zoom_out));
        click(&mut view, &mut cx, ids!(pdf_zoom_out));
        assert!((view.pdf.zoom - fit / 1.25).abs() < 1e-9);
        click(&mut view, &mut cx, ids!(pdf_zoom_reset));
        assert_eq!(text(&mut view, &mut cx, ids!(pdf_pages)), "Page 1 of 1 · 100%");
        click(&mut view, &mut cx, ids!(pdf_zoom_fit));
        assert!(view.pdf.fit && (view.pdf.zoom_for(view.pdf_pane_width()) - fit).abs() < 1e-9);

        // Back to Email; the reader's attachment button opens the PDF inline too.
        click(&mut view, &mut cx, ids!(pdf_back));
        assert!(view.rhs == RhsMode::Reader && view.pdf.path.is_none() && shown(&mut view, &mut cx, ids!(reader)) && !shown(&mut view, &mut cx, ids!(pdf_pane)));
        assert_eq!(view.smart.inspected.as_ref().map(|open| open.link.msg_key.as_str()), Some("inv-a"));
        click(&mut view, &mut cx, ids!(att0));
        assert_eq!(text(&mut view, &mut cx, ids!(attachment_status)), "Opening INV-1.pdf…");
        pump(&mut view, &mut cx, "the attachment inline", |view| view.rhs == RhsMode::InlinePdfViewer && view.pdf.done);

        // Another row's Email cell: the PDF makes way. A PDF the scanner
        // no longer has is fetched through the message.
        press_cell(&mut view, &mut cx, "inv-b", "Email");
        assert!(view.rhs == RhsMode::Reader && view.pdf.path.is_none());
        pump(&mut view, &mut cx, "the other email", |view| view.smart.inspected.as_ref().is_some_and(|open| open.loaded && open.link.msg_key == "inv-b"));
        let kept = PathBuf::from(&view.smart.links.iter().find(|link| link.msg_key == "inv-b").unwrap().local_pdf_path);
        assert!(kept.starts_with(&cache) && kept.is_file());
        std::fs::remove_file(&kept).unwrap();
        press_cell(&mut view, &mut cx, "inv-b", "Attachment");
        assert!(view.rhs == RhsMode::Reader, "nothing shows before the file is here");
        pump(&mut view, &mut cx, "the fetched PDF", |view| view.rhs == RhsMode::InlinePdfViewer && view.pdf.done);
        assert_eq!((view.pdf.name.as_str(), view.pdf.page_count), ("INV-2.pdf", 1));

        // Closing the inspector gives the sheet the window again.
        click(&mut view, &mut cx, ids!(inspector_close));
        assert!(view.rhs == RhsMode::Empty && view.smart.inspected.is_none() && view.pdf.path.is_none());
        assert!(width_of(&mut view, &mut cx, ids!(virtual_sheet_column)) == Some(Size::fill()));
        assert!(shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && !shown(&mut view, &mut cx, ids!(reader_column)) && !shown(&mut view, &mut cx, ids!(inspector_close)));
        // The header row is no mail.
        let (sheet, (_, col)) = cell_of(&mut view, &mut cx, "inv-a", "Vendor");
        sheet_action(&mut view, &mut cx, MpSheetsAction::CellClicked { sheet, pos: (0, col), hyperlink: None });
        assert!(view.rhs == RhsMode::Empty && view.smart.inspected.is_none());

        // A narrow window has no room for both: a plain cell stays a cell
        // to edit, and the Email cell opens the email in the sheet's place.
        draw_at(&mut cx, &mut view, NARROW);
        press_cell(&mut view, &mut cx, "inv-a", "Vendor");
        assert!(view.rhs == RhsMode::Empty && view.smart.inspected.is_none());
        press_cell(&mut view, &mut cx, "inv-a", "Email");
        assert!(view.rhs == RhsMode::Reader && !shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && shown(&mut view, &mut cx, ids!(reader_column)));
        draw_at(&mut cx, &mut view, NARROW);
        click(&mut view, &mut cx, ids!(inspector_close));
        assert!(shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && !shown(&mut view, &mut cx, ids!(reader_column)));

        // The regular reader: a .pdf attachment is read inline, anything
        // else still goes to its own application.
        let inbox = view.folder_rows.iter().find(|row| row.key == "inbox").cloned().unwrap();
        view.open_folder_row(&mut cx, inbox);
        assert!(view.center == CenterMode::MessageList && shown(&mut view, &mut cx, ids!(list_column)) && !shown(&mut view, &mut cx, ids!(virtual_sheet_column)));
        let att = |name: &str, mime: &str| AttachmentRef { name: name.into(), mime_type: mime.into(), size_bytes: 1, remote_id: String::new() };
        view.selected = Some(7);
        view.selected_message = Some(Arc::new(MessageSummary {
            subject: "The plan".into(),
            attachments: vec!["plan.pdf".into(), "notes.txt".into()],
            attachment_refs: vec![att("plan.pdf", "application/pdf"), att("notes.txt", "text/plain")],
            has_attachment: true,
            ..Default::default()
        }));
        view.rhs = RhsMode::Reader;
        view.show_rhs(&mut cx);
        click(&mut view, &mut cx, ids!(att0));
        assert_eq!(view.pdf_wanted, Some((7, 0)));
        assert!(matches!(view.pending.back(), Some(Request::Attachment { id: 7, index: 0 })));
        let plan = rig.dir.path().join("plan.pdf");
        std::fs::write(&plan, makepad_pdf_parse::generate_test_pdf(3)).unwrap();
        view.on_reply(&mut cx, Reply::Attachment { id: 7, index: 0, path: plan.clone() });
        assert!(view.rhs == RhsMode::InlinePdfViewer && view.pdf_wanted.is_none() && view.pdf.path.as_ref() == Some(&plan));
        pump(&mut view, &mut cx, "the reader's PDF", |view| view.pdf.done);
        assert!(text(&mut view, &mut cx, ids!(pdf_pages)).starts_with("Page 1 of 3 · "));
        assert_eq!(text(&mut view, &mut cx, ids!(pdf_name)), "plan.pdf");
        draw(&mut cx, &mut view);
        click(&mut view, &mut cx, ids!(pdf_back));
        assert!(view.rhs == RhsMode::Reader && view.pdf.path.is_none() && view.selected == Some(7));
        click(&mut view, &mut cx, ids!(att1));
        assert!(view.pdf_wanted.is_none() && matches!(view.pending.back(), Some(Request::Attachment { id: 7, index: 1 })), "a text file is not for the PDF pane");
        finish(&mut view, &mut cx, "rows");
    }

    #[test]
    fn date_range_modal_preset_and_shorthand_validation() {
        let rig = Arc::new(Rig::new(
            "mailbox-ai-dates",
            vec![
                invoice_mail("inv-23", "2023-05-14", "Hetzner Online GmbH", "INV-1", "100.00", "21.00", "121.00"),
                invoice_mail("inv-22", "2022-11-30", "Hetzner Online GmbH", "INV-0", "90.00", "18.90", "108.90"),
            ],
        ));
        let (mut cx, root) = root(&rig.dir, Some(true));
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        scanning(&mut view, &mut cx, &rig, 1);
        pump(&mut view, &mut cx, "the scanner's list", |view| view.smart.waiting() == 0);
        view.open_form(&mut cx, None);
        let picked = |view: &mut MailboxView, cx: &mut Cx, path: &[LiveId]| {
            let choice = view.view.widget(cx, path);
            let (on, off) = (choice.widget(cx, ids!(picked)).visible(), choice.widget(cx, ids!(pick)).visible());
            assert!(on != off, "{path:?} shows one of its two faces");
            on
        };
        let field = |view: &mut MailboxView, cx: &mut Cx, path: &[LiveId]| view.view.text_input(cx, path).text();
        assert!(view.view.modal(&mut cx, ids!(smart_modal)).is_open());
        assert_eq!(text(&mut view, &mut cx, ids!(smart_modal_title)), "New AI Virtual Mailbox");
        assert_eq!(text(&mut view, &mut cx, ids!(smart_create)), "Create & Start Scan");
        assert!(picked(&mut view, &mut cx, ids!(smart_all_time)) && picked(&mut view, &mut cx, ids!(smart_scope_all)) && !picked(&mut view, &mut cx, ids!(smart_custom)));
        assert_eq!(text(&mut view, &mut cx, ids!(smart_date_preview)), "All mail, of any date");
        // The year choices are this year and the four before it.
        let years = view.smart.form.as_ref().unwrap().year_choices();
        let this_year = makepad_civil_time::local_now().year;
        assert_eq!(years, [this_year, this_year - 1, this_year - 2, this_year - 3, this_year - 4]);
        for (year, path) in years.into_iter().zip(year_choices()) {
            assert_eq!(view.view.widget(&mut cx, path).widget(&mut cx, ids!(pick)).text(), year.to_string());
            assert!(!picked(&mut view, &mut cx, path));
        }

        // Words become dates as they are typed, and name the mailbox and its file.
        type_into(&mut view, &mut cx, ids!(smart_date_input), "all of 2023");
        assert_eq!((field(&mut view, &mut cx, ids!(smart_date_from)), field(&mut view, &mut cx, ids!(smart_date_to))), ("2023-01-01".to_owned(), "2023-12-31".to_owned()));
        assert_eq!(field(&mut view, &mut cx, ids!(smart_name)), "2023 Invoices");
        assert_eq!(text(&mut view, &mut cx, ids!(smart_date_preview)), "2023-01-01 .. 2023-12-31 · 365 days");
        assert_eq!(text(&mut view, &mut cx, ids!(smart_file_preview)), "Saved as 2023-invoices.xlsx");
        assert!(!shown(&mut view, &mut cx, ids!(smart_date_error)) && enabled(&mut view, &mut cx, ids!(smart_create)));
        assert!(!picked(&mut view, &mut cx, ids!(smart_all_time)));
        match years.iter().position(|year| *year == 2023) {
            Some(index) => assert!(picked(&mut view, &mut cx, year_choices()[index]), "the words light the year they name"),
            None => assert!(picked(&mut view, &mut cx, ids!(smart_custom))),
        }

        // What is no date says so beside the field, and nothing is created.
        type_into(&mut view, &mut cx, ids!(smart_date_input), "not-a-date");
        assert!(shown(&mut view, &mut cx, ids!(smart_date_error)) && text(&mut view, &mut cx, ids!(smart_date_error)).contains("is not a date"));
        assert!(text(&mut view, &mut cx, ids!(smart_date_preview)).is_empty() && !enabled(&mut view, &mut cx, ids!(smart_create)));
        click(&mut view, &mut cx, ids!(smart_create));
        assert!(view.view.modal(&mut cx, ids!(smart_modal)).is_open() && view.smart.form.is_some() && !view.smart.select_new, "the form stays open");
        assert!(view.smart.waiting() == 0 && view.smart.mailboxes.is_empty() && !rig.dir.path().join("mailboxes").exists(), "nothing was asked of the scanner");

        // The presets, and exact dates in From and To.
        click(&mut view, &mut cx, ids!(smart_year0.pick));
        assert_eq!(field(&mut view, &mut cx, ids!(smart_date_input)), format!("all of {this_year}"));
        assert_eq!(field(&mut view, &mut cx, ids!(smart_date_from)), format!("{this_year}-01-01"));
        assert!(picked(&mut view, &mut cx, ids!(smart_year0)) && !shown(&mut view, &mut cx, ids!(smart_date_error)) && enabled(&mut view, &mut cx, ids!(smart_create)));
        click(&mut view, &mut cx, ids!(smart_last90.pick));
        let today = makepad_civil_time::local_now().day_number();
        assert!(picked(&mut view, &mut cx, ids!(smart_last90)) && !picked(&mut view, &mut cx, ids!(smart_year0)));
        assert_eq!(field(&mut view, &mut cx, ids!(smart_date_to)), makepad_civil_time::format_iso(today));
        assert_eq!(field(&mut view, &mut cx, ids!(smart_date_from)), makepad_civil_time::format_iso(today - 89));
        click(&mut view, &mut cx, ids!(smart_all_time.pick));
        assert!(field(&mut view, &mut cx, ids!(smart_date_from)).is_empty() && field(&mut view, &mut cx, ids!(smart_date_to)).is_empty());
        assert_eq!(field(&mut view, &mut cx, ids!(smart_name)), "Invoices", "a mailbox nobody named follows its range");
        type_into(&mut view, &mut cx, ids!(smart_date_from), "2023-06-01");
        assert_eq!(field(&mut view, &mut cx, ids!(smart_date_input)), "since 2023-06-01");
        assert!(picked(&mut view, &mut cx, ids!(smart_custom)) && !shown(&mut view, &mut cx, ids!(smart_date_error)));
        type_into(&mut view, &mut cx, ids!(smart_date_to), "2023-05-01");
        assert!(shown(&mut view, &mut cx, ids!(smart_date_error)) && text(&mut view, &mut cx, ids!(smart_date_error)).contains("before it starts"));
        assert!(!enabled(&mut view, &mut cx, ids!(smart_create)));
        type_into(&mut view, &mut cx, ids!(smart_date_to), "2023-06-30");
        assert_eq!(text(&mut view, &mut cx, ids!(smart_date_preview)), "2023-06-01 .. 2023-06-30 · 30 days");
        assert!(!shown(&mut view, &mut cx, ids!(smart_date_error)) && enabled(&mut view, &mut cx, ids!(smart_create)));
        click(&mut view, &mut cx, ids!(smart_scope_inbox.pick));
        assert!(picked(&mut view, &mut cx, ids!(smart_scope_inbox)) && view.smart.form.as_ref().unwrap().scope == ScanScope::Inbox);
        click(&mut view, &mut cx, ids!(smart_scope_all.pick));
        draw_at(&mut cx, &mut view, NARROW);

        // A valid form creates the mailbox and shows it; its scan reads only its range.
        type_into(&mut view, &mut cx, ids!(smart_date_input), "all of 2023");
        click(&mut view, &mut cx, ids!(smart_create));
        assert!(!view.view.modal(&mut cx, ids!(smart_modal)).is_open() && view.smart.form.is_none());
        let id = scanned(&mut view, &mut cx, 1);
        let made = view.smart.summary().cloned().unwrap();
        let file = rig.dir.path().join("mailboxes").join("2023-invoices.xlsx");
        assert_eq!((made.config.name.as_str(), made.config.date_range.to_iso_strings(), &made.config.xlsx_path), ("2023 Invoices", ("2023-01-01".to_owned(), "2023-12-31".to_owned()), &file));
        assert!(file.is_file() && view.center == CenterMode::VirtualSheet && view.selected_folder == key_of(&id));
        assert_eq!(view.smart.links[0].msg_key, "inv-23", "the invoice of 2022 is outside the range");
        assert_eq!([ids!(smart_title), ids!(smart_badge), ids!(smart_file), ids!(title)].map(|path| text(&mut view, &mut cx, path)), ["2023 Invoices", "2023-01-01 .. 2023-12-31", "2023-invoices.xlsx", "2023 Invoices"]);
        let row = view.folder_rows.iter().find(|row| row.key == key_of(&id)).cloned().unwrap();
        assert_eq!((row.name.as_str(), row.count), ("2023 Invoices", 1), "the sidebar lists it with its rows");
        draw_at(&mut cx, &mut view, DESKTOP);

        // Edit opens the same dialog on the mailbox as it is; its file keeps its name.
        click(&mut view, &mut cx, ids!(smart_edit));
        assert!(view.view.modal(&mut cx, ids!(smart_modal)).is_open());
        assert_eq!([ids!(smart_modal_title), ids!(smart_create), ids!(smart_file_preview)].map(|path| text(&mut view, &mut cx, path)), ["Edit AI Virtual Mailbox", "Save Changes", "Kept as 2023-invoices.xlsx"]);
        assert_eq!((field(&mut view, &mut cx, ids!(smart_name)), field(&mut view, &mut cx, ids!(smart_date_from))), ("2023 Invoices".to_owned(), "2023-01-01".to_owned()));
        type_into(&mut view, &mut cx, ids!(smart_name), "EU invoices 2023");
        click(&mut view, &mut cx, ids!(smart_create));
        pump(&mut view, &mut cx, "the new name", |view| view.smart.summary().is_some_and(|mailbox| mailbox.config.name == "EU invoices 2023"));
        assert_eq!((text(&mut view, &mut cx, ids!(smart_title)), &view.smart.summary().unwrap().config.xlsx_path), ("EU invoices 2023".to_owned(), &file));

        // Delete asks once; the mailbox goes and the spreadsheet stays.
        click(&mut view, &mut cx, ids!(smart_delete));
        assert!(view.smart.delete_armed && text(&mut view, &mut cx, ids!(smart_delete)) == "Confirm Delete");
        click(&mut view, &mut cx, ids!(smart_rules_btn));
        assert!(!view.smart.delete_armed && text(&mut view, &mut cx, ids!(smart_delete)) == "Delete", "another action takes the question back");
        click(&mut view, &mut cx, ids!(smart_delete));
        click(&mut view, &mut cx, ids!(smart_delete));
        pump(&mut view, &mut cx, "the mailbox's end", |view| view.smart.mailboxes.is_empty() && view.center == CenterMode::MessageList);
        assert!(shown(&mut view, &mut cx, ids!(list_column)) && !shown(&mut view, &mut cx, ids!(virtual_sheet_column)) && view.selected_folder == "inbox");
        assert!(file.is_file() && view.status.contains("2023-invoices.xlsx"), "{}", view.status);
        draw_at(&mut cx, &mut view, DESKTOP);
        finish(&mut view, &mut cx, "dates");
    }

    #[test]
    fn template_picker_prefills_modal_and_banner_shows_gpu_telemetry() {
        let rig = Arc::new(Rig::new(
            "mailbox-ai-templates",
            vec![
                invoice_mail("inv-a", "2023-05-14", "Hetzner Online GmbH", "INV-1", "100.00", "21.00", "121.00"),
                invoice_mail("inv-b", "2023-07-02", "Boekhandel Noord B.V.", "INV-2", "50.00", "10.50", "60.50"),
                plain_mail("ad", "2023-03-03", "Shop <deals@shop.example>", "Spring deals"),
            ],
        ));
        let (mut cx, root) = root(&rig.dir, Some(false));
        let mut view = root.borrow_mut::<MailboxView>().unwrap();
        scanning(&mut view, &mut cx, &rig, 2);
        view.open_form(&mut cx, None);
        let field = |view: &mut MailboxView, cx: &mut Cx, path: &[LiveId]| view.view.text_input(cx, path).text();
        let face = |view: &mut MailboxView, cx: &mut Cx, path: &[LiveId]| view.view.widget(cx, path).widget(cx, ids!(picked)).visible();

        // The five templates, the first one taken.
        for (id, path) in QueryTemplateId::ALL.iter().zip(template_choices()) {
            assert_eq!(view.view.widget(&mut cx, path).widget(&mut cx, ids!(pick)).text(), id.template().label);
            assert_eq!(face(&mut view, &mut cx, path), *id == QueryTemplateId::Invoices);
        }
        let invoices = QueryTemplateId::Invoices.template();
        assert_eq!((field(&mut view, &mut cx, ids!(smart_name)), field(&mut view, &mut cx, ids!(smart_prompt))), (invoices.default_name.to_owned(), invoices.description.to_owned()));
        assert_eq!(field(&mut view, &mut cx, ids!(smart_system_prompt)), invoices.system_prompt);
        assert!(text(&mut view, &mut cx, ids!(smart_columns)).starts_with("Columns: Date · Vendor"));
        assert!(view.view.check_box(&mut cx, ids!(smart_shared_rules)).active(&cx) && view.view.check_box(&mut cx, ids!(smart_parallel)).active(&cx));
        assert!(!enabled(&mut view, &mut cx, ids!(smart_reset_prompt)), "nothing to reset yet");

        // A template fills in its name, question, instructions, columns and rules default.
        type_into(&mut view, &mut cx, ids!(smart_date_input), "all of 2023");
        for (index, id) in [(2, QueryTemplateId::TravelAndBookings), (4, QueryTemplateId::Custom)] {
            click(&mut view, &mut cx, &[template_choices()[index][0], id!(pick)]);
            let chosen = id.template();
            assert!(face(&mut view, &mut cx, template_choices()[index]) && !face(&mut view, &mut cx, ids!(smart_tpl0)));
            assert_eq!(field(&mut view, &mut cx, ids!(smart_name)), format!("2023 {}", chosen.default_name));
            assert_eq!((field(&mut view, &mut cx, ids!(smart_prompt)), field(&mut view, &mut cx, ids!(smart_system_prompt))), (chosen.description.to_owned(), chosen.system_prompt.to_owned()));
            assert_eq!(text(&mut view, &mut cx, ids!(smart_columns)), view.smart.form.as_ref().unwrap().columns_preview());
            assert_eq!(view.view.check_box(&mut cx, ids!(smart_shared_rules)).active(&cx), chosen.use_shared_list_rules_default, "{id:?}");
        }
        assert_ne!(QueryTemplateId::Custom.template().system_prompt, invoices.system_prompt);
        // A name the person typed stays theirs.
        type_into(&mut view, &mut cx, ids!(smart_name), "What I paid for");
        click(&mut view, &mut cx, ids!(smart_tpl0.pick));
        assert_eq!((field(&mut view, &mut cx, ids!(smart_name)), field(&mut view, &mut cx, ids!(smart_prompt))), ("What I paid for".to_owned(), invoices.description.to_owned()));
        assert_eq!(text(&mut view, &mut cx, ids!(smart_file_preview)), "Saved as what-i-paid-for.xlsx");
        // The instructions for the model are editable, and reset to the template's.
        let edited = format!("{}\nIgnore invoices under 10 EUR.", invoices.system_prompt);
        type_into(&mut view, &mut cx, ids!(smart_system_prompt), &edited);
        assert!(enabled(&mut view, &mut cx, ids!(smart_reset_prompt)) && view.smart.form.as_ref().unwrap().system_prompt == edited);
        click(&mut view, &mut cx, ids!(smart_reset_prompt));
        assert!(field(&mut view, &mut cx, ids!(smart_system_prompt)) == invoices.system_prompt && !enabled(&mut view, &mut cx, ids!(smart_reset_prompt)));
        tick(&mut view, &mut cx, ids!(smart_parallel), false);
        assert!(!view.smart.form.as_ref().unwrap().parallel_gpus);
        tick(&mut view, &mut cx, ids!(smart_parallel), true);
        tick(&mut view, &mut cx, ids!(smart_shared_rules), false);
        let spec = view.smart.form.as_ref().unwrap().spec().unwrap();
        assert_eq!((spec.template_id, spec.parallel_gpus, spec.use_shared_list_rules, spec.name.as_str()), (QueryTemplateId::Invoices, true, false, "What I paid for"));
        draw_at(&mut cx, &mut view, DESKTOP);

        // Create & Start Scan: the banner at rest says what was done.
        click(&mut view, &mut cx, ids!(smart_create));
        let id = scanned(&mut view, &mut cx, 2);
        let real = view.smart.summary().cloned().unwrap();
        assert!(real.config.parallel_gpus && real.config.xlsx_path.ends_with("what-i-paid-for.xlsx"));
        assert_eq!((text(&mut view, &mut cx, ids!(smart_run)), enabled(&mut view, &mut cx, ids!(smart_run)), text(&mut view, &mut cx, ids!(smart_state))), ("Completed".to_owned(), false, "Completed".to_owned()));
        assert_eq!(text(&mut view, &mut cx, ids!(smart_stats)), "Scanned 3 / 3 · 0 fast-skipped · 2 rows");
        assert!(enabled(&mut view, &mut cx, ids!(smart_edit)) && enabled(&mut view, &mut cx, ids!(smart_scan_new)) && view.smart.read_only == Some(false));

        // While a scan runs the banner leads with the GPUs and the rate,
        // and the sheet is the scanner's to write.
        let progress = ScanProgress {
            enumerated: 1500,
            server_total_estimate: 4100,
            scanned: 1420,
            skipped_by_rule: 890,
            extracted_rows: 47,
            active_gpus: 5,
            busy_gpus: 4,
            total_gpus: 5,
            emails_per_min: 48.0,
            eta_secs: Some(290),
            ..Default::default()
        };
        let say = |view: &mut MailboxView, cx: &mut Cx, status: ScanRunStatus, progress: &ScanProgress| {
            view.on_smart_reply(cx, AiScanReply::Progress { mailbox_id: id.clone(), status, detail: String::new(), progress: progress.clone() });
        };
        say(&mut view, &mut cx, ScanRunStatus::Running, &progress);
        let model = real.config.preferred_model();
        assert_eq!(text(&mut view, &mut cx, ids!(smart_stats)), format!("5 GPUs active · 48/min · Scanned 1,420 / ~4,100 · 890 fast-skipped · 47 rows · ETA ~5m · {model}"));
        assert_eq!((text(&mut view, &mut cx, ids!(smart_run)), text(&mut view, &mut cx, ids!(smart_state))), ("Pause".to_owned(), "Scanning — Pause to edit".to_owned()));
        assert_eq!(text(&mut view, &mut cx, ids!(counts)), "AI virtual mailbox · 47 rows");
        assert_eq!(view.folder_rows.iter().find(|row| row.key == key_of(&id)).map(|row| row.count), Some(47));
        assert!(view.smart.read_only == Some(true) && !enabled(&mut view, &mut cx, ids!(smart_edit)) && !enabled(&mut view, &mut cx, ids!(smart_scan_new)));
        sheet_action(&mut view, &mut cx, MpSheetsAction::WorkbookModified);
        assert!(view.smart.save_at.is_none(), "nothing of the person's is saved over a running scan");
        draw_at(&mut cx, &mut view, DESKTOP);
        draw_at(&mut cx, &mut view, NARROW);
        say(&mut view, &mut cx, ScanRunStatus::Running, &ScanProgress { active_gpus: 0, busy_gpus: 0, ..progress.clone() });
        assert!(text(&mut view, &mut cx, ids!(smart_stats)).starts_with("0 / 5 GPUs active (waiting for GPU) · Scanned 1,420 / ~4,100"));
        say(&mut view, &mut cx, ScanRunStatus::Paused, &progress);
        assert_eq!((text(&mut view, &mut cx, ids!(smart_run)), text(&mut view, &mut cx, ids!(smart_stats))), ("Continue".to_owned(), "Scanned 1,420 / ~4,100 · 890 fast-skipped · 47 rows".to_owned()));
        assert!(view.smart.read_only == Some(false) && enabled(&mut view, &mut cx, ids!(smart_edit)));
        say(&mut view, &mut cx, real.status, &real.progress);

        // An edit is saved to the .xlsx after a pause in the typing.
        let (_, vendor) = cell_of(&mut view, &mut cx, "inv-a", "Vendor");
        let cell = format!("{}{}", (b'A' + vendor.1 as u8) as char, vendor.0 + 1);
        let on_disk = |cell: &str| MailboxBook::load(&real.config.xlsx_path, &id).and_then(|book| book.read_range(cell)).unwrap_or_default();
        assert!(on_disk(&cell).contains("Hetzner Online GmbH"), "{}", on_disk(&cell));
        let edit = |view: &mut MailboxView, cx: &mut Cx, input: &str| {
            let sheets = view.sheets(cx);
            // The data sheet is the one that shows.
            sheets.workbook_mut().unwrap().set_input(vendor, input);
            sheet_action(view, cx, MpSheetsAction::WorkbookModified);
        };
        edit(&mut view, &mut cx, "Hetzner (checked)");
        assert!(view.smart.save_at.is_some_and(|at| at > Instant::now()) && text(&mut view, &mut cx, ids!(smart_state)).ends_with("Saving your edits…"));
        view.poll(&mut cx);
        assert!(view.smart.save_at.is_some(), "the save waits for the pause");
        view.smart.save_at = Some(Instant::now());
        pump(&mut view, &mut cx, "the save", |view| view.smart.save_at.is_none() && on_disk(&cell).contains("Hetzner (checked)"));
        assert_eq!(text(&mut view, &mut cx, ids!(smart_state)), "Completed");

        // The skip rules drawer: a manual rule is checked, listed, switched off and deleted.
        click(&mut view, &mut cx, ids!(smart_rules_btn));
        assert!(view.smart.rules_open && shown(&mut view, &mut cx, ids!(smart_rules_drawer)) && shown(&mut view, &mut cx, ids!(smart_rules_empty)));
        assert!(!shown(&mut view, &mut cx, ids!(smart_rule_shared)), "this mailbox takes no shared rules");
        click(&mut view, &mut cx, ids!(smart_rule_add));
        assert!(shown(&mut view, &mut cx, ids!(smart_rule_error)) && view.smart.rule_error.starts_with("Type what"));
        view.view.text_input(&mut cx, ids!(smart_rule_pattern)).set_text(&mut cx, "(unclosed");
        click(&mut view, &mut cx, ids!(smart_rule_add));
        pump(&mut view, &mut cx, "the refused rule", |view| !view.smart.rule_error.is_empty());
        assert!(shown(&mut view, &mut cx, ids!(smart_rule_error)) && view.smart.rules.is_empty());
        let first = text(&mut view, &mut cx, ids!(smart_rule_field));
        click(&mut view, &mut cx, ids!(smart_rule_field));
        assert!(view.smart.rule_field != RuleField::From && text(&mut view, &mut cx, ids!(smart_rule_field)) != first);
        for _ in 0..12 {
            if view.smart.rule_field != RuleField::From {
                click(&mut view, &mut cx, ids!(smart_rule_field));
            }
        }
        assert_eq!((view.smart.rule_field, text(&mut view, &mut cx, ids!(smart_rule_field))), (RuleField::From, first), "the fields come round");
        view.view.text_input(&mut cx, ids!(smart_rule_pattern)).set_text(&mut cx, r"deals@shop\.example");
        click(&mut view, &mut cx, ids!(smart_rule_add));
        pump(&mut view, &mut cx, "the rule", |view| view.smart.rules.len() == 1);
        assert_eq!((view.smart.rules[0].pattern.as_str(), view.smart.rules[0].field, view.smart.rules[0].state), (r"deals@shop\.example", RuleField::From, RuleState::Enabled));
        assert!(text(&mut view, &mut cx, ids!(smart_rules_btn)) == "Rules (1)" && view.smart.rule_error.is_empty() && !shown(&mut view, &mut cx, ids!(smart_rules_empty)));
        assert!(view.view.text_input(&mut cx, ids!(smart_rule_pattern)).text().is_empty());
        draw_at(&mut cx, &mut view, DESKTOP);
        view.change_rule(&mut cx, 0, Some(false));
        pump(&mut view, &mut cx, "the rule switched off", |view| view.smart.rules.first().is_some_and(|rule| rule.state == RuleState::Disabled));
        assert_eq!(text(&mut view, &mut cx, ids!(smart_rules_btn)), "Rules (0)");
        view.change_rule(&mut cx, 0, None);
        pump(&mut view, &mut cx, "the rule's end", |view| view.smart.rules.is_empty());
        click(&mut view, &mut cx, ids!(smart_rules_close));
        assert!(!view.smart.rules_open && !shown(&mut view, &mut cx, ids!(smart_rules_drawer)));

        // Closing the app writes an edit that still waits for its pause.
        pump(&mut view, &mut cx, "a quiet scanner", |view| view.smart.waiting() == 0 && !view.smart.scanning());
        edit(&mut view, &mut cx, "Hetzner (closing)");
        assert!(view.smart.save_at.is_some());
        finish(&mut view, &mut cx, "templates");
        assert!(on_disk(&cell).contains("Hetzner (closing)"), "{}", on_disk(&cell));
    }
}
