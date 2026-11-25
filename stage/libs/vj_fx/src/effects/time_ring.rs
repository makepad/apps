//! THE TIME RING: the last few seconds of an effect's input picture, kept
//! on the GPU for documents that show the past (the slit-scan family:
//! each pixel shows the picture as it was some moments ago).
//!
//! One RGBA8 texture holds the frames as tiles, up to `RING_COLUMNS` across,
//! the newest written over the oldest. A frame is recorded every
//! 1/`RING_FPS` s of REAL time (never the document clock: SPD scales how
//! a pattern moves, not how far back the ring reaches). A tile is the
//! picture's own size up to `RING_TILE_PIXELS`; a bigger picture is
//! stored smaller with its aspect kept, so a ring never costs more than
//! that many pixels a frame (4 s at 640x360: 120 tiles, 7680x3600,
//! about 105 MiB).
//!
//! Cold start: a new document, a resize, a reset or a gap in the writes
//! longer than the ring forgets every frame (`held` = 0) without clearing
//! the texture. The shader reads only the
//! frames recorded since and shows the live picture until there is one,
//! so a reused texture never shows another document's pixels.

use makepad_widgets::*;
use super::shaders::DrawVjFxRingWrite;

/// Frames recorded a second of real time.
pub const RING_FPS: f64 = 30.0;
/// The most pixels one recorded frame keeps.
pub const RING_TILE_PIXELS: u64 = 640 * 360;
/// The most tiles across the texture.
pub const RING_COLUMNS: u32 = 12;
/// The longest side a texture may have (what D3D11 allows), so the columns
/// times a tile's width, and the rows times its height, must fit in it.
pub const RING_TEXTURE_SIDE: u32 = 16384;
/// Rows of tiles in the longest ring: 4 s is 120 frames, 12 across.
const RING_MAX_ROWS: u32 = 10;
/// The shortest and the longest ring a document may ask for, in seconds.
pub const RING_MIN_SECS: f32 = 0.5;
pub const RING_MAX_SECS: f32 = 4.0;
/// Frames a thumbnail's ring keeps (its budget is 24 frames of target).
pub const RING_THUMB_FRAMES: u32 = 16;

/// Frames a ring of `secs` seconds holds.
pub fn ring_frames_for(secs: f32) -> u32 {
    let secs = if secs.is_finite() { secs.clamp(RING_MIN_SECS, RING_MAX_SECS) } else { RING_MAX_SECS };
    (secs as f64 * RING_FPS).round() as u32
}

/// One recorded frame's size for a picture of `size` physical pixels.
pub fn ring_tile(size: (u32, u32)) -> (u32, u32) {
    let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
    let area = (RING_TILE_PIXELS as f64 / (w * h)).sqrt().min(1.0);
    // The area cap alone leaves a very wide or very tall picture with a
    // tile the texture cannot hold once they are laid out (12 across, up
    // to 10 down: a 4096x400 picture gives a 1536x150 tile and an
    // 18432-wide texture). Both sides shrink by the one factor that makes the
    // larger overshoot fit, so the aspect is kept. Scaling the capped tile
    // down to a side limit is the same as scaling the picture by the
    // smallest of the three factors, taken here in one step.
    let across = (RING_TEXTURE_SIDE / RING_COLUMNS) as f64 / w;
    let down = (RING_TEXTURE_SIDE / RING_MAX_ROWS) as f64 / h;
    let scale = area.min(across).min(down);
    // Rounded down, so the area never passes the cap (the nudge keeps an
    // exact third of 1920 at 640, not 639.99..).
    (((w * scale + 1e-6).floor() as u32).max(1), ((h * scale + 1e-6).floor() as u32).max(1))
}

/// (columns, rows) of tiles for `frames` frames, balanced: the rows are as
/// few as `RING_COLUMNS` allows and the columns as few as those rows allow,
/// so a short ring (a thumbnail's 16 frames: 8 x 2) holds no empty cells
/// beyond one partial row. 120 frames stay 12 x 10, 60 stay 12 x 5.
pub fn ring_grid(frames: u32) -> (u32, u32) {
    let frames = frames.max(1);
    let rows = frames.div_ceil(RING_COLUMNS);
    let cols = frames.div_ceil(rows);
    (cols, rows)
}

/// Bytes of the texture a ring of `frames` takes at a picture of `size`.
pub fn ring_bytes(frames: u32, size: (u32, u32)) -> u64 {
    let (tw, th) = ring_tile(size);
    let (cols, rows) = ring_grid(frames);
    tw as u64 * th as u64 * 4 * cols as u64 * rows as u64
}

/// The same, in frames of the picture's own size (8-bit RGBA), the unit
/// the live plan and the thumbnail budget charge in.
pub fn ring_target_frames(frames: u32, size: (u32, u32)) -> f32 {
    let picture = size.0.max(1) as f64 * size.1.max(1) as f64 * 4.0;
    (ring_bytes(frames, size) as f64 / picture) as f32
}

/// Where the ring is: which tile is newest, how many frames it holds,
/// and how far the real-time clock is towards the next one.
#[derive(Clone, Debug)]
pub struct RingState {
    /// Tiles the ring holds when full.
    pub frames: u32,
    tile: (u32, u32),
    grid: (u32, u32),
    head: u32,
    held: u32,
    clock: f64,
}

impl RingState {
    pub fn new(frames: u32) -> Self {
        let frames = frames.max(2);
        RingState { frames, tile: (1, 1), grid: ring_grid(frames), head: 0, held: 0, clock: 0.0 }
    }

    /// Fit the tiles to a picture of `size`; a new tile size forgets every
    /// frame (the texture is reallocated). True when it changed.
    pub fn fit(&mut self, size: (u32, u32)) -> bool {
        let tile = ring_tile(size);
        if tile == self.tile {
            return false;
        }
        self.tile = tile;
        self.reset();
        true
    }

    /// Forget every frame (the texture keeps its pixels; nothing reads them).
    pub fn reset(&mut self) {
        self.head = 0;
        self.held = 0;
        self.clock = 0.0;
    }

    /// Real seconds since the last call (pause or not: the picture under
    /// the effect keeps playing).
    pub fn advance(&mut self, dt: f64) {
        if dt.is_finite() && dt > 0.0 {
            self.clock += dt;
        }
    }

    /// Whether a frame is due now, and the tile it goes into (the state
    /// moves to it). The first frame is due at once; then one every
    /// 1/`RING_FPS` s. At most one a call: a display slower than that
    /// writes one a frame and drops what it owes beyond one period, so it
    /// never runs a catch-up burst.
    pub fn take_due(&mut self) -> Option<u32> {
        let period = 1.0 / RING_FPS;
        // A render gap: the live renderer ticks every session's clock but
        // draws only the sessions that are shown, so a hidden channel's
        // clock runs on while nothing is written. Once it has run the
        // whole ring's span, every frame held is older than the ring can
        // reach, and showing them would put the picture from before the
        // gap on screen: start cold instead. A write leaves the clock
        // under one period (below), so only a step about as long as the
        // whole ring gets here: a gap, never a display that is merely slow.
        if self.held > 0 && self.clock >= self.frames as f64 * period {
            self.reset();
        }
        if self.held == 0 {
            self.clock = 0.0;
            self.head = 0;
            self.held = 1;
            return Some(0);
        }
        // A hair of slack: two 1/60 steps must make one 1/30 period.
        if self.clock < period - 1e-9 {
            return None;
        }
        self.clock = (self.clock - period).min(period * 0.999);
        self.head = (self.head + 1) % self.frames;
        self.held = (self.held + 1).min(self.frames);
        Some(self.head)
    }

    /// Frames recorded since the last reset (at most `frames`).
    pub fn held(&self) -> u32 {
        self.held
    }

    /// (x, y, width, height) in texture pixels of tile `index`.
    pub fn tile_rect(&self, index: u32) -> (u32, u32, u32, u32) {
        let (cols, _) = self.grid;
        let (tw, th) = self.tile;
        ((index % cols) * tw, (index / cols) * th, tw, th)
    }

    /// The texture's size in pixels.
    pub fn atlas_size(&self) -> (u32, u32) {
        (self.grid.0 * self.tile.0, self.grid.1 * self.tile.1)
    }

    /// The shader's view: `ring_pos` = (newest tile, frames held, tiles
    /// when full, how far the clock is into the next frame 0..1) and
    /// `ring_grid` = (columns, rows, tile width, tile height).
    pub fn uniforms(&self) -> ([f32; 4], [f32; 4]) {
        let phase = (self.clock * RING_FPS).clamp(0.0, 0.999) as f32;
        (
            [self.head as f32, self.held as f32, self.frames as f32, phase],
            [self.grid.0 as f32, self.grid.1 as f32, self.tile.0 as f32, self.tile.1 as f32],
        )
    }
}

/// The ring on the GPU: its texture, and the pass that writes one tile.
pub struct TimeRing {
    pub state: RingState,
    pass: DrawPass,
    list: DrawList,
    texture: Texture,
    /// The picture size the tiles were fitted to.
    size: (u32, u32),
}

impl TimeRing {
    pub fn new(cx: &mut Cx, frames: u32) -> Self {
        let texture = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 { size: TextureSize::Auto, initial: true });
        let pass = DrawPass::new_with_name(cx, "time ring");
        // Keep what the other tiles hold: only the texture's first use
        // clears it (a new size reallocates it, and `fit` forgets then).
        pass.set_color_texture(cx, &texture, DrawPassClearColor::InitWith(vec4(0.0, 0.0, 0.0, 1.0)));
        TimeRing { state: RingState::new(frames), pass, list: DrawList::new(cx), texture, size: (0, 0) }
    }

    pub fn frames(&self) -> u32 {
        self.state.frames
    }

    /// Fit the tiles to the picture the effect draws at (physical pixels).
    pub fn fit(&mut self, size: (u32, u32)) {
        if self.size != size {
            self.size = size;
            self.state.fit(size);
        }
    }

    pub fn reset(&mut self) {
        self.state.reset();
    }

    pub fn advance(&mut self, dt: f64) {
        self.state.advance(dt);
    }

    /// Bytes the texture takes at the fitted size.
    pub fn bytes(&self) -> u64 {
        let (w, h) = self.state.atlas_size();
        w as u64 * h as u64 * 4
    }

    /// Write `source` into the next tile if a frame is due: one pass,
    /// a child of the pass being drawn. Its parent is set by the caller
    /// to the pass that samples the ring. `None` when nothing was due.
    pub fn record(&mut self, cx: &mut Cx2d, draw: &mut DrawVjFxRingWrite, source: &Texture) -> Option<DrawPassId> {
        let index = self.state.take_due()?;
        let (x, y, w, h) = self.state.tile_rect(index);
        let (aw, ah) = self.state.atlas_size();
        let size = dvec2(aw as f64, ah as f64);
        cx.make_child_pass(&self.pass);
        cx.begin_pass(&self.pass, Some(1.0));
        self.pass.set_size(cx, size);
        self.list.begin_always(cx);
        let pass_size = cx.current_pass_size();
        cx.begin_root_turtle(pass_size, Layout::flow_overlay());
        draw.draw_vars.set_texture(0, source);
        // The quad bounds the tile (D3D11 has no scissor here).
        draw.draw_abs(cx, Rect { pos: dvec2(x as f64, y as f64), size: dvec2(w as f64, h as f64) });
        cx.end_pass_sized_turtle();
        self.list.end(cx);
        cx.end_pass(&self.pass);
        Some(self.pass.draw_pass_id())
    }

    /// Stop painting the tile write until the next `record` (a suspended
    /// view): the pass leaves the paint tree and its draw list lets go of
    /// the last picture it wrote, so no producer's texture is kept.
    pub fn withdraw(&mut self, cx: &mut Cx) {
        self.pass.withdraw(cx);
        let items = &mut cx.draw_lists[self.list.id()].draw_items;
        items.clear();
        items.finish_recording();
    }

    /// Attach the last recorded write again, unchanged (the live retry:
    /// the same tile is written again, nothing advances).
    pub fn reattach(&self, cx: &mut Cx2d) -> DrawPassId {
        cx.make_child_pass(&self.pass);
        self.pass.draw_pass_id()
    }

    /// Bind the texture (to a shader's `ring_tex` slot, by name) and the
    /// two uniforms; a shader that declares neither is left as it was.
    pub fn bind(&self, cx: &Cx, vars: &mut DrawVars) {
        if let Some(sid) = vars.draw_shader_id {
            let textures = &cx.draw_shaders[sid.index].mapping.textures;
            if let Some(i) = textures.iter().position(|t| t.id == live_id!(ring_tex)) {
                vars.set_texture(i, &self.texture);
            }
        }
        let (pos, grid) = self.state.uniforms();
        vars.set_uniform(cx, live_id!(ring_pos), &pos);
        vars.set_uniform(cx, live_id!(ring_grid), &grid);
    }

    /// Empty the `ring_tex` slot `bind` filled, found by name on the
    /// shader `vars` has now: the draw call's slot holds its own clone of
    /// the texture, which would keep a dropped ring (about 105 MiB at 4 s)
    /// alive. A shader without that slot is left as it was.
    pub fn unbind(cx: &Cx, vars: &mut DrawVars) {
        if let Some(sid) = vars.draw_shader_id {
            let textures = &cx.draw_shaders[sid.index].mapping.textures;
            if let Some(i) = textures.iter().position(|t| t.id == live_id!(ring_tex)) {
                vars.empty_texture(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_holds_thirty_frames_a_second_within_its_limits() {
        assert_eq!(ring_frames_for(4.0), 120);
        assert_eq!(ring_frames_for(2.0), 60);
        assert_eq!(ring_frames_for(0.1), 15);
        assert_eq!(ring_frames_for(10.0), 120);
        assert_eq!(ring_frames_for(f32::NAN), 120);
    }

    #[test]
    fn a_tile_is_the_picture_up_to_640x360_with_its_aspect_kept() {
        assert_eq!(ring_tile((640, 360)), (640, 360));
        assert_eq!(ring_tile((320, 180)), (320, 180));
        assert_eq!(ring_tile((360, 640)), (360, 640));
        assert_eq!(ring_tile((1280, 720)), (640, 360));
        assert_eq!(ring_tile((1920, 1080)), (640, 360));
        assert_eq!(ring_tile((1080, 1920)), (360, 640));
        let (w, h) = ring_tile((2560, 1080));
        assert!((w as u64 * h as u64) <= RING_TILE_PIXELS, "{w}x{h}");
        assert!(((w as f64 / h as f64) - 2560.0 / 1080.0).abs() < 0.02, "{w}x{h}");
        assert_eq!(ring_tile((0, 0)), (1, 1));
        // A wide strip is shrunk further for the texture's side, its aspect kept.
        let (w, h) = ring_tile((4096, 400));
        assert!((w as u64 * h as u64) <= RING_TILE_PIXELS, "{w}x{h}");
        assert!(((w as f64 / h as f64) - 4096.0 / 400.0).abs() < 0.05, "{w}x{h}");
    }

    #[test]
    fn four_seconds_is_twelve_by_ten_tiles_inside_the_texture_limit() {
        assert_eq!(ring_grid(120), (12, 10));
        assert_eq!(ring_grid(16), (8, 2));
        assert_eq!(ring_grid(5), (5, 1));
        for size in [
            (640, 360), (360, 640), (1920, 1080), (1080, 1920), (2560, 1080), (192, 120),
            (4096, 400), (400, 4096), (16384, 64), (64, 16384),
        ] {
            let mut ring = RingState::new(120);
            ring.fit(size);
            let (w, h) = ring.atlas_size();
            assert!(w <= 16384 && h <= 16384, "{size:?}: {w}x{h}");
        }
    }

    #[test]
    fn the_charge_is_the_tiles_in_frames_of_the_picture() {
        assert_eq!(ring_bytes(120, (640, 360)), 640 * 360 * 4 * 120);
        assert_eq!(ring_target_frames(120, (640, 360)), 120.0);
        assert_eq!(ring_target_frames(120, (1280, 720)), 30.0);
        // 16 tiles in an 8 x 2 grid.
        assert_eq!(ring_target_frames(16, (192, 120)), 16.0);
    }

    #[test]
    fn the_first_frame_is_recorded_at_once_then_one_every_thirtieth_of_a_second() {
        let mut ring = RingState::new(120);
        ring.fit((640, 360));
        assert_eq!(ring.take_due(), Some(0));
        assert_eq!(ring.take_due(), None);
        ring.advance(0.02);
        assert_eq!(ring.take_due(), None);
        ring.advance(0.02);
        assert_eq!(ring.take_due(), Some(1));
        assert_eq!(ring.held(), 2);
    }

    #[test]
    fn four_seconds_at_sixty_frames_fill_the_ring_and_wrap() {
        let mut ring = RingState::new(120);
        ring.fit((640, 360));
        let mut writes = 0;
        for _ in 0..(60 * 5) {
            if ring.take_due().is_some() {
                writes += 1;
            }
            ring.advance(1.0 / 60.0);
        }
        assert!((149..=151).contains(&writes), "{writes}");
        assert_eq!(ring.held(), 120);
        let (pos, _) = ring.uniforms();
        assert_eq!(pos[0], ((writes - 1) % 120) as f32);
    }

    #[test]
    fn a_slow_display_writes_one_frame_a_call_and_never_catches_up() {
        let mut ring = RingState::new(120);
        ring.fit((640, 360));
        ring.take_due();
        ring.advance(0.25);
        assert!(ring.take_due().is_some());
        assert_eq!(ring.take_due(), None, "one frame a call");
        ring.advance(0.001);
        assert!(ring.take_due().is_some(), "what is owed up to one period keeps the next frame due");
        ring.advance(0.001);
        assert_eq!(ring.take_due(), None, "nothing beyond one period is owed");
    }

    #[test]
    fn a_gap_longer_than_the_ring_starts_it_cold() {
        let mut ring = RingState::new(120);
        ring.fit((640, 360));
        while ring.held() < 10 {
            ring.take_due();
            ring.advance(0.04);
        }
        // More than 120 frames at 30 a second with no write: a hidden channel.
        ring.advance(4.1);
        assert_eq!(ring.take_due(), Some(0));
        assert_eq!(ring.held(), 1);
    }

    #[test]
    fn a_slow_display_never_starts_the_ring_cold() {
        let mut ring = RingState::new(120);
        ring.fit((640, 360));
        ring.take_due();
        for call in 0..200u32 {
            ring.advance(0.25);
            assert!(ring.take_due().is_some(), "call {call}");
            assert_eq!(ring.held(), (call + 2).min(120), "call {call}");
        }
    }

    #[test]
    fn a_step_that_is_not_a_finite_positive_time_is_ignored() {
        let mut ring = RingState::new(120);
        ring.fit((640, 360));
        assert_eq!(ring.take_due(), Some(0));
        ring.advance(0.02);
        let before = ring.uniforms();
        for dt in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.5, -1e-9] {
            ring.advance(dt);
        }
        assert_eq!(ring.uniforms(), before);
        assert_eq!(ring.take_due(), None);
        assert_eq!(ring.held(), 1);
        ring.advance(0.02);
        assert_eq!(ring.take_due(), Some(1), "the next frame is due when it was");
    }

    /// The view's ledger charge (`TimeRing::bytes`, the fitted texture) and
    /// the plan's (`ring_bytes`) are the same number.
    #[test]
    fn the_fitted_texture_is_the_planned_charge() {
        for (frames, size) in [(120, (640, 360)), (120, (1920, 1080)), (16, (192, 120)), (120, (1080, 1920))] {
            let mut ring = RingState::new(frames);
            ring.fit(size);
            let (w, h) = ring.atlas_size();
            assert_eq!(w as u64 * h as u64 * 4, ring_bytes(frames, size), "{frames} frames at {size:?}");
        }
    }

    #[test]
    fn a_reset_or_a_new_size_forgets_every_frame() {
        let mut ring = RingState::new(120);
        assert!(ring.fit((640, 360)));
        for _ in 0..10 {
            ring.take_due();
            ring.advance(0.04);
        }
        assert!(ring.held() > 5);
        assert!(!ring.fit((640, 360)), "the same size keeps the frames");
        assert!(ring.held() > 5);
        assert!(ring.fit((320, 180)));
        assert_eq!(ring.held(), 0);
        ring.take_due();
        ring.reset();
        assert_eq!(ring.held(), 0);
        assert_eq!(ring.take_due(), Some(0));
    }

    #[test]
    fn the_tiles_run_along_the_rows() {
        let mut ring = RingState::new(120);
        ring.fit((640, 360));
        assert_eq!(ring.tile_rect(0), (0, 0, 640, 360));
        assert_eq!(ring.tile_rect(13), (640, 360, 640, 360));
        assert_eq!(ring.atlas_size(), (7680, 3600));
        let (pos, grid) = ring.uniforms();
        assert_eq!(grid, [12.0, 10.0, 640.0, 360.0]);
        assert_eq!(pos[1], 0.0);
        assert_eq!(pos[2], 120.0);
        assert!((0.0..1.0).contains(&pos[3]));
    }
}
