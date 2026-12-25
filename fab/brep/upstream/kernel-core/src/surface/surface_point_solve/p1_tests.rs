
    use super::*;
    use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};
    use crate::geom::solution_array::OperandObject;
    use crate::nurbs::math::NOW;
    use crate::surface::curve_bounded_surface::CurveBoundedSurface;
    use crate::surface::plane::Plane;

    fn bilinear(twist: f64) -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, twist),
            )
            .unwrap(),
        )
    }

    fn unit_dom() -> Extent2d {
        Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
    }

    fn global<'s>(
        k: &Kernel,
        s: &'s Surface,
        op: SolverOperation,
        test: Point3,
    ) -> SurfPtGlobalSolver<'s> {
        SurfPtGlobalSolver::new(
            k,
            s,
            &unit_dom(),
            op,
            test,
            1e-6,
            None,
            SolutionRequested::Single,
        )
        .unwrap()
    }

    fn cp(x: f64, y: f64, z: f64) -> CPoint {
        CPoint { x, y, z, w: NOW }
    }

    /// A point query on a dense spline must not copy its net: a relief's has half a million
    /// points, and each guess read it three times.
    #[test]
    fn a_nets_rows_are_read_in_place() {
        let s = bilinear(0.0);
        let b = b_spline_part(&s).unwrap();
        let (u, v, rows) = b.control_rows().unwrap();
        assert!(matches!(rows, std::borrow::Cow::Borrowed(_)));
        assert_eq!((u, v, rows.concat()), b.control_points().unwrap());
    }

    #[test]
    fn rational_control_strip_prunes_cells_and_preserves_collapsed_triangles() {
        for width in [0.0, 1.0] {
            let points: Vec<_> = (0..257)
                .map(|i| {
                    let w = 1.0 + f64::from(i % 2);
                    [0.0, width]
                        .map(|y| CPoint::new(f64::from(i) * w, y * w, 0.0, w))
                        .to_vec()
                })
                .collect();
            let net = Net {
                points: &points,
                u: 257,
                v: 2,
                rational: true,
            };
            let index = CellIndex::build(net).unwrap().unwrap();
            let query = Point3::new(250.25, 0.0, 1.0);
            let mut visits = 0;
            let hit = index
                .search(query, net.u, net.v, (0, 0), |i, j| {
                    visits += 1;
                    triangles_dist(query, &points, true, i, j)
                })
                .unwrap();
            assert_eq!(hit.cell, (250, 0));
            assert_eq!(hit.distance, 1.0);
            let scan =
                scan_control_cells(net, query, SolverOperation::Minimize, Vec3::ZERO, (0, 0))
                    .unwrap();
            assert_eq!(hit.local, scan.local);
            assert!(visits <= 16, "tested {visits} of 256 cells");
        }
    }

    #[test]
    fn equal_distances_use_the_first_cell_even_when_a_later_block_is_visited_first() {
        // Two overlapping strips at z=0. The far tip of the second rises to z=2,
        // so its block encloses the query while the first block is one unit away.
        let points: Vec<_> = (0..33)
            .map(|i| {
                let x = if i <= 16 { i } else { 32 - i };
                [0.0, 1.0]
                    .map(|y| cp(f64::from(x), y, if i == 32 { 2.0 } else { 0.0 }))
                    .to_vec()
            })
            .collect();
        let net = Net {
            points: &points,
            u: 33,
            v: 2,
            rational: false,
        };
        let index = CellIndex::build(net).unwrap().unwrap();
        let query = Point3::new(15.75, 0.25, 1.0);
        let mut first = None;
        let hit = index
            .search(query, net.u, net.v, (0, 0), |i, j| {
                first.get_or_insert(i);
                triangles_dist(query, &points, false, i, j)
            })
            .unwrap();
        assert_eq!(first, Some(16));
        assert_eq!(hit.cell, (15, 0));
        assert_eq!(hit.distance, 1.0);
        assert_eq!(hit.local, (0.75, 0.25));
    }

    #[test]
    fn editing_a_control_net_invalidates_only_its_own_cell_index() {
        let rows = (0..=128)
            .map(|i| vec![cp(f64::from(i), 0.0, 0.0), cp(f64::from(i), 1.0, 0.0)])
            .collect();
        let knots = std::iter::once(0.0)
            .chain((0..=128).map(|i| f64::from(i) / 128.0))
            .chain(std::iter::once(1.0))
            .collect();
        let nurb =
            crate::nurbs::srf_basic::Surface::new(rows, 1, 1, knots, vec![0., 0., 1., 1.]).unwrap();
        let original = BSplineSurface::from_nurb(nurb, false);
        let k = Kernel::default();
        let support = bilinear(0.0);
        let guess = |s: &BSplineSurface| {
            global(
                &k,
                &support,
                SolverOperation::Minimize,
                Point3::new(0.25, 0.25, 1.0),
            )
            .with_seed_net(s)
            .find_polygon_triangle_guess((0, 0))
            .unwrap()
        };
        let before_search = format!("{:?}", original.nurb);
        assert_eq!(guess(&original).ave_cpt_dist, 1.0);
        assert_eq!(
            format!("{:?}", original.nurb),
            before_search,
            "building the index must not change the surface description"
        );
        let mut edited = original.clone_exact_shared();
        for z in [1.0, 2.0] {
            // Move the last row into the query's block, once while shared and once after detaching.
            let data = edited.get_or_create_gw_nurb().unwrap();
            for j in 0..2 {
                *data.cpt_mut(128, j).unwrap() = cp(0.25, j as f64, z);
            }
            let changed = guess(&edited);
            assert_eq!(changed.best_idx_u, 127);
            assert!(changed.ave_cpt_dist > 1.0);
            assert_eq!(guess(&original).best_idx_u, 0);
            assert_eq!(guess(&original).ave_cpt_dist, 1.0);
        }
    }

    #[test]
    fn problem_data() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.5, -3.0, 2.0),
        );
        assert!(g.base.b_spline().is_some());
        assert_eq!(g.base.tight_tol(), EFF_ZERO * 4.0);
        assert_eq!(g.base.loose_tol(), 1e-6);
        assert_eq!(g.base.dir_vec(), Vec3::ZERO);
        assert_eq!(g.base.test_point(), Point3::new(0.5, -3.0, 2.0));

        // directed: the direction is negated and unitised, the test point a corner of
        // the expanded box on the far side
        let g = global(
            &k,
            &s,
            SolverOperation::Signed3dDirectedMaximize,
            Point3::new(0.0, 0.0, 2.0),
        );
        assert_eq!(g.base.dir_vec(), Vec3::new(0.0, 0.0, -1.0));
        let t = g.base.test_point();
        assert!(t.z > 0.0 && t.x > 1.0 && t.y > 1.0);

        // a curve-bounded surface has no B-spline part
        let cb = Surface::from(
            CurveBoundedSurface::new(bilinear(0.0), Vec::new(), Vec::new(), true).unwrap(),
        );
        let g = global(&k, &cb, SolverOperation::Minimize, Point3::ZERO);
        assert!(g.base.b_spline().is_none());
        assert!(g.find_polygon_triangle_guess((0, 0)).is_err());
        assert!(g.refine_guess_polygon_leg(0, 0).is_err());
        assert_eq!(g.crease_subdomains().unwrap().len(), 1);
    }

    #[test]
    fn objective_and_guesses() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.25, 0.75, 2.0),
        );
        assert!((g.calc_func_val(&k, Point2::new(0.25, 0.75)).unwrap() - 2.0).abs() < 1e-12);
        let m = global(
            &k,
            &s,
            SolverOperation::Maximize,
            Point3::new(0.25, 0.75, 2.0),
        );
        assert!(m.calc_func_val(&k, Point2::new(0.25, 0.75)).unwrap() < 0.0);

        let r = g.find_polygon_triangle_guess((1, 1)).unwrap();
        assert!((r.uv.x - 0.25).abs() < 1e-12 && (r.uv.y - 0.75).abs() < 1e-12);
        assert!((r.best_dist - 2.0).abs() < 1e-12);
        assert!((r.ave_cpt_dist - 1.0).abs() < 1e-12);
        assert!(!r.suspicious);

        let uv = g.refine_guess_polygon_leg(0, 0).unwrap();
        assert!((uv.x - 0.25).abs() < 1e-12 && (uv.y - 0.5).abs() < 1e-12);
        assert!(g.refine_guess_polygon_leg(5, 0).is_err());

        // A different seed net may change a guess's distance, but never the
        // objective's surface: the target remains 2 above z = 0, not z = 1.
        let seed = BSplineSurface::create_bilinear_surface(
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(0.0, 1.0, 1.0),
            Point3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        let g = g.with_seed_net(&seed);
        let guess = g.find_polygon_triangle_guess((1, 1)).unwrap();
        assert!((guess.best_dist - 1.0).abs() < 1e-12);
        assert!((g.calc_func_val(&k, Point2::new(0.25, 0.75)).unwrap() - 2.0).abs() < 1e-12);
    }

    #[test]
    fn control_net_helpers() {
        // a flat 3 x 3 net
        let flat: Vec<Vec<CPoint>> = (0..3)
            .map(|i| {
                (0..3)
                    .map(|j| cp(f64::from(i), f64::from(j), 0.0))
                    .collect()
            })
            .collect();
        let t = Point3::new(0.25, 0.25, 1.0);
        let (d, u, v) = triangles_dist(t, &flat, false, 0, 0).unwrap();
        assert!((d - 1.0).abs() < 1e-12 && (u - 0.25).abs() < 1e-12 && (v - 0.25).abs() < 1e-12);
        assert!(triangles_dist(t, &flat, false, 2, 0).is_err());
        for i in 0..3 {
            for j in 0..3 {
                assert!(well_behaved_control_net(t, &flat, false, i, j, 3, 3).unwrap());
            }
        }
        // a fold in u at the middle point
        let mut folded = flat.clone();
        folded[2][1] = cp(0.0, 1.0, 0.0); // point (2, 1) back on (0, 1)
        assert!(!well_behaved_control_net(t, &folded, false, 1, 1, 3, 3).unwrap());
        // coincident interior points
        let mut coinc = flat;
        coinc[1][1] = coinc[0][1];
        assert!(!well_behaved_control_net(t, &coinc, false, 1, 1, 3, 3).unwrap());
    }

    #[test]
    fn seams_from_control_points() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        // a closed ring of 4 points in u (first == last), 2 in v
        let ring = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)];
        let pts: Vec<Vec<CPoint>> = ring
            .iter()
            .map(|&(x, y)| vec![cp(x, y, 0.0), cp(x, y, 1.0)])
            .collect();
        // test point near the last leg (towards point 2): prefer the high end
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.0, -0.6, 0.0),
        );
        assert_eq!(
            g.check_guess_for_seams_cpts(0, 0, 4, 2, &pts, false)
                .unwrap(),
            (3, 0)
        );
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.6, 0.6, 0.0),
        );
        assert_eq!(
            g.check_guess_for_seams_cpts(3, 1, 4, 2, &pts, false)
                .unwrap(),
            (0, 1)
        );
        // interior: unchanged
        assert_eq!(
            g.check_guess_for_seams_cpts(1, 1, 4, 3, &pts, false)
                .unwrap(),
            (1, 1)
        );
    }

    #[test]
    fn extremum_and_boundary_tests() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.5, 0.5, 1.0),
        );
        let mut e = SurfaceEval::new(&k, Some(&s));
        e.set_uv(Point2::new(0.5, 0.5));
        // on the normal of a flat surface: neither (flat is not positive)
        assert!(!g.is_local_min(&mut e, 1e-6).unwrap());
        assert!(!g.is_local_max(&mut e, 1e-6).unwrap());
        // on the surface: a minimum
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.5, 0.5, 0.0),
        );
        assert!(g.is_local_min(&mut e, 1e-6).unwrap());
        assert!(!g.is_local_max(&mut e, 1e-6).unwrap());

        // pushing the u = 1 boundary
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(2.0, 0.5, 0.0),
        );
        let mut e = SurfaceEval::new(&k, Some(&s));
        e.set_uv(Point2::new(1.0, 0.5));
        assert_eq!(
            g.pushing_boundary(&mut e, 1e-6).unwrap(),
            (true, SurfParamType::UMax)
        );
        // off a corner
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(-1.0, -1.0, 0.0),
        );
        let mut e = SurfaceEval::new(&k, Some(&s));
        e.set_uv(Point2::new(0.0, 0.0));
        assert_eq!(
            g.pushing_boundary(&mut e, 1e-6).unwrap(),
            (true, SurfParamType::Both)
        );
        // inside: not on a boundary
        let mut e = SurfaceEval::new(&k, Some(&s));
        e.set_uv(Point2::new(0.5, 0.5));
        assert_eq!(
            g.pushing_boundary(&mut e, 1e-6).unwrap(),
            (false, SurfParamType::Neither)
        );
    }

    #[test]
    fn bad_guess_stride() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let g = global(
            &k,
            &s,
            SolverOperation::Minimize,
            Point3::new(0.8, 0.3, 1.0),
        );
        let mut e = SurfaceEval::new(&k, Some(&s));
        e.set_uv(Point2::new(0.1, 0.9));
        let (pt, f) = g.check_bad_guess_stride(&k, &mut e).unwrap().unwrap();
        assert!((pt.uv().x - 0.8).abs() < 1e-12 && (pt.uv().y - 0.3).abs() < 1e-12);
        assert!((f - 1.0).abs() < 1e-12);
    }

    #[test]
    fn stepper_basics() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let test = Point3::new(0.5, 0.5, 2.0);
        let mut st = SurfPtSolveStepper::new(
            &k,
            &s,
            &unit_dom(),
            test,
            Point2::new(0.25, 0.5),
            1e-12,
            1e-6,
            SolverOperation::Minimize,
        )
        .unwrap();
        // bilinear: big steps allowed
        assert_eq!(st.max_step(), 2.0);
        assert_eq!(st.base.tight_tol(), 1e-12);
        assert!(!st.is_set());
        let v = st.eval().unwrap();
        assert!(st.is_set());
        assert_eq!(v.gap, Vec3::new(-0.25, 0.0, -2.0));
        assert_eq!(v.f_val, -0.25);
        assert_eq!(v.g_val, 0.0);
        assert_eq!(v.sum_check, 0.25);
        assert!((st.gap_length().unwrap() - (0.0625_f64 + 4.0).sqrt()).abs() < 1e-15);
        assert!(st.normal(&k,).is_ok());

        // the copy is not evaluated, the assignment copies the evaluation
        let c = SurfPtSolveStepper::copy_of(&k, &st);
        assert!(!c.is_set());
        assert_eq!(c.uv(), st.uv());
        let mut a = SurfPtSolveStepper::copy_of(&k, &c);
        a.assign(&st);
        assert!(a.is_set());

        // clamp
        st.set_uv(Point2::new(1.5, -0.5));
        assert!(!st.is_set());
        st.clamp();
        assert_eq!(st.uv(), Point2::new(1.0, 0.0));

        // boundary hits
        st.hit_bound(SurfParamType::U, 1);
        st.hit_bound(SurfParamType::U, 1);
        assert_eq!(st.bound_hits_u(), 2);
        st.hit_bound(SurfParamType::U, -1);
        assert_eq!(st.bound_hits_u(), -1);
        st.hit_bound(SurfParamType::U, 0); // on the boundary: kept
        assert_eq!(st.bound_hits_u(), -1);
        st.set_uv(Point2::new(0.5, 0.5));
        st.hit_bound(SurfParamType::U, 0); // strictly inside: reset
        assert_eq!(st.bound_hits_u(), 0);
        st.hit_bound(SurfParamType::V, -1);
        assert_eq!(st.bound_hits_v(), -1);
        st.set_iter_count(3);
        st.set_nr_suspect(true);
        assert_eq!(st.iter_count(), 3);
        assert!(st.nr_step_suspect());
    }

    #[test]
    fn bounds_check() {
        let d = unit_dom();
        let r = SurfPtSolveStepper::check_bounds(Point2::new(0.5, 0.5), Point2::new(0.7, 0.2), &d);
        assert!(!r.out_of_bounds && r.step_scale == 1.0 && r.clamped_uv.is_none());
        let r = SurfPtSolveStepper::check_bounds(Point2::new(0.5, 0.5), Point2::new(1.5, -0.5), &d);
        assert!(r.out_of_bounds);
        assert_eq!((r.hits_u, r.hits_v), (1, -1));
        assert_eq!(r.step_scale, 0.5);
        assert_eq!(r.clamped_uv, Some(Point2::new(1.0, 0.0)));
        assert_eq!(r.clamped_uv_scaled, Some(Point2::new(1.0, 0.0)));
        // starting outside: no step
        let r =
            SurfPtSolveStepper::check_bounds(Point2::new(-0.5, 0.5), Point2::new(-1.0, 0.5), &d);
        assert_eq!(r.step_scale, 0.0);
    }

    #[test]
    fn drop_to_iso_curve() {
        let k = Kernel::default();
        let s = bilinear(0.0);
        let mut st = SurfPtSolveStepper::new(
            &k,
            &s,
            &unit_dom(),
            Point3::new(0.3, 0.7, 1.0),
            Point2::new(0.5, 0.5),
            1e-12,
            1e-6,
            SolverOperation::Minimize,
        )
        .unwrap();
        assert!(st
            .drop_to_iso_curve(&k, SurfParamType::U, 0.2, 0.5)
            .unwrap());
        assert!((st.uv().x - 0.2).abs() < 1e-12 && (st.uv().y - 0.7).abs() < 1e-9);

        let cb = Surface::from(
            CurveBoundedSurface::new(bilinear(0.0), Vec::new(), Vec::new(), true).unwrap(),
        );
        let mut st = SurfPtSolveStepper::new(
            &k,
            &cb,
            &unit_dom(),
            Point3::ZERO,
            Point2::new(0.5, 0.5),
            1e-12,
            1e-6,
            SolverOperation::Minimize,
        )
        .unwrap();
        // the curve-bounded iso curve (SmIsoCurve) is ported since surface.surface_p3 (#52)
        assert!(st.drop_to_iso_curve(&k, SurfParamType::U, 0.2, 0.5).is_ok());
    }

    fn wr72_tilted_plane() -> Surface {
        Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
            Vec2::new(1.0, 1.0),
            &unit_dom(),
        ))
    }

    #[test]
    fn wr72_propagates_bbox_failure_in_constructors() {
        let fixed_kernel = Kernel::default();

        let cb_plane = Surface::from(
            CurveBoundedSurface::new(wr72_tilted_plane(), Vec::new(), Vec::new(), true).unwrap(),
        );
        let up_z = Point3::new(0.0, 0.0, 1.0);
        let mid_uv = Point2::new(0.5, 0.5);

        let base_err = SurfacePointSolver::new(
            &fixed_kernel,
            &cb_plane,
            &unit_dom(),
            SolverOperation::Signed3dDirectedMaximize,
            up_z,
            1e-6,
            None,
            SolutionRequested::Single,
        )
        .unwrap_err();
        assert_eq!(base_err.sm_status(), Some(SM_ERR_NULL_POINTER));

        let global_ctor_err = SurfPtGlobalSolver::new(
            &fixed_kernel,
            &cb_plane,
            &unit_dom(),
            SolverOperation::Signed3dDirectedMaximize,
            up_z,
            1e-6,
            None,
            SolutionRequested::Single,
        )
        .unwrap_err();
        assert_eq!(global_ctor_err.sm_status(), Some(SM_ERR_NULL_POINTER));

        let stepper_err = SurfPtSolveStepper::new(
            &fixed_kernel,
            &cb_plane,
            &unit_dom(),
            up_z,
            mid_uv,
            1e-12,
            1e-6,
            SolverOperation::Signed3dDirectedMaximize,
        )
        .unwrap_err();
        assert_eq!(stepper_err.sm_status(), Some(SM_ERR_NULL_POINTER));

        // An uninitialised B-spline surface fails CalculateBoundingBox with SM_ERR.
        let empty_bspline = Surface::from(BSplineSurface::new());
        let empty_err = SurfacePointSolver::new(
            &fixed_kernel,
            &empty_bspline,
            &unit_dom(),
            SolverOperation::Signed3dDirectedMaximize,
            up_z,
            1e-6,
            None,
            SolutionRequested::Single,
        )
        .unwrap_err();
        assert_eq!(empty_err.sm_status(), Some(SM_ERR));
    }

    #[test]
    fn wr72_propagates_bbox_failure_in_end_to_end_solves() {
        let fixed_kernel = Kernel::default();

        let cb_plane = Surface::from(
            CurveBoundedSurface::new(wr72_tilted_plane(), Vec::new(), Vec::new(), true).unwrap(),
        );
        let up_z = Point3::new(0.0, 0.0, 1.0);
        let mid_uv = Point2::new(0.5, 0.5);

        let global_1_err = cb_plane
            .global_point_solve_1::<OperandObject>(
                &fixed_kernel,
                &unit_dom(),
                SolverOperation::Signed3dDirectedMaximize,
                up_z,
                1e-6,
                None,
                SolutionRequested::Single,
                None,
            )
            .unwrap_err();
        assert_eq!(global_1_err.sm_status(), Some(SM_ERR_NULL_POINTER));

        let global_err = cb_plane
            .global_point_solve::<OperandObject>(
                &fixed_kernel,
                None,
                &unit_dom(),
                SolverOperation::Signed3dDirectedMaximize,
                up_z,
                1e-6,
                None,
                SolutionRequested::Single,
            )
            .unwrap_err();
        assert_eq!(global_err.sm_status(), Some(SM_ERR_NULL_POINTER));

        let local_1_err = cb_plane
            .local_point_solve_1::<()>(
                &fixed_kernel,
                &unit_dom(),
                SolverOperation::Signed3dDirectedMaximize,
                up_z,
                mid_uv,
                None,
            )
            .unwrap_err();
        assert_eq!(local_1_err.sm_status(), Some(SM_ERR_NULL_POINTER));

        let local_err = cb_plane
            .local_point_solve::<()>(
                &fixed_kernel,
                &unit_dom(),
                SolverOperation::Signed3dDirectedMaximize,
                up_z,
                mid_uv,
            )
            .unwrap_err();
        assert_eq!(local_err.sm_status(), Some(SM_ERR_NULL_POINTER));
    }

    #[test]
    fn wr72_non_directed_ops_ignore_a_failed_bbox() {
        let k = Kernel::default();
        let cb_bspline = Surface::from(
            CurveBoundedSurface::new(bilinear(0.5), Vec::new(), Vec::new(), true).unwrap(),
        );
        let query_pt = Point3::new(0.25, 0.75, 1.0);
        for op in [
            SolverOperation::Minimize,
            SolverOperation::Normalize,
            SolverOperation::Intersect,
            SolverOperation::Maximize,
        ] {
            let solver = SurfacePointSolver::new(
                &k,
                &cb_bspline,
                &unit_dom(),
                op,
                query_pt,
                1e-6,
                None,
                SolutionRequested::Single,
            )
            .unwrap();
            assert_eq!(solver.test_point(), query_pt);
            assert_eq!(solver.dir_vec(), Vec3::ZERO);
        }

        let drop = cb_bspline
            .local_point_solve_1::<()>(
                &k,
                &unit_dom(),
                SolverOperation::Minimize,
                query_pt,
                Point2::new(0.5, 0.5),
                None,
            )
            .unwrap();
        assert!(drop.found);
    }

    #[test]
    fn wr72_valid_surfaces_directed_maximize() {
        let k = Kernel::default();
        let up_z = Point3::new(0.0, 0.0, 1.0);
        for valid_surface in [bilinear(0.5), wr72_tilted_plane()] {
            let solver = SurfacePointSolver::new(
                &k,
                &valid_surface,
                &unit_dom(),
                SolverOperation::Signed3dDirectedMaximize,
                up_z,
                1e-6,
                None,
                SolutionRequested::Single,
            )
            .unwrap();
            assert!(solver.test_point().z.abs() < 10.0);

            let global = valid_surface
                .global_point_solve::<OperandObject>(
                    &k,
                    None,
                    &unit_dom(),
                    SolverOperation::Signed3dDirectedMaximize,
                    up_z,
                    1e-6,
                    None,
                    SolutionRequested::Single,
                )
                .unwrap();
            assert_eq!(global.len(), 1);
            let sol = global.get(0).unwrap();
            assert!((sol.start.param(0).unwrap() - 1.0).abs() < 1e-9);
            assert!((sol.start.param(1).unwrap() - 1.0).abs() < 1e-9);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
