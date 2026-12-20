    use super::*;
    use fab::fab_sdf_tiles::draw::TileLight;
    use fab::viewport::print::{draw_print, DrawFabFarAux, DrawFabHeadAux, DrawFabPathAux, FarTiers, PrintFrame, PrintPalette};
    use makepad_widgets::makepad_platform::makepad_hal::{backend_id, open_flags, Hal, OpenReq};
    // the draw rectangle, not the machine's bed (`super`'s `Rect`)
    use makepad_widgets::Rect;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// The far picture's device pixels, and how many times as fine the whole one is.
    const FAR: (usize, usize) = (40, 30);
    const FINE: usize = 9;
    /// The patch: `LINES` lines along x, each `LINE_MM` long in 1 mm moves (a bead each line): one
    /// run long enough to draw far (`FarTiers` draws a shorter far range near), its middle in view.
    const LINES: usize = 480;
    const LINE_MM: usize = 14;
    const LINE_W: f32 = 0.42;
    const LINE_H: f32 = 0.2;
    /// A pixel of the composite that no bead covers.
    const UNDRAWN: [u8; 3] = [255, 0, 255];
    /// How far the far picture's mean may lie from the whole one's, in 8-bit levels.
    const BAR: f64 = 1.5;

    struct Case {
        name: &'static str,
        /// The lines' spacing over their width.
        spacing: f32,
        /// Toward the sun, in Fab's Z-up frame.
        sun: [f32; 3],
        /// The sun's and the sky's light.
        light: (f32, f32),
        /// The shader maps its light itself (the legacy lane), else the composite's curve does
        /// (the HDR lane; here the identity).
        mapped: bool,
        /// How far its far picture's mean may lie from the whole one's, in 8-bit levels.
        bar: f64,
    }

    const CASES: [Case; 3] = [
        // step 2b: the far tier on the desktop, lines at their nominal spacing
        Case { name: "A: lines a width apart, lit from the eye's side", spacing: 1.0, sun: [0.0, -0.5, 0.866], light: (0.72, 0.28), mapped: true, bar: BAR },
        // F1: each skin bead creases against the line beside it, here a slicer's spacing
        Case { name: "B: lines a slicer's spacing apart", spacing: 0.898, sun: [0.0, -0.5, 0.866], light: (0.72, 0.28), mapped: true, bar: BAR },
        // the linear-light far: on the HDR lane a far bead's taps average in linear light
        Case { name: "D: the HDR lane under a hard light", spacing: 0.898, sun: [0.0, 0.6, 0.8], light: (0.9, 0.04), mapped: false, bar: BAR },
    ];

    /// The patch's lines, `spacing` widths apart, sliced to beads as a top skin.
    fn patch(spacing: f32) -> Arc<PrintPreview> {
        let mut moves = Vec::new();
        let mut t = 0.0;
        for line in 0..LINES {
            let y = 50.0 + line as f32 * spacing * LINE_W;
            for k in 0..LINE_MM {
                let x = 142.0 + k as f32;
                moves.push(MoveRecord { kind: MoveKind::Extrude, role: Role::TopSurface, width: LINE_W, height: LINE_H, e: 0.04, p0: [x, y, LINE_H], p1: [x + 1.0, y, LINE_H], layer: 0, z_layer: LINE_H, t_start: t, t_end: t + 0.02, filament: 1, ..Default::default() });
                t += 0.02;
            }
        }
        build_preview(&moves, &Default::default(), vec![[0.62, 0.62, 0.62, 1.0]], &Machine::dual_nozzle_350(), &Default::default())
    }

    /// The camera across the patch of `spacing`: parallel, 40 degrees up, at 2 pixels a mm.
    fn camera(spacing: f32) -> fab::Camera {
        let target = vec3(0.149, (50.0 + (LINES - 1) as f32 * spacing * LINE_W * 0.5) * 0.001, 0.0001);
        let (c, s) = (40f32.to_radians().cos(), 40f32.to_radians().sin());
        fab::Camera { eye: target + vec3(0.0, -c, s) * 0.2, target, up: vec3(0.0, 0.0, 1.0), ortho: true, ortho_height: FAR.1 as f32 * 0.0005, near: 0.001, far: 1.0, ..Default::default() }
    }

    /// One picture of a case: its aux pass and what draws into it.
    struct Target {
        pass: DrawPass,
        list: DrawList,
        aux: Texture,
        _depth: Texture,
        size: (usize, usize),
        tiers: FarTiers,
        palette: PrintPalette,
        path: Box<DrawFabPathAux>,
        far: Box<DrawFabFarAux>,
        head: Box<DrawFabHeadAux>,
        /// The far ranges the tiers drew (`FarTiers::flips`).
        far_ranges: usize,
    }

    impl Target {
        fn new(cx: &mut Cx, size: (usize, usize)) -> Target {
            let aux = Texture::new_with_format(cx, TextureFormat::RenderRGBAf32 { size: TextureSize::Auto, initial: true });
            let depth = Texture::new_with_format(cx, TextureFormat::DepthD32 { size: TextureSize::Auto, initial: true });
            let pass = DrawPass::new_with_name(cx, "far tier test");
            pass.set_color_texture(cx, &aux, DrawPassClearColor::ClearWith(vec4(0.0, 0.0, 0.0, 0.0)));
            pass.set_depth_texture(cx, &depth, DrawPassClearDepth::ClearWith(1.0));
            // the camera set in each paint, not a 2D pass's own
            pass.set_keep_camera_matrix(cx, true);
            let (path, far, head) = cx.with_vm(|vm| (Box::new(DrawFabPathAux::script_new_with_default(vm)), Box::new(DrawFabFarAux::script_new_with_default(vm)), Box::new(DrawFabHeadAux::script_new_with_default(vm))));
            Target { pass, list: DrawList::new(cx), aux, _depth: depth, size, tiers: FarTiers::default(), palette: PrintPalette::default(), path, far, head, far_ranges: 0 }
        }

        fn ready(&mut self, cx: &mut Cx) -> bool {
            self.path.draw_vars.ensure_compiled(cx);
            self.far.draw_vars.ensure_compiled(cx);
            [self.path.draw_vars.draw_shader_id, self.far.draw_vars.draw_shader_id].iter().all(|id| id.is_some_and(|id| cx.draw_shader_ready(id, true)))
        }

        /// The print into the aux pass, as the viewport draws it: in its tiers or `exact`.
        fn paint(&mut self, cx: &mut Cx2d, frame: &PrintFrame, light: &TileLight, camera: &fab::Camera, exact: bool) {
            let size = dvec2(self.size.0 as f64, self.size.1 as f64);
            let (view, projection) = (camera.view(), camera.projection((size.x / size.y) as f32));
            cx.make_child_pass(&self.pass);
            cx.begin_pass(&self.pass, Some(1.0));
            self.pass.set_size(cx, size);
            self.pass.set_camera(cx.cx, view, projection);
            self.list.begin_always(cx);
            cx.begin_root_turtle(size, Layout::flow_overlay());
            {
                let cx3d = &mut Cx3d::new(cx.cx);
                cx3d.begin_scene_3d(SceneState3D { time: 0.0, camera_pos: camera.eye, view, projection, viewport_rect: Rect { pos: dvec2(0.0, 0.0), size } });
                let previous = cx3d.set_scene_world_transform_3d(Mat4f::identity());
                draw_print(cx3d, frame, &mut self.palette, light, (&view, &projection), (&mut self.path, &mut self.far, &mut self.tiers, exact), &mut self.head);
                if let Some((_, _, ranges)) = self.tiers.flips() {
                    self.far_ranges = ranges[1];
                }
                if let Some(previous) = previous {
                    let _ = cx3d.set_scene_world_transform_3d(previous);
                }
                cx3d.end_scene_3d();
            }
            cx.end_pass_sized_turtle();
            self.list.end(cx);
            cx.end_pass(&self.pass);
        }
    }

    struct Drawn {
        frame: PrintFrame,
        light: TileLight,
        camera: fab::Camera,
        far: Target,
        whole: Target,
    }

    /// Where a case's whole picture and its far one sit in the window (device pixels).
    fn places(i: usize) -> [(usize, usize); 2] {
        let (x, y) = ((i % 3) * (FAR.0 * (FINE + 1) + 16), (i / 3) * (FAR.1 * FINE + 8));
        [(x, y), (x + FAR.0 * FINE + 8, y)]
    }
    const WINDOW: (usize, usize) = (3 * (FAR.0 * (FINE + 1) + 16), 2 * (FAR.1 * FINE + 8));

    #[test]
    fn far_skins_read_as_their_beads_drawn_whole() {
        std::env::set_var("MAKEPAD_HAL_BACKEND", "offscreen");
        let _gpu = crate::live_slice::HUB_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let _cx = crate::cx_owned();
        let mut previews: Vec<(f32, Arc<PrintPreview>)> = Vec::new();
        for c in &CASES {
            if !previews.iter().any(|(s, _)| *s == c.spacing) {
                previews.push((c.spacing, patch(c.spacing)));
            }
        }
        let done = Rc::new(Cell::new(false));
        let done_in_draw = done.clone();
        let frames = Rc::new(Cell::new((0u32, 0u32)));
        let frames_in_draw = frames.clone();
        // per case, the far ranges its far picture drew
        let far_drawn = Rc::new(RefCell::new(Vec::new()));
        let far_drawn_in_draw = far_drawn.clone();
        let mut state: Option<(WindowHandle, DrawPass, DrawList2d, DrawQuad, Vec<Drawn>, u32)> = None;
        let cx = Rc::new(RefCell::new(Cx::new(Box::new(move |cx, event| {
            if matches!(event, Event::Startup) {
                let show = cx.with_vm(|vm| {
                    makepad_widgets::script_mod(vm);
                    fab::script_mod(vm);
                    // the aux G-buffer's bead colour as it is (`aux_pixel`): what the composite
                    // puts on the display, its curve the identity; no bead: magenta
                    let show = vm.eval(script! {
                        use mod.pod.*
                        use mod.math.*
                        use mod.shader.*
                        use mod.draw.*
                        DrawQuad{
                            aux: texture_2d(float)
                            pixel: fn() {
                                let g = self.aux.sample_nearest(self.pos)
                                if g.y > -1.5 {
                                    return vec4(1.0, 0.0, 1.0, 1.0)
                                }
                                let v = 0.0 - 2.0 - g.y
                                let r = floor(v / 4096.0)
                                let s = floor(g.z / 4096.0)
                                let e = vec3(r, v - r * 4096.0, g.z - s * 4096.0) * (4.0 / 4095.0)
                                let c = e * e / (1.0 + 15.0 * s)
                                return vec4(c.x, c.y, c.z, 1.0)
                            }
                        }
                    });
                    DrawQuad::script_from_value(vm, show)
                });
                let mut window = WindowHandle::new(cx);
                window.configure_window(cx, dvec2(WINDOW.0 as f64, WINDOW.1 as f64), dvec2(0.0, 0.0), false, "Far tier test".into());
                let window_pass = DrawPass::new(cx);
                window.set_pass(cx, &window_pass);
                window_pass.set_window_clear_color(cx, vec4(1.0, 0.0, 1.0, 1.0));
                let drawn = CASES.iter().map(|c| {
                    let pv = previews.iter().find(|(s, _)| *s == c.spacing).expect("a patch of the case's spacing").1.clone();
                    let mut app = fab::AppState::default();
                    app.print.set_preview(pv);
                    fab::print::apply(&mut app.print, &PrintAction::Preview(true));
                    let frame = PrintFrame::of(&app, None).expect("the slice view draws");
                    let s = c.sun;
                    let n = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
                    // the renderer's frame is Y up
                    let light = TileLight { dir: [s[0] / n, s[2] / n, -s[1] / n], color: [c.light.0; 3], sky: [c.light.1; 3], ground: [c.light.1; 3], up: [0.0, 1.0, 0.0], display: c.mapped, ..TileLight::default() };
                    Drawn { frame, light, camera: camera(c.spacing), far: Target::new(cx, FAR), whole: Target::new(cx, (FAR.0 * FINE, FAR.1 * FINE)) }
                }).collect();
                state = Some((window, window_pass, DrawList2d::new(cx), show, drawn, 0));
                cx.redraw_all();
            }
            if matches!(event, Event::NextFrame(_)) {
                cx.redraw_all();
            }
            if let Event::Draw(event) = event {
                let (_, window_pass, list, show, drawn, ready_frames) = state.as_mut().unwrap();
                // every pipeline in: a draw whose pipeline still builds is left out of its frame
                show.draw_vars.ensure_compiled(cx);
                let ready = drawn.iter_mut().all(|d| d.far.ready(cx) && d.whole.ready(cx)) && show.draw_vars.draw_shader_id.is_some_and(|id| cx.draw_shader_ready(id, true)) && cx.pipelines_pending() == 0;
                let mut draw = CxDraw::new(cx, event);
                let mut cx = Cx2d::new(&mut draw);
                cx.begin_pass(window_pass, None);
                list.begin_always(&mut cx);
                cx.begin_root_turtle(dvec2(WINDOW.0 as f64, WINDOW.1 as f64), Layout::flow_overlay());
                for d in drawn.iter_mut() {
                    d.far.paint(&mut cx, &d.frame, &d.light, &d.camera, false);
                    d.whole.paint(&mut cx, &d.frame, &d.light, &d.camera, true);
                }
                let dpi = cx.current_dpi_factor();
                for (i, d) in drawn.iter().enumerate() {
                    for (t, at) in [&d.whole, &d.far].into_iter().zip(places(i)) {
                        show.draw_vars.set_texture(0, &t.aux);
                        show.new_draw_call(&mut cx);
                        show.draw_abs(&mut cx, Rect { pos: dvec2(at.0 as f64 / dpi, at.1 as f64 / dpi), size: dvec2(t.size.0 as f64 / dpi, t.size.1 as f64 / dpi) });
                    }
                }
                cx.end_pass_sized_turtle();
                list.end(&mut cx);
                cx.end_pass(window_pass);
                *ready_frames = if ready { *ready_frames + 1 } else { 0 };
                done_in_draw.set(*ready_frames >= 3);
                frames_in_draw.set((frames_in_draw.get().0 + 1, *ready_frames));
                *far_drawn_in_draw.borrow_mut() = drawn.iter().map(|d| d.far.far_ranges).collect();
                if !done_in_draw.get() {
                    let _ = cx.new_next_frame();
                }
            }
        }))));
        cx.borrow_mut().init_cx_os();
        let (w, rgba) = capture(&cx, &done, &frames);
        let px = |x: usize, y: usize| -> [u8; 3] {
            let o = (y * w + x) * 4;
            [rgba[o], rgba[o + 1], rgba[o + 2]]
        };
        let decode = |b: u8| (b as f64 / 255.0).powf(2.2);
        let encode = |v: f64| v.powf(1.0 / 2.2) * 255.0;
        let far_drawn = far_drawn.borrow().clone();
        for (i, case) in CASES.iter().enumerate() {
            assert!(far_drawn[i] > 0, "{}: the patch's run draws far", case.name);
            let [(wx, wy), (fx, fy)] = places(i);
            // the patch in the far picture, three pixels in from its edges
            let (mut lo, mut hi) = ((FAR.0, FAR.1), (0, 0));
            for y in 0..FAR.1 {
                for x in 0..FAR.0 {
                    if px(fx + x, fy + y) != UNDRAWN {
                        lo = (lo.0.min(x), lo.1.min(y));
                        hi = (hi.0.max(x), hi.1.max(y));
                    }
                }
            }
            let (mut n, mut far_sum, mut whole_sum) = (0usize, 0.0, 0.0);
            for y in lo.1 + 3..hi.1.saturating_sub(2) {
                for x in lo.0 + 3..hi.0.saturating_sub(2) {
                    let far = px(fx + x, fy + y);
                    let block: Vec<[u8; 3]> = (0..FINE * FINE).map(|k| px(wx + x * FINE + k % FINE, wy + y * FINE + k / FINE)).collect();
                    if far == UNDRAWN || block.contains(&UNDRAWN) {
                        continue;
                    }
                    // the patch is grey: its green stands for all three
                    far_sum += far[1] as f64;
                    whole_sum += encode(block.iter().map(|p| decode(p[1])).sum::<f64>() / block.len() as f64);
                    n += 1;
                }
            }
            assert!(n > 100, "{}: {n} pixels of the patch compared", case.name);
            let (far, whole) = (far_sum / n as f64, whole_sum / n as f64);
            println!("far tier: {}: {n} pixels, far {far:.1}, whole {whole:.1} (8-bit), far - whole {:+.2} levels", case.name, far - whole);
            assert!((far - whole).abs() <= case.bar, "{}: the far beads read {:+.2} levels from the beads drawn whole (bar {})", case.name, far - whole, case.bar);
        }
    }

    #[test]
    fn four_virtual_cameras_reuse_their_pictures() {
        use fab::ui::camera::{CameraTurns, FabPrinterCamera, VirtualView};
        std::env::set_var("MAKEPAD_HAL_BACKEND", "offscreen");
        let preview = slice_bench::with_demo_slice(|sliced, _| sliced.preview.clone());
        let _gpu = crate::live_slice::HUB_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let _cx = crate::cx_owned();
        let machine = Machine::dual_nozzle_350();
        let plate = fab::PlateInfo { bed_min: machine.bed.min, bed_max: machine.bed.max, max_height: machine.max_height, ..Default::default() };

        // Pick two instants *inside* an extrusion in the final third, and the next bead start.
        let (first, within, next) = {
            let mut late = preview.beads.each_in_time().skip_while(|b| (bead::t0(b) as f64) < preview.total * 0.7).peekable();
            loop {
                let b = late.next().expect("the demo has late extrusions");
                let start = bead::t0(b) as f64;
                let next = bead::t0(late.peek().expect("another bead follows")) as f64;
                let length = next.min(bead::t1(b) as f64) - start;
                if length > 0.0 { break (start + length * 0.25, start + length * 0.75, next) }
            }
        };
        let mut times = [first, preview.total * 0.8, preview.total * 0.85, preview.total * 0.9];
        let starts = [next, times[1], times[2], times[3]].map(|mut after| {
            let mut beads = preview.beads.each_in_time().map(|b| bead::t0(b) as f64);
            std::array::from_fn::<_, 6, _>(|_| {
                after = beads.find(|&t| t > after).expect("the demo has six more distinct bead starts");
                after
            })
        });
        let done = Rc::new(Cell::new(false));
        let frames = Rc::new(Cell::new((0, 0)));
        let (finished, drawn) = (done.clone(), frames.clone());
        let mut state: Option<(WindowHandle, DrawPass, DrawList2d, [(FabPrinterCamera, VirtualView); 4])> = None;
        let mut viewport: Option<Target> = None;
        let mut turns = CameraTurns::default();
        let mut phase = 0;
        let mut step = 0;
        let mut recorded_at = [0; 4];
        let mut refused_in_a_row = 0;
        let size = dvec2(640.0, 360.0);
        let cx = Rc::new(RefCell::new(Cx::new(Box::new(move |cx, event| {
            if matches!(event, Event::Startup) {
                cx.with_vm(|vm| { makepad_widgets::script_mod(vm); fab::script_mod(vm); });
                let mut window = WindowHandle::new(cx);
                window.configure_window(cx, size, dvec2(0.0, 0.0), false, "Printer cameras".into());
                let pass = DrawPass::new(cx);
                window.set_pass(cx, &pass);
                let cameras = std::array::from_fn(|_| {
                    let camera = cx.with_vm(|vm| FabPrinterCamera::script_new_with_default(vm));
                    let view = VirtualView::new(cx, vec4(0.06, 0.07, 0.08, 1.0));
                    view.pass().set_gpu_timing_enabled(cx, true);
                    (camera, view)
                });
                state = Some((window, pass, DrawList2d::new(cx), cameras));
                cx.redraw_all();
            }
            if matches!(event, Event::NextFrame(_)) { cx.redraw_all(); }
            if let Event::Draw(event) = event {
                let (_, pass, list, cameras) = state.as_mut().unwrap();
                // Shader compilation or a GPU upload can request a repaint independently of
                // the widget. Measure the cached frame once all four first pictures are complete.
                let steady = matches!(phase, 1 | 4 | 6) && cameras.iter().zip(recorded_at)
                    .all(|((_, v), since)| v.pass().painted_whole_since(cx, since));
                if phase == 2 { times[0] = within; }
                if phase == 3 { times[0] = next; }
                if phase == 5 { times = starts.map(|s| s[0]); }
                if phase == 7 {
                    times = starts.map(|s| s[1]);
                    times[0] = starts[0][1 + step];
                }
                let before = cameras.each_ref().map(|(_, v)| v.recordings());
                let dirty_before = cameras.each_ref().map(|(_, v)| cx.passes[v.pass().draw_pass_id()].paint_dirty);
                let mut draw = CxDraw::new(cx, event);
                let mut cx = Cx2d::new(&mut draw);
                cx.begin_pass(pass, None);
                list.begin_always(&mut cx);
                cx.begin_root_turtle(size, Layout::flow_overlay());
                if phase == 4 {
                    // Let the viewport's first-use uploads and pipelines settle before the burst.
                    cx.make_child_pass(&viewport.as_ref().unwrap().pass);
                }
                let start = std::time::Instant::now();
                for (i, (host, view)) in cameras.iter_mut().enumerate() {
                    let card = size * 0.5;
                    let rect = Rect { pos: dvec2((i % 2) as f64 * card.x, (i / 2) as f64 * card.y), size: card };
                    assert!(view.draw(&mut cx, &mut turns, host, rect, &preview, times[i], fab_plate::ColourMode::Model, &plate),
                        "camera {i} presents its demo slice");
                }
                let elapsed = start.elapsed();
                let counts = cameras.each_ref().map(|(_, v)| v.recordings());
                let dirty = cameras.each_ref().map(|(_, v)| cx.passes[v.pass().draw_pass_id()].paint_dirty);
                let records = (0..4).filter(|&i| counts[i] != before[i]).count();
                assert!(records <= 1, "at most one virtual camera records per drawing: {before:?} -> {counts:?}");
                let items = &cx.draw_lists[list.draw_list_id()].draw_items;
                for (i, (_, view)) in cameras.iter().enumerate() {
                    let texture = &cx.passes[view.pass().draw_pass_id()].color_textures[0].texture;
                    let presents = (0..items.len()).any(|j| items[j].kind.draw_call()
                        .is_some_and(|call| call.texture_slots[0].as_ref() == Some(texture)));
                    assert_eq!(presents, counts[i] != 0, "camera {i} presents its held picture and leaves its first wait blank");
                    if counts[i] != before[i] {
                        recorded_at[i] = cx.repaint_id();
                        view.pass().set_gpu_time_tag(&cx, phase as u64);
                    }
                }
                if phase == 3 {
                    // Record the viewport after the timed paints. Fit the same deposited cut to
                    // a small target so each stream has beads in the viewport's far tier.
                    let target = viewport.insert(Target::new(&mut cx, FAR));
                    let [min, max] = preview.bounds.map(|p| vec3(p[0], p[1], p[2]) * 0.001);
                    let mut eye = fab::Camera::default();
                    eye.frame_bounds(&fab::api::Aabb { min, max }, FAR.0 as f32 / FAR.1 as f32);
                    let frame = PrintFrame::camera(preview.clone(), next, fab_plate::ColourMode::Model, None).unwrap();
                    target.paint(&mut cx, &frame, &TileLight::default(), &eye, false);

                    // Both far shaders use the same quad mesh. Identify each stream by the
                    // retained bead buffer and count the instance ranges its draw submitted.
                    let quad = target.far.draw_vars.geometry_id.expect("the far tier has a quad mesh");
                    let far_counts = |pass: &DrawPass| {
                        let id = cx.passes[pass.draw_pass_id()].main_draw_list_id.unwrap();
                        let items = &cx.draw_lists[id].draw_items;
                        BeadStream::ALL.map(|stream| {
                            let buffer = preview.beads.of(stream).id();
                            (0..items.len()).map(|i| &items[i]).filter(|item| {
                                item.kind.draw_call().and_then(|c| c.geometry_id) == Some(quad)
                                    && item.retained_instances.as_ref().is_some_and(|r| r.id() == buffer)
                            }).map(|item| {
                                if item.instance_ranges.is_empty() { item.retained_instance_count }
                                else { item.instance_ranges.iter().map(|r| r.len()).sum() }
                            }).sum::<usize>()
                        })
                    };
                    let viewport_far = far_counts(&target.pass);
                    assert!(viewport_far.iter().all(|&n| n > 0), "the viewport draws all three far streams at the camera cut: {viewport_far:?}");
                    let [surface, lining, core] = far_counts(cameras[0].1.pass());
                    assert!(surface > 0, "the virtual camera draws far surface beads");
                    assert_eq!([lining, core], [0, 0], "the virtual camera omits far Lining and Core instances");
                }
                cx.end_pass_sized_turtle();
                list.end(&mut cx);
                cx.end_pass(pass);
                match phase {
                    0 | 5 => {
                        let fill = phase == 0;
                        let baseline = if fill { [0; 4] } else { [2, 1, 1, 1] };
                        let expected = std::array::from_fn(|i| baseline[i] + u64::from(i <= step));
                        assert_eq!(counts, expected, "fill and burst record one camera in oldest-ticket order");
                        assert_eq!(dirty, std::array::from_fn(|i| i == step || (fill && dirty_before[i])),
                            "only the granted camera marks its pass to paint");
                        let label = if fill { "fill" } else { "burst" };
                        log!("camera turns {label} frame {}, UI: {:.3} ms", step + 1, elapsed.as_secs_f64() * 1000.0);
                        step += 1;
                        if step == 4 { phase += 1; step = 0; }
                    }
                    1 | 6 if steady => {
                        let fill = phase == 1;
                        assert_eq!(counts, if fill { [1; 4] } else { [3, 2, 2, 2] }, "unchanged cameras reuse all four recordings");
                        assert_eq!(dirty, [false; 4], "presenting four cached pictures marks no camera pass to paint");
                        log!("four cached cameras, UI: {:.3} ms", elapsed.as_secs_f64() * 1000.0);
                        let gpu = cameras.each_ref().map(|(_, v)| v.pass().take_gpu_time_samples(&cx)
                            .into_iter().rev().find(|(tag, _)| *tag == (phase - 1) as u64).map(|(_, ms)| ms));
                        let label = if fill { "fill" } else { "burst" };
                        log!("camera turns {label}, last completed GPU paint per frame (ms): {gpu:?}");
                        phase += 1;
                    }
                    2 => {
                        assert_eq!(counts, [1; 4], "advancing inside one bead reuses the recording");
                        assert_eq!(dirty, [false; 4], "an intra-bead report requests no paint");
                        phase += 1;
                    }
                    3 => {
                        assert_eq!(counts, [2, 1, 1, 1], "crossing a bead start records only the advancing printer");
                        assert_eq!(dirty, [true, false, false, false], "only the advancing camera requests a paint");
                        phase += 1;
                    }
                    4 if steady && viewport.as_ref().unwrap().pass.painted_whole_since(&cx, 0) => { phase += 1; }
                    7 => {
                        if counts[0] == before[0] { refused_in_a_row += 1; } else { refused_in_a_row = 0; }
                        assert!(refused_in_a_row <= 3, "the continuously advancing camera waits at most three drawings");
                        step += 1;
                        if step == 4 {
                            assert_eq!(&counts[1..], &[3; 3], "a continuously advancing camera cannot starve the other three beyond four drawings");
                        }
                        if step == 5 { finished.set(true); }
                    }
                    _ => {}
                }
                drawn.set((drawn.get().0 + 1, phase));
                if !finished.get() { let _ = cx.new_next_frame(); }
            }
        }))));
        cx.borrow_mut().init_cx_os();
        capture(&cx, &done, &frames);
    }

    /// The window's pixels once `done` holds and the frame that drew it finished: its width and
    /// RGBA rows, top first. Only a hang fails it: five minutes from the first frame drawn (a
    /// cold or loaded box's shader builds come before it).
    fn capture(cx: &Rc<RefCell<Cx>>, done: &Cell<bool>, frames: &Cell<(u32, u32)>) -> (usize, Vec<u8>) {
        let hal = Hal::global();
        let mut req = OpenReq::from_env(0, open_flags::OFFSCREEN_WINDOWS, 1.0);
        req.flags |= open_flags::OFFSCREEN_WINDOWS | open_flags::RETAIN_WINDOWS;
        let info = hal.open(&req);
        assert_ne!(info.backend, backend_id::HEADLESS, "pixel comparisons require a GPU");
        cx.borrow_mut().hal_attach_session(info);
        let mut deadline = None;
        let pixels = loop {
            if frames.get().0 > 0 {
                let at = *deadline.get_or_insert_with(|| std::time::Instant::now() + std::time::Duration::from_secs(300));
                let (drawn, ready) = frames.get();
                assert!(std::time::Instant::now() < at, "the passes never painted whole: {drawn} frames drawn, the last {ready} with every pipeline in, {} pipelines pending", cx.borrow().pipelines_pending());
            }
            let mut cx = cx.borrow_mut();
            assert!(cx.hal_session_turn(1_000_000, true));
            let submitted = cx.frame_submission_serial();
            if done.get() && submitted != 0 && cx.frame_completion_serial() == submitted && cx.pipelines_pending() == 0 {
                if let Some(pixels) = hal.window_pixels(info.session, None) {
                    break pixels;
                }
            }
        };
        hal.close(info.session);
        (pixels.w as usize, pixels.rgba)
    }
