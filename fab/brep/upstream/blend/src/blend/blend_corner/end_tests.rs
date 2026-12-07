
    use super::*;
    use crate::surface::cone::p1::Cone;
    use crate::surface::plane::p1::Plane;
    use crate::surface::surface::Surface;

    /// A real rollover just past the face: the ball touches F's surface 1e-5 rad (3e-5)
    /// past its tangent edge T, more than F's zone (1e-5) past it, and the rail end the trace
    /// gives sits on T's near side, 2e-5 off F's surface (within the blend's approximation
    /// tolerance, 4e-5, which a foot taken to that tolerance would accept as on F). Solved on
    /// the faces, the rail end is the closed-form contact, past T, so it classifies off F.
    ///
    /// F: the cylinder of radius 3 about the z axis, trimmed at T, the line at 60 degrees;
    /// the ball (radius 1) touches it from inside, its centre at radius 2, and touches G, the
    /// plane x = a, from the side x < a: 2 cos(theta) = a - 1. The End's plane is z = 0.
    #[test]
    fn a_rail_end_rolled_just_past_its_face_is_solved_past_it() {
        let k = Kernel::default();
        let f = Surface::from(Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, -10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            3.0,
            0.0,
            360.0,
            20.0,
            false,
            false,
            false,
        ));
        let t = 60.0_f64.to_radians();
        let theta = t + 1e-5;
        let a = 2.0 * det::cos(theta) + 1.0;
        let g = Surface::from(Plane::from_normal(
            Point3::new(a, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        ));
        let want = Point3::new(3.0 * det::cos(theta), 3.0 * det::sin(theta), 0.0);
        // the centre lies inside F: against F's normal where it points out
        let domain = f.natural_uv_domain_with_nurb(&k).unwrap();
        let foot = f
            .drop_point::<NoObject>(&k, want, &domain, &DropPointOptions::default())
            .unwrap();
        let n = f
            .evaluate_normal(&k, foot.result_uv, Side::Left, Side::Left)
            .unwrap();
        let f_offset = if n.dot(want) > 0.0 { -1.0 } else { 1.0 };
        // the trace's rail end: on T's near side, 2e-5 off F's surface
        let near = t - 0.5e-5;
        let start =
            Point3::new(3.0 * det::cos(near), 3.0 * det::sin(near), 0.0) * (1.0 + 2e-5 / 3.0);
        assert!(start.distance(want) < 4e-5 * 2.0);
        // a near miss: the rail end's foot on F lies inside T by more than F's zone, so a
        // foot taken at the rail's tolerance would call it on F
        let zone = 1e-5;
        let inside = 3.0 * (t - det::atan2(start.y, start.x));
        assert!(inside > zone, "{inside}");
        // the centre lies on G's negative side (x < a): G's signed offset is -1
        let solve = |g_offset: f64| {
            rail_end_on_surfaces(
                &k,
                &f,
                f_offset,
                &g,
                g_offset,
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                start,
                zone,
            )
            .unwrap()
        };
        let got = solve(-1.0).unwrap();
        assert!(got.distance(want) <= 1e-9, "{got:?} against {want:?}");
        // past T, by more than F's zone, along F
        let past = 3.0 * (det::atan2(got.y, got.x) - t);
        assert!(past > 2e-5, "{past}");
        // the offset is signed: a ball on G's other side (x > a) would need its centre at
        // radius 2 with x = a + 1 > 2, which no point of F gives, so nothing is solved
        assert_eq!(solve(1.0), None);
    }

    /// A circle of radius R meeting, at the angle `b` off tangent, the arc of radius `rho`
    /// continued, on the far side of it from the blend, and curving back across it (their
    /// centres on opposite sides): over the arc's tangent it stands `-tan(b) x` to first order
    /// and `x^2 / (2 R cos^3 b)` to second, the arc `-x^2 / (2 rho)`.
    fn circle_over_arc(big: f64, rho: f64, b: f64) -> (f64, f64) {
        (
            -det::tan(b),
            1.0 / (2.0 * big * det::powi(det::cos(b), 3)) + 1.0 / (2.0 * rho),
        )
    }

    #[test]
    fn the_bend_takes_the_continuing_edge_under_the_edge_continued_until_it_turns_back() {
        // it turns back at x = 0.1 / (2 * 0.02) = 2.5, 0.1 * 2.5 - 0.02 * 2.5^2 deep
        assert!((depth_under_edge_continued(-0.1, 0.02, 40.0) - 0.125).abs() < 1e-15);
        // past the span's end: its depth there
        let at_end = 0.1 * 2.0 - 0.02 * 2.0 * 2.0;
        assert!((depth_under_edge_continued(-0.1, 0.02, 2.0) - at_end).abs() < 1e-15);
        // never: the bend's own share at the span's end, whatever the second order
        assert!((depth_under_edge_continued(-0.1, 0.0, 40.0) - 4.0).abs() < 1e-15);
        assert!((depth_under_edge_continued(-0.1, -0.02, 40.0) - 4.0).abs() < 1e-15);
        // circles of R 55 and R 49 meeting 6 degrees off tangent: first^2 / (4 second), which
        // is, to second order, how thick the two discs' overlap is: the radii less the
        // distance between the centres
        let b = 6.0_f64.to_radians();
        let (first, second) = circle_over_arc(55.0, 49.0, b);
        let depth = depth_under_edge_continued(first, second, 33.9);
        assert!((depth - first * first / (4.0 * second)).abs() < 1e-15);
        let apart = (55.0_f64 * 55.0 + 49.0 * 49.0 + 2.0 * 55.0 * 49.0 * det::cos(b)).sqrt();
        assert!((depth - (55.0 + 49.0 - apart)).abs() < 2e-4, "{depth}");
    }

    #[test]
    fn a_bend_towards_the_blend_or_none_takes_the_continuing_edge_nowhere_under() {
        for second in [-0.02, 0.0, 0.02] {
            assert_eq!(depth_under_edge_continued(0.0, second, 40.0), 0.0);
            assert_eq!(depth_under_edge_continued(0.1, second, 40.0), 0.0);
        }
        // an undefined slope decides nothing: no depth exceeds a tolerance
        let undefined = depth_under_edge_continued(f64::NAN, 0.02, 40.0);
        assert!(undefined.is_nan() || undefined == 0.0);
    }

    /// The bend whose depth is the tolerance, on the same circles: `tan(b) = 2 sqrt(second
    /// tol)` with `second` at that bend (two steps of the fixed point; it barely moves).
    /// Just inside it the depth is under the tolerance, just past it over.
    #[test]
    fn the_depth_crosses_the_tolerance_at_the_bend_that_reaches_it() {
        let tol = 1e-5;
        let mut b = 0.0_f64;
        for _ in 0..4 {
            let (_, second) = circle_over_arc(55.0, 49.0, b);
            b = det::atan(2.0 * (second * tol).sqrt());
        }
        // about 0.05 degrees
        assert!((b.to_degrees() - 0.0503).abs() < 1e-3, "{}", b.to_degrees());
        let depth = |b: f64| {
            let (first, second) = circle_over_arc(55.0, 49.0, b);
            depth_under_edge_continued(first, second, 33.9)
        };
        assert!(depth(b * (1.0 - 1e-6)) < tol);
        assert!(depth(b * (1.0 + 1e-6)) > tol);
    }

    /// Solvers that every lookup fails on with `err`: the roll-over tests below must decide
    /// without them, or fall back to main's refusal when a lookup fails.
    struct FailingSolvers(fn() -> SolidError);

    impl SweptSolvers for FailingSolvers {
        fn solver_of_edgeuse(&self, _: EdgeuseId) -> Result<&FilletSolver> {
            Err((self.0)())
        }
        fn offset_radii_can_change(&self, _: EdgeuseId) -> Result<bool> {
            Err((self.0)())
        }
        fn solver(&self, _: FilletSolverId) -> Result<&FilletSolver> {
            Err((self.0)())
        }
        fn constant_offsets(&self, _: FilletSolverId) -> Result<Option<[f64; 2]>> {
            Err((self.0)())
        }
    }

    /// `end_section_rolls_over` for the other rail's end `g_end` of `pseudo`, on an empty
    /// target with ids the test never reaches.
    fn rolls_over(
        pseudo: &FilletBrep,
        g_end: Option<VertexId>,
        solvers: &FailingSolvers,
    ) -> Result<bool> {
        let k = Kernel::default();
        let mut target = Brep::new();
        end_section_rolls_over(
            &k,
            &mut target,
            pseudo,
            solvers,
            EdgeuseId::from_index(0),
            FaceId::from_index(0),
            FaceId::from_index(1),
            g_end,
        )
    }

    /// A pseudo-B-rep with one fillet vertex of status `status`.
    fn pseudo_with_vertex(status: FilStatus) -> (FilletBrep, VertexId) {
        let k = Kernel::default();
        let mut pseudo = FilletBrep::new();
        let v = pseudo
            .brep_mut()
            .add_vertex_record(crate::topology::Vertex::default())
            .unwrap();
        let mut fv = crate::blend::fillet_geom::p1::FilletVertex::new(&k, None);
        fv.set_status(status);
        pseudo.insert_fillet_vertex(v, fv);
        (pseudo, v)
    }

    fn lookup_failed() -> SolidError {
        SolidError::blend(
            OP,
            BlendFailure::FilletSetUpInvalid(FilletSetUp::SolverExecutive),
        )
    }

    fn cancelled() -> SolidError {
        SolidError::Cancelled { operation: OP }
    }

    /// #20757's review: a rail end on G the solver has not solved yet proves no roll-over
    /// past the end face. `end_section_rolls_over` is then `false`, so `calc_end_edges`
    /// takes main's branch, `refuse_end_past_side_edge` (the refusal naming the radius at
    /// which the rail reaches its side edge's end), not `EndEdges::Built`. It decides before
    /// any solver lookup (every lookup here fails).
    #[test]
    fn an_unsolved_other_rail_end_proves_no_roll_over_and_keeps_main_s_refusal() {
        let (pseudo, g_end) = pseudo_with_vertex(FilStatus::Unprocessed);
        assert!(!rolls_over(&pseudo, Some(g_end), &FailingSolvers(lookup_failed)).unwrap());
    }

    /// #21099: a failure inside the roll-over test (here the solver lookup of a solved rail
    /// end, or a vertex the pseudo-B-rep does not know) proves nothing; the End is refused as
    /// on main, not ended in an error main never reached. Cancellation still propagates.
    #[test]
    fn a_failed_roll_over_test_keeps_main_s_refusal_but_passes_cancellation_on() {
        let (pseudo, g_end) = pseudo_with_vertex(FilStatus::Processed);
        assert!(!rolls_over(&pseudo, Some(g_end), &FailingSolvers(lookup_failed)).unwrap());
        assert!(!rolls_over(
            &pseudo,
            Some(VertexId::from_index(7)),
            &FailingSolvers(lookup_failed)
        )
        .unwrap());
        assert!(matches!(
            rolls_over(&pseudo, Some(g_end), &FailingSolvers(cancelled)),
            Err(SolidError::Cancelled { .. })
        ));
    }

    /// #20757's review (CodeRabbit): on a non-cliff End both rails can miss their side
    /// edges. The roll-over is proven for one miss only; the other rail's end lies past its
    /// own side edge, so the section through it proves nothing. `end_section_rolls_over` is
    /// then `false` before any lookup, and `calc_end_edges` refuses the End as before #20757
    /// (`refuse_end_past_side_edge`), not `EndEdges::Built`. The same solved rail end, not
    /// missed, does reach the section test (its cancelled lookup propagates).
    #[test]
    fn a_second_side_edge_miss_proves_no_roll_over_and_keeps_main_s_refusal() {
        let (pseudo, g_end) = pseudo_with_vertex(FilStatus::Processed);
        assert!(!rolls_over(&pseudo, None, &FailingSolvers(cancelled)).unwrap());
        assert!(matches!(
            rolls_over(&pseudo, Some(g_end), &FailingSolvers(cancelled)),
            Err(SolidError::Cancelled { .. })
        ));
    }

    /// The other rail's end `calc_end_edge_geom` hands `end_section_rolls_over`: the rail end
    /// that is not the miss, or `None` where it missed its side edge too, from either end.
    #[test]
    fn the_other_rail_end_is_none_where_it_missed_its_side_edge_too() {
        let start = VertexId::from_index(3);
        let end = VertexId::from_index(5);
        assert_eq!(other_rail_end(start, start, end, [true, true]), None);
        assert_eq!(other_rail_end(start, start, end, [true, false]), Some(end));
        assert_eq!(other_rail_end(end, start, end, [true, true]), None);
        assert_eq!(other_rail_end(end, start, end, [false, true]), Some(start));
    }

    /// SolidCraft #21938: a point on the fillet's other face G with a tiny positive
    /// floating-point distance to G (within G's zone tolerance) is reported as `on_g` with
    /// radius 0, not bisected down to `radius * 2^-41`.
    #[test]
    fn ball_touching_on_treats_a_point_within_other_face_zone_as_on_g() {
        use crate::blend::fillet_custom_solver::{OffsetSurface as SolverOffsetSurface, SurfaceId};
        use crate::blend::fillet_solver::p1::FilletSolver;
        use crate::topology::{Face, ShellId};

        let k = Kernel::default();
        let mut target = Brep::new();
        let g_surface = Surface::from(Plane::from_normal(
            Point3::new(3.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        ));
        let mut g_face = Face::new(ShellId::from_index(0));
        g_face.surface = Some(g_surface);
        let other_face = target.add_face_record(g_face).unwrap();

        let f_surface = Surface::from(Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            5.0,
            0.0,
            360.0,
            30.0,
            false,
            false,
            false,
        ));
        let offset_f =
            SolverOffsetSurface::new(&k, -4.0, f_surface, SurfaceId::Free(1), 0).unwrap();
        let mut fs = FilletSolver::new(1.0e-5, 1.0e-4, 1.0e-4);
        fs.surfaces[0] = Some(OffsetSurfaceSlot {
            key: 1,
            surface: offset_f,
        });

        // A point on the cylinder shifted by 1e-15 off G (x = 3): within G's zone tolerance,
        // so `ball_touching_on` must report `on_g = true, rho = 0.0` rather than bisecting to
        // `4.0 * 2^-41`.
        let p_on_g = Point3::new(3.0 - 1.0e-15, 4.0, 0.0);
        let (on_g, _within, rho) =
            ball_touching_on(&k, &target, &fs, 0, other_face, p_on_g, None).unwrap();
        assert!(on_g, "expected on_g = true, got rho = {rho}");
        assert_eq!(rho, 0.0);

        // A point genuinely away from G on the cylinder's back (-5, 0, 0) solves to rho = 4.0
        // (centre (-1, 0, 0) is distance 4 from x = 3).
        let p_mid = Point3::new(-5.0, 0.0, 0.0);
        let (on_g_mid, within_mid, rho_mid) =
            ball_touching_on(&k, &target, &fs, 0, other_face, p_mid, Some(5.0)).unwrap();
        assert!(!on_g_mid);
        assert!(within_mid);
        assert!((rho_mid - 4.0).abs() < 1e-9, "got {rho_mid}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
