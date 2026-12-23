pub use makepad_widgets;
use makepad_widgets::*;
use std::{net::IpAddr, path::PathBuf};

mod camera_view;
mod controller;
mod kinematics;
mod playback;
mod pose;
mod scene;
mod status;
mod teach;
mod ui;
use controller::{Controller, FlangeButtonMode, Link, Sample, DEFAULT_JOINT_ACCEL_RAD_S2};
use playback::Twin;
use pose::{clamp_pose_wire, flange_arc, flange_tip, max_delta, Pose, PRESETS, STUDIO_POSE};
use status::{arm_guide, badge, playing_text, ArmContext, Tone};
use teach::{Press, Teach, TeachPhase, MAX_SLOTS};

app_main!(App);

const SPEEDS_DEG_S: [f64; 5] = [10.0, 30.0, 60.0, 120.0, 180.0];
/// Playback brakes from full speed at every pose; above this, Joint 1's regenerative braking
/// trips its servo overvoltage fault (S39, controller Error 11). Peak speed is not capped.
const TWEEN_ACCEL_CAP_RAD_S2: f64 = 4.5;

/// Joint acceleration at `speed_deg_s`: cruise speed in about a third of a second, within the cap.
fn accel_rad_s2(speed_deg_s: f64) -> f64 {
    (speed_deg_s.to_radians() * 3.0).clamp(DEFAULT_JOINT_ACCEL_RAD_S2, TWEEN_ACCEL_CAP_RAD_S2)
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    controller: Controller,
    #[rust]
    teach: Teach,
    /// The latest report of the connected arm. Kept while its reports briefly disagree on a mode
    /// change; without one, the 3D arm is an offline twin the operator poses freely.
    #[rust]
    arm: Option<Sample>,
    /// The pose on screen: the arm's measured joints, or the twin's.
    #[rust(STUDIO_POSE)]
    pose: Pose,
    /// A target set with the Joints tab for the connected arm; without one the sliders follow it.
    #[rust]
    staged: Option<Pose>,
    #[rust]
    twin: Option<Twin>,
    /// The pose slots now playing, in order, and whether they loop.
    #[rust]
    playing: (Vec<usize>, bool),
    /// Why the last command was refused or failed; empty when it was not.
    #[rust]
    notice: String,
    #[rust(SPEEDS_DEG_S.len() - 1)]
    speed: usize,
    #[rust]
    page: usize,
    #[rust]
    poll: Option<Timer>,
    #[rust]
    frame: NextFrame,
    #[rust]
    frame_time: Option<f64>,
    /// The card highlighted last; `None` until the design has taken it.
    #[rust]
    lit_card: Option<Option<usize>>,
}

const CARDS: [&[LiveId]; MAX_SLOTS] =
    [ids!(pose1), ids!(pose2), ids!(pose3), ids!(pose4), ids!(pose5), ids!(pose6)];
const JOINTS: [&[LiveId]; 6] =
    [ids!(joint1), ids!(joint2), ids!(joint3), ids!(joint4), ids!(joint5), ids!(joint6)];

fn last_host_path() -> Option<PathBuf> {
    makepad_widgets::makepad_platform::home::app_data_dir("robot").map(|d| d.join("last_host.txt"))
}
fn save_last_host(ip: IpAddr) {
    let Some(path) = last_host_path() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, ip.to_string());
}
fn load_last_host() -> Option<IpAddr> {
    std::fs::read_to_string(last_host_path()?).ok()?.trim().parse().ok()
}

impl App {
    fn text(&self, cx: &mut Cx, id: &[LiveId], text: &str) {
        self.ui.widget(cx, id).set_text(cx, text);
    }
    fn enable(&self, cx: &mut Cx, id: &[LiveId], enabled: bool) {
        self.ui.button(cx, id).set_enabled(cx, enabled);
    }
    fn scene(&self, cx: &mut Cx, set: impl FnOnce(&mut Cx, &mut scene::RobotScene)) {
        if let Some(mut scene) = self.ui.widget(cx, ids!(scene)).borrow_mut() {
            set(cx, &mut scene);
        }
    }

    fn speed_and_accel(&self) -> (f64, f64) {
        let speed = SPEEDS_DEG_S[self.speed];
        (speed.to_radians(), accel_rad_s2(speed))
    }

    fn connect(&mut self, cx: &mut Cx, ip: IpAddr) {
        self.disconnect(cx);
        self.controller.connect(&cx.thread_spawner(), ip);
        self.poll = Some(cx.start_interval(0.05));
    }

    fn disconnect(&mut self, cx: &mut Cx) {
        self.controller.disconnect();
        if let Some(timer) = self.poll.take() {
            cx.stop_timer(timer);
        }
        self.arm = None;
        self.staged = None;
        self.twin = None;
        self.teach.phase = TeachPhase::Idle;
        self.pose = clamp_pose_wire(self.pose);
    }

    fn connect_to_typed_host(&mut self, cx: &mut Cx) {
        match self.ui.widget(cx, ids!(host)).text().trim().parse::<IpAddr>() {
            Ok(ip) if !ip.is_unspecified() && !ip.is_multicast() => {
                save_last_host(ip);
                self.connect(cx, ip);
            }
            _ => self.notice = "Enter the control box's IP address.".into(),
        }
    }

    fn is_playing(&self) -> bool {
        self.twin.is_some() || self.controller.is_playing()
    }

    /// Plays the poses in `slots` on the arm, or on the twin when no arm is connected.
    fn play(&mut self, cx: &mut Cx, slots: Vec<usize>, looping: bool) -> bool {
        let poses: Vec<Pose> = slots.iter().filter_map(|&i| self.teach.slots[i]).collect();
        let (speed, accel) = self.speed_and_accel();
        if self.arm.is_some() {
            if let Err(e) = self.controller.play_poses(poses, looping, speed, accel) {
                self.notice = e;
                return false;
            }
        } else {
            self.twin = Some(Twin::new(poses, looping, self.pose, speed, accel));
            self.frame_time = None;
            self.frame = cx.new_next_frame();
        }
        self.playing = (slots, looping);
        true
    }

    fn stop(&mut self) {
        self.twin = None;
        self.teach.phase = TeachPhase::Idle;
        if self.arm.is_some() {
            self.command(Controller::request_stop);
        }
    }

    /// Sends one command; a refusal shows as the notice.
    fn command(&mut self, send: impl FnOnce(&Controller) -> Result<(), String>) {
        if let Err(e) = send(&self.controller) {
            self.notice = e;
        }
    }

    /// Teaches with the flange button. Presses made while a mode change settles wait for the
    /// arm's next report, except that a press always interrupts a playback at once.
    fn take_flange_presses(&mut self, cx: &mut Cx, link: &Link) {
        if self.controller.flange_mode() != FlangeButtonMode::AbLoop {
            return;
        }
        let playing = self.controller.is_playing();
        let (joints, free_drive) = match link {
            Link::Live(s) => (s.joints, s.in_free_drive()),
            Link::Connecting if playing => (self.pose, false),
            Link::Connecting => return,
            // An arm that cannot be seen must not act on this press later.
            Link::Fault(_) | Link::Disconnected => {
                self.controller.take_flange_presses();
                return;
            }
        };
        if self.controller.take_flange_presses() == 0 {
            return;
        }
        self.notice.clear();
        match self.teach.press(joints, free_drive, playing) {
            Press::EnterFreeDrive => {
                if let Err(e) = self.controller.enter_free_drive() {
                    self.teach.phase = TeachPhase::Idle;
                    self.notice = format!("Could not enter Free-drive: {e}");
                }
            }
            Press::SavedPose1 => {}
            Press::PlayLoop => {
                if !self.play(cx, vec![0, 1], true) {
                    // Pressing again retries.
                    self.teach.phase = TeachPhase::WaitingPose2;
                }
            }
            Press::SamePose => {
                self.notice =
                    "Pose 2 is the same as Pose 1. Move the arm farther, then press again.".into();
            }
        }
    }

    fn refresh(&mut self, cx: &mut Cx) {
        let link = self.controller.status();
        if let Link::Live(s) = &link {
            self.arm = Some(s.clone());
            self.pose = s.joints;
            self.twin = None;
        }
        self.take_flange_presses(cx, &link);
        if let Some(failure) = self.controller.take_failure() {
            self.notice = failure;
            if self.teach.phase == TeachPhase::WaitingPose1 {
                self.teach.phase = TeachPhase::Idle;
            }
        }
        if self.controller.is_playing() {
            // The 3D arm follows the measured joints at the display's rate while it plays.
            self.frame = cx.new_next_frame();
        }
        self.show(cx, &link);
    }

    /// Puts the state on screen. Every setter skips a value it already shows.
    fn show(&mut self, cx: &mut Cx, link: &Link) {
        let playing = self.is_playing();
        let arm = self.arm.as_ref().filter(|_| !matches!(link, Link::Fault(_)));
        let twin = self.arm.is_none();
        let free_drive = arm.is_some_and(Sample::in_free_drive);
        let idle = arm.is_some_and(|s| !s.busy && s.state != 1) && !playing;
        let has_error = arm.is_some_and(|s| s.error != 0);

        // Top bar.
        let (tone, word) = badge(link, self.arm.as_ref(), playing);
        let word = if playing && twin { "Preview" } else { word };
        let pill = self.ui.label(cx, ids!(status_pill));
        pill.set_text(cx, word);
        pill.set_text_color(cx, match tone {
            Tone::Quiet => vec4(0.66, 0.73, 0.75, 1.0),
            Tone::Good => vec4(0.35, 0.88, 0.72, 1.0),
            Tone::Busy => vec4(0.99, 0.76, 0.36, 1.0),
            Tone::Bad => vec4(1.0, 0.50, 0.44, 1.0),
        });
        let unreachable = twin && matches!(link, Link::Fault(_));
        let can_connect = unreachable || matches!(link, Link::Disconnected);
        self.text(cx, ids!(connect), if can_connect { "Connect" } else { "Disconnect" });
        self.ui.button(cx, ids!(stop)).set_visible(cx, !twin);

        // Viewport.
        let leg = self.twin.as_ref().map(Twin::leg).or_else(|| self.controller.playback_leg());
        let target = if playing {
            leg.and_then(|leg| self.playing.0.get(leg.to).copied())
        } else {
            self.teach.next_slot(free_drive)
        };
        let staged = self.staged.filter(|_| self.page == 1);
        let trail = match staged {
            Some(to) => flange_arc(self.pose, to).collect(),
            None => self.teach.trail(),
        };
        let tcp = arm.map(|s| s.tcp_mm);
        self.scene(cx, |cx, scene| {
            scene.set_pose(cx, self.pose);
            scene.set_tool_tip(cx, tcp);
            scene.set_trail(cx, &trail);
            scene.set_markers(cx, self.teach.tips(), target);
        });
        let tip = tcp.unwrap_or_else(|| flange_tip(self.pose));
        self.text(cx, ids!(tcp), &format!("X {:.1}   Y {:.1}   Z {:.1} mm", tip[0], tip[1], tip[2]));
        let joints: Vec<String> =
            (0..6).map(|i| format!("J{} {:.1}°", i + 1, self.pose[i].to_degrees())).collect();
        self.text(cx, ids!(joints), &joints.join("   "));
        let problem = match (arm, link) {
            (Some(s), _) if s.error != 0 => status::arm_problem(s),
            _ if !self.notice.is_empty() => self.notice.clone(),
            (_, Link::Fault(reason)) => reason.clone(),
            _ => String::new(),
        };
        self.ui.widget(cx, ids!(problem_bar)).set_visible(cx, !problem.is_empty());
        self.text(cx, ids!(problem), &problem);

        // Arm mode and guide.
        self.ui.view(cx, ids!(poses_page)).set_visible(cx, self.page == 0);
        self.ui.view(cx, ids!(joints_page)).set_visible(cx, self.page == 1);
        for id in [ids!(free_drive), ids!(lock)] {
            self.enable(cx, id, idle);
        }
        self.enable(cx, ids!(power_off), arm.is_some_and(|s| !s.busy) && !playing);
        self.ui.button(cx, ids!(free_drive)).set_active(cx, free_drive);
        self.ui.button(cx, ids!(lock)).set_active(cx, arm.is_some_and(Sample::move_ready));
        self.text(cx, ids!(lock), if has_error { "Clear Err" } else { "Lock" });
        let flange = self.controller.flange_mode();
        let can_loop = self.teach.moves_between(&self.teach.set_slots().collect::<Vec<_>>());
        let guide = if playing && !has_error {
            playing_text(leg, &self.playing.0, self.playing.1)
        } else if let Some(s) = arm {
            arm_guide(s, &ArmContext {
                flange,
                holding: self.controller.is_flange_holding(),
                locking: self.controller.is_locking_position(),
                phase: self.teach.phase,
            })
        } else if !twin {
            "The arm stopped reporting. Reconnect to go on.".into()
        } else if can_loop {
            "No arm connected. Play previews the motion in 3D.".into()
        } else {
            "No arm connected. Pose it in Joints, then press Set on each pose.".into()
        };
        self.text(cx, ids!(guide), &guide);

        // Pose cards.
        for (i, id) in CARDS.into_iter().enumerate() {
            let card = self.ui.widget(cx, id);
            card.set_visible(cx, i < self.teach.slots.len());
            let pose = self.teach.slots.get(i).copied().flatten();
            let summary = match pose.map(flange_tip) {
                Some([x, y, z]) => format!("{x:.0}, {y:.0}, {z:.0} mm"),
                None => "Not set".into(),
            };
            card.label(cx, ids!(summary)).set_text(cx, &summary);
            card.button(cx, ids!(set_pose)).set_enabled(cx, !playing && (twin || arm.is_some()));
            card.button(cx, ids!(go)).set_enabled(cx, pose.is_some() && !playing && (twin || idle && !has_error));
            card.button(cx, ids!(clear)).set_enabled(cx, !playing && (pose.is_some() || i > 1));
        }
        if self.lit_card != Some(target) {
            self.lit_card = Some(target);
            for (i, id) in CARDS.into_iter().enumerate() {
                let tint = if target == Some(i) { vec4(0.11, 0.55, 0.51, 1.0) } else { vec4(0.21, 0.27, 0.30, 1.0) };
                let mut card = self.ui.widget(cx, id);
                script_apply_eval!(cx, card, { draw_bg +: { border_color: #(tint) } });
                let mut badge = card.widget(cx, ids!(badge));
                script_apply_eval!(cx, badge, { draw_bg +: { color: #(tint) } });
            }
        }
        self.enable(cx, ids!(add_pose), !playing && self.teach.slots.len() < MAX_SLOTS);
        self.enable(cx, ids!(clear_all), !playing && !self.teach.is_empty());

        // Playback.
        let can_play = can_loop && (twin || idle && !has_error);
        self.ui.button(cx, ids!(play_loop)).set_visible(cx, !playing);
        self.enable(cx, ids!(play_loop), can_play);
        self.ui.button(cx, ids!(play_stop)).set_visible(cx, playing);
        self.enable(cx, ids!(play_once), can_play && !playing);
        self.ui.drop_down(cx, ids!(speed)).set_selected_item(cx, self.speed);
        let mode = FlangeButtonMode::ALL.iter().position(|m| *m == flange).unwrap_or(0);
        self.ui.drop_down(cx, ids!(flange_mode)).set_selected_item(cx, mode);

        // Joints page.
        let sliders = self.staged.unwrap_or(self.pose);
        for (id, q) in JOINTS.into_iter().zip(sliders) {
            let slider = self.ui.slider(cx, id);
            // The slider rounds to its step of 0.1°.
            if slider.value().is_none_or(|v| (v - q.to_degrees()).abs() > 0.06) {
                slider.set_value(cx, q.to_degrees());
            }
        }
        let preset = PRESETS.iter().position(|&(_, q)| max_delta(q, sliders) < 1e-3);
        self.ui.drop_down(cx, ids!(preset)).set_selected_item(cx, preset.unwrap_or(PRESETS.len()));
        self.ui.view(cx, ids!(arm_only)).set_visible(cx, !twin);
        self.enable(cx, ids!(sync), self.staged.is_some());
        let ready = arm.is_some_and(Sample::move_ready);
        self.enable(cx, ids!(move_to), ready && self.staged.is_some());
        let move_hint = match self.staged {
            None => "The sliders follow the arm. Drag one to choose a target.".into(),
            Some(_) if !ready => "Target chosen. Lock the arm (Poses tab) before moving.".into(),
            Some(to) => format!("Largest joint move {:.1}° at {:.0}°/s.", max_delta(self.pose, to).to_degrees(), SPEEDS_DEG_S[self.speed]),
        };
        self.text(cx, ids!(move_hint), &move_hint);
        let limits = match arm.and_then(|s| s.slow) {
            Some(l) => format!("Slow limits {} · {:.0} mm/s · {:.1}°/s", if l.enabled { "on" } else { "off" }, l.tcp_mm_s, l.joint_deg_s),
            None => "Slow limits unknown".into(),
        };
        self.text(cx, ids!(limits), &limits);
        self.enable(cx, ids!(slow), arm.is_some_and(|s| !s.busy && s.error == 0 && s.warning == 0 && matches!(s.state, 2 | 4)));
    }

    /// The Joints tab poses the twin directly, and stages a target for a connected arm.
    fn pose_joints(&mut self, change: impl FnOnce(Pose) -> Pose) {
        if self.arm.is_some() {
            self.staged = Some(clamp_pose_wire(change(self.staged.unwrap_or(self.pose))));
        } else {
            self.twin = None;
            self.pose = clamp_pose_wire(change(self.pose));
        }
    }
}

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        let clicked = |cx: &mut Cx, id: &[LiveId]| self.ui.button(cx, id).clicked(actions);
        let card = |cx: &mut Cx, button: &[LiveId]| {
            CARDS.into_iter().position(|id| self.ui.widget(cx, id).button(cx, button).clicked(actions))
        };
        let stale_notice = std::mem::take(&mut self.notice);

        if clicked(cx, ids!(stop)) || clicked(cx, ids!(play_stop)) {
            self.stop();
        } else if clicked(cx, ids!(connect)) || self.ui.text_input(cx, ids!(host)).returned(actions).is_some() {
            let twin = self.arm.is_none();
            match self.controller.status() {
                Link::Disconnected => self.connect_to_typed_host(cx),
                Link::Fault(_) if twin => self.connect_to_typed_host(cx),
                _ => self.disconnect(cx),
            }
        } else if clicked(cx, ids!(free_drive)) {
            self.teach.phase = TeachPhase::Idle;
            self.command(Controller::enable_manual);
        } else if clicked(cx, ids!(lock)) {
            self.teach.phase = TeachPhase::Idle;
            self.command(Controller::enable_position);
        } else if clicked(cx, ids!(power_off)) {
            self.teach.phase = TeachPhase::Idle;
            self.command(Controller::disable_servos);
        } else if let Some(slot) = card(cx, ids!(set_pose)) {
            let free_drive = self.arm.as_ref().is_some_and(Sample::in_free_drive);
            self.teach.set(slot, self.pose, free_drive);
        } else if let Some(slot) = card(cx, ids!(go)) {
            self.play(cx, vec![slot], false);
        } else if let Some(slot) = card(cx, ids!(clear)) {
            self.teach.clear(slot);
        } else if clicked(cx, ids!(add_pose)) {
            self.teach.add_slot();
        } else if clicked(cx, ids!(clear_all)) {
            self.teach = Teach::default();
        } else if clicked(cx, ids!(play_loop)) {
            self.play(cx, self.teach.set_slots().collect(), true);
        } else if clicked(cx, ids!(play_once)) {
            self.play(cx, self.teach.set_slots().collect(), false);
        } else if let Some(i) = self.ui.drop_down(cx, ids!(speed)).changed(actions) {
            self.speed = i.min(SPEEDS_DEG_S.len() - 1);
            if self.is_playing() {
                self.notice = "The new speed applies from the next Play.".into();
            }
        } else if let Some(i) = self.ui.drop_down(cx, ids!(flange_mode)).changed(actions) {
            self.controller.set_flange_mode(FlangeButtonMode::ALL.get(i).copied().unwrap_or_default());
            self.teach.phase = TeachPhase::Idle;
            // The button no longer interrupts a playback in another mode, so do not leave one running.
            if self.controller.is_playing() {
                self.stop();
            }
        } else if clicked(cx, ids!(sync)) {
            self.staged = None;
        } else if clicked(cx, ids!(move_to)) {
            if let Some(target) = self.staged {
                let (origin, (speed, accel)) = (self.pose, self.speed_and_accel());
                self.command(|c| c.move_joint(origin, target, speed, accel));
                if self.notice.is_empty() {
                    self.staged = None;
                }
            }
        } else if clicked(cx, ids!(slow)) {
            self.command(Controller::apply_slow_limits);
        } else if let Some(preset) = self.ui.segmented_control(cx, ids!(camera_tabs)).selected(actions) {
            self.scene(cx, |cx, scene| scene.set_camera(cx, preset));
        } else if let Some(page) = self.ui.segmented_control(cx, ids!(tabs)).selected(actions) {
            self.page = page;
        } else if let Some(i) = self.ui.drop_down(cx, ids!(preset)).changed(actions) {
            if let Some(&(_, pose)) = PRESETS.get(i) {
                self.pose_joints(|_| pose);
                let shown = self.pose;
                self.scene(cx, |cx, scene| {
                    scene.set_pose(cx, shown);
                    scene.keep_in_view(cx);
                });
            }
        } else if let Some((i, degrees)) = JOINTS.into_iter().enumerate().find_map(|(i, id)| {
            Some((i, self.ui.slider(cx, id).slided(actions).filter(|v| v.is_finite())?))
        }) {
            self.pose_joints(|mut q| {
                q[i] = degrees.to_radians();
                q
            });
        } else {
            self.notice = stale_notice;
            return;
        }
        self.refresh(cx);
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        makepad_widgets::script_mod(vm);
        scene::script_mod(vm);
        camera_view::script_mod(vm);
        ui::script_mod(vm)
    }
    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if matches!(event, Event::Startup | Event::LiveEdit) {
            if matches!(event, Event::Startup) {
                if let Some(ip) = load_last_host() {
                    self.text(cx, ids!(host), &ip.to_string());
                    self.connect(cx, ip);
                }
            }
            self.lit_card = None;
            self.refresh(cx);
        }
        if self.poll.as_ref().is_some_and(|t| t.is_event(event).is_some()) {
            self.refresh(cx);
        }
        if let Some(frame) = self.frame.is_event(event) {
            if let Some(twin) = &mut self.twin {
                // A frame that comes late (a hidden window) does not jump the arm ahead.
                let dt = self.frame_time.map_or(0.0, |last| (frame.time - last).clamp(0.0, 0.1));
                self.frame_time = Some(frame.time);
                let (pose, more) = twin.advance(dt);
                self.pose = pose;
                if more {
                    self.frame = cx.new_next_frame();
                } else {
                    self.twin = None;
                }
            }
            self.refresh(cx);
        }
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accel_is_capped_at_full_speed_and_unchanged_below_the_cap() {
        assert_eq!(accel_rad_s2(180.0), 4.5);
        assert_eq!(accel_rad_s2(120.0), 4.5);
        assert_eq!(accel_rad_s2(60.0), 60.0_f64.to_radians() * 3.0);
        assert_eq!(accel_rad_s2(10.0), DEFAULT_JOINT_ACCEL_RAD_S2);
    }
}
