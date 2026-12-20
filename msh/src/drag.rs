//! Dragging files out of msh and dropped files into the prompt.

use makepad_widgets::{drag_visual::CxDragVisualExt, *};
use std::path::{Path, PathBuf};

/// The drag payload for `paths`, matching what Files sends. The wire accepts
/// UTF-8 only, and a different path is never substituted.
pub fn items(paths: &[PathBuf]) -> Option<Vec<DragItem>> {
    let items: Option<Vec<_>> = paths.iter().map(|path| Some(DragItem::FilePath {
        path: path.to_str()?.to_owned(),
        internal_id: None,
    })).collect();
    items.filter(|items| !items.is_empty())
}

pub fn chip_label(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one.file_name().map_or_else(
            || one.to_string_lossy().into_owned(),
            |n| n.to_string_lossy().into_owned(),
        ),
        many => format!("{} items", many.len()),
    }
}

pub fn start(cx: &mut Cx, paths: &[PathBuf], chip: &ScriptObjectRef) {
    let Some(items) = items(paths) else { return };
    let chip = cx.with_vm(|vm| WidgetRef::script_from_value(vm, chip.as_object().into()));
    chip.label(cx, ids!(label)).set_text(cx, &chip_label(paths));
    cx.start_dragging_with(items, chip, dvec2(14.0, 10.0));
}

/// The file paths a drag carries; plain strings are left to the text path.
pub fn dropped_paths(items: &[DragItem]) -> Vec<PathBuf> {
    items.iter().filter_map(|item| match item {
        DragItem::FilePath { path, .. } if !path.is_empty() => Some(Path::new(path).to_path_buf()),
        _ => None,
    }).collect()
}
