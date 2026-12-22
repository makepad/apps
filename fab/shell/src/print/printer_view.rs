//! What the Printers editor's confirm and Status sections show, as Splash reads it
//! (`mod.fab_print`), and the commands their controls send back.
//!
//! The app publishes both projections after each event ([`publish`]); a section's `bind` closures
//! run again only for what changed. Splash names an intent; [`PrinterCmd::action`] turns it into a
//! [`PrintAction`] with the owners and tickets Rust kept from the last draw.

use super::panel::{confirm_question, confirm_report, printer_note, printer_rows};
use super::*;
use crate::api::AppState;

/// The Status table's rows; what a longer list has over goes in the last.
const STATUS_ROWS: usize = 10;

/// The print's question, from the top bar's Print until Start print or Cancel. A line or control
/// that is `None` does not show.
#[derive(ScriptState, Default)]
pub struct ConfirmView {
    pub open: bool,
    /// Which print the card asks about ([`shown`]); 0 for none.
    pub shown: u64,
    pub question: Arc<str>,
    /// The USB stick it is saved to, when there are more to pick from.
    pub stick: Option<Arc<str>>,
    pub progress: Option<f32>,
    pub check: Option<Arc<str>>,
    pub blocker: Option<Arc<str>>,
    /// Where the next printability error is.
    pub issue: Option<Arc<str>>,
    /// "Print anyway", offered when printability errors alone stop the print.
    pub accept: Option<Arc<str>>,
    pub accepted: bool,
    pub flow_calibration: Option<bool>,
    pub timelapse: Option<bool>,
    pub plate_clear: Option<bool>,
    pub start: Option<&'static str>,
}

#[derive(ScriptState, Clone, Debug, PartialEq)]
pub struct StatusRow {
    pub name: Arc<str>,
    pub value: Arc<str>,
    pub last: bool,
}

/// The shown printer's Status section.
#[derive(ScriptState, Default)]
pub struct CardView {
    pub open: bool,
    /// The camera shows in the section, or floats over the window; a resin printer has neither.
    pub camera: bool,
    pub floating: bool,
    pub rows: Vec<StatusRow>,
    pub note: Arc<str>,
    pub controls: bool,
    pub clear: bool,
}

/// What a press in the two sections asks for.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum PrinterCmd {
    #[pick]
    Cancel,
    // Start the print the card showed: its `ConfirmView::shown`.
    #[live(0)]
    Start(u64),
    #[live]
    ShowIssue,
    #[live(false)]
    AcceptErrors(bool),
    #[live(false)]
    FlowCalibration(bool),
    #[live(false)]
    Timelapse(bool),
    #[live(false)]
    PlateClear(bool),
    #[live]
    ClearError,
    #[live]
    CheckStorage,
    #[live(false)]
    FloatCamera(bool),
}

pub fn script_mod(vm: &mut ScriptVm) {
    vm.declare_state::<ConfirmView>(ids!(fab_print.confirm));
    vm.declare_state::<CardView>(ids!(fab_print.card));
    vm.set_command_sink::<PrinterCmd>(ids!(fab_print.send));
}

/// Publishes what the visible sections read.
pub fn publish(cx: &mut Cx, state: &AppState) {
    if cx.state_wanted::<ConfirmView>() {
        cx.publish_state(ConfirmView::of(state));
    }
    if cx.state_wanted::<CardView>() {
        cx.publish_state(CardView::of(state));
    }
}

/// What Start print sends for the open question.
pub fn start_press(p: &PrintState) -> Option<PrintAction> {
    match (p.confirm_print.as_ref()?, &p.resin) {
        (PrintConfirm::Filament(ticket), None) => Some(PrintAction::SendToPrinter { ticket: ticket.clone(), preview: p.preview.as_ref()?.id }),
        (PrintConfirm::Resin, Some(r)) => Some(PrintAction::SendResin { stack: r.stack }),
        _ => None,
    }
}

/// A number that stands for `press` in a script: 53 bits, which a script number holds exactly.
fn shown(press: &PrintAction) -> u64 {
    LiveId::from_str(&format!("{press:?}")).0 >> 11
}

fn line(text: String) -> Option<Arc<str>> {
    (!text.is_empty()).then(|| text.into())
}

/// The printability error "Show layer" goes to: the one after the issue picked last.
fn next_error(p: &PrintState, errors: &[usize]) -> Option<usize> {
    let picked = p.picked_issue.and_then(|picked| errors.iter().position(|e| *e == picked));
    (!errors.is_empty()).then(|| picked.map_or(0, |at| (at + 1) % errors.len()))
}

impl ConfirmView {
    pub fn of(state: &AppState) -> Self {
        let p = &state.print;
        let empty = state.plate.parts.is_empty();
        let mut view = match &p.resin {
            Some(r) if p.confirm_print == Some(PrintConfirm::Resin) => Self::resin(p, r, empty),
            None => match confirm_report(p).filter(|_| fab_printer_link::printing_supported()) {
                Some(printer) => Self::filament(p, printer, empty),
                None => return Self::default(),
            },
            _ => return Self::default(),
        };
        view.open = true;
        view.shown = start_press(p).as_ref().map_or(0, shown);
        view
    }

    fn filament(p: &PrintState, printer: &fab_printer_link::Snapshot, empty: bool) -> Self {
        let (question, progress) = confirm_question(p, printer, empty);
        let check = match &p.print_check {
            Some(Ok(what)) if p.can_send() && printer.virtual_printer => format!("Safety check {what}."),
            Some(Ok(what)) if p.can_send() => format!("Safety check {what}. The printer homes and levels the bed itself first."),
            _ => String::new(),
        };
        let blocker = p.send_blocked.as_deref();
        let accepted = p.errors_accepted();
        let ready = start_press(p).is_some() && p.can_send() && blocker.is_none();
        let printed = matches!(printer.state.gcode_state.as_deref(), Some("FINISH" | "FAILED"));
        Self {
            question: question.into(),
            progress,
            check: line(check),
            start: ready.then_some(if p.printer_busy() { "Queue print" } else { "Start print" }),
            flow_calibration: Some(p.print_options.flow_calibration),
            timelapse: Some(p.print_options.timelapse),
            plate_clear: printed.then_some(p.print_options.plate_clear),
            ..Self::default()
        }
        .with_errors(p, accepted && p.calibration_wait().is_none() && p.calibration_error.is_none(), blocker, p.can_send() && p.firm_blocker().is_none(), accepted)
    }

    fn resin(p: &PrintState, r: &resin::ResinShow, empty: bool) -> Self {
        let stick = r.route == resin::Route::Stick;
        let pick = matches!(&r.sticks, resin::Sticks::Found(found) if stick && found.len() > 1);
        let accepted = resin::errors_accepted(r);
        Self {
            question: resin::question(r, empty).into(),
            stick: r.picked_stick().filter(|_| pick).map(|s| s.name.as_str().into()),
            start: resin::can_print(p, r, empty).then_some(if stick { "Save to the stick" } else { "Start print" }),
            ..Self::default()
        }
        .with_errors(p, accepted, resin::blocker(p, r).as_deref(), r.ready && resin::firm_blocker(p, r).is_none(), accepted)
    }

    /// The printability errors: named above whatever else stops the print once accepted, where
    /// the next one is, and "Print anyway" where they alone stop it.
    fn with_errors(mut self, p: &PrintState, named: bool, blocker: Option<&str>, overridable: bool, accepted: bool) -> Self {
        let said: Vec<String> = named.then(|| p.errors_text()).flatten().into_iter().chain(blocker.map(str::to_owned)).collect();
        self.blocker = line(said.join("\n"));
        if p.calibration_error.is_some() || p.calibration_wait().is_some() {
            return self;
        }
        let errors = p.print_errors();
        let Some(next) = next_error(p, &errors) else { return self };
        let of = if errors.len() > 1 { format!(" ({} of {})", next + 1, errors.len()) } else { String::new() };
        self.issue = line(match p.report().issues[errors[next]].layer {
            Some(layer) => format!("Show layer {}{of}", layer + 1),
            None => format!("Show it{of}"),
        });
        if overridable {
            self.accept = line(if errors.len() == 1 { "Print anyway, with this problem".into() } else { format!("Print anyway, with these {} problems", errors.len()) });
            self.accepted = accepted;
        }
        self
    }
}

impl CardView {
    pub fn of(state: &AppState) -> Self {
        let p = &state.print;
        if let Some(r) = &p.resin {
            let stick = r.route == resin::Route::Stick;
            let kind = if stick { "Prints from a USB stick" } else { "Resin printer on Fab's link" };
            let open = stick || matches!(r.linked, resin::Linked::Found(_));
            return Self { open, rows: status_rows(vec![("Kind".into(), kind.into())]), ..Self::default() };
        }
        let Some(printer) = p.shown_printer() else { return Self::default() };
        let supported = fab_printer_link::printing_supported();
        let job_shown = job_card::job_view(p, Cx::time_now()).is_some();
        Self {
            open: true,
            camera: !state.ui.camera_pip,
            floating: state.ui.camera_pip,
            rows: status_rows(printer_rows(printer)),
            note: printer_note(printer, supported, job_shown).into(),
            controls: supported,
            clear: printer.state.print_error.is_some_and(|e| e != 0),
        }
    }
}

fn status_rows(mut rows: Vec<(String, String)>) -> Vec<StatusRow> {
    if rows.len() > STATUS_ROWS {
        let rest = rows.split_off(STATUS_ROWS - 1);
        rows.push(("More".into(), rest.iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>().join(" · ")));
    }
    let count = rows.len();
    rows.into_iter().enumerate().map(|(i, (name, value))| StatusRow { name: name.into(), value: value.into(), last: i + 1 == count }).collect()
}

impl PrinterCmd {
    /// The action this press sends. `start` and `control` are what the panel drew last: Start goes
    /// only while the print the card showed (`shown`) is still that one.
    pub fn action(&self, p: &PrintState, start: Option<&PrintAction>, control: Option<&ControlDestination>) -> Option<PrintAction> {
        Some(match self {
            Self::Cancel => PrintAction::AskPrint(false),
            Self::Start(asked) => {
                let press = start.filter(|press| shown(press) == *asked);
                if press.is_none() {
                    log!("fab: the print changed since the card showed it; nothing was sent");
                }
                press?.clone()
            }
            Self::ShowIssue => {
                let errors = p.print_errors();
                PrintAction::SelectIssue(errors[next_error(p, &errors)?])
            }
            Self::AcceptErrors(on) => PrintAction::AcceptErrors(*on),
            Self::FlowCalibration(on) => PrintAction::SetPrintOption(PrintOption::FlowCalibration, *on),
            Self::Timelapse(on) => PrintAction::SetPrintOption(PrintOption::Timelapse, *on),
            Self::PlateClear(on) => PrintAction::SetPrintOption(PrintOption::PlateClear, *on),
            Self::ClearError => PrintAction::PrinterControl(control?.clone(), PrinterControl::ClearError),
            Self::CheckStorage => PrintAction::PrinterControl(control?.clone(), PrinterControl::CheckStorage),
            Self::FloatCamera(_) => return None,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ui::shell::tests::PartTest;
    use a11y_tree::{ActionResult, Actions as A};
    use fab_printability::{Footprint, Issue, Report, Severity};
    use fab_printer_link::Snapshot;
    use makepad_widgets_core::makepad_script::state::ScriptState as _;

    const SIZE: DVec2 = DVec2 { x: 480.0, y: 1400.0 };

    /// The Printers editor alone, as the app registers it.
    pub(crate) fn panel() -> PartTest {
        PartTest::new(|vm| {
            makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[
                makepad_widgets_fab::fab_mod,
                makepad_widgets_pickers::pickers_mod,
                makepad_widgets_data::dock_mod,
                makepad_widgets_data::data_mod,
                makepad_widgets_extras::glass_mod,
                makepad_widgets_extras::color_mod,
                makepad_widgets_extras::charts_mod,
                makepad_widgets_rich_text::rich_text_mod,
            ]);
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabPrinterPanel{} });
            WidgetRef::script_from_value(vm, value)
        })
    }

    /// One event turn that publishes the state, as the app's do.
    pub(crate) fn publish_turn(test: &mut PartTest) {
        publish(&mut test.cx, &test.state.borrow());
        test.cx.new_next_frame();
        test.cx.call_next_frame_event(0.0);
    }

    /// Draws the panel once its sections show the state.
    pub(crate) fn draw_published(test: &mut PartTest, size: DVec2) {
        test.draw_sized(size);
        publish_turn(test);
        test.draw_sized(size);
        test.draw_incremental(size);
    }

    fn error(layer: u32) -> Issue {
        let at = [10.0, 20.0, 0.2 * (layer + 1) as f64];
        Issue {
            kind: "mid_air", severity: Severity::Error, object: None, at_mm: at, footprint: Footprint::square(at, 2.0), layer: Some(layer), layer_to: None,
            measure: 0.0, message: format!("problem {layer}"), hint: "Turn it.".into(), fix: None, area_mm2: 1.0, lowest_z: at[2], highest_z: at[2], flags: 0,
        }
    }

    /// A linked printer whose question is open over a settled slice with `errors`.
    fn asked(errors: Vec<Issue>) -> AppState {
        let mut state = AppState::default();
        state.plate.parts.push(Default::default());
        let p = &mut state.print;
        let a = PrinterChoice::Real("A".into());
        p.links.picked = a.clone();
        p.links.choices.push((a.clone(), "Printer A".into()));
        p.printers.set(&a, 1, Arc::new(Snapshot { name: "Printer A".into(), ..Default::default() }));
        apply(p, &PrintAction::AskPrint(true));
        let mut preview = follow::tests::preview_of(4);
        Arc::get_mut(&mut preview).unwrap().printability = Arc::new(Report { issues: errors, ..Default::default() });
        p.printability = preview.printability.clone();
        p.preview = Some(preview);
        p.settled = true;
        state
    }

    /// Another slice of the same plate.
    fn reslice(p: &mut PrintState) {
        let mut next = follow::tests::preview_of(4);
        Arc::get_mut(&mut next).unwrap().id = p.preview.as_ref().unwrap().id + 1;
        p.preview = Some(next);
    }

    fn sent(emitted: &ActionsBuf) -> Vec<&PrintAction> {
        emitted.iter().filter_map(|a| a.downcast_ref()).collect()
    }

    #[test]
    fn a_stale_shown_sends_nothing() {
        let mut state = asked(Vec::new());
        let drawn = start_press(&state.print).expect("the open question has a print");
        let seen = ConfirmView::of(&state).shown;
        let start = |state: &AppState, drawn: &PrintAction, shown| PrinterCmd::Start(shown).action(&state.print, Some(drawn), None);
        assert!(matches!(start(&state, &drawn, seen), Some(PrintAction::SendToPrinter { preview, .. }) if preview == state.print.preview.as_ref().unwrap().id));

        // A new slice, then the printer linked anew: each is another print than the one drawn.
        for change in [reslice, |p: &mut PrintState| {
            let report = p.target_printer().unwrap().clone();
            let a = p.links.picked.clone();
            p.printers.set(&a, 2, report);
            p.confirm_print = p.ticket_for(&a).map(PrintConfirm::Filament);
        }] {
            let (drawn, seen) = (start_press(&state.print).unwrap(), ConfirmView::of(&state).shown);
            change(&mut state.print);
            let (fresh, now) = (start_press(&state.print).unwrap(), ConfirmView::of(&state).shown);
            assert_ne!(now, seen);
            assert!(start(&state, &drawn, now).is_none(), "the card on screen still showed the print before");
            assert!(start(&state, &fresh, seen).is_none(), "the number the press carries is of the print before");
            assert!(start(&state, &fresh, now).is_some(), "drawn again, it goes");
        }
        assert!(start(&state, &drawn, 0).is_none());
        assert!(PrinterCmd::Start(0).action(&state.print, None, None).is_none(), "nothing asked, nothing sent");
    }

    /// The whole way of a press: the widget, its script, the command and the panel's latch.
    #[test]
    fn start_goes_only_with_the_print_on_screen() {
        let mut test = panel();
        *test.state.borrow_mut() = asked(Vec::new());
        draw_published(&mut test, SIZE);
        let id = test.state.borrow().print.preview.as_ref().unwrap().id;
        let go = test.named("Start print").id;

        reslice(&mut test.state.borrow_mut().print);
        publish_turn(&mut test);
        let (result, emitted) = test.act(go, A::PRESS);
        assert_eq!(result, ActionResult::Handled);
        assert!(sent(&emitted).is_empty(), "the new slice was never on screen: {:?}", sent(&emitted));

        test.draw_sized(SIZE);
        let (_, emitted) = test.act(test.named("Start print").id, A::PRESS);
        assert!(matches!(sent(&emitted)[..], [PrintAction::SendToPrinter { preview, .. }] if *preview == id + 1), "{:?}", sent(&emitted));
    }

    #[test]
    fn the_confirm_section_follows_the_state_and_sends_its_presses() {
        let mut test = panel();
        *test.state.borrow_mut() = asked(vec![error(0), error(2)]);
        test.state.borrow_mut().print.send_blocked = Some("Not printable: problem 0".into());
        draw_published(&mut test, SIZE);
        let widget = |test: &PartTest, path: &[LiveId]| test.root.widget(&test.cx, ids!(body.confirm)).widget(&test.cx, path);
        assert!(widget(&test, ids!(question)).text().starts_with("Print the sliced plate on Printer A?"));
        assert_eq!(widget(&test, ids!(blocker)).text(), "Not printable: problem 0");
        assert!(!widget(&test, ids!(buttons.go)).visible(), "an error in the way hides Start print");
        assert!([ids!(stick_row), ids!(progress), ids!(check), ids!(plate_clear)].iter().all(|path| !widget(&test, *path).visible()));

        let press = |test: &mut PartTest, name: &str| {
            let node = test.named(name);
            let action = if node.role == a11y_tree::Role::CheckBox { A::TOGGLE } else { A::PRESS };
            let (result, emitted) = test.act(node.id, action);
            assert_eq!(result, ActionResult::Handled, "{name}");
            let actions: Vec<PrintAction> = sent(&emitted).into_iter().cloned().collect();
            assert_eq!(actions.len(), 1, "{name}: {actions:?}");
            apply(&mut test.state.borrow_mut().print, &actions[0]);
            publish_turn(test);
            test.draw_sized(SIZE);
            actions.into_iter().next().unwrap()
        };
        assert!(matches!(press(&mut test, "Show layer 1 (1 of 2)"), PrintAction::SelectIssue(0)));
        assert!(matches!(press(&mut test, "Show layer 3 (2 of 2)"), PrintAction::SelectIssue(1)));
        assert_eq!(widget(&test, ids!(show_issue)).text(), "Show layer 1 (1 of 2)", "round again");
        assert!(matches!(press(&mut test, "Timelapse"), PrintAction::SetPrintOption(PrintOption::Timelapse, true)));
        test.state.borrow_mut().print.send_blocked = None;
        assert!(matches!(press(&mut test, "Print anyway, with these 2 problems"), PrintAction::AcceptErrors(true)));
        assert!(widget(&test, ids!(blocker)).text().starts_with("Not printable: problem 0 on layer 1 (and 1 more)"), "accepted errors stay named");
        assert!(widget(&test, ids!(buttons.go)).visible());
        assert!(matches!(press(&mut test, "Cancel"), PrintAction::AskPrint(false)));
        assert!(!test.root.widget(&test.cx, ids!(body.confirm)).visible());
    }

    #[test]
    fn a_long_status_table_puts_the_rest_in_its_last_row() {
        let rows = |n: usize| status_rows((0..n).map(|i| (format!("n{i}"), format!("v{i}"))).collect());
        assert_eq!(rows(3).iter().map(|r| r.last).collect::<Vec<_>>(), [false, false, true]);
        let long = rows(12);
        assert_eq!(long.len(), STATUS_ROWS);
        assert_eq!((&*long[9].name, &*long[9].value, long[9].last), ("More", "n9: v9 · n10: v10 · n11: v11", true));
        assert_eq!(&*rows(10)[9].name, "n9");
    }

    /// An event that leaves the state alone publishes an equal projection, which runs no closure.
    #[test]
    fn an_idle_editor_evaluates_no_binding() {
        #[derive(Default)]
        struct Runs(usize);
        let mut test = panel();
        *test.state.borrow_mut() = asked(vec![error(0)]);
        draw_published(&mut test, SIZE);
        let changes = |state: &AppState| (ConfirmView::of(state).changed(&ConfirmView::of(state)), CardView::of(state).changed(&CardView::of(state)));
        assert_eq!(changes(&test.state.borrow()), (0, 0), "every field compares equal to itself made again");

        // Closures that read both projections and count, beside the panel's own.
        let spy = test.cx.with_vm(|vm| {
            let module = vm.value(vm.modules(), id!(fab_print)).as_object().unwrap();
            vm.add_method(module, id_lut!(counted), &[(id_lut!(value), NIL)], |vm, args| {
                vm.cx_mut().global::<Runs>().0 += 1;
                vm.value(args, live_id!(value))
            });
            let value = vm.eval(script! {
                use mod.prelude.widgets_internal.*
                use mod.widgets.*
                let shown = mod.fab_print
                Label{bind +: {text: || shown.counted(shown.confirm.question) visible: || shown.counted(shown.card.open)}}
            });
            WidgetRef::script_from_value(vm, value)
        });
        publish_turn(&mut test);
        assert_eq!(std::mem::take(&mut test.cx.global::<Runs>().0), 2, "both ran once: {}", spy.text());
        for _ in 0..3 {
            publish_turn(&mut test);
            test.draw_incremental(SIZE);
        }
        assert_eq!(test.cx.global::<Runs>().0, 0, "idle turns and frames run none");
        test.state.borrow_mut().print.status = SliceStatus::Running { progress: 0.5, stage: "Walls".into() };
        publish_turn(&mut test);
        assert_eq!((test.cx.global::<Runs>().0, spy.text()), (1, "Preparing the print for Printer A: Walls…".into()), "only the closure that reads the question");
    }
}
