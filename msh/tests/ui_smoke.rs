//! The session worker answers over its mailbox without the UI ever blocking.

mod support;

use makepad_app_msh::{
    render::{table::ROW_HEIGHT, Content},
    scrollback::HEADER_HEIGHT,
    session_worker::{Request, SessionWorker, Update},
};
use makepad_msh_core::CancelToken;
use makepad_widgets::*;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

fn next(worker: &mut SessionWorker) -> Update {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(update) = worker.poll() {
            return update;
        }
        assert!(Instant::now() < deadline, "the session worker did not answer");
        std::thread::yield_now();
    }
}

#[test]
fn commands_run_in_order_and_report_context() {
    let scratch = support::Scratch::new("worker");
    let mut cx = Cx::new(Box::new(|_, _| {}));
    let mut worker = SessionWorker::spawn(&mut cx, scratch.0.clone(), scratch.0.clone(), None).unwrap();
    let Update::Ready(context) = next(&mut worker) else { panic!("expected the first context") };
    assert_eq!(context.cwd, scratch.0);
    assert!(context.names.contains(&"folder/".to_owned()));

    for (ticket, source) in ["cd folder", "echo hello", "ls | |"].into_iter().enumerate() {
        worker.submit(Request { ticket: ticket as u64, source: source.into(), cancel: CancelToken::new() });
    }
    let Update::Done { ticket: 0, context, .. } = next(&mut worker) else { panic!("cd") };
    assert_eq!(context.cwd, scratch.0.join("folder"));
    let Update::Done { ticket: 1, outputs, .. } = next(&mut worker) else { panic!("echo") };
    assert!(matches!(&outputs[0].content, Content::Text(pages) if pages.line(0) == "hello"));
    assert_eq!(outputs[0].source, "echo hello");
    let Update::Done { ticket: 2, outputs, rejected, .. } = next(&mut worker) else { panic!("parse error") };
    assert!(outputs.is_empty() && rejected.is_some());

    let cancel = CancelToken::new();
    cancel.cancel();
    worker.submit(Request { ticket: 3, source: "ls".into(), cancel });
    let Update::Done { ticket: 3, outputs, .. } = next(&mut worker) else { panic!("cancelled") };
    assert_eq!(outputs[0].block.status, 130);
}

#[test]
fn space_on_a_row_opens_quick_look_and_space_again_closes_it() {
    let scratch = support::Scratch::new("quicklook");
    let listing = scratch.run(&mut scratch.session(), "ls");
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    cx.with_vm(|vm| {
        makepad_widgets::script_mod(vm);
        makepad_app_msh::script_mod(vm);
    });
    let mut shell = support::Shell::new(&mut cx);
    shell.view().push_output(&mut cx, "ls", listing);
    for _ in 0..2 {
        shell.draw(&mut cx);
    }
    // The first row: below the 36 point title bar and the block's prompt line.
    let press = Event::MouseDown(MouseDownEvent {
        abs: dvec2(300.0, 36.0 + HEADER_HEIGHT + ROW_HEIGHT * 0.5),
        button: MouseButton::PRIMARY,
        window_id: CxWindowPool::id_zero(),
        modifiers: KeyModifiers::default(),
        handled: Cell::new(Area::Empty),
        time: 0.0,
    });
    shell.root.handle_event(&mut cx, &press, &mut Scope::empty());
    // Focus moves once the press's actions have gone round.
    cx.handle_actions();
    let space = Event::KeyDown(KeyEvent { key_code: KeyCode::Space, ..Default::default() });
    shell.root.handle_event(&mut cx, &space, &mut Scope::empty());
    assert!(shell.view().sheet_open(), "Space opens Quick Look");
    shell.root.handle_event(&mut cx, &space, &mut Scope::empty());
    assert!(!shell.view().sheet_open(), "Space closes it again");
}
