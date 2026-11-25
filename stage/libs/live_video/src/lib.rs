//! The live frame owner (`stage.frame`).
//!
//! - [`nodes`] registers the frame type and the picture nodes, so the
//!   catalog, the inspector and tools see them like any other node.
//! - [`plan`] turns an owner slice into a [`plan::FramePlan`] on the prepare
//!   worker: render units in producer order, what every frame port resolves
//!   to, the control bank. Plain data; no `Cx`, no VM, no GPU.
//! - [`runtime`] is the owner runtime the live host drives: it admits a plan
//!   against the aggregate budget, stages it, commits it to the renderer and
//!   reports what the renderer acknowledged or rejected.
//! - [`renderer`] is the main-thread half: [`renderer::FrameRenderer`]
//!   installs units (parse on the UI, geometry on a worker, last good picture
//!   kept until the replacement is whole), advances clocks in `tick`, encodes
//!   passes in `render`, and hands textures to whoever binds a frame output.
//! - [`view`] has the widget that calls `render` from a draw, for a host
//!   that does not call it itself. Pictures are shown by the shared
//!   `makepad_live_frame::LiveFrameView`: the renderer implements that
//!   crate's `FrameSource`.
//!
//! - [`source`] is what a `FileVideo` plays: a pinned local file with a
//!   lease from the one video budget, handed over as an owner command; the
//!   decode worker behind it is private to the crate.
//!
//! All GPU work happens on the thread that owns the renderer. Effect
//! geometry is built on one long-lived worker; file video is decoded on
//! another. Nothing here opens audio, and file video is silent.

mod decode;
mod mosh;
mod nv12_pass;
mod picture_colors;
mod reader_transport;
mod transport;
pub mod frame_history;
pub mod nodes;
pub mod plan;
pub mod renderer;
pub mod runtime;
pub mod source;
pub mod view;

pub use nodes::{register, FRAME, OWNER, STAT};
pub use source::{ReaderAuthority, ReaderControls, ReaderLeader, ReaderTransportCommand, ReaderTransportOp, ReaderTransportState};
pub use source::{FrameClip, VideoBeatClock, VideoCommand, VideoTransportCommand, PlaybackSnapshot, VideoSource};
pub use source::{ReaderVideoSourceIdentity, ReaderVideoState, ShownFrame, VideoFrameCommand, MAX_FAILURE_BYTES};
pub use renderer::{FrameRenderer, FrameStatus, FrameTick, LiveEffect, RenderRefusal};
pub use runtime::{frame_owner, FrameLimits};
pub use mosh::DATAMOSH_TRANSITION;
pub use view::{LiveFrameStage, LiveFrameStageRef};

use makepad_live_frame::{FrameProducer, FrameSource, ProducerTick};
use makepad_widgets::*;
use std::rc::Rc;

/// Register the effect library's widgets and shaders, then this crate's.
/// Call it once, after the widgets prelude. The host registers the shared
/// frame view and `FrameStage` with `makepad_live_frame::script_mod`.
pub fn script_mod(vm: &mut ScriptVm) {
    makepad_stage_vj_fx::script_mod(vm);
    makepad_datamosh::script_mod(vm);
    view::script_mod(vm);
}

impl FrameProducer for FrameRenderer {
    fn tick(&self, cx: &mut Cx, now: f64) -> ProducerTick {
        let tick = FrameRenderer::tick(self, cx, now);
        ProducerTick { wants_frame: tick.wants_frame, busy: tick.busy }
    }
    fn render(&self, cx: &mut Cx2d) -> bool {
        FrameRenderer::render(self, cx).is_ok()
    }
    fn source(&self) -> Rc<dyn FrameSource> {
        Rc::new(self.clone())
    }
}
