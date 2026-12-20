//! Translate file-worker selections and undo receipts to the shared Trash API.
use super::{MountInfo, OpKind, OpRequest, OpUpdate, TrashBackend, TrashEntry, Undo, Updates};
use crate::vfs::read_only;
use makepad_file_trash::{EmptyProgress, RestoreConflictPolicy, TrashContext, TrashError};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

/// Restore one entry to its original, or a free, path.
pub(crate) fn put_back(store: &TrashBackend, entry: &TrashEntry, policy: RestoreConflictPolicy)
    -> Result<PathBuf, TrashError> {
    let (path, _) = store.put_back(&entry.id, policy)?;
    Ok(path)
}

/// Permanently delete exactly these entries.
pub(crate) fn delete(store: &TrashBackend, entries: &[TrashEntry], cancel: &AtomicBool,
    progress: &mut dyn FnMut(EmptyProgress)) -> Result<(), TrashError> {
    let ids: Vec<_> = entries.iter().map(|entry| entry.id.clone()).collect();
    store.empty_trash(Some(&ids), cancel, progress)
}

pub(super) fn run(
    store: &TrashBackend,
    request: &OpRequest,
    cancel: &AtomicBool,
    updates: &Updates,
    mounts: &[MountInfo],
) -> OpUpdate {
    let (id, kind) = (request.id, request.kind);
    let fail = |message| OpUpdate::Failed { id, kind, message };
    if request.sources.is_empty() {
        return fail("Nothing selected".into());
    }
    if kind == OpKind::Trash {
        let context = TrashContext { source_surface: "files", desktop_pos: None };
        let mut entries = Vec::new();
        let mut touched = Vec::new();
        let mut failure = None;
        let mut vault = Vec::new();
        for path in &request.sources {
            if cancel.load(Ordering::Acquire) { break; }
            match store.trash(path, context) {
                Ok(receipt) => {
                    let entry = receipt.entry;
                    updates.progress(id, kind, entries.len() as u64 + 1, request.sources.len() as u64, entry.display_name.clone());
                    touched.push(entry.trashed_path.clone());
                    entries.push(entry);
                }
                // Never Trash and never a plain unlink: the person confirms a shred.
                Err(TrashError::VaultRequiresShred(path)) => vault.push(path),
                Err(error) => {
                    failure = Some(error.to_string());
                    break;
                }
            }
        }
        let count = entries.len();
        if count == 0 && !vault.is_empty() {
            return OpUpdate::ShredRequired { id, paths: vault };
        }
        let message = if !vault.is_empty() {
            format!("Moved {count} item(s) to Trash · Vault items were kept and need shredding")
        } else if let Some(message) = failure {
            if count == 0 { return fail(message); }
            format!("Moved {count} item(s) to Trash · {message}")
        } else if count < request.sources.len() {
            format!("Cancelled · Moved {count} item(s) to Trash")
        } else {
            format!("Moved {count} item(s) to Trash")
        };
        let undo = (!entries.is_empty()).then_some(Undo::Trashed { entries });
        return OpUpdate::Done { id, kind, message, undo, touched, retired_ids: Vec::new() };
    }

    // Only operate on the exact payloads selected before confirmation.
    // In particular, never turn a stale selection into an unfiltered empty.
    let entries = match selected_entries(store, request, mounts) {
        Ok(entries) => entries,
        Err(message) => return fail(message),
    };
    if kind == OpKind::RestoreFromTrash {
        return restore(store, id, &entries, cancel, updates, mounts);
    }
    if !matches!(kind, OpKind::DeletePermanent | OpKind::EmptyTrash) {
        return fail("Invalid Trash operation".into());
    }
    let mut deleted = 0;
    let result = delete(store, &entries, cancel, &mut |progress| {
        deleted = progress.deleted_items;
        updates.progress(id, kind, deleted, progress.total_items, progress.current_name);
    });
    // The backend reports counts in filesystem order. Reconcile only an
    // interrupted operation, where a filename cannot disambiguate duplicates.
    let mut retired_ids: Vec<_> = entries.into_iter().map(|entry| entry.id).collect();
    if deleted < retired_ids.len() as u64 {
        let remaining = match store.list() {
            Ok(entries) => entries.into_iter().map(|entry| entry.id).collect::<HashSet<_>>(),
            Err(error) => return fail(format!("Deleted {deleted} item(s) · {error}")),
        };
        retired_ids.retain(|id| !remaining.contains(id));
    }
    let message = match result {
        Err(error) if retired_ids.is_empty() => return fail(error.to_string()),
        Err(error) => format!("Deleted {deleted} item(s) · {error}"),
        Ok(()) if cancel.load(Ordering::Acquire) => format!("Cancelled · Deleted {deleted} item(s)"),
        Ok(()) => format!("Permanently deleted {deleted} item(s)"),
    };
    OpUpdate::Done { id, kind, message, undo: None, touched: Vec::new(), retired_ids }
}

fn selected_entries(store: &TrashBackend, request: &OpRequest, mounts: &[MountInfo]) -> Result<Vec<TrashEntry>, String> {
    let changed = || "Trash changed. Review the selection and try again.".to_string();
    if request.trash_ids.len() != request.sources.len() {
        return Err(changed());
    }
    let mut current = HashMap::new();
    for entry in store.list().map_err(|error| error.to_string())? {
        if current.insert(entry.id.clone(), entry).is_some() {
            return Err(changed());
        }
    }
    request.trash_ids.iter().zip(&request.sources).map(|(id, path)| {
        let entry = current.remove(id).filter(|entry| &entry.trashed_path == path).ok_or_else(changed)?;
        if read_only(mounts, path) {
            return Err(format!("“{}” is on a read-only volume", entry.display_name));
        }
        Ok(entry)
    }).collect()
}

pub(super) fn restore(
    store: &TrashBackend,
    id: u64,
    entries: &[TrashEntry],
    cancel: &AtomicBool,
    updates: &Updates,
    mounts: &[MountInfo],
) -> OpUpdate {
    let kind = OpKind::RestoreFromTrash;
    let mut touched = Vec::new();
    let mut failure = None;
    for entry in entries {
        if cancel.load(Ordering::Acquire) { break; }
        if read_only(mounts, &entry.original_path) || read_only(mounts, &entry.trashed_path) {
            failure = Some("This volume is read-only".into());
            break;
        }
        match put_back(store, entry, RestoreConflictPolicy::KeepBoth) {
            Ok(path) => {
                touched.push(path);
                updates.progress(id, kind, touched.len() as u64, entries.len() as u64, entry.display_name.clone());
            }
            Err(error) => {
                failure = Some(error.to_string());
                break;
            }
        }
    }
    let count = touched.len();
    let message = if let Some(message) = failure {
        if count == 0 { return OpUpdate::Failed { id, kind, message }; }
        format!("Put back {count} item(s) · {message}")
    } else if count < entries.len() {
        format!("Cancelled · Put back {count} item(s)")
    } else {
        format!("Put back {count} item(s)")
    };
    let retired_ids = entries[..count].iter().map(|entry| entry.id.clone()).collect();
    OpUpdate::Done { id, kind, message, undo: None, touched, retired_ids }
}
