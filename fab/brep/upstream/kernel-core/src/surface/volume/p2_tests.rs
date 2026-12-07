
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Me;

    impl SolutionObject for Me {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Volume
        }
    }

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-12
    }

    fn affine(o: Vec3, x: Vec3, y: Vec3, z: Vec3) -> Transform {
        Transform::new(o, x, y, Some(z))
    }

    fn shift(o: Vec3) -> Transform {
        affine(o, Vec3::X, Vec3::Y, Vec3::Z)
    }

    fn scaled() -> Transform {
        affine(
            v(1.0, 2.0, 3.0),
            v(2.0, 0.0, 0.0),
            v(0.0, 3.0, 0.0),
            v(0.0, 0.0, 4.0),
        )
    }

    fn tv(t: Transform) -> Volume {
        Volume::new(VolumeKind::Transform(t))
    }

    fn unit_box() -> Extent3d {
        Extent3d::from_points(v(0.0, 0.0, 0.0), v(1.0, 1.0, 1.0))
    }

    #[test]
    fn evaluate_point_compounds() {
        let vol = Volume::with_maps(
            VolumeKind::Transform(scaled()),
            Some(shift(v(10.0, 0.0, 0.0))),
            Some(tv(shift(v(0.0, 0.0, 5.0)))),
        )
        .unwrap();
        let p = vol.evaluate_point(v(1.0, 1.0, 1.0), true).unwrap();
        let q = vol.evaluate_point(v(1.0, 1.0, 1.0), false).unwrap();
        assert!(close(p - q, v(0.0, 0.0, 5.0)));
        let [p1, du, dv, dw] = vol
            .evaluate_1st_derivatives(v(1.0, 1.0, 1.0), [true; 3], true, true)
            .unwrap();
        assert!(close(p1, p));
        assert!(close(du, v(2.0, 0.0, 0.0)));
        assert!(close(dv, v(0.0, 3.0, 0.0)));
        assert!(close(dw, v(0.0, 0.0, 4.0)));
        // a plain volume cannot evaluate
        assert!(Volume::new(VolumeKind::Base)
            .evaluate_point(v(0.0, 0.0, 0.0), true)
            .is_err());
    }

    #[test]
    fn domain_checks_of_unbounded_maps() {
        let vol = tv(scaled());
        assert!(vol
            .is_point_in_param_domain(v(5.0, 5.0, 5.0), true)
            .unwrap());
        let k = Kernel::default();
        assert!(vol.is_box_in_param_domain(&k, &unit_box(), true).unwrap());
        let (inside, a, b) = vol
            .is_line_in_in_space_domain(&k, v(0.0, 0.0, 0.0), v(1.0, 1.0, 1.0), true)
            .unwrap();
        assert!(inside);
        assert!(close(a, v(0.0, 0.0, 0.0)) && close(b, v(1.0, 1.0, 1.0)));
        let pb = PseudoBox::from_extent3d(&unit_box());
        assert!(vol.is_pseudo_box_in_in_space_domain(&k, &pb, true).unwrap());
    }

    #[test]
    fn bounding_boxes_of_a_transform() {
        let vol = Volume::with_maps(VolumeKind::Transform(scaled()), None, None).unwrap();
        let ppb = PseudoBox::new();
        let mut out = Extent3d::new();
        let mut in_box = Extent3d::new();
        let k = Kernel::default();
        vol.evaluate_bounding_box(
            &k,
            &unit_box(),
            Some(&ppb),
            Some(&mut out),
            None,
            Some(&mut in_box),
            None,
            true,
        )
        .unwrap();
        assert_eq!(in_box, unit_box());
        assert!(out.is_bounded());
        // no outputs - no work
        vol.evaluate_bounding_box(&k, &unit_box(), None, None, None, None, None, true)
            .unwrap();
        // a transform without a parameter pseudo box dereferences null upstream
        assert!(vol
            .evaluate_bounding_box(
                &k,
                &unit_box(),
                None,
                Some(&mut out),
                None,
                None,
                None,
                true
            )
            .is_err());
    }

    #[test]
    fn base_sampler_samples_the_compound_map() {
        let k = &Kernel::default();
        // a plain volume with a transform next map: the sampler's evaluations fail
        // (the plain simple map), so every sample is the undefined point
        let vol = Volume::with_maps(VolumeKind::Base, None, Some(tv(scaled()))).unwrap();
        let mut b = Extent3d::new();
        let mut pb = PseudoBox::new();
        vol.evaluate_bounding_box_simple(k, &unit_box(), None, Some(&mut b), Some(&mut pb))
            .unwrap();
        assert_eq!(b.min(), Vec3::UNDEF);
        // unbounded input boxes give unbounded output boxes
        let mut unb = Extent3d::new();
        unb.set_unbounded();
        vol.evaluate_bounding_box_simple(k, &unb, None, Some(&mut b), None)
            .unwrap();
        assert!(!b.is_bounded());
        // the pseudo-box sampler of a transform volume maps exactly at the corners
        let t = tv(scaled());
        let mut pbox = Extent3d::new();
        t.evaluate_pseudo_box_simple(
            &PseudoBox::from_extent3d(&unit_box()),
            Some(&mut pbox),
            None,
        )
        .unwrap();
        assert!(close(pbox.min(), v(1.0, 2.0, 3.0)));
        assert!(close(pbox.max(), v(3.0, 5.0, 7.0)));
    }

    #[test]
    fn inverse_points_of_transforms() {
        let vol = Volume::with_maps(
            VolumeKind::Transform(scaled()),
            Some(shift(v(10.0, 0.0, 0.0))),
            Some(tv(shift(v(0.0, 0.0, 5.0)))),
        )
        .unwrap();
        let target = vol.evaluate_point(v(0.25, 0.5, 0.75), true).unwrap();
        let k = Kernel::default();
        let r = vol
            .inv_evaluate_point(&k, target, None, None, true)
            .unwrap();
        assert!(r.success);
        assert_eq!(r.points.len(), 1);
        assert!(close(r.points[0], v(0.25, 0.5, 0.75)));
        assert!(r.gaps[0] < 1e-12);
        let m = vol
            .inv_map_point(&k, target, Some(v(0.0, 0.0, 0.0)), None, true)
            .unwrap();
        assert_eq!(m.points.len(), 1);
        let (found, sols) = vol.global_point_solve(&k, target, None, true, Me).unwrap();
        assert!(found);
        assert_eq!(sols.len(), 1);
        // a singular transform fails
        let flat = tv(affine(v(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, Vec3::ZERO));
        assert!(flat
            .inv_evaluate_point(&k, v(1.0, 1.0, 1.0), None, None, true)
            .is_err());
    }

    #[test]
    fn base_solvers_without_an_evaluation() {
        let vol = Volume::new(VolumeKind::Base);
        let mut sols: SolutionArray<Me> = SolutionArray::new();
        // the base guess fails: no guesses, nothing found
        assert!(!vol
            .global_point_solve_simple(v(1.0, 2.0, 3.0), &mut sols, None, Me)
            .unwrap());
        assert!(sols.is_empty());
        let (ok, pts, gaps) = vol
            .inv_evaluate_point_simple(v(1.0, 2.0, 3.0), None, None)
            .unwrap();
        assert!(!ok && pts.is_empty() && gaps.is_empty());
    }

    #[test]
    fn discontinuities_of_chains() {
        let k = &Kernel::default();
        let vol =
            Volume::with_maps(VolumeKind::Transform(scaled()), None, Some(tv(scaled()))).unwrap();
        let mut d = Discontinuities3d::new();
        d.set_unaligned();
        assert!(!vol.has_discontinuities(k, Some(&mut d), true).unwrap());
        assert_eq!(d, Discontinuities3d::new());
        assert!(!vol.has_discontinuities(k, None, true).unwrap());
    }

    fn ascii(s: &str) -> DatabaseReader {
        let mut db = DatabaseReader::new();
        db.open_for_read(s.as_bytes().to_vec(), FileType::Ascii);
        db
    }

    #[test]
    fn reads_chains() {
        let text = format!(
            "1 0 0 0\n0 1 0 0\n0 0 1 0\n1 2 3 1\n1\nObject Type {TRANSFORM_TYPE}\n\
             2 0 0 0\n0 2 0 0\n0 0 2 0\n0 0 0 1\n0\n0\n1\nObject Type {TRANSFORM_TYPE}\n\
             1 0 0 0\n0 1 0 0\n0 0 1 0\n5 0 0 1\n0\n0\n"
        );
        let mut db = ascii(&text);
        let vol = Volume::read_from_db(TRANSFORM_TYPE, &mut db, 30).unwrap();
        assert!(vol.next_map().is_some());
        assert!(vol.orient_map().is_some() && vol.inv_orient_map().is_some());
        // a top-level plain volume has nothing to fill
        let mut db = ascii("0\n0\n");
        assert!(matches!(
            Volume::read_from_db(VOLUME_TYPE, &mut db, 30),
            Err(SolidError::Unsupported { .. })
        ));
        // unknown types and B-spline volumes fail
        assert!(Volume::read_from_db(12345, &mut ascii(""), 30).is_err());
        assert!(Volume::read_from_db(B_SPLINE_VOLUME_TYPE, &mut ascii(""), 30).is_err());
        // a failed next map is left out
        let text = format!(
            "1 0 0 0\n0 1 0 0\n0 0 1 0\n0 0 0 1\n1\nObject Type {B_SPLINE_VOLUME_TYPE}\n0\n"
        );
        let vol = Volume::read_from_db(TRANSFORM_TYPE, &mut ascii(&text), 30).unwrap();
        assert!(vol.next_map().is_none());
    }

    #[test]
    fn reads_unbend_volumes() {
        let text = format!("2.5\n0.01\n0\n1\nObject Type {TRANSFORM_TYPE}\n1 0 0 0\n0 1 0 0\n0 0 1 0\n1 2 3 1\n0\n0\n");
        let vol = Volume::read_from_db(UNBEND_VOLUME_TYPE, &mut ascii(&text), 30).unwrap();
        match vol.kind() {
            VolumeKind::Unbend(u) => {
                assert_eq!(u.unbend_neutral_dist(), 2.5);
                assert_eq!(u.singularity_tol(), 0.01);
            }
            k => panic!("not an unbend: {k:?}"),
        }
        assert!(vol.next_map().is_none());
        assert!(close(vol.orient_origin(), v(1.0, 2.0, 3.0)));
    }

    #[test]
    fn unbend_overrides_are_dispatched() {
        let k = &Kernel::default();
        let vol = UnbendVolume::create(
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(1.0, 0.0, 0.0),
            2.0,
            0.01,
        );
        // the unbend's solvers invert exactly
        let target = vol.evaluate_point(v(1.5, 0.5, 0.25), true).unwrap();
        let mut sols = SolutionArray::new();
        assert!(vol
            .global_point_solve_simple(target, &mut sols, None, Me)
            .unwrap());
        let p = sols.get(0).unwrap().start.parameters;
        assert!(close(v(p[0], p[1], p[2]), v(1.5, 0.5, 0.25)));
        // its box covers the mapped corners
        let mut b = Extent3d::new();
        vol.evaluate_bounding_box_simple(k, &unit_box(), None, Some(&mut b), None)
            .unwrap();
        assert!(b.contains_point(vol.evaluate_point(v(1.0, 1.0, 1.0), true).unwrap(), 1e-9));
        // a zero-length box edge is refused (upstream reads a null line)
        let flat = Extent3d::from_points(v(0.5, 0.5, 0.5), v(0.5, 1.0, 1.0));
        assert!(vol
            .evaluate_bounding_box_simple(k, &flat, None, Some(&mut b), None)
            .is_err());
    }

    #[test]
    fn unbend_leaves_its_own_image_when_the_next_map_fails() {
        let mut vol = UnbendVolume::create(
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(1.0, 0.0, 0.0),
            2.0,
            0.01,
        );
        vol.add_next_map(Volume::new(VolumeKind::Base), 2).unwrap();
        let p = v(1.5, 0.5, 0.25);
        assert!(vol.evaluate_point(p, true).is_err());
        let own = vol.evaluate_point(p, false).unwrap();
        assert_eq!(vol.evaluate_point_written(p, true).unwrap(), Some(own));
    }

    #[test]
    fn nesting_bound_is_not_an_ignored_status() {
        // MAX_READ_NESTING + 1 (33) twists chained by next maps, one past the bound;
        // the twist data and base flags are zeros, so a swallowed bound error would
        // leave a stream that still reads as a shorter (32-map) chain
        let max = MAX_READ_NESTING as usize;
        assert_eq!(max, 32);
        let twist = format!("0\n0\n1\nObject Type {TWIST_VOLUME_TYPE}\n");
        let mut text = twist.repeat(max);
        text.push_str("0\n0\n0\n0\n");
        text.push_str(&"0\n".repeat(max));
        assert!(matches!(
            Volume::read_from_db(TWIST_VOLUME_TYPE, &mut ascii(&text), 30),
            Err(SolidError::InvalidInput { reason, .. }) if reason == NESTING_LIMIT_REASON
        ));
        // MAX_READ_NESTING (32) maps read
        let mut text = twist.repeat(max - 1);
        text.push_str("0\n0\n0\n0\n");
        text.push_str(&"0\n".repeat(max - 1));
        let vol = Volume::read_from_db(TWIST_VOLUME_TYPE, &mut ascii(&text), 30).unwrap();
        let mut n = 0;
        let mut p = Some(&vol);
        while let Some(q) = p {
            n += 1;
            p = q.next_map();
        }
        assert_eq!(n, max);
    }

    #[test]
    fn nested_reads_are_bounded() {
        let text = format!("1 0 0 0\n0 1 0 0\n0 0 1 0\n0 0 0 1\n1\nObject Type {TRANSFORM_TYPE}\n")
            .repeat(1000);
        assert!(Volume::read_from_db(TRANSFORM_TYPE, &mut ascii(&text), 30).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
