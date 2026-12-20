//! Mail as a library: the demo mailbox widget with its engine, the module a
//! host seats in-process, and the Gmail mailbox (`MailboxView`) the
//! standalone binary (`src/main.rs`) opens by default.

pub use makepad_widgets;
use makepad_widgets::*;

pub mod ai;
pub mod ai_mailbox_ui;
pub mod ai_scanner;
pub mod attachment_cache;
pub mod bookkeeping;
pub mod bookkeeping_window;
pub mod compose_ai;
pub mod contacts;
pub mod credentials;
pub mod drafts;
pub mod gmail;
pub mod source;
pub mod apple_mail;
pub mod mime;
pub mod presentation;
mod inbox_demo;
pub mod mail_index;
pub mod mail_worker;
pub mod caption_bar;
pub mod preferences;
pub mod settings_view;
pub mod mailbox_view;
pub mod oauth_sheet;
pub mod engine;
pub mod model;
pub mod pdf_reader;
pub mod module;
pub mod pdf_preview_ui;
pub mod seed;
pub mod storage;
pub mod view;

pub use module::{MailModule, MAIL_MODULE};
pub use view::MailView;

/// This crate's widgets. Call after host widget registration; do not register
/// `makepad_widgets` again.
pub fn script_mod(vm: &mut ScriptVm) {
    // The web renderer's surface, then the static HTML view drawn through it: the reading
    // pane's HTML mail and the sign-in sheet's page. Here rather than in each host, so the
    // standalone window and the window manager's module register them alike.
    makepad_web_renderer::script_mod(vm);
    makepad_web_static_html::script_mod(vm);
    view::script_mod(vm);
    // The spreadsheet of an AI virtual mailbox is the sheets widget, inline
    // in the mailbox window.
    makepad_app_sheets::theme::install(vm);
    makepad_app_sheets::view::script_mod(vm);
    // The Bookkeeping & VAT window's content. Only the standalone app gives
    // it a window; a host that seats Mail as a module never mints it.
    bookkeeping_window::script_mod(vm);
    oauth_sheet::script_mod(vm);
    caption_bar::script_mod(vm);
    settings_view::script_mod(vm);
    mailbox_view::script_mod(vm);
}
