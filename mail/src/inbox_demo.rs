//! Two offline inboxes in a disposable Mail directory, read through the normal search caches.
use crate::{
    credentials::{private_dir, AccountConfigStore, AccountsConfig, SavedAccount},
    gmail::oauth::unix_now,
    mail_index::{MailIndex, PreparedMessage},
    source::{MailMessage, MailReader, MailSource, SourceBatch, SourceEntry},
};
use std::{path::Path, sync::Arc};

pub fn accounts() -> AccountsConfig {
    let accounts = ["work@example.test", "personal@example.test"].map(|email| SavedAccount {
        email: email.into(), client_id: "offline".into(), ..Default::default()
    });
    AccountsConfig { active_account: Some(accounts[0].email.clone()), accounts: accounts.into() }
}

// Newest first, alternating between work and personal. The two caches deliberately
// have overlapping SQLite row ids, just as a pair of freshly connected accounts do.
const MAIL: &[(&str, &str, &str, &str)] = &[
    ("Fold Studio", "Open studio weekend", "Events",
        "Come pull a print with us this Saturday. We’re opening the workshop for a day of letterpress, bookbinding and fresh ink."),
    ("Maya Chen", "Saturday at the market", "Weekend",
        "The flower stall is back by the east entrance. Let’s meet there at nine and pick up a few stems for the long table."),
    ("Eli Park", "Revised cover proofs", "Projects",
        "The copper foil holds up beautifully on the blue stock. I left two samples on your desk so you can see them in daylight."),
    ("Northlight Lab", "Your scans are ready", "Photography",
        "All three rolls are back from the lab. Your scans are in the shared album and the negatives are ready to collect."),
    ("June Okafor", "A note on the wayfinding", "Projects",
        "I walked the route again this morning. The sign by the lift needs to move closer to the stairs so you can see it from the door."),
    ("Jon Bell", "Re: The island ferry", "Weekend",
        "I booked the early crossing for both of us. Bring the small camera if you have room for it in your bag."),
    ("Grain Papers", "Order confirmation", "Receipts",
        "Thanks for your order. We’ll pack the linen covers separately from the text sheets and send both boxes tomorrow."),
    ("Lina Rossi", "Dinner on Friday", "Weekend",
        "I found a quiet table by the window for six. Let me know if you want to cycle over together after work."),
    ("Frame Gallery", "Artists’ talk this Thursday", "Events",
        "Join the photographers behind our new exhibition for a conversation about the changing coastline, followed by a short walk."),
    ("Book Club", "Next month’s pick", "Weekend",
        "The votes are in and we have a new collection of short stories to read. The library is holding a few extra copies for us."),
    ("Theo King", "Studio floor plan", "Projects",
        "Shifting the cutting table to the back wall gives us enough space for a second press. I’ve marked the new layout in chalk."),
    ("South Wharf", "Darkroom booking", "Photography",
        "Your place in the evening print session is confirmed. We supply the chemicals and trays, and you bring the paper."),
    ("Paper House", "Invoice for sample packs", "Receipts",
        "We’ve received payment for the sample packs. You can apply the full amount toward your first order of recycled stock."),
    ("Sam Rivera", "Photos from the coast", "Photography",
        "I made a small album from our weekend away. The picture of the boats just before the storm is still my favorite."),
    ("Ava Patel", "New type specimens", "Projects",
        "The narrow cut looks good in the captions. I’ll print the same spread in two sizes for us to compare tomorrow morning."),
    ("City Gardens", "The greenhouse is open", "Weekend",
        "The gardeners have finished planting the winter beds. Stop by this weekend for a tour of the new glasshouse."),
];

fn newsletter(intro: &str) -> String {
    format!(r#"<div style="max-width:580px;margin:12px auto;padding:0 12px">
        <div style="background:#293367;background-image:linear-gradient(115deg,#293367 52%,#5663de 52%,#5663de 68%,#ee735c 68%,#ee735c 84%,#f6b85d 84%);color:white;padding:22px;border-radius:12px">
            <b style="letter-spacing:2px">FOLD STUDIO</b>
            <h1 style="line-height:1.04;margin:32px 0 0;font-size:2.5em">A day<br>in print</h1>
        </div>
        <p style="margin:22px 0 10px">{intro}</p>
        <p>Start with a drawer of wooden type and a sheet of cotton paper. We’ll help you set a few words, mix a color and run the press. Take your poster home at the end of the day.</p>
        <div style="padding:14px 18px;background:#edf2ff;border-radius:10px">
            <b>Saturday, 10 am – 4 pm</b><br>Fold Studio, 12 Wharf Lane &nbsp;·&nbsp; Free entry
        </div>
        <p>Drop in any time, or save a spot for a guided session. We have room for eight people at each press.</p>
        <a href="https://example.test/print" style="display:inline-block;background:#4759dc;color:white;padding:10px 20px;text-decoration:none;font-weight:bold;border-radius:8px">Reserve a spot</a>
        <p style="margin-top:24px;padding-top:12px;border-top:1px solid #d5d9e3;color:#697183;font-size:.88em">
            Fold Studio &nbsp;·&nbsp; Workshop letters &nbsp;·&nbsp; <a href="https://example.test/letters">Manage subscription</a>
            <img src="https://example.test/pixel.png" width="1" height="1" alt="">
        </p>
    </div>"#)
}

pub fn populate(dir: &Path) -> Result<(), String> {
    private_dir(dir)?;
    let store = AccountConfigStore::new(dir.join("accounts.json"));
    let config = accounts();
    let now = unix_now();
    for (slot, account) in config.accounts.iter().enumerate() {
        let path = account.transport.cache_path(store.cache_path_for(&account.email));
        let mut index = MailIndex::open(&path, &account.transport.source_id(&account.email))?;
        index.begin()?;
        for (i, &(sender, subject, label, body)) in MAIL.iter().enumerate().skip(slot).step_by(config.accounts.len()) {
            let unread = matches!(i, 0 | 1 | 3 | 6 | 8);
            let starred = matches!(i, 0 | 5 | 10);
            let mut label_ids = vec!["INBOX".into()];
            if unread { label_ids.push("UNREAD".into()); }
            if starred { label_ids.push("STARRED".into()); }
            let html = if i == 0 { newsletter(body) } else { String::new() };
            let message = MailMessage {
                message_id: format!("<letter-{i}@example.test>"),
                from: format!("{sender} <{}@example.test>", sender.to_lowercase().replace(' ', ".")),
                to: account.email.clone(),
                date: now - (3 + 21 * i as i64) * 60,
                subject: subject.into(),
                body: if html.is_empty() { body.into() } else { crate::mime::html_text(&html) },
                html, body_fetched: true,
                mailboxes: vec!["Inbox".into()], labels: vec![label.into()], label_ids, unread, starred,
                ..Default::default()
            };
            index.upsert(&format!("letter-{i}"), "1", PreparedMessage::new(message))?;
        }
        index.commit()?;
    }
    store.save(&config)
}

/// All messages, including full bodies, already live in the cache.
#[derive(Clone)]
pub struct CachedSource(pub String);

impl MailSource for CachedSource {
    fn id(&self) -> &str { &self.0 }
    fn begin_sync(&mut self, _cursor: Option<&str>) -> Result<(), String> { Ok(()) }
    fn next_batch(&mut self, _budget: usize) -> Result<SourceBatch, String> {
        Ok(SourceBatch { complete: true, ..Default::default() })
    }
    fn reader(&self) -> Arc<dyn MailReader> { Arc::new(self.clone()) }
}

impl MailReader for CachedSource {
    fn read(&self, _entry: &SourceEntry) -> Result<MailMessage, String> {
        Err("Only cached messages are available offline".into())
    }
}
