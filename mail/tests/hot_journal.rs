#![forbid(unsafe_code)]
#![cfg(not(target_arch = "wasm32"))]

//! Exercise the real pager's reserved-byte probe and rollback on a synthetic
//! local draft database. A live writer must keep its journal on reopen.
use makepad_sqlite::{journal::{journal_path, Journal}, lock::process_lock, Connection, Pager, Value};
use std::{fs, time::{Duration, SystemTime, UNIX_EPOCH}};

#[test]
fn hot_journal_reopens_only_after_the_writer_is_gone() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("mail-journal-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("drafts.sqlite3");
    let mut db = Connection::open(&path, Duration::ZERO).unwrap();
    db.execute("CREATE TABLE drafts(body TEXT)", &[]).unwrap();
    db.execute("INSERT INTO drafts VALUES ('saved')", &[]).unwrap();
    drop(db);
    let page_size = Pager::open_rw(&path, Duration::ZERO).unwrap().page_size();
    let original = fs::read(&path).unwrap();
    let mut damaged = original.clone();
    let offset = damaged.windows(5).rposition(|w| w == b"saved").unwrap();
    damaged[offset..offset + 5].copy_from_slice(b"torn!");

    let writer = process_lock(&path);
    assert!(writer.acquire_write(Duration::ZERO));
    let pages = (original.len() / page_size) as u32;
    let mut journal = Journal::create(&path, page_size, pages, 42).unwrap();
    for (i, page) in original.chunks_exact(page_size).enumerate() {
        journal.record(i as u32 + 1, page).unwrap();
    }
    journal.commit_journal().unwrap();
    fs::write(&path, &damaged).unwrap();
    drop(Pager::open_rw(&path, Duration::ZERO).unwrap());
    assert_eq!(fs::read(&path).unwrap(), damaged);
    assert!(journal_path(&path).exists());
    drop(journal);
    writer.release_write();

    let mut reopened = Connection::open(&path, Duration::ZERO).unwrap();
    assert_eq!(reopened.query("SELECT body FROM drafts", &[]).unwrap().scalar(), Some(&Value::text("saved")));
    drop(reopened);
    assert!(!journal_path(&path).exists());
    assert_eq!(fs::read(&path).unwrap(), original);
    fs::remove_dir_all(dir).unwrap();
}
