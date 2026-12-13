//! The Safe Mode banner. MakepadOS starts the scope in safe mode after two failed starts; the
//! banner says so in plain words and offers one-tap repairs, each ending in a restart. On a
//! normal boot it is hidden and never drawn.
//!
//! The repairs run on a pool worker: the kernel finishes its writes (a cache wipe, a kernel
//! image check) before it restarts, and the UI thread never waits for that.
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle};
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    let RepairKey = ButtonFlat{
        width: Fit height: 40 margin: 0 padding: Inset{left: 18 right: 18}
        align: Align{x: 0.5 y: 0.5}
        draw_text +: {
            color: #xf7ecd6 color_hover: #xffffff color_down: #xffffff color_disabled: #x9c917d
            text_style: theme.font_bold{font_size: 12}
        }
        draw_bg +: {
            fill: instance(#x3a2d16)
            edge: instance(#xffbf40)
            pixel: fn(){
                let size = self.rect_size
                let sdf = Sdf2d.viewport(self.pos * size)
                sdf.box(1.0, 1.0, size.x - 2.0, size.y - 2.0, 9.0)
                let face = mix(self.fill.rgb, vec3(1.0), self.hover * 0.10) * (1.0 - self.down * 0.12)
                sdf.fill_keep(vec4(face * (1.0 - self.disabled * 0.35), 1.0))
                sdf.stroke(vec4(self.edge.rgb, mix(0.55, 0.95, self.hover) * (1.0 - self.disabled * 0.6)), 1.2)
                return sdf.result
            }
        }
    }

    mod.widgets.DsoSafeModeBanner = RoundedView{
        visible: false
        width: Fill height: Fit
        flow: Down spacing: 10
        padding: Inset{left: 16 right: 16 top: 10 bottom: 12}
        draw_bg +: {color: #x221a0d border_size: 0.0 border_radius: 0.0}
        View{
            width: Fill height: 30
            flow: Right spacing: 12
            align: Align{y: 0.5}
            RoundedView{
                width: Fit height: 26
                padding: Inset{left: 12 right: 12}
                align: Align{x: 0.5 y: 0.5}
                draw_bg +: {color: #xffbf40 border_radius: 13.0}
                Label{
                    text: "Safe Mode"
                    draw_text +: {color: #x1d1404 text_style: theme.font_bold{font_size: 12}}
                }
            }
            Label{
                text: "Normal startup failed twice. Choose a repair option or retry:"
                draw_text +: {color: #xf3e6cc text_style: theme.font_regular{font_size: 13}}
            }
            Filler{}
            safe_mode_hide := RepairKey{
                height: 30 padding: Inset{left: 14 right: 14}
                text: "Hide"
                draw_text +: {color: #xc9b994 text_style: theme.font_regular{font_size: 12}}
                draw_bg +: {fill: #x221a0d edge: #x8a7650}
            }
        }
        View{
            width: Fill height: 40
            flow: Right spacing: 10
            align: Align{y: 0.5}
            safe_mode_rollback := RepairKey{text: "Roll Back Update"}
            safe_mode_reset := RepairKey{text: "Reset Cache & Edits"}
            safe_mode_retry := RepairKey{
                text: "Retry Normal Boot"
                draw_text +: {color: #x1d1404 color_hover: #x000000 color_down: #x000000}
                draw_bg +: {fill: #xffbf40 edge: #xffd98a}
            }
            safe_mode_stock := RepairKey{text: "Stock Rigol OS"}
            View{
                width: Fill height: Fill
                align: Align{x: 1.0 y: 0.5}
                safe_mode_status := Label{
                    text: ""
                    draw_text +: {color: #xffd98a text_style: theme.font_regular{font_size: 12}}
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

/// One tap on the banner: each ends in a restart.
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
    const ALL: [Self; 4] = [Self::RollBack, Self::ResetLocal, Self::RetryNormal, Self::StockOs];

    fn button(self) -> &'static [LiveId] {
        match self {
            Self::RollBack => ids!(safe_mode_rollback),
            Self::ResetLocal => ids!(safe_mode_reset),
            Self::RetryNormal => ids!(safe_mode_retry),
            Self::StockOs => ids!(safe_mode_stock),
        }
    }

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
/// stay within 40 characters: the space right of the buttons at 1024 px.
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

/// Where the banner stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Choosing,
    Working(Repair),
    Refused(String),
    Hidden,
}

/// What the banner shows, from the boot flags and the taps. No widgets, no system calls.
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

/// A desktop preview of the banner: `MAKEPAD_DSO_TEST_SAFE_MODE=1` (safe mode) or `=rollback`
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

/// The banner's widgets, its state and the repair in flight.
#[derive(Default)]
pub struct SafeModeBanner {
    state: SafeModeState,
    job: Option<TaskHandle<i32>>,
    poll: NextFrame,
}

impl SafeModeBanner {
    /// Reads the boot flags once. On a normal boot the banner stays hidden for good.
    pub fn start(&mut self, cx: &mut Cx, ui: &WidgetRef) {
        self.state = SafeModeState::new(system::boot_flags());
        if self.state.safe_mode() {
            eprintln!("DSO: Safe Mode (boot flags {:#x})", self.state.boot_flags);
            self.show(cx, ui);
        }
    }

    fn show(&self, cx: &mut Cx, ui: &WidgetRef) {
        ui.widget(cx, ids!(safe_mode_banner)).set_visible(cx, self.state.visible());
        if !self.state.visible() {
            return;
        }
        for repair in Repair::ALL {
            let button = ui.button(cx, repair.button());
            button.set_visible(cx, self.state.offers(repair));
            button.set_enabled(cx, !self.state.busy());
        }
        ui.label(cx, ids!(safe_mode_status)).set_text(cx, self.state.status());
    }

    pub fn handle_actions(&mut self, cx: &mut Cx, ui: &WidgetRef, actions: &Actions) {
        if !self.state.visible() {
            return;
        }
        if ui.button(cx, ids!(safe_mode_hide)).clicked(actions) {
            self.state.hide();
            self.show(cx, ui);
            return;
        }
        let Some(repair) = Repair::ALL.into_iter().find(|r| ui.button(cx, r.button()).clicked(actions)) else { return };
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
        self.show(cx, ui);
    }

    /// Takes the answer of a refused repair.
    pub fn handle_event(&mut self, cx: &mut Cx, ui: &WidgetRef, event: &Event) {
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
                self.show(cx, ui);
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
