
    use super::*;

    fn rotated_basis() -> [Vec3; 3] {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        [
            Vec3::new(s, 0.0, -s),
            Vec3::new(0.5, s, 0.5),
            Vec3::new(0.5, -s, 0.5),
        ]
    }

    /// `my_test_pseudobox` (`tests/prog_test/src/smCurveTest.cpp`).
    #[test]
    fn my_test_pseudobox() {
        let [b0, b1, b2] = rotated_basis();
        let mut pb = PseudoBox::new();
        pb.set_basis(b0, b1, b2).unwrap();
        pb.add_point(Vec3::new(0.3, 0.2, 0.1));
        pb.add_point(Vec3::new(0.2, 0.3, 0.4));
        pb.add_point(Vec3::new(0.25, 0.4, 0.3));
        assert!(pb.distance_to_point(Vec3::new(0.25, 0.3, 0.2)) <= EFF_ZERO);
        assert!(pb.distance_to_point(Vec3::new(6.0, 3.0, 0.5)) >= EFF_ZERO);

        let mut pb2 = PseudoBox::new();
        pb2.add_point(Vec3::new(0.8, 0.2, 0.3));
        pb2.add_point(Vec3::new(0.9, 0.3, 0.4));
        assert!(pb.are_disjoint(&pb2, None));
        pb2.add_point(Vec3::new(0.25, 0.4, 0.3));
        assert!(!pb.are_disjoint(&pb2, None));
    }

    /// SCX catalogue 149: a box on the 45-degree basis x, (x + y)/sqrt 2, z over [0,1]^3, the
    /// parallelogram O(0,0) A(1,0) C(1+s,s) B(s,s) (s = 1/sqrt 2) times z 0..1. From
    /// (-2, 0.72, 0.5) the nearest point is the corner line at O, sqrt(4 + 0.72^2) away
    /// (upstream: the line at B, 0.58 more). From (1, 2, 0.5) it is the face y = s, 2 - s
    /// away (upstream: the line at B, sqrt((1-s)^2 + (2-s)^2)). Inside, 0.
    #[test]
    fn skew_box_distance_is_to_the_nearest_face() {
        let s = sqrt(0.5);
        let mut pb = PseudoBox::new();
        pb.set_basis(Vec3::X, Vec3::new(s, s, 0.0), Vec3::Z)
            .unwrap();
        pb.add_point(Vec3::ZERO);
        pb.add_point(Vec3::new(1.0 + s, s, 1.0));
        let near = |p: Vec3, want: f64| {
            let got = pb.distance_to_point(p);
            assert!((got - want).abs() < 1e-12, "{p:?}: {got} against {want}");
        };
        near(Vec3::new(-2.0, 0.72, 0.5), sqrt(4.0 + 0.72 * 0.72));
        near(Vec3::new(1.0, 2.0, 0.5), 2.0 - s);
        near(Vec3::new(1.0, 0.3, 0.5), 0.0);
        near(Vec3::new(1.0, -0.5, 3.0), sqrt(4.25));
    }

    #[test]
    fn axis_aligned_box_queries() {
        let e = Extent3d::from_bounds(0.0, 0.0, 0.0, 2.0, 3.0, 4.0);
        let pb = PseudoBox::from_extent3d(&e);
        assert_eq!(pb.volume(), 24.0);
        assert_eq!(pb.xy_area(), 6.0);
        assert_eq!(pb.max_dimension(), 4.0);
        assert_eq!(pb.is_axis_aligned(), Some([1, 2, 3]));
        assert!(pb.contains_point(Vec3::new(1.0, 1.0, 1.0), 0.0));
        assert_eq!(pb.distance_to_point(Vec3::new(5.0, 1.0, 1.0)), 3.0);
        assert_eq!(pb.distance_to_point(Vec3::new(5.0, 7.0, 1.0)), 5.0);
        assert_eq!(
            pb.intersect_line(Vec3::new(-1.0, 1.0, 1.0), Vec3::X)
                .unwrap(),
            LineHit::Segment(1.0, 3.0)
        );
        assert_eq!(
            pb.intersect_line(Vec3::new(-1.0, 9.0, 1.0), Vec3::X)
                .unwrap(),
            LineHit::Miss
        );
        assert!(pb.intersect_line(Vec3::ZERO, Vec3::ZERO).is_err());
        let c = pb.corners();
        assert_eq!(c[6], Vec3::new(2.0, 3.0, 4.0));
        assert_eq!(pb.edges()[11], Vec3::new(2.0, 3.0, 4.0));
        assert!(pb.is_bounded());
        assert!(!pb.is_planar(EFF_ZERO).is_planar);
        let flat = pb.project_to_plane(&Projection::Parallel {
            point: Vec3::ZERO,
            normal: Vec3::Z,
        });
        let flat = flat.unwrap();
        assert!(flat.is_planar(EFF_ZERO).is_planar);
    }

    /// The normal of a flat box runs along its last flat basis vector: a box flat along its
    /// first or second basis vector only (a half ring's box on the world axes is flat along
    /// x) gets that vector, where `basis[0] × basis[1]` lay in the plane. A box flat along its
    /// last, or flat nowhere, keeps `basis[0] × basis[1]`. Every set of flat intervals, the
    /// flat ones a hair thick (below the box's scaled zero) or none.
    #[test]
    fn planar_normal_is_the_flat_direction() {
        let basis = rotated_basis();
        // (flat intervals, the basis vector the normal runs along)
        let cases: [(&[usize], usize); 8] = [
            (&[], 2),
            (&[0], 0),
            (&[1], 1),
            (&[2], 2),
            (&[0, 1], 1),
            (&[0, 2], 2),
            (&[1, 2], 2),
            (&[0, 1, 2], 2),
        ];
        for (flat, along) in cases {
            let mut pb = PseudoBox::new();
            pb.set_basis(basis[0], basis[1], basis[2]).unwrap();
            for i in 0..3 {
                let ivl = if flat.contains(&i) {
                    Extent1d::from_min_max(0.5, 0.5 + 1e-15)
                } else {
                    Extent1d::from_min_max(-1.0, 2.0)
                };
                pb.set_interval(i, ivl).unwrap();
            }
            let planar = pb.is_planar(EFF_ZERO);
            assert_eq!(planar.is_planar, !flat.is_empty(), "flat {flat:?}");
            let n = planar.normal.unitize().unwrap();
            for (i, b) in basis.iter().enumerate() {
                let want = if i == along { 1.0 } else { 0.0 };
                assert!(
                    (n.dot(*b).abs() - want).abs() < 1e-12,
                    "flat {flat:?}: normal {n:?} against basis {i}"
                );
            }
        }
    }

    #[test]
    fn singular_basis_rejected() {
        let mut pb = PseudoBox::new();
        assert!(pb.set_basis(Vec3::X, Vec3::X, Vec3::Z).is_err());
        assert_eq!(pb, PseudoBox::new());
        assert!(pb.set_interval(3, Extent1d::new()).is_err());
    }

    /// `Extent3d::circumscribe` reads the basis -> axis map by basis (WR-5): a cycled
    /// basis puts each interval on its basis's axis.
    #[test]
    fn circumscribe_axis_cycle_by_basis() {
        let ivl = Extent1d::from_min_max;
        let pb = PseudoBox::from_basis_intervals(
            [Vec3::Y, Vec3::Z, Vec3::X],
            [ivl(1.0, 2.0), ivl(3.0, 5.0), ivl(-7.0, -6.0)],
        );
        assert_eq!(pb.is_axis_aligned(), Some([2, 3, 1]));
        let fixed = Extent3d::from_pseudo_box(&pb);
        assert_eq!(fixed.min(), Vec3::new(-7.0, 1.0, 3.0));
        assert_eq!(fixed.max(), Vec3::new(-6.0, 2.0, 5.0));

        // Controls: an identity basis and a pure sign flip.
        for (basis, map, min, max) in [
            (
                [Vec3::X, Vec3::Y, Vec3::Z],
                [1, 2, 3],
                Vec3::new(1.0, 3.0, -7.0),
                Vec3::new(2.0, 5.0, -6.0),
            ),
            (
                [-Vec3::X, Vec3::Y, -Vec3::Z],
                [-1, 2, -3],
                Vec3::new(-2.0, 3.0, 6.0),
                Vec3::new(-1.0, 5.0, 7.0),
            ),
        ] {
            let control = PseudoBox::from_basis_intervals(
                basis,
                [ivl(1.0, 2.0), ivl(3.0, 5.0), ivl(-7.0, -6.0)],
            );
            assert_eq!(control.is_axis_aligned(), Some(map));
            let e = Extent3d::from_pseudo_box(&control);
            assert_eq!((e.min(), e.max()), (min, max));
        }
    }

    /// A singular (uninitialised) basis with huge intervals reaches the failing
    /// `MakeUnitOrthoVectors` branch of `ProjectToPlane`.
    #[test]
    fn project_make_ortho_failure() {
        let ivl = Extent1d::from_min_max;
        let pb = PseudoBox::from_basis_intervals(
            [Vec3::X, Vec3::X, Vec3::Z],
            [ivl(-1e70, 1e70), ivl(-1e70, 1e70), ivl(0.0, 1e70)],
        );
        assert!(!pb.assert_defined());
        let mut out = PseudoBox::new();
        out.set_basis(Vec3::Y, Vec3::Z, Vec3::X).unwrap();
        let proj = Projection::Parallel {
            point: Vec3::ZERO,
            normal: Vec3::Z,
        };
        assert!(pb.project_to_plane_into(&proj, &mut out).is_err());
        assert_eq!(out.basis_vector(0), Some(Vec3::Z));
        assert!(out.intervals().iter().all(Extent1d::is_init));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
