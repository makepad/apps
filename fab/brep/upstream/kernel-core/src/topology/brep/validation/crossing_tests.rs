
    use super::first_crossing;
    use crate::boolean::apart::finish_side_by_side_tail;
    use crate::boolean::merge::p3::combine_brep;
    use crate::kernel::Kernel;
    use crate::math::Vec3;
    use crate::primitive::api_primitives::create_box;

    /// A face quadratic in U and linear in V with an interior V knot at 0.5, its 3 x 3 net flat
    /// at z = 0 but for the middle point at z = 2, reaches z = 1 at (0.5, 0.5) (the quadratic
    /// Bernstein weights 1/4, 1/2, 1/4 times the middle V column) while its four boundary curves
    /// stay at z = 0. The loose box, of its edges and vertices, stops below z = 0.5, so an edge
    /// crossing the bulge at z = 0.75..1 would be ruled out before any solve; the crossing
    /// test's box holds the bulge.
    #[test]
    fn the_face_box_holds_a_linear_face_that_bulges_between_interior_knots() {
        use crate::geom::extent2d::Extent2d;
        use crate::geom::tol::USE_DEFAULT;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        use crate::query::face::p1::calculate_bounding_box;
        use crate::surface::surface::Surface;
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p3::new_brep;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        use crate::topology::brep_cache::{arena_identity, CacheObject};
        use crate::topology::topology_traverser::Marks;
        let point =
            |i: u32, j: u32, z: f64| CPoint::new(f64::from(i) / 2.0, f64::from(j) / 2.0, z, 1.0);
        let rows: Vec<Vec<CPoint>> = (0..3u32)
            .map(|i| {
                (0..3u32)
                    .map(|j| point(i, j, if i == 1 && j == 1 { 2.0 } else { 0.0 }))
                    .collect()
            })
            .collect();
        let net = NlSurface::new(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(net, false));
        let mut k = Kernel::default();
        let mut b = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let mut state = ArenaNotifyState::new(&b);
        let mut env = state.env(None);
        let mut marks = Marks::default();
        let keys = |f| arena_identity(CacheObject::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &keys,
        };
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let face =
            create_face_from_surface(&mut k, &mut b, Some(surface), &domain, &mut fenv).unwrap();
        let loose = calculate_bounding_box(&k, &b, face, false).unwrap();
        assert!(
            loose.max_at(2) < 0.5,
            "the loose box stops at its edges: {loose:?}"
        );
        let held = super::face_box(&k, &b, face).unwrap().expect("a box");
        for (i, c) in [0.5, 0.5, 1.0].into_iter().enumerate() {
            assert!(held.min_at(i) <= c && c <= held.max_at(i), "{held:?}");
        }
    }

    /// Two overlapping boxes put into one body side by side with no intersection step (#33722):
    /// each box's edges run through the other's faces, and the test finds one, inside the
    /// overlap; one box alone, and the two boxes apart in one body, have none. (The operations
    /// that join bodies this way prove them apart first, `boolean::apart`; the body is made here
    /// by hand.)
    #[test]
    fn overlapping_boxes_in_one_body_cross_and_apart_ones_do_not() {
        let mut k = Kernel::default();
        let mut a = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        assert_eq!(first_crossing(&k, &a).unwrap(), None);
        let b = create_box(&mut k, Vec3::new(5.0, 5.0, 5.0), 10.0, 10.0, 10.0).unwrap();
        combine_brep(&mut k, &mut a, &b, None, None, true).unwrap();
        finish_side_by_side_tail(&mut k, &mut a).unwrap();
        assert_eq!(a.face_list().len(), 12);
        let c = first_crossing(&k, &a)
            .unwrap()
            .expect("the boxes' faces cross");
        // one box's edge passes through the other's face inside their common box [5, 10]^3
        for x in [c.at.x, c.at.y, c.at.z] {
            assert!((5.0 - 1e-9..=10.0 + 1e-9).contains(&x), "{c:?}");
        }
        let mut a = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let b = create_box(&mut k, Vec3::new(20.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        combine_brep(&mut k, &mut a, &b, None, None, true).unwrap();
        finish_side_by_side_tail(&mut k, &mut a).unwrap();
        assert_eq!(first_crossing(&k, &a).unwrap(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
