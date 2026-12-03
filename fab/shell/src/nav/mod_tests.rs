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
            send(&mut nav, cx, state, ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count: 1 });
            for _ in 0..4 {
                send(&mut nav, cx, state, ViewportInputKind::PointerMove { pos, delta: dvec2(6.0, -4.0), mods, buttons: 1 });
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
            nav.handle(cx, &input(ViewportInputKind::PointerDown { button: PointerButton::Primary, pos, mods, tap_count: 1 }, hit), state);
            for _ in 0..4 {
                nav.handle(cx, &input(ViewportInputKind::PointerMove { pos, delta: dvec2(6.0, -4.0), mods, buttons: 1 }, hit), state);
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
            nav.handle(&mut cx, &input(ViewportInputKind::Scroll { delta: dvec2(0.0, -120.0), pos, mods: KeyModifiers::default() }, Some(on_body)), &mut state);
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
        let nav = Navigator::default();
        let plain = KeyModifiers::default();
        let ctrl = KeyModifiers {
            control: true,
            ..Default::default()
        };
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
        assert!(marquee_gesture(NavScheme::Fab, m(true, false, false), true) && !marquee_gesture(NavScheme::Fab, none, true));
        assert!(!marquee_gesture(NavScheme::Fab, m(true, false, false), false), "only in the Select tool");
        assert!(marquee_gesture(NavScheme::Blender, none, true) && !marquee_gesture(NavScheme::Maya, m(false, true, false), true));
        assert_eq!(gesture(NavScheme::Slicer, Primary, m(true, false, false), false), Some((Drag::Orbit, false)));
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
