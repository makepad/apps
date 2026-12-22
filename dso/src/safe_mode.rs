//! The Safe Mode popup. MakepadOS starts the scope in safe mode after two failed starts; the
//! popup covers the scope, says so in plain words and offers one-tap repairs, each ending in a
//! restart. On a normal boot it is hidden and never drawn.
//!
//! The repairs run on a pool worker: the kernel finishes its writes (a cache wipe, a kernel
//! image check) before it restarts, and the UI thread never waits for that.
use crate::host::Instant;
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle};
use makepad_widgets::{event::TouchState, makepad_script::*, *};
use std::time::Duration;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.dso.send.*

    let now = mod.dso.state.safe_mode

    let RepairKey = ButtonFlat{
        width: Fit height: 44 margin: 0 padding: Inset{left: 18 right: 18}
        align: Align{x: 0.5 y: 0.5}
        draw_text +: {
            color: #xf7ecd6 color_hover: #xffffff color_down: #xffffff color_disabled: #x9c917d
            text_style: theme.font_bold{font_size: 13}
        }
        draw_bg +: {
            fill: instance(#x2b2214)
            edge: instance(#xffbf40)
            pixel: fn(){
                let size = self.rect_size
                let sdf = Sdf2d.viewport(self.pos * size)
                sdf.box(1.0, 1.0, size.x - 2.0, size.y - 2.0, 12.0)
                let face = mix(self.fill.rgb, vec3(1.0), self.hover * 0.10) * (1.0 - self.down * 0.12)
                sdf.fill_keep(vec4(face * (1.0 - self.disabled * 0.35), 1.0))
                sdf.stroke(vec4(self.edge.rgb, mix(0.55, 0.95, self.hover) * (1.0 - self.disabled * 0.6)), 1.5)
                return sdf.result
            }
        }
    }

    // A repair tile: its button fills it, and the line under the title says what it does.
    let RepairTile = View{width: Fill height: Fill flow: Overlay align: Align{y: 0.5}}
    let RepairTitle = RepairKey{
        width: Fill height: Fill
        align: Align{x: 0.0 y: 0.5}
        padding: Inset{left: 24 right: 24 bottom: 26}
        draw_text +: {text_style: theme.font_bold{font_size: 16}}
    }
    let RepairHint = View{
        width: Fill height: Fill
        align: Align{y: 0.5}
        padding: Inset{left: 24 right: 24 top: 30}
        hint := Label{
            padding: 0
            draw_text +: {color: #xbfae8c text_style: theme.font_regular{font_size: 12}}
        }
    }

    mod.widgets.DsoSafeModeBanner = SolidView{
        visible: false
        bind +: {visible: || now.shown}
        width: Fill height: Fill
        new_batch: true
        cursor: MouseCursor.Default grab_key_focus: false
        align: Align{x: 0.5 y: 0.5}
        padding: Inset{left: 40 right: 40 top: 32 bottom: 32}
        draw_bg +: {color: #x0a0d0fe0}
        RoundedView{
            width: Fill height: Fit
            flow: Down
            padding: Inset{left: 24 right: 24 top: 20 bottom: 14}
            draw_bg +: {color: #x1d170e border_size: 1.5 border_color: #x6b5426 border_radius: 18.0}
            View{
                width: Fill height: 48
                flow: Right spacing: 14
                align: Align{y: 0.5}
                RoundedView{
                    width: Fit height: 30
                    padding: Inset{left: 14 right: 14}
                    align: Align{x: 0.5 y: 0.5}
                    draw_bg +: {color: #xffbf40 border_radius: 15.0}
                    Label{
                        text: "Safe Mode"
                        draw_text +: {color: #x1d1404 text_style: theme.font_bold{font_size: 13}}
                    }
                }
                Label{
                    text: "Normal startup failed twice"
                    draw_text +: {color: #xfff3dc text_style: theme.font_bold{font_size: 20}}
                }
                Filler{}
                safe_mode_hide := RepairKey{
                    text: "Continue to Scope"
                    on_click: || safe_mode(SafeModeCmd.Hide)
                    bind +: {disabled: || now.busy}
                    draw_text +: {color: #xd9c9a6 text_style: theme.font_regular{font_size: 13}}
                    draw_bg +: {fill: #x1d170e edge: #x8a7650}
                }
            }
            Label{
                width: Fill margin: Inset{top: 8 bottom: 16}
                text: "The scope did not start normally, so it started in Safe Mode. Each repair below ends in a restart."
                draw_text +: {color: #xcbbd9f text_style: theme.font_regular{font_size: 14}}
            }
            View{
                width: Fill height: Fit
                flow: Down spacing: 14
                View{
                    width: Fill height: 92
                    flow: Right spacing: 14
                    safe_mode_retry_tile := RepairTile{
                        safe_mode_retry := RepairTitle{
                            text: "Retry Normal Boot"
                            on_click: || safe_mode(SafeModeCmd.RetryNormal) bind +: {disabled: || now.busy}
                            draw_text +: {color: #x1d1404 color_hover: #x000000 color_down: #x000000}
                            draw_bg +: {fill: #xffbf40 edge: #xffd98a}
                        }
                        RepairHint{hint +: {
                            text: "Clear the failed-start count and boot normally"
                            draw_text +: {color: #x4d3610}
                        }}
                    }
                    safe_mode_rollback_tile := RepairTile{
                        bind +: {visible: || now.rollback}
                        safe_mode_rollback := RepairTitle{text: "Roll Back Update" on_click: || safe_mode(SafeModeCmd.RollBack) bind +: {disabled: || now.busy}}
                        RepairHint{hint +: {text: "Switch back to the previous working system image"}}
                    }
                }
                View{
                    width: Fill height: 92
                    flow: Right spacing: 14
                    safe_mode_reset_tile := RepairTile{
                        safe_mode_reset := RepairTitle{text: "Reset Cache & Edits" on_click: || safe_mode(SafeModeCmd.ResetLocal) bind +: {disabled: || now.busy}}
                        RepairHint{hint +: {text: "Clear cached JIT code and local source changes"}}
                    }
                    safe_mode_stock_tile := RepairTile{
                        safe_mode_stock := RepairTitle{text: "Stock Rigol OS" on_click: || safe_mode(SafeModeCmd.StockOs) bind +: {disabled: || now.busy}}
                        RepairHint{hint +: {text: "Restore the original Rigol oscilloscope firmware"}}
                    }
                }
            }
            View{
                width: Fill height: 28 margin: Inset{top: 10}
                align: Align{y: 0.5}
                safe_mode_status := Label{
                    bind +: {text: || now.status}
                    draw_text +: {color: #xffd98a text_style: theme.font_regular{font_size: 14}}
                }
            }
        }
    }
}

/// `BOOT_FLAG_SAFE_MODE` of MakepadOS's boot ABI.
pub const BOOT_FLAG_SAFE_MODE: u32 = 1 << 7;
/// `BOOT_FLAG_ROLLBACK_READY`: the kernel the last update replaced can be made active again.
pub const BOOT_FLAG_ROLLBACK_READY: u32 = 1 << 8;
/// The kernel answers for a repair it did not do (negative errnos).
const EPERM: i32 = -1;
const ENOENT: i32 = -2;
const ENODEV: i32 = -19;
const EBUSY: i32 = -16;
const ENOSYS: i32 = -38;
const EBADMSG: i32 = -74;
const ENOTSUP: i32 = -95;
const ETIMEDOUT: i32 = -110;

/// `mod.dso.state.safe_mode`.
#[derive(ScriptState)]
pub struct SafeState {
    shown: bool,
    busy: bool,
    rollback: bool,
    status: std::sync::Arc<str>,
}

/// `mod.dso.send.safe_mode`. Any script can send one, so it counts only with the tap on its key.
#[derive(Script, ScriptHook, Clone, Copy, Debug, PartialEq)]
pub enum SafeModeCmd {
    #[pick] Hide,
    RollBack,
    ResetLocal,
    RetryNormal,
    StockOs,
}

impl SafeModeCmd {
    fn key(self) -> &'static [LiveId] {
        match self {
            Self::Hide => ids!(safe_mode_hide),
            Self::RollBack => ids!(safe_mode_rollback),
            Self::ResetLocal => ids!(safe_mode_reset),
            Self::RetryNormal => ids!(safe_mode_retry),
            Self::StockOs => ids!(safe_mode_stock),
        }
    }

    fn repair(self) -> Option<Repair> {
        Some(match self {
            Self::Hide => return None,
            Self::RollBack => Repair::RollBack,
            Self::ResetLocal => Repair::ResetLocal,
            Self::RetryNormal => Repair::RetryNormal,
            Self::StockOs => Repair::StockOs,
        })
    }
}

/// One tap on the popup: each ends in a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repair {
    /// Make the kernel the last update replaced active again.
    RollBack,
    /// Delete the cached code and the local source edits.
    ResetLocal,
    /// Clear the failed starts and start normally.
    RetryNormal,
    /// Switch to the Rigol firmware.
    StockOs,
}

impl Repair {
    #[cfg(test)]
    const ALL: [Self; 4] = [Self::RollBack, Self::ResetLocal, Self::RetryNormal, Self::StockOs];

    /// The `reboot_mode` it asks for: `REBOOT_ROLLBACK_KERNEL`, `REBOOT_RESET_LOCAL`,
    /// `REBOOT_RETRY_NORMAL`; the stock switch has a call of its own.
    fn reboot_mode(self) -> Option<u32> {
        match self {
            Self::RollBack => Some(5),
            Self::ResetLocal => Some(4),
            Self::RetryNormal => Some(3),
            Self::StockOs => None,
        }
    }

    fn working(self) -> &'static str {
        match self {
            Self::RollBack => "Checking the update, restarting...",
            Self::ResetLocal => "Clearing cache, restarting...",
            Self::RetryNormal => "Restarting...",
            Self::StockOs => "Switching to Stock Rigol OS...",
        }
    }
}

/// The plain-words line for a repair the system refused (`rc` a negative errno). Status lines
/// stay within 40 characters: one short line under the repairs.
fn refusal(rc: i32) -> String {
    match rc {
        ENOENT => "No earlier update to roll back to.".into(),
        EBADMSG => "The earlier update failed its check.".into(),
        EPERM => "Only possible in Safe Mode.".into(),
        ENODEV => "No boot controls on this card.".into(),
        EBUSY => "Busy updating. Try again soon.".into(),
        ETIMEDOUT => "No answer. Please try again.".into(),
        ENOSYS => "Needs a newer MakepadOS.".into(),
        ENOTSUP => "Repairs run on the scope itself.".into(),
        rc => format!("Could not restart (error {}).", -rc),
    }
}

/// Where the popup stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Choosing,
    Working(Repair),
    Refused(String),
    Hidden,
}

/// What the popup shows, from the boot flags and the taps. No widgets, no system calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SafeModeState {
    boot_flags: u32,
    phase: Phase,
}

impl SafeModeState {
    pub fn new(boot_flags: u32) -> Self {
        Self { boot_flags, phase: Phase::Choosing }
    }

    pub fn safe_mode(&self) -> bool {
        self.boot_flags & BOOT_FLAG_SAFE_MODE != 0
    }

    pub fn visible(&self) -> bool {
        self.safe_mode() && self.phase != Phase::Hidden
    }

    /// Whether `repair` has a button: the rollback only when the boot found an update to undo.
    pub fn offers(&self, repair: Repair) -> bool {
        self.safe_mode() && (repair != Repair::RollBack || self.boot_flags & BOOT_FLAG_ROLLBACK_READY != 0)
    }

    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Working(_))
    }

    /// A tap on `repair`: the repair to run, unless one runs already or it is not offered.
    pub fn tap(&mut self, repair: Repair) -> Option<Repair> {
        if self.busy() || !self.visible() || !self.offers(repair) {
            return None;
        }
        self.phase = Phase::Working(repair);
        Some(repair)
    }

    /// The system's answer. A repair that worked restarts the scope and never answers.
    pub fn answered(&mut self, rc: i32) {
        if self.busy() {
            self.phase = if rc < 0 { Phase::Refused(refusal(rc)) } else { Phase::Choosing };
        }
    }

    pub fn hide(&mut self) {
        if !self.busy() {
            self.phase = Phase::Hidden;
        }
    }

    pub fn status(&self) -> &str {
        match &self.phase {
            Phase::Working(repair) => repair.working(),
            Phase::Refused(why) => why,
            Phase::Choosing | Phase::Hidden => "",
        }
    }
}

#[cfg(makepad_os)]
mod system {
    /// Confirmation words of the bridge's boot controls.
    const RECOVER_MAGIC: u64 = 0x5341_4645_5F52_4356;
    const REBOOT_STOCK_MAGIC: u64 = 0x5249_474F_4C5F_5354;

    extern "C" {
        fn __mkp_dho900_boot_flags() -> u32;
        fn __mkp_dho900_recover(mode: u32, confirm_magic: u64) -> i32;
        fn __mkp_dho900_reboot_to_stock(confirm_magic: u64) -> i32;
    }

    pub fn boot_flags() -> u32 {
        // SAFETY: a registered host function without arguments.
        unsafe { __mkp_dho900_boot_flags() }
    }

    pub fn request(reboot_mode: Option<u32>) -> i32 {
        // SAFETY: registered host functions taking plain integers; on success they restart.
        unsafe {
            match reboot_mode {
                Some(mode) => __mkp_dho900_recover(mode, RECOVER_MAGIC),
                None => __mkp_dho900_reboot_to_stock(REBOOT_STOCK_MAGIC),
            }
        }
    }
}

/// A desktop preview of the popup: `MAKEPAD_DSO_TEST_SAFE_MODE=1` (safe mode) or `=rollback`
/// (safe mode with an update to roll back). Its repairs answer `-ENOTSUP`.
#[cfg(not(makepad_os))]
mod system {
    use super::{BOOT_FLAG_ROLLBACK_READY, BOOT_FLAG_SAFE_MODE};

    pub fn boot_flags() -> u32 {
        preview_boot_flags(std::env::var("MAKEPAD_DSO_TEST_SAFE_MODE").ok().as_deref())
    }

    pub fn preview_boot_flags(value: Option<&str>) -> u32 {
        match value.map(str::trim) {
            Some("1" | "safe") => BOOT_FLAG_SAFE_MODE,
            Some("rollback") => BOOT_FLAG_SAFE_MODE | BOOT_FLAG_ROLLBACK_READY,
            _ => 0,
        }
    }

    pub fn request(_reboot_mode: Option<u32>) -> i32 {
        super::ENOTSUP
    }
}

/// The popup's widgets, its state and the repair in flight.
#[derive(Default)]
pub struct SafeModeBanner {
    state: SafeModeState,
    job: Option<TaskHandle<i32>>,
    poll: NextFrame,
    /// The last press let go of, while a command of its key may still come.
    released: Option<(Instant, Vec2d)>,
}

impl SafeModeBanner {
    /// Reads the boot flags once. On a normal boot the popup stays hidden for good.
    pub fn start(&mut self, cx: &mut Cx) {
        self.state = SafeModeState::new(system::boot_flags());
        if self.state.safe_mode() {
            eprintln!("DSO: Safe Mode (boot flags {:#x})", self.state.boot_flags);
            self.show(cx);
        }
    }

    /// Whether the popup covers the scope; the scope then takes no pointer input of its own.
    pub fn visible(&self) -> bool {
        self.state.visible()
    }

    fn show(&self, cx: &mut Cx) {
        cx.publish_state(SafeState {
            shown: self.state.visible(),
            busy: self.state.busy(),
            rollback: self.state.offers(Repair::RollBack),
            status: self.state.status().into(),
        });
    }

    pub fn command(&mut self, cx: &mut Cx, ui: &WidgetRef, cmd: &SafeModeCmd) {
        let tapped = self.released.take().is_some_and(|(at, pos)| at.elapsed() <= Duration::from_millis(400)
            && ui.widget(cx, cmd.key()).area().clipped_rect(cx).contains(pos));
        if !tapped || !self.state.visible() { return; }
        let Some(repair) = cmd.repair() else {
            self.state.hide();
            return self.show(cx);
        };
        let Some(repair) = self.state.tap(repair) else { return };
        let mode = repair.reboot_mode();
        match cx.task_pool().submit(Class::Background, move || system::request(mode)) {
            Ok(job) => {
                self.job = Some(job);
                self.poll = cx.new_next_frame();
            }
            Err(e) => {
                eprintln!("DSO Safe Mode: cannot start {repair:?}: {e}");
                self.state.answered(EBUSY);
            }
        }
        self.show(cx);
    }

    /// Notes where a press ends, and takes the answer of a refused repair.
    pub fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if self.visible() {
            let released = match event {
                Event::MouseUp(up) => Some(up.abs),
                Event::TouchUpdate(touch) => touch.touches.iter().find(|p| p.state == TouchState::Stop).map(|p| p.abs),
                _ => None,
            };
            if let Some(pos) = released { self.released = Some((Instant::now(), pos)); }
        }
        if self.poll.is_event(event).is_none() {
            return;
        }
        let Some(job) = self.job.as_mut() else { return };
        match job.try_take() {
            None => self.poll = cx.new_next_frame(),
            Some(answer) => {
                self.job = None;
                let rc = answer.unwrap_or(ETIMEDOUT);
                eprintln!("DSO Safe Mode: repair answered {rc}");
                self.state.answered(rc);
                self.show(cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_on_a_normal_boot() {
        let mut normal = SafeModeState::new(BOOT_FLAG_ROLLBACK_READY | 1);
        assert!(!normal.visible());
        assert!(Repair::ALL.iter().all(|&r| !normal.offers(r)));
        assert_eq!(normal.tap(Repair::RetryNormal), None, "no repairs outside safe mode");
        assert_eq!(SafeModeState::default(), SafeModeState::new(0));
        assert!(!SafeModeState::default().visible());
    }

    #[test]
    fn rollback_offered_only_with_an_update_to_undo() {
        let safe = SafeModeState::new(BOOT_FLAG_SAFE_MODE);
        assert!(safe.visible());
        assert_eq!(Repair::ALL.map(|r| safe.offers(r)), [false, true, true, true]);
        let ready = SafeModeState::new(BOOT_FLAG_SAFE_MODE | BOOT_FLAG_ROLLBACK_READY);
        assert_eq!(Repair::ALL.map(|r| ready.offers(r)), [true; 4]);
        let mut safe = safe;
        assert_eq!(safe.tap(Repair::RollBack), None);
        assert_eq!(safe.status(), "");
    }

    #[test]
    fn one_repair_at_a_time_and_refusals_in_plain_words() {
        let mut s = SafeModeState::new(BOOT_FLAG_SAFE_MODE | BOOT_FLAG_ROLLBACK_READY);
        assert_eq!(s.tap(Repair::RollBack), Some(Repair::RollBack));
        assert_eq!(Repair::RollBack.reboot_mode(), Some(5));
        assert!(s.busy());
        assert_eq!(s.tap(Repair::ResetLocal), None, "a second tap waits for the first answer");
        s.hide();
        assert!(s.visible(), "cannot hide while a repair runs");
        s.answered(EBADMSG);
        assert_eq!(s.status(), "The earlier update failed its check.");
        assert!(!s.busy());
        assert_eq!(s.tap(Repair::RetryNormal), Some(Repair::RetryNormal));
        assert_eq!(s.status(), "Restarting...");
        s.answered(ENOENT);
        assert_eq!(s.status(), "No earlier update to roll back to.");
        assert_eq!(s.tap(Repair::StockOs).and_then(Repair::reboot_mode), None, "the stock switch has its own call");
        s.answered(-7);
        assert_eq!(s.status(), "Could not restart (error 7).");
        s.answered(ENOTSUP);
        assert_eq!(s.status(), "Could not restart (error 7).", "no answer without a repair in flight");
        s.hide();
        assert!(!s.visible());
        assert_eq!(s.tap(Repair::RetryNormal), None, "hidden");
        assert_eq!([Repair::ResetLocal, Repair::RetryNormal].map(Repair::reboot_mode), [Some(4), Some(3)]);
    }

    #[test]
    fn status_lines_fit_beside_the_buttons() {
        const STATUS_MAX_CHARS: usize = 40;
        let refusals = [EPERM, ENOENT, ENODEV, EBUSY, ENOSYS, EBADMSG, ENOTSUP, ETIMEDOUT, -2_147_483_647].map(refusal);
        for line in Repair::ALL.map(|r| r.working().to_string()).iter().chain(&refusals) {
            assert!(line.chars().count() <= STATUS_MAX_CHARS, "{line:?} is longer than {STATUS_MAX_CHARS} characters");
        }
    }

    #[test]
    fn the_popup_takes_the_taps_meant_for_the_scope() {
        use makepad_widgets::event::{TouchPoint, TouchState, TouchUpdateEvent};
        use std::{cell::{Cell, RefCell}, rc::Rc};
        let sent = Rc::new(RefCell::new(Vec::new()));
        let commands = sent.clone();
        let mut cx = Cx::new(Box::new(move |_, event| if let Event::Actions(actions) = event {
            commands.borrow_mut().extend(actions.iter().filter_map(|action| action.downcast_ref::<SafeModeCmd>()).copied());
        }));
        cx.init_cx_os();
        let ui = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            crate::splash_api::install(vm);
            crate::panel_state::install(vm);
            script_mod(vm);
            let root = script_eval!(vm, {
                use mod.prelude.widgets.*
                use mod.widgets.*
                View{width: Fill height: Fill flow: Overlay
                    scope_key := Button{width: Fill height: Fill}
                    safe_mode_banner := DsoSafeModeBanner{}
                }
            });
            WidgetRef::script_from_value(vm, root)
        });
        let mut frame = crate::panels::test_frame(&mut cx);
        let mut time = 0.0;
        // A press and its release; a click comes with the release's actions.
        let mut tap = |cx: &mut Cx, popup: &mut SafeModeBanner, abs: DVec2| {
            let [_, release] = [TouchState::Start, TouchState::Stop].map(|state| {
                time += 0.05;
                let touches = vec![TouchPoint {
                    state, abs, time, uid: 1, rotation_angle: 0.0, force: 1.0, radius: dvec2(1.0, 1.0),
                    handled: Cell::new(Area::Empty), sweep_lock: Cell::new(Area::Empty),
                }];
                let event = Event::TouchUpdate(TouchUpdateEvent {
                    time, window_id: WindowId(1, 1), modifiers: KeyModifiers::default(), touches: touches.clone(),
                });
                popup.handle_event(cx, &event);
                let actions = cx.capture_actions(|cx| ui.handle_event(cx, &event, &mut Scope::empty()));
                cx.fingers.process_touch_update_end(&touches);
                actions
            });
            release
        };
        let mut popup = SafeModeBanner { state: SafeModeState::new(BOOT_FLAG_SAFE_MODE), ..Default::default() };
        popup.show(&mut cx);
        crate::panels::end_turn(&mut cx);
        frame(&mut cx, &ui);
        assert!(!ui.widget(&cx, ids!(safe_mode_rollback_tile)).visible(), "no rollback tile without an update to undo");
        let corner = dvec2(12.0, 588.0);
        let actions = tap(&mut cx, &mut popup, corner);
        assert!(!ui.button(&cx, ids!(scope_key)).clicked(&actions), "the scrim takes a tap over the scope");
        for cmd in [SafeModeCmd::Hide, SafeModeCmd::StockOs] { popup.command(&mut cx, &ui, &cmd); }
        assert!(popup.visible() && !popup.state.busy(), "a command without the tap on its key does nothing");

        let continue_key = ui.button(&cx, ids!(safe_mode_hide)).area().rect(&cx).center();
        tap(&mut cx, &mut popup, continue_key);
        crate::panels::end_turn(&mut cx);
        cx.handle_actions();
        assert_eq!(sent.take(), [SafeModeCmd::Hide]);
        popup.command(&mut cx, &ui, &SafeModeCmd::Hide);
        assert!(!popup.visible());
        crate::panels::end_turn(&mut cx);
        frame(&mut cx, &ui);
        let actions = tap(&mut cx, &mut popup, corner);
        assert!(ui.button(&cx, ids!(scope_key)).clicked(&actions), "the scope takes taps once the popup is put away");
    }

    #[cfg(not(makepad_os))]
    #[test]
    fn desktop_preview_flags() {
        use system::preview_boot_flags;
        assert_eq!(preview_boot_flags(None), 0);
        assert_eq!(preview_boot_flags(Some("0")), 0);
        assert_eq!(preview_boot_flags(Some("1")), BOOT_FLAG_SAFE_MODE);
        assert_eq!(preview_boot_flags(Some(" rollback\n")), BOOT_FLAG_SAFE_MODE | BOOT_FLAG_ROLLBACK_READY);
        assert_eq!(system::request(Some(3)), ENOTSUP, "the preview never restarts the machine");
    }
}
