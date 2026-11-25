//! The VJ host's per-frame uniforms beside the audio input: the analysis
//! itself (texture, levels, onsets, song form) is the engine's
//! (makepad-audio-reactive), bound by [`bind_frame`]; this adds what the
//! effect host knows — its loudness drive, the frame's shape and THE CYCLE
//! — and the signals it holds for a capture.

use makepad_audio_reactive::{bind_audio, AudioFrame};
use makepad_widgets::*;

/// Per-view uniforms every fx family can declare beside the audio
/// picture (all optional — an undeclared name is a silent no-op):
///
/// * `audio_hit`   = (kick, snare, hat, loud) — onsets 0..1; zero when no
///                   audio is bound.
/// * `audio_drive` = (travel, hitpulse, lift, stereo 0/1): `travel` is the
///                   view's integral of loudness over document time
///                   (frozen while paused, wraps at 4096 — use it inside
///                   `fract`/`sin`), `hitpulse` the beat pulse scaled by
///                   the kick on that beat.
/// * `audio_norm`  = auto-gained (bass, mid, high, rms) 0..1.
/// * `audio_form`  = (drop, section, 0, 0) — song form.
/// * `view_size`   = (aspect w/h, width px, height px, 1/aspect) of the
///                   pass being drawn — the REAL frame shape (theatre
///                   screens are ~1.3:1, pop-outs anything).
/// * `cycle`       = THE CYCLE (effects/timeline.rs): (phase 0..1, seconds
///                   into it, the period, direction +1 or -1); (0, 0, 0, 1)
///                   for a document without one.
#[derive(Clone, Copy, Default)]
pub struct FrameUniforms {
    pub hit: Vec4f,
    pub drive: Vec4f,
    pub view: Vec4f,
    pub norm: Vec4f,
    pub form: Vec4f,
    pub cycle: Vec4f,
}

/// Bind the audio frame (when there is one) and then [`FrameUniforms`]
/// (the host's own values win) onto one draw call.
pub fn bind_frame(cx: &Cx, dv: &mut DrawVars, a: Option<&AudioFrame>, f: &FrameUniforms) {
    if let Some(a) = a {
        bind_audio(cx, dv, a);
    }
    dv.set_uniform(cx, live_id!(audio_hit), &[f.hit.x, f.hit.y, f.hit.z, f.hit.w]);
    dv.set_uniform(cx, live_id!(audio_drive), &[f.drive.x, f.drive.y, f.drive.z, f.drive.w]);
    dv.set_uniform(cx, live_id!(view_size), &[f.view.x, f.view.y, f.view.z, f.view.w]);
    dv.set_uniform(cx, live_id!(audio_norm), &[f.norm.x, f.norm.y, f.norm.z, f.norm.w]);
    dv.set_uniform(cx, live_id!(audio_form), &[f.form.x, f.form.y, f.form.z, f.form.w]);
    dv.set_uniform(cx, live_id!(cycle), &[f.cycle.x, f.cycle.y, f.cycle.z, f.cycle.w]);
}
