    use super::*;
    use super::super::part_glow::KEY_LUX;
    use fab_elec_bench::models::LED_RATED_A;
    use fab_elec_view::canvas::emitter::emitter_rgb;
    use fab_elec_core::{mm, Angle};

    /// Two triangles shared by a red LED and an ordinary component. The small typed probe
    /// fixture needs no document evaluation; in-memory GLBs need no filesystem or renderer.
    /// A lens's emission at full light output by the closed form: the fixture LED's 15 lm/A at the
    /// rated current, leaving `area_mm2` (facing the light's way) as a Lambertian face, against a
    /// white face under the key, in the colour `rgb` carried at luminance 1.
    fn full_output(rgb: [f32; 3], area_mm2: f32) -> [f32; 3] {
        let luminance = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let whites = 15.0 * LED_RATED_A as f32 / (area_mm2 * 1e-6 * KEY_LUX);
        rgb.map(|c| c / luminance * whites)
    }

    /// Equal within float rounding, channel by channel.
    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() <= 1e-5 * b[i].abs().max(1.0))
    }

    pub(in super::super) fn led_scene(lens: bool) -> (Arc<ElecScene>, [f32; 3]) {
        use fab_elec_import::{cache::MeshCache, glb::write_glb, Material, MeshBuilder, Normals};
        use fab_elec_mech::{scene::scene_of, Pose};
        let mut mesh = MeshBuilder::new();
        for (i, name) in ["case", if lens { "lens" } else { "Lens" }].into_iter().enumerate() {
            let material = mesh.add_material(Material::named(name));
            let z = i as f32;
            assert!(mesh.polygon(material, &[[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]],
                Normals::Crease { domain: 0, angle: 0.0 }), "each test primitive has a triangle");
        }
        let path = if lens { "asset:body-lens-test/part.glb" } else { "asset:body-no-lens-test/part.glb" };
        MeshCache::shared().put(path, &write_glb(&mesh.finish())).expect("body test GLB reads back");
        let design = fab_elec_design::Design {
            units: vec![fab_elec_design::fixture::probe::probe()],
            ..Default::default()
        };
        let mut scene = scene_of(&design, &Pose::default());
        let bodies = &mut scene.boards[0].bodies;
        // The probe's indicator explicitly uses the generic red (630 nm) Light.
        let mut led = bodies.iter().find(|body| body.emitter.is_some()).expect("fixture has a red LED").clone();
        let mut other = bodies.iter().find(|body| body.emitter.is_none()).expect("fixture has a non-LED").clone();
        let rgb = emitter_rgb(&led.emitter.as_ref().unwrap().light);
        assert_eq!(rgb[0], 1.0, "known red Light has unit red at full brightness");
        for body in [&mut led, &mut other] {
            body.mesh = MeshRef::Mesh(path.into());
            body.class = PartClass::Other;
        }
        *bodies = vec![led, other];
        (Arc::new(scene), rgb)
    }

    #[test]
    fn glow_pool_obeys_lambertian_light_and_retains_lens_instances() {
        let (scene, _) = led_scene(true);
        let mut scene = (*scene).clone();
        let mut second_led = scene.boards[0].bodies[0].clone();
        second_led.pose.t[0] += mm(2.0);
        scene.boards[0].bodies.push(second_led);
        let scene = Arc::new(scene);
        let upload = BodyUpload::build(&scene, false).expect("pool fixture builds");
        let emitters = upload.batches.iter().filter(|b| b.lens)
            .flat_map(|b| &b.instances).filter(|p| p.instance.emit != [0.0; 3]).count();
        assert_eq!(emitters, 2, "the shared lens batch contains two emitters and one dark part");
        assert!(upload.batches.iter().flat_map(|b| &b.instances)
            .all(|p| p.pool.is_some() == (p.instance.emit != [0.0; 3])),
            "only emitting lens instances build pool geometry, never cases or dark parts");
        let lens = upload.batches.iter().flat_map(|b| &b.instances).find_map(|p| p.pool.as_ref()).unwrap();
        let area = lens.area;
        assert!((area - 0.5e-6).abs() < 1e-12, "pool area is the calibration's projected half-square-mm lens in m²");
        assert!((lens.centre_mm - vec3(1.0 / 3.0, 1.0 / 3.0, 1.0)).length() < 1e-6,
            "the emitting triangle's centre is weighted by projected area");
        let up = vec3(0.0, 0.0, 1.0);
        let down = up * -1.0;
        assert!((lens.normal - up).length() < 1e-6, "the part's emission lobe leaves the top face");
        let h = 0.001;
        let centre = vec3(0.0, 0.0, h);
        let point = centre + up * h;
        let e = [2.0, 3.0, 4.0];
        let white = [1.0; 3];
        let value = pool::radiance(centre, up, area, e, point, down, white);
        let pi = std::f32::consts::PI;
        for i in 0..3 {
            let irradiance = e[i] * area / (h * h + area / pi);
            assert!((value[i] - irradiance / pi).abs() < 1e-6,
                "on-axis reflected radiance equals the Lambertian disc closed form divided by pi, channel {i}");
        }
        assert_eq!(pool::radiance(centre, up, area, e, vec3(0.0, 0.0, 0.0), up, white), [0.0; 3],
            "cos_emit rejects the board behind an upward lens plane");
        assert_eq!(pool::radiance(centre, up, area, e, point, up, white), [0.0; 3],
            "cos_in rejects a receiving face turned away from the lens");
        assert_eq!(pool::radiance(centre, up, area, e, centre + vec3(h, 0.0, 0.0), down, white), [0.0; 3],
            "coplanar lens points have zero emission cosine without a lens-ID exception");
        assert_eq!(pool::radiance(centre, up, area, e, centre, down, white), [0.0; 3],
            "the coincident point is finite and contributes no light");
        // A board below an upward lobe is dark, as checked above. The h²/d⁴ law applies
        // when the emitter faces the board: both cosines then supply h/d.
        let d = 0.02;
        let board_at = |distance: f32| vec3((distance * distance - h * h).sqrt(), 0.0, 0.0);
        let near = pool::radiance(centre, down, area, e, board_at(d), up, white);
        let far = pool::radiance(centre, down, area, e, board_at(2.0 * d), up, white);
        assert!((near[0] / far[0] / 16.0 - 1.0).abs() < 0.03,
            "far board illumination falls as h²/d⁴ for a lens facing the board");
        let r = pool::reach(e, area);
        assert!(pool::reach(e.map(|c| c * 2.0), area) > r,
            "doubling output increases reach");
        assert_eq!(pool::reach([0.0; 3], area), 0.0, "a dark emitter has zero reach");
        let edge = pool::radiance(centre, up, area, e, centre + up * r, down, white);
        assert!((edge[2] / (0.25 / 255.0) - 1.0).abs() < 1e-5,
            "reach solves the quarter-level threshold in the brightest channel");
        let clamped = pool::radiance(centre, up, area, e, point, down, [-0.5, 0.25, 1.5]);
        assert_eq!(clamped, [0.0, value[1] * 0.25, value[2]],
            "reflectance clamps each channel to [0, 1] and preserves intermediate values");

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut layer = BodyLayer::default();
        layer.requested = Some((scene.clone(), vec![Mat4f::identity()]));
        layer.install(&mut cx, upload, scene.clone());
        let packed = layer.pool_instances.as_ref().expect("emitting lenses install a retained pool");
        assert_eq!(packed.count(), emitters, "install emits exactly one quad instance per emitting lens instance");
        for (placed, row) in layer.batches.iter().filter(|b| b.lens).flat_map(|b| &b.instances)
            .filter(|p| p.pool.is_some()).zip(packed.data().chunks_exact(12)) {
            let lens = placed.pool.as_ref().unwrap();
            let p = lens.centre_mm;
            let p = placed.instance.fab_from_body.transform_vec4(vec4(p.x, p.y, p.z, 1.0));
            assert_eq!(&row[..4], &[p.x * 0.001, p.y * 0.001, p.z * 0.001, area],
                "retained centre and area use the posed plate frame in metres");
            assert_eq!(&row[8..11], &placed.instance.emit,
                "pool and lens retain exactly the same full-output radiance");
            assert_eq!(row[11], -1.0, "install never guesses a live part row");
        }
        let comp = match &scene.boards[0].bodies[0].sel { Sel::Comp(comp) => *comp, _ => panic!("fixture LED has a component") };
        let mut sim = SimLive::default();
        Arc::make_mut(&mut sim.index).add_comp(comp, 0, None);
        layer.resolve_parts(Some(&sim));
        let packed = layer.pool_instances.as_ref().unwrap();
        assert!(packed.data().chunks_exact(12).all(|row| row[11] == 0.0),
            "the installed pool takes the lens's live row mapping");
        let retained = packed.id();
        sim.lights += 1;
        layer.resolve_parts(Some(&sim));
        layer.set_scene(&mut cx, &scene, vec![Mat4f::identity()]);
        assert_eq!(layer.pool_instances.as_ref().unwrap().id(), retained,
            "a level publication and unchanged poses preserve the retained pool publication");
        layer.set_scene(&mut cx, &scene, vec![Mat4f::translation(vec3(2.0, 0.0, 0.0))]);
        assert_ne!(layer.pool_instances.as_ref().unwrap().id(), retained,
            "a board pose change republishes pool centres");
        layer.resolve_parts(None);
        assert!(layer.pool_instances.as_ref().unwrap().data().chunks_exact(12).all(|row| row[11] == -1.0),
            "removing the simulator clears retained pool row indices");

        let (dark, _) = led_scene(false);
        layer.requested = Some((dark.clone(), vec![Mat4f::identity()]));
        layer.install(&mut cx, BodyUpload::build(&dark, false).expect("dark fixture builds"), dark);
        assert!(layer.pool_instances.is_none(), "non-emitting batches install no pool instances");
    }

    #[test]
    fn buttons_and_shafts_split_move_and_pick_in_the_body_frame() {
        use fab_elec_core::{BoardId, CompId, Contour, PolySet, P};
        use fab_elec_import::{cache::MeshCache, glb::write_glb, Material, MeshBuilder, Normals};
        use crate::model::query::Ray;
        let port = BodyPort {
            kind: BodyPortKind::Press,
            profile: PolySet::from_ring_nonzero(Contour::circle(P::ZERO, mm(1.25)).to_ring(mm(0.01))),
            at: [0, 0, mm(1.55)], dir: [0.0, 0.0, 1.0], reach: mm(10.0), margin: mm(0.75),
            travel: mm(0.25), stand: mm(0.3),
        };
        let design = fab_elec_design::Design {
            units: vec![fab_elec_design::fixture::probe::probe()], ..Default::default()
        };
        let mut scene = fab_elec_mech::scene::scene_of(&design, &fab_elec_mech::Pose::default());
        let mut button = scene.boards[0].bodies[0].clone();
        button.emitter = None;
        button.ports = vec![port.clone()];
        button.mesh = MeshRef::Box { min: [mm(-2.55), mm(-2.55), 0], max: [mm(2.55), mm(2.55), mm(1.55)] };
        button.surface = Some(Surface::new(MaterialId::lookup("stainless_303").expect("test surface exists")));
        button.sel = Sel::Comp(CompRef { board: BoardId(0), comp: CompId(0) });
        button.pose = Xform3::IDENTITY;
        let extents = |mesh: &BodyMesh| mesh.vertices.chunks_exact(BODY_VERTEX_FLOATS)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v[2]), hi.max(v[2])));
        for shape in [button.mesh.clone(), MeshRef::Extrude {
            outline: Contour::rect(P::mm(-2.55, -2.55), P::mm(2.55, 2.55), 0), height: mm(1.55)
        }] {
            let generated = generated_body_meshes(&shape, false, Some(&port), None).expect("generated button builds");
            let case = generated.iter().find(|p| !p.actuator).expect("housing exists");
            let actuator = generated.iter().find(|p| p.actuator).expect("actuator exists");
            assert!((extents(&case.mesh).1 - 1.25).abs() < 1e-6, "generated housing stops at at minus stand");
            let (bottom, top) = extents(&actuator.mesh);
            assert!((bottom - 1.25).abs() < 1e-6 && (top - 1.55).abs() < 1e-6, "actuator spans the housing top to the port");
            assert!(actuator.mesh.vertices.chunks_exact(BODY_VERTEX_FLOATS).any(|v| v[6] > 0.99), "actuator has an upward top cap");
            assert!(actuator.mesh.vertices.chunks_exact(BODY_VERTEX_FLOATS).any(|v| v[6].abs() < 0.01), "actuator has side walls");
        }

        // A triangle above the housing but with one vertex beyond the cylinder stays case;
        // so does a triangle inside the radius but exactly on the housing.
        let mut file = MeshBuilder::new();
        let material = file.add_material(Material::named("case"));
        for triangle in [
            [[-0.4, -0.4, 1.55], [0.4, -0.4, 1.55], [0.0, 0.4, 1.55]],
            [[0.0, 0.0, 1.55], [2.0, 0.0, 1.55], [0.0, 0.4, 1.55]],
            [[-0.4, -0.4, 1.25], [0.4, -0.4, 1.25], [0.0, 0.4, 1.25]],
        ] {
            assert!(file.polygon(material, &triangle, Normals::Crease { domain: 0, angle: 0.0 }), "file fixture triangles are nondegenerate");
        }
        let path = "asset:body-button-test/switch.glb";
        MeshCache::shared().put(path, &write_glb(&file.finish())).expect("button GLB reads back");
        let mut file_body = button.clone();
        file_body.mesh = MeshRef::Mesh(path.into());
        let file_prims = body_primitives(&file_body).expect("file button builds");
        assert_eq!(file_prims.iter().filter(|p| p.actuator).map(|p| p.mesh.indices.len()).sum::<usize>(), 3,
            "only the triangle wholly inside the cylinder and above the housing is actuator");
        assert_eq!(file_prims.iter().filter(|p| !p.actuator).map(|p| p.mesh.indices.len()).sum::<usize>(), 6,
            "outside triangles and triangles on the housing plane stay in the housing");

        let mut other = button.clone();
        other.sel = Sel::Comp(CompRef { board: BoardId(0), comp: CompId(1) });
        other.pose = Xform3::translation([mm(8.0), 0, 0]);
        // A pot: a housing box with a 3 mm shaft standing 12 mm out of it, its tip 19 mm up.
        let mut pot = button.clone();
        pot.sel = Sel::Comp(CompRef { board: BoardId(0), comp: CompId(2) });
        pot.pose = Xform3::translation([mm(30.0), 0, 0]);
        pot.mesh = MeshRef::Box { min: [mm(-5.0), mm(-5.0), 0], max: [mm(5.0), mm(5.0), mm(7.0)] };
        pot.ports = vec![BodyPort {
            kind: BodyPortKind::Shaft,
            profile: PolySet::from_ring_nonzero(Contour::circle(P::ZERO, mm(3.0)).to_ring(mm(0.01))),
            at: [0, 0, mm(19.0)], dir: [0.0, 0.0, 1.0], reach: mm(10.0), margin: mm(0.5), travel: 0, stand: mm(12.0),
        }];
        scene.boards[0].pose = Xform3::IDENTITY;
        scene.boards[0].bodies = vec![button, other, pot];
        let scene = Arc::new(scene);
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut layer = BodyLayer::default();
        layer.requested = Some((scene.clone(), vec![Mat4f::identity()]));
        let data = BodyUpload::build(&scene, false).expect("two generated buttons build");
        let expected_look = body_look(scene.boards[0].bodies[0].surface.as_ref());
        assert!(data.batches.iter().flat_map(|b| &b.instances).all(|p|
            (p.instance.base, p.instance.metal, p.instance.translucency, p.instance.f0) == expected_look),
            "the generated case and actuator both use the part's look");
        // Allocates Cx geometry handles only: no renderer, window or GPU is run.
        layer.install(&mut cx, data, scene.clone());
        let comp = CompRef { board: BoardId(0), comp: CompId(0) };
        assert!(layer.set_held(&[comp]), "down reports a changed held set");
        assert!(!layer.set_held(&[comp]), "the same held set does not record again");
        for batch in &layer.batches {
            for p in &batch.instances {
                let expected = if batch.actuator && p.comp == Some(comp) { -0.25 } else { 0.0 };
                assert!((p.instance.fab_from_body.v[14] - expected).abs() < 1e-6, "only the held component's actuator moves by travel");
            }
        }
        let above = Ray { origin: vec3(0.0, 0.0, 0.01), dir: vec3(0.0, 0.0, -1.0) };
        let at_rest = [None];
        let (hit, distance) = layer.press_at(&above, &at_rest).expect("the actuator is pickable from above while held");
        assert_eq!(hit, comp, "the nearest actuator reports its component");
        assert!((distance - 0.00845).abs() < 1e-7, "pick distance is in plate metres");
        assert!(layer.press_at(&Ray { origin: vec3(0.004, 0.0, 0.01), ..above }, &at_rest).is_none(), "a ray beside the body misses");
        assert!(layer.press_at(&Ray { origin: vec3(0.002, 0.0, 0.01), ..above }, &at_rest).is_none(), "a ray on the housing outside the actuator misses");
        assert!(layer.turn_at(&above, &at_rest).is_none(), "a button is no shaft");
        let pot = CompRef { board: BoardId(0), comp: CompId(2) };
        let over_pot = Ray { origin: vec3(0.031, 0.0, 0.03), ..above };
        let (hit, distance) = layer.turn_at(&over_pot, &at_rest).expect("the shaft's tip turns its pot");
        assert_eq!(hit, pot, "the shaft reports its pot");
        assert!((distance - 0.011).abs() < 1e-7, "the grip's top is the shaft's tip, in plate metres");
        assert!(layer.press_at(&over_pot, &at_rest).is_none(), "a shaft is no actuator");
        let through_housing = Ray { origin: vec3(0.05, 0.0, 0.003), dir: vec3(-1.0, 0.0, 0.0) };
        assert_eq!(layer.turn_at(&through_housing, &at_rest).map(|h| h.0), Some(pot), "the housing under the shaft takes the drag too");
        assert!(layer.turn_at(&Ray { origin: vec3(0.05, 0.0, -0.001), ..through_housing }, &at_rest).is_none(), "the grip stops at the body's seat");
        assert!(layer.set_held(&[]), "release reports a change");
        assert!(!layer.set_held(&[]), "unchanged release does not record again");
        assert!(layer.batches.iter().flat_map(|b| &b.instances).all(|p| p.instance.fab_from_body.v[14].abs() < 1e-6),
            "release restores every actuator");
        let live_pose = Xform3::axis_angle([mm(2.0), mm(3.0), mm(4.0)], [0.0, 1.0, 0.0], Angle::QUARTER);
        let live: Arc<[(Sel, Xform3)]> = vec![(Sel::Comp(comp), live_pose)].into();
        assert!(layer.set_live_poses(Some(&live)), "a drag moves the button and its pick frame");
        let sideways = Ray { origin: vec3(0.012, 0.003, 0.004), dir: vec3(-1.0, 0.0, 0.0) };
        let shift_mm = vec3(12.0, 20.0, 5.0);
        let moved = [Some(Mat4f::translation(shift_mm))];
        let shifted = |ray: Ray| Ray { origin: ray.origin + shift_mm * 0.001, ..ray };
        assert_eq!(layer.press_at(&shifted(sideways), &moved).map(|h| h.0), Some(comp),
            "the rotated button is pickable where the board carries it");
        assert!(layer.press_at(&sideways, &moved).is_none(), "the moved button misses at its rest position");
        assert_eq!(layer.turn_at(&shifted(over_pot), &moved).map(|h| h.0), Some(pot),
            "the shaft is pickable where the board carries it");
        assert!(layer.turn_at(&over_pot, &moved).is_none(), "the moved shaft misses at its rest position");
        for (turn, component, rest_tip_mm) in [
            (false, comp, vec3(3.55, 3.0, 4.0)),
            (true, pot, vec3(30.0, 0.0, 19.0)),
        ] {
            let (_, tip) = layer.port_tips(turn, &moved).into_iter().find(|(id, _)| *id == component)
                .expect("the moved control keeps its grip point");
            assert!((tip - (rest_tip_mm + shift_mm) * 0.001).length() < 1e-7,
                "the grip point for {component:?} follows the board's lift and slide in plate metres");
        }
        assert_eq!(layer.press_at(&sideways, &at_rest).map(|h| h.0), Some(comp), "picking follows a translated, rotated body");
        layer.set_held(&[comp]);
        let actuator = layer.batches.iter().filter(|b| b.actuator).flat_map(|b| &b.instances)
            .find(|p| p.comp == Some(comp)).expect("held actuator exists");
        assert!((actuator.instance.fab_from_body.v[12] - 1.75).abs() < 1e-6, "travel follows the body's rotated press axis");

        let flat = BodyPort { stand: 0, ..port };
        assert!(actuator_mesh(&flat).indices.is_empty(), "zero stand invents no plunger geometry");
        assert!(PressCylinder::of(&flat).unwrap().hit(vec3(0.0, 0.0, 10.0), vec3(0.0, 0.0, -1.0)).is_some(),
            "zero stand still supplies a pickable actuator");
    }

    #[test]
    fn caster_revision_tracks_content_and_poses_but_not_live_rows_or_still_samples() {
        use makepad_render::gpu_lightmap::CascadeCasters;
        use fab_elec_view::live::{LiveRows, PART_OFF};
        let (scene, _) = led_scene(true);
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut gpu = SceneGpu::default();
        let member = gpu.board_layer.casters.clone();
        let mut layer = BodyLayer::with_casters(member.clone());
        let mut state = AppState::default();
        let sun = [0.35, 0.8, 0.45];
        gpu.sdf.borrow_mut().set_casters(&state, &render_from_fab(), sun);
        let initial = gpu.casters.borrow().revision();
        layer.requested = Some((scene.clone(), vec![Mat4f::identity()]));
        layer.install(&mut cx, BodyUpload::build(&scene, false).expect("LED caster fixture builds"), scene.clone());
        assert_ne!(gpu.casters.borrow().revision(), initial, "a body upload moves the scene caster revision");
        let stable = gpu.casters.borrow().revision();
        for _ in 0..3 {
            layer.set_scene(&mut cx, &scene, vec![Mat4f::identity()]);
            layer.set_clip_planes(&[]);
            member.borrow_mut().set_clip_planes(&[]);
            gpu.sdf.borrow_mut().set_casters(&state, &render_from_fab(), sun);
            assert_eq!(gpu.casters.borrow().revision(), stable, "repeated frames and unchanged full poses retain the cascades");
        }
        // StillAa changes the noise and the lit projection, while cascade fitting retains the
        // unjittered projection. Its repeated caster publication is the ordinary lit pass's.
        let projection = Mat4f::identity();
        let jittered = makepad_render::jittered_projection(projection, makepad_render::still_aa_offset(1), (800.0, 600.0));
        assert_ne!(projection.v, jittered.v, "the still-view sample has a different lit projection");
        gpu.renderer.set_noise_seed(1);
        gpu.renderer.set_csm_fit_projection(Some(projection));
        member.borrow_mut().set_clip_planes(&sdf::planes_in_world(view_planes(&state).as_slice(), &render_from_fab()));
        gpu.sdf.borrow_mut().set_casters(&state, &render_from_fab(), sun);
        assert_eq!(gpu.casters.borrow().revision(), stable, "a still-view sample retains the caster revision");

        let comp = match &scene.boards[0].bodies[0].sel { Sel::Comp(comp) => *comp, _ => panic!("LED fixture has a component") };
        let mut sim = SimLive::default();
        Arc::make_mut(&mut sim.index).add_comp(comp, 0, None);
        let mut rows = LiveRows::with_off(PART_OFF);
        rows.resize(1);
        for level in [1.0, 0.25] {
            rows.set(0, [0.7, level, 0.0, 0.0]);
            sim.parts = Some(rows.texture(&mut cx).clone());
            layer.resolve_parts(Some(&sim));
            layer.set_scene(&mut cx, &scene, vec![Mat4f::identity()]);
            assert_eq!(gpu.casters.borrow().revision(), stable, "LED levels and live part rows do not invalidate cascades");
        }
        layer.resolve_parts(None);
        assert_eq!(gpu.casters.borrow().revision(), stable, "resolving a different part-row mapping leaves shadows alone");
        let moved = Mat4f::translation(vec3(2.0, 0.0, 0.0));
        layer.set_scene(&mut cx, &scene, vec![moved]);
        let posed = gpu.casters.borrow().revision();
        assert_ne!(posed, stable, "update_poses moves the revision when a body pose changes");
        layer.set_scene(&mut cx, &scene, vec![moved]);
        assert_eq!(gpu.casters.borrow().revision(), posed, "the same full poses again preserve the revision");
        let mut pose = scene.boards[0].bodies[0].pose;
        pose.t[0] += mm(1.0);
        let live: Arc<[(Sel, Xform3)]> = vec![(scene.boards[0].bodies[0].sel.clone(), pose)].into();
        assert!(layer.set_live_poses(Some(&live)), "a changed live pose moves a body");
        let dragged = gpu.casters.borrow().revision();
        assert_ne!(dragged, posed, "a moved live body invalidates cascades");
        let same_live: Arc<[(Sel, Xform3)]> = live.to_vec().into();
        assert!(!layer.set_live_poses(Some(&same_live)), "equal live poses with a new identity move no body");
        assert_eq!(gpu.casters.borrow().revision(), dragged, "equal live poses preserve the revision");
        let empty: Arc<[(Sel, Xform3)]> = Vec::new().into();
        layer.set_live_poses(Some(&empty));
        assert_ne!(gpu.casters.borrow().revision(), dragged, "clearing a moved live pose restores the scene and invalidates cascades");

        let content = member.borrow().content();
        let moves_a = [Some(Mat4f::translation(vec3(0.0, 0.0, 3.0)))];
        let moves_b = [Some(Mat4f::translation(vec3(0.0, 0.0, 7.0)))];
        member.borrow_mut().set_moves(&moves_a);
        let pane_a = gpu.casters.borrow().revision();
        member.borrow_mut().set_moves(&moves_a);
        assert_eq!(gpu.casters.borrow().revision(), pane_a, "repeating a pane's moves keeps its cascade revision");
        member.borrow_mut().set_moves(&moves_b);
        assert_ne!(gpu.casters.borrow().revision(), pane_a, "a different holder pose changes the cascade revision");
        assert_eq!(member.borrow().content(), content, "holder pose changes preserve the caster content counter");
        member.borrow_mut().set_moves(&moves_a);
        assert_eq!(gpu.casters.borrow().revision(), pane_a, "returning to the first pane recovers its cascade revision");

        let mut added = (*scene).clone();
        let extra = added.boards[0].bodies[0].clone();
        added.boards[0].bodies.push(extra);
        let added = Arc::new(added);
        for (scene, property) in [(&added, "adding a body"), (&scene, "removing a body")] {
            let before = gpu.casters.borrow().revision();
            layer.requested = Some((scene.clone(), vec![moved]));
            layer.install(&mut cx, BodyUpload::build(scene, false).expect("edited caster fixture builds"), scene.clone());
            assert_ne!(gpu.casters.borrow().revision(), before, "{property} invalidates cascades at upload");
        }
        let before = gpu.casters.borrow().revision();
        member.borrow_mut().set_clip_planes(&[[1.0, 0.0, 0.0, -0.002]]);
        let cut = gpu.casters.borrow().revision();
        assert_ne!(cut, before, "changing an electronics section plane invalidates cascades");
        member.borrow_mut().set_clip_planes(&[[1.0, 0.0, 0.0, -0.002]]);
        assert_eq!(gpu.casters.borrow().revision(), cut, "publishing the same section plane preserves the revision");
        let elec = member.borrow().revision();
        state.scene_state.section.enabled = true;
        state.scene_state.section.boxed = Some(Aabb { min: vec3(0.0, 0.0, 0.0), max: vec3(0.01, 0.01, 0.01) });
        gpu.sdf.borrow_mut().set_casters(&state, &render_from_fab(), sun);
        assert_eq!(member.borrow().revision(), elec, "an SDF-only revision leaves the electronics member unchanged");
        assert_ne!(gpu.casters.borrow().revision(), cut, "SceneCasters includes the SDF layer's own revision");
    }

    #[test]
    fn led_lens_samples_live_parts_without_rebuilding_bodies() {
        use fab_elec_view::live::{LiveRows, PART_OFF};
        let (mut scene, rgb) = led_scene(true);
        // the test lens is one triangle of half a square millimetre facing up, the light's way
        let full = full_output(rgb, 0.5);
        let stated = Surface::new(fab_materials::MaterialId::lookup("gold_contact").expect("the stated material exists"));
        Arc::make_mut(&mut scene).boards[0].bodies[0].surface = Some(stated);
        let upload = BodyUpload::build(&scene, false).expect("LED scene builds");
        assert_eq!(upload.batches.len(), 2, "case and lens are shared batches");
        assert!(upload.emitting_lens, "a coloured LED lens enables live repaints");
        for batch in &upload.batches {
            assert_eq!(batch.instances.len(), 2, "LED and non-LED share each primitive");
            for placed in &batch.instances {
                let expected = if batch.lens && placed.body == 0 { full } else { [0.0; 3] };
                assert!(near(placed.instance.emit, expected),
                    "only the LED lens emits: its flux from its area against the key, in emitter_rgb(light)'s colour ({:?} against {expected:?})", placed.instance.emit);
                assert_eq!(placed.instance.part_row, -1.0, "build never bakes simulation numbering");
                if placed.body == 0 {
                    let instance = &placed.instance;
                    assert_eq!((instance.base, instance.metal, instance.translucency, instance.f0), body_look(Some(&stated)),
                        "a stated surface overrides both case and lens looks while the file keeps its lens flag");
                }
            }
        }
        let comp = |body: usize| match &scene.boards[0].bodies[body].sel {
            Sel::Comp(comp) => *comp,
            _ => panic!("fixture bodies must retain their CompRef"),
        };
        // SimLive owns an Arc<ValueIndex>; deliberately number the other part before the LED.
        let mut sim = SimLive::default();
        let index = Arc::make_mut(&mut sim.index);
        index.generation = 7;
        index.add_comp(comp(1), 0, None);
        let (k, _) = index.add_comp(comp(0), 0, None);
        assert_eq!(k, 1, "the LED is numbered at row k, not its body index");
        let mut rows = LiveRows::with_off(PART_OFF);
        rows.resize(2);
        rows.set(k, [0.7, 1.0, 0.0, 0.0]);
        let mut cx = Cx::new(Box::new(|_, _| {}));
        sim.parts = Some(rows.texture(&mut cx).clone());
        let mut layer = BodyLayer::default();
        layer.requested = Some((scene.clone(), vec![Mat4f::identity()]));
        layer.install(&mut cx, upload, scene.clone());
        layer.resolve_parts(Some(&sim));
        let sample = |placed: &PlacedBody, rows: &LiveRows| {
            let row = placed.instance.part_row;
            let brightness = if row < 0.0 { 0.0 } else { rows.row(row as usize)[1] };
            placed.instance.emit.map(|channel| channel * brightness)
        };
        for batch in &layer.batches {
            for placed in &batch.instances {
                let expected = if batch.lens && placed.body == 0 { full } else { [0.0; 3] };
                if batch.lens && placed.body == 0 {
                    assert_eq!(placed.comp, Some(comp(0)), "the LED lens retains the body's CompRef");
                    assert_eq!(placed.instance.part_row, k as f32, "glow recording resolves ValueIndex::comp to row k");
                }
                assert!(near(sample(placed, &rows), expected), "row y=1 lights only the LED lens, irrespective of row x");
            }
        }
        let hash = scene.hash;
        let builds = layer.build_requests();
        let before = BodyLiveKeys::of_sim(Some(&sim));
        rows.set(k, [0.7, 0.25, 0.0, 0.0]);
        sim.parts = Some(rows.texture(&mut cx).clone());
        sim.t = 0.01;
        sim.lights += 1;
        let after = BodyLiveKeys::of_sim(Some(&sim));
        assert_eq!(before.rows, after.rows, "row publication preserves texture and numbering");
        assert_ne!(before.lights, after.lights, "changed LED levels request a glow repaint");
        layer.set_scene(&mut cx, &scene, vec![Mat4f::identity()]);
        assert_eq!(scene.hash, hash, "changing LED brightness leaves ElecScene hash unchanged");
        assert_eq!(layer.build_requests(), builds, "changing a live row requests no BodyUpload build");
        assert!(!layer.building(), "a value-only publication leaves no body build in flight");
        for batch in &layer.batches {
            for placed in &batch.instances {
                let expected = if batch.lens && placed.body == 0 { full.map(|c| c * 0.25) } else { [0.0; 3] };
                assert!(near(sample(placed, &rows), expected), "retained instances sample changed brightness without re-resolving rows");
            }
        }

        let mut renumbered = SimLive::default();
        renumbered.parts = sim.parts.clone();
        let index = Arc::make_mut(&mut renumbered.index);
        index.generation = 8;
        index.add_comp(comp(0), 0, None);
        assert_ne!(after.rows, BodyLiveKeys::of_sim(Some(&renumbered)).rows,
            "a new numbering re-records glow even with the same texture");
        layer.resolve_parts(Some(&renumbered));
        let lens = layer.batches.iter().find(|batch| batch.lens).unwrap();
        assert_eq!(lens.instances[0].instance.part_row, 0.0, "the next recording takes the LED's new row");
        assert_eq!(lens.instances[1].instance.part_row, -1.0, "an unnumbered component resolves to -1");
        layer.resolve_parts(None);
        assert!(layer.batches.iter().flat_map(|batch| &batch.instances).all(|p| p.instance.part_row == -1.0),
            "without ElecLive every part row is -1");
        assert_eq!(layer.build_requests(), builds, "renumbering also reuses body geometry");
    }

    #[test]
    fn an_emitter_glows_through_its_lens_only() {
        let (scene, rgb) = led_scene(false);
        let upload = BodyUpload::build(&scene, false).expect("older LED model builds");
        assert_eq!(upload.batches.len(), 2, "a model without a lens still draws both primitives");
        assert!(upload.batches.iter().all(|batch| !batch.lens), "only the exact file material name lens marks a lens");
        assert!(!upload.emitting_lens, "no lens means no live repaint loop");
        assert!(upload.batches.iter().flat_map(|batch| &batch.instances).all(|p| p.instance.emit == [0.0; 3]),
            "an emitter never falls back to glowing the case or a differently named material");

        let mut generated = (*scene).clone();
        for body in &mut generated.boards[0].bodies {
            body.mesh = MeshRef::Box { min: [0; 3], max: [mm(1.0); 3] };
            body.surface = None;
        }
        let upload = BodyUpload::build(&generated, false).expect("generated emitter body builds");
        assert_eq!(upload.batches.len(), 3, "a generated emitter's two batches stay separate from a non-emitter with the same mesh");
        assert!(upload.emitting_lens, "a generated emitter's top lens enables live repaints");
        let lens = upload.batches.iter().find(|batch| batch.lens).expect("the generated emitter has a lens batch");
        // the generated 1 mm cube's top is one square millimetre
        assert!(lens.instances.iter().all(|p| p.body == 0 && near(p.instance.emit, full_output(rgb, 1.0))),
            "only the generated emitter's lens instances emit: the flux from its top's area against the key");
        assert!(lens.mesh.indices.chunks_exact(3).all(|triangle|
            triangle.iter().all(|&index| lens.mesh.vertices[index as usize * BODY_VERTEX_FLOATS + 6] > 0.5)),
            "every lens triangle has three upward body-frame normals");
        let surface = Surface::new(MaterialId::lookup("epoxy_lens_diffused").expect("the LED lens material exists"));
        for placed in &lens.instances {
            let instance = &placed.instance;
            assert_eq!((instance.base, instance.metal, instance.translucency, instance.f0), body_look(Some(&surface)),
                "the generated lens uses the diffused epoxy lens material");
        }
        let case = upload.batches.iter().find(|batch| !batch.lens && batch.instances.iter().any(|p| p.body == 0))
            .expect("the generated emitter retains a non-lens case batch");
        assert!(case.mesh.indices.chunks_exact(3).all(|triangle|
            triangle.iter().any(|&index| case.mesh.vertices[index as usize * BODY_VERTEX_FLOATS + 6] <= 0.5)),
            "the generated case excludes every top lens triangle");
        assert!(upload.batches.iter().filter(|batch| !batch.lens).flat_map(|batch| &batch.instances)
            .all(|p| p.instance.emit == [0.0; 3]), "generated sides, bottom and non-emitters emit nothing");
        for batch in [case, lens] {
            let vertex_count = batch.mesh.vertices.len() / BODY_VERTEX_FLOATS;
            assert!(batch.mesh.indices.iter().all(|&index| (index as usize) < vertex_count),
                "each split primitive indexes only its own vertices");
            assert_eq!(batch.mesh.indices.iter().copied().collect::<HashSet<_>>().len(), vertex_count,
                "each split primitive retains only vertices used by its triangles");
        }
        let ordinary: Vec<_> = upload.batches.iter().filter(|batch| batch.instances.iter().any(|p| p.body == 1)).collect();
        assert_eq!(ordinary.len(), 1, "a generated non-emitter keeps one batch beside an emitter with the same mesh");
        assert!(!ordinary[0].lens, "the generated non-emitter's batch has no lens");

        generated.boards[0].bodies[0].emitter = None;
        let upload = BodyUpload::build(&generated, false).expect("generated non-emitter bodies build");
        assert_eq!(upload.batches.len(), 1, "generated non-emitters share one unchanged batch");
        assert!(!upload.batches[0].lens && !upload.emitting_lens, "generated non-emitters have no lens or live repaint loop");
        assert!(upload.batches[0].instances.iter().all(|p| p.instance.emit == [0.0; 3]),
            "generated non-emitters emit nothing");
    }

    #[test]
    fn body_transforms_and_appearance() {
        use fab_elec_core::{Contour, P};

        let turn = Xform3::axis_angle([mm(3.0), mm(-2.0), mm(1.6)], [0.0, 0.0, 1.0], Angle::QUARTER);
        let flip = Xform3::flipped_over([mm(-1.0), mm(4.0), mm(-0.2)]);
        for transform in [turn, flip] {
            for p in [[0.0, 0.0, 0.0], [1.0, 2.0, 3.0], [-0.5, 0.25, 1.6]] {
                let expected = transform.apply_f(p.map(|v| v * 1e6)).map(|v| (v * 1e-6) as f32);
                let actual = xform_mat(&transform).transform_vec4(vec4(p[0] as f32, p[1] as f32, p[2] as f32, 1.0));
                for (a, e) in [actual.x, actual.y, actual.z].into_iter().zip(expected) {
                    assert!((a - e).abs() < 1e-5, "matrix must agree with apply_f after nm-to-mm conversion: {transform:?}, {p:?}");
                }
                assert_eq!(actual.w, 1.0, "point transform must preserve homogeneous W");
            }
        }
        let both = Mat4f::mul(&xform_mat(&turn), &xform_mat(&flip));
        let origin = both.transform_vec4(vec4(0.0, 0.0, 0.0, 1.0));
        let top = both.transform_vec4(vec4(0.0, 0.0, 1.0, 1.0));
        assert!((top.x - origin.x).abs() < 1e-6 && (top.y - origin.y).abs() < 1e-6 && (top.z - origin.z + 1.0).abs() < 1e-6,
            "board * bottom body must point the body's +Z toward plate -Z");
        let composed = turn.then(&flip).apply_f([0.0; 3]).map(|v| (v * 1e-6) as f32);
        for (a, e) in [origin.x, origin.y, origin.z].into_iter().zip(composed) {
            assert!((a - e).abs() < 1e-5, "matrix composition must use Xform3::then's child-first order");
        }

        let (scene, _) = led_scene(true);
        let mut scene = (*scene).clone();
        let board = &mut scene.boards[0];
        board.outline = vec![Contour::rect(P::ZERO, P::mm(10.0, 6.0), 0)];
        board.thickness = mm(1.6);
        let top_pose = Xform3::translation([mm(2.0), mm(1.0), board.thickness]);
        board.bodies[0].pose = top_pose;
        board.bodies[1].pose = Xform3::new([mm(2.0), mm(1.0), 0], [0.0, 0.0, 1.0, 0.0]);
        let mask = look_of(&board.art.stackup).mask;
        let scene = Arc::new(scene);
        let upload = BodyUpload::build(&scene, false).expect("seated bodies build");
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut layer = BodyLayer::default();
        layer.install(&mut cx, upload, scene.clone());
        layer.set_scene(&mut cx, &scene, vec![Mat4f::identity()]);
        assert_eq!(layer.board_boxes, [Some([0.0, 0.0, 10.0, 6.0])],
            "scene setup caches the outer contour box in board mm");
        let check_seat = |layer: &BodyLayer, body: usize, expected: [f32; 4], property: &str| {
            let mut found = false;
            for placed in layer.batches.iter().flat_map(|batch| &batch.instances).filter(|p| p.body == body) {
                found = true;
                for (actual, expected) in placed.instance.seat.into_iter().zip(expected) {
                    assert!((actual - expected).abs() < 1e-5, "{property}: body-frame box coordinate {actual} must be {expected}");
                }
                assert!(placed.instance.seat_look[3].abs() < 1e-5,
                    "{property}: the seated board face has zero height in the body frame");
                assert!((placed.instance.seat_thickness - 1.6).abs() < 1e-5,
                    "{property}: the board's thickness rides with the seat, for a through-hole body's far side");
                assert_eq!(placed.instance.seat_look[..3], mask[..3],
                    "{property}: the near reflection retains the board mask's linear albedo");
            }
            assert!(found, "{property}: the posed body has instances");
        };
        check_seat(&layer, 0, [-2.0, -1.0, 8.0, 5.0], "top body sees the board box shifted by its XY position");
        check_seat(&layer, 1, [-8.0, -1.0, 2.0, 5.0], "bottom body sees mirrored X and sits on the bottom face");

        let poses: Arc<[(Sel, Xform3)]> = vec![(scene.boards[0].bodies[0].sel.clone(),
            Xform3::axis_angle(top_pose.t, [0.0, 0.0, 1.0], Angle::QUARTER))].into();
        assert!(layer.set_live_poses(Some(&poses)), "a live quarter turn updates the seated body");
        check_seat(&layer, 0, [-1.0, -8.0, 5.0, 2.0], "a live quarter turn swaps the board box axes");
        layer.update_poses();
        check_seat(&layer, 0, [-1.0, -8.0, 5.0, 2.0], "full re-posing preserves the live quarter turn's board box");
        layer.clear_live();
        layer.update_poses();
        check_seat(&layer, 0, [-2.0, -1.0, 8.0, 5.0], "clearing the live turn restores the scene's board box");

        let empty = ([1.0, 1.0, -1.0, -1.0], 0.0);
        assert_eq!(seat_of(None, 1.6, &xform_mat(&top_pose)), empty,
            "a missing board outline disables near reflection");
        let tilted = Xform3::axis_angle(top_pose.t, [1.0, 0.0, 0.0], Angle::QUARTER);
        assert_eq!(seat_of(layer.board_boxes[0], 1.6, &xform_mat(&tilted)), empty,
            "a tilted body disables near reflection when the face corners differ in height");
    }

    /// A part's mesh file draws as one batch per resolved material, shared by every body of the
    /// same class that names the file; an unreadable file is skipped, never a failed build.
    #[test]
    fn mesh_file_bodies_draw_one_batch_per_material() {
        use fab_elec_import::{glb::write_glb, Material, MeshBuilder, Normals};
        use fab_elec_mech::{scene::scene_of, Pose};
        use fab_materials::part_look::{resolve, FileMaterial, Place};
        let mut b = MeshBuilder::new();
        let body = b.add_material(Material { base_color: [0.2, 0.2, 0.2, 1.0], ..Material::named("body") });
        let lead = b.add_material(Material { base_color: [0.9, 0.9, 0.9, 1.0], metallic: 1.0, ..Material::named("lead") });
        let crease = Normals::Crease { domain: 0, angle: 0.5 };
        assert!(b.polygon(body, &[[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 1.0, 0.0], [0.0, 1.0, 0.0]], crease));
        assert!(b.polygon(lead, &[[2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 1.0, 0.0]], crease));
        let dir = std::env::temp_dir().join(format!("fab-shell-mesh-bodies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let glb = dir.join("part.glb");
        std::fs::write(&glb, write_glb(&b.finish())).expect("write the mesh");

        let mut scene = scene_of(&fab_elec_fixtures::ledctl(), &Pose::default());
        let bodies = &mut scene.boards[0].bodies;
        assert!(bodies.len() >= 3, "the fixture has bodies to swap");
        bodies[0].mesh = MeshRef::Mesh(glb.display().to_string());
        bodies[0].class = PartClass::Other;
        bodies[1].mesh = MeshRef::Mesh(glb.display().to_string());
        bodies[1].class = PartClass::Other;
        let stated = Surface::new(fab_materials::MaterialId::lookup("gold_contact").expect("the stated material exists"));
        bodies[1].surface = Some(stated);
        bodies[2].mesh = MeshRef::Mesh(dir.join("missing.glb").display().to_string());
        let upload = BodyUpload::build(&scene, false).expect("builds");
        let file: Vec<_> = upload.batches.iter().filter(|b| b.instances.iter().any(|p| p.body < 2)).collect();
        assert_eq!(file.len(), 2, "one batch per material of the file");
        let place = Place { lo: [0.0; 3], hi: [2.0, 1.0, 0.0], body_lo: [0.0; 3], body_hi: [3.0, 1.0, 0.0], area_share: 0.8 };
        let materials = [
            FileMaterial { name: "body", base: [0.2; 3], alpha: 1.0, metallic: 0.0, roughness: 0.5, place },
            FileMaterial { name: "lead", base: [0.9; 3], alpha: 1.0, metallic: 1.0, roughness: 0.5,
                place: Place { lo: [2.0, 0.0, 0.0], hi: [3.0, 1.0, 0.0], area_share: 0.2, ..place } },
        ];
        for (batch, material) in file.iter().zip(materials) {
            let bodies: Vec<usize> = batch.instances.iter().map(|p| p.body).collect();
            assert_eq!(bodies, [0, 1], "both bodies naming the file share its batches");
            let instance = &batch.instances[0].instance;
            let resolved = resolve(&material, PartClass::Other).surface;
            assert_eq!((instance.base, instance.metal, instance.translucency, instance.f0), body_look(Some(&resolved)),
                "each batch draws its resolved material, including roughness, translucency and reflectance");
            let instance = &batch.instances[1].instance;
            assert_eq!((instance.base, instance.metal, instance.translucency, instance.f0), body_look(Some(&stated)),
                "every shared file batch uses the stated surface for the body that declares it");
            assert_ne!(body_look(Some(&stated)), body_look(Some(&resolved)),
                "the stated look differs from each inferred file material");
        }
        assert_eq!(upload.skipped, 1, "the missing file is skipped");
        let _ = std::fs::remove_dir_all(&dir);
    }
