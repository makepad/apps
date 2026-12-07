
    #![allow(clippy::unwrap_used)]
    use super::*;
    use solidcore::topology::trimming_tools::face_uv_curves_present;

    /// A 10 mm cube united with a cylinder of radius 4 standing on its x = 10 face: the
    /// kernel's union, whose new faces have no UV trim curves yet.
    fn united(k: &mut Kernel) -> Brep {
        let bx = primitives::create_box(k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let cyl = primitives::create_cylinder(k, Vec3::new(10.0, 5.0, 0.0), 4.0, 10.0).unwrap();
        solidcore::boolean::api_brep::boolean_union(k, bx, cyl).unwrap()
    }

    /// A result built on a counted copy is installed while the body is as the copy found it,
    /// and refused, both bodies untouched, once anything has opened the body to change since.
    #[test]
    fn a_result_built_on_a_copy_is_installed_only_on_the_body_it_was_copied_from() {
        let mut k = Kernel::default();
        let faces = |b: &Body| b.lock().face_list().len();
        let body = Body::from_kernel(
            primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap(),
        );
        let (copy, seen) = body.copy_counted().unwrap();
        let built = Body::from_kernel(united(&mut k));
        let built_faces = faces(&built);
        assert_ne!(built_faces, faces(&copy));
        assert!(body.take_from_unchanged(&built, seen));
        assert_eq!(faces(&body), built_faces);

        // another call opens the body to change after the copy: the stale result is refused
        let (_, seen) = body.copy_counted().unwrap();
        {
            let mut g = body.lock();
            let _: &mut Brep = &mut g;
        }
        let stale =
            Body::from_kernel(primitives::create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0).unwrap());
        assert!(!body.take_from_unchanged(&stale, seen));
        assert_eq!(faces(&body), built_faces);
        assert_eq!(faces(&stale), 6);
    }

    /// The faces of `b` without their UV trims.
    fn lacking(b: &Brep) -> usize {
        b.face_list()
            .iter()
            .filter(|&&f| !face_uv_curves_present(b, f).unwrap())
            .count()
    }

    /// The trims `b` lacks, counted as the builds that give a copy of it its missing trims.
    fn missing_builds(k: &Kernel, b: &Brep) -> u64 {
        let mut copy = b.clone_standing_for_self().unwrap();
        let before = k.work_counters.uv_trim_builds();
        create_missing_uv_trim_curves(k, &mut copy).unwrap();
        k.work_counters.uv_trim_builds() - before
    }

    /// One proof of `b` ([`prove_naming`]), which must hold, with the UV trims it built and the
    /// certified trim bounds it computed.
    fn proved(k: &mut Kernel, b: &mut Brep) -> (u64, u64) {
        let w = |k: &Kernel| {
            (
                k.work_counters.uv_trim_builds(),
                k.work_counters.trim_deviation_bounds(),
            )
        };
        let before = w(k);
        assert_eq!(prove_naming(k, b).unwrap().err(), None);
        let after = w(k);
        (after.0 - before.0, after.1 - before.1)
    }

    /// #21105: the proof of a body that lacks UV trims gives it its trims once, before its
    /// validity check, so the check runs on the body: the first proof builds each missing trim
    /// once, and a repeat proof builds none and computes no trim bound. For a boolean's result,
    /// and for the same body read from its record with no use's pcurve
    /// (`to_kernel_with_bare_uses`: a record's pcurves become the body's trims, a bare use has
    /// none).
    #[test]
    fn a_proof_builds_each_missing_trim_once() {
        let mut k = Kernel::default();
        let result = united(&mut k);
        let (record, _) =
            to_record(&mut k, &mut result.clone_standing_for_self().unwrap()).unwrap();
        let mut bare = Vec::new();
        for (f, face) in record.faces.iter().enumerate() {
            for (l, lp) in face.loops.iter().enumerate() {
                if let solidcore_record::brep::Loop::Edges { edges } = lp {
                    for p in 0..edges.len() {
                        let at = |i: usize| u32::try_from(i).unwrap();
                        bare.push((at(f), at(l), at(p)));
                    }
                }
            }
        }
        let (read, _) =
            solidcore_convert::brep::to_kernel_with_bare_uses(&mut k, &record, true, &bare)
                .unwrap();
        for (name, mut b) in [("boolean", result), ("record", read)] {
            assert!(lacking(&b) > 0, "{name}: the body already has every trim");
            let needed = missing_builds(&k, &b);
            assert!(needed > 0, "{name}");
            let (builds, _) = proved(&mut k, &mut b);
            assert_eq!(builds, needed, "{name}: the first proof's trim builds");
            assert_eq!(lacking(&b), 0, "{name}: the proof left faces without trims");
            assert_eq!(proved(&mut k, &mut b), (0, 0), "{name}: the repeat proof");
        }
    }

    /// #24499: a ray fire keeps the B-rep cache it made beside the body for the next, also when
    /// its solve prepared the union's missing UV trims; the rays fired over the kept cache answer
    /// as each fired at a fresh union of its own (no trims, no kept cache), again on a second
    /// pass; and any other mutable access drops the kept cache, as it drops the proof.
    #[test]
    fn a_ray_fire_keeps_its_search_structure_until_the_body_changes() {
        let mut k = Kernel::default();
        let body = Body::new(united(&mut k));
        assert!(
            lacking(&body.lock()) > 0,
            "the union already has every trim"
        );
        assert!(!body.keeps_rays());
        let order = body.own_order();
        let rays = [
            ([3.0, 4.0, 20.0], [0.0, 0.0, -1.0]),
            ([12.0, 5.0, 20.0], [0.0, 0.0, -1.0]),
            ([30.0, 5.0, 5.0], [-1.0, 0.0, 0.0]),
            ([-20.0, 5.0, 5.0], [1.0, 0.0, 0.0]),
            ([50.0, 50.0, 20.0], [0.0, 0.0, -1.0]),
        ];
        let kept = body.fire_rays(&order, &rays).unwrap();
        assert!(body.keeps_rays());
        assert!(
            kept.iter().filter(|r| matches!(r, Ok(Some(_)))).count() >= 4,
            "{kept:?}"
        );
        let fresh: Vec<_> = rays
            .iter()
            .map(|&(o, d)| {
                let one = Body::new(united(&mut k));
                let one_order = one.own_order();
                one.fire_ray(&one_order, o, d)
            })
            .collect();
        assert_eq!(kept, fresh);
        assert_eq!(body.fire_rays(&order, &rays).unwrap(), kept);
        assert!(body.keeps_rays());
        {
            let mut g = body.lock();
            let _: &mut Brep = &mut g;
        }
        assert!(!body.keeps_rays(), "a mutable access drops the kept cache");
        assert_eq!(body.fire_rays(&order, &rays).unwrap(), kept);
    }

    /// #24499: the state a kept ray cache is checked against moves when a UV trim is made
    /// (`create_missing_uv_trim_curves`, as a ray's solve makes the trims it needs) and when an
    /// edge's or a vertex's tolerance is raised (as attaching a trim may raise them), and stays
    /// while nothing changes.
    #[test]
    fn the_ray_state_moves_with_a_trim_made_or_a_tolerance_raised() {
        let mut k = Kernel::default();
        let mut b = united(&mut k);
        assert!(lacking(&b) > 0, "the union already has every trim");
        let bare = RayState::of(&b);
        assert_eq!(RayState::of(&b), bare);
        give_missing_trims(&k, &mut b).unwrap();
        let trimmed = RayState::of(&b);
        assert!(trimmed.trims > bare.trims, "{} trims", trimmed.trims);
        assert_ne!(trimmed, bare);
        let e = b.edges().ids().next().unwrap();
        b.edge_mut(e).unwrap().tolerance += 1e-3;
        let raised = RayState::of(&b);
        assert_ne!(raised, trimmed, "an edge's tolerance raised");
        let v = b.vertices().ids().next().unwrap();
        b.vertex_mut(v).unwrap().tolerance += 1e-3;
        assert_ne!(RayState::of(&b), raised, "a vertex's tolerance raised");
    }

    /// #24499: each ray fired over the cache the body keeps answers as the same ray fired at a
    /// copy of the body as it stands just before it, which makes its own cache (as every ray
    /// fire did before the cache was kept), while the rays' solves make the union's missing UV
    /// trims; after a second pass, which needs no new trim, the kept cache fits the body, so
    /// the rays after it walk it again.
    #[test]
    fn a_kept_ray_cache_answers_as_one_made_for_the_body_as_it_stands() {
        let mut k = Kernel::default();
        let body = Body::new(united(&mut k));
        let order = body.own_order();
        let rays = [
            ([3.0, 4.0, 20.0], [0.0, 0.0, -1.0]),
            ([12.0, 5.0, 20.0], [0.0, 0.0, -1.0]),
            ([10.0, 9.0, 20.0], [0.0, 0.0, -1.0]),
            ([30.0, 5.0, 5.0], [-1.0, 0.0, 0.0]),
            ([14.0, -20.0, 10.0], [0.0, 1.0, 0.0]),
            ([-20.0, 5.0, 5.0], [1.0, 0.0, 0.0]),
        ];
        for pass in 0..2 {
            for &(o, d) in &rays {
                let now = body.lock().clone_standing_for_self().unwrap();
                let fresh = Body::new(now);
                let fresh_order = fresh.own_order();
                assert_eq!(
                    body.fire_ray(&order, o, d),
                    fresh.fire_ray(&fresh_order, o, d),
                    "pass {pass}, ray from {o:?}"
                );
            }
        }
        assert!(body.kept_rays_fit(), "the second pass changed the body");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
