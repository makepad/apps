//! Files dragged out of a listing and dropped on the prompt.

mod support;

use makepad_app_msh::{drag, scrollback::Scrollback};
use makepad_widgets::*;
use std::sync::{Arc, Mutex};

#[test]
fn a_listing_row_drags_and_drops_back_as_a_quoted_path_without_running() {
    let scratch = support::Scratch::new("drag");
    let mut session = scratch.session();
    let listing = scratch.run(&mut session, "ls");

    let mut back = Scrollback::default();
    let key = back.push("ls".into(), scratch.0.clone());
    back.update(key, |e| e.set_content(listing.content.clone()));
    let entry = back.get(key).unwrap();
    let position = (0..entry.order.len())
        .find(|&i| entry.row_path(i).is_some_and(|p| p.ends_with("a picture.qoi")))
        .unwrap();
    let paths = entry.drag_paths(position);
    assert_eq!(paths, [scratch.0.join("a picture.qoi")]);
    let items = drag::items(&paths).unwrap();
    assert!(matches!(&items[..], [DragItem::FilePath { internal_id: None, .. }]));
    assert_eq!(drag::chip_label(&paths), "a picture.qoi");
    assert_eq!(drag::dropped_paths(&items), paths);

    // A multi-selection travels together.
    back.update(key, |e| {
        let order = e.order.clone();
        e.selection.click(&order, 0, false, false);
        e.selection.click(&order, order.len() - 1, false, true);
    });
    let entry = back.get(key).unwrap();
    assert_eq!(entry.drag_paths(0).len(), entry.order.len());

    // Drop on the live prompt.
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    cx.with_vm(|vm| {
        makepad_widgets::script_mod(vm);
        makepad_app_msh::script_mod(vm);
    });
    let mut shell = support::Shell::new(&mut cx);
    for _ in 0..2 {
        shell.draw(&mut cx);
    }
    let drop = Event::Drop(DropEvent {
        window_id: CxWindowPool::id_zero(),
        modifiers: KeyModifiers::default(),
        handled: Arc::new(Mutex::new(false)),
        abs: dvec2(support::PANE.x * 0.5, support::PANE.y - 20.0),
        items: Arc::new(items),
    });
    shell.root.handle_event(&mut cx, &drop, &mut Scope::empty());
    let line = shell.view().prompt_line(&mut cx);
    assert_eq!(line, format!("{} ", makepad_app_msh::prompt::quote(paths[0].to_str().unwrap())));
    assert!(line.starts_with('\'') && !line.contains('\n'));
    assert!(shell.view().scrollback().is_empty(), "dropping must never submit");
}
