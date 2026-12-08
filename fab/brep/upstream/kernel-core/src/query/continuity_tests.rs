
    use super::*;
    use crate::kernel::KernelOptions;
    use crate::primitive::api_primitives::create_plane;
    use crate::primitive::api_primitives::{create_cylinder, create_sphere};
    use crate::topology::face::p1::turn_over;

    /// A point above a flat sheet and one below are on its two sides, one on it is on it; the
    /// sheet turned over ([`turn_over`]) swaps the two sides, the point on it still on it, and
    /// turned over again they are as they were.
    #[test]
    fn points_above_and_below_a_sheet_are_on_its_two_sides() {
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = create_plane(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0).unwrap();
        let f = b.face_list()[0];
        let at = |b: &Brep, z: f64| {
            point_side(&k, b, f, Point3::new(1.0, 1.0, z), 1e-9)
                .unwrap()
                .unwrap()
        };
        let (up, down) = (at(&b, 3.0), at(&b, -3.0));
        assert!(
            matches!(
                (up, down),
                (FaceSide::Front, FaceSide::Back) | (FaceSide::Back, FaceSide::Front)
            ),
            "{up:?} {down:?}"
        );
        assert_eq!(at(&b, 0.0), FaceSide::On);
        turn_over(&k, &mut b, f).unwrap();
        assert_eq!((at(&b, 3.0), at(&b, -3.0)), (down, up), "point_side swaps");
        assert_eq!(at(&b, 0.0), FaceSide::On);
        turn_over(&k, &mut b, f).unwrap();
        assert_eq!((at(&b, 3.0), at(&b, -3.0)), (up, down));
        assert!(point_side(&k, &b, f, Point3::new(f64::NAN, 0.0, 0.0), 1e-9).is_err());
    }

    /// The principal curvatures of `b` at `p`, from the face whose foot of `p` is nearest.
    fn principal_of(k: &Kernel, b: &Brep, p: Point3) -> Principal {
        b.face_list()
            .iter()
            .filter_map(|&f| principal_curvatures(k, b, f, p).unwrap())
            .min_by(|x, y| x.point.distance(p).total_cmp(&y.point.distance(p)))
            .unwrap()
    }

    /// A sphere of radius 4 seen from outside: both principal curvatures 1/4.
    #[test]
    fn a_sphere_bends_by_its_inverse_radius_both_ways() {
        let mut k = Kernel::new(&KernelOptions::default());
        let b = create_sphere(&mut k, Point3::new(0.0, 0.0, 0.0), 4.0).unwrap();
        let pr = principal_of(&k, &b, Point3::new(3.0, 4.0, 5.0));
        assert!(
            (pr.k1 - 0.25).abs() < 1e-9 && (pr.k2 - 0.25).abs() < 1e-9,
            "{pr:?}"
        );
        assert!((pr.point.length() - 4.0).abs() < 1e-9, "{pr:?}");
    }

    /// A cylinder of radius 3 from outside: 1/3 round it, 0 along it.
    #[test]
    fn a_cylinder_bends_round_and_not_along() {
        let mut k = Kernel::new(&KernelOptions::default());
        let b = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 3.0, 10.0).unwrap();
        let pr = principal_of(&k, &b, Point3::new(5.0, 0.0, 5.0));
        assert!((pr.k1 - 1.0 / 3.0).abs() < 1e-9, "{pr:?}");
        assert!(pr.k2.abs() < 1e-9, "{pr:?}");
        // the curved direction runs round the axis, square to it
        assert!(pr.d1.z.abs() < 1e-9, "{pr:?}");
    }

    /// The saddle `z = x y` (a bilinear patch over [-1, 1]^2) at its middle: one curvature up,
    /// one down, 1 each.
    #[test]
    fn a_saddle_bends_both_ways() {
        use crate::geom::tol::USE_DEFAULT;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::topology::brep::p3::new_brep;
        use crate::topology::brep::sheet::face_on;
        let mut k = Kernel::new(&KernelOptions::default());
        let patch = BSplineSurface::create_bilinear_surface(
            Point3::new(-1.0, -1.0, 1.0),
            Point3::new(1.0, -1.0, -1.0),
            Point3::new(-1.0, 1.0, -1.0),
            Point3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        let surface = Surface::from(patch);
        let bx = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let mut b = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let f = face_on(&mut k, &mut b, surface, &bx).unwrap();
        let pr = principal_curvatures(&k, &b, f, Point3::new(0.0, 0.0, 0.5))
            .unwrap()
            .unwrap();
        assert!(pr.k1 > 0.0 && pr.k2 < 0.0, "{pr:?}");
        assert!(
            (pr.k1 - 1.0).abs() < 1e-9 && (pr.k2 + 1.0).abs() < 1e-9,
            "{pr:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
