
    use super::*;

    /// A face quadratic in U and linear in V with an interior V knot at 0.5, its 3 x 3 net flat
    /// at z = 0 but for the middle point at z = 2: it reaches z = 1 at (0.5, 0.5) (the quadratic
    /// Bernstein weight 1/2 of 2) while its four edges stay at z = 0, so its reach box stops
    /// short of it. The box a side rules faces out by holds that point: a ball touching the
    /// bulge does not pass the face over.
    #[test]
    fn a_side_s_box_holds_a_face_that_bulges_between_its_edges() {
        use crate::geom::extent2d::Extent2d;
        use crate::geom::tol::USE_DEFAULT;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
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
        let top = Extent3d::from_point(Point3::new(0.5, 0.5, 1.0));
        let reach = face_reach_box(&k, &b, face).unwrap();
        assert!(reach.min_distance(&top) > 0.5, "{reach:?}");
        let mut side = Side {
            faces: vec![face],
            steps: vec![0],
            boxes: Vec::new(),
            seams: Vec::new(),
            creases: Vec::new(),
        };
        side.find_boxes(&k, &b).unwrap();
        let held = side.boxes[0].as_ref().unwrap();
        assert!(held.min_distance(&top) <= 0.0, "{held:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
