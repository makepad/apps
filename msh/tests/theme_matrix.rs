//! Every desktop sheet must build and draw every band kind with no script or
//! shader error, and keep its text legible.

mod support;

use makepad_app_msh::theme::MshPalette;
use makepad_widgets::{
    desktop_style::{install, StyleSheet},
    makepad_platform::shader_error,
    theme_tokens::contrast,
    *,
};

const SHEETS: [&str; 6] = ["macos", "macos-dark", "windows", "windows-dark", "windows-2000", "omarchy"];

#[test]
fn every_desktop_sheet_draws_the_shell_legibly() {
    let scratch = support::Scratch::new("themes");
    let mut session = scratch.session();
    let commands = [
        "ls", "ls -l", "ls --grid", "cat notes.txt", "ls | chart .name .size", "diff notes.txt other.txt",
        "img 'a picture.qoi'", "preview notes.txt", "mkdir made", "ps",
    ];
    let outputs: Vec<_> = commands.iter().map(|c| (*c, scratch.run(&mut session, c))).collect();

    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    let register = |vm: &mut ScriptVm| {
        makepad_widgets::script_mod(vm);
        makepad_app_msh::script_mod(vm);
        NIL
    };
    cx.with_vm(|vm| {
        makepad_widgets::makepad_platform::script::script_mod(vm);
        register(vm);
    });
    let mut dark = Vec::new();
    for id in SHEETS {
        let palette = cx.with_vm(|vm| {
            install(vm, StyleSheet::named(id).unwrap_or_else(|| panic!("no sheet {id}")));
            vm.capture_errors();
            vm.with_reload(register);
            let errors = vm.take_errors();
            assert!(errors.is_empty(), "{id}: {errors:?}");
            MshPalette::for_vm(vm)
        });
        let _ = shader_error::take();
        let mut shell = support::Shell::new(&mut cx);
        for (command, output) in &outputs {
            let block = output.block.clone();
            let output = makepad_app_msh::session_worker::Output {
                content: output.content.clone(), source: command.to_string(), block, place: None,
            };
            shell.view().push_output(&mut cx, command, output);
        }
        for _ in 0..2 {
            shell.draw(&mut cx);
        }
        assert_eq!(shader_error::take(), None, "{id}");
        let errors = cx.with_vm(|vm| vm.take_errors());
        assert!(errors.is_empty(), "{id}: {errors:?}");

        let on = |ink: Vec4f| contrast(palette.bg.to_u32(), ink.to_u32());
        assert!(on(palette.text) >= 6.0 && on(palette.strong) >= 6.0, "{id}: body text");
        assert!(on(palette.dim) >= 3.5, "{id}: secondary text {}", on(palette.dim));
        for ink in [palette.head, palette.flag, palette.reference, palette.string, palette.splash] {
            assert!(on(ink) >= 4.0, "{id}: syntax colour {}", on(ink));
        }
        for ink in palette.series {
            assert!(on(ink) >= 2.4, "{id}: series colour {}", on(ink));
        }
        dark.push(palette.dark);
    }
    assert_eq!(dark, [false, true, false, true, false, true]);
}
