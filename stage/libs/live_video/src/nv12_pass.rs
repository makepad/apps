//! The conversion of a reader source's picture on the GPU: one surface per
//! reader source.
//!
//! A surface holds the source's current upload as ONE NV12 texture
//! (`Texture::new_nv12`: the Y plane, then the interleaved UV rows, exactly
//! the reader's tight NV12), and converts it into its own
//! `RenderBGRAu8` target at exactly `width` x `height` physical pixels. The
//! texture holds the upload's buffer itself (the reader's one copy); its
//! permit stays in the surface's stub until the buffer is taken back out
//! with [`Surface::extract`] and reunited, which every teardown does before
//! the surface goes.
//!
//! **Colour.** Drawn with the platform's `DrawNv12` in the frame's own
//! colour (`UploadInfo::color`: matrix, range, primaries, transfer, HDR
//! tone-mapped to SDR). An SDR frame of BT.709 primaries is bit-exact with
//! the CPU converter (`makepad_platform::video_file::nv12::nv12_to_bgra_u32`)
//! at the frame's own size: each byte is read at its texel centre and
//! recovered exactly, chroma is the nearest 2x2 sample, and the fixed-point
//! coefficients, rounding and clamp are the same.
//!
//! **Paint.** A conversion is only an encoded pass until the host draws
//! it. [`Surface::poll`] reports it painted only once the pass has a paint
//! serial newer than its submission and is not dirty; nothing here assumes
//! success.
//!
//! **Withdrawal.** A want that supersedes the recorded conversion marks it
//! at once ([`Surface::supersede`], no `Cx` needed); the drawing thread
//! withdraws it on its next tick, or at the latest before it encodes this
//! surface again: the pass is no longer dirty, no longer attached to a
//! consumer and its recording is emptied, so the platform does not draw it
//! (only a dirty, attached pass is drawn). Its colour attachment stays, so
//! the target keeps what it last showed (nothing clears it). A conversion
//! the platform already drew, or already handed to the GPU, cannot be taken
//! back: if it painted before the withdrawal, the target shows that old
//! frame and it is reported under its own identity, which never answers
//! the newer want. A later conversion is recorded afresh (attachment,
//! parent and order included).

use crate::source::ShownFrame;
use makepad_stage_asset_stream::{ReadTag, UploadFrame, UploadReturn, UploadStub};

/// A frame's full want: `(attach, tag, request, requested at)`. The
/// requested time is kept apart from the picture's own time: a frame shown
/// at a target may be older than the target.
pub(crate) type WantKey = (u64, ReadTag, u64, u64);

fn want_of(frame: &ShownFrame, requested_at: u64) -> WantKey {
    (frame.attach, frame.tag, frame.request, requested_at)
}
use makepad_widgets::*;

/// One reader source's GPU side.
pub(crate) struct Surface {
    width: u32,
    height: u32,
    /// The packed NV12 texture; its data is the upload's own buffer.
    nv12: Texture,
    /// The permit of the buffer the texture holds. `None` only between
    /// `extract` and the surface being dropped.
    stub: Option<UploadStub>,
    target: Texture,
    pass: DrawPass,
    draw_list: DrawList2d,
    draw: DrawNv12,
    /// The frame in the texture (with the time it was requested at), and
    /// whether its conversion is still to be encoded.
    loaded: (ShownFrame, u64),
    pending_encode: bool,
    /// A conversion encoded and not yet seen painted: its paint serial
    /// floor and the frame it converts.
    submitted: Option<(u64, (ShownFrame, u64))>,
    /// The frame the target shows, once its conversion painted.
    painted: Option<(ShownFrame, u64)>,
    /// A newer want superseded the recorded conversion: withdraw it before
    /// anything else touches this surface.
    withdraw: bool,
}

impl Surface {
    /// A surface showing nothing yet, loaded with `frame`.
    pub(crate) fn new(cx: &mut Cx, attach: u64, frame: UploadFrame) -> Self {
        let info = frame.info();
        let loaded = (ShownFrame { attach, tag: frame.tag(), request: frame.request(), info }, frame.requested_at());
        let (buffer, stub) = frame.detach();
        let (width, height) = (info.width, info.height);
        let nv12 = Texture::new_nv12(cx, width, height, buffer);
        let target = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 { size: TextureSize::Auto, initial: true }).label(cx, "video/nv12-target");
        let pass = DrawPass::new_with_name(cx, "stage-reader-nv12");
        pass.set_color_texture(cx, &target, DrawPassClearColor::ClearWith(vec4(0.0, 0.0, 0.0, 1.0)));
        let draw_list = DrawList2d::new(cx);
        let draw = cx.with_vm(|vm| DrawNv12::script_new_with_default(vm));
        Self { width, height, nv12, stub: Some(stub), target, pass, draw_list, draw, loaded, pending_encode: true, submitted: None, painted: None, withdraw: false }
    }

    pub(crate) fn target(&self) -> &Texture {
        &self.target
    }

    pub(crate) fn painted(&self) -> Option<ShownFrame> {
        self.painted.map(|(frame, _)| frame)
    }

    /// The full want the painted frame answers.
    pub(crate) fn painted_want(&self) -> Option<WantKey> {
        self.painted.map(|(frame, at)| want_of(&frame, at))
    }

    /// The full want the loaded frame answers.
    pub(crate) fn loaded_want(&self) -> WantKey {
        want_of(&self.loaded.0, self.loaded.1)
    }

    /// Whether a conversion waits to be encoded or to be seen painted.
    pub(crate) fn busy(&self) -> bool {
        self.pending_encode || self.submitted.is_some()
    }

    /// Replace the loaded frame with `frame` (same size: the caller checked).
    /// The buffer it replaces comes back reunited with its permit, for the
    /// caller's bounded return queue (which it checked has room).
    pub(crate) fn load(&mut self, cx: &mut Cx, attach: u64, frame: UploadFrame) -> Result<UploadReturn, (UploadStub, Vec<u8>)> {
        let info = frame.info();
        let identity = (ShownFrame { attach, tag: frame.tag(), request: frame.request(), info }, frame.requested_at());
        let (buffer, stub) = frame.detach();
        let old = self.nv12.take_vec_u8(cx);
        self.nv12.put_back_vec_u8(cx, buffer, None);
        let old_stub = self.stub.replace(stub).expect("a surface holds its buffer's stub");
        self.loaded = identity;
        self.pending_encode = true;
        old_stub.reunite(old)
    }

    /// A new want of this surface's source: a loaded frame that does not
    /// answer it exactly is not encoded, and a recorded conversion of any
    /// other want is marked for withdrawal (done with a `Cx`, see
    /// [`Self::withdraw_superseded`]).
    pub(crate) fn supersede(&mut self, want: WantKey) {
        if self.loaded_want() != want {
            self.pending_encode = false;
        }
        if self.submitted.is_some_and(|(_, (frame, at))| want_of(&frame, at) != want) {
            self.withdraw = true;
        }
    }

    /// Withdraw a superseded recorded conversion. If it already painted
    /// cleanly, that old frame is what the target shows and is kept under
    /// its own identity; either way nothing stays submitted.
    pub(crate) fn withdraw_superseded(&mut self, cx: &mut Cx) {
        if !std::mem::take(&mut self.withdraw) {
            return;
        }
        let Some((after, frame)) = self.submitted.take() else { return };
        let pass = &cx.passes[self.pass.draw_pass_id()];
        if !pass.paint_dirty && pass.painted_serial > after {
            self.painted = Some(frame);
        }
        self.pass.withdraw(cx);
        let items = &mut cx.draw_lists[self.draw_list.id()].draw_items;
        items.clear();
        items.finish_recording();
    }

    /// The submitted conversion, if the host has painted it since: it is
    /// what the target shows from now on. Call before encoding again.
    pub(crate) fn poll(&mut self, cx: &Cx) -> Option<ShownFrame> {
        let (after, frame) = self.submitted?;
        let pass = &cx.passes[self.pass.draw_pass_id()];
        if pass.paint_dirty || pass.painted_serial <= after {
            return None;
        }
        self.submitted = None;
        self.painted = Some(frame);
        Some(frame.0)
    }

    /// Encode the conversion of the loaded frame, if one is due, as a child
    /// of the pass being drawn, or keep a conversion recorded earlier and not
    /// seen painted attached to this draw. Returns its pass for the
    /// renderer's producer-before-consumer order.
    ///
    /// A recorded conversion is a child of the draw list that attached it.
    /// Once that list is recorded again without it, the platform treats the
    /// pass as orphaned, clears its dirty flag and never paints it, so a
    /// conversion whose repaint was skipped or deferred would wait for its
    /// paint forever. Every draw therefore re-attaches the still-submitted
    /// pass, with its recording, loaded frame and submission floor
    /// unchanged; if the platform cleared it without a paint newer than that
    /// floor, it is marked dirty again. A pass that already painted cleanly
    /// is left alone: the tick polls it and publishes what it shows.
    pub(crate) fn encode(&mut self, cx: &mut Cx2d) -> Option<DrawPassId> {
        // A host that draws without ticking still never draws superseded work.
        self.withdraw_superseded(cx);
        if !self.pending_encode {
            let (after, _) = self.submitted?;
            let id = self.pass.draw_pass_id();
            let painted = !cx.passes[id].paint_dirty && cx.passes[id].painted_serial > after;
            if painted {
                return None;
            }
            cx.make_child_pass(&self.pass);
            cx.repaint_pass(id);
            return Some(id);
        }
        let (width, height) = (self.width as f64, self.height as f64);
        // One logical unit per physical pixel: the target is exactly the
        // picture's size whatever the window's DPI.
        self.pass.set_size(cx, dvec2(width, height));
        cx.make_child_pass(&self.pass);
        cx.begin_pass(&self.pass, Some(1.0));
        self.draw_list.begin_always(cx);
        let size = cx.current_pass_size();
        cx.begin_root_turtle(size, Layout::flow_overlay());
        self.draw.set_nv12(&self.nv12, self.width, self.height, self.loaded.0.info.color, None);
        self.draw.draw_abs(cx, Rect { pos: dvec2(0.0, 0.0), size });
        cx.end_pass_sized_turtle();
        self.draw_list.end(cx);
        cx.end_pass(&self.pass);
        self.pending_encode = false;
        self.submitted = Some((cx.repaint_id(), self.loaded));
        Some(self.pass.draw_pass_id())
    }

    /// Take the surface apart: every reference this crate holds to its
    /// textures goes (the draw's texture slots, the recorded draw items,
    /// the pass's colour attachment and links), the buffer comes back out
    /// of the texture reunited with its permit, and the conversion target
    /// is handed back. The target keeps its charge until nothing else holds
    /// it ([`Texture::readers`] is 1): a view or effect that still reads it
    /// lets go only when it binds again. Every teardown calls this (with
    /// room in the return queue) before the surface is dropped.
    pub(crate) fn extract(mut self, cx: &mut Cx) -> (Result<UploadReturn, (UploadStub, Vec<u8>)>, Texture) {
        self.draw.draw_vars.texture_slots = Default::default();
        self.pass.clear_color_textures(cx);
        self.pass.withdraw(cx);
        let items = &mut cx.draw_lists[self.draw_list.id()].draw_items;
        items.clear();
        items.finish_recording();
        let buffer = self.nv12.take_vec_u8(cx);
        let stub = self.stub.take().expect("a surface holds its buffer's stub");
        let target = self.target.clone();
        (stub.reunite(buffer), target)
    }
}
