    use super::*;
    use crate::model::Element;

    const TEST_RECT: Rect = Rect {
        pos: DVec2 { x: 0.0, y: 0.0 },
        size: DVec2 { x: 960.0, y: 640.0 },
    };

    fn send(
        nav: &mut Navigator,
        cx: &mut Cx,
        state: &mut AppState,
        kind: ViewportInputKind,
    ) {
        nav.handle(
            cx,
            &ViewportInput {
                rect: TEST_RECT,
                kind,
                hit: None,
            },
            state,
        );
    }

    fn camera_near(a: Camera, b: Camera) {
        let err = (a.eye - b.eye)
            .length()
            .max((a.target - b.target).length())
            .max((a.up - b.up).length());
        assert!(err < 2e-4, "camera mismatch {err}: {a:?} != {b:?}");
        assert_eq!(a.ortho, b.ortho);
        assert!((a.ortho_height - b.ortho_height).abs() < 2e-4);
    }

    #[test]
    fn opening_camera_uses_declared_parts_and_final_view_size() {
        let parts = [
            PlatePart { object: "mesh".into(), min_mm: [-80.0, 20.0, -10.0], max_mm: [40.0, 80.0, 60.0], ..Default::default() },
            PlatePart { object: "lattice".into(), min_mm: [300.0, 270.0, 0.0], max_mm: [410.0, 370.0, 180.0], ..Default::default() },
        ];
        let rect = Rect { size: dvec2(581.0, 938.0), ..TEST_RECT };
        let mut cameras = Vec::new();
        for order in [[0, 1], [1, 0]] {
            for resized in [false, true] {
                let mut cx = Cx::new(Box::new(|_, _| {}));
                let mut state = AppState::default();
                state.plate.bed_max = [350.0, 320.0];
                let mut nav = Navigator::default();
                if resized {
                    // A frame at the old size precedes the opening request.
                    send(&mut nav, &mut cx, &mut state, ViewportInputKind::Frame { dt: 0.0, time: 0.0 });
                }
                for i in order {
                    state.plate.parts.push(parts[i].clone());
                    // The display representation can lag the document: only the latest
                    // arriving part has a field/mesh box in this scene.
                    let mut scene = Scene::empty();
                    scene.bounds = Aabb {
                        min: crate::tools::transform::mm_to_world(parts[i].min_mm),
                        max: crate::tools::transform::mm_to_world(parts[i].max_mm),
                    };
                    state.update_scene(std::sync::Arc::new(scene), true);
                }
                let bounds = state.frame_all_bounds();
                nav.open(bounds);
                nav.handle(&mut cx, &ViewportInput {
                    rect, kind: ViewportInputKind::Frame { dt: 1.0, time: 1.0 }, hit: None,
                }, &mut state);
                nav.prepare_frame(&mut state, rect);
                cameras.push(*state.view.camera(nav.pane));
                // Once opened, redraws and resizes preserve the person's navigation.
                state.view.camera_mut(nav.pane).target.x += 0.1;
                let moved = *state.view.camera(nav.pane);
                nav.prepare_frame(&mut state, TEST_RECT);
                assert_eq!(*state.view.camera(nav.pane), moved, "layout must consume an opening only once");
                nav.open(bounds);
                nav.stop_motion();
                nav.prepare_frame(&mut state, rect);
                assert_eq!(*state.view.camera(nav.pane), moved, "switching to Monitor cancels an unshown opening");
            }
        }
        for camera in &cameras[1..] {
            assert_eq!(*camera, cameras[0], "part arrival order and pre-frame resize must not change the opening camera: {cameras:?}");
        }
        let mut expected = Camera::default();
        expected.frame_bounds(&Aabb {
            min: crate::tools::transform::mm_to_world([-80.0, 0.0, -10.0]),
            max: crate::tools::transform::mm_to_world([410.0, 370.0, 180.0]),
        }, (rect.size.x / rect.size.y) as f32);
        assert_eq!(cameras[0], expected, "the opening view includes all declared extents and fits the final viewport");
    }

    fn drag_path(frame_stride: usize, drag: Drag, style: OrbitStyle, pane: PaneId) -> Camera {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.view.orbit_style = style;
        let mut nav = Navigator::default();
        nav.pane = pane;
        let mods = KeyModifiers {
            shift: drag == Drag::Pan,
            control: drag == Drag::Dolly && !cfg!(target_vendor = "apple"),
            logo: drag == Drag::Dolly && cfg!(target_vendor = "apple"),
            ..Default::default()
        };
        send(
            &mut nav,
            &mut cx,
            &mut state,
            ViewportInputKind::PointerDown {
                button: PointerButton::Middle,
                pos: dvec2(300.0, 240.0),
                mods,
                tap_count: 1,
            },
        );
        let dt = frame_stride as f32 / 120.0;
        for i in 0..120 {
            let delta = dvec2(0.45 + (i % 7) as f64 * 0.015, 0.18 - (i % 5) as f64 * 0.01);
            send(
                &mut nav,
                &mut cx,
                &mut state,
                ViewportInputKind::PointerMove {
                    pos: dvec2(300.0, 240.0),
                    delta,
                    mods,
                    buttons: 4,
                },
            );
            if (i + 1) % frame_stride == 0 {
                send(
                    &mut nav,
                    &mut cx,
                    &mut state,
                    ViewportInputKind::Frame {
                        dt,
                        time: (i + 1) as f64 / 120.0,
                    },
                );
            }
        }
        *state.view.camera(pane)
    }

    /// A press on the plate where no part is turns the orbit about that point of the plate, as a
    /// press on a part turns it about the part's: from above, and from under the bed, where the
    /// plate is not drawn. A press off the plate keeps the fallback (here the look point).
    #[test]
    fn a_press_on_the_plate_turns_the_orbit_about_that_point() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let at = vec3(0.1, 0.08, 0.0);
        let press_and_turn = |state: &mut AppState, cx: &mut Cx, pos: DVec2| {
            let mut nav = Navigator::default();
            let mods = KeyModifiers::default();
            send(&mut nav, cx, state, ViewportInputKind::PointerDown { button: PointerButton::Middle, pos, mods, tap_count: 1 });
            for _ in 0..4 {
                send(&mut nav, cx, state, ViewportInputKind::PointerMove { pos, delta: dvec2(6.0, -4.0), mods, buttons: 4 });
            }
            send(&mut nav, cx, state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time: 1.0 });
            nav.pivot.expect("an orbit's pivot")
        };
        for under in [false, true] {
            let mut state = AppState::default();
            state.plate.bed_max = [350.0, 320.0];
            let cam = state.view.camera_mut(pane);
            (cam.target, cam.eye) = (vec3(0.175, 0.16, 0.0), vec3(0.6, -0.3, if under { -0.35 } else { 0.35 }));
            assert_eq!(state.view.camera(pane).under_bed(), under);
            let before = *state.view.camera(pane);
            let pos = ViewProjector::new(before, TEST_RECT).project(at).expect("the point in view");
            let pivot = press_and_turn(&mut state, &mut cx, pos);
            assert!((pivot - at).length() < 1e-5, "under {under}: the pivot {pivot:?}, the press on the plate at {at:?}");
            let after = ViewProjector::new(*state.view.camera(pane), TEST_RECT).project(at).expect("the point in view");
            assert!(state.view.camera(pane).eye != before.eye && (after - pos).length() < 0.5, "under {under}: the plate's point left its pixel: {pos:?} -> {after:?}");
        }
        // Off the plate, over its back edge: the look point.
        let mut state = AppState::default();
        state.plate.bed_max = [350.0, 320.0];
        let cam = state.view.camera_mut(pane);
        (cam.target, cam.eye) = (vec3(0.175, 0.16, 0.0), vec3(0.6, -0.3, 0.35));
        let target = state.view.camera(pane).target;
        let pos = ViewProjector::new(*state.view.camera(pane), TEST_RECT).project(vec3(0.1, 0.4, 0.0)).expect("in view");
        assert_eq!(press_and_turn(&mut state, &mut cx, pos), target);
    }

    /// Blender's trackpad: two fingers orbit (the eye moves round, its distance kept), with Shift
    /// they pan (the target moves, the distance kept), with Ctrl up and down they zoom (the eye
    /// nearer, the direction kept), and a pinch zooms in every scheme; the coast after the fingers
    /// lift moves nothing.
    #[test]
    fn blender_trackpad_orbits_pans_and_zooms() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let mut state = AppState::default();
        state.ui.nav = NavScheme::Blender;
        let start = *state.view.camera(pane);
        let pos = dvec2(400.0, 300.0);
        let mut nav = Navigator::default();
        let mut scroll = |state: &mut AppState, delta: DVec2, mods: KeyModifiers, momentum: bool| {
            let kind = ViewportInputKind::Scroll { delta, pos, mods, trackpad: true, began: false, momentum };
            nav.handle(&mut cx, &ViewportInput { rect: TEST_RECT, kind, hit: None }, state);
        };
        let dist = |c: &Camera| (c.eye - c.target).length();
        let none = KeyModifiers::default();
        scroll(&mut state, dvec2(-30.0, 0.0), none, false);
        let orbited = *state.view.camera(pane);
        assert!((orbited.eye - start.eye).length() > 1e-4, "two fingers orbit");
        assert!((dist(&orbited) - dist(&start)).abs() < 1e-4, "an orbit keeps the distance");
        *state.view.camera_mut(pane) = start;
        scroll(&mut state, dvec2(-30.0, -10.0), KeyModifiers { shift: true, ..none }, false);
        let panned = *state.view.camera(pane);
        assert!((panned.target - start.target).length() > 1e-5 && (dist(&panned) - dist(&start)).abs() < 1e-4, "Shift pans");
        *state.view.camera_mut(pane) = start;
        scroll(&mut state, dvec2(0.0, -60.0), KeyModifiers { control: true, ..none }, false);
        assert!((dist(state.view.camera(pane)) - dist(&start)).abs() > 1e-4, "Ctrl zooms");
        *state.view.camera_mut(pane) = start;
        scroll(&mut state, dvec2(-30.0, -30.0), none, true);
        assert!((state.view.camera(pane).eye - start.eye).length() < 1e-6, "the coast moves nothing");
        state.ui.nav = NavScheme::Fab;
        nav.handle(&mut cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::Pinch { scale: 1.2, pos }, hit: None }, &mut state);
        assert!(dist(state.view.camera(pane)) < dist(&start) - 1e-4, "a spread pinch comes nearer");
    }

    /// Two-finger trackpad orbiting smoothly conserves momentum with subtle exponential damping
    /// instead of stopping harshly on finger lift, brakes immediately when fingers touch down
    /// again, and drag-orbit inertia settles smoothly down to sub-pixel speed.
    #[test]
    fn trackpad_orbit_momentum_slows_smoothly_and_brakes_on_touch() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let mut state = AppState::default();
        state.ui.nav = NavScheme::Blender;
        let pos = dvec2(400.0, 300.0);
        let none = KeyModifiers::default();
        let mut nav = Navigator::default();

        // 1. Active two-finger swipe orbits 1:1.
        let before = *state.view.camera(pane);
        nav.handle(&mut cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::Scroll { delta: dvec2(-30.0, 0.0), pos, mods: none, trackpad: true, began: true, momentum: false }, hit: None }, &mut state);
        let after_active = *state.view.camera(pane);
        let active_move = (after_active.eye - before.eye).length();
        assert!(active_move > 1e-3);

        // 2. First momentum step continues smoothly in the same direction, subtly damped (< full active step).
        nav.handle(&mut cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::Scroll { delta: dvec2(-30.0, 0.0), pos, mods: none, trackpad: true, began: false, momentum: true }, hit: None }, &mut state);
        let after_m1 = *state.view.camera(pane);
        let m1_move = (after_m1.eye - after_active.eye).length();
        assert!(m1_move > 0.5 * active_move && m1_move < active_move, "first momentum step conserves energy softly: m1={m1_move}, active={active_move}");

        // 3. Subsequent momentum steps decay monotonically toward zero.
        let mut prev_move = m1_move;
        let mut prev_eye = after_m1.eye;
        for _ in 0..8 {
            nav.trackpad_momentum_at = Some(std::time::Instant::now() - std::time::Duration::from_millis(16));
            nav.handle(&mut cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::Scroll { delta: dvec2(-20.0, 0.0), pos, mods: none, trackpad: true, began: false, momentum: true }, hit: None }, &mut state);
            let cur_eye = state.view.camera(pane).eye;
            let step = (cur_eye - prev_eye).length();
            assert!(step < prev_move, "momentum slows monotonically: {step} < {prev_move}");
            prev_move = step;
            prev_eye = cur_eye;
        }

        // 4. Touching two fingers down (`began: true`, delta 0) brakes any remaining momentum immediately.
        nav.handle(&mut cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::Scroll { delta: DVec2::default(), pos, mods: none, trackpad: true, began: true, momentum: false }, hit: None }, &mut state);
        let braked_eye = state.view.camera(pane).eye;
        nav.handle(&mut cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::Scroll { delta: dvec2(-30.0, 0.0), pos, mods: none, trackpad: true, began: false, momentum: true }, hit: None }, &mut state);
        assert!((state.view.camera(pane).eye - braked_eye).length() < 1e-6, "touching down immediately stops momentum");

        // 5. Drag-orbit inertia (Fab default / trackpad click-drag) starts smoothly on modest drags
        //    and settles all the way below the old 40 pt/s cutoff without snapping.
        state.ui.nav = NavScheme::Fab;
        let mut nav2 = Navigator::default();
        send(&mut nav2, &mut cx, &mut state, ViewportInputKind::PointerDown { button: PointerButton::Middle, pos, mods: none, tap_count: 1 });
        for i in 1..=6 {
            let t = i as f64 / 60.0;
            send(&mut nav2, &mut cx, &mut state, ViewportInputKind::PointerMove { pos, delta: dvec2(1.5, 0.0), mods: none, buttons: 4 });
            send(&mut nav2, &mut cx, &mut state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time: t });
        }
        send(&mut nav2, &mut cx, &mut state, ViewportInputKind::PointerUp { button: PointerButton::Middle, pos, mods: none });
        let v0 = nav2.inertia.expect("modest ~90 pt/s trackpad drag gets subtle ease-out coast").1.length();
        assert!(v0 > INERTIA_START && v0 < 120.0, "gentle trackpad release velocity {v0}");
        let mut saw_soft_tail = false;
        let mut time = 7.0 / 60.0;
        for _ in 0..60 {
            send(&mut nav2, &mut cx, &mut state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time });
            time += 1.0 / 60.0;
            if let Some((_, v)) = nav2.inertia {
                if v.length() < 20.0 {
                    saw_soft_tail = true;
                }
            } else {
                break;
            }
        }
        assert!(saw_soft_tail, "inertia eases gently below 20 pt/s before stopping");
        assert!(nav2.inertia.is_none(), "inertia settles cleanly to rest");
    }

    /// An orbit that starts on an object the view shows whole turns about the object's centre (of
    /// both solids of a two-solid object, not the other object beside it), and that centre keeps
    /// its pixel while the point pressed moves. Zoomed into the object with the wheel, or pressed
    /// on the plate beside it, the orbit turns about the point pressed. The edge: an object's box
    /// at the framed share of the view still turns about its centre, a hair larger does not.
    #[test]
    fn an_orbit_on_an_object_in_view_turns_about_its_centre() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let mut state = AppState::default();
        state.plate.bed_max = [350.0, 320.0];
        let solids = [
            ("bracket/body", vec3(0.10, 0.10, 0.0), vec3(0.13, 0.12, 0.02)),
            ("bracket/pin", vec3(0.13, 0.105, 0.0), vec3(0.14, 0.115, 0.03)),
            ("knob", vec3(0.25, 0.20, 0.0), vec3(0.29, 0.24, 0.04)),
        ];
        let mut scene = Scene::empty();
        for (i, (object, min, max)) in solids.iter().enumerate() {
            let id = ElementId::from_index(i);
            scene.elements.push(Element { id, name: object.to_string(), bounds: aabb_empty(), ranges: Vec::new(), triangle_count: 0 });
            scene.set_field_bounds(id, Aabb { min: *min, max: *max });
            state.plate.parts.push(PlatePart { object: object.to_string(), element: Some(id), printed: true, ..Default::default() });
        }
        state.scene = std::sync::Arc::new(scene);
        let bracket = Aabb { min: vec3(0.10, 0.10, 0.0), max: vec3(0.14, 0.12, 0.03) };
        let centre = aabb_center(&bracket);
        // On the body's top face, well off the bracket's centre.
        let pressed = vec3(0.105, 0.105, 0.02);
        let on_body = RayHit { element: ElementId::from_index(0), batch: u32::MAX, triangle: u32::MAX, t: 0.1, point: pressed, normal: vec3(0.0, 0.0, 1.0), bary: [0.0, 0.0] };
        let input = |kind, hit| ViewportInput { rect: TEST_RECT, kind, hit };
        let orbit = |state: &mut AppState, cx: &mut Cx, pos: DVec2, hit: Option<RayHit>| {
            let mut nav = Navigator::default();
            let mods = KeyModifiers::default();
            let (button, buttons) = if hit.is_some() { (PointerButton::Primary, 1) } else { (PointerButton::Middle, 4) };
            nav.handle(cx, &input(ViewportInputKind::PointerDown { button, pos, mods, tap_count: 1 }, hit), state);
            for _ in 0..4 {
                nav.handle(cx, &input(ViewportInputKind::PointerMove { pos, delta: dvec2(6.0, -4.0), mods, buttons }, hit), state);
            }
            nav.handle(cx, &input(ViewportInputKind::Frame { dt: 1.0 / 60.0, time: 1.0 }, None), state);
            nav.pivot.expect("an orbit's pivot")
        };
        let pixel = |cam: Camera, p: Vec3f| ViewProjector::new(cam, TEST_RECT).project(p).expect("in view");
        let near = |a: Vec3f, b: Vec3f| (a - b).length() < 1e-5;

        // Framed as Frame Selected frames it: the bracket turns in place.
        let mut framed = Camera::default();
        framed.frame_bounds(&bracket, (TEST_RECT.size.x / TEST_RECT.size.y) as f32);
        *state.view.camera_mut(pane) = framed;
        let pos = pixel(framed, pressed);
        let pivot = orbit(&mut state, &mut cx, pos, Some(on_body));
        assert!(near(pivot, centre), "a framed object: the pivot {pivot:?}, the bracket's centre {centre:?}");
        let (stay, moved) = ((pixel(*state.view.camera(pane), centre) - pixel(framed, centre)).length(), (pixel(*state.view.camera(pane), pressed) - pos).length());
        assert!(stay < 0.5 && moved > 2.0, "the centre keeps its pixel (moved {stay} pt) while the pressed point turns ({moved} pt)");

        // Pressed on the plate beside it, in the same view: that point of the plate.
        *state.view.camera_mut(pane) = framed;
        let on_plate = vec3(0.12, 0.13, 0.0);
        let pivot = orbit(&mut state, &mut cx, pixel(framed, on_plate), None);
        assert!(near(pivot, on_plate), "the plate: the pivot {pivot:?}, the press at {on_plate:?}");

        // Zoomed in to the pressed point with the wheel: that point.
        *state.view.camera_mut(pane) = framed;
        let mut nav = Navigator::default();
        for _ in 0..3 {
            nav.handle(&mut cx, &input(ViewportInputKind::Scroll { delta: dvec2(0.0, -120.0), pos, mods: KeyModifiers::default(), trackpad: false, began: false, momentum: false }, Some(on_body)), &mut state);
        }
        let bounds = state.scene.bounds;
        state.view.camera_mut(pane).fit_clip_planes(&bounds, (TEST_RECT.size.x / TEST_RECT.size.y) as f32);
        let pivot = orbit(&mut state, &mut cx, pos, Some(on_body));
        assert!(near(pivot, pressed), "zoomed into the object: the pivot {pivot:?}, the press at {pressed:?}");

        // The edge, looking straight down orthographically: the bracket is 40 mm wide, so at an
        // ortho height of `fit` its box spans the framed share of the view's width exactly.
        let fit = 0.04 / ((TEST_RECT.size.x / TEST_RECT.size.y) * FRAMED_VIEW_SHARE) as f32;
        for (height, framed) in [(fit * 1.01, true), (fit * 0.99, false)] {
            *state.view.camera_mut(pane) = Camera { eye: centre + vec3(0.0, 0.0, 0.5), target: centre, up: vec3(0.0, 1.0, 0.0), ortho: true, ortho_height: height, ..Camera::default() };
            let pos = pixel(*state.view.camera(pane), pressed);
            let pivot = orbit(&mut state, &mut cx, pos, Some(on_body));
            assert!(near(pivot, if framed { centre } else { pressed }), "ortho height {height} (fits at {fit}): the pivot {pivot:?}");
        }
    }

    /// A drag whose pointer rests asks for no frames, yet its release coasts as the velocity
    /// filtered every frame would have it: a flick coasts; a release after a pause of two
    /// refreshes coasts at a quarter of that (half per refresh), after half a second not at all;
    /// a flick after a rest coasts as fast as one without it. Frames come only when the
    /// navigation asks for one, as the view delivers them.
    #[test]
    fn a_resting_drag_asks_no_frames_and_coasts_as_frame_by_frame() {
        /// A middle-button orbit at 60 Hz, each refresh's pointer travel in points (0: still),
        /// released after the last: its coast's speed and the frames it took while still.
        fn orbit(cx: &mut Cx, travel: &[f64]) -> (Option<f64>, usize) {
            let (mods, pos) = (KeyModifiers::default(), dvec2(300.0, 240.0));
            let (mut state, mut nav) = (AppState::default(), Navigator::default());
            send(&mut nav, cx, &mut state, ViewportInputKind::PointerDown { button: PointerButton::Middle, pos, mods, tap_count: 1 });
            let (mut due, mut last, mut still_frames) = (true, 0.0, 0);
            for (i, &dx) in travel.iter().chain([0.0].iter()).enumerate() {
                let time = (i + 1) as f64 / 60.0;
                if i == travel.len() {
                    send(&mut nav, cx, &mut state, ViewportInputKind::PointerUp { button: PointerButton::Middle, pos, mods });
                    due = nav.needs_frames();
                } else if dx != 0.0 {
                    send(&mut nav, cx, &mut state, ViewportInputKind::PointerMove { pos, delta: dvec2(dx, 0.0), mods, buttons: 4 });
                    due = true;
                }
                if due {
                    send(&mut nav, cx, &mut state, ViewportInputKind::Frame { dt: (time - last).min(0.1) as f32, time });
                    (due, last) = (nav.needs_frames(), time);
                    still_frames += usize::from(dx == 0.0 && i < travel.len());
                }
            }
            (nav.inertia.map(|(_, v)| v.length()), still_frames)
        }
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let flick = [20.0; 6];
        let (coast, _) = orbit(&mut cx, &flick);
        let coast = coast.expect("a flick coasts");
        let paused = |rest: usize| [&flick[..], &vec![0.0; rest]].concat();
        let (short, still) = orbit(&mut cx, &paused(2));
        let short = short.expect("a release two refreshes after a flick still coasts");
        assert!((short - coast / 4.0).abs() < 0.01 * coast && still == 1, "two still refreshes: a coast of {short} for the flick's {coast} (a quarter expected), {still} frames taken still");
        let (long, still) = orbit(&mut cx, &paused(30));
        assert!(long.is_none() && still == 1, "half a second still: a coast of {long:?}, and {still} frames taken still (only the one that finds the pointer resting)");
        let (again, _) = orbit(&mut cx, &[&paused(30)[..], &flick[..]].concat());
        let again = again.expect("a flick after a rest coasts");
        assert!((again - coast).abs() < 0.01 * coast, "a flick after a rest coasts at {again}, without one at {coast}");
    }

    #[test]
    fn pointer_path_is_independent_of_frame_cadence() {
        for (drag, style) in [
            (Drag::Orbit, OrbitStyle::Turntable),
            (Drag::Orbit, OrbitStyle::Trackball),
            (Drag::Pan, OrbitStyle::Turntable),
            (Drag::Dolly, OrbitStyle::Turntable),
        ] {
            camera_near(drag_path(1, drag, style, PaneId::PRIMARY), drag_path(10, drag, style, PaneId::PRIMARY));
        }
    }

    #[test]
    fn numpad_emulation_maps_the_top_row() {
        let plain = KeyModifiers::default();
        let ctrl = KeyModifiers {
            control: true,
            ..Default::default()
        };
        // By default, only the dedicated numpad drives camera views/orbit so top-row 1-6 stay
        // free for selection context shortcuts (Any / Face / Edge / Vertex / Feature / Body).
        let mut nav = Navigator::default();
        assert_eq!(nav.preset_for_key(KeyCode::Numpad1, plain), Some(PresetView::Front));
        assert_eq!(nav.preset_for_key(KeyCode::Numpad1, ctrl), Some(PresetView::Back));
        assert_eq!(nav.preset_for_key(KeyCode::Numpad3, ctrl), Some(PresetView::Left));
        assert_eq!(nav.preset_for_key(KeyCode::Numpad7, plain), Some(PresetView::Top));
        assert!(nav.orbit_step_for_key(KeyCode::Numpad2).is_some());
        assert_eq!(nav.preset_for_key(KeyCode::Key1, plain), None);
        assert_eq!(nav.preset_for_key(KeyCode::Key3, plain), None);
        assert!(nav.orbit_step_for_key(KeyCode::Key2).is_none());
        assert!(nav.orbit_step_for_key(KeyCode::Key4).is_none());
        assert!(nav.orbit_step_for_key(KeyCode::Key6).is_none());

        // When numpad emulation is enabled, top-row digits map identically to their numpad twins.
        nav.emulate_numpad = true;
        assert_eq!(
            nav.preset_for_key(KeyCode::Key1, plain),
            Some(PresetView::Front)
        );
        assert_eq!(
            nav.preset_for_key(KeyCode::Numpad1, plain),
            Some(PresetView::Front)
        );
        assert_eq!(
            nav.preset_for_key(KeyCode::Key1, ctrl),
            Some(PresetView::Back)
        );
        assert_eq!(
            nav.preset_for_key(KeyCode::Key7, plain),
            Some(PresetView::Top)
        );
        assert_eq!(
            nav.preset_for_key(KeyCode::Key3, ctrl),
            Some(PresetView::Left)
        );
        assert_eq!(nav.preset_for_key(KeyCode::KeyW, plain), None);
        // 2/4/6/8 step, they are not presets.
        assert_eq!(nav.preset_for_key(KeyCode::Key2, plain), None);
        assert!(nav.orbit_step_for_key(KeyCode::Key2).is_some());
        assert!(nav.orbit_step_for_key(KeyCode::Key1).is_none());
    }

    /// Each scheme's drags are its program's, a middle press dragging at once and a left or right
    /// one only once it travels; a marquee needs the Select tool (and Shift where a bare left
    /// drag orbits).
    #[test]
    fn each_scheme_maps_its_drags() {
        use PointerButton::{Middle, Primary, Secondary};
        let m = |shift: bool, alt: bool, control: bool| KeyModifiers { shift, alt, control, ..Default::default() };
        let none = m(false, false, false);
        assert_eq!(gesture(NavScheme::Fab, Middle, none, true), Some((Drag::Orbit, true)));
        assert_eq!(gesture(NavScheme::Fab, Primary, none, true), Some((Drag::Orbit, false)));
        assert_eq!(gesture(NavScheme::Fab, Primary, none, false), None, "another tool owns a bare left drag");
        assert_eq!(gesture(NavScheme::Slicer, Middle, none, true), Some((Drag::Pan, true)));
        assert_eq!(gesture(NavScheme::Blender, Primary, none, true), None);
        assert_eq!(gesture(NavScheme::Blender, Primary, m(false, true, false), false), Some((Drag::Orbit, false)));
        assert_eq!(gesture(NavScheme::Blender, Middle, m(true, false, false), true), Some((Drag::Pan, true)));
        assert_eq!(gesture(NavScheme::Fusion, Middle, m(true, false, false), true), Some((Drag::Orbit, true)));
        assert_eq!(gesture(NavScheme::Fusion, Middle, none, true), Some((Drag::Pan, true)));
        assert_eq!(gesture(NavScheme::SolidWorks, Middle, m(false, false, true), true), Some((Drag::Pan, true)));
        assert_eq!(gesture(NavScheme::SolidWorks, Middle, m(true, false, false), true), Some((Drag::Dolly, true)));
        assert_eq!(gesture(NavScheme::Onshape, Secondary, none, false), Some((Drag::Orbit, false)));
        assert_eq!(gesture(NavScheme::Onshape, Secondary, m(false, false, true), false), Some((Drag::Pan, false)));
        assert_eq!(gesture(NavScheme::Maya, Middle, none, true), None);
        assert_eq!(gesture(NavScheme::Maya, Secondary, m(false, true, false), true), Some((Drag::Dolly, false)));
        assert!(marquee_gesture(NavScheme::Fab, m(true, false, false), true, false), "Shift+LMB starts marquee over parts");
        assert!(marquee_gesture(NavScheme::Fab, none, true, true), "bare LMB on empty canvas starts marquee");
        assert!(!marquee_gesture(NavScheme::Fab, none, true, false), "bare LMB on a 3D part still orbits in Fab");
        assert!(!marquee_gesture(NavScheme::Fab, m(true, false, false), false, true), "only in the Select tool");
        assert!(marquee_gesture(NavScheme::Blender, none, true, false) && !marquee_gesture(NavScheme::Maya, m(false, true, false), true, true));
        assert_eq!(gesture(NavScheme::Slicer, Primary, m(true, false, false), false), Some((Drag::Orbit, false)));
    }

    #[test]
    fn empty_canvas_drag_does_marquee_selection_for_3d_and_2d_shapes() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        let none = KeyModifiers::default();

        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        state.ui.nav = NavScheme::Fab;

        // Add two 2D sketch shapes on the canvas.
        let s1_pts = vec![[80.0, 80.0], [100.0, 80.0], [100.0, 100.0], [80.0, 100.0]];
        let s2_pts = vec![[180.0, 180.0], [200.0, 180.0], [200.0, 200.0], [180.0, 200.0]];
        state.plate.sketches = vec![
            SketchSpline { instance: "sketch1".into(), name: "spline1".into(), z: 0.0, points: s1_pts, smooth: false, closed: true, handles: Vec::new(), shape: None, text: None, plane: None, project: None },
            SketchSpline { instance: "sketch1".into(), name: "spline2".into(), z: 0.0, points: s2_pts, smooth: false, closed: true, handles: Vec::new(), shape: None, text: None, plane: None, project: None },
        ];
        crate::tools::sketch::clear_selection(&mut cx);

        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let p_min = proj.project(vec3(0.070, 0.070, 0.0)).unwrap();
        let p_max = proj.project(vec3(0.110, 0.110, 0.0)).unwrap();
        let from = dvec2(p_min.x.min(p_max.x) - 18.0, p_min.y.min(p_max.y) - 18.0);
        let to = dvec2(p_min.x.max(p_max.x) + 18.0, p_min.y.max(p_max.y) + 18.0);

        let mut nav = Navigator::default();
        nav.pane = pane;
        // 1. Bare LMB drag starting on empty canvas (`hit: None`) activates marquee and selects spline1.
        let down = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: from, mods: none, tap_count: 1 }, hit: None };
        let r_down = nav.handle(&mut cx, &down, &mut state);
        assert!(!r_down.consumed, "press waits for drag threshold before consuming");
        assert!(nav.marquee.is_some(), "empty-canvas bare LMB primes marquee");
        assert!(nav.pending.is_none(), "empty-canvas bare LMB does not prime orbit");

        let mv = ViewportInput { rect, kind: ViewportInputKind::PointerMove { pos: to, delta: to - from, mods: none, buttons: 1 }, hit: None };
        let r_mv = nav.handle(&mut cx, &mv, &mut state);
        assert!(r_mv.consumed && r_mv.cursor == Some(MouseCursor::Crosshair));
        assert_eq!(state.ui.marquee, Some((pane, from, to)), "marquee overlay rect is active during drag");

        let up = ViewportInput { rect, kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: to, mods: none }, hit: None };
        let mut r_up = InputResponse::default();
        let actions = cx.capture_actions(|cx| {
            r_up = nav.handle(cx, &up, &mut state);
        });
        assert!(r_up.consumed && r_up.cursor == Some(MouseCursor::Default));
        assert!(state.ui.marquee.is_none(), "marquee cleared on release");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SelectSet(_)))));
        assert_eq!(crate::tools::sketch::draft().selected, vec![("sketch1".to_string(), "spline1".to_string())], "marquee selected enclosed 2D shape");

        // 2. Bare LMB press on a 3D part (`hit: Some(...)`) in Fab still primes Orbit (not marquee).
        crate::tools::sketch::clear_selection(&mut cx);
        let part_hit = Some(RayHit { element: ElementId(1), batch: 0, triangle: 0, t: 0.2, point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0), bary: [0.0; 2] });
        let down_part = ViewportInput { rect, kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: from, mods: none, tap_count: 1 }, hit: part_hit };
        nav.handle(&mut cx, &down_part, &mut state);
        assert!(nav.marquee.is_none() && nav.pending.is_some(), "dragging from a 3D part still orbits in Fab");
    }

    #[test]
    fn marquee_selects_only_completely_encompassed_3d_and_2d_objects_in_both_drag_directions() {
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };

        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.tool = Tool::Select;
        state.ui.nav = NavScheme::Fab;

        // Add two 3D parts: part_in (80..100, 80..100, 0..10 mm) wholly inside the marquee, and
        // part_cross (85..170, 80..100, 0..10 mm) overlapping it but extending well outside.
        let box_mesh = |min: [f32; 3], max: [f32; 3]| -> crate::model::MeshData {
            let mut m = crate::model::MeshData::default();
            for i in 0..8 {
                let x = if i & 1 == 0 { min[0] } else { max[0] };
                let y = if i & 2 == 0 { min[1] } else { max[1] };
                let z = if i & 4 == 0 { min[2] } else { max[2] };
                m.positions.push([x, y, z]);
                m.normals.push([0.0, 0.0, 1.0]);
            }
            m.indices.extend_from_slice(&[0, 1, 3, 0, 3, 2, 4, 5, 7, 4, 7, 6]);
            m
        };
        let el_in = ElementId(0);
        let el_cross = ElementId(1);
        let model = crate::model::ModelData {
            meshes: vec![
                box_mesh([0.080, 0.080, 0.0], [0.100, 0.100, 0.010]),
                box_mesh([0.085, 0.080, 0.0], [0.170, 0.100, 0.010]),
            ],
            elements: vec![
                crate::model::ElementData { id: el_in, name: "a/in".into(), meshes: vec![crate::model::MeshRef::identity(crate::model::MeshId::from_index(0))], ..Default::default() },
                crate::model::ElementData { id: el_cross, name: "b/cross".into(), meshes: vec![crate::model::MeshRef::identity(crate::model::MeshId::from_index(1))], ..Default::default() },
            ],
            ..Default::default()
        };
        state.scene = std::sync::Arc::new(crate::model::Scene::from_model(model, &mut |_| {}));
        state.plate.parts = vec![
            PlatePart { object: "a/in".into(), script: "a".into(), name: "in".into(), element: Some(el_in), min_mm: [80.0, 80.0, 0.0], max_mm: [100.0, 100.0, 10.0], ..Default::default() },
            PlatePart { object: "b/cross".into(), script: "b".into(), name: "cross".into(), element: Some(el_cross), min_mm: [85.0, 80.0, 0.0], max_mm: [170.0, 100.0, 10.0], ..Default::default() },
        ];

        // Add two 2D sketch objects: spline_in fully inside, spline_cross extending past both sides.
        state.plate.sketches = vec![
            SketchSpline { instance: "sketch1".into(), name: "spline_in".into(), z: 0.0, points: vec![[82.0, 82.0], [98.0, 82.0], [98.0, 98.0], [82.0, 98.0]], smooth: false, closed: true, handles: Vec::new(), shape: None, text: None, plane: None, project: None },
            SketchSpline { instance: "sketch1".into(), name: "spline_cross".into(), z: 0.0, points: vec![[50.0, 90.0], [90.0, 90.0], [150.0, 90.0]], smooth: true, closed: false, handles: Vec::new(), shape: None, text: None, plane: None, project: None },
        ];

        // Compute tight screen box around part_in (80..100, 80..100, 0..10 mm).
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let (mut lo, mut hi) = (dvec2(f64::MAX, f64::MAX), dvec2(f64::MIN, f64::MIN));
        for i in 0..8 {
            let c = vec3(
                if i & 1 == 0 { 0.080 } else { 0.100 },
                if i & 2 == 0 { 0.080 } else { 0.100 },
                if i & 4 == 0 { 0.0 } else { 0.010 },
            );
            let s = proj.project(c).unwrap();
            lo = dvec2(lo.x.min(s.x), lo.y.min(s.y));
            hi = dvec2(hi.x.max(s.x), hi.y.max(s.y));
        }
        let from = lo - dvec2(4.0, 4.0);
        let to = hi + dvec2(4.0, 4.0);

        // Test BOTH left-to-right (from -> to) AND right-to-left (to -> from) drags: neither may
        // select overlapping-only part_cross or spline_cross.
        for (label, a, b) in [("left-to-right", from, to), ("right-to-left", to, from)] {
            let m = Marquee { from: a, to: b, additive: false, active: true };
            let picked_3d = marquee_pick(&state, pane, rect, &m);
            assert_eq!(picked_3d, vec![el_in], "{label}: 3D marquee must select only completely encompassed part");
            let picked_2d = crate::tools::sketch::marquee_pick(&state, pane, rect, a, b, &picked_3d);
            assert_eq!(
                picked_2d,
                vec![("sketch1".to_string(), "spline_in".to_string())],
                "{label}: 2D marquee must select only completely encompassed spline"
            );
        }
    }

    /// In Sculpt and Paint, bare primary drags belong to the brush and secondary drags still pan,
    /// while Shift+primary drags orbit the camera instead of starting a selection marquee.
    #[test]
    fn shift_left_drag_orbits_in_sculpt_and_paint_instead_of_marquee() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let shift = KeyModifiers { shift: true, ..Default::default() };
        let none = KeyModifiers::default();
        let pos = dvec2(300.0, 240.0);
        for scheme in [NavScheme::Fab, NavScheme::Slicer] {
            for gizmo in [GizmoMode::Sculpt, GizmoMode::Paint] {
                let mut state = AppState::default();
                state.tool = Tool::Select;
                state.ui.gizmo = gizmo;
                state.ui.nav = scheme;
                let before = *state.view.camera(pane);

                // Bare primary press is left to the brush (not stolen by Navigator).
                let mut nav = Navigator::default();
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: none, tap_count: 1 });
                assert!(nav.pending.is_none() && nav.marquee.is_none() && nav.drag.is_none(), "{scheme:?}/{gizmo:?}: bare LMB belongs to brush");

                // Shift+primary drag orbits (never starts a marquee box).
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods: shift, tap_count: 1 });
                assert!(nav.marquee.is_none(), "{scheme:?}/{gizmo:?}: Shift+LMB must not start a marquee");
                for _ in 0..4 {
                    send(&mut nav, &mut cx, &mut state, ViewportInputKind::PointerMove { pos, delta: dvec2(8.0, -4.0), mods: shift, buttons: 1 });
                }
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time: 1.0 });
                assert_eq!(nav.drag, Some(Drag::Orbit), "{scheme:?}/{gizmo:?}: Shift+LMB drag orbits");
                assert_ne!(state.view.camera(pane).eye, before.eye, "{scheme:?}/{gizmo:?}: camera orbited");

                // Secondary drag still pans (and Shift+RMB does not orbit).
                let mut nav = Navigator::default();
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::PointerDown { button: PointerButton::Secondary, pos, mods: none, tap_count: 1 });
                for _ in 0..4 {
                    send(&mut nav, &mut cx, &mut state, ViewportInputKind::PointerMove { pos, delta: dvec2(8.0, 0.0), mods: none, buttons: 2 });
                }
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time: 1.0 });
                assert_eq!(nav.drag, Some(Drag::Pan), "{scheme:?}/{gizmo:?}: RMB drag still pans");

                let mut nav = Navigator::default();
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::PointerDown { button: PointerButton::Secondary, pos, mods: shift, tap_count: 1 });
                for _ in 0..4 {
                    send(&mut nav, &mut cx, &mut state, ViewportInputKind::PointerMove { pos, delta: dvec2(8.0, -4.0), mods: shift, buttons: 2 });
                }
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time: 1.0 });
                assert_ne!(nav.drag, Some(Drag::Orbit), "{scheme:?}/{gizmo:?}: Shift+RMB must not orbit");
            }
        }
    }

    #[test]
    fn orbit_step_is_fifteen_degrees() {
        let mut cam = Camera::default();
        cam.target = vec3(0.0, 0.0, 0.0);
        cam.eye = vec3(10.0, 0.0, 0.0);
        cam.up = orbit::WORLD_UP;
        let before = cam.forward();
        let (dx, dy) = Navigator::default()
            .orbit_step_for_key(KeyCode::Numpad6)
            .unwrap();
        orbit::orbit_turntable(&mut cam, dx, dy);
        let angle = before.dot(cam.forward()).clamp(-1.0, 1.0).acos().to_degrees();
        assert!((angle - 15.0).abs() < 0.05, "stepped {angle} degrees");
    }

    /// A camera move, its frames at 60 a second: `n` of them, or (none) until the camera is still.
    fn run_frames(nav: &mut Navigator, cx: &mut Cx, state: &mut AppState, time: &mut f64, n: Option<usize>) {
        let mut k = 0;
        while n.map_or(nav.is_animating(), |n| k < n) {
            *time += 1.0 / 60.0;
            send(nav, cx, state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time: *time });
            k += 1;
        }
    }

    type Move<'a> = &'a dyn Fn(&mut Navigator, &mut Cx, &mut AppState);

    /// `first`, then `second` asked `frames` frames into the glide `first` starts (none: once the
    /// camera is still), from an angle above the front right: the camera once all is still.
    fn one_after_another(cx: &mut Cx, first: Move, second: Move, frames: Option<usize>, pane: PaneId) -> Camera {
        let mut state = AppState::default();
        state.plate.bed_max = [350.0, 320.0];
        let cam = state.view.camera_mut(pane);
        (cam.target, cam.eye) = (vec3(0.175, 0.16, 0.015), vec3(0.67, -0.39, 0.38));
        let mut nav = Navigator::default();
        nav.pane = pane;
        let mut time = 0.0;
        // The view's size first, as a drawn view gives it.
        send(&mut nav, cx, &mut state, ViewportInputKind::Frame { dt: 0.0, time });
        first(&mut nav, cx, &mut state);
        run_frames(&mut nav, cx, &mut state, &mut time, frames);
        second(&mut nav, cx, &mut state);
        run_frames(&mut nav, cx, &mut state, &mut time, None);
        *state.view.camera(pane)
    }

    /// A move that builds on the camera, asked while a glide is on its way, builds on where the
    /// glide ends: it ends as it would once the glide is over. Frame Selected pressed during the
    /// View: Front glide framed the part along the glide's direction of the moment, degrees off
    /// the front; View: Front during a framing's glide took only part of the framing's look
    /// point and distance; a key's turn by a step during another's turned less than two steps.
    /// A numpad orbit key held turns the view on past its step, easing up to speed, and stops
    /// when it comes up; a tap is one step.
    #[test]
    fn a_held_orbit_key_keeps_turning_until_released() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let mut state = AppState::default();
        let mut nav = Navigator::default();
        nav.pane = pane;
        let start = *state.view.camera(pane);
        send(&mut nav, &mut cx, &mut state, ViewportInputKind::KeyDown { key: KeyCode::Numpad6, mods: KeyModifiers::default(), repeat: false });
        let mut time = 0.0;
        let frame = |nav: &mut Navigator, cx: &mut Cx, state: &mut AppState, time: &mut f64| {
            *time += 1.0 / 60.0;
            send(nav, cx, state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time: *time });
        };
        for _ in 0..30 { frame(&mut nav, &mut cx, &mut state, &mut time); }
        let after_step = *state.view.camera(pane);
        for _ in 0..60 { frame(&mut nav, &mut cx, &mut state, &mut time); }
        let held = *state.view.camera(pane);
        assert!((held.eye - after_step.eye).length() > 1e-3, "held, the view turned on past its step");
        assert!(nav.needs_frames(), "held, it asks for frames");
        send(&mut nav, &mut cx, &mut state, ViewportInputKind::KeyUp { key: KeyCode::Numpad6, mods: KeyModifiers::default() });
        frame(&mut nav, &mut cx, &mut state, &mut time);
        let released = *state.view.camera(pane);
        for _ in 0..30 { frame(&mut nav, &mut cx, &mut state, &mut time); }
        assert!((state.view.camera(pane).eye - released.eye).length() < 1e-6, "released, it stops");
        assert!(!nav.needs_frames(), "released, it asks for no frames");
        assert!((start.eye - released.eye).length() > 1e-3);
    }

    #[test]
    fn held_numpad_orbit_keys_stay_strictly_axis_aligned() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        for (key, is_horizontal) in [
            (KeyCode::Numpad4, true),
            (KeyCode::Numpad6, true),
            (KeyCode::Numpad8, false),
            (KeyCode::Numpad2, false),
        ] {
            let mut state = AppState::default();
            let cam = state.view.camera_mut(pane);
            cam.target = vec3(0.0, 0.0, 0.0);
            cam.eye = vec3(0.0, -1.0, 0.0);
            cam.up = orbit::WORLD_UP;
            let axis0 = if is_horizontal { cam.true_up() } else { cam.right() };
            let mut nav = Navigator::default();
            nav.pane = pane;

            send(&mut nav, &mut cx, &mut state, ViewportInputKind::KeyDown { key, mods: KeyModifiers::default(), repeat: false });
            let mut time = 0.0;
            for i in 0..90 {
                if i % 6 == 3 {
                    let resp = nav.handle(
                        &mut cx,
                        &ViewportInput {
                            rect: TEST_RECT,
                            kind: ViewportInputKind::KeyDown { key, mods: KeyModifiers::default(), repeat: true },
                            hit: None,
                        },
                        &mut state,
                    );
                    assert!(resp.consumed, "{key:?} repeat should be consumed");
                }
                time += 1.0 / 60.0;
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Frame { dt: 1.0 / 60.0, time });
                let cur = *state.view.camera(pane);
                let axis_now = if is_horizontal { cur.true_up() } else { cur.right() };
                assert!(
                    (axis_now - axis0).length() < 1e-3,
                    "{key:?} frame {i}: rotation drifted off axis (expected {axis0:?}, got {axis_now:?})"
                );
                let boom = (cur.eye - cur.target).normalize();
                assert!(
                    boom.dot(axis0).abs() < 1e-3,
                    "{key:?} frame {i}: boom drifted out of axis-aligned plane (dot={})",
                    boom.dot(axis0)
                );
            }
            send(&mut nav, &mut cx, &mut state, ViewportInputKind::KeyUp { key, mods: KeyModifiers::default() });
        }
    }

    #[test]
    fn a_move_during_a_glide_ends_where_it_would_after_the_glide() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let part = Aabb { min: vec3(0.159, 0.144, 0.0), max: vec3(0.191, 0.176, 0.019) };
        let front = |nav: &mut Navigator, cx: &mut Cx, state: &mut AppState| nav.preset(cx, state, PresetView::Front, true);
        let framed = |nav: &mut Navigator, cx: &mut Cx, state: &mut AppState| nav.frame(cx, state, part, true);
        let step = |nav: &mut Navigator, cx: &mut Cx, state: &mut AppState| {
            send(nav, cx, state, ViewportInputKind::KeyDown { key: KeyCode::Numpad6, mods: KeyModifiers::default(), repeat: false });
            // (a tap: held, the view would go on turning)
            send(nav, cx, state, ViewportInputKind::KeyUp { key: KeyCode::Numpad6, mods: KeyModifiers::default() });
        };
        let cases: [(&str, Move, Move); 3] = [
            ("Frame Selected during the View: Front glide", &front, &framed),
            ("View: Front during the Frame Selected glide", &framed, &front),
            ("a step during a step's glide", &step, &step),
        ];
        for (what, first, second) in cases {
            let still = one_after_another(&mut cx, first, second, None, pane);
            for frames in [0, 3, 9] {
                let during = one_after_another(&mut cx, first, second, Some(frames), pane);
                let off = (during.eye - still.eye).length().max((during.target - still.target).length()).max((during.up - still.up).length());
                assert!(off < 2e-4, "{what}, {frames} frames into it, ended {off} m off: {during:?}, once still {still:?}");
            }
        }
        // Framed after View: Front, the view looks straight along the front.
        let still = one_after_another(&mut cx, &front, &framed, Some(3), pane);
        let look = (still.target - still.eye).normalize();
        assert!(look.y > 0.99999, "framed during the View: Front glide, the view looks along {look:?}");
    }

    /// Orthographic and back is the view it was, close in as far as a view goes too, the eye
    /// stood back behind the scene in between; and the projection chosen during a glide holds
    /// to the glide's end, where the glide and then the choice would have left it.
    #[test]
    fn a_projection_toggle_comes_back_exactly_and_holds_through_a_glide() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let part = Aabb { min: vec3(0.159, 0.144, 0.0), max: vec3(0.191, 0.176, 0.019) };
        let look = |c: &Camera| (c.target - c.eye).normalize();
        for d in [orbit::MIN_DISTANCE, 0.3, 4.0] {
            let mut state = AppState::default();
            state.plate.bed_max = [350.0, 320.0];
            std::sync::Arc::make_mut(&mut state.scene).bounds = part;
            let target = vec3(0.175, 0.16, 0.015);
            let cam = state.view.camera_mut(pane);
            (cam.target, cam.eye) = (target, target + vec3(0.5, -0.55, 0.36).normalize() * d);
            let mut nav = Navigator::default();
            send(&mut nav, &mut cx, &mut state, ViewportInputKind::Frame { dt: 0.0, time: 0.0 });
            let was = *state.view.camera(pane);
            nav.set_ortho(&mut cx, &mut state, true);
            let ortho = *state.view.camera(pane);
            nav.set_ortho(&mut cx, &mut state, false);
            let back = *state.view.camera(pane);
            let off = (back.eye - was.eye).length().max((back.target - was.target).length());
            assert!(!back.ortho && off < 1e-6 * d.max(0.1), "{d} m off: perspective came back {off} m off: {was:?} -> {back:?}");
            nav.set_ortho(&mut cx, &mut state, true);
            let again = *state.view.camera(pane);
            let turn = (look(&again) - look(&ortho)).length();
            assert!(again.ortho && (again.ortho_height - ortho.ortho_height).abs() <= ortho.ortho_height * 1e-6 && turn < 1e-6, "{d} m off: orthographic came back {} m high and {turn} turned: {ortho:?} -> {again:?}", again.ortho_height);
        }
        let framed = |nav: &mut Navigator, cx: &mut Cx, state: &mut AppState| nav.frame(cx, state, part, true);
        let ortho = |nav: &mut Navigator, cx: &mut Cx, state: &mut AppState| nav.set_ortho(cx, state, true);
        let still = one_after_another(&mut cx, &framed, &ortho, None, pane);
        assert!(still.ortho);
        for frames in [0, 3, 9] {
            let during = one_after_another(&mut cx, &framed, &ortho, Some(frames), pane);
            let off = (during.target - still.target).length().max((look(&during) - look(&still)).length()).max((during.ortho_height - still.ortho_height).abs());
            assert!(during.ortho && off < 2e-4, "orthographic {frames} frames into the Frame Selected glide ended {off} off: {during:?}, once still {still:?}");
        }
    }

    /// Selecting a preset view (e.g. Front from the Q view pie) must always finish on its exact
    /// orientation even when trailing macOS trackpad momentum, zero-delta phase events, or leftover
    /// pre-glide trackpad events arrive mid-glide or right after it; a fresh active scroll gesture
    /// still cancels the glide as expected.
    #[test]
    fn preset_glide_ignores_trailing_trackpad_momentum_and_zero_delta_scrolls() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let pos = dvec2(480.0, 320.0);
        let none = KeyModifiers::default();

        for scheme in [NavScheme::Blender, NavScheme::Fab] {
            for ortho in [false, true] {
                let mut state = AppState::default();
                state.ui.nav = scheme;
                {
                    let cam = state.view.camera_mut(pane);
                    cam.target = vec3(0.15, 0.15, 0.02);
                    cam.eye = cam.target + vec3(0.0, 0.0, 0.55); // Top view
                    cam.up = vec3(0.0, 1.0, 0.0);
                    if ortho {
                        orbit::set_ortho(cam, true);
                    }
                }

                let mut nav = Navigator::default();
                nav.pane = pane;
                let mut time = 0.0;
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Frame { dt: 0.0, time });

                // Start a trackpad scroll gesture right before invoking the view pie.
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: dvec2(-24.0, 12.0), pos, mods: none, trackpad: true, began: true, momentum: false,
                });

                let expected = orbit::preset_camera(state.view.camera(pane), PresetView::Front, false);
                nav.preset(&mut cx, &mut state, PresetView::Front, true);
                assert!(nav.anim.is_some(), "{scheme:?}/ortho={ortho}: preset glide started");
                assert!(nav.trackpad_scroll_drag.is_none(), "glide clears prior trackpad scroll drag");

                // Advance ~halfway through the 0.25s glide, then inject trailing macOS trackpad
                // events: momentum, leftover pre-glide Changed, zero-delta Touched/Ended.
                run_frames(&mut nav, &mut cx, &mut state, &mut time, Some(6));
                assert!(nav.anim.is_some(), "still mid-glide at 100ms");

                // 1. Trailing momentum from the pre-pie orbit/zoom.
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: dvec2(-18.0, 14.0), pos, mods: none, trackpad: true, began: false, momentum: true,
                });
                // 2. Leftover Changed from a gesture that started before the glide (no new `began`).
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: dvec2(-8.0, 6.0), pos, mods: none, trackpad: true, began: false, momentum: false,
                });
                // 3. Zero-delta Touched and Ended phase boundaries.
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: DVec2::default(), pos, mods: none, trackpad: true, began: true, momentum: false,
                });
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: DVec2::default(), pos, mods: none, trackpad: true, began: false, momentum: false,
                });
                assert!(nav.anim.is_some(), "{scheme:?}/ortho={ortho}: trailing/zero-delta scrolls must not cancel glide");

                // Finish the glide and verify it landed on Front with zero residual tilt.
                run_frames(&mut nav, &mut cx, &mut state, &mut time, None);
                assert!(nav.anim.is_none());
                let landed = *state.view.camera(pane);
                camera_near(landed, expected);
                let fwd = landed.forward();
                assert!((fwd - vec3(0.0, 1.0, 0.0)).length() < 1e-5, "{scheme:?}/ortho={ortho}: exact Front forward, got {fwd:?}");
                assert!((landed.up - vec3(0.0, 0.0, 1.0)).length() < 1e-5, "{scheme:?}/ortho={ortho}: exact Front up, got {:?}", landed.up);

                // 4. Trailing momentum arriving AFTER the glide finished (before MomentumEnded)
                //    still must not drift the camera off Front.
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: dvec2(-15.0, 10.0), pos, mods: none, trackpad: true, began: false, momentum: true,
                });
                camera_near(*state.view.camera(pane), expected);
                // MomentumEnded clears suppression.
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: DVec2::default(), pos, mods: none, trackpad: true, began: false, momentum: true,
                });

                // 5. A genuine NEW non-momentum scroll gesture mid-glide DOES cancel the glide.
                nav.preset(&mut cx, &mut state, PresetView::Top, true);
                run_frames(&mut nav, &mut cx, &mut state, &mut time, Some(3));
                assert!(nav.anim.is_some());
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: DVec2::default(), pos, mods: none, trackpad: true, began: true, momentum: false,
                });
                assert!(nav.anim.is_some(), "zero-delta Began alone does not cancel glide");
                send(&mut nav, &mut cx, &mut state, ViewportInputKind::Scroll {
                    delta: dvec2(-20.0, -40.0), pos, mods: none, trackpad: true, began: false, momentum: false,
                });
                assert!(nav.anim.is_none(), "{scheme:?}/ortho={ortho}: fresh active scroll cancels glide");
            }
        }
    }

    #[test]
    fn shift_o_orbits_around_selection_while_bare_o_is_unconsumed() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        let mut nav = Navigator::default();
        let bare = nav.handle(
            &mut cx,
            &ViewportInput {
                rect: TEST_RECT,
                kind: ViewportInputKind::KeyDown { key: KeyCode::KeyO, mods: KeyModifiers::default(), repeat: false },
                hit: None,
            },
            &mut state,
        );
        assert!(!bare.consumed, "bare O must not be consumed by Navigator (reserved for draw circle)");
        let shifted = nav.handle(
            &mut cx,
            &ViewportInput {
                rect: TEST_RECT,
                kind: ViewportInputKind::KeyDown {
                    key: KeyCode::KeyO,
                    mods: KeyModifiers { shift: true, ..Default::default() },
                    repeat: false,
                },
                hit: None,
            },
            &mut state,
        );
        assert!(shifted.consumed, "Shift+O must trigger orbit around selection");
    }

    #[test]
    fn orbit_turns_around_selected_object_feature_and_subelement_pick() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let mut state = AppState::default();
        state.plate.bed_max = [350.0, 320.0];
        let mut scene = Scene::empty();
        let a_id = ElementId::from_index(0);
        let b_id = ElementId::from_index(1);
        let a_bounds = Aabb { min: vec3(0.05, 0.05, 0.0), max: vec3(0.09, 0.09, 0.04) };
        let b_bounds = Aabb { min: vec3(0.22, 0.20, 0.0), max: vec3(0.28, 0.26, 0.06) };
        for (id, name, bounds) in [(a_id, "part/a", a_bounds), (b_id, "part/b", b_bounds)] {
            scene.elements.push(Element { id, name: name.into(), bounds: aabb_empty(), ranges: Vec::new(), triangle_count: 0 });
            scene.set_field_bounds(id, bounds);
            state.plate.parts.push(PlatePart {
                object: name.into(),
                element: Some(id),
                printed: true,
                model_from_printer: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ],
                ..Default::default()
            });
        }
        state.scene = std::sync::Arc::new(scene);
        let cam = state.view.camera_mut(pane);
        (cam.target, cam.eye) = (vec3(0.175, 0.16, 0.02), vec3(0.55, -0.25, 0.35));

        let orbit_at = |state: &mut AppState, cx: &mut Cx, hit: Option<RayHit>| {
            let mut nav = Navigator::default();
            let pos = dvec2(400.0, 300.0);
            let mods = KeyModifiers::default();
            nav.handle(cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::PointerDown { button: PointerButton::Middle, pos, mods, tap_count: 1 }, hit }, state);
            for _ in 0..4 {
                nav.handle(cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::PointerMove { pos, delta: dvec2(8.0, -4.0), mods, buttons: 4 }, hit }, state);
            }
            nav.handle(cx, &ViewportInput { rect: TEST_RECT, kind: ViewportInputKind::Frame { dt: 1.0 / 60.0, time: 1.0 }, hit: None }, state);
            nav.pivot.expect("orbit pivot")
        };

        // 1. With part A selected, dragging on part B (or the plate) still orbits around part A's centre.
        state.scene_state.select_only(a_id);
        let hit_b = RayHit { element: b_id, batch: u32::MAX, triangle: u32::MAX, t: 0.2, point: vec3(0.25, 0.23, 0.06), normal: vec3(0.0, 0.0, 1.0), bary: [0.0, 0.0] };
        let pivot = orbit_at(&mut state, &mut cx, Some(hit_b));
        assert!((pivot - aabb_center(&a_bounds)).length() < 1e-5, "expected selected part A centre, got {pivot:?}");

        // 2. With a feature focused on part A, orbiting turns around that focused feature's centre.
        state.params.focus = Some("part/boss".into());
        state.params.parts.push(std::sync::Arc::new(crate::params::PartParamsView {
            object: "part/a".into(),
            boxes: vec![crate::params::ObjectBox {
                object: "part/boss".into(),
                min: [70.0, 70.0, 40.0],
                max: [90.0, 90.0, 60.0],
                ..Default::default()
            }],
            ..Default::default()
        }));
        let pivot = orbit_at(&mut state, &mut cx, Some(hit_b));
        assert!((pivot - vec3(0.08, 0.08, 0.05)).length() < 1e-5, "expected focused feature centre, got {pivot:?}");

        // 3. With a face picked on part A, orbiting turns around that picked face's centre.
        state.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
            id: "p1".into(),
            kind: "face".into(),
            label: "a.top".into(),
            object: "part/a".into(),
            at: Some(([70.0, 70.0, 40.0], [0.0, 0.0, 1.0])),
            bounds: None,
            outline: std::sync::Arc::new(vec![
                vec![[50.0, 50.0, 40.0], [90.0, 50.0, 40.0]],
                vec![[90.0, 50.0, 40.0], [90.0, 90.0, 40.0]],
            ]),
            surface: None,
            tint: Vec::new(),
        }]);
        let pivot = orbit_at(&mut state, &mut cx, None);
        assert!((pivot - vec3(0.07, 0.07, 0.04)).length() < 1e-5, "expected picked face centre, got {pivot:?}");
    }

    #[test]
    fn period_frames_selected_feature_not_just_owning_object() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let pane = PaneId::PRIMARY;
        let mut state = AppState::default();
        state.plate.bed_max = [350.0, 320.0];
        let mut scene = Scene::empty();
        let a_id = ElementId::from_index(0);
        // Large 200 x 200 x 100 mm body centred at (0.10, 0.10, 0.05).
        let a_bounds = Aabb { min: vec3(0.0, 0.0, 0.0), max: vec3(0.20, 0.20, 0.10) };
        scene.elements.push(Element { id: a_id, name: "part/body".into(), bounds: aabb_empty(), ranges: Vec::new(), triangle_count: 0 });
        scene.set_field_bounds(a_id, a_bounds);
        scene.bounds = a_bounds;
        state.plate.parts.push(PlatePart {
            object: "part/body".into(),
            element: Some(a_id),
            printed: true,
            model_from_printer: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            ..Default::default()
        });
        state.scene = std::sync::Arc::new(scene);
        state.scene_state.select_only(a_id);
        state.params.parts.push(std::sync::Arc::new(crate::params::PartParamsView {
            object: "part/body".into(),
            boxes: vec![crate::params::ObjectBox {
                object: "part/corner_boss".into(),
                min: [170.0, 170.0, 80.0],
                max: [190.0, 190.0, 100.0],
                ..Default::default()
            }],
            ..Default::default()
        }));

        let press_period = |state: &mut AppState, cx: &mut Cx| -> Camera {
            let mut nav = Navigator::default();
            nav.handle(
                cx,
                &ViewportInput {
                    rect: TEST_RECT,
                    kind: ViewportInputKind::KeyDown { key: KeyCode::Period, mods: KeyModifiers::default(), repeat: false },
                    hit: None,
                },
                state,
            );
            // Advance glide to completion.
            for step in 1..=60 {
                nav.handle(
                    cx,
                    &ViewportInput {
                        rect: TEST_RECT,
                        kind: ViewportInputKind::Frame { dt: 1.0 / 60.0, time: step as f64 / 60.0 },
                        hit: None,
                    },
                    state,
                );
            }
            *state.view.camera(pane)
        };

        // 1. Whole object only -> frames body centre (0.10, 0.10, 0.05).
        let cam_body = press_period(&mut state, &mut cx);
        assert!((cam_body.target - aabb_center(&a_bounds)).length() < 1e-4, "body centre: {:?}", cam_body.target);

        // 2. Focused feature (`params.focus`) on the corner -> frames boss centre (0.18, 0.18, 0.09) closer than body.
        state.params.focus = Some("part/corner_boss".into());
        let cam_feat = press_period(&mut state, &mut cx);
        assert!((cam_feat.target - vec3(0.18, 0.18, 0.09)).length() < 1e-4, "focused feature centre: {:?}", cam_feat.target);
        assert!(cam_feat.distance() < cam_body.distance() * 0.5, "should zoom in to feature: {} vs {}", cam_feat.distance(), cam_body.distance());

        // 3. Tree-selected feature (`source.selected` without `params.focus`) -> still frames that feature.
        state.params.focus = None;
        state.source.instance = "part".into();
        state.source.selected = Some("corner_boss".into());
        let cam_tree = press_period(&mut state, &mut cx);
        assert!((cam_tree.target - vec3(0.18, 0.18, 0.09)).length() < 1e-4, "tree feature centre: {:?}", cam_tree.target);
        state.source.selected = None;

        // 4. Picked face on top-left corner -> frames the picked face, NOT the whole body.
        state.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
            id: "p_face".into(),
            kind: "face".into(),
            label: "body.top_pocket".into(),
            object: "part/body".into(),
            at: Some(([20.0, 180.0, 100.0], [0.0, 0.0, 1.0])),
            bounds: None,
            outline: std::sync::Arc::new(vec![
                vec![[10.0, 170.0, 100.0], [30.0, 170.0, 100.0], [30.0, 190.0, 100.0], [10.0, 190.0, 100.0]],
            ]),
            surface: Some(std::sync::Arc::new(crate::tools::picks::PickSurface {
                positions: vec![[10.0, 170.0, 100.0], [30.0, 170.0, 100.0], [30.0, 190.0, 100.0], [10.0, 190.0, 100.0]],
                indices: vec![0, 1, 2, 0, 2, 3],
            })),
            tint: Vec::new(),
        }]);
        let cam_face = press_period(&mut state, &mut cx);
        assert!((cam_face.target - vec3(0.02, 0.18, 0.10)).length() < 1e-4, "picked face centre: {:?}", cam_face.target);

        // 5. Picked single vertex (`at` only) -> centres cleanly on vertex with sane camera distance & ortho clip planes.
        state.picks.list = std::sync::Arc::new(vec![crate::tools::picks::PickView {
            id: "p_vtx".into(),
            kind: "spot".into(),
            label: "v0".into(),
            object: "part/body".into(),
            at: Some(([195.0, 5.0, 100.0], [0.0, 0.0, 1.0])),
            bounds: None,
            outline: std::sync::Arc::new(Vec::new()),
            surface: None,
            tint: Vec::new(),
        }]);
        state.view.camera_mut(pane).ortho = true;
        let cam_vtx = press_period(&mut state, &mut cx);
        assert!((cam_vtx.target - vec3(0.195, 0.005, 0.10)).length() < 1e-4, "picked vertex centre: {:?}", cam_vtx.target);
        assert!(cam_vtx.distance().is_finite() && cam_vtx.distance() > 0.01);
        assert!(cam_vtx.far > cam_vtx.near + 0.2, "ortho clip planes must keep full body unclipped: near={} far={}", cam_vtx.near, cam_vtx.far);

        // 6. Selected measurement (with no picks/parts selected) -> frames the measurement.
        state.picks.list = std::sync::Arc::new(Vec::new());
        state.scene_state.selection.set.clear();
        state.view.camera_mut(pane).ortho = false;
        state.measurements.push(Measurement {
            name: None,
            kind: MeasureKind::Distance,
            points: vec![vec3(0.01, 0.02, 0.03), vec3(0.05, 0.02, 0.03)],
            value: 0.04,
            label: "40.0 mm".into(),
            circle: None,
            gap: None,
            normals: Vec::new(),
        });
        state.selected_measure = Some(0);
        let cam_meas = press_period(&mut state, &mut cx);
        assert!((cam_meas.target - vec3(0.03, 0.02, 0.03)).length() < 1e-4, "selected measurement centre: {:?}", cam_meas.target);
    }
