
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

    /// An edit that is rolled back leaves the body's count of changes as it was: a result built
    /// on a copy counted before it, on another thread, is still installed. An edit that is kept
    /// moves the count, and such a result is refused.
    #[test]
    fn a_rolled_back_edit_on_another_thread_leaves_a_copy_installable() {
        let mut k = Kernel::default();
        let faces = |b: &Body| b.lock().face_list().len();
        let body = Body::from_kernel(
            primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap(),
        );
        let before = body.edits_now();
        let (_, seen) = body.copy_counted().unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                // the B-rep lent to the edit (open to change), which refuses: rolled back
                let r: Result<()> = with_body("on purpose: refused", &body, |_, _| {
                    Err(SolidError::invalid_input("test", "refused"))
                });
                assert!(r.is_err());
            })
            .join()
            .unwrap();
        });
        assert_eq!(body.edits_now(), before, "rolled back: the count as it was");
        let built = Body::from_kernel(united(&mut k));
        let built_faces = faces(&built);
        assert!(body.take_from_unchanged(&built, seen));
        assert_eq!(faces(&body), built_faces);

        // a kept edit on another thread: the count moves, a result on the older copy is refused
        let (_, seen) = body.copy_counted().unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                let r: Result<()> = with_body("kept", &body, |_, _| Ok(()));
                assert!(r.is_ok());
            })
            .join()
            .unwrap();
        });
        let stale =
            Body::from_kernel(primitives::create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0).unwrap());
        assert!(!body.take_from_unchanged(&stale, seen));
        assert_eq!(faces(&body), built_faces);
    }

    /// Under [`expecting_unchanged`], an edit of a body another call changed since the count
    /// expected is not kept and answers [`Error::ChangedMeanwhile`], the body as the other call
    /// left it; on the body as expected it is kept, and once kept nothing more is expected.
    #[test]
    fn an_edit_expecting_an_unchanged_body_answers_changed_meanwhile_after_another_edit() {
        let mut k = Kernel::default();
        let body = Body::from_kernel(
            primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap(),
        );
        let expected = body.edits_now();
        // another thread changes the body (a kept edit)
        std::thread::scope(|s| {
            s.spawn(|| {
                let r: Result<()> = with_body("the other edit", &body, |_, _| Ok(()));
                assert!(r.is_ok());
            })
            .join()
            .unwrap();
        });
        let after_other = body.edits_now();
        assert_ne!(after_other, expected);
        let r: Result<()> = expecting_unchanged(&body, expected, || {
            with_body("the retry", &body, |_, _| Ok(()))
        });
        assert_eq!(r, Err(Error::ChangedMeanwhile));
        assert_eq!(
            body.edits_now(),
            after_other,
            "not kept: the body as the other call left it"
        );
        // a result built on a copy is not installed either
        let (_, seen) = body.copy_counted().unwrap();
        let other =
            Body::from_kernel(primitives::create_box(&mut k, Vec3::ZERO, 1.0, 1.0, 1.0).unwrap());
        assert!(!expecting_unchanged(&body, expected, || body.take_from_unchanged(&other, seen)));
        assert_eq!(body.lock().face_list().len(), 6);

        // on the body as expected: kept, and nothing more is expected after the first kept edit
        let now = body.edits_now();
        let r: Result<()> = expecting_unchanged(&body, now, || {
            with_body("first", &body, |_, _| Ok(()))?;
            with_body("second", &body, |_, _| Ok(()))
        });
        assert_eq!(r, Ok(()));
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

    /// A plate 60 x 20 x 8 with `holes` blind holes of radius 2 and depth 5 along x, 8 apart,
    /// cut into its top: the many-faced body a hole callout fires its rays at.
    fn holed_plate(k: &mut Kernel, holes: usize) -> Brep {
        let mut plate = primitives::create_box(k, Vec3::ZERO, 60.0, 20.0, 8.0).unwrap();
        for i in 0..holes {
            let at = Vec3::new(6.0 + 8.0 * i as f64, 10.0, 3.0);
            let hole = primitives::create_cylinder(k, at, 2.0, 6.0).unwrap();
            plate = solidcore::boolean::api_brep::boolean_difference(k, plate, hole).unwrap();
        }
        plate
    }

    /// A ray over the B-rep lent copy on write ([`Brep::with_rollback_on_write`], as
    /// `face_hit_by_ray` lends it) answers as the same ray over the B-rep snapshotted first
    /// ([`Brep::with_rollback`], before #28100's follow-up), and leaves the B-rep exactly as
    /// that one does, kept and refused: on a box, the union whose rays make trims, a plate
    /// with seven blind holes, and the box and the plate with every UV trim dropped (each
    /// ray's solve makes trims, attaching each may raise tolerances and fill gap caches). Once
    /// the trims a ray reads are made, a kept ray writes nothing (no snapshot is taken) on the
    /// box, the union and the plate, one along a face too: its coincident stretch is
    /// classified by `point_3d_classify`, which reuses the face's trimmed cache its surface
    /// keeps without a write. (On the stripped bodies rays still write on the second pass:
    /// answered and put back the same, only not cheaper.)
    /// The same for the whole ray fire `fire_ray` runs (`ray_fire_kept`: the solve, the tie
    /// on a shared edge and the start point's region by `local_curve_sector`), where a kept
    /// ray that meets a face away from its edges writes nothing either; one that meets an
    /// edge or a vertex sectors it radially, which may write.
    #[test]
    fn a_ray_lent_copy_on_write_answers_and_leaves_the_body_as_one_snapshotted_first() {
        use solidcore::query::brep::{BrepQuery, Ray};
        use solidcore::topology::BrepEdit;
        // origin, direction, whether the ray lies along a face
        type Rays = Vec<([f64; 3], [f64; 3], bool)>;
        fn stripped(mut b: Brep) -> Brep {
            let uses: Vec<_> = b.edgeuses().ids().collect();
            for eu in uses {
                b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
            }
            b
        }
        // the B-rep's value, its caches left out (a snapshot's start empty)
        fn value(b: &Brep) -> String {
            format!("{:?}", b.snapshot().unwrap())
        }
        fn fire(
            k: &Kernel,
            mut b: BrepEdit<'_>,
            slot: &mut Option<RayCache>,
            ray: Ray,
        ) -> solidcore::Result<(Option<String>, bool)> {
            let query = BrepQuery::of_brep(&b);
            let (cache, faces) =
                RayCache::kept_with_faces(slot, k, &b, query.effective_identity().keys)?;
            let hit = query.first_face_hit_in(k, &mut b, cache, faces, ray)?;
            Ok((hit.map(|h| format!("{h:?}")), b.wrote()))
        }
        // the whole ray fire, as `fire_ray` runs it; and whether it met a face
        fn fire_all(
            k: &Kernel,
            mut b: BrepEdit<'_>,
            slot: &mut Option<RayCache>,
            ray: Ray,
        ) -> solidcore::Result<(Option<String>, bool)> {
            use solidcore::geom::tol::{brep_zone_tol_3d, SmallTopoType};
            use solidcore::intersect::point_class::PointClassType;
            let tol = brep_zone_tol_3d(k, &b, SmallTopoType::NormalSize);
            let query = BrepQuery::of_brep(&b);
            let identity = query.effective_identity();
            let (cache, faces) = RayCache::kept_with_faces(slot, k, &b, identity.keys)?;
            let fired = solidcore::topology::brep::p2::ray_fire_kept(
                k,
                b.reborrow(),
                identity.brep_id,
                cache,
                faces,
                identity.keys,
                identity.owner_of,
                ray.origin(),
                ray.direction(),
                tol,
                None,
            )?;
            let on_face = fired.intersection.point_class() == PointClassType::Face;
            Ok((Some(format!("{fired:?} face {on_face}")), b.wrote()))
        }
        let mut k = Kernel::default();
        let down = [0.0, 0.0, -1.0];
        let box_rays: Rays = vec![
            ([3.0, 4.0, 20.0], down, false),
            ([10.0, 4.0, 20.0], down, true),
            ([0.0, 0.0, 20.0], down, true),
            ([-5.0, 0.0, 10.0], [1.0, 0.0, 0.0], true),
            ([20.0, 20.0, 20.0], [-1.0, -1.0, -1.0], false),
            ([50.0, 50.0, 20.0], down, false),
        ];
        let plate_rays: Rays = (0..7)
            .flat_map(|i| {
                let x = 6.0 + 8.0 * f64::from(i);
                [
                    ([x, 10.0, 20.0], down, false),
                    ([x + 2.0, 10.0, 20.0], down, true),
                    ([x, 10.0, 6.0], [1.0, 0.0, 0.0], false),
                ]
            })
            .chain([([-5.0, 10.0, 4.0], [1.0, 0.0, 0.0], false)])
            .collect();
        let bx = primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let plate = holed_plate(&mut k, 7);
        let bodies: Vec<(&str, Brep, Rays)> = vec![
            (
                "box",
                bx.clone_standing_for_self().unwrap(),
                box_rays.clone(),
            ),
            (
                "union",
                united(&mut k),
                vec![
                    ([3.0, 4.0, 20.0], down, false),
                    ([12.0, 5.0, 20.0], down, false),
                    ([10.0, 9.0, 20.0], down, true),
                    ([30.0, 5.0, 5.0], [-1.0, 0.0, 0.0], false),
                ],
            ),
            (
                "plate",
                plate.clone_standing_for_self().unwrap(),
                plate_rays.clone(),
            ),
            ("stripped box", stripped(bx), box_rays),
            ("stripped plate", stripped(plate), plate_rays),
        ];
        let mut wrote_some = false;
        let mut wrote_again = Vec::new();
        for (name, brep, rays) in bodies {
            for (all, keep) in [(false, true), (false, false), (true, true), (true, false)] {
                let fire = if all { fire_all } else { fire };
                let mut cow = brep.clone_standing_for_self().unwrap();
                let mut snap = brep.clone_standing_for_self().unwrap();
                assert_eq!(value(&cow), value(&snap), "{name}: two copies differ");
                let start = value(&cow);
                let (mut cow_slot, mut snap_slot) = (None, None);
                for pass in 0..2 {
                    for &(o, d, _along) in &rays {
                        let ray =
                            Ray::new(Vec3::new(o[0], o[1], o[2]), Vec3::new(d[0], d[1], d[2]))
                                .unwrap();
                        let lazy = cow
                            .with_rollback_on_write(|b| fire(&k, b, &mut cow_slot, ray), |_| keep);
                        let first = snap.with_rollback(
                            |b| fire(&k, BrepEdit::new(b), &mut snap_slot, ray),
                            |_| keep,
                        );
                        let at = format!(
                            "{name}, fire_ray {all}, keep {keep}, pass {pass}, ray {o:?} {d:?}"
                        );
                        let wrote = lazy.as_ref().is_ok_and(|r| r.1);
                        wrote_some |= wrote;
                        assert_eq!(
                            lazy.as_ref().map(|r| &r.0).map_err(ToString::to_string),
                            first.as_ref().map(|r| &r.0).map_err(ToString::to_string),
                            "{at}"
                        );
                        assert_eq!(value(&cow), value(&snap), "{at}: the B-reps differ");
                        if !keep {
                            assert_eq!(value(&cow), start, "{at}: not put back");
                        }
                        // (a whole ray fire that meets an edge or a vertex sectors it radially)
                        let off_face = all
                            && lazy.as_ref().is_ok_and(|r| {
                                r.0.as_deref().is_some_and(|h| h.ends_with("face false"))
                            });
                        if keep && pass == 1 && wrote && !off_face && !name.starts_with("stripped")
                        {
                            wrote_again.push(at);
                        }
                    }
                }
            }
        }
        assert!(
            wrote_again.is_empty(),
            "kept rays wrote again: {wrote_again:#?}"
        );
        assert!(
            wrote_some,
            "no ray made a lazy edit: the write path is untested"
        );
    }

    /// A ray whose solve makes trims or raises tolerances keeps the face caches of the faces
    /// whose [`FaceInputs`] it left as they were, and each later ray fire (`fire_ray`'s whole
    /// fire, `ray_fire_kept`) over them answers, and leaves the B-rep, as the same fire over a
    /// copy of the B-rep as it stands just before it with no cache kept (every face cache
    /// built now): on the union and a plate with seven blind holes, with and without their
    /// UV trims. On the stripped bodies faces keep their caches across a change, and the
    /// second pass builds no face cache again, so a ray that meets a face away from its
    /// edges writes nothing then.
    #[test]
    fn face_caches_kept_across_a_trim_on_other_faces_answer_as_caches_built_now() {
        use solidcore::geom::tol::{brep_zone_tol_3d, SmallTopoType};
        use solidcore::intersect::point_class::PointClassType;
        use solidcore::query::brep::BrepQuery;
        use solidcore::topology::BrepEdit;
        fn stripped(mut b: Brep) -> Brep {
            let uses: Vec<_> = b.edgeuses().ids().collect();
            for eu in uses {
                b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
            }
            b
        }
        // the B-rep's value: of a copy, as the fresh side is one (a copy leaves out the
        // notification identities and progress tag the B-rep has issued)
        fn value(b: &Brep) -> String {
            format!(
                "{:?}",
                b.clone_standing_for_self().unwrap().snapshot().unwrap()
            )
        }
        // the whole ray fire, its answer, whether it met a face, whether it wrote, and how
        // many face caches it found kept across a change of the B-rep's state
        fn fire_all(
            k: &Kernel,
            b: &mut Brep,
            slot: &mut Option<RayCache>,
            o: [f64; 3],
            d: [f64; 3],
        ) -> (String, bool, bool, usize) {
            let changed = slot.as_ref().is_some_and(|c| c.state != RayState::of(b));
            let tol = brep_zone_tol_3d(k, b, SmallTopoType::NormalSize);
            let query = BrepQuery::of_brep(b);
            let identity = query.effective_identity();
            let (cache, faces) = RayCache::kept_with_faces(slot, k, b, identity.keys).unwrap();
            let retained = if changed { faces.kept_faces().len() } else { 0 };
            let mut edit = BrepEdit::new(b);
            let fired = solidcore::topology::brep::p2::ray_fire_kept(
                k,
                edit.reborrow(),
                identity.brep_id,
                cache,
                faces,
                identity.keys,
                identity.owner_of,
                Vec3::new(o[0], o[1], o[2]),
                Vec3::new(d[0], d[1], d[2]),
                tol,
                None,
            );
            let wrote = edit.wrote();
            let on_face = fired
                .as_ref()
                .is_ok_and(|f| f.intersection.point_class() == PointClassType::Face);
            (
                format!("{:?}", fired.map_err(|e| e.to_string())),
                on_face,
                wrote,
                retained,
            )
        }
        let mut k = Kernel::default();
        let down = [0.0, 0.0, -1.0];
        let plate_rays: Vec<([f64; 3], [f64; 3])> = (0..7)
            .flat_map(|i| {
                let x = 6.0 + 8.0 * f64::from(i);
                [
                    ([x, 10.0, 20.0], down),
                    ([x + 2.0, 10.0, 20.0], down),
                    ([x, 10.0, 6.0], [1.0, 0.0, 0.0]),
                ]
            })
            .chain([([-5.0, 10.0, 4.0], [1.0, 0.0, 0.0])])
            .collect();
        let union_rays = vec![
            ([3.0, 4.0, 20.0], down),
            ([12.0, 5.0, 20.0], down),
            ([10.0, 9.0, 20.0], down),
            ([30.0, 5.0, 5.0], [-1.0, 0.0, 0.0]),
            ([14.0, -20.0, 10.0], [0.0, 1.0, 0.0]),
            ([-20.0, 5.0, 5.0], [1.0, 0.0, 0.0]),
        ];
        let plate = holed_plate(&mut k, 7);
        let union = united(&mut k);
        let bodies = vec![
            (
                "union",
                union.clone_standing_for_self().unwrap(),
                &union_rays,
            ),
            (
                "plate",
                plate.clone_standing_for_self().unwrap(),
                &plate_rays,
            ),
            ("stripped union", stripped(union), &union_rays),
            ("stripped plate", stripped(plate), &plate_rays),
        ];
        let mut wrote_again = Vec::new();
        for (name, mut kept, rays) in bodies {
            let mut slot = None;
            let mut retained = 0;
            for pass in 0..2 {
                for &(o, d) in rays {
                    let mut fresh = kept.clone_standing_for_self().unwrap();
                    let (answer, on_face, wrote, kept_faces) =
                        fire_all(&k, &mut kept, &mut slot, o, d);
                    let (fresh_answer, ..) = fire_all(&k, &mut fresh, &mut None, o, d);
                    let at = format!("{name}, pass {pass}, ray {o:?} {d:?}");
                    assert_eq!(answer, fresh_answer, "{at}");
                    assert_eq!(value(&kept), value(&fresh), "{at}: the B-reps differ");
                    retained += kept_faces;
                    if pass == 1 && on_face && wrote {
                        wrote_again.push(at);
                    }
                }
            }
            if name.starts_with("stripped") {
                assert!(retained > 0, "{name}: no face cache kept across a change");
            }
        }
        assert!(
            wrote_again.is_empty(),
            "rays meeting a face wrote again: {wrote_again:#?}"
        );
    }

    /// The first face a ray meets over the B-rep cache the body keeps for its rays (shared
    /// with `fire_ray`) is the one over a cache made for the body as it stands, on a box, a
    /// sphere, the union whose rays make trims and a plate with seven blind holes: rays
    /// through faces, along the holes' axes onto their floors, through an edge and a corner
    /// (a tie between faces, which goes to the first in the face order), grazing a face, from
    /// inside and missing, on two passes, `fire_ray` fired between them.
    #[test]
    fn a_first_face_hit_over_the_kept_cache_is_one_over_a_cache_made_for_it() {
        type Rays = Vec<([f64; 3], [f64; 3])>;
        let mut k = Kernel::default();
        let down = [0.0, 0.0, -1.0];
        let bodies: Vec<(&str, Brep, Rays)> = vec![
            (
                "box",
                primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap(),
                vec![
                    ([3.0, 4.0, 20.0], down),
                    ([10.0, 4.0, 20.0], down),
                    ([10.0, 10.0, 20.0], down),
                    ([0.0, 0.0, 20.0], down),
                    ([-5.0, 0.0, 10.0], [1.0, 0.0, 0.0]),
                    ([20.0, 20.0, 20.0], [-1.0, -1.0, -1.0]),
                    ([5.0, 5.0, 5.0], [0.0, 1.0, 0.0]),
                    ([50.0, 50.0, 20.0], down),
                ],
            ),
            (
                "sphere",
                primitives::create_sphere(&mut k, Vec3::ZERO, 5.0).unwrap(),
                vec![
                    ([0.0, 0.0, 20.0], down),
                    ([1.0, 2.0, 20.0], down),
                    ([5.0, 0.0, 20.0], down),
                    ([-20.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                    ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                    ([9.0, 9.0, 20.0], down),
                ],
            ),
            (
                "union",
                united(&mut k),
                vec![
                    ([3.0, 4.0, 20.0], down),
                    ([12.0, 5.0, 20.0], down),
                    ([10.0, 9.0, 20.0], down),
                    ([10.0, 1.0, 20.0], down),
                    ([30.0, 5.0, 5.0], [-1.0, 0.0, 0.0]),
                    ([14.0, -20.0, 10.0], [0.0, 1.0, 0.0]),
                    ([-20.0, 5.0, 5.0], [1.0, 0.0, 0.0]),
                ],
            ),
            (
                "plate",
                holed_plate(&mut k, 7),
                (0..7)
                    .flat_map(|i| {
                        let x = 6.0 + 8.0 * f64::from(i);
                        [
                            ([x, 10.0, 20.0], down),
                            ([x + 2.0, 10.0, 20.0], down),
                            ([x, 10.0, 6.0], [1.0, 0.0, 0.0]),
                            ([x, 10.0, 3.0], [0.0, 1.0, 0.0]),
                        ]
                    })
                    .chain([
                        ([60.0, 20.0, 20.0], down),
                        ([-5.0, 10.0, 4.0], [1.0, 0.0, 0.0]),
                    ])
                    .collect(),
            ),
        ];
        for (name, brep, rays) in bodies {
            let body = Body::new(brep);
            let order = body.own_order();
            let mut hits = 0;
            for pass in 0..2 {
                for &(o, d) in &rays {
                    let now = body.lock().clone_standing_for_self().unwrap();
                    let fresh = Body::new(now);
                    let fresh_order = fresh.own_order();
                    let kept = body.face_hit_by_ray(&order, o, d);
                    assert!(body.keeps_rays(), "{name}: the ray left no kept cache");
                    let made = fresh.face_hit_by_ray(&fresh_order, o, d);
                    assert_eq!(
                        kept, made,
                        "{name}, pass {pass}, ray from {o:?} along {d:?}"
                    );
                    hits += usize::from(matches!(kept, Ok(Some(_))));
                }
                // `fire_ray` over the kept B-rep and face caches answers as over a body
                // made as it stands
                let now = body.lock().clone_standing_for_self().unwrap();
                let fresh = Body::new(now);
                let fired = body.fire_rays(&order, &rays).map(|f| format!("{f:?}"));
                let made = fresh
                    .fire_rays(&fresh.own_order(), &rays)
                    .map(|f| format!("{f:?}"));
                assert_eq!(fired, made, "{name}, pass {pass}: fire_rays");
            }
            assert!(
                hits >= rays.len(),
                "{name}: {hits} hits of {} rays",
                rays.len()
            );
        }
    }

    /// solidcore#3714: `Body::attach` (both initial attachment and replacement) keeps a body's
    /// `Outward` proof, `Template` primitive certificate, and warmed `RayCache`.
    #[test]
    fn attach_keeps_proof_primitive_and_ray_cache() {
        use crate::boolean::boolean_with;
        use crate::provenance::{Carrier, Provenance, FIRST_ID};
        use crate::{make_box, make_cylinder, BooleanOp, Contract};

        #[derive(Clone, Debug, PartialEq)]
        struct KeepTag(u32);
        impl Provenance for KeepTag {
            const ID: u64 = FIRST_ID + 102;
            fn split(&self, c: Option<&Self>) -> Option<Self> {
                Some(c.cloned().unwrap_or_else(|| self.clone()))
            }
            fn merge(&self, r: Option<&Self>) -> Option<Self> {
                Some(r.cloned().unwrap_or_else(|| self.clone()))
            }
            fn coincident(&self, o: Option<&Self>) -> Option<Self> {
                Some(o.cloned().unwrap_or_else(|| self.clone()))
            }
        }

        // Primitive keeps its Template across attach + replace.
        let box_body = make_box([0.0; 3], [20.0, 20.0, 10.0]).unwrap();
        assert!(box_body.lock().proof().primitive.is_some());
        let (_, box_order) = box_body.to_record().unwrap();
        box_body
            .attach(&box_order, vec![(Carrier::Face(0), KeepTag(1))])
            .unwrap();
        assert!(
            box_body.lock().proof().primitive.is_some(),
            "initial attach dropped primitive template"
        );
        box_body
            .attach(&box_order, vec![(Carrier::Face(0), KeepTag(2))])
            .unwrap();
        assert!(
            box_body.lock().proof().primitive.is_some(),
            "replacing attach dropped primitive template"
        );

        // Proved cut keeps its Outward proof across attach + replace.
        let cyl = make_cylinder([10.0, 10.0, -1.0], 2.0, 12.0).unwrap();
        let cut_body = boolean_with(box_body, cyl, BooleanOp::Subtract, Contract::Proved)
            .unwrap()
            .unwrap();
        assert!(cut_body.lock().proof().outward.is_some());
        let (_, cut_order) = cut_body.to_record().unwrap();
        cut_body
            .attach(&cut_order, vec![(Carrier::Face(0), KeepTag(10))])
            .unwrap();
        assert!(
            cut_body.lock().proof().outward.is_some(),
            "initial attach dropped Outward proof"
        );
        cut_body
            .attach(&cut_order, vec![(Carrier::Face(0), KeepTag(20))])
            .unwrap();
        assert!(
            cut_body.lock().proof().outward.is_some(),
            "replacing attach dropped Outward proof"
        );

        // Warmed RayCache stays intact across attach + replace and gives identical hits.
        let mut k = Kernel::default();
        let ray_body = Body::new(united(&mut k));
        let ray_order = ray_body.own_order();
        let rays = [
            ([3.0, 4.0, 20.0], [0.0, 0.0, -1.0]),
            ([12.0, 5.0, 20.0], [0.0, 0.0, -1.0]),
        ];
        let before_hits = ray_body.fire_rays(&ray_order, &rays).unwrap();
        assert!(ray_body.keeps_rays());
        ray_body
            .attach(&ray_order, vec![(Carrier::Face(0), KeepTag(30))])
            .unwrap();
        assert!(
            ray_body.keeps_rays(),
            "initial attach dropped warmed RayCache"
        );
        ray_body
            .attach(&ray_order, vec![(Carrier::Face(0), KeepTag(31))])
            .unwrap();
        assert!(
            ray_body.keeps_rays(),
            "replacing attach dropped warmed RayCache"
        );
        assert_eq!(ray_body.fire_rays(&ray_order, &rays).unwrap(), before_hits);
    }

    /// solidcore#3714: face and edge provenance attached to a proved body survives `copy`,
    /// `to_record`, and a subsequent `Contract::Proved` boolean cut.
    #[test]
    fn attach_provenance_survives_copy_to_record_and_proved_cut() {
        use crate::boolean::boolean_with;
        use crate::provenance::{Carrier, Provenance, FIRST_ID};
        use crate::{make_box, make_cylinder, BooleanOp, Contract};

        #[derive(Clone, Debug, PartialEq)]
        struct SurviveTag(u32);
        impl Provenance for SurviveTag {
            const ID: u64 = FIRST_ID + 103;
            fn split(&self, c: Option<&Self>) -> Option<Self> {
                Some(c.cloned().unwrap_or_else(|| self.clone()))
            }
            fn merge(&self, r: Option<&Self>) -> Option<Self> {
                Some(r.cloned().unwrap_or_else(|| self.clone()))
            }
            fn coincident(&self, o: Option<&Self>) -> Option<Self> {
                Some(o.cloned().unwrap_or_else(|| self.clone()))
            }
        }

        let plate = make_box([0.0; 3], [40.0, 20.0, 10.0]).unwrap();
        let d1 = make_cylinder([10.0, 10.0, -1.0], 2.0, 12.0).unwrap();
        let first = boolean_with(plate, d1, BooleanOp::Subtract, Contract::Proved)
            .unwrap()
            .unwrap();
        let (_, order) = first.to_record().unwrap();
        let mut tags = Vec::new();
        for i in 0..order.faces.len() {
            tags.push((Carrier::Face(i), SurviveTag(1000 + i as u32)));
        }
        for i in 0..order.edges.len() {
            tags.push((Carrier::Edge(i), SurviveTag(2000 + i as u32)));
        }
        first.attach(&order, tags).unwrap();
        assert!(first.lock().proof().outward.is_some());

        // Copy and to_record both preserve the proof and every attached tag.
        let copied = first.copy().unwrap();
        assert!(copied.lock().proof().outward.is_some());
        let (_, copied_order) = copied.to_record().unwrap();
        assert!(copied.lock().proof().outward.is_some());
        let carried_before = copied.carried::<SurviveTag>(&copied_order).unwrap();
        assert_eq!(carried_before.faces.len(), order.faces.len());
        assert!(carried_before.faces.iter().all(Option::is_some));
        assert!(carried_before.edges.iter().all(Option::is_some));

        // Proved cut carries face and edge provenance onto the surviving result entities.
        let d2 = make_cylinder([30.0, 10.0, -1.0], 2.0, 12.0).unwrap();
        let second = boolean_with(copied, d2, BooleanOp::Subtract, Contract::Proved)
            .unwrap()
            .unwrap();
        let (_, second_order) = second.to_record().unwrap();
        let carried_after = second.carried::<SurviveTag>(&second_order).unwrap();
        let face_hits = carried_after.faces.iter().filter(|t| t.is_some()).count();
        let edge_hits = carried_after.edges.iter().filter(|t| t.is_some()).count();
        assert!(
            face_hits >= order.faces.len(),
            "expected all original faces to carry tags after cut, got {face_hits}"
        );
        assert!(
            edge_hits >= order.edges.len(),
            "expected original edges to carry tags after cut, got {edge_hits}"
        );
    }

    /// solidcore#3714: `Body::attach` leaves `edits` unchanged for an empty batch, and bumps
    /// `edits` before the first mutation on a non-empty batch so a stale copy from
    /// `copy_counted` cannot overwrite a partially applied batch via `take_from_unchanged`.
    #[test]
    fn attach_edits_counter_tracks_empty_and_partially_failed_batches() {
        use crate::make_box;
        use crate::provenance::{Carrier, Provenance, FIRST_ID};

        #[derive(Clone, Debug, PartialEq)]
        struct EditTag(u32);
        impl Provenance for EditTag {
            const ID: u64 = FIRST_ID + 104;
            fn split(&self, c: Option<&Self>) -> Option<Self> {
                Some(c.cloned().unwrap_or_else(|| self.clone()))
            }
            fn merge(&self, r: Option<&Self>) -> Option<Self> {
                Some(r.cloned().unwrap_or_else(|| self.clone()))
            }
            fn coincident(&self, o: Option<&Self>) -> Option<Self> {
                Some(o.cloned().unwrap_or_else(|| self.clone()))
            }
        }

        let body = make_box([0.0; 3], [10.0, 10.0, 10.0]).unwrap();
        let (_, order) = body.to_record().unwrap();
        let (stale_empty, seen_empty) = body.copy_counted().unwrap();
        body.attach::<EditTag>(&order, Vec::new()).unwrap();
        assert!(
            body.take_from_unchanged(&stale_empty, seen_empty),
            "empty attach should not bump edits"
        );
        assert!(body.lock().proof().primitive.is_some());

        // Build an order whose second face is a FaceId missing from `body`.
        let mut bad_order = order.clone();
        bad_order.faces.push(FaceId::from_index(999_999));
        let (stale, seen) = body.copy_counted().unwrap();
        let err = body.attach(
            &bad_order,
            vec![
                (Carrier::Face(0), EditTag(42)),
                (Carrier::Face(order.faces.len()), EditTag(99)),
            ],
        );
        assert!(err.is_err(), "attaching to a missing face must fail");

        // The first item persisted as documented, proof stayed valid, and the stale copy is rejected.
        let carried = body.carried::<EditTag>(&order).unwrap();
        assert_eq!(carried.faces[0], Some(EditTag(42)));
        assert!(
            body.lock().proof().primitive.is_some(),
            "partially failed attach dropped primitive template"
        );
        assert!(
            !body.take_from_unchanged(&stale, seen),
            "stale copy overwrote a partially applied attach batch"
        );
        let carried_after = body.carried::<EditTag>(&order).unwrap();
        assert_eq!(carried_after.faces[0], Some(EditTag(42)));
    }

    /// A non-uniform scale is no similarity, so it covers the trims of a trusted body as it
    /// does any body's: its edges end at the tolerances the same body, not trusted, ends at.
    /// The edges state far less than the rounding of the points moved 8e8 away, so the cover
    /// raises them: a B-rep that only validates, which takes no cover, ends at others.
    #[test]
    fn a_trusted_body_keeps_its_trim_covers_under_a_non_uniform_scale() {
        let mut k = Kernel::default();
        let src =
            Body::from_kernel(primitives::create_cylinder(&mut k, Vec3::ZERO, 4.0, 10.0).unwrap());
        let (rec, _) = src.to_record().unwrap();
        let stretch = [
            [1.2, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.5, 0.0],
            [-4.23e8, -6.05e8, 4.46e8, 1.0],
        ];
        let moved = |trusted: bool, validate_only: bool| -> Vec<f64> {
            let (body, _) = Body::from_record(&rec, true).unwrap();
            let mut guard = body.lock();
            for e in guard.edge_list().to_vec() {
                guard.edge_mut(e).unwrap().tolerance = 1.0e-9;
            }
            guard.0.trusted_record = trusted;
            guard.set_validate_only(validate_only);
            drop(guard);
            body.transform(&stretch).unwrap();
            let guard = body.lock();
            assert_eq!(guard.trusted_record(), trusted);
            assert_eq!(guard.validate_only(), validate_only);
            guard
                .edge_list()
                .iter()
                .map(|&e| guard.edge(e).unwrap().tolerance)
                .collect()
        };
        let covered = moved(false, false);
        assert_ne!(covered, moved(false, true), "the scale raised no edge");
        assert_eq!(moved(true, false), covered);
    }

    #[test]
    fn trusted_record_copy_with_order_and_transform_keep_contract() {
        let mut k = Kernel::default();
        let src =
            Body::from_kernel(primitives::create_cylinder(&mut k, Vec3::ZERO, 4.0, 10.0).unwrap());
        let (rec, _) = src.to_record().unwrap();
        let (trusted, order) = Body::from_record(&rec, true).unwrap();
        assert!(trusted.lock().trusted_record());

        let (copied, _) = trusted.copy_with_order(&order).unwrap();
        assert!(copied.lock().trusted_record());
        assert!(!copied.lock().validate_only());

        let edge_tols = |body: &Body| -> Vec<f64> {
            let guard = body.lock();
            guard
                .edge_list()
                .iter()
                .map(|&e| guard.edge(e).unwrap().tolerance)
                .collect()
        };

        // Rigid translation far from the origin keeps edge tolerances bit-for-bit and restores
        // `validate_only` to false.
        let before_tols = edge_tols(&copied);
        assert!(!before_tols.is_empty());
        assert!(before_tols.iter().all(|&t| t > 0.0));
        let before_bits: Vec<u64> = before_tols.iter().map(|t| t.to_bits()).collect();
        let shift = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.0e5, -2.0e5, 3.0e5, 1.0],
        ];
        copied.transform(&shift).unwrap();
        assert!(!copied.lock().validate_only());
        let after_bits: Vec<u64> = edge_tols(&copied).iter().map(|t| t.to_bits()).collect();
        assert_eq!(after_bits, before_bits);

        // Non-rigid uniform scale still scales tolerances by the scale factor.
        let scale = [
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 2.0, 0.0, 0.0],
            [0.0, 0.0, 2.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        copied.transform(&scale).unwrap();
        assert!(!copied.lock().validate_only());
        let scaled_tols = edge_tols(&copied);
        assert_eq!(scaled_tols.len(), before_tols.len());
        for (&a, &b) in before_tols.iter().zip(&scaled_tols) {
            assert!(
                (a * 1.99..=a * 2.01).contains(&b),
                "expected 2x scaled tol: {a:e} -> {b:e}"
            );
        }
    }

    #[test]
    fn make_point_round_trips_transforms_bounds_and_measures() {
        use solidcore_record::brep::Shell;

        let p = make_point([3.0, -4.0, 5.0]).unwrap();
        let (rec, order) = p.to_record().unwrap();
        assert!(rec.faces.is_empty());
        assert!(rec.edges.is_empty());
        assert_eq!(rec.vertices.len(), 1);
        assert_eq!(rec.vertices[0].point, [3.0, -4.0, 5.0]);
        assert!(matches!(
            rec.shells.as_slice(),
            [Shell::Vertex { vertex: 0 }]
        ));

        let (lo, hi) = p.bounds().unwrap();
        assert_eq!(lo, [3.0, -4.0, 5.0]);
        assert_eq!(hi, [3.0, -4.0, 5.0]);

        let dist = p.vertex_distance(&order, 0, [6.0, 0.0, 5.0]).unwrap();
        assert!((dist.value - 5.0).abs() < 1e-12, "dist {dist:?}");

        // Round-trip through the record and transform.
        let (rt, _) = Body::from_record(&rec, true).unwrap();
        let shift = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 2.0, -5.0, 1.0],
        ];
        rt.transform(&shift).unwrap();
        let (rec2, _) = rt.to_record().unwrap();
        assert_eq!(rec2.vertices[0].point, [13.0, -2.0, 0.0]);
        let (lo2, hi2) = rt.bounds().unwrap();
        assert_eq!(lo2, [13.0, -2.0, 0.0]);
        assert_eq!(hi2, [13.0, -2.0, 0.0]);

        assert_eq!(
            make_point([f64::NAN, 0.0, 0.0]).err(),
            Some(Error::Argument)
        );
        assert_eq!(
            make_point([0.0, f64::INFINITY, 0.0]).err(),
            Some(Error::Argument)
        );
    }

    #[test]
    fn make_wire_builds_open_closed_and_circle_chains_and_refuses_disconnected() {
        use crate::sweep::Curve as SweepCurve;
        use solidcore_record::brep::Shell;

        // Open 2-segment wire.
        let open = make_wire(&[
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [10.0, 0.0, 0.0],
            },
            SweepCurve::Line {
                start: [10.0, 0.0, 0.0],
                end: [10.0, 5.0, 0.0],
            },
        ])
        .unwrap();
        let (rec, order) = open.to_record().unwrap();
        assert!(rec.faces.is_empty());
        assert_eq!(rec.edges.len(), 2);
        assert_eq!(rec.vertices.len(), 3);
        assert!(matches!(
            rec.shells.as_slice(),
            [Shell::Wire { edges }] if edges.len() == 2
        ));
        let (lo, hi) = open.bounds().unwrap();
        assert_eq!(lo, [0.0, 0.0, 0.0]);
        assert_eq!(hi, [10.0, 5.0, 0.0]);
        let closest = open
            .edge_closest_point(&order, 0, [4.0, 3.0, 0.0])
            .unwrap()
            .unwrap();
        assert!((closest.distance - 3.0).abs() < 1e-9, "{closest:?}");

        let (rt, _) = Body::from_record(&rec, true).unwrap();
        let shift = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 2.0, 3.0, 1.0],
        ];
        rt.transform(&shift).unwrap();
        let (lo2, hi2) = rt.bounds().unwrap();
        assert_eq!(lo2, [1.0, 2.0, 3.0]);
        assert_eq!(hi2, [11.0, 7.0, 3.0]);

        // Closed 3-segment triangle wire: 3 edges, 3 vertices (closed on start vertex).
        let tri = make_wire(&[
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [6.0, 0.0, 0.0],
            },
            SweepCurve::Line {
                start: [6.0, 0.0, 0.0],
                end: [3.0, 4.0, 0.0],
            },
            SweepCurve::Line {
                start: [3.0, 4.0, 0.0],
                end: [0.0, 0.0, 0.0],
            },
        ])
        .unwrap();
        let (tri_rec, _) = tri.to_record().unwrap();
        assert!(tri_rec.faces.is_empty());
        assert_eq!(tri_rec.edges.len(), 3);
        assert_eq!(tri_rec.vertices.len(), 3);
        let (tri_rt, _) = Body::from_record(&tri_rec, true).unwrap();
        assert_eq!(tri_rt.to_record().unwrap().0.edges.len(), 3);

        // Single closed circle wire: 1 edge, 1 vertex.
        let circle = make_wire(&[SweepCurve::Arc {
            center: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            reference: [1.0, 0.0, 0.0],
            radius: 5.0,
            start: 0.0,
            end: std::f64::consts::TAU,
        }])
        .unwrap();
        let (circ_rec, _) = circle.to_record().unwrap();
        assert!(circ_rec.faces.is_empty());
        assert_eq!(circ_rec.edges.len(), 1);
        assert_eq!(circ_rec.vertices.len(), 1);
        let (clo, chi) = circle.bounds().unwrap();
        assert!((clo[0] + 5.0).abs() < 1e-6 && (chi[0] - 5.0).abs() < 1e-6);

        // Empty, too-short, and disconnected wires are refused with typed errors.
        assert_eq!(make_wire(&[]).err(), Some(Error::Argument));
        let short_single = make_wire(&[SweepCurve::Line {
            start: [0.0, 0.0, 0.0],
            end: [1e-8, 0.0, 0.0],
        }]);
        assert!(
            matches!(short_single, Err(Error::Refused { .. })),
            "expected Refused for too-short single wire edge, got {short_single:?}"
        );
        let short_in_chain = make_wire(&[
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [5.0, 0.0, 0.0],
            },
            SweepCurve::Line {
                start: [5.0, 0.0, 0.0],
                end: [5.0 + 1e-8, 0.0, 0.0],
            },
        ]);
        assert!(
            matches!(short_in_chain, Err(Error::Refused { .. })),
            "expected Refused for too-short segment in wire chain, got {short_in_chain:?}"
        );
        // Near-threshold closed circles: a circle of radius 1.62e-6 has exact circumference
        // 2*pi*1.62e-6 ~= 1.018e-5 > 1e-5 (accepted even though its 5-chord length is < 1e-5),
        // while radius 1.5e-6 has circumference ~= 9.425e-6 <= 1e-5 (refused).
        let near_above = make_wire(&[SweepCurve::Arc {
            center: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            reference: [1.0, 0.0, 0.0],
            radius: 1.62e-6,
            start: 0.0,
            end: std::f64::consts::TAU,
        }])
        .unwrap();
        let (na_rec, _) = near_above.to_record().unwrap();
        assert_eq!(na_rec.edges.len(), 1);
        assert_eq!(na_rec.vertices.len(), 1);
        let near_below = make_wire(&[SweepCurve::Arc {
            center: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            reference: [1.0, 0.0, 0.0],
            radius: 1.5e-6,
            start: 0.0,
            end: std::f64::consts::TAU,
        }]);
        assert!(
            matches!(near_below, Err(Error::Refused { .. })),
            "expected Refused for sub-tolerance closed circle, got {near_below:?}"
        );
        // Length boundary on a line: below tolerance is refused as too short, exact tolerance
        // (inconclusive rounding bracket straddling tol) is refused with the distinct unproved
        // refusal rather than constructing an edge of length == tol, and above tolerance succeeds.
        let tol = 1e-5_f64;
        let line_below = make_wire(&[SweepCurve::Line {
            start: [0.0, 0.0, 0.0],
            end: [0.5 * tol, 0.0, 0.0],
        }]);
        assert!(
            matches!(
                line_below,
                Err(Error::Refused {
                    reason: "wire curve is shorter than tolerance",
                    ..
                })
            ),
            "expected WireCurveTooShort below tolerance, got {line_below:?}"
        );
        let line_exact = make_wire(&[SweepCurve::Line {
            start: [0.0, 0.0, 0.0],
            end: [tol, 0.0, 0.0],
        }]);
        assert!(
            matches!(
                line_exact,
                Err(Error::Refused {
                    reason: "wire curve length could not be proved greater than tolerance",
                    ..
                })
            ),
            "expected WireCurveLengthNotProved at exact tolerance, got {line_exact:?}"
        );
        let line_above = make_wire(&[SweepCurve::Line {
            start: [0.0, 0.0, 0.0],
            end: [2.0 * tol, 0.0, 0.0],
        }])
        .unwrap();
        let (la_rec, _) = line_above.to_record().unwrap();
        assert_eq!(la_rec.edges.len(), 1);
        assert_eq!(la_rec.vertices.len(), 2);
        let gap = make_wire(&[
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [5.0, 0.0, 0.0],
            },
            SweepCurve::Line {
                start: [6.0, 0.0, 0.0],
                end: [10.0, 0.0, 0.0],
            },
        ]);
        assert!(
            matches!(gap, Err(Error::Refused { .. })),
            "expected Refused for disconnected wire, got {gap:?}"
        );

        // Closure boundary on single-curve wires matches multi-curve wires: exact endpoint gap
        // <= tol closes (1 vertex), gap > tol stays open (2 vertices).
        for (label, gap_len, want_vertices) in [
            ("below tol", 0.5 * tol, 1_usize),
            ("equal tol", tol, 1_usize),
            ("above tol", 2.0 * tol, 2_usize),
        ] {
            // Clamped cubic NURBS with exact endpoints [0, 0, 0] and [gap_len, 0, 0].
            let loop_curve = SweepCurve::Nurbs {
                degree: 3,
                points: vec![
                    [0.0, 0.0, 0.0, 1.0],
                    [5.0, 5.0, 0.0, 1.0],
                    [10.0, 0.0, 0.0, 1.0],
                    [gap_len, 0.0, 0.0, 1.0],
                ],
                knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            };
            let w = make_wire(&[loop_curve]).unwrap();
            let (w_rec, _) = w.to_record().unwrap();
            assert_eq!(w_rec.edges.len(), 1, "{label}: edge count");
            assert_eq!(w_rec.vertices.len(), want_vertices, "{label}: vertex count");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
