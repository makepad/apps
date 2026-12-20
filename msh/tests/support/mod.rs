//! A shell view drawn headlessly, fed by a real session over a scratch folder.

#![allow(dead_code)]

use makepad_app_msh::{render::Content, session_worker::Output, MshView};
use makepad_msh_core::{LocalFsProvider, Session};
use makepad_msh_splash::SplashEngine;
use makepad_widgets::{makepad_draw::cx_draw::CxDraw, *};
use std::{path::PathBuf, sync::Arc};

pub const PANE: DVec2 = DVec2 { x: 900.0, y: 700.0 };

/// A one-pixel QOI picture.
pub const PIXEL: &[u8] = b"qoif\0\0\0\x01\0\0\0\x01\x03\0\xfe\xff\0\0\0\0\0\0\0\0\0\x01";

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("msh-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("notes.txt"), "one\ntwo\n").unwrap();
        std::fs::write(dir.join("other.txt"), "one\nthree\n").unwrap();
        std::fs::write(dir.join("a picture.qoi"), PIXEL).unwrap();
        Self(dir)
    }

    pub fn session(&self) -> Session {
        Session::new(Arc::new(LocalFsProvider::new()), self.0.clone()).with_splash(Arc::new(SplashEngine::new()))
    }

    pub fn run(&self, session: &mut Session, command: &str) -> Output {
        let block = session.run(command).unwrap();
        assert!(block.err.is_empty(), "{command}: {}", block.err);
        let content = Content::prepare(&block);
        Output { block, source: command.to_owned(), content, place: None }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Shell {
    pub root: WidgetRef,
    pub pass: DrawPass,
    pub draw_list: DrawList2d,
}

impl Shell {
    pub fn new(cx: &mut Cx) -> Self {
        let root = cx.with_vm(|vm| {
            let value = script_eval!(vm, {
                use mod.widgets.*
                MshView {}
            });
            WidgetRef::script_from_value(vm, value)
        });
        assert!(root.borrow::<MshView>().is_some(), "MshView did not instantiate");
        Self { root, pass: DrawPass::new(cx), draw_list: DrawList2d::new(cx) }
    }

    pub fn view(&self) -> std::cell::RefMut<'_, MshView> {
        self.root.borrow_mut::<MshView>().unwrap()
    }

    pub fn draw(&mut self, cx: &mut Cx) {
        self.pass.set_size(cx, PANE);
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(cx, &event);
        let mut cx2d = Cx2d::new(&mut draw);
        cx2d.begin_pass(&self.pass, None);
        self.draw_list.begin_always(&mut cx2d);
        cx2d.begin_root_turtle(PANE, Layout::flow_down());
        let _ = self.root.draw_walk(&mut cx2d, &mut Scope::empty(), Walk::fill());
        cx2d.end_pass_sized_turtle();
        self.draw_list.end(&mut cx2d);
        cx2d.end_pass(&self.pass);
    }
}
