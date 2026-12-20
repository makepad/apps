//! The Linux VM splice: `vm` and `@linux` lines, path translation, piped
//! execs, the fallback and the terminal band, against a scripted guest, and
//! once against the real host session and guest init over loopback.

mod support;

use makepad_app_msh::{
    providers::guest::{
        command::{parse, Fallback, RunSpec, VmCommand},
        mock::{MockCall, MockGuest, MockRun},
        shell::{Live, STATUS_UNKNOWN},
        GuestVmProvider, VmMsg, VmState, VmUpdate,
    },
    render::{
        pty_band::{self, cell_colors, PtyState},
        Act, BandAction, Content, Target,
    },
    scrollback::{Band, Status},
    session_worker::{Output, Request, SessionWorker, Update},
    theme::MshPalette,
};
use makepad_msh_core::CancelToken;
use makepad_msh_splash::SplashEngine;
use makepad_widgets::{
    desktop_style::{install, StyleSheet},
    theme_tokens::contrast,
    *,
};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc::Receiver, Arc},
    time::{Duration, Instant},
};

const SIGINT: i32 = 2;

fn wait<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::yield_now();
    }
}

fn command(line: &str) -> Result<VmCommand, String> {
    parse(line, Some(&SplashEngine::new())).unwrap_or_else(|| panic!("not a VM line: {line}"))
}

fn run_spec(line: &str) -> RunSpec {
    match command(line) {
        Ok(VmCommand::Run(run)) => run,
        other => panic!("{line}: {other:?}"),
    }
}

#[test]
fn linux_lines_keep_their_words_literal_and_use_no_shell() {
    let run = run_spec("@linux python3 -c 'print(\"$x; rm\")' *.rs '~'");
    assert_eq!(run.argv, ["python3", "-c", "print(\"$x; rm\")", "*.rs", "~"]);
    assert!(!run.pty && run.stages.is_empty());
    assert_eq!(run_spec("@linux git log --oneline"), run_spec("vm run -- git log --oneline"));
    assert_eq!(run_spec("vm exec git status").argv, ["git", "status"]);
    let run = run_spec("@linux --pty claude --resume");
    assert!(run.pty);
    assert_eq!(run.argv, ["claude", "--resume"]);
    let run = run_spec("vm run --pty --cwd /workspace/src --env A=b=c -- vim --cwd x");
    assert_eq!((run.cwd.as_deref(), run.env), (Some("/workspace/src"), vec![("A".to_owned(), "b=c".to_owned())]));
    assert_eq!(run.argv, ["vim", "--cwd", "x"]);
    let run = run_spec("@linux cargo test | lines | head 20 | grep 'a|b'");
    assert_eq!(run.argv, ["cargo", "test"]);
    assert_eq!(run.downstream("/p"), "head -n 20 < '/p' | grep 'a|b'");
    assert_eq!(run_spec("@linux ls | lines").downstream("/p"), "cat < '/p'");
    for refused in [
        "@linux echo $HOME", "@linux echo a; rm b", "@linux make && echo ok", "@linux ls > out",
        "@linux sleep 1 &", "@linux", "vm run --", "@linux --pty top | head", "vm status | head",
        "vm run --env =x -- a", "@linux python -c print(1)",
    ] {
        assert!(command(refused).is_err(), "{refused} must be refused");
    }
    assert!(parse("vmstat", None).is_none() && parse("echo vm", None).is_none());
    assert_eq!(command("vm"), Ok(VmCommand::Status));
    assert_eq!(command("vm fallback auto"), Ok(VmCommand::Fallback(Some(Fallback::Auto))));
}

/// A session worker with its VM, as the view wires them.
struct Shell {
    worker: SessionWorker,
    vm: GuestVmProvider,
    updates: Receiver<VmUpdate>,
    ticket: u64,
}

struct Ran {
    output: Output,
    out: Vec<u8>,
    err: Vec<u8>,
}

impl Ran {
    fn status(&self) -> i32 {
        self.output.block.status
    }

    fn bytes(&self) -> Vec<u8> {
        self.output.block.value().unwrap().bytes().unwrap().to_vec()
    }

    fn text(&self) -> String {
        match &self.output.content {
            Content::Table(rows) => {
                let value = makepad_msh_core::MshValue::Table(rows.batch.clone());
                makepad_app_msh::session_worker::value_text(&value)
            }
            Content::Text(pages) => String::from_utf8_lossy(&pages.data).into_owned(),
            _ => self.output.block.err.clone(),
        }
    }
}

impl Shell {
    fn new(root: &Path) -> (Cx, Self) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let (vm, updates) = GuestVmProvider::spawn(&mut cx).unwrap();
        let worker = SessionWorker::spawn(&mut cx, root.to_path_buf(), root.to_path_buf(), Some(vm.clone())).unwrap();
        let shell = Self { worker, vm, updates, ticket: 0 };
        (cx, shell)
    }

    fn attach(&self, guest: &MockGuest) {
        assert!(self.vm.attach(guest.transport(self.vm.waker())));
    }

    fn submit(&mut self, line: &str) -> CancelToken {
        self.ticket += 1;
        let cancel = CancelToken::new();
        self.worker.submit(Request { ticket: self.ticket, source: line.into(), cancel: cancel.clone() });
        cancel
    }

    fn update(&mut self) -> Update {
        let (worker, updates) = (&mut self.worker, &self.updates);
        wait("the session worker", || {
            while updates.try_recv().is_ok() {}
            worker.poll()
        })
    }

    fn finish(&mut self) -> Ran {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        loop {
            match self.update() {
                Update::Live { live: Live::Out(data), .. } => out.extend(data),
                Update::Live { live: Live::Err(data), .. } => err.extend(data),
                Update::Done { ticket, mut outputs, rejected, .. } => {
                    assert_eq!(ticket, self.ticket);
                    let output = match rejected {
                        Some(diag) => panic!("rejected: {}", diag.message),
                        None => outputs.pop().unwrap(),
                    };
                    return Ran { output, out, err };
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, line: &str) -> Ran {
        self.submit(line);
        self.finish()
    }

    fn started(&mut self) {
        while !matches!(self.update(), Update::Live { live: Live::Started { .. }, .. }) {}
    }

    /// The guest calls, once everything sent to the VM thread was handled.
    fn calls(&self, guest: &MockGuest) -> Vec<MockCall> {
        self.vm.info();
        guest.calls()
    }
}

fn execs(calls: &[MockCall]) -> Vec<&makepad_agent_vm::exec_client::ExecRequest> {
    calls.iter().filter_map(|c| match c {
        MockCall::Exec(request) => Some(request),
        _ => None,
    }).collect()
}

fn scratch(name: &str) -> (support::Scratch, PathBuf) {
    let scratch = support::Scratch::new(name);
    let root = scratch.0.canonicalize().unwrap();
    (scratch, root)
}

#[test]
fn a_run_starts_in_the_mapped_directory_and_nowhere_else() {
    let (_scratch, root) = scratch("vm-paths");
    let mapper = makepad_agent_vm::path_map::WorkspacePathMapper::new(&root).unwrap();
    let guest_folder = mapper.to_guest(&root.join("folder")).unwrap();
    assert_eq!(guest_folder, "/workspace/folder");
    assert_eq!(mapper.to_host(&guest_folder), Ok(root.join("folder")));

    let guest = MockGuest::new(|_| MockRun { code: Some(0), ..MockRun::default() }).workspace(&root.join("folder"));
    let (_cx, mut shell) = Shell::new(&root);
    shell.attach(&guest);
    for (line, why) in [
        ("@linux ls", "not mounted"),
        ("vm run --cwd /secrets -- ls", "/secrets"),
        ("vm run --cwd /secrets/keys -- ls", "/secrets"),
        ("vm run --cwd /workspace/../escape -- ls", "`..`"),
        ("vm run --cwd ../escape -- ls", "`..`"),
        ("vm run --cwd /etc -- ls", "not mounted"),
    ] {
        let ran = shell.run(line);
        assert_eq!(ran.status(), 1, "{line}");
        assert!(ran.output.block.err.contains(why), "{line}: {}", ran.output.block.err);
    }
    assert!(execs(&shell.calls(&guest)).is_empty(), "a refused run must not reach the guest");
    assert!(shell.run("vm mount /").output.block.err.contains("cannot be changed"));

    shell.run("cd folder");
    let ran = shell.run("@linux ls -a");
    assert_eq!((ran.status(), ran.output.place.as_deref()), (0, Some("/workspace")));
    shell.run("vm run --cwd /workspace/sub --env K=v -- env");
    let calls = shell.calls(&guest);
    let sent = execs(&calls);
    assert_eq!(sent[0].argv, ["ls", "-a"]);
    assert_eq!((sent[1].cwd.as_str(), sent[1].env.len()), ("/workspace/sub", 1));
    assert!(!sent[0].stdin_open);
}

#[test]
fn flooded_ports_drain_and_downstream_stages_interrupt_the_guest() {
    let (_scratch, root) = scratch("vm-streams");
    // Far more than one credit window on both ports.
    let out: Vec<u8> = (0..60_000).flat_map(|n| format!("{n}\n").into_bytes()).collect();
    let err = vec![b'e'; 300_000];
    let (program_out, program_err) = (out.clone(), err.clone());
    let guest = MockGuest::new(move |request| match request.argv[0].as_str() {
        "flood" => MockRun { stdout: program_out.clone(), stderr: program_err.clone(), code: Some(3) },
        _ => MockRun { stdout: program_out.clone(), stderr: Vec::new(), code: None },
    }).workspace(&root);
    let (_cx, mut shell) = Shell::new(&root);
    shell.attach(&guest);

    let ran = shell.run("@linux flood");
    assert_eq!(ran.status(), 3, "{}", ran.output.block.err);
    assert_eq!(ran.bytes(), out);
    assert_eq!((ran.out, ran.err), (out, err));
    let serial = ran.output.block.run.block.serial;
    assert!(serial > 0, "a run's output has a $N");
    assert!(!shell.calls(&guest).contains(&MockCall::ExecSignal(SIGINT)));

    let ran = shell.run("vm run -- yes | lines | head 3");
    assert_eq!((ran.status(), ran.bytes()), (0, b"0\n1\n2\n".to_vec()));
    let calls = shell.calls(&guest);
    assert!(calls.contains(&MockCall::ExecSignal(SIGINT)) && calls.contains(&MockCall::ExecDiscard), "{calls:?}");
    assert_eq!(shell.vm.info().active_execs, 0);
    assert_eq!(shell.run("echo after").bytes(), b"after\n");
}

#[test]
fn ctrl_c_seals_130_and_a_dropped_vm_is_unknown_and_never_retried() {
    let (_scratch, root) = scratch("vm-cancel");
    let guest = MockGuest::new(|_| MockRun::default()).workspace(&root);
    let (_cx, mut shell) = Shell::new(&root);
    shell.attach(&guest);

    let cancel = shell.submit("@linux sleep 100");
    shell.started();
    cancel.cancel();
    assert!(shell.vm.send(VmMsg::Cancel { ticket: shell.ticket }));
    let ran = shell.finish();
    assert_eq!(ran.status(), 130);
    assert!(shell.calls(&guest).contains(&MockCall::ExecSignal(SIGINT)));

    shell.submit("@linux sleep 100");
    shell.started();
    guest.disconnect();
    let ran = shell.finish();
    assert_eq!(ran.status(), STATUS_UNKNOWN);
    assert_eq!(ran.output.block.err, "Unknown (VM disconnected)\n");
    assert_eq!(execs(&shell.calls(&guest)).len(), 2, "nothing is retried");
    assert!(shell.vm.info().state == VmState::Disconnected);
    assert!(shell.run("@linux ls").output.block.err.contains("VM disconnected"));
}

#[test]
fn the_fallback_is_opt_in_and_a_stopped_vm_refuses() {
    let (_scratch, root) = scratch("vm-fallback");
    let (_cx, mut shell) = Shell::new(&root);
    let status = shell.run("vm status").text();
    assert!(status.contains("stopped") && status.contains("hint"), "{status}");
    for line in ["@linux ls", "vm run -- ls", "vm diff", "vm open"] {
        let ran = shell.run(line);
        assert!(ran.output.block.err.contains("VM stopped"), "{line}: {}", ran.output.block.err);
    }

    shell.submit("cargo test");
    let Update::Done { rejected: Some(diag), .. } = shell.update() else { panic!("off: native diagnostic") };
    assert!(diag.message.contains("unknown command cargo") && diag.message.contains("@linux cargo"), "{}", diag.message);

    assert!(shell.run("vm fallback ask").text().contains("ask"));
    shell.submit("cargo test");
    let Update::Offer { line, context, .. } = shell.update() else { panic!("ask: an offer") };
    assert_eq!((line.as_str(), context.vm_fallback), ("@linux cargo test", Fallback::Ask));

    shell.run("vm fallback auto");
    assert!(shell.run("cargo test").output.block.err.contains("VM stopped"));

    let guest = MockGuest::new(|_| MockRun { stdout: b"ran\n".to_vec(), code: Some(0), ..MockRun::default() })
        .workspace(&root);
    shell.attach(&guest);
    let ran = shell.run("cargo test | head -n 1");
    assert_eq!((ran.bytes(), ran.output.place.as_deref()), (b"ran\n".to_vec(), Some("/workspace")));
    assert_eq!(execs(&shell.calls(&guest))[0].argv, ["cargo", "test"]);
    // Native commands are never forwarded, and an ask never runs by itself.
    assert_eq!(shell.run("echo native").bytes(), b"native\n");
    shell.run("vm fallback ask");
    shell.submit("cargo build");
    assert!(matches!(shell.update(), Update::Offer { .. }));
    assert_eq!(execs(&shell.calls(&guest)).len(), 1);
    assert!(shell.run("vm status").text().contains("running"));
}

fn until(cx: &mut Cx, shell: &mut support::Shell, what: &str, ready: impl Fn(&makepad_app_msh::MshView) -> bool) {
    wait(what, || {
        shell.root.handle_event(cx, &Event::Signal, &mut Scope::empty());
        ready(&shell.view()).then_some(())
    })
}

fn pty_of(view: &makepad_app_msh::MshView) -> Option<(u64, Arc<pty_band::PtyView>, Status)> {
    let entry = view.scrollback().entries().last()?;
    match &entry.content {
        Content::Pty(pty) => Some((entry.key, pty.clone(), entry.status)),
        _ => None,
    }
}

fn press(view: &mut makepad_app_msh::MshView, cx: &mut Cx, key: u64, target: Target) {
    view.band_action(cx, BandAction::Press { key, band: Band::Pty, target, modifiers: KeyModifiers::default(), taps: 1 });
}

#[test]
fn a_terminal_band_draws_takes_keys_resizes_and_freezes_on_exit() {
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
    for (sheet, dark) in [("macos", false), ("macos-dark", true)] {
        let palette = cx.with_vm(|vm| {
            install(vm, StyleSheet::named(sheet).unwrap());
            vm.with_reload(register);
            MshPalette::for_vm(vm)
        });
        assert_eq!(palette.dark, dark);
        // Named, extended and true colours all stay legible on the card.
        let table = makepad_terminal_core::Palette::default_palette();
        use makepad_terminal_core::{Cell, Color};
        let colors = (0..=15).map(Color::Palette).chain([
            Color::Default, Color::Palette(16), Color::Palette(231), Color::Rgb(255, 255, 0), Color::Rgb(0, 0, 40),
        ]);
        for color in colors {
            let mut cell = Cell::default();
            cell.style.fg = color;
            let (ink, _) = cell_colors(&cell, &palette, &table);
            let ratio = contrast(palette.panel.to_u32(), ink.to_u32());
            assert!(ratio >= 2.9, "{sheet} {color:?}: {ratio}");
        }

        let mut red = Cell::default();
        red.style.fg = Color::Palette(1);
        let (ink, _) = cell_colors(&red, &palette, &table);
        assert!(ink.x > ink.y + 0.15 && ink.x > ink.z + 0.15, "{sheet}: ANSI red stays red: {ink:?}");

        let scratch = support::Scratch::new("vm-pty");
        let guest = MockGuest::new(|_| MockRun::default()).workspace(&scratch.0.canonicalize().unwrap());
        let mut shell = support::Shell::new(&mut cx);
        let vm = shell.view().guest_vm(&mut cx).unwrap();
        assert!(vm.attach(guest.transport(vm.waker())));
        // The view starts where the process is; the mapping is the scratch's.
        shell.view().submit(&mut cx, "vm run --pty --cwd /workspace -- top".into());
        until(&mut cx, &mut shell, "the terminal", |v| pty_of(v).is_some_and(|p| p.1.cwd == "/workspace"));
        guest.pty_output(b"\x1b[31mred\x1b[0m hello \xe2\x9c\x93\r\n\x1b[7mbar\x1b[0m\x1b[6n");
        until(&mut cx, &mut shell, "output", |v| pty_of(v).is_some_and(|p| p.1.snapshot.text().contains("red hello")));
        let (key, pty, status) = pty_of(&shell.view()).unwrap();
        assert_eq!((pty.title.as_str(), status), ("top", Status::Running));
        assert_eq!(pty.snapshot.rows[0][0].style.fg, Color::Palette(1));

        for _ in 0..2 {
            shell.draw(&mut cx);
        }
        cx.handle_actions();
        let sent = |want: &dyn Fn(&MockCall) -> bool| {
            vm.info();
            guest.calls().iter().any(|c| want(c))
        };
        assert!(sent(&|c| matches!(c, MockCall::Resize(cols, rows) if *cols > 80 && *rows >= 10)), "{:?}", guest.calls());
        // The cursor position the program asked for went back to it.
        assert!(sent(&|c| matches!(c, MockCall::Input(data) if data.starts_with(b"\x1b[2;"))));

        press(&mut shell.view(), &mut cx, key, Target::Terminal);
        // Focus moves once a press's actions have gone round.
        cx.widget_action(shell.root.widget_uid(), 0u8);
        cx.handle_actions();
        let text = Event::TextInput(TextInputEvent { input: "q".into(), ..Default::default() });
        shell.root.handle_event(&mut cx, &text, &mut Scope::empty());
        let up = Event::KeyDown(KeyEvent { key_code: KeyCode::ArrowUp, ..Default::default() });
        shell.root.handle_event(&mut cx, &up, &mut Scope::empty());
        assert!(sent(&|c| *c == MockCall::Input(b"q".to_vec())), "{:?}", guest.calls());
        assert!(sent(&|c| *c == MockCall::Input(b"\x1b[A".to_vec())), "{:?}", guest.calls());
        press(&mut shell.view(), &mut cx, key, Target::Act(Act::Interrupt));
        assert!(sent(&|c| *c == MockCall::PtySignal(SIGINT)));
        press(&mut shell.view(), &mut cx, key, Target::Act(Act::Pop));
        for _ in 0..2 {
            shell.draw(&mut cx);
        }
        assert!(sent(&|c| matches!(c, MockCall::Resize(_, rows) if *rows > 25)), "a popped terminal fills the window");
        press(&mut shell.view(), &mut cx, key, Target::Act(Act::Back));
        shell.view().band_action(&mut cx, BandAction::Height { key, delta: 1000.0 });
        assert_eq!(pty_band::height(shell.view().scrollback().get(key).unwrap().view.pty_height), pty_band::MAX_HEIGHT);

        guest.pty_exit(0);
        until(&mut cx, &mut shell, "the exit", |v| pty_of(v).is_some_and(|p| p.2 == Status::Done(0)));
        let (_, pty, _) = pty_of(&shell.view()).unwrap();
        let PtyState::Exited(0, text) = &pty.state else { panic!("frozen") };
        assert_eq!((text.line(0).as_str(), text.line(1).as_str()), ("red hello ✓", "bar"));
        {
            let view = shell.view();
            let entry = view.scrollback().get(key).unwrap();
            assert_eq!(entry.band(1), Some(Band::PtyHead));
            assert!(matches!(entry.band(2), Some(Band::Text { first: 0, count: 2 })));
        }
        shell.draw(&mut cx);

        shell.view().submit(&mut cx, "vm run --pty --cwd /workspace -- vim".into());
        until(&mut cx, &mut shell, "the second terminal", |v| pty_of(v).is_some_and(|p| p.1.title == "vim"));
        guest.disconnect();
        until(&mut cx, &mut shell, "the drop", |v| pty_of(v).is_some_and(|p| p.2 == Status::Done(STATUS_UNKNOWN)));
        assert!(matches!(pty_of(&shell.view()).unwrap().1.state, PtyState::Disconnected(_)));
        assert_eq!(shell.view().vm_state(), VmState::Disconnected);
        shell.draw(&mut cx);
        assert!(cx.with_vm(|vm| vm.take_errors()).is_empty(), "{sheet}");
        shell.view().shutdown(&mut cx);
    }
}

#[cfg(unix)]
#[test]
fn the_real_host_session_runs_pipes_through_the_provider() {
    use makepad_agent_vm::{
        exec_client::ExecRequest,
        init::{run_guest, GuestConfig, GuestTransport},
        proxy::{EgressProxy, ProxyPolicy},
        supervisor::{HostSession, HostTransport},
    };
    use makepad_app_msh::providers::guest::{HostSessionTransport, PipeEvent};
    use std::net::{TcpListener, TcpStream};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let guest = std::thread::spawn(move || run_guest(GuestTransport::connect_tcp(addr)?, GuestConfig::local()));
    let (stream, _): (TcpStream, _) = listener.accept().unwrap();

    let mut cx = Cx::new(Box::new(|_, _| {}));
    let (vm, _updates) = GuestVmProvider::spawn(&mut cx).unwrap();
    let proxy = Arc::new(EgressProxy::new(ProxyPolicy::deny_all()));
    let session = HostSession::start(HostTransport::from_tcp(stream).unwrap(), proxy, vm.waker()).unwrap();
    vm.attach(Box::new(HostSessionTransport { session, host_workspace: None, review: None, aios: false }));
    assert!(vm.info().state == VmState::Running);

    let (events, incoming) = std::sync::mpsc::channel();
    let (reply, answer) = std::sync::mpsc::sync_channel(1);
    let request = ExecRequest {
        argv: ["/bin/sh", "-c", "printf '$HOME *'; echo oops >&2; exit 7"].map(String::from).to_vec(),
        cwd: std::env::temp_dir().to_string_lossy().into_owned(),
        stdout_credit: 1024,
        stderr_credit: 1024,
        ..ExecRequest::default()
    };
    vm.send(VmMsg::Exec { ticket: 1, request, cancel: CancelToken::new(), events, reply });
    answer.recv().unwrap().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    loop {
        match incoming.recv_timeout(Duration::from_secs(5)).expect("an exec event") {
            PipeEvent::Out(data) => out.extend(data),
            PipeEvent::Err(data) => err.extend(data),
            PipeEvent::Exit { code, signal } => {
                assert_eq!((code, signal), (7, 0));
                break;
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((out, err), (b"$HOME *".to_vec(), b"oops\n".to_vec()));
    vm.send(VmMsg::Detach);
    assert!(vm.info().state == VmState::Stopped);
    guest.join().unwrap().unwrap();
}
