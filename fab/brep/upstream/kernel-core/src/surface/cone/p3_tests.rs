
    use super::*;

    fn cylinder(k: &Kernel, origin: Vec3, reverse: bool, swap: bool, inside: bool) -> Cone {
        let mut c = Cone::new_cylinder_bounded(
            origin,
            Vec3::X,
            if reverse { -Vec3::Y } else { Vec3::Y },
            5.0,
            0.0,
            360.0,
            12.0,
            swap,
            inside,
            false,
        );
        c.make_nurb(k).unwrap();
        c
    }

    #[test]
    fn full_turn_sweep_keeps_generators_beside_the_seam() {
        for end in [450.0, 449.0] {
            let cone = Cone::new_cylinder_bounded(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                4.0,
                90.0,
                end,
                2.0,
                false,
                false,
                false,
            );
            for gap in [5e-6, 1e-7, 1e-8] {
                // The radial frame is (X, Y), with axis Z. On a radius-four
                // circle, x = gap gives theta = 90 - asin(gap / 4) degrees.
                // At gap = 5e-6 this is about 89.99992838 degrees: outside
                // [90, 449], even modulo 360, but inside the full turn.
                // The smaller gaps are also outside by more than 3.6e-8 degrees.
                let direction = Vec3::new(gap, sqrt(16.0 - gap * gap), 0.0);
                assert_eq!(
                    angle_in_sweep(&cone, Vec3::Z, direction, 3.6e-8).unwrap(),
                    end == 450.0,
                    "gap={gap}, end={end}"
                );
            }
        }
    }

    fn axial_domain(k: &Kernel, c: &Cone, min: f64, max: f64) -> Extent2d {
        let step = c.rev().step_uv_domain();
        Extent2d::from_points(
            c.convert_uv_from_step_to_nurbs(k, Point2::new(step.u_min(), min))
                .unwrap(),
            c.convert_uv_from_step_to_nurbs(k, Point2::new(step.u_max(), max))
                .unwrap(),
        )
    }

    /// `count` lines along z from `z_min` to `z_max`, both ends on both cylinders `on`.
    fn assert_axial_lines(
        out: &SurfaceIntersection,
        on: [&Cone; 2],
        count: usize,
        z_min: f64,
        z_max: f64,
    ) {
        assert_eq!(out.curves_3d.len(), count);
        for curve in &out.curves_3d {
            let CurveKind::Line(line) = curve.kind() else {
                panic!("expected an analytic line");
            };
            let interval = line.natural_interval();
            let start = line.evaluate_point(interval.min());
            let end = line.evaluate_point(interval.max());
            assert!(
                (start.z.min(end.z) - z_min).abs() < 1e-10,
                "{start:?} {end:?}"
            );
            assert!(
                (start.z.max(end.z) - z_max).abs() < 1e-10,
                "{start:?} {end:?}"
            );
            assert!((start.x - end.x).abs() < 1e-10);
            assert!((start.y - end.y).abs() < 1e-10);
            for p in [start, end] {
                for c in on {
                    let origin = c.rev().position().origin();
                    let r = det::hypot(p.x - origin.x, p.y - origin.y);
                    assert!((r - c.bot_radius()).abs() < 1e-9, "{p:?}");
                }
            }
        }
    }

    #[test]
    fn issue711_overlapping_holes_keep_both_trimmed_intersections() {
        let k = Kernel::default();
        let a = cylinder(&k, Vec3::new(6.0, 0.0, -1.0), false, false, false);
        let b = cylinder(&k, Vec3::new(3.0, 5.196, -1.0), false, false, false);
        let da = axial_domain(&k, &a, 1.0, 11.0);
        let db = b.rev().base().natural_uv_domain();
        for (a, da, b, db) in [(&a, da, &b, db), (&b, db, &a, da)] {
            let (more, out) = a.intersect_with_cone(&k, &da, b, &db, Some(1e-7)).unwrap();
            assert!(!more);
            assert_axial_lines(&out, [a, b], 2, 0.0, 10.0);
            assert_eq!(out.curve_types, vec![TsectCurveType::Crossing; 2]);
        }
    }

    /// tangency-labs/solidcraft#15727: with one axis 5e-12 rad off, the holes of the issue711 test
    /// still cross in both lines, in either order; both were dropped and the cut came back empty.
    #[test]
    fn cylinders_a_hair_off_parallel_keep_both_crossing_lines() {
        let k = Kernel::default();
        let a = cylinder(&k, Vec3::new(6.0, 0.0, -1.0), false, false, false);
        let mut b = Cone::new_cylinder_bounded(
            Vec3::new(3.0, 5.196, -1.0),
            Vec3::new(1.0, 0.0, -5e-12),
            Vec3::Y,
            5.0,
            0.0,
            360.0,
            12.0,
            false,
            false,
            false,
        );
        b.make_nurb(&k).unwrap();
        let da = axial_domain(&k, &a, 1.0, 11.0);
        let db = b.rev().base().natural_uv_domain();
        for (a, da, b, db) in [(&a, da, &b, db), (&b, db, &a, da)] {
            let (more, out) = a.intersect_with_cone(&k, &da, b, &db, Some(1e-7)).unwrap();
            assert!(!more);
            assert_axial_lines(&out, [a, b], 2, 0.0, 10.0);
            assert_eq!(out.curve_types, vec![TsectCurveType::Crossing; 2]);
        }
    }

    /// #27195: a cylinder read with its generator flagged non-planar has no closed-form
    /// inversion for a point built on it, and the parallel branch inverts its crossing
    /// points with the tested inversion, as upstream: the issue711 holes, either or both
    /// so flagged, still cross in both lines, in either order.
    #[test]
    fn parallel_cylinders_flagged_non_planar_keep_both_crossing_lines() {
        let k = Kernel::default();
        for flags in 1..4 {
            let mut a = cylinder(&k, Vec3::new(6.0, 0.0, -1.0), false, false, false);
            let mut b = cylinder(&k, Vec3::new(3.0, 5.196, -1.0), false, false, false);
            a.rev.planar_generator = flags & 1 == 0;
            b.rev.planar_generator = flags & 2 == 0;
            let da = axial_domain(&k, &a, 1.0, 11.0);
            let db = b.rev().base().natural_uv_domain();
            for (a, da, b, db) in [(&a, da, &b, db), (&b, db, &a, da)] {
                let (more, out) = a.intersect_with_cone(&k, &da, b, &db, Some(1e-7)).unwrap();
                assert!(!more, "flags={flags}");
                assert_axial_lines(&out, [a, b], 2, 0.0, 10.0);
                assert_eq!(
                    out.curve_types,
                    vec![TsectCurveType::Crossing; 2],
                    "flags={flags}"
                );
            }
        }
    }

    #[test]
    fn issue711_axial_trims_respect_both_parameterizations_and_axis_directions() {
        let k = Kernel::default();
        for flags in 0..32 {
            let reverse = flags & 16 != 0;
            let a = cylinder(&k, Vec3::ZERO, false, flags & 1 != 0, flags & 2 != 0);
            let b = cylinder(
                &k,
                Vec3::new(6.0, 0.0, if reverse { 12.0 } else { 0.0 }),
                reverse,
                flags & 4 != 0,
                flags & 8 != 0,
            );
            let da = axial_domain(&k, &a, 1.0, 9.0);
            let db = if reverse {
                axial_domain(&k, &b, 2.0, 9.0)
            } else {
                axial_domain(&k, &b, 3.0, 10.0)
            };
            let (more, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
            assert!(!more, "flags={flags}");
            assert_axial_lines(&out, [&a, &b], 2, 3.0, 9.0);
            assert_eq!(out.curve_types, vec![TsectCurveType::Crossing; 2]);
        }
    }

    #[test]
    fn issue711_upper_trim_shortens_lines_and_tangent_lines() {
        let k = Kernel::default();
        let a = cylinder(&k, Vec3::ZERO, false, false, false);
        for (offset, count, kind) in [
            (6.0, 2, TsectCurveType::Crossing),
            (10.0, 1, TsectCurveType::Tangent),
        ] {
            let b = cylinder(&k, Vec3::new(offset, 0.0, 0.0), false, false, false);
            for (end_a, end_b) in [(4.0, 12.0), (12.0, 4.0)] {
                let da = axial_domain(&k, &a, 0.0, end_a);
                let db = axial_domain(&k, &b, 0.0, end_b);
                let (more, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
                assert!(!more);
                assert_axial_lines(&out, [&a, &b], count, 0.0, 4.0);
                assert_eq!(out.curve_types, vec![kind; count]);
            }
        }
    }

    #[test]
    fn issue711_lines_end_where_either_face_ends() {
        let k = Kernel::default();
        let a = cylinder(&k, Vec3::ZERO, false, false, false);
        let b = cylinder(&k, Vec3::new(6.0, 0.0, 0.0), false, false, false);
        // The full line's bottom (0) and middle (6) are both outside this
        // overlap: the lines are clipped to the faces and tested inside them.
        let da = axial_domain(&k, &a, 1.0, 4.0);
        let db = axial_domain(&k, &b, 2.0, 5.0);
        let (more, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
        assert!(!more);
        assert_axial_lines(&out, [&a, &b], 2, 2.0, 4.0);
        assert_eq!(out.curve_types, vec![TsectCurveType::Crossing; 2]);
        // A line's bottom in both faces does not make it run on past the
        // shorter face's top.
        let da = axial_domain(&k, &a, 0.0, 4.0);
        let db = b.rev().base().natural_uv_domain();
        let (more, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
        assert!(!more);
        assert_axial_lines(&out, [&a, &b], 2, 0.0, 4.0);
        assert_eq!(out.curve_types, vec![TsectCurveType::Crossing; 2]);
    }

    #[test]
    fn issue711_axial_disjoint_and_touching_domains() {
        let k = Kernel::default();
        let a = cylinder(&k, Vec3::ZERO, false, false, false);
        let b = cylinder(&k, Vec3::new(6.0, 0.0, 0.0), false, false, false);
        let da = axial_domain(&k, &a, 1.0, 4.0);
        for (start_b, count) in [(5.0, 0), (4.0, 2)] {
            let db = axial_domain(&k, &b, start_b, 9.0);
            let (more, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
            assert!(!more);
            assert_eq!(out.curves_3d.len(), count);
            assert_eq!(out.curve_types, vec![TsectCurveType::Touching; count]);
            for curve in &out.curves_3d {
                let p = curve
                    .evaluate_point(&k, curve.natural_interval().min())
                    .unwrap();
                assert!((p.z - 4.0).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn issue711_trimmed_cylinder_with_nonzero_step_origin() {
        let k = Kernel::default();
        let mut a = cylinder(&k, Vec3::ZERO, false, false, false);
        let da = axial_domain(&k, &a, 2.0, 10.0);
        a.trim_with_domain(&k, &da).unwrap();
        assert!((a.rev().step_uv_domain().v_min() - 2.0).abs() < 1e-10);
        let b = cylinder(&k, Vec3::new(6.0, 0.0, 0.0), false, false, false);
        let da = axial_domain(&k, &a, 3.0, 9.0);
        let db = axial_domain(&k, &b, 4.0, 11.0);
        let (more, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
        assert!(!more);
        assert_axial_lines(&out, [&a, &b], 2, 4.0, 9.0);
    }

    #[test]
    fn issue711_coaxial_faces_apart_along_the_axis_share_nothing() {
        let k = Kernel::default();
        let a = cylinder(&k, Vec3::ZERO, false, false, false);
        let b = cylinder(&k, Vec3::ZERO, false, false, false);
        let da = axial_domain(&k, &a, 0.0, 4.0);
        let db = axial_domain(&k, &b, 6.0, 10.0);
        let (more, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
        assert!(!more);
        assert!(out.curves_3d.is_empty());
        // Overlapping faces still take the coincident-surface boundary curves,
        // all on the common wall.
        let db = axial_domain(&k, &b, 2.0, 10.0);
        let (_, out) = a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).unwrap();
        assert!(!out.curves_3d.is_empty());
        for curve in &out.curves_3d {
            let n = curve.natural_interval();
            for t in [n.min(), 0.5 * (n.min() + n.max()), n.max()] {
                let p = curve.evaluate_point(&k, t).unwrap();
                assert!((det::hypot(p.x, p.y) - 5.0).abs() < 1e-7, "{p:?}");
            }
        }
    }

    /// A cone whose y axis is zero has no polar converter (upstream dereferences
    /// `NULL`): converting its face domain refuses the intersection.
    #[test]
    fn parallel_cylinders_without_polar_converter_refuse() {
        let k = Kernel::default();
        let mut a = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::ZERO,
            1.5628,
            1.5628,
            0.0,
            360.0,
            1.1078,
            false,
            true,
            false,
        );
        a.make_nurb(&k).unwrap();
        let mut b = Cone::new_bounded(
            Vec3::new(0.0, 0.5539, 0.5539),
            Vec3::X,
            Vec3::Z,
            1.5628,
            1.5628,
            0.0,
            360.0,
            1.1078,
            false,
            false,
            false,
        );
        b.make_nurb(&k).unwrap();
        let da = a.rev().base().natural_uv_domain();
        let db = b.rev().base().natural_uv_domain();
        assert!(a.intersect_with_cone(&k, &da, &b, &db, Some(1e-7)).is_err());
    }

    /// Section of the radius-3 cylinder along z by the plane `x = d`, parallel to its axis,
    /// the plane owned as `owner` and the zone tolerances `zone_tols` (cone, plane).
    fn wall_section(
        k: &Kernel,
        c: &Cone,
        d: f64,
        owner: PlaneOwner,
        zone_tols: [Option<f64>; 2],
    ) -> SurfaceIntersection {
        let wall = axial_domain(k, c, 0.0, 12.0);
        wall_section_within(k, c, d, owner, zone_tols, &wall, -20.0)
    }

    /// [`wall_section`] with the requested part of the wall, `wall`, and the plane's patch
    /// from `y_min` up (to 20, and 20 either way along z).
    fn wall_section_within(
        k: &Kernel,
        c: &Cone,
        d: f64,
        owner: PlaneOwner,
        zone_tols: [Option<f64>; 2],
        wall: &Extent2d,
        y_min: f64,
    ) -> SurfaceIntersection {
        let plane = Plane::from_normal(Vec3::new(d, 0.0, 0.0), Vec3::X);
        // the patch's corners in the plane's own coordinates
        let (origin, u, v) = (
            plane.position().origin(),
            plane.position().x_axis(),
            plane.position().y_axis(),
        );
        let corners = [(y_min, -20.0), (y_min, 20.0), (20.0, -20.0), (20.0, 20.0)]
            .map(|(y, z)| Vec3::new(d, y, z) - origin)
            .map(|p| (p.dot(u), p.dot(v)));
        let low = |pick: fn(&(f64, f64)) -> f64| corners.iter().map(pick).fold(f64::MAX, f64::min);
        let high = |pick: fn(&(f64, f64)) -> f64| corners.iter().map(pick).fold(f64::MIN, f64::max);
        let plane_domain = Extent2d::from_points(
            Point2::new(low(|c| c.0), low(|c| c.1)),
            Point2::new(high(|c| c.0), high(|c| c.1)),
        );
        let (more, out) = c
            .intersect_with_plane_owned(k, wall, &plane, owner, &plane_domain, None, zone_tols)
            .unwrap();
        assert!(!more);
        out
    }

    /// The cone from radius 4 at z = 0 to radius 2 at z = 6 (axis z). Its generator from
    /// (4, 0, 0) to (2, 0, 6) runs along g = (-2, 0, 6); the plane holding it and the rim's
    /// tangent y there has the normal g x y, along (3, 0, 1). That plane touches the cone
    /// along the generator: one tangent line, its ends on the generator's ends, decided in
    /// closed form. The same plane moved 0.5 off the cone, clear of it, still goes to the
    /// general intersection, as every plane steep enough to cut a cone did before.
    #[test]
    fn a_plane_holding_a_cone_generator_touches_it_along_that_line() {
        let k = Kernel::default();
        let mut c = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            4.0,
            2.0,
            0.0,
            360.0,
            6.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let normal = Vec3::new(3.0, 0.0, 1.0).unitize_or_z();
        let plane_domain = Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0);
        let cut = |at: Vec3| {
            let plane = Plane::from_normal(at, normal);
            c.intersect_with_plane_owned(
                &k,
                &axial_domain(&k, &c, 0.0, 6.0),
                &plane,
                PlaneOwner::NoFace,
                &plane_domain,
                None,
                [None, None],
            )
            .unwrap()
        };
        let (more, out) = cut(Vec3::new(4.0, 0.0, 0.0));
        assert!(!more);
        assert_eq!(out.curve_types, vec![TsectCurveType::Tangent]);
        let CurveKind::Line(line) = out.curves_3d[0].kind() else {
            panic!("expected an analytic line");
        };
        let ivl = line.natural_interval();
        let mut ends = [
            line.evaluate_point(ivl.min()),
            line.evaluate_point(ivl.max()),
        ];
        ends.sort_by(|a, b| a.z.total_cmp(&b.z));
        for (p, want) in ends
            .iter()
            .zip([Vec3::new(4.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 6.0)])
        {
            assert!((*p - want).length() < 1e-9, "{p:?} against {want:?}");
        }
        let (more, out) = cut(Vec3::new(4.0, 0.0, 0.0) + 0.5 * normal);
        assert!(more && out.curves_3d.is_empty());
    }

    /// The plane of the test above dipped 5e-8 into the cone (toward its axis), cut at a
    /// tolerance of 1e-7. Within a cross-section it dips in by e / c = 5e-8 * sqrt(10) / 3
    /// (c = 3 / sqrt(10), the cosine of its tilt from the axis), so at z = 0 it cuts the rim of
    /// radius 4 in a chord whose ends lie sqrt(2 * 4 * 5.27e-8) = 6.5e-4 from the generator:
    /// two crossing curves, 6500 times the tolerance apart, are not one tangent line, and the
    /// plane goes to the general intersection. Exactly on the generator it is the tangent line
    /// at that tolerance too. Against a face whose zone tolerance is 1e-7, the dip is within
    /// the zone, and the plane touches the face's wall along the generator, as a plane a hair
    /// off a cylinder's wall does (WR-510).
    #[test]
    fn a_plane_dipped_into_a_cone_past_its_tolerance_crosses_it_instead_of_touching() {
        let k = Kernel::default();
        let mut c = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            4.0,
            2.0,
            0.0,
            360.0,
            6.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let normal = Vec3::new(3.0, 0.0, 1.0).unitize_or_z();
        let plane_domain = Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0);
        let cut = |at: Vec3, zone: Option<f64>| {
            let plane = Plane::from_normal(at, normal);
            c.intersect_with_plane_owned(
                &k,
                &axial_domain(&k, &c, 0.0, 6.0),
                &plane,
                PlaneOwner::NoFace,
                &plane_domain,
                Some(1e-7),
                [zone, zone],
            )
            .unwrap()
        };
        let on = Vec3::new(4.0, 0.0, 0.0);
        let dipped = on - 5e-8 * normal;
        let (more, out) = cut(dipped, None);
        assert!(more && out.curves_3d.is_empty(), "{:?}", out.curve_types);
        for (at, zone) in [(on, None), (dipped, Some(1e-7))] {
            let (more, out) = cut(at, zone);
            assert!(!more);
            assert_eq!(out.curve_types, vec![TsectCurveType::Tangent]);
        }
    }

    /// WR-510 (#1525): a plane parallel to a cylinder's axis, turned a hair off its wall,
    /// dips in by 1e-11, far below `tol` = 1e-6, but its two crossing lines each lie
    /// `sqrt(2 R depth)` = 7.7e-6 from the foot, 1.5e-5 apart, so upstream cuts the wall
    /// in two lines. Within a face's zone tolerance (1e-5) it is one tangent line.
    #[test]
    fn issue1525_plane_within_tolerance_of_wall_is_tangent() {
        let k = Kernel::default();
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            3.0,
            0.0,
            360.0,
            12.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let hair = 3.0 - 1e-11;
        let bare = [None, None];
        let zone = Some(1e-5);

        // Bare surfaces keep their two crossing lines.
        let out = wall_section(&k, &c, hair, PlaneOwner::NoFace, bare);
        assert_eq!(out.curve_types, vec![TsectCurveType::Crossing; 2]);

        // A face's zone tolerance, on the plane's face or on the cone's, makes the
        // plane one tangent line on the wall.
        for (owner, zone_tols) in [
            (PlaneOwner::Face(zone), [None, zone]),
            (PlaneOwner::NoFace, [zone, None]),
        ] {
            let out = wall_section(&k, &c, hair, owner, zone_tols);
            assert_eq!(
                out.curve_types,
                vec![TsectCurveType::Tangent],
                "{owner:?} {zone_tols:?}"
            );
            let CurveKind::Line(line) = out.curves_3d[0].kind() else {
                panic!("expected an analytic line");
            };
            let p = line.evaluate_point(line.natural_interval().min());
            assert!((p.x - 3.0).abs() < 1e-9 && p.y.abs() < 1e-9, "{p:?}");
        }

        // Clearly cutting the cylinder: two crossing lines; clearly outside: nothing.
        let out = wall_section(&k, &c, 2.0, PlaneOwner::NoFace, bare);
        assert_eq!(out.curve_types, vec![TsectCurveType::Crossing; 2]);
        assert!(wall_section(&k, &c, 4.0, PlaneOwner::NoFace, bare)
            .curves_3d
            .is_empty());
    }

    /// #31988: a plane leaning 1e-6 rad off the axis of the radius-3 cylinder along z, from 0
    /// to 12, past the parallel test's angle (3.6e-8): x = 3 - dip + 1e-6 z, so it dips `dip`
    /// into the wall at z = 0 and stands `1.2e-5 - dip` off it at z = 12. Its section is an
    /// ellipse of major radius 3 / 1e-6. With the dip and the stand-off both within a face's
    /// zone tolerance (1e-5) the plane holds the generator x = 3 and touches the wall along it:
    /// one tangent line on x = 3, y = 0. Bare surfaces keep the ellipse, and so does a face's
    /// wall the plane dips into by 3e-5, past the zone. A patch of the plane over y = 0.003 to
    /// 0.007 leaves the generator out but holds the ellipse's crossings, from y = 0.006 at
    /// z = 0: those are kept.
    #[test]
    fn a_plane_leaning_a_hair_off_a_cylinders_axis_touches_its_wall_within_the_zone() {
        let k = Kernel::default();
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            3.0,
            0.0,
            360.0,
            12.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let normal = Vec3::new(1.0, 0.0, -1e-6).unitize_or_z();
        let cut_in = |dip: f64, zone: Option<f64>, patch: Option<[f64; 2]>| {
            let origin = Vec3::new(3.0 - dip, 0.0, 0.0);
            let plane = Plane::from_normal(origin, normal);
            let plane_domain = match patch {
                None => Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0),
                Some([y0, y1]) => {
                    let (u_axis, v_axis) = (plane.position().x_axis(), plane.position().y_axis());
                    let corners = [[y0, 0.0], [y0, 12.0], [y1, 0.0], [y1, 12.0]]
                        .map(|[y, z]| Vec3::new(3.0, y, z) - origin)
                        .map(|d| [d.dot(u_axis), d.dot(v_axis)]);
                    let lo = |i: usize| corners.iter().map(|c| c[i]).fold(f64::INFINITY, f64::min);
                    let hi = |i: usize| {
                        corners
                            .iter()
                            .map(|c| c[i])
                            .fold(f64::NEG_INFINITY, f64::max)
                    };
                    Extent2d::from_bounds(lo(0), lo(1), hi(0), hi(1))
                }
            };
            let (more, out) = c
                .intersect_with_plane_owned(
                    &k,
                    &axial_domain(&k, &c, 0.0, 12.0),
                    &plane,
                    PlaneOwner::NoFace,
                    &plane_domain,
                    None,
                    [zone, zone],
                )
                .unwrap();
            assert!(!more);
            out
        };
        let cut = |dip: f64, zone: Option<f64>| cut_in(dip, zone, None);
        let zone = Some(1e-5);
        let out = cut(6e-6, zone);
        assert_eq!(out.curve_types, vec![TsectCurveType::Tangent]);
        let CurveKind::Line(line) = out.curves_3d[0].kind() else {
            panic!("expected an analytic line");
        };
        let ivl = line.natural_interval();
        for t in [ivl.min(), ivl.max()] {
            let p = line.evaluate_point(t);
            assert!((p.x - 3.0).abs() < 1e-5 && p.y.abs() < 1e-9, "{p:?}");
        }
        for (dip, zone) in [(6e-6, None), (3e-5, zone)] {
            let out = cut(dip, zone);
            assert!(
                !out.curves_3d.is_empty() && !out.curve_types.contains(&TsectCurveType::Tangent),
                "dip {dip} zone {zone:?}: {:?}",
                out.curve_types
            );
        }
        let out = cut_in(6e-6, zone, Some([0.003, 0.007]));
        assert!(
            !out.curves_3d.is_empty() && !out.curve_types.contains(&TsectCurveType::Tangent),
            "patch off the generator: {:?}",
            out.curve_types
        );
    }

    /// The wall face of the radius-3 cylinder along z swept over `start`..`end` degrees.
    fn wall_swept(k: &Kernel, start: f64, end: f64) -> Cone {
        wall_of_radius(k, 3.0, start, end)
    }

    /// [`wall_swept`] for a cylinder of `radius`.
    fn wall_of_radius(k: &Kernel, radius: f64, start: f64, end: f64) -> Cone {
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            radius,
            start,
            end,
            12.0,
            false,
            false,
            false,
        );
        c.make_nurb(k).unwrap();
        c
    }

    /// The kinds of a wall section's curves and where each line starts, as (x, y).
    fn section_lines(out: &SurfaceIntersection) -> Vec<(TsectCurveType, f64, f64)> {
        out.curve_types
            .iter()
            .zip(&out.curves_3d)
            .map(|(kind, curve)| {
                let CurveKind::Line(line) = curve.kind() else {
                    panic!("expected an analytic line");
                };
                let p = line.evaluate_point(line.natural_interval().min());
                (*kind, p.x, p.y)
            })
            .collect()
    }

    /// #20390: a plane a hair inside the wall crosses it in two lines and stays within that
    /// hair of it between them. A face that starts between the tangent line and a crossing
    /// has its own end on the plane by the zone tolerance, and touches the plane along that
    /// end: one tangent line there, not the crossing a little further on (the edge of that
    /// end and the crossing were two lines of one contact, 3.4e-5 apart in the issue's
    /// notch, and the boolean failed between them). All in closed form on the radius-3
    /// wall: the plane `x = 3 - depth` crosses it at `±acos(1 - depth / 3)`.
    #[test]
    fn a_wall_that_starts_between_the_tangent_line_and_a_crossing_touches_along_its_start() {
        let k = Kernel::default();
        let zone = Some(1e-5);
        let faces = [
            (PlaneOwner::Face(zone), [None, zone]),
            (PlaneOwner::NoFace, [zone, None]),
        ];
        let at = |deg: f64| {
            (
                3.0 * det::cos(deg.to_radians()),
                3.0 * det::sin(deg.to_radians()),
            )
        };
        let near = |got: (TsectCurveType, f64, f64), kind: TsectCurveType, (x, y): (f64, f64)| {
            got.0 == kind && (got.1 - x).abs() < 1e-12 && (got.2 - y).abs() < 1e-12
        };

        // the issue's proportions: 1.6e-10 deep (crossings at ±5.9e-4°), the face from
        // 8.6e-5°; and the wall of WR-510's test, 1e-6 deep (±0.0468°), from 0.04°
        for (depth, start) in [(1.6e-10, 8.6e-5), (1e-6, 0.04)] {
            let c = wall_swept(&k, start, 80.0);
            let d = 3.0 - depth;
            let crossing = det::acos(1.0 - depth / 3.0_f64).to_degrees();
            assert!(start < crossing, "{depth}: the face starts on the lens");
            for (owner, zone_tols) in faces {
                let lines = section_lines(&wall_section(&k, &c, d, owner, zone_tols));
                assert_eq!(lines.len(), 1, "{depth} {owner:?}: {lines:?}");
                assert!(
                    near(lines[0], TsectCurveType::Tangent, at(start)),
                    "{depth} {owner:?}: {lines:?}"
                );
            }
            // bare surfaces keep the crossing
            let lines = section_lines(&wall_section(&k, &c, d, PlaneOwner::NoFace, [None; 2]));
            assert_eq!(lines.len(), 1, "{depth}: {lines:?}");
            assert!(
                near(
                    lines[0],
                    TsectCurveType::Crossing,
                    (d, (9.0 - d * d).sqrt())
                ),
                "{depth}: {lines:?}"
            );
        }

        // the mirror image: a face that ends on the lens touches along its end
        let c = wall_swept(&k, -80.0, -0.04);
        for (owner, zone_tols) in faces {
            let lines = section_lines(&wall_section(&k, &c, 3.0 - 1e-6, owner, zone_tols));
            assert_eq!(lines.len(), 1, "{owner:?}: {lines:?}");
            assert!(
                near(lines[0], TsectCurveType::Tangent, at(-0.04)),
                "{owner:?}: {lines:?}"
            );
        }

        // not changed: a face that holds the tangent line touches along it; a face that
        // starts past the crossing meets the plane nowhere; and a plane deeper in the wall
        // than the zone tolerance (1e-4: crossings at ±0.468°) keeps its crossing
        for (owner, zone_tols) in faces {
            let c = wall_swept(&k, -0.01, 80.0);
            let lines = section_lines(&wall_section(&k, &c, 3.0 - 1e-6, owner, zone_tols));
            assert_eq!(lines.len(), 1, "{owner:?}: {lines:?}");
            assert!(
                near(lines[0], TsectCurveType::Tangent, (3.0, 0.0)),
                "{owner:?}: {lines:?}"
            );

            let c = wall_swept(&k, 0.05, 80.0);
            let out = wall_section(&k, &c, 3.0 - 1e-6, owner, zone_tols);
            assert!(out.curves_3d.is_empty(), "{owner:?}");

            let c = wall_swept(&k, 0.3, 80.0);
            let d = 3.0 - 1e-4;
            let lines = section_lines(&wall_section(&k, &c, d, owner, zone_tols));
            assert_eq!(lines.len(), 1, "{owner:?}: {lines:?}");
            assert!(
                near(
                    lines[0],
                    TsectCurveType::Crossing,
                    (d, (9.0 - d * d).sqrt())
                ),
                "{owner:?}: {lines:?}"
            );
        }
    }

    /// The touch along a wall's start is taken only where it is the faces' contact; else
    /// the crossing stays, as before. On the wall of
    /// `a_wall_that_starts_between_the_tangent_line_and_a_crossing_touches_along_its_start`
    /// (from 0.04°, the plane 1e-6 deep, its crossing at 0.0468°, `y = 0.00244949`):
    /// - a requested part of the wall that starts at 0.045°, past the surface's own start
    ///   and before the crossing, does not hold that start, so it is no edge of the face;
    /// - a plane patch from `y = 0.00235` holds the crossing but not the start's line, at
    ///   `y = 3 sin 0.04° = 0.00209440`;
    /// - with a face's zone tolerance grown to 1e-4, a plane 5e-5 deep (its crossing at
    ///   0.3308°) is past the contact tolerance the rim reads, 1e-5, so the wall crosses as
    ///   the rim does; 1e-6 deep it still touches.
    #[test]
    fn the_touch_along_a_walls_start_is_only_the_faces_own_contact() {
        let k = Kernel::default();
        let zone = Some(1e-5);
        let faces = [
            (PlaneOwner::Face(zone), [None, zone]),
            (PlaneOwner::NoFace, [zone, None]),
        ];
        let c = wall_swept(&k, 0.04, 80.0);
        let d: f64 = 3.0 - 1e-6;
        let crossing = (d, (9.0 - d * d).sqrt());
        let whole = axial_domain(&k, &c, 0.0, 12.0);
        let is = |got: &[(TsectCurveType, f64, f64)], kind: TsectCurveType, (x, y): (f64, f64)| {
            got.len() == 1
                && got[0].0 == kind
                && (got[0].1 - x).abs() < 1e-12
                && (got[0].2 - y).abs() < 1e-12
        };
        let start = (
            3.0 * det::cos(0.04_f64.to_radians()),
            3.0 * det::sin(0.04_f64.to_radians()),
        );

        // the requested part of the wall from 0.045°
        let part = Extent2d::from_points(
            c.convert_uv_from_step_to_nurbs(&k, Point2::new(0.045, 0.0))
                .unwrap(),
            c.convert_uv_from_step_to_nurbs(&k, Point2::new(80.0, 12.0))
                .unwrap(),
        );
        for (owner, zone_tols) in faces {
            let lines = section_lines(&wall_section_within(
                &k, &c, d, owner, zone_tols, &part, -20.0,
            ));
            assert!(
                is(&lines, TsectCurveType::Crossing, crossing),
                "{owner:?}: {lines:?}"
            );

            // the plane's patch from y = 0.00235, and one from y = 0.002 that holds the start
            let lines = section_lines(&wall_section_within(
                &k, &c, d, owner, zone_tols, &whole, 0.00235,
            ));
            assert!(
                is(&lines, TsectCurveType::Crossing, crossing),
                "{owner:?}: {lines:?}"
            );
            let lines = section_lines(&wall_section_within(
                &k, &c, d, owner, zone_tols, &whole, 0.002,
            ));
            assert!(
                is(&lines, TsectCurveType::Tangent, start),
                "{owner:?}: {lines:?}"
            );
        }

        // a wall nearly all the way round, from -0.01° to 359.98°, holds the tangent line:
        // the rule's premise fails, whatever the tolerances (here a zone tolerance of 1e-7,
        // under the plane's depth, so the tangent line is not taken either). Its start lies
        // between the tangent line and the crossing at -0.0468°, but that crossing is at
        // the wall's other end; both crossings stay.
        let round = wall_swept(&k, -0.01, 359.98);
        let tight = Some(1e-7);
        let lines = section_lines(&wall_section(
            &k,
            &round,
            d,
            PlaneOwner::NoFace,
            [tight, None],
        ));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines
                .iter()
                .all(|l| l.0 == TsectCurveType::Crossing && (l.1 - d).abs() < 1e-12),
            "{lines:?}"
        );
        assert!(
            (lines[0].2 + lines[1].2).abs() < 1e-12
                && (lines[0].2.abs() - crossing.1).abs() < 1e-12,
            "{lines:?}"
        );

        // a wall so small that its whole circle lies within the contact tolerance of the
        // plane (radius 5e-6, the plane through its axis) touches it at no single line: the
        // rim keeps its crossings there, and so does the wall, swept from 10° to 170°, at 90°
        let tiny = wall_of_radius(&k, 5e-6, 10.0, 170.0);
        for (owner, zone_tols) in faces {
            let lines = section_lines(&wall_section(&k, &tiny, 0.0, owner, zone_tols));
            assert!(
                is(&lines, TsectCurveType::Crossing, (0.0, 5e-6)),
                "{owner:?}: {lines:?}"
            );
        }

        // a zone tolerance grown past the contact tolerance
        let grown = Some(1e-4);
        let c = wall_swept(&k, 0.2, 80.0);
        for (owner, zone_tols) in [
            (PlaneOwner::Face(grown), [None, grown]),
            (PlaneOwner::NoFace, [grown, None]),
        ] {
            let d: f64 = 3.0 - 5e-5;
            let lines = section_lines(&wall_section(&k, &c, d, owner, zone_tols));
            assert!(
                is(&lines, TsectCurveType::Crossing, (d, (9.0 - d * d).sqrt())),
                "{owner:?}: {lines:?}"
            );
        }
        let c = wall_swept(&k, 0.04, 80.0);
        for (owner, zone_tols) in [
            (PlaneOwner::Face(grown), [None, grown]),
            (PlaneOwner::NoFace, [grown, None]),
        ] {
            let lines = section_lines(&wall_section(&k, &c, 3.0 - 1e-6, owner, zone_tols));
            assert!(
                is(&lines, TsectCurveType::Tangent, start),
                "{owner:?}: {lines:?}"
            );
        }
    }

    /// WR-510 (#1525): a face swept over 0.04°..0.06° only, cut by the plane `x = 3 - 1e-6`.
    /// The tangent line at 0° is outside the face; the crossing at +0.0468° is inside it,
    /// and bare surfaces keep it. (Where a face's zone tolerance holds the plane in contact
    /// with the wall, the face touches the plane along its start, at 0.04°:
    /// `a_wall_that_starts_between_the_tangent_line_and_a_crossing_touches_along_its_start`.)
    #[test]
    fn issue1525_tangent_line_outside_sweep_keeps_crossing() {
        let k = Kernel::default();
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            3.0,
            0.04,
            0.06,
            12.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let d = 3.0 - 1e-6;
        let out = wall_section(&k, &c, d, PlaneOwner::NoFace, [None, None]);
        assert_eq!(out.curve_types, vec![TsectCurveType::Crossing]);
        let CurveKind::Line(line) = out.curves_3d[0].kind() else {
            panic!("expected an analytic line");
        };
        let p = line.evaluate_point(line.natural_interval().min());
        let y = (3.0 * 3.0 - d * d).sqrt();
        assert!((p.x - d).abs() < 1e-9 && (p.y - y).abs() < 1e-9, "{p:?}");
    }

    #[test]
    fn general_dispatch_preserves_cone_and_all_parameters() {
        let k = Kernel::default();
        let cone = Cone::empty(false);
        let torus = Surface::from(crate::surface::torus::Torus::empty());
        let domain = Extent2d::from_bounds(1.0, 2.0, 3.0, 4.0);
        let other_domain = Extent2d::from_bounds(-1.0, -2.0, 5.0, 6.0);
        // A torus has no case in the native switch: the general intersector gets every
        // parameter unchanged.
        let error = cone.global_surface_intersect_with(&k, &domain,
            IntersectTarget::Surface(&torus), &other_domain, [false, true], Some(0.0123), Some(0.456),
            |request| {
                assert!(core::ptr::eq(request.kernel, &raw const k));
                assert!(core::ptr::eq(request.cone, &raw const cone));
                assert_eq!(*request.domain, domain);
                assert_eq!(*request.other_domain, other_domain);
                assert_eq!(request.use_surface_edges, [false, true]);
                assert_eq!(request.approx_tol_3d, Some(0.0123));
                assert_eq!(request.ang_tol_rad, Some(0.456));
                assert!(matches!(request.other, IntersectTarget::Surface(s) if core::ptr::eq(s, &raw const torus)));
                Err(SolidError::sm_err("test::general_dispatch"))
            }).unwrap_err();
        assert_eq!(error.operation(), "test::general_dispatch");
    }

    #[test]
    fn cylinder_target_reaches_intersect_with_cone() {
        let k = Kernel::default();
        let cone = Cone::empty(false);
        let cylinder = Cone::empty(true);
        let domain = Extent2d::from_bounds(1.0, 2.0, 3.0, 4.0);
        // v1.0.1 SmCone::GlobalSurfaceIntersect (SmCone.cpp:2376-2377) handles
        // SmCylinder_TYPE with SmCone_TYPE in IntersectWithCone; the empty cylinder
        // fails there, before any general fallback.
        let error = cone
            .global_surface_intersect_with(
                &k,
                &domain,
                IntersectTarget::Cone(&cylinder),
                &domain,
                [true, true],
                None,
                None,
                |_| Err(SolidError::sm_err("test::general_dispatch")),
            )
            .unwrap_err();
        assert_ne!(error.operation(), "test::general_dispatch");
    }

    #[test]
    fn identical_object_needs_no_geometry_or_general_fallback() {
        let k = Kernel::default();
        let cone = Cone::empty(false);
        let domain = Extent2d::new();
        let result = cone
            .global_surface_intersect_with(
                &k,
                &domain,
                IntersectTarget::Cone(&cone),
                &domain,
                [true, false],
                None,
                None,
                |_| panic!("same native object must finish before general fallback"),
            )
            .unwrap();
        assert!(result.curves_3d.is_empty());
    }

    #[test]
    fn boundary_dedup_validates_parallel_arrays() {
        let k = Kernel::default();
        let mut valid = SurfaceIntersection::default();
        add(
            &mut valid,
            Curve::from(BSplineCurve::create_degenerate_curve(3, Vec3::ZERO).unwrap()),
            TsectCurveType::Crossing,
        );
        for first in [false, true] {
            for field in 0..4 {
                for count in [0, 2] {
                    let mut malformed = valid.clone();
                    match field {
                        0 => malformed.surface1_uv_curves.resize(count, None),
                        1 => malformed.surface2_uv_curves.resize(count, None),
                        2 => malformed
                            .curve_types
                            .resize(count, TsectCurveType::Crossing),
                        _ => malformed.deviations.resize(count, 0.0),
                    }
                    let (mut out, second) = if first {
                        (malformed, valid.clone())
                    } else {
                        (valid.clone(), malformed)
                    };
                    let error =
                        append_boundary_intersections(&k, &mut out, second, 1e-7).unwrap_err();
                    assert!(
                        error.operation() == OP
                            && error.upstream_status() == Some(crate::error::SM_ERR),
                        "first={first} field={field} count={count}: {error}"
                    );
                    // No removals occurred before the contract failure.
                    assert_eq!(out.curves_3d.len(), 1);
                }
            }
        }
        // Different curve counts between bundles are valid; each bundle only
        // needs its own parallel arrays to agree.
        let mut out = valid;
        append_boundary_intersections(&k, &mut out, SurfaceIntersection::default(), 1e-7).unwrap();
        assert_eq!(out.curves_3d.len(), 1);
        assert_eq!(out.surface1_uv_curves.len(), 1);
        assert_eq!(out.surface2_uv_curves.len(), 1);
        assert_eq!(out.curve_types.len(), 1);
        assert_eq!(out.deviations.len(), 1);
    }

    /// A cone of semi-angle 89.99° against a coaxial cylinder, both far
    /// from the origin. The analytic circle's radial error grows with the slope even
    /// when the axial shift stays inside the tolerance. Either the analytic path
    /// falls back, or the reported deviation stays within the tolerance.
    #[test]
    fn coaxial_steep_coaxial_cone_cylinder_keeps_deviation_within_tol() {
        let k = Kernel::default();
        let slope = det::tan(89.99_f64.to_radians());
        let origin = Vec3::new(1e5, 1e5, 1e5);
        let mut cone = Cone::new_bounded(
            origin,
            Vec3::X,
            Vec3::Y,
            1.0,
            1.0 + 0.01 * slope,
            0.0,
            360.0,
            0.01,
            false,
            false,
            false,
        );
        cone.make_nurb(&k).unwrap();
        let mut cylinder = Cone::new_cylinder_bounded(
            origin,
            Vec3::X,
            Vec3::Y,
            1.0 + 0.005 * slope,
            0.0,
            360.0,
            0.01,
            false,
            false,
            false,
        );
        cylinder.make_nurb(&k).unwrap();
        let domain = cone.rev().base().natural_uv_domain();
        let other = cylinder.rev().base().natural_uv_domain();
        let (more, out) = cone
            .intersect_with_cone(&k, &domain, &cylinder, &other, Some(1e-7))
            .unwrap();
        // Cone against cylinder takes the general intersector, never an analytic circle.
        assert!(
            more,
            "a coaxial cone and cylinder fall back to the general intersector"
        );
        assert!(
            more || (!out.deviations.is_empty() && out.deviations[0] <= 1e-7),
            "more={more} deviations={:?}",
            out.deviations
        );
    }

    /// Two cones meet on a circle of radius 5e-13, above roundoff and
    /// below `EFF_ZERO`. Fall back, or emit a degenerate touching curve. A crossing,
    /// or no curve at all, drops the contact.
    #[test]
    fn coaxial_apex_circle_below_eff_zero_falls_back_or_touches() {
        let k = Kernel::default();
        let mut a = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            0.0,
            10.0,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        a.make_nurb(&k).unwrap();
        let radius = 5e-13;
        let mut b = Cone::new_bounded(
            Vec3::new(0.0, 0.0, radius),
            Vec3::X,
            Vec3::Y,
            radius,
            20.0 + radius,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        b.make_nurb(&k).unwrap();
        let domain = a.rev().base().natural_uv_domain();
        let other = b.rev().base().natural_uv_domain();
        let (more, out) = a
            .intersect_with_cone(&k, &domain, &b, &other, Some(1e-7))
            .unwrap();
        // Two coaxial cones take the general intersector, never an analytic circle.
        assert!(
            more,
            "two coaxial cones fall back to the general intersector"
        );
        assert!(
            more || (!out.curve_types.is_empty()
                && out
                    .curve_types
                    .iter()
                    .all(|t| *t == TsectCurveType::Touching)),
            "more={more} curve_types={:?}",
            out.curve_types
        );
    }

    /// Two externally tangent cylinders shifted back to the origin from `1e5` keep their
    /// tangent line across the `~5e-12` coordinate quantization rounding when the kernel
    /// records the origin shift scale, while a genuine `1e-7` gap still produces no line.
    #[test]
    fn parallel_tangent_cylinders_keep_line_across_origin_shift_rounding() {
        let k = Kernel::default();
        let make_pin = |origin: Vec3| {
            let mut c = Cone::new_cylinder_bounded(
                origin,
                Vec3::X,
                Vec3::Y,
                0.07,
                0.0,
                360.0,
                0.3,
                false,
                false,
                false,
            );
            c.make_nurb(&k).unwrap();
            c
        };
        let a = make_pin(Vec3::new(0.0, -0.07, -0.14));
        let b_roundoff = make_pin(Vec3::new(0.0, 0.07 + 5e-12, -0.14));
        let b_apart = make_pin(Vec3::new(0.0, 0.07 + 1e-7, -0.14));
        let da = a.rev().base().natural_uv_domain();
        let db_r = b_roundoff.rev().base().natural_uv_domain();
        let db_a = b_apart.rev().base().natural_uv_domain();

        // Without an active origin shift scale, 5e-12 > 2 * EFF_ZERO drops the line.
        let (more0, out0) = a
            .intersect_with_cone(&k, &da, &b_roundoff, &db_r, Some(5e-6))
            .unwrap();
        assert!(!more0);
        assert!(out0.curves_3d.is_empty());

        // With origin_shift_scale = 1e5, the quantization rounding is covered, while 1e-7
        // separation still produces no tangent line.
        k.caches.origin_shift_scale.set(1e5);
        let (more1, out1) = a
            .intersect_with_cone(&k, &da, &b_roundoff, &db_r, Some(5e-6))
            .unwrap();
        assert!(!more1);
        assert_eq!(out1.curves_3d.len(), 1);
        assert_eq!(out1.curve_types, vec![TsectCurveType::Tangent]);

        let (more2, out2) = a
            .intersect_with_cone(&k, &da, &b_apart, &db_a, Some(5e-6))
            .unwrap();
        assert!(!more2);
        assert!(out2.curves_3d.is_empty());
        k.caches.origin_shift_scale.set(0.0);
    }

    /// #33610: the cone from radius 1 at z = 0 to radius 2 at z = 1 (axis z, apex at
    /// z = -1, slope 1) and the plane x = 1, tangent to its narrow rim at (1, 0, 0), meet in
    /// the hyperbola `(1, sinh u, cosh u - 1)` (`section_touching_a_rim`, `a = b = 1`). A
    /// patch of the plane on the outer side of the hyperbola's tangent at `u = 1/2` (its
    /// side along that tangent, the patch on the side away from the branch) meets the
    /// section in that tangent point only: the trim's point piece, a touch. Its interval is
    /// the point curve's `[0, 1]`, inside the hyperbola's `±acosh 2`, so the vertex check
    /// passed it and it was typed a crossing. A patch the branch runs through keeps its arc
    /// as a crossing.
    #[test]
    fn a_rim_section_grazing_a_side_of_the_plane_from_outside_is_a_touch() {
        let k = Kernel::default();
        let mut c = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            1.0,
            2.0,
            0.0,
            360.0,
            1.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let wall = axial_domain(&k, &c, 0.0, 1.0);
        let zone = Some(1e-5);
        let (sh, ch) = (det::sinh(0.5), det::cosh(0.5));
        let touch = Vec3::new(1.0, sh, ch - 1.0);
        // the plane's u along the tangent there, its v away from the branch's outer side,
        // so its normal is +x
        let n = sqrt(ch * ch + sh * sh);
        let along = Vec3::new(0.0, ch / n, sh / n);
        let toward = Vec3::new(0.0, -sh / n, ch / n);
        let section = |domain: Extent2d| {
            let mut plane = Plane::new(
                touch,
                along,
                toward,
                crate::geom::vector2d::Vec2::new(1.0, 1.0),
                &domain,
            );
            plane.make_nurb().unwrap();
            let (more, out) = c
                .intersect_with_plane_owned(
                    &k,
                    &wall,
                    &plane,
                    PlaneOwner::Face(zone),
                    &domain,
                    None,
                    [None, zone],
                )
                .unwrap();
            assert!(!more);
            out
        };

        // the patch below the tangent: one touch at the tangent point
        let out = section(Extent2d::from_bounds(-1.0, -1.0, 1.0, 0.0));
        assert_eq!(out.curves_3d.len(), 1, "{:?}", out.curve_types);
        assert_eq!(out.curve_types, [TsectCurveType::Touching]);
        let point = &out.curves_3d[0];
        assert!(point.is_degenerate(&k, EFF_ZERO, None).unwrap());
        let ivl = point.natural_interval();
        let p = point.evaluate_point(&k, ivl.mid()).unwrap();
        // A graze is a double root: the trim's tolerance (`EFF_ZERO_SQRT`, no approximation
        // tolerance given) holds the point within it of the side, and so along the side
        // within `sqrt(2 R tol)` of the tangent point, `R = (sh^2 + ch^2)^(3/2)` the radius
        // of curvature there. On the hyperbola: `x = 1`, `(1 + z)^2 - y^2 = 1`.
        let tol = EFF_ZERO_SQRT;
        let radius = n * n * n;
        assert!((p - touch).dot(toward).abs() <= tol, "{p:?}");
        assert!(p.distance(touch) <= sqrt(2.0 * radius * tol), "{p:?}");
        assert!((p.x - 1.0).abs() < 1e-12, "{p:?}");
        assert!(
            ((1.0 + p.z) * (1.0 + p.z) - p.y * p.y - 1.0).abs() < 1e-9,
            "{p:?}"
        );

        // the patch across the tangent: the hyperbola's arc through it, a crossing
        let out = section(Extent2d::from_bounds(-1.0, -1.0, 1.0, 0.1));
        assert!(!out.curves_3d.is_empty());
        for (curve, kind) in out.curves_3d.iter().zip(&out.curve_types) {
            assert!(!curve.is_degenerate(&k, EFF_ZERO, None).unwrap());
            assert_eq!(*kind, TsectCurveType::Crossing);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
