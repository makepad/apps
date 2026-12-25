
    use super::*;
    use crate::surface::cone::Cone;
    use crate::surface::torus::{Torus, TorusOptions};

    /// The pass over the whole of `s`, for `t` in `[t0, t1]` (the line's interval and the
    /// leaf's).
    fn pass(k: &Kernel, s: &Surface, p: Vec3, d: Vec3, [t0, t1]: [f64; 2], tol: f64) -> Isolation {
        pass_in(k, s, p, d, [t0, t1], [t0, t1], tol)
    }

    /// The pass over the whole of `s`, the line's own interval `span` and the leaf's
    /// `[t0, t1]`, with the solve's drop over that one leaf after it.
    fn pass_in(
        k: &Kernel,
        s: &Surface,
        p: Vec3,
        d: Vec3,
        span: [f64; 2],
        [t0, t1]: [f64; 2],
        tol: f64,
    ) -> Isolation {
        let net = LineNet::of(k, s).unwrap().unwrap();
        let domain = s.natural_uv_domain_with_nurb(k).unwrap();
        let interval = Extent1d::from_min_max(t0, t1);
        let line = PassLine {
            point: p,
            vector: d,
            span,
            solve_domain: domain,
            tol,
        };
        let sides = LeafSides::whole_solve(&domain);
        let mut found = isolate(&net, &line, &domain, &interval, &sides, None).unwrap();
        let mut leaf = [SearchedLeaf {
            domain,
            stop: found.stop,
            floor: Some(std::mem::take(&mut found.floor)),
            roots: Vec::new(),
            strip: false,
            inside: true,
        }];
        drop_fenced(&net, &line, &mut leaf, &[sides], None, MAX_DROP_ENCLOSURES).unwrap();
        found.floor = leaf[0].floor.take().unwrap();
        found
    }

    /// The line parameters of the certified roots, in order.
    fn parameters(found: &Isolation) -> Vec<f64> {
        let mut t: Vec<f64> = found.roots.iter().map(|r| r.point[2]).collect();
        t.sort_by(f64::total_cmp);
        t
    }

    /// The unit cylinder about z, of height 1.
    fn cylinder(k: &Kernel) -> Surface {
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            1.0,
            0.0,
            360.0,
            1.0,
            false,
            false,
            true,
        );
        c.make_nurb(k).unwrap();
        Surface::from(c)
    }

    /// The line along x at height 0.5 and `y`, from x = −1 over a length of 2: it meets
    /// the unit cylinder where `x = ±√(1 − y²)`, at `t = 0.5 ± √(1 − y²) / 2`.
    fn across(y: f64) -> (Vec3, Vec3) {
        (Vec3::new(-1.0, y, 0.5), Vec3::new(2.0, 0.0, 0.0))
    }

    /// A solve's leaves searched beside each other ([`isolated_ahead`]) find what they find
    /// one after another, leaf for leaf, and count the same work: the unit cylinder's domain
    /// in four leaves along u, crossed twice by a line (a kernel whose cancel token counts
    /// its polls searches every leaf itself, [`crate::beside::declines`]).
    #[test]
    fn leaves_searched_beside_each_other_find_what_they_find_one_by_one() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (domain.min(), domain.max());
        let (p, d) = across(0.3);
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: domain,
            tol: TOL,
        };
        let leaves: Vec<SolvedLeaf> = (0..4)
            .map(|i| {
                let at = |j: u32| lo.x + (hi.x - lo.x) * f64::from(j) / 4.0;
                SolvedLeaf {
                    domain: Extent2d::from_bounds(at(i), lo.y, at(i + 1), hi.y),
                    interval: Extent1d::from_min_max(0.0, 1.0),
                    inside: true,
                }
            })
            .collect();
        let searched = |k: &Kernel| {
            let net = LineNet::of(k, &s).unwrap().unwrap();
            let _ = k.work_counters.take_counted();
            let found = search(k, &net, &line, &leaves, &[], None, &k.work_counters).unwrap();
            (found, format!("{:?}", k.work_counters.take_counted()))
        };
        let mut alone = Kernel::default();
        alone.set_cancel_token(CancelToken::after_polls(u64::MAX));
        assert!(crate::beside::declines(&alone));
        let one_by_one = searched(&alone);
        let roots: usize = one_by_one.0.leaves.iter().map(|l| l.roots.len()).sum();
        assert_eq!(roots, 2, "{:?}", one_by_one.0.leaves);
        assert_eq!(searched(&k), one_by_one);
    }

    /// The tolerance and the step of upstream's `my_test_csi_tangency`.
    const TOL: f64 = 1.0001e-3;
    const STEP: f64 = 2.0e-3 / 22.0;

    /// The entry and exit of a ray near a torus's crown (2.5° and 2° off the surface,
    /// 2.75 apart) are two certified crossings: the torus of radii 30 and 5 about z and the
    /// ray of tangency-labs/solidcraft#20499. The parameters are the roots of the torus's
    /// quartic along the line (100.409930808 and 103.163922132, computed by two parties
    /// in closed form).
    #[test]
    fn two_crossings_near_a_torus_crown_are_certified_apart() {
        let k = Kernel::default();
        let mut torus = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            30.0,
            5.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        let s = Surface::from(torus);
        let p = Vec3::new(82.388_988_497_226_59, 82.388_988_497_226_59, 10.000_04);
        let d = Vec3::new(
            -0.850_300_871_283_819_5,
            -0.523_935_376_527_776_1,
            -0.049_801_099_552_871_67,
        );
        let found = pass(&k, &s, p, d, [99.0, 105.0], 2.0e-5);
        assert_eq!(found.stop, Stop::Finished);
        let t = parameters(&found);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!((t[0] - 100.409_930_808).abs() < 1.0e-8, "{t:?}");
        assert!((t[1] - 103.163_922_132).abs() < 1.0e-8, "{t:?}");
        for r in &found.roots {
            let [u, v, t] = r.point;
            let on_surface = s
                .evaluate_point(&k, crate::math::Point2::new(u, v))
                .unwrap();
            assert!(on_surface.distance(p + t * d) < 1.0e-10);
        }
    }

    /// A secant far shallower than the tolerance is still two crossings, each certified:
    /// upstream's tangency test at its step 10, 9.09e-5 deep at tolerance 1.0001e-3.
    #[test]
    fn a_shallow_secant_is_two_certified_crossings() {
        let k = Kernel::default();
        let s = cylinder(&k);
        for step in 0..=10 {
            let y = 1.0 - f64::from(11 - step) * STEP;
            let (p, d) = across(y);
            let found = pass(&k, &s, p, d, [0.0, 1.0], TOL);
            assert_eq!(found.stop, Stop::Finished);
            let half = (1.0 - y * y).sqrt() / 2.0;
            let t = parameters(&found);
            assert_eq!(t.len(), 2, "step {step}: {t:?}");
            assert!((t[0] - (0.5 - half)).abs() < 1.0e-12, "step {step}: {t:?}");
            assert!((t[1] - (0.5 + half)).abs() < 1.0e-12, "step {step}: {t:?}");
        }
    }

    /// A tangent line and a line that misses within the tolerance hold no crossing, and
    /// the contact is left to the floor: the box about it is neither excluded nor decided.
    #[test]
    fn a_tangent_line_and_a_near_miss_are_left_to_the_floor() {
        let k = Kernel::default();
        let s = cylinder(&k);
        for step in [0, 1, 10] {
            let (p, d) = across(1.0 + f64::from(step) * STEP);
            let found = pass(&k, &s, p, d, [0.0, 1.0], TOL);
            assert_eq!(found.stop, Stop::Finished);
            assert!(found.roots.is_empty(), "step {step}: {:?}", found.roots);
            assert!(found.left > 0, "step {step}");
        }
    }

    /// A line farther from the surface than the tolerance leaves nothing: every box is
    /// excluded.
    #[test]
    fn a_line_farther_than_the_tolerance_is_excluded() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let (p, d) = across(1.0 + 2.0 * TOL);
        let found = pass(&k, &s, p, d, [0.0, 1.0], TOL);
        assert_eq!(found.stop, Stop::Finished);
        assert!(found.roots.is_empty());
        assert_eq!(found.left, 0);
    }

    /// A surface that runs along the line a little more than the tolerance away is excluded
    /// whole ([`ScratchLine::farther_by_slopes`], #13766): lines along generators of the unit
    /// cylinder, 1.05, 1.2 and 2 tolerances outside it, on a knot line of its net and midway
    /// between two, hold no root and leave no box at the floor. With the box test alone, the
    /// boxes beside the nearest generator reach the floor before their enclosures clear the
    /// tolerance, and are left there. A line half a tolerance outside passes within the
    /// tolerance of the surface and keeps its boxes: the slope test never drops a box the
    /// line passes within the tolerance of.
    #[test]
    fn a_surface_along_the_line_just_past_the_tolerance_is_excluded() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let tol = 1.0e-5;
        let along = Vec3::new(0.0, 0.0, 3.0);
        for gap in [1.05, 1.2, 2.0] {
            let r = 1.0 + gap * tol;
            let h = r * std::f64::consts::FRAC_1_SQRT_2;
            for (x, y) in [(r, 0.0), (h, h)] {
                let found = pass(&k, &s, Vec3::new(x, y, -1.0), along, [0.0, 1.0], tol);
                let at = format!("gap {gap} tol at ({x}, {y})");
                assert_eq!(found.stop, Stop::Finished, "{at}");
                assert!(found.roots.is_empty(), "{at}: {:?}", found.roots);
                assert_eq!(
                    found.left, 0,
                    "{at}: {} left of {} boxes",
                    found.left, found.boxes
                );
                assert!(found.boxes < 10_000, "{at}: {} boxes", found.boxes);
            }
        }
        // half a tolerance out: the line passes within the tolerance, its boxes are kept
        let h = (1.0 + 0.5 * tol) * std::f64::consts::FRAC_1_SQRT_2;
        let found = pass(&k, &s, Vec3::new(h, h, -1.0), along, [0.0, 1.0], tol);
        assert!(found.left > 0, "{} boxes", found.boxes);
    }

    /// A line along a generator of the cylinder is left to the floor without being cut
    /// down to the tolerance: far fewer boxes than the 1 / 1e-5 a cut to the tolerance
    /// along it would take.
    #[test]
    fn a_line_along_a_generator_is_left_in_few_boxes() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let found = pass(
            &k,
            &s,
            Vec3::new(1.0, 0.0, -1.0),
            Vec3::new(0.0, 0.0, 3.0),
            [0.0, 1.0],
            1.0e-5,
        );
        assert_eq!(found.stop, Stop::Finished);
        assert!(found.roots.is_empty(), "{:?}", found.roots);
        assert!(found.left > 0);
        assert!(found.boxes < 500, "{} boxes", found.boxes);
    }

    /// A crossing on a knot line of the net (the cylinder's quarter arcs meet at 90°) is
    /// one root, though boxes on both sides of the line hold it on their borders.
    #[test]
    fn a_crossing_on_a_knot_line_is_one_root() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let found = pass(
            &k,
            &s,
            Vec3::new(0.0, -2.0, 0.5),
            Vec3::new(0.0, 4.0, 0.0),
            [0.0, 1.0],
            1.0e-5,
        );
        assert_eq!(found.stop, Stop::Finished);
        let t = parameters(&found);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(
            (t[0] - 0.25).abs() < 1.0e-12 && (t[1] - 0.75).abs() < 1.0e-12,
            "{t:?}"
        );
    }

    /// The sphere of radius 5 about the origin, whole.
    fn sphere(k: &Kernel) -> Surface {
        let mut s = crate::surface::sphere::Sphere::new(
            k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
            5.0,
            crate::surface::sphere::SphereOptions::default(),
        )
        .unwrap();
        s.make_nurb(k).unwrap();
        Surface::from(s)
    }

    /// A line tangent to a sphere, one that misses it within the tolerance, and one
    /// through its poles: the tangent contact and the poles are left to the floor (no
    /// box about them is regular), the pass finishes well inside its bound, and the
    /// crossings it does certify are the sphere's (none for the first two).
    #[test]
    fn a_tangent_line_and_a_line_through_the_poles_of_a_sphere_finish() {
        let k = Kernel::default();
        let s = sphere(&k);
        let tol = 1.0e-6;
        for gap in [0.0, 0.5 * tol] {
            // along x at y = 3, z = 4 + gap: tangent to the sphere at (0, 3, 4) for no gap
            let p = Vec3::new(-10.0, 3.0 * (1.0 + gap / 5.0), 4.0 * (1.0 + gap / 5.0));
            let found = pass(&k, &s, p, Vec3::new(20.0, 0.0, 0.0), [0.0, 1.0], tol);
            assert_eq!(
                found.stop,
                Stop::Finished,
                "gap {gap}: {} boxes",
                found.boxes
            );
            assert!(found.roots.is_empty(), "gap {gap}: {:?}", found.roots);
            assert!(found.left > 0, "gap {gap}");
            assert!(
                found.boxes < MAX_SCRATCH_BOXES / 4,
                "gap {gap}: {} boxes",
                found.boxes
            );
        }
        let found = pass(
            &k,
            &s,
            Vec3::new(0.0, 0.0, -10.0),
            Vec3::new(0.0, 0.0, 20.0),
            [0.0, 1.0],
            tol,
        );
        assert_eq!(found.stop, Stop::Finished, "{} boxes", found.boxes);
        assert!(found.boxes < MAX_SCRATCH_BOXES / 2, "{} boxes", found.boxes);
        for t in parameters(&found) {
            assert!(
                (t - 0.25).abs() < 1.0e-9 || (t - 0.75).abs() < 1.0e-9,
                "{t}"
            );
        }
    }

    /// A line along a generator that lies on a knot line of the net which no halving of
    /// the domain lands on (a 300° cylinder's arcs meet at 100° and 200°): the box is cut
    /// at the knot, and the line is left in few boxes, as on any other generator.
    #[test]
    fn a_line_along_a_generator_on_a_knot_line_is_left_in_few_boxes() {
        let k = Kernel::default();
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            1.0,
            0.0,
            300.0,
            1.0,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c);
        let a = 100.0_f64.to_radians();
        let found = pass(
            &k,
            &s,
            Vec3::new(det::cos(a), det::sin(a), -1.0),
            Vec3::new(0.0, 0.0, 3.0),
            [0.0, 1.0],
            1.0e-5,
        );
        assert_eq!(found.stop, Stop::Finished, "{} boxes", found.boxes);
        assert!(found.roots.is_empty(), "{:?}", found.roots);
        assert!(found.left > 0);
        assert!(found.boxes < 500, "{} boxes", found.boxes);
    }
    /// The torus of radii 30 and 5 about z, whole: its net has knots at the quarters of
    /// both parameters, each of multiplicity 2 at degree 2 (below `C¹` in parameter).
    fn torus(k: &Kernel) -> Surface {
        let mut torus = Torus::new(
            k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            30.0,
            5.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(k).unwrap();
        Surface::from(torus)
    }

    /// A line through the cylinder's axis along x, at a height of half and nine tenths of
    /// the tolerance above its top rim, passes within the tolerance of the rim at x = ±1
    /// (t = 0.25 and 0.75) with no root on the surface. The boxes about those points have
    /// no root, and a side on the top rim (the end of the net's knots in v), or on the
    /// crease under it at x = −1, keeps them as edge boxes: not one of them is a plain box
    /// with no root, and some lie on the rim.
    #[test]
    fn a_line_just_beyond_a_rim_is_kept_in_edge_boxes() {
        let k = Kernel::default();
        let s = cylinder(&k);
        for h in [0.5, 0.9] {
            let found = pass(
                &k,
                &s,
                Vec3::new(-2.0, 0.0, 1.0 + h * TOL),
                Vec3::new(4.0, 0.0, 0.0),
                [0.0, 1.0],
                TOL,
            );
            assert_eq!(found.stop, Stop::Finished);
            assert!(found.roots.is_empty(), "h {h}: {:?}", found.roots);
            for at in [0.25, 0.75] {
                let near: Vec<&FloorBox> = found
                    .floor
                    .iter()
                    .filter(|r| r.t.is_some_and(|t| t.lo <= at && at <= t.hi))
                    .collect();
                assert!(!near.is_empty(), "h {h}, t {at}: {:?}", found.floor);
                for r in &near {
                    assert_eq!(r.kind, FloorKind::Edge, "h {h}, t {at}: {r:?}");
                }
                // (the exclusion phase cuts edge boxes too: a piece under the rim is an
                // edge box by the crease at u = π it touches; the rim keeps the others)
                assert!(
                    near.iter().any(|r| r.v.hi == 1.0),
                    "h {h}, t {at}: {near:?}"
                );
            }
        }
    }

    /// A line along the torus's radius at 90° in its middle plane crosses the tube where
    /// u = 0.25, a quarter knot, at the inner equator (t = 0.25) and at the outer one
    /// (t = 0.75, where v starts and ends). Boxes with no root beside the crossings that
    /// touch u = 0.25 but neither end of the knots are kept as edge boxes by that knot
    /// alone.
    #[test]
    fn a_torus_quarter_knot_keeps_edge_boxes() {
        let k = Kernel::default();
        let s = torus(&k);
        let found = pass(
            &k,
            &s,
            Vec3::new(0.0, 20.0, 0.0),
            Vec3::new(0.0, 20.0, 0.0),
            [0.0, 1.0],
            1.0e-6,
        );
        assert_eq!(found.stop, Stop::Finished);
        let by_the_knot = found.floor.iter().filter(|r| {
            r.kind == FloorKind::Edge
                && (r.u.lo == 0.25 || r.u.hi == 0.25)
                && r.u.lo > 0.0
                && r.u.hi < 1.0
                && r.v.lo > 0.0
                && r.v.hi < 1.0
        });
        assert!(by_the_knot.count() > 0, "{:?}", found.floor);
        // and no box with no root touching the knot is a plain one
        assert!(!found
            .floor
            .iter()
            .any(|r| r.kind == FloorKind::NoRoot && (r.u.lo == 0.25 || r.u.hi == 0.25)));
    }

    /// A line tangent to the torus's crown circle at 45° touches it at one point with a
    /// gap of fourth order; the fold is singular along the crown, so the pass halves the
    /// boxes along it down to the floor's size and stops at its bound. What it did not
    /// reach is recorded as unvisited, never as excluded.
    #[test]
    fn a_pass_at_its_limit_records_the_boxes_it_did_not_visit() {
        let k = Kernel::default();
        let s = torus(&k);
        let c = 30.0 / 2.0_f64.sqrt();
        let along = Vec3::new(-1.0, 1.0, 0.0) * (1.0 / 2.0_f64.sqrt());
        let found = pass(
            &k,
            &s,
            Vec3::new(c, c, 5.0) - 10.0 * along,
            20.0 * along,
            [0.0, 1.0],
            1.0e-6,
        );
        assert_eq!(found.stop, Stop::AtLimit);
        assert_eq!(found.boxes, MAX_SCRATCH_BOXES);
        let unvisited: Vec<&FloorBox> = found
            .floor
            .iter()
            .filter(|r| r.kind == FloorKind::Unvisited)
            .collect();
        assert!(!unvisited.is_empty());
        // each with its line parameters enclosed, so that a ray can tell whether it lies
        // before a hit
        assert!(unvisited.iter().all(|r| r.t.is_some()));
        // the boxes still to visit come last
        let first = found.floor.len() - unvisited.len();
        assert!(found.floor[first..]
            .iter()
            .all(|r| r.kind == FloorKind::Unvisited));
        // a finished pass leaves none
        let (p, d) = across(0.5);
        let done = pass(&k, &cylinder(&k), p, d, [0.0, 1.0], TOL);
        assert_eq!(done.stop, Stop::Finished);
        assert!(!done.floor.iter().any(|r| r.kind == FloorKind::Unvisited));
    }

    /// A pass that nothing can be proved of (no tolerance, a line of no length) does not
    /// run, and is counted as not run: not as stopped at the limit, not as finished.
    #[test]
    fn a_pass_that_does_not_run_is_not_counted_at_the_limit() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let (p, d) = across(0.5);
        for (d, tol) in [(d, 0.0), (Vec3::ZERO, TOL), (d, f64::NAN)] {
            let found = pass(&k, &s, p, d, [0.0, 1.0], tol);
            assert_eq!(found.stop, Stop::NotRun);
            assert_eq!(found.boxes, 0);
            assert!(found.floor.is_empty() && found.roots.is_empty());
            k.work_counters.add_line_pass(0, 0, found.stop);
        }
        assert_eq!(k.work_counters.line_leaves_not_run(), 3);
        assert_eq!(k.work_counters.line_leaves_at_limit(), 0);
        assert_eq!(k.work_counters.line_leaves_finished(), 0);
    }

    /// The line across the cylinder at y = 0.5 meets it at t = 0.5 ∓ √0.75 / 2. With the
    /// leaf's interval [0, 0.5] inside the line's [0, 1], the second root is certified but
    /// lies off the leaf: it is unshown, not excluded. With the line's own interval [0, 0.5]
    /// the boxes wholly past it are excluded by t, and no box that is not wholly past it
    /// is.
    #[test]
    fn excluded_by_t_reads_the_line_s_interval_not_the_leaf_s() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let (p, d) = across(0.5);
        let half = 0.75_f64.sqrt() / 2.0;
        let (near, far) = (0.5 - half, 0.5 + half);
        let holds = |r: &FloorBox, at: f64| r.t.is_some_and(|t| t.lo <= at && at <= t.hi);

        let found = pass_in(&k, &s, p, d, [0.0, 1.0], [0.0, 0.5], TOL);
        assert_eq!(found.stop, Stop::Finished);
        let t = parameters(&found);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!((t[0] - near).abs() < 1.0e-12, "{t:?}");
        assert!(found.unshown > 0);
        assert!(found
            .floor
            .iter()
            .any(|r| matches!(r.kind, FloorKind::Unshown { .. }) && holds(r, far)));
        assert!(!found
            .floor
            .iter()
            .any(|r| r.kind == FloorKind::ExcludedByT && holds(r, far)));

        let found = pass_in(&k, &s, p, d, [0.0, 0.5], [0.0, 0.5], TOL);
        assert_eq!(found.stop, Stop::Finished);
        let t = parameters(&found);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!((t[0] - near).abs() < 1.0e-12, "{t:?}");
        assert!(found.floor.iter().any(|r| r.kind == FloorKind::ExcludedByT));
        for r in &found.floor {
            let past = r.t.is_some_and(|t| t.lo > 0.5 || t.hi < 0.0);
            assert_eq!(past, r.kind == FloorKind::ExcludedByT, "{r:?}");
        }
    }

    /// A searched leaf over `domain`, its pass ended at `stop`, with the records `floor`.
    /// A certified root whose line parameters are `[lo, hi]` (its `(u, v)` boxes unit).
    fn root_over(lo: f64, hi: f64) -> CertifiedRoot {
        let unit = Ivl::new(0.0, 1.0);
        CertifiedRoot {
            point: [0.5, 0.5, 0.5 * (lo + hi)],
            enclosure: [unit, unit, Ivl::new(lo, hi)],
            unique: [unit, unit],
        }
    }

    /// A box left to visit whose line parameters are `t`.
    fn unvisited(t: Ivl) -> FloorBox {
        FloorBox {
            u: Ivl::new(0.0, 1.0),
            v: Ivl::new(0.0, 1.0),
            t: Some(t),
            kind: FloorKind::Unvisited,
        }
    }

    /// The bound of a solve's roots is taken over every leaf at its limit: a leaf whose
    /// root at 10 lies before every box it left adds nothing while another leaf at its limit
    /// left a box from 5 (a crossing at 6 there would come first along the line); a root of
    /// the second leaf below 5 is added; a finished leaf adds all its roots whatever the
    /// others left; a culled strip's undecided boxes and a leaf whose pass did not run bound
    /// nothing; a leaf at its limit whose records were not kept withholds every leaf at its
    /// limit.
    #[test]
    fn a_leaf_at_its_limit_adds_no_root_past_a_box_another_left() {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let t = |r: &CertifiedRoot| r.enclosure[2].lo;
        let leaf = |stop: Stop, floor: Option<Vec<FloorBox>>, roots: Vec<CertifiedRoot>| {
            let mut l = leaf_of(d, stop, floor);
            l.roots = roots;
            l
        };
        let first = leaf(
            Stop::AtLimit,
            Some(vec![unvisited(Ivl::new(20.0, 30.0))]),
            vec![root_over(10.0, 10.5)],
        );
        let second = leaf(
            Stop::AtLimit,
            Some(vec![unvisited(Ivl::new(5.0, 8.0))]),
            vec![root_over(2.0, 2.5)],
        );
        let finished = leaf(
            Stop::Finished,
            Some(Vec::new()),
            vec![root_over(12.0, 12.5)],
        );
        let mut strip = leaf(
            Stop::AtLimit,
            Some(vec![FloorBox {
                kind: FloorKind::Culled,
                ..unvisited(Ivl::new(1.0, 2.0))
            }]),
            Vec::new(),
        );
        strip.strip = true;
        let not_run = leaf(Stop::NotRun, None, vec![root_over(0.5, 0.6)]);
        let added = |leaves: &[SearchedLeaf]| -> Vec<Vec<f64>> {
            publishable_roots(leaves)
                .iter()
                .map(|roots| roots.iter().map(t).collect())
                .collect()
        };
        assert_eq!(added(core::slice::from_ref(&first)), vec![vec![10.0]]);
        assert_eq!(
            added(&[first.clone(), second.clone(), finished, strip, not_run]),
            vec![vec![], vec![2.0], vec![12.0], vec![], vec![]]
        );
        assert_eq!(added(&[second, first.clone()]), vec![vec![2.0], vec![]]);
        let unkept = leaf(Stop::AtLimit, None, Vec::new());
        let none: Vec<f64> = Vec::new();
        assert_eq!(added(&[first, unkept]), vec![none.clone(), none]);
    }

    /// The roots a leaf's pass adds (`publishable_roots`, one leaf): all of a finished pass;
    /// of a pass at its limit, those wholly below the least line parameter of the boxes it
    /// left, that bound lowered to the start of every root reaching it until none does; none
    /// where a box left holds the whole line, the records were not kept, or the pass did not
    /// run.
    #[test]
    fn a_pass_at_its_limit_adds_the_roots_before_every_box_it_left() {
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let t = |r: &CertifiedRoot| r.enclosure[2].lo;
        let with = |stop: Stop, floor: Option<Vec<FloorBox>>, roots: Vec<CertifiedRoot>| {
            let mut leaf = leaf_of(d, stop, floor);
            leaf.roots = roots;
            publishable_roots(&[leaf])
                .concat()
                .iter()
                .map(t)
                .collect::<Vec<f64>>()
        };
        let roots = vec![
            root_over(4.0, 5.0),
            root_over(9.5, 10.5),
            root_over(20.0, 21.0),
        ];
        assert_eq!(
            with(Stop::Finished, Some(Vec::new()), roots.clone()),
            vec![4.0, 9.5, 20.0]
        );
        // the box left from 10 on: the root reaching it is withheld, and so is every root
        // past it
        let left = vec![
            unvisited(Ivl::new(12.0, 30.0)),
            unvisited(Ivl::new(10.0, 11.0)),
        ];
        assert_eq!(
            with(Stop::AtLimit, Some(left.clone()), roots.clone()),
            vec![4.0]
        );
        // a box left over the whole line decides nothing, nor do records not kept, nor a pass
        // that did not run
        let whole = vec![unvisited(Ivl::whole())];
        assert!(with(Stop::AtLimit, Some(whole), roots.clone()).is_empty());
        assert!(with(Stop::AtLimit, None, roots.clone()).is_empty());
        assert!(with(Stop::NotRun, Some(left.clone()), roots).is_empty());
        // a chain of overlapping roots below the bound: the one reaching 10 lowers it to 8,
        // the one reaching 8 to 7, the one reaching 7 to 6.5; only the root wholly below that
        // is added
        let chain = vec![
            root_over(8.0, 10.5),
            root_over(7.0, 8.5),
            root_over(6.5, 7.5),
            root_over(1.0, 2.0),
        ];
        assert_eq!(with(Stop::AtLimit, Some(left), chain), vec![1.0]);
    }

    fn leaf_of(domain: Extent2d, stop: Stop, floor: Option<Vec<FloorBox>>) -> SearchedLeaf {
        SearchedLeaf {
            domain,
            stop,
            floor,
            roots: Vec::new(),
            strip: false,
            inside: true,
        }
    }

    /// The solve's drop over `leaves` (leaves of a solve over the cylinder's whole domain),
    /// with the line through `p` along `d` and a budget of `budget` side enclosures.
    fn drop_over(
        k: &Kernel,
        p: Vec3,
        d: Vec3,
        leaves: &mut [SearchedLeaf],
        budget: usize,
    ) -> Drops {
        let s = cylinder(k);
        let net = LineNet::of(k, &s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(k).unwrap();
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: solve,
            tol: TOL,
        };
        let doms: Vec<Extent2d> = leaves.iter().map(|l| l.domain).collect();
        let sides = leaf_sides(&doms, &solve, net.seams(&solve));
        drop_fenced(&net, &line, leaves, &sides, None, budget).unwrap()
    }

    /// The solve's drop over one finished leaf over `domain` holding the records `recs`:
    /// the records it keeps, and what it did.
    fn excluded(
        k: &Kernel,
        p: Vec3,
        d: Vec3,
        domain: Extent2d,
        recs: Vec<FloorBox>,
        budget: usize,
    ) -> (Vec<FloorBox>, Drops) {
        let mut leaves = [leaf_of(domain, Stop::Finished, Some(recs))];
        let done = drop_over(k, p, d, &mut leaves, budget);
        (leaves[0].floor.take().unwrap(), done)
    }

    /// A record of `kind` over `[u0, u1] × [v0, v1]`, its line parameters `[0, 1]`.
    fn rec(kind: FloorKind, [u0, u1]: [f64; 2], [v0, v1]: [f64; 2]) -> FloorBox {
        FloorBox {
            u: Ivl::new(u0, u1),
            v: Ivl::new(v0, v1),
            t: Some(Ivl::new(0.0, 1.0)),
            kind,
        }
    }

    /// A connected set of plain boxes with no root whose every touching box is excluded by
    /// distance has its least gap on its border, so it is dropped whole. A set beside a box
    /// that may hold the contact (a box left at the floor), beside an edge box whose crease
    /// side faces such a box, or beside an edge box on the solve's border within the
    /// tolerance is kept. A set touching the border of a leaf with nothing searched across
    /// it has a boundary side there, which an enclosure shows farther: it is dropped.
    #[test]
    fn a_set_with_no_root_fenced_by_excluded_boxes_is_dropped() {
        let k = Kernel::default();
        let whole = cylinder(&k).natural_uv_domain_with_nurb(&k).unwrap();
        let (p, d) = (
            Vec3::new(-2.0, 0.0, 1.0 + 0.5 * TOL),
            Vec3::new(4.0, 0.0, 0.0),
        );
        // the net's first crease, the quarter knot at u = π/2
        let q = LineNet::of(&k, &cylinder(&k)).unwrap().unwrap().creases[0][0];
        let set = || {
            vec![
                rec(FloorKind::NoRoot, [1.0, 1.1], [0.4, 0.5]),
                rec(FloorKind::NoRoot, [1.1, 1.2], [0.4, 0.5]),
                rec(FloorKind::NoRoot, [1.1, 1.2], [0.5, 0.6]),
            ]
        };
        let (kept, done) = excluded(&k, p, d, whole, set(), MAX_DROP_ENCLOSURES);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!(done.no_root, 3);
        assert_eq!(done.across, 0);

        // beside a box left at the floor
        let mut recs = set();
        recs.push(rec(FloorKind::Left, [1.2, 1.3], [0.4, 0.5]));
        let (kept, _) = excluded(&k, p, d, whole, recs, MAX_DROP_ENCLOSURES);
        assert_eq!(kept.len(), 4, "{kept:?}");

        // beside an edge box on the crease u = π/2, whose crease side faces a box left
        let mut recs = set();
        recs.push(rec(FloorKind::Edge, [1.2, q], [0.5, 0.6]));
        recs.push(rec(FloorKind::Left, [q, 1.7], [0.5, 0.6]));
        let (kept, _) = excluded(&k, p, d, whole, recs, MAX_DROP_ENCLOSURES);
        assert_eq!(kept.len(), 5, "{kept:?}");

        // beside an edge box on the top rim where the line passes within the tolerance of
        // it (at u = π, half the tolerance above)
        let pi = std::f64::consts::PI;
        let recs = vec![
            rec(FloorKind::NoRoot, [3.0, 3.1], [0.85, 0.95]),
            rec(FloorKind::Edge, [3.1, pi], [0.9, 1.0]),
        ];
        let (kept, _) = excluded(&k, p, d, whole, recs, MAX_DROP_ENCLOSURES);
        assert_eq!(kept.len(), 2, "{kept:?}");

        // touching the border of a leaf with nothing searched across it: the side on u = 1
        // is a boundary side, about one from the line
        let leaf = Extent2d::from_bounds(1.0, 0.0, 2.0, 1.0);
        let (kept, done) = excluded(&k, p, d, leaf, set(), MAX_DROP_ENCLOSURES);
        assert!(kept.is_empty(), "{kept:?}");
        assert!(done.enclosures > 0);
    }

    /// An edge box alone is dropped when its side on the solve's border (the top rim) is
    /// shown farther than the tolerance by an enclosure of that side, and its other sides
    /// face boxes excluded by distance: with the line three tolerances above the rim at
    /// u = π. With the line half a tolerance above it, the side is not shown farther, and
    /// the box is kept.
    #[test]
    fn an_edge_box_is_dropped_only_with_its_border_side_shown_farther() {
        let k = Kernel::default();
        let whole = cylinder(&k).natural_uv_domain_with_nurb(&k).unwrap();
        let pi = std::f64::consts::PI;
        let edge = || vec![rec(FloorKind::Edge, [pi - 1.0e-3, pi], [0.99, 1.0])];
        let d = Vec3::new(4.0, 0.0, 0.0);
        let (kept, done) = excluded(
            &k,
            Vec3::new(-2.0, 0.0, 1.0 + 3.0 * TOL),
            d,
            whole,
            edge(),
            MAX_DROP_ENCLOSURES,
        );
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!(done.edge, 1);
        assert!(done.enclosures > 0);
        let (kept, done) = excluded(
            &k,
            Vec3::new(-2.0, 0.0, 1.0 + 0.5 * TOL),
            d,
            whole,
            edge(),
            MAX_DROP_ENCLOSURES,
        );
        assert_eq!(kept, edge());
        assert_eq!(done.edge, 0);
        // with no budget left for the enclosure of its side, it is kept too
        let (kept, done) = excluded(
            &k,
            Vec3::new(-2.0, 0.0, 1.0 + 3.0 * TOL),
            d,
            whole,
            edge(),
            0,
        );
        assert_eq!(kept, edge());
        assert!(done.out_of_budget);
    }

    /// A set of plain and edge boxes with no root is one set: a plain box beside an edge box
    /// on the top rim and the crease at u = π, and a second edge box across that crease
    /// (two edge boxes side by side, which the rule for one edge box at a time kept, each
    /// waiting for the other). With the line three tolerances above the rim, every
    /// boundary and crease side is shown farther and every other side faces boxes excluded
    /// by distance: all three are dropped, and so are the two edge boxes alone. With the
    /// line half a tolerance above the rim, the rim at u = π is within the tolerance, and
    /// the whole set is kept.
    #[test]
    fn a_set_of_plain_and_edge_boxes_is_dropped_whole() {
        let k = Kernel::default();
        let whole = cylinder(&k).natural_uv_domain_with_nurb(&k).unwrap();
        // the crease at u = π, the knot between the second and third quarter arcs
        let c = LineNet::of(&k, &cylinder(&k)).unwrap().unwrap().creases[0][1];
        let d = Vec3::new(4.0, 0.0, 0.0);
        let edges = || {
            vec![
                rec(FloorKind::Edge, [3.1, c], [0.9, 1.0]),
                rec(FloorKind::Edge, [c, 3.2], [0.9, 1.0]),
            ]
        };
        let set = || {
            let mut recs = edges();
            recs.insert(0, rec(FloorKind::NoRoot, [3.0, 3.1], [0.85, 0.95]));
            recs
        };
        let far = Vec3::new(-2.0, 0.0, 1.0 + 3.0 * TOL);
        let (kept, done) = excluded(&k, far, d, whole, set(), MAX_DROP_ENCLOSURES);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!((done.no_root, done.edge, done.across), (1, 2, 0));
        let (kept, done) = excluded(&k, far, d, whole, edges(), MAX_DROP_ENCLOSURES);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!(done.edge, 2);

        let near = Vec3::new(-2.0, 0.0, 1.0 + 0.5 * TOL);
        let (kept, done) = excluded(&k, near, d, whole, set(), MAX_DROP_ENCLOSURES);
        assert_eq!(kept, set());
        assert_eq!(done.no_root + done.edge, 0);
    }

    /// A crease where the net breaks (a knot of multiplicity above the degree) is no fence:
    /// the box excluded across it holds the other piece's edge, which may lie far from this
    /// one's. A net of degree 1 in u with a double knot at u = ½, its left piece `(u, v, 0)`
    /// and its right piece `(u + 10, v, 0)`, and a box with no root against the knot on the
    /// left: a vertical line through `(0.5005, 0.5)` has no root but passes half a tolerance
    /// (0.0005 of 0.001) from the left piece's edge, and the right piece leaves nothing
    /// across. The set is kept (its side on the break is enclosed, and is not farther). With
    /// a line 0.01 above the net the same side is shown farther by its own enclosure (one
    /// made) and the set is dropped; on the net continuous across u = ½ (a single knot) the
    /// excluded box across still fences the side, and no enclosure is made.
    #[test]
    fn a_crease_where_the_net_breaks_is_shown_by_its_own_enclosure() {
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let net_of = |xs: &[f64], u: Vec<f64>| {
            let rows = xs
                .iter()
                .map(|&x| {
                    (0..2)
                        .map(|j| CPoint::new(x, f64::from(j), 0.0, NOW))
                        .collect()
                })
                .collect();
            let n = crate::nurbs::srf_basic::Surface::new(rows, 1, 1, u, vec![0.0, 0.0, 1.0, 1.0])
                .unwrap();
            Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(
                n, false,
            ))
        };
        let broken = net_of(&[0.0, 0.5, 10.5, 11.0], vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0]);
        let joined = net_of(&[0.0, 0.5, 1.0], vec![0.0, 0.0, 0.5, 1.0, 1.0]);
        let tol = 1.0e-3;
        let drop = |s: &Surface, p: Vec3, d: Vec3| {
            let net = LineNet::of(&k, s).unwrap().unwrap();
            let solve = s.natural_uv_domain_with_nurb(&k).unwrap();
            let line = PassLine {
                point: p,
                vector: d,
                span: [0.0, 1.0],
                solve_domain: solve,
                tol,
            };
            let recs = vec![rec(FloorKind::NoRoot, [0.45, 0.5], [0.45, 0.55])];
            let mut leaves = [leaf_of(solve, Stop::Finished, Some(recs))];
            let sides = leaf_sides(&[solve], &solve, net.seams(&solve));
            let done =
                drop_fenced(&net, &line, &mut leaves, &sides, None, MAX_DROP_ENCLOSURES).unwrap();
            (leaves[0].floor.take().unwrap(), done)
        };
        assert_eq!(
            LineNet::of(&k, &broken).unwrap().unwrap().breaks,
            [vec![0.5], vec![]]
        );
        assert!(LineNet::of(&k, &joined).unwrap().unwrap().breaks[0].is_empty());
        let (near, down) = (Vec3::new(0.5005, 0.5, -1.0), Vec3::new(0.0, 0.0, 2.0));
        let (kept, done) = drop(&broken, near, down);
        assert_eq!(kept.len(), 1, "{done:?}");
        assert_eq!((done.no_root, done.enclosures), (0, 1));
        let (above, along) = (Vec3::new(-2.0, 0.5, 0.01), Vec3::new(4.0, 0.0, 0.0));
        let (kept, done) = drop(&broken, above, along);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!((done.no_root, done.enclosures), (1, 1));
        let (kept, done) = drop(&joined, above, along);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!((done.no_root, done.enclosures), (1, 0));
    }

    /// A crease side shared by two members is shown farther by its own enclosure or keeps
    /// the set: a line along y half a tolerance outside the cylinder's crease at u = π
    /// (x = −1) at height 0.5 passes within the tolerance of that knot line, and the two
    /// edge boxes on either side of it are kept; three tolerances outside it, both are
    /// dropped.
    #[test]
    fn a_crease_side_within_the_tolerance_keeps_its_set() {
        let k = Kernel::default();
        let whole = cylinder(&k).natural_uv_domain_with_nurb(&k).unwrap();
        let c = LineNet::of(&k, &cylinder(&k)).unwrap().unwrap().creases[0][1];
        let pair = || {
            vec![
                rec(FloorKind::Edge, [c - 0.05, c], [0.45, 0.55]),
                rec(FloorKind::Edge, [c, c + 0.05], [0.45, 0.55]),
            ]
        };
        let d = Vec3::new(0.0, 2.0, 0.0);
        let at = |h: f64| Vec3::new(-1.0 - h * TOL, -1.0, 0.5);
        let (kept, done) = excluded(&k, at(0.5), d, whole, pair(), MAX_DROP_ENCLOSURES);
        assert_eq!(kept, pair());
        assert_eq!(done.edge, 0);
        let (kept, done) = excluded(&k, at(3.0), d, whole, pair(), MAX_DROP_ENCLOSURES);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!(done.edge, 2);
    }

    /// A crease side no other member meets, with nothing but boxes excluded by distance
    /// across it, lies in closed excluded boxes and needs no enclosure: an edge box beside
    /// the crease at u = π half a tolerance from the line (the line of the test above) is
    /// dropped with no side enclosed, alone in the solve, and across a finished leaf with no
    /// record. Across a leaf whose pass did not run, the side must be enclosed, which fails,
    /// and the box is kept; and a box left at the floor that touches it only at a corner
    /// keeps it too.
    #[test]
    fn a_crease_side_alone_reads_the_boxes_across_it() {
        let k = Kernel::default();
        let whole = cylinder(&k).natural_uv_domain_with_nurb(&k).unwrap();
        let c = LineNet::of(&k, &cylinder(&k)).unwrap().unwrap().creases[0][1];
        let edge = || vec![rec(FloorKind::Edge, [c - 0.05, c], [0.45, 0.55])];
        let (p, d) = (
            Vec3::new(-1.0 - 0.5 * TOL, -1.0, 0.5),
            Vec3::new(0.0, 2.0, 0.0),
        );
        let (kept, done) = excluded(&k, p, d, whole, edge(), MAX_DROP_ENCLOSURES);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!((done.edge, done.enclosures), (1, 0));

        let (a, b) = (
            Extent2d::from_bounds(1.0, 0.0, c, 1.0),
            Extent2d::from_bounds(c, 0.0, 4.0, 1.0),
        );
        let run = |across: SearchedLeaf| {
            let mut leaves = [leaf_of(a, Stop::Finished, Some(edge())), across];
            let done = drop_over(&k, p, d, &mut leaves, MAX_DROP_ENCLOSURES);
            (leaves[0].floor.clone().unwrap(), done)
        };
        let (kept, done) = run(leaf_of(b, Stop::Finished, Some(Vec::new())));
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!((done.edge, done.across, done.enclosures), (1, 1, 0));
        let (kept, done) = run(leaf_of(b, Stop::NotRun, Some(Vec::new())));
        assert_eq!(kept, edge());
        assert_eq!(done.enclosures, 1);

        let mut recs = edge();
        recs.push(rec(FloorKind::Left, [c, c + 0.05], [0.55, 0.6]));
        let (kept, _) = excluded(&k, p, d, whole, recs.clone(), MAX_DROP_ENCLOSURES);
        assert_eq!(kept, recs);
    }

    /// A box excluded by t is a record, and no proof of the gap to the line: a set it
    /// touches is kept.
    #[test]
    fn boxes_excluded_by_t_do_not_fence_a_set() {
        let k = Kernel::default();
        let whole = cylinder(&k).natural_uv_domain_with_nurb(&k).unwrap();
        let (p, d) = (
            Vec3::new(-2.0, 0.0, 1.0 + 0.5 * TOL),
            Vec3::new(4.0, 0.0, 0.0),
        );
        let recs = vec![
            rec(FloorKind::NoRoot, [1.0, 1.1], [0.4, 0.5]),
            rec(FloorKind::NoRoot, [1.1, 1.2], [0.4, 0.5]),
            FloorBox {
                t: Some(Ivl::new(2.0, 3.0)),
                ..rec(FloorKind::ExcludedByT, [1.2, 1.3], [0.4, 0.5])
            },
        ];
        let (kept, done) = excluded(&k, p, d, whole, recs.clone(), MAX_DROP_ENCLOSURES);
        assert_eq!(kept, recs);
        assert_eq!(done.no_root, 0);
    }

    /// A set on a leaf's border reads the leaf across it: across a finished leaf (or one at
    /// its limit, or a culled strip) with no record touching it, its every touching box is
    /// excluded, and it is dropped; across a leaf whose pass did not run, a leaf whose
    /// records the solve did not keep (no record there is then no proof), or a record that
    /// is not excluded, it is kept. A leaf whose records were not kept also leaves the
    /// components unbuilt.
    #[test]
    fn a_set_on_a_leaf_border_reads_the_leaf_across() {
        let k = Kernel::default();
        let (p, d) = (
            Vec3::new(-2.0, 0.0, 1.0 + 0.5 * TOL),
            Vec3::new(4.0, 0.0, 0.0),
        );
        let (a, b) = (
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            Extent2d::from_bounds(1.0, 0.0, 2.0, 1.0),
        );
        let set = || {
            vec![
                rec(FloorKind::NoRoot, [1.0, 1.1], [0.4, 0.5]),
                rec(FloorKind::NoRoot, [1.1, 1.2], [0.4, 0.5]),
                rec(FloorKind::NoRoot, [1.1, 1.2], [0.5, 0.6]),
            ]
        };
        let run = |across: SearchedLeaf| {
            let mut leaves = [across, leaf_of(b, Stop::Finished, Some(set()))];
            let done = drop_over(&k, p, d, &mut leaves, MAX_DROP_ENCLOSURES);
            (leaves[1].floor.clone().unwrap(), done)
        };
        for stop in [Stop::Finished, Stop::AtLimit] {
            let (kept, done) = run(leaf_of(a, stop, Some(Vec::new())));
            assert!(kept.is_empty(), "{stop:?}: {kept:?}");
            assert_eq!((done.no_root, done.across), (3, 3), "{stop:?}");
            // (the side on u = 1 is read across, not enclosed)
            assert_eq!(done.enclosures, 0, "{stop:?}");
        }
        let strip = SearchedLeaf {
            strip: true,
            ..leaf_of(a, Stop::Finished, Some(Vec::new()))
        };
        let (kept, _) = run(strip);
        assert!(kept.is_empty(), "{kept:?}");

        let (kept, done) = run(leaf_of(a, Stop::NotRun, Some(Vec::new())));
        assert_eq!(kept, set());
        assert_eq!(done.no_root, 0);
        let (kept, done) = run(leaf_of(a, Stop::Finished, None));
        assert_eq!(kept, set());
        assert_eq!(done.no_root, 0);
        let left = vec![rec(FloorKind::Left, [0.9, 1.0], [0.4, 0.5])];
        let (kept, _) = run(leaf_of(a, Stop::Finished, Some(left)));
        assert_eq!(kept, set());

        let leaves = [
            leaf_of(a, Stop::Finished, None),
            leaf_of(b, Stop::Finished, Some(set())),
        ];
        let whole = cylinder(&k).natural_uv_domain_with_nurb(&k).unwrap();
        let none = Seams::default();
        let c = components(
            &leaves,
            &leaf_sides(&[a, b], &whole, none),
            [0.0, 1.0],
            none,
        );
        assert!(c.over_budget);
        assert_eq!(
            side_record(&leaves, &c, &[], false, [0.0, 1.0]),
            SideRecord::Undecided(vec![[0.0, 1.0]])
        );
    }

    /// What lies across each leaf's sides is found through an index of the sides on each
    /// line ([`SideIndex`]), not by scanning every side on the line: over full strips in u
    /// stacked along v on a surface that wraps in u (every strip's sides u = u0 and u = u1
    /// on the seam's one line), a side's query visits at most three entries (itself across
    /// the seam and the strips it touches at its ends), where a scan visited all of them.
    /// The result is the scan's, entry for entry, on that tiling and on a mix of seams,
    /// duplicates, domains with no area, a signed zero and a NaN.
    #[test]
    fn leaf_sides_visit_only_the_sides_that_may_meet() {
        // the scan the index replaces: every side on the line, by (line, leaf)
        let scan = |domains: &[Extent2d], solve: &Extent2d, seams: Seams| -> Vec<LeafSides> {
            let all: Vec<[[f64; 2]; 2]> = domains.iter().map(bounds_of).collect();
            let [[r0, r1], [q0, q1]] = seams.range;
            let [wu, wv] = seams.wrap;
            let (lo, hi) = (solve.min(), solve.max());
            all.iter()
                .enumerate()
                .map(|(i, &bounds)| {
                    let [[u0, u1], [v0, v1]] = bounds;
                    let lines = [u0, u1, v0, v1];
                    let glued = [
                        (wu && u0 <= r0).then_some(r1),
                        (wu && u1 >= r1).then_some(r0),
                        (wv && v0 <= q0).then_some(q1),
                        (wv && v1 >= q1).then_some(q0),
                    ];
                    let mut across: [Vec<(usize, [f64; 2])>; 4] = Default::default();
                    for (s, slot) in across.iter_mut().enumerate() {
                        let seam = glued[s];
                        let line = seam.unwrap_or(lines[s]);
                        for (j, &[[a0, a1], [c0, c1]]) in all.iter().enumerate() {
                            let x = [a1, a0, c1, c0][s];
                            if x.total_cmp(&line).is_ne() {
                                continue;
                            }
                            let ([b0, b1], [o0, o1]) = if s < 2 {
                                ([c0, c1], [v0, v1])
                            } else {
                                ([a0, a1], [u0, u1])
                            };
                            let area = a0 < a1 && c0 < c1;
                            if (j != i || seam.is_some()) && area && b0 <= o1 && b1 >= o0 {
                                slot.push((j, [b0, b1]));
                            }
                        }
                        slot.sort_by(|(i, [a, _]), (j, [b, _])| a.total_cmp(b).then(i.cmp(j)));
                    }
                    let [g0, g1, g2, g3] = glued.map(|g| g.is_some());
                    LeafSides {
                        bounds,
                        inside: [
                            u0 > lo.x || g0,
                            u1 < hi.x || g1,
                            v0 > lo.y || g2,
                            v1 < hi.y || g3,
                        ],
                        across,
                        seam: [g0, g1, g2, g3],
                    }
                })
                .collect()
        };
        let whole = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let wrap_u = Seams {
            range: [[0.0, 1.0], [0.0, 1.0]],
            wrap: [true, false],
        };
        let n = 2000;
        let strips: Vec<Extent2d> = (0..n)
            .map(|i| {
                let (a, b) = (f64::from(i) / f64::from(n), f64::from(i + 1) / f64::from(n));
                Extent2d::from_bounds(0.0, a, 1.0, b)
            })
            .collect();
        let all: Vec<[[f64; 2]; 2]> = strips.iter().map(bounds_of).collect();
        let u1s = SideIndex::of(&all, |&[[_, u1], _]| u1, |&[_, v]| v);
        for &[_, v] in &all {
            let visited = u1s.candidates(1.0, v).len();
            assert!((1..=3).contains(&visited), "{v:?}: {visited}");
        }
        assert_eq!(
            leaf_sides(&strips, &whole, wrap_u),
            scan(&strips, &whole, wrap_u)
        );
        let mixed = [
            Extent2d::from_bounds(0.0, 0.0, 0.5, 0.5),
            Extent2d::from_bounds(0.5, 0.0, 1.0, 0.25),
            Extent2d::from_bounds(0.5, 0.25, 1.0, 1.0),
            Extent2d::from_bounds(0.0, 0.5, 0.5, 1.0),
            Extent2d::from_bounds(0.0, 0.5, 0.5, 1.0),
            Extent2d::from_bounds(0.25, 0.5, 0.25, 0.75),
            Extent2d::from_bounds(-0.0, 0.0, 0.5, 0.5),
            Extent2d::from_bounds(0.5, f64::NAN, 1.0, 0.5),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ];
        for wrap in [[false, false], [true, false], [false, true], [true, true]] {
            let seams = Seams {
                range: [[0.0, 1.0], [0.0, 1.0]],
                wrap,
            };
            // (by their debug forms: a NaN bound is never equal to itself)
            assert_eq!(
                format!("{:?}", leaf_sides(&mixed, &whole, seams)),
                format!("{:?}", scan(&mixed, &whole, seams)),
                "{wrap:?}"
            );
        }
    }

    /// A line tangent to the cylinder leaves boxes with no root about the contact, which
    /// the exclusion phase cuts. Its budget running out keeps what it has not decided: the
    /// pass stays finished, the phase spent exactly its budget, and the boxes with no root
    /// it kept hold every piece a phase with its whole budget kept.
    #[test]
    fn an_exclusion_out_of_budget_keeps_its_boxes_and_the_pass_finished() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (p, d) = across(1.0);
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: domain,
            tol: TOL,
        };
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let sides = LeafSides::whole_solve(&domain);
        let run =
            |budget| isolate_within(&net, &line, &domain, &interval, &sides, None, budget).unwrap();
        let no_root = |f: &Isolation| -> Vec<FloorBox> {
            f.floor
                .iter()
                .filter(|r| matches!(r.kind, FloorKind::NoRoot | FloorKind::Edge))
                .copied()
                .collect()
        };
        let whole = run(MAX_EXCLUSION_BOXES);
        assert_eq!(whole.stop, Stop::Finished);
        assert!(whole.exclusion.ran && !whole.exclusion.out_of_budget);
        assert!(whole.exclusion.boxes > 2);
        for budget in [0, 2] {
            let short = run(budget);
            assert_eq!(short.stop, Stop::Finished);
            assert!(short.exclusion.out_of_budget);
            assert_eq!(short.exclusion.boxes, budget);
            assert_eq!(short.roots, whole.roots);
            // every piece the whole phase kept lies in a box the short one kept
            let kept = no_root(&short);
            assert!(!kept.is_empty());
            for r in no_root(&whole) {
                assert!(
                    kept.iter().any(|o| within(r.u, o.u) && within(r.v, o.v)),
                    "budget {budget}: {r:?}"
                );
            }
        }
    }

    /// A periodic seam counts as a border of a box: a crossing a ten thousandth of a turn
    /// from the cylinder's seam leaves boxes with no root on the seam, and every one of them
    /// is an edge box. The cylinder's net closes exactly in u and the solve covers its whole
    /// knots' range, so the seam is a knot line of the face, a crease (module docs, "The
    /// seam"); over a solve covering part of the range it stays a boundary.
    #[test]
    fn a_seam_side_counts_as_a_border() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (u0, u1) = (domain.min().x, domain.max().x);
        let a = 1.0e-4 * std::f64::consts::TAU;
        let found = pass(
            &k,
            &s,
            Vec3::new(-2.0, det::sin(a), 0.5),
            Vec3::new(4.0, 0.0, 0.0),
            [0.0, 1.0],
            TOL,
        );
        assert_eq!(found.stop, Stop::Finished);
        let on_seam: Vec<&FloorBox> = found
            .floor
            .iter()
            .filter(|r| matches!(r.kind, FloorKind::NoRoot | FloorKind::Edge))
            .filter(|r| r.u.lo == u0 || r.u.hi == u1)
            .collect();
        assert!(!on_seam.is_empty(), "{:?}", found.floor);
        assert!(
            on_seam.iter().all(|r| r.kind == FloorKind::Edge),
            "{on_seam:?}"
        );
        // and the side on it is a crease's (the net closes, the solve is the whole range)
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let b = Scratch {
            u: Ivl::new(u0, 0.1),
            v: Ivl::new(0.4, 0.6),
        };
        let kinds = net.side_kinds(&domain, &LeafSides::whole_solve(&domain), b);
        assert_eq!(
            kinds,
            [
                SideKind::Crease,
                SideKind::Plain,
                SideKind::Plain,
                SideKind::Plain
            ]
        );
        assert_eq!(net.seams(&domain).wrap, [true, false]);
        let part = Extent2d::from_bounds(u0, 0.0, 0.5 * (u0 + u1), 1.0);
        assert_eq!(net.seams(&part).wrap, [false, false]);
        let kinds = net.side_kinds(&part, &LeafSides::whole_solve(&part), b);
        assert_eq!(
            kinds,
            [
                SideKind::Boundary,
                SideKind::Plain,
                SideKind::Plain,
                SideKind::Plain
            ]
        );
    }

    /// The passes of `doms` (leaves of the solve over the surface's whole domain) on the line
    /// `p + t d`, `t` in `[0, 1]`, the solve's drop over them, and their components.
    fn components_of(
        k: &Kernel,
        s: &Surface,
        p: Vec3,
        d: Vec3,
        tol: f64,
        doms: &[Extent2d],
    ) -> (Vec<SearchedLeaf>, Components) {
        let net = LineNet::of(k, s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(k).unwrap();
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: solve,
            tol,
        };
        let seams = net.seams(&solve);
        let sides = leaf_sides(doms, &solve, seams);
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let mut leaves: Vec<SearchedLeaf> = doms
            .iter()
            .zip(&sides)
            .map(|(dom, own)| {
                let f = isolate(&net, &line, dom, &interval, own, None).unwrap();
                SearchedLeaf {
                    domain: *dom,
                    stop: f.stop,
                    floor: Some(f.floor),
                    roots: f.roots,
                    strip: false,
                    inside: true,
                }
            })
            .collect();
        drop_fenced(&net, &line, &mut leaves, &sides, None, MAX_DROP_ENCLOSURES).unwrap();
        let c = components(&leaves, &sides, [0.0, 1.0], seams);
        (leaves, c)
    }

    /// A line half the tolerance from the cylinder at a quadrant (u = π/2, a crease of its
    /// net) misses it near t = 0.5, with no root. Split into two leaves at that quadrant,
    /// the boxes it leaves on both sides are one component across the two leaves, holding
    /// boxes left at the floor, its line parameters about 0.5, and nothing undecided
    /// around it but itself. With the second leaf not searched (as a leaf outside the face,
    /// which no strip covers), the boxes on the quadrant face it: they are edge boxes, and
    /// the component touches a stretch nothing searched.
    #[test]
    fn components_join_across_leaf_borders() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        // the net's first crease, the quarter knot at u = π/2
        let q = LineNet::of(&k, &s).unwrap().unwrap().creases[0][0];
        let (p, d) = across(1.0 + 0.5 * TOL);
        let doms = [
            Extent2d::from_bounds(0.0, 0.0, q, 1.0),
            Extent2d::from_bounds(q, 0.0, whole.max().x, 1.0),
        ];
        let (leaves, c) = components_of(&k, &s, p, d, TOL, &doms);
        assert!(leaves.iter().all(|l| l.stop == Stop::Finished));
        assert!(!c.over_budget);
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        let one = &c.list[0];
        let from: std::collections::BTreeSet<usize> =
            one.boxes.iter().map(|&i| c.boxes[i].leaf).collect();
        assert_eq!(from.len(), 2);
        assert!(one.holds.left > 0);
        assert!(one.roots.is_empty());
        assert!(one.t.lo <= 0.5 && 0.5 <= one.t.hi, "{:?}", one.t);
        assert!(!one.reaches_end);
        assert_eq!(one.touches, Touches::default());
        assert_eq!(one.contact, Contact::Undecided);
        assert_eq!(
            side_record(&leaves, &c, &[], false, [0.0, 1.0]),
            SideRecord::Undecided(vec![[one.t.lo, one.t.hi]])
        );

        let (leaves, c) = components_of(&k, &s, p, d, TOL, &doms[..1]);
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert!(c.list[0].touches.unsearched);
        let floor = leaves[0].floor.clone().unwrap();
        let mut on_quadrant = floor.iter().filter(|r| r.u.hi == q);
        assert!(on_quadrant.clone().count() > 0);
        assert!(on_quadrant.all(|r| matches!(r.kind, FloorKind::Edge | FloorKind::Left)));
        // (answer10, Q2: facing the stretch nothing searched, a trim cull, the component
        // reaches a boundary side; with both leaves searched it reaches none, and in a leaf
        // the trim crosses, not wholly inside the face, it does)
        let (_, c) = typed_of(&k, &s, p, d, TOL, &doms[..1]);
        assert!(c.list.iter().all(|x| x.at_boundary), "{:?}", c.list);
        let (mut leaves, mut c) = typed_of(&k, &s, p, d, TOL, &doms);
        assert!(!c.list[0].at_boundary, "{:?}", c.list[0]);
        leaves[0].inside = false;
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: whole,
            tol: TOL,
        };
        let sides = leaf_sides(&doms, &whole, net.seams(&whole));
        type_components(&net, &line, &leaves, &sides, &mut c, None).unwrap();
        assert!(c.list[0].at_boundary, "{:?}", c.list[0]);
    }

    /// A line tangent to the torus's crown circle at 45°, tolerance 1e-6, touches it once.
    /// The pass stops at its limit there (the fold is singular along the crown), and what it
    /// kept, the boxes it did not visit among them, is one component: in a leaf at the
    /// limit, about the contact at t = 0.5, and undecided. With a tolerance of 1e-2 the
    /// pass finishes, and the component is touching by the side function (the line stays
    /// outside the tube at both ends).
    #[test]
    fn the_crown_tangency_at_45_degrees_is_one_component() {
        let k = Kernel::default();
        let s = torus(&k);
        let c = 30.0 / 2.0_f64.sqrt();
        let along = Vec3::new(-1.0, 1.0, 0.0) * (1.0 / 2.0_f64.sqrt());
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (leaves, comps) = components_of(
            &k,
            &s,
            Vec3::new(c, c, 5.0) - 10.0 * along,
            20.0 * along,
            1.0e-6,
            &[whole],
        );
        assert_eq!(leaves[0].stop, Stop::AtLimit);
        assert_eq!(comps.list.len(), 1, "{:?}", comps.list);
        let one = &comps.list[0];
        assert!(one.touches.unfinished);
        assert!(one.holds.unvisited > 0);
        assert!(one.t.lo <= 0.5 && 0.5 <= one.t.hi, "{:?}", one.t);
        let (_, typed) = typed_of(
            &k,
            &s,
            Vec3::new(c, c, 5.0) - 10.0 * along,
            20.0 * along,
            1.0e-6,
            &[whole],
        );
        assert!(typed
            .list
            .iter()
            .all(|x| x.contact == Contact::Undecided && x.typed != Typed::Sides));
        let (leaves, typed) = typed_of(
            &k,
            &s,
            Vec3::new(c, c, 5.0) - 10.0 * along,
            20.0 * along,
            1.0e-2,
            &[whole],
        );
        assert_eq!(leaves[0].stop, Stop::Finished);
        assert_eq!(types(&typed), vec![(Contact::Touching, Typed::Sides)]);
    }

    /// A culled strip the line passes farther than the tolerance from is excluded by
    /// distance whole: the quarter of the cylinder from u = π to 3π/2 (x and y below 0) and
    /// the line across the cylinder at y = 1 + 2 tol, at least 1 from it. The strip finishes
    /// with no record, and as a searched leaf with no record it leaves the side record
    /// complete.
    #[test]
    fn a_culled_strip_excluded_by_distance_reads_as_searched() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (c1, c2) = (net.creases[0][1], net.creases[0][2]);
        let quarter = Extent2d::from_bounds(c1, 0.0, c2, 1.0);
        let (p, d) = across(1.0 + 2.0 * TOL);
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: whole,
            tol: TOL,
        };
        let found = enclose_strip(&net, &line, &quarter, None).unwrap();
        assert_eq!(found.stop, Stop::Finished);
        assert!(found.floor.is_empty(), "{:?}", found.floor);
        assert!(found.roots.is_empty());
        let leaves = [SearchedLeaf {
            strip: true,
            ..leaf_of(quarter, found.stop, Some(found.floor))
        }];
        let seams = net.seams(&whole);
        let c = components(
            &leaves,
            &leaf_sides(&[quarter], &whole, seams),
            [0.0, 1.0],
            seams,
        );
        assert!(c.list.is_empty());
        assert_eq!(
            side_record(&leaves, &c, &[], false, [0.0, 1.0]),
            SideRecord::Complete
        );
    }

    /// A culled strip whose control points all lie farther from the line than the
    /// tolerance is excluded by their hull with no enclosure (tangency-labs/solidcraft#25084:
    /// an enclosure costs a piece per pair of knot spans its box crosses, and the strips a
    /// ray's traversal culls on one large face cross most of them). The whole torus, 4 by 4
    /// spans, whose control points lie within 5 of z = 0, and a line along x at z = 6: the
    /// strip finishes with no record and no enclosure, as one excluded by its enclosure
    /// finishes with no record.
    #[test]
    fn a_strip_whose_control_points_lie_far_is_excluded_with_no_enclosure() {
        let k = Kernel::default();
        let s = torus(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let line = PassLine {
            point: Vec3::new(-40.0, 0.0, 6.0),
            vector: Vec3::new(80.0, 0.0, 0.0),
            span: [0.0, 1.0],
            solve_domain: whole,
            tol: TOL,
        };
        let found = enclose_strip(&net, &line, &whole, None).unwrap();
        assert_eq!(found.stop, Stop::Finished);
        assert!(found.floor.is_empty(), "{:?}", found.floor);
        assert_eq!(found.boxes, 0);
    }

    /// The hull of the control points that reach a box ([`LineNet::control_hull`]) holds
    /// the surface over the box, each box sampled on a grid of 9 by 9 points, every point
    /// inside, about the origin and about a point off it: on the torus, boxes on its knot
    /// lines and between them and one across all of it; and on a rational net whose corner
    /// `(−4, 0, 0)`, the least x, has weight ½ (the surface passes through it, where the hull
    /// of the homogeneous points, `(−2, 0, 0)` there, would leave it out) and whose middle row
    /// has weight 2.
    #[test]
    fn the_control_hull_holds_the_surface_over_its_box() {
        use crate::nurbs::math::CPoint;
        let k = Kernel::default();
        let rows = [
            ([-4.0, 0.0, 0.0], 0.5),
            ([1.0, 0.0, 3.0], 2.0),
            ([2.0, 0.0, 0.0], 1.0),
        ]
        .iter()
        .map(|&([x, y, z], w)| {
            (0..2)
                .map(|j| CPoint::weighted(Vec3::new(x, y + f64::from(j), z), w))
                .collect()
        })
        .collect();
        let knots = |n: usize| [vec![0.0; n], vec![1.0; n]].concat();
        let rational = Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::from_nurb(
            crate::nurbs::srf_basic::Surface::new(rows, 2, 1, knots(3), knots(2)).unwrap(),
            false,
        ));
        let at = |f: f64, a: f64, b: f64| a + f * (b - a);
        let boxes = [
            ([0.0, 1.0], [0.0, 1.0]),
            ([0.25, 0.5], [0.5, 0.75]),
            ([0.1, 0.3], [0.6, 0.95]),
            ([0.0, 0.05], [0.97, 1.0]),
        ];
        for s in [torus(&k), rational] {
            let net = LineNet::of(&k, &s).unwrap().unwrap();
            let [[u0, u1], [v0, v1]] = net.range;
            for about in [[0.0; 3], [12.0, -7.0, 3.0]] {
                for ([fu0, fu1], [fv0, fv1]) in boxes {
                    let u = Ivl::new(at(fu0, u0, u1), at(fu1, u0, u1));
                    let v = Ivl::new(at(fv0, v0, v1), at(fv1, v0, v1));
                    let hull = net.control_hull(u, v, about).unwrap();
                    for i in 0..=8_u32 {
                        for j in 0..=8_u32 {
                            let (fi, fj) = (f64::from(i) / 8.0, f64::from(j) / 8.0);
                            let (pu, pv) = (at(fi, u.lo, u.hi), at(fj, v.lo, v.hi));
                            let point = net.at(pu, pv, about).unwrap();
                            for (x, h) in point.iter().zip(&hull) {
                                assert!(
                                    h.lo <= x.mid() && x.mid() <= h.hi,
                                    "({pu}, {pv}) {point:?} {hull:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// A culled strip that runs out of its budget keeps what it left undecided with its line
    /// parameters: the quarter of the cylinder from u = 0 to π/2 (x and y above 0), whose
    /// feet on the line across the cylinder at y = 0.5 lie in t = (x + 1) / 2, [0.5, 1],
    /// with the line's own interval [−1, 2]. Stopped after three enclosures, it is at its
    /// limit, every box it kept is undecided with its line parameters, and the side record
    /// is undecided only inside the line parameters of the quarter's enclosure (about
    /// [0.5, 1], widened by the tolerance and the enclosure), not over the whole line.
    /// With its whole budget it finishes, keeping only boxes about the crossing at
    /// x = √0.75, t = (1 + √0.75) / 2.
    #[test]
    fn a_culled_strip_out_of_budget_is_undecided_over_its_boxes_only() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let quarter = Extent2d::from_bounds(0.0, 0.0, net.creases[0][0], 1.0);
        let (p, d) = across(0.5);
        let span = [-1.0, 2.0];
        let line = PassLine {
            point: p,
            vector: d,
            span,
            solve_domain: whole,
            tol: TOL,
        };
        let found = enclose_strip_within(&net, &line, &quarter, None, 3).unwrap();
        assert_eq!(found.stop, Stop::AtLimit);
        assert_eq!(found.boxes, 3);
        assert!(!found.floor.is_empty());
        assert!(found
            .floor
            .iter()
            .all(|r| r.kind == FloorKind::Culled && r.t.is_some()));
        let leaves = [SearchedLeaf {
            strip: true,
            ..leaf_of(quarter, found.stop, Some(found.floor))
        }];
        let seams = net.seams(&whole);
        let c = components(&leaves, &leaf_sides(&[quarter], &whole, seams), span, seams);
        let record = side_record(&leaves, &c, &[], false, span);
        let SideRecord::Undecided(spans) = &record else {
            panic!("{record:?}");
        };
        // (inside the line parameters of the quarter's own enclosure, which lie inside the
        // line's interval)
        let scratch = ScratchLine::of(&line, &Extent1d::from_min_max(-1.0, 2.0)).unwrap();
        let (u, v) = (Ivl::new(0.0, net.creases[0][0]), Ivl::new(0.0, 1.0));
        let (_, feet) = scratch.feet(&enclosed(&net, &scratch, u, v).unwrap().r);
        assert!(feet.lo > -1.0 && feet.hi < 2.0, "{feet:?}");
        for &[lo, hi] in spans {
            assert!(lo >= feet.lo && hi <= feet.hi, "{spans:?} {feet:?}");
        }

        let done = enclose_strip(&net, &line, &quarter, None).unwrap();
        assert_eq!(done.stop, Stop::Finished);
        assert!(!done.floor.is_empty());
        let at = (1.0 + 0.75_f64.sqrt()) / 2.0;
        for r in &done.floor {
            assert_eq!(r.kind, FloorKind::Culled, "{r:?}");
            assert!(r.t.is_some_and(|t| (t.mid() - at).abs() < 1.0e-2), "{r:?}");
        }
    }

    /// The side record: not run when no leaf's pass ran; complete with no component and
    /// every cull's strip placed; undecided over each component's line parameters, and over
    /// the whole of the line's interval with a cull whose strip could not be placed.
    #[test]
    fn the_side_record_has_three_states() {
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let leaf = |stop| leaf_of(domain, stop, Some(Vec::new()));
        let span = [0.0, 1.0];
        let none = Components::default();
        assert_eq!(
            side_record(&[leaf(Stop::NotRun)], &none, &[], true, span),
            SideRecord::NotRun
        );
        assert_eq!(
            side_record(&[leaf(Stop::Finished)], &none, &[], false, span),
            SideRecord::Complete
        );
        assert_eq!(
            side_record(&[leaf(Stop::Finished)], &none, &[], true, span),
            SideRecord::Undecided(vec![span])
        );
        assert_eq!(
            side_record(
                &[leaf(Stop::Finished)],
                &Components::over_budget(),
                &[],
                false,
                span
            ),
            SideRecord::Undecided(vec![span])
        );
        // a leaf not run among others is a component over the whole line
        let leaves = [leaf(Stop::Finished), leaf(Stop::NotRun)];
        let flat = Seams::default();
        let c = components(
            &leaves,
            &leaf_sides(&[domain, domain], &domain, flat),
            span,
            flat,
        );
        assert_eq!(c.list.len(), 1);
        assert!(c.list[0].touches.not_run);
        assert_eq!(
            side_record(&leaves, &c, &[], false, span),
            SideRecord::Undecided(vec![span])
        );
        // (a leaf whose pass stopped at its limit beside one not run: undecided too)
        let leaves = [leaf(Stop::AtLimit), leaf(Stop::NotRun)];
        let c = components(
            &leaves,
            &leaf_sides(&[domain, domain], &domain, flat),
            span,
            flat,
        );
        assert_eq!(
            side_record(&leaves, &c, &[], false, span),
            SideRecord::Undecided(vec![span])
        );

        // every solved leaf not run: not run, whatever its strips found (a strip that
        // finished with a box kept, one with none, one at its limit) and with a cull unplaced
        let strip = |stop, floor: Vec<FloorBox>| SearchedLeaf {
            strip: true,
            ..leaf_of(domain, stop, Some(floor))
        };
        let kept = vec![FloorBox {
            t: Some(Ivl::new(0.4, 0.6)),
            ..rec(FloorKind::Culled, [0.2, 0.3], [0.2, 0.3])
        }];
        let leaves = [
            leaf(Stop::NotRun),
            strip(Stop::Finished, kept.clone()),
            strip(Stop::Finished, Vec::new()),
            strip(Stop::AtLimit, kept.clone()),
        ];
        let sides = leaf_sides(&[domain; 4], &domain, flat);
        let c = components(&leaves, &sides, span, flat);
        assert!(!c.list.is_empty());
        for unplaced in [false, true] {
            assert_eq!(
                side_record(&leaves, &c, &[], unplaced, span),
                SideRecord::NotRun
            );
        }

        // no solved leaf (every leaf culled): the strips decide
        let only = |strips: &[SearchedLeaf], unplaced: bool| {
            let sides = leaf_sides(&vec![domain; strips.len()], &domain, flat);
            side_record(
                strips,
                &components(strips, &sides, span, flat),
                &[],
                unplaced,
                span,
            )
        };
        assert_eq!(
            only(&[strip(Stop::Finished, Vec::new())], false),
            SideRecord::Complete
        );
        assert_eq!(
            only(&[strip(Stop::Finished, Vec::new())], true),
            SideRecord::Undecided(vec![span])
        );
        let SideRecord::Undecided(spans) = only(&[strip(Stop::AtLimit, kept.clone())], false)
        else {
            panic!("a strip's kept box is undecided");
        };
        assert_eq!(spans, vec![[0.4, 0.6]]);
        assert_eq!(
            only(&[strip(Stop::NotRun, Vec::new())], false),
            SideRecord::NotRun
        );
        // (a strip not run beside one that ran is nothing known: undecided over the line)
        assert_eq!(
            only(
                &[
                    strip(Stop::NotRun, Vec::new()),
                    strip(Stop::Finished, Vec::new())
                ],
                false
            ),
            SideRecord::Undecided(vec![span])
        );
    }

    /// [`components_of`] with the components typed ([`type_components`]).
    fn typed_of(
        k: &Kernel,
        s: &Surface,
        p: Vec3,
        d: Vec3,
        tol: f64,
        doms: &[Extent2d],
    ) -> (Vec<SearchedLeaf>, Components) {
        let net = LineNet::of(k, s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(k).unwrap();
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: solve,
            tol,
        };
        let (leaves, mut c) = components_of(k, s, p, d, tol, doms);
        let sides = leaf_sides(doms, &solve, net.seams(&solve));
        type_components(&net, &line, &leaves, &sides, &mut c, None).unwrap();
        (leaves, c)
    }

    /// [`typed_of`] with the line's own interval `span` (and the leaves' line interval).
    fn typed_in(k: &Kernel, s: &Surface, p: Vec3, d: Vec3, tol: f64, span: [f64; 2]) -> Components {
        let net = LineNet::of(k, s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(k).unwrap();
        let line = PassLine {
            point: p,
            vector: d,
            span,
            solve_domain: solve,
            tol,
        };
        let doms = [solve];
        let seams = net.seams(&solve);
        let sides = leaf_sides(&doms, &solve, seams);
        let [s0, s1] = span;
        let interval = Extent1d::from_min_max(s0, s1);
        let mut leaves: Vec<SearchedLeaf> = doms
            .iter()
            .zip(&sides)
            .map(|(dom, own)| {
                let f = isolate(&net, &line, dom, &interval, own, None).unwrap();
                SearchedLeaf {
                    domain: *dom,
                    stop: f.stop,
                    floor: Some(f.floor),
                    roots: f.roots,
                    strip: false,
                    inside: true,
                }
            })
            .collect();
        drop_fenced(&net, &line, &mut leaves, &sides, None, MAX_DROP_ENCLOSURES).unwrap();
        let mut c = components(&leaves, &sides, span, seams);
        type_components(&net, &line, &leaves, &sides, &mut c, None).unwrap();
        c
    }

    /// A component reaching an end of the line's own interval (answer8, Q2), on the sphere of
    /// radius 5 about the origin and the secant from (−10, 1, 2) along (20, 0, 0), which
    /// crosses at `t = (10 ∓ √20) / 20` (0.27639 and 0.72361) at the cosine `√20 / 5 = 0.894`
    /// to the normal. With the interval ending `10⁻⁶` past the second crossing, the end
    /// `E` lies `2·10⁻⁵` along the line past it, about `1.8·10⁻⁵` from the sphere, more than
    /// the tolerance 10⁻⁶: the component reaching the end is a crossing by its count (its
    /// root's enclosure inside the interval, the end certified off the net). Ending `10⁻¹⁰`
    /// past it, `E` is within `2·10⁻⁹` of the sphere, and the component reaching the end is
    /// undecided.
    #[test]
    fn a_component_reaching_the_line_s_end_is_typed_with_its_end_certified() {
        let k = Kernel::default();
        let s = sphere(&k);
        let (p, d) = (Vec3::new(-10.0, 1.0, 2.0), Vec3::new(20.0, 0.0, 0.0));
        let second = (10.0 + 20.0_f64.sqrt()) / 20.0;
        let c = typed_in(&k, &s, p, d, 1.0e-6, [0.0, second + 1.0e-6]);
        let at_end: Vec<&Component> = c.list.iter().filter(|x| x.reaches_end).collect();
        assert_eq!(at_end.len(), 1, "{:?}", c.list);
        assert_eq!(
            (at_end[0].contact, at_end[0].typed),
            (Contact::Crossing, Typed::Count(1)),
            "{:?}",
            at_end[0]
        );
        let c = typed_in(&k, &s, p, d, 1.0e-6, [0.0, second + 1.0e-10]);
        let at_end: Vec<&Component> = c.list.iter().filter(|x| x.reaches_end).collect();
        assert_eq!(at_end.len(), 1, "{:?}", c.list);
        assert_eq!(
            at_end[0].typed,
            Typed::Undecided(Why::ReachesEnd),
            "{:?}",
            at_end[0]
        );
        // (its root counted: the end, not the root, leaves it undecided)
        assert_eq!(at_end[0].classes.len(), 1, "{:?}", at_end[0]);
    }

    /// The types of the components, in order.
    fn types(c: &Components) -> Vec<(Contact, Typed)> {
        c.list.iter().map(|x| (x.contact, x.typed)).collect()
    }

    /// The side function of each kind of surface of revolution vanishes on its net and has
    /// one sign on each side of it: a sphere, a cone, a cylinder and a torus placed off the
    /// origin and tilted, at points of their nets and a hundredth along the normal.
    #[test]
    fn the_side_function_vanishes_on_the_net() {
        let k = Kernel::default();
        let (o, x, y) = (
            Vec3::new(1.0, -2.0, 3.0),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let mut sphere = crate::surface::sphere::Sphere::new(
            &k,
            o,
            x,
            y,
            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
            2.5,
            crate::surface::sphere::SphereOptions::default(),
        )
        .unwrap();
        sphere.make_nurb(&k).unwrap();
        let mut cone = Cone::new_bounded(o, x, y, 1.5, 0.8, 0.0, 300.0, 2.0, false, false, false);
        cone.make_nurb(&k).unwrap();
        let mut cylinder =
            Cone::new_cylinder_bounded(o, x, y, 1.5, 0.0, 300.0, 2.0, false, false, true);
        cylinder.make_nurb(&k).unwrap();
        let mut torus = Torus::new(
            &k,
            o,
            x,
            y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            4.0,
            1.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        for s in [
            Surface::from(sphere),
            Surface::from(cone),
            Surface::from(cylinder),
            Surface::from(torus),
        ] {
            let net = LineNet::of(&k, &s).unwrap().unwrap();
            let rev = net.revolved.expect("a surface of revolution");
            let [[u0, u1], [v0, v1]] = net.range;
            for (i, j) in [(1, 1), (3, 2), (5, 4), (7, 3)] {
                let (u, v) = (
                    u0 + (u1 - u0) * f64::from(i) / 8.0,
                    v0 + (v1 - v0) * f64::from(j) / 5.0,
                );
                let on = net.at(u, v, rev.origin).unwrap();
                let f = rev.side(&on);
                assert!(f.mag() < 1.0e-12, "{s:?}: {f:?}");
                let [at, s_u, s_v] = net.over(Ivl::from(u), Ivl::from(v), rev.origin).unwrap();
                let point = v3(mids(&at)) + v3(rev.origin);
                let normal = v3(mids(&s_u)).cross(v3(mids(&s_v))).unitize_or_z();
                let off = |e: f64| {
                    let q = point + e * normal;
                    let r = q - v3(rev.origin);
                    rev.side(&[r.x, r.y, r.z].map(Ivl::from))
                };
                let (a, b) = (off(0.01), off(-0.01));
                assert!(
                    (a.lo > 0.0 && b.hi < 0.0) || (a.hi < 0.0 && b.lo > 0.0),
                    "{a:?} {b:?}"
                );
            }
        }
    }

    /// The certified bound of the net from its closed form ([`side_bounds`], [`side_eps`]):
    /// on the placed sphere, cone, cylinder and torus of the side function's test, every
    /// Bézier patch has a bound, the patches tile the net's range, and `ε` over the whole
    /// net is at the rounding of a net of size 5, widened by the interval products of its
    /// equation (the torus's of degree 4: measured 3.6e-10), below 1e-8 (a hundredth of the
    /// tolerance 1e-6 the solves read). A bound is never below a value `F` takes: against the sphere of radius
    /// `r' = r (1 + 10⁻⁶)` the net's points (on the sphere of radius `r` to rounding) have
    /// `|F| = r'² − r² ≈ 2 r² 10⁻⁶ = 1.25e-5`, so every patch's bound is at least 1.2e-5.
    #[test]
    fn the_net_is_within_a_certified_bound_of_its_closed_form() {
        let k = Kernel::default();
        let (o, x, y) = (
            Vec3::new(1.0, -2.0, 3.0),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let mut sphere = crate::surface::sphere::Sphere::new(
            &k,
            o,
            x,
            y,
            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
            2.5,
            crate::surface::sphere::SphereOptions::default(),
        )
        .unwrap();
        sphere.make_nurb(&k).unwrap();
        let mut cone = Cone::new_bounded(o, x, y, 1.5, 0.8, 0.0, 300.0, 2.0, false, false, false);
        cone.make_nurb(&k).unwrap();
        let mut cylinder =
            Cone::new_cylinder_bounded(o, x, y, 1.5, 0.0, 300.0, 2.0, false, false, true);
        cylinder.make_nurb(&k).unwrap();
        let mut torus = Torus::new(
            &k,
            o,
            x,
            y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            4.0,
            1.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        let sphere = Surface::from(sphere);
        for s in [
            sphere.clone(),
            Surface::from(cone),
            Surface::from(cylinder),
            Surface::from(torus),
        ] {
            let net = LineNet::of(&k, &s).unwrap().unwrap();
            let rev = net.revolved.expect("a surface of revolution");
            let bounds = net.side_bounds(None).unwrap();
            assert!(!bounds.is_empty(), "{s:?}");
            assert!(bounds.iter().all(|b| b.residual.is_some()), "{bounds:?}");
            let [[u0, u1], [v0, v1]] = net.range;
            let area: f64 = bounds
                .iter()
                .map(|b| (b.span[0][1] - b.span[0][0]) * (b.span[1][1] - b.span[1][0]))
                .sum();
            assert!(((u1 - u0) * (v1 - v0) - area).abs() < 1.0e-12, "{bounds:?}");
            let eps = side_eps(&net, &rev, &bounds, Ivl::new(u0, u1), Ivl::new(v0, v1)).unwrap();
            assert!(eps < 1.0e-8, "{eps}");
        }
        let net = LineNet::of(&k, &sphere).unwrap().unwrap();
        let rev = net.revolved.expect("a sphere");
        let off = Revolution::Sphere {
            centre: v3(rev.origin),
            radius: 2.5 * (1.0 + 1.0e-6),
        };
        let bounds = side_bounds(net.form.as_ref().unwrap(), &off, None).unwrap();
        assert!(!bounds.is_empty());
        for b in &bounds {
            assert!(b.residual.unwrap() >= 1.2e-5, "{b:?}");
        }
    }

    /// A net fitted to a definition is not its surface, and gets no pass: a B-spline net
    /// carrying a swept wall's definition (a screw motion, its bound above 0) is refused, and
    /// so is the evaluation copy a surface cache holds of it, which drops the definition but
    /// keeps that its net is fitted, and so is a copy or a piece of that copy, and the plane
    /// its copy with analytics recognises (the net is planar). The same net with no
    /// definition (a plain B-spline: its net is the surface), its evaluation copy and their
    /// copies keep the pass.
    #[test]
    fn a_net_fitted_to_a_definition_gets_no_pass() {
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::surface::procedural_sweep::{ProceduralSweep, ScrewMotion};
        let k = Kernel::default();
        let bare = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(5.0, 0.0, 0.0),
                Vec3::new(4.0, 1.0, 1.0),
                Vec3::new(5.0, 1.0, 1.0),
            )
            .unwrap(),
        );
        let line = crate::nurbs::b_spline_curve::BSplineCurve::create_line_segment(
            3,
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 1.0),
        )
        .unwrap();
        let motion = ScrewMotion::new(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), 1.5, None).unwrap();
        let sweep =
            ProceduralSweep::create(&line, motion, &[0.0, 0.5, 1.0], &[0.25, 0.25]).unwrap();
        assert!(sweep.bound() > 0.0);
        let mut swept = bare.clone();
        swept.set_sweep_definition(sweep);
        assert!(LineNet::of(&k, &bare).unwrap().is_some());
        assert!(LineNet::of(&k, &bare.clone_for_evaluation().unwrap())
            .unwrap()
            .is_some());
        assert!(swept.net_is_fitted());
        assert!(LineNet::of(&k, &swept).unwrap().is_none());
        let copy = swept.clone_for_evaluation().unwrap();
        assert!(copy.procedural_definition().is_none());
        assert!(copy.net_is_fitted());
        assert!(LineNet::of(&k, &copy).unwrap().is_none());
        assert!(LineNet::of(&k, &copy.clone_for_evaluation().unwrap())
            .unwrap()
            .is_none());
        // a copy (or a copy with analytics) of the evaluation copy is still a fitted net, and
        // gets no pass; a copy of the plain B-spline, or of its evaluation copy, is its net
        let (left, right) = copy.split_at(&k, 0.5, SurfParamType::U).unwrap();
        for again in [
            copy.copy(&k).unwrap(),
            copy.copy_and_add_analytics(&k).unwrap(),
            left,
            right,
        ] {
            assert!(again.net_is_fitted());
            assert!(LineNet::of(&k, &again).unwrap().is_none());
        }
        // the swept wall's net is planar: its copy with analytics is a plane, which keeps no
        // sweep, but keeps that it is made from the fitted net
        let plane = swept.copy_and_add_analytics(&k).unwrap();
        assert!(matches!(
            plane.kind(),
            crate::surface::surface::SurfaceKind::Plane(_)
        ));
        assert!(plane.procedural_definition().is_none());
        assert!(plane.net_is_fitted());
        assert!(LineNet::of(&k, &plane).unwrap().is_none());
        for plain in [
            bare.copy(&k).unwrap(),
            bare.clone_for_evaluation().unwrap().copy(&k).unwrap(),
        ] {
            assert!(!plain.net_is_fitted());
            assert!(LineNet::of(&k, &plain).unwrap().is_some());
        }
    }

    /// The side bounds poll the solve's cancel token before each Bézier patch: a token
    /// already cancelled stops them with the cancel (never an empty list, which reads as no
    /// bound), a fuel budget that runs out between patches stops them with its own error,
    /// and a token that only counts sees one poll a patch and changes no bound.
    #[test]
    fn the_side_bounds_stop_at_a_cancel() {
        let k = Kernel::default();
        let mut torus = Torus::new(
            &k,
            Vec3::new(1.0, -2.0, 3.0),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            4.0,
            1.0,
            TorusOptions::default(),
        )
        .unwrap();
        torus.make_nurb(&k).unwrap();
        let net = LineNet::of(&k, &Surface::from(torus)).unwrap().unwrap();
        let plain = net.side_bounds(None).unwrap();
        assert!(plain.len() > 1, "{plain:?}");
        let counting = CancelToken::after_polls(u64::MAX);
        let counted = net.side_bounds(Some(&counting)).unwrap();
        assert_eq!(counted, plain);
        assert_eq!(counting.polls(), Some(plain.len() as u64));
        let cancelled = CancelToken::new();
        cancelled.cancel();
        let r = net.side_bounds(Some(&cancelled));
        assert!(
            matches!(r, Err(crate::SolidError::Cancelled { .. })),
            "{r:?}"
        );
        let fuel = CancelToken::with_fuel(1);
        let r = net.side_bounds(Some(&fuel));
        assert!(
            matches!(r, Err(crate::SolidError::OutOfFuel { .. })),
            "{r:?}"
        );
    }

    /// A line tangent to the sphere touches it: one component of boxes left at the floor,
    /// typed by the side function at its ends (both outside the sphere). Missing it within
    /// the tolerance is touching too. A secant crosses it twice: two components, each a
    /// count of one certified root. A line along the axis through both poles meets the
    /// sphere at each pole: two components, each turning about the whole axis, undecided:
    /// the net closes exactly in u and the solve covers its whole range, so the solve wraps
    /// there, and each one's boxes cover the whole turn, which no lift less than a turn
    /// wide holds (module docs, "The seam"; no chart of the net over it is certified either:
    /// a pole row lies on the hull's edge, where the line passes).
    #[test]
    fn a_sphere_is_touched_by_a_tangent_and_crossed_by_a_secant_and_through_its_poles() {
        let k = Kernel::default();
        let s = sphere(&k);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let tol = 1.0e-6;
        for gap in [0.0, 0.5 * tol] {
            let p = Vec3::new(-10.0, 3.0 * (1.0 + gap / 5.0), 4.0 * (1.0 + gap / 5.0));
            let (_, c) = typed_of(&k, &s, p, Vec3::new(20.0, 0.0, 0.0), tol, &[whole]);
            assert_eq!(
                types(&c),
                vec![(Contact::Touching, Typed::Sides)],
                "gap {gap}"
            );
        }
        let (_, c) = typed_of(
            &k,
            &s,
            Vec3::new(-10.0, 1.0, 2.0),
            Vec3::new(20.0, 0.0, 0.0),
            tol,
            &[whole],
        );
        assert_eq!(
            types(&c),
            vec![(Contact::Crossing, Typed::Count(1)); 2],
            "{:?}",
            c.list
        );
        let (_, c) = typed_of(
            &k,
            &s,
            Vec3::new(0.0, 0.0, -10.0),
            Vec3::new(0.0, 0.0, 20.0),
            tol,
            &[whole],
        );
        assert_eq!(c.list.len(), 2, "{:?}", c.list);
        assert!(
            c.list
                .iter()
                .all(|x| x.contact == Contact::Undecided
                    && x.typed == Typed::Undecided(Why::WholeTurn)),
            "{:?}",
            c.list
        );
    }

    /// The cylinder: a tangent line and lines missing it within the tolerance touch it (the
    /// side function, the radius past the cylinder's, positive at both ends); a shallow
    /// secant at upstream's step 10 is one component of two certified roots, touching as a
    /// whole (its two crossings cancel); a line through the axis just above the rim passes
    /// within the tolerance of the rim beyond the surface, undecided (its edge boxes have a
    /// side on the surface's boundary, or the side function's zeros between its ends lie past
    /// the rim).
    #[test]
    fn a_cylinder_is_touched_by_a_tangent_and_a_near_miss() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        for step in [0, 1, 10] {
            let (p, d) = across(1.0 + f64::from(step) * STEP);
            let (_, c) = typed_of(&k, &s, p, d, TOL, &[whole]);
            assert_eq!(
                types(&c),
                vec![(Contact::Touching, Typed::Sides)],
                "step {step}: {:?}",
                c.list
            );
            // (a tangent inside the face reaches no boundary side)
            assert!(!c.list[0].at_boundary, "step {step}: {:?}", c.list);
        }
        let (p, d) = across(1.0 - STEP);
        let (_, c) = typed_of(&k, &s, p, d, TOL, &[whole]);
        assert_eq!(c.list.len(), 1, "{:?}", types(&c));
        assert_eq!(c.list[0].contact, Contact::Touching, "{:?}", types(&c));
        assert_eq!(c.list[0].classes.len(), 2, "{:?}", types(&c));
        for h in [0.5, 0.9] {
            let (_, c) = typed_of(
                &k,
                &s,
                Vec3::new(-2.0, 0.0, 1.0 + h * TOL),
                Vec3::new(4.0, 0.0, 0.0),
                TOL,
                &[whole],
            );
            assert!(!c.list.is_empty());
            assert!(
                c.list.iter().all(|x| x.contact == Contact::Undecided),
                "{:?}",
                types(&c)
            );
            // (each reaches the rim, the surface's boundary: another ray's case, answer10 Q2)
            assert!(c.list.iter().all(|x| x.at_boundary), "{:?}", c.list);
        }
    }

    /// A B-spline surface of degrees `(p, q)` from its control points (rows along u) on
    /// clamped knots over `[0, 1]` with no interior knot.
    fn bezier(rows: Vec<Vec<[f64; 3]>>, p: usize, q: usize) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let knots = |d: usize| {
            let mut k = vec![0.0; d + 1];
            k.extend(vec![1.0; d + 1]);
            k
        };
        let net = rows
            .into_iter()
            .map(|r| {
                r.into_iter()
                    .map(|[x, y, z]| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        Surface::from(BSplineSurface::from_nurb(
            NlSurface::new(net, p, q, knots(p), knots(q)).unwrap(),
            false,
        ))
    }

    /// The foot rule (module docs, "Typing"), on a B-spline dome `z = (1 − x²)(1 − y²)` over
    /// `[−1, 1]²` (biquadratic: the only control height not 0 is the middle one, 4, since
    /// `1 − x² = 2 B₁(u)` with `x = 2u − 1`), peak `(0, 0, 1)` at `(u, v) = (½, ½)`: the line
    /// `z = 1` along x touches it there, and so does the line half the tolerance above (each
    /// end above the dome, `S_u × S_v` upward: both feet's sides positive), touching by the
    /// foot. The line along the dome's edge `y = −1, z = 0` lies in its boundary curve: its
    /// feet sit on the patch's border, where no foot box lies strictly inside the patch, so it
    /// is undecided (the edge counterexample of answer8: a branch leaving the domain), at a
    /// stretch at the floor whose Newton steps toward the foot leave the knots' range. On a
    /// fold, `S(u, v) = (4u(1 − u), v, u)` (the profile `x = 4z(1 − z)` turns back at
    /// `x = 1, z = ½`), the line along z through the tip touches it from outside (`S_u × S_v
    /// = (−1, 0, 4 − 8u)`, `L − S` along +x at both ends: both sides negative), touching by
    /// the foot.
    #[test]
    fn the_foot_rule_types_b_spline_tangencies() {
        let k = Kernel::default();
        let tol = 1.0e-6;
        let z = |i: usize, j: usize| if i == 1 && j == 1 { 4.0 } else { 0.0 };
        #[allow(clippy::cast_precision_loss)]
        let dome = bezier(
            (0..3)
                .map(|i| {
                    (0..3)
                        .map(|j| [i as f64 - 1.0, j as f64 - 1.0, z(i, j)])
                        .collect()
                })
                .collect(),
            2,
            2,
        );
        let whole = dome.natural_uv_domain_with_nurb(&k).unwrap();
        for gap in [0.0, 0.5 * tol] {
            let (_, c) = typed_of(
                &k,
                &dome,
                Vec3::new(-2.0, 0.0, 1.0 + gap),
                Vec3::new(4.0, 0.0, 0.0),
                tol,
                &[whole],
            );
            assert_eq!(
                types(&c),
                vec![(Contact::Touching, Typed::Foot)],
                "gap {gap}: {:?}",
                c.list
            );
        }
        let (_, c) = typed_of(
            &k,
            &dome,
            Vec3::new(-2.0, -1.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            tol,
            &[whole],
        );
        assert!(!c.list.is_empty());
        assert!(
            c.list.iter().all(|x| x.typed
                == Typed::Undecided(Why::FootNotShown(FootWhy::Floor(Stretch::NewtonOff)))),
            "{:?}",
            types(&c)
        );
        let fold = bezier(
            vec![
                vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                vec![[2.0, 0.0, 0.5], [2.0, 1.0, 0.5]],
                vec![[0.0, 0.0, 1.0], [0.0, 1.0, 1.0]],
            ],
            2,
            1,
        );
        let whole = fold.natural_uv_domain_with_nurb(&k).unwrap();
        let (_, c) = typed_of(
            &k,
            &fold,
            Vec3::new(1.0, 0.5, -1.0),
            Vec3::new(0.0, 0.0, 3.0),
            tol,
            &[whole],
        );
        assert_eq!(
            types(&c),
            vec![(Contact::Touching, Typed::Foot)],
            "{:?}",
            c.list
        );
    }

    /// A line along a cone's axis through its apex: the component about the apex is
    /// undecided (the profile ends there), whatever the side function says.
    #[test]
    fn a_line_through_a_cone_s_apex_is_undecided() {
        let k = Kernel::default();
        // (radius 1 at height 0, shrinking to its apex at height 1)
        let mut c = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            1.0,
            0.0,
            0.0,
            360.0,
            1.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (_, comps) = typed_of(
            &k,
            &s,
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(0.0, 0.0, -4.0),
            1.0e-5,
            &[whole],
        );
        assert!(!comps.list.is_empty());
        let near_apex = comps
            .list
            .iter()
            .filter(|x| x.t.lo <= 0.25 && 0.25 <= x.t.hi)
            .collect::<Vec<_>>();
        assert_eq!(near_apex.len(), 1, "{:?}", types(&comps));
        assert_eq!(near_apex[0].contact, Contact::Undecided);
    }

    /// Which closed intervals meet another (the side test's second condition): touching
    /// ends meet, a NaN end meets everything, and the order given does not matter.
    #[test]
    fn overlapping_line_parameters_are_told_by_a_sweep() {
        let i = |a: f64, b: f64| Ivl::new(a, b);
        assert_eq!(
            overlapped(&[i(2.0, 3.0), i(0.0, 1.0), i(3.0, 4.0), i(5.0, 6.0)]),
            vec![true, false, true, false]
        );
        assert_eq!(
            overlapped(&[i(0.0, 10.0), i(5.0, 6.0), i(11.0, 12.0)]),
            vec![true, true, false]
        );
        assert_eq!(
            overlapped(&[i(0.0, 1.0), Ivl::new(f64::NAN, 1.0), i(5.0, 6.0)]),
            vec![true, true, true]
        );
        assert_eq!(overlapped(&[i(0.0, 1.0)]), vec![false]);
    }

    /// A hull is covered by the searched leaves and strips when every cell of their grid
    /// inside it lies in one: two leaves meeting along a side cover the hull across them;
    /// with a hole (a trim cull) inside it, a leaf missing at its corner, or a gap between
    /// two leaves one ulp wide, it is not.
    #[test]
    fn a_hull_is_covered_only_by_searched_domains() {
        let leaf = |a: f64, b: f64, c: f64, d: f64| {
            leaf_of(
                Extent2d::from_bounds(a, c, b, d),
                Stop::Finished,
                Some(Vec::new()),
            )
        };
        let (u, v) = (Ivl::new(0.2, 0.8), Ivl::new(0.1, 0.9));
        let two = [leaf(0.0, 0.5, 0.0, 1.0), leaf(0.5, 1.0, 0.0, 1.0)];
        assert!(covered_by_leaves(u, v, &two));
        let holed = [
            leaf(0.0, 0.5, 0.0, 1.0),
            leaf(0.5, 1.0, 0.0, 0.4),
            leaf(0.5, 1.0, 0.6, 1.0),
        ];
        assert!(!covered_by_leaves(u, v, &holed));
        let corner = [leaf(0.0, 0.5, 0.0, 1.0), leaf(0.5, 1.0, 0.0, 0.85)];
        assert!(!covered_by_leaves(u, v, &corner));
        // a gap one ulp wide between two leaves is not covered: the open strip between 1
        // and the next double was not searched, though the gap's middle rounds to 1, which
        // the first leaf holds; the same leaves meeting at 1 cover the hull
        let (u, v) = (Ivl::new(0.0, 2.0), Ivl::new(0.0, 1.0));
        let gap = [
            leaf(0.0, 1.0, 0.0, 1.0),
            leaf(1.0_f64.next_up(), 2.0, 0.0, 1.0),
        ];
        assert_eq!(0.5 * (1.0 + 1.0_f64.next_up()), 1.0);
        assert!(!covered_by_leaves(u, v, &gap));
        let met = [leaf(0.0, 1.0, 0.0, 1.0), leaf(1.0, 2.0, 0.0, 1.0)];
        assert!(covered_by_leaves(u, v, &met));
    }

    /// A net of `rows` (each a row of homogeneous points `(x w, y w, z w, w)` along v, the
    /// rows along u) on clamped knots of degrees `rows − 1` and `points − 1`, no interior knot.
    fn net_of(rows: &[Vec<[f64; 4]>]) -> Nurbs {
        let (nu, nv) = (rows.len(), rows[0].len());
        let knots = |n: usize| {
            let mut k = vec![0.0; n];
            k.extend(vec![1.0; n]);
            k
        };
        Nurbs {
            p: nu - 1,
            q: nv - 1,
            nu,
            nv,
            u: knots(nu),
            v: knots(nv),
            pw: rows.iter().flatten().flatten().copied().collect(),
        }
    }

    /// The exact closure test reads the two edge rows as one homogeneous row up to one
    /// common factor (answer10, defect 1), and a product that underflows to 0 is not exact
    /// (defect 2). Rows `(0, 0, 0)`, `(1, 1, 0)`, `(2, 0, 0)` of weights 1, 1, 1 and 1, 2, 1
    /// are one Cartesian point at each place, but the edges they make are two curves: at
    /// v = ½ the first is `(1, ½, 0)` (`(0 + 2·1 + 2)/4`, `(0 + 2·1 + 0)/4`) and the second
    /// `(1, ⅔, 0)` (`(0 + 2·2 + 2)/6`, `(0 + 2·2 + 0)/6`): no closure. The second row
    /// scaled by λ = 2 as a homogeneous row (not bitwise equal) is one curve: closure. One
    /// row is compared with itself: no closure. With `a_x = 5·10⁻³²⁴` (the least subnormal)
    /// against `b_x = 0` and `b_w = 0.4`, `a_x b_w` rounds to 0 with its error, while the
    /// exact product is not 0: no closure; with `a_x = 0` the rows are one up to λ = 0.4.
    #[test]
    fn the_net_closes_only_on_one_homogeneous_row_up_to_a_factor() {
        let h = |[x, y, z]: [f64; 3], w: f64| [x * w, y * w, z * w, w];
        let (p0, p1, p2) = ([0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]);
        let first = vec![h(p0, 1.0), h(p1, 1.0), h(p2, 1.0)];
        let weighted = vec![h(p0, 1.0), h(p1, 2.0), h(p2, 1.0)];
        assert!(!closes_exactly(
            &net_of(&[first.clone(), weighted.clone()]),
            true
        ));
        // (the same rows read in v: across each row the first and last points differ)
        assert!(!closes_exactly(
            &net_of(&[first.clone(), weighted.clone()]),
            false
        ));
        let scaled: Vec<[f64; 4]> = weighted.iter().map(|p| p.map(|c| 2.0 * c)).collect();
        assert!(closes_exactly(&net_of(&[weighted.clone(), scaled]), true));
        assert!(closes_exactly(
            &net_of(&[first.clone(), first.clone()]),
            true
        ));
        assert!(!closes_exactly(&net_of(std::slice::from_ref(&first)), true));
        // (a start knot of multiplicity the degree plus two: the first row's basis function
        // vanishes, the edge there is the second row, and no closure is shown on the first)
        let mut extra = net_of(&[first.clone(), weighted.clone(), first.clone()]);
        extra.u = vec![0.0, 0.0, 0.0, 1.0, 1.0];
        extra.p = 1;
        assert!(!closes_exactly(&extra, true));
        let mut clamped = extra.clone();
        clamped.u = vec![0.0, 0.0, 0.5, 1.0, 1.0];
        assert!(closes_exactly(&clamped, true));
        let tiny = 5.0e-324;
        let under = |ax: f64| {
            net_of(&[
                vec![[ax, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]],
                vec![[0.0, 0.0, 0.0, 0.4], [0.4, 0.0, 0.0, 0.4]],
            ])
        };
        assert_eq!(tiny * 0.4, 0.0);
        assert!(!closes_exactly(&under(tiny), true));
        assert!(closes_exactly(&under(0.0), true));
        assert!(!equal_products(tiny, 0.4, 0.0, 1.0));
        assert!(equal_products(0.0, 0.4, 0.0, 1.0));
        assert!(equal_products(-0.0, 0.4, 0.0, 1.0));
        assert!(!equal_products(f64::NAN, 1.0, f64::NAN, 1.0));
        assert!(!equal_products(f64::INFINITY, 1.0, f64::INFINITY, 1.0));
    }

    /// [`typed_in`] on the net `net` (not rebuilt from a surface) over the solve `solve`,
    /// one leaf, the line's interval `[0, 1]`.
    fn typed_net(net: &LineNet, solve: Extent2d, p: Vec3, d: Vec3, tol: f64) -> Components {
        typed_net_leaves(net, solve, p, d, tol).1
    }

    /// [`typed_net`] with its leaves.
    fn typed_net_leaves(
        net: &LineNet,
        solve: Extent2d,
        p: Vec3,
        d: Vec3,
        tol: f64,
    ) -> (Vec<SearchedLeaf>, Components) {
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: solve,
            tol,
        };
        let seams = net.seams(&solve);
        let sides = leaf_sides(&[solve], &solve, seams);
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let f = isolate(net, &line, &solve, &interval, &sides[0], None).unwrap();
        let mut leaves = vec![SearchedLeaf {
            domain: solve,
            stop: f.stop,
            floor: Some(f.floor),
            roots: f.roots,
            strip: false,
            inside: true,
        }];
        drop_fenced(net, &line, &mut leaves, &sides, None, MAX_DROP_ENCLOSURES).unwrap();
        let mut c = components(&leaves, &sides, [0.0, 1.0], seams);
        type_components(net, &line, &leaves, &sides, &mut c, None).unwrap();
        (leaves, c)
    }

    /// Whether a component is joined across a seam.
    fn glued(c: &Component) -> bool {
        c.hull.iter().any(|h| h.then.is_some())
    }

    /// The sphere of radius 5 about the origin with its placement's x axis `x` and y axis
    /// `y` (its seam, u = 0, toward `x`).
    fn sphere_on(k: &Kernel, x: Vec3, y: Vec3) -> Surface {
        let mut s = crate::surface::sphere::Sphere::new(
            k,
            Vec3::ZERO,
            x,
            y,
            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
            5.0,
            crate::surface::sphere::SphereOptions::default(),
        )
        .unwrap();
        s.make_nurb(k).unwrap();
        Surface::from(s)
    }

    /// The seam join (answer10, Q1) needs exact closure. The line along x at `y = tol / 2`,
    /// `z = 1` leaves the sphere of radius 5 at `x = √(24 − y²)`, a root `y / x ≈ 10⁻⁷`
    /// radians past its seam (u = 0, toward +x); the sphere's other end, below the seam, lies
    /// within the tolerance of the line too, so boxes on both ends of the knots' range hold
    /// that exit: joined across the seam (the net closes bitwise there, and the solve is the
    /// whole range), one component counting one root, a crossing. Moved by one ulp (one
    /// coordinate of an interior control point of the last row, or one weight with its
    /// coordinates unchanged: a point 10⁻¹⁵ off), the net does not close, nothing joins, and
    /// the line is typed as the closed net is without a wrap (its closure ignored). A solve
    /// over part of the knots' range does not wrap either.
    #[test]
    fn the_seam_joins_only_where_the_net_closes_exactly() {
        let k = Kernel::default();
        let s = sphere(&k);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let tol = 1.0e-6;
        let (p, d) = (Vec3::new(-10.0, 0.5 * tol, 1.0), Vec3::new(20.0, 0.0, 0.0));
        assert_eq!(net.closes, [true, false]);
        assert_eq!(net.seams(&whole).wrap, [true, false]);
        let c = typed_net(&net, whole, p, d, tol);
        let exit: Vec<&Component> = c.list.iter().filter(|x| x.t.lo > 0.5).collect();
        assert_eq!(exit.len(), 1, "{:?}", c.list);
        assert!(glued(exit[0]), "{:?}", exit[0]);
        assert_eq!(
            (exit[0].contact, exit[0].typed),
            (Contact::Crossing, Typed::Count(1)),
            "{:?}",
            exit[0]
        );
        // the closed net with its closure ignored: the solve without a wrap
        let unwrapped = LineNet {
            closes: [false, false],
            ..net.clone()
        };
        let before = typed_net(&unwrapped, whole, p, d, tol);
        assert!(before.list.iter().all(|x| !glued(x)));
        let (last, mid) = (net.net.nu - 1, net.net.nv / 2);
        let at = (last * net.net.nv + mid) * 4;
        for slot in [at, at + 3] {
            let mut moved = net.clone();
            moved.net.pw[slot] = moved.net.pw[slot].next_up();
            moved.closes = [
                closes_exactly(&moved.net, true),
                closes_exactly(&moved.net, false),
            ];
            assert_eq!(moved.closes, [false, false], "slot {slot}");
            assert_eq!(moved.seams(&whole).wrap, [false, false]);
            let c = typed_net(&moved, whole, p, d, tol);
            assert!(c.list.iter().all(|x| !glued(x)), "slot {slot}");
            assert_eq!(types(&c), types(&before), "slot {slot}");
        }
        let (lo, hi) = (whole.min(), whole.max());
        let part = Extent2d::from_bounds(lo.x, lo.y, 0.5 * (lo.x + hi.x), hi.y);
        assert_eq!(net.seams(&part).wrap, [false, false]);
    }

    /// The type of a line does not depend on where the seam lies (answer10, Q1): the sphere
    /// of radius 5 with its seam toward +x, and the same sphere with its seam toward +y (its
    /// placement turned a quarter about z, a net that closes bitwise too). The line of
    /// [`the_seam_joins_only_where_the_net_closes_exactly`] crosses both at its exit, by
    /// one counted root; a line tangent at `(4, 0, 3)` across the seam's meridian (along y,
    /// and half the tolerance off it) touches both, by the side function: joined across the
    /// seam on the first, its hull is the two pieces glued there and its chart's edges both
    /// pieces' edges.
    #[test]
    fn a_line_is_typed_alike_with_the_seam_on_it_or_turned_away() {
        let k = Kernel::default();
        let tol = 1.0e-6;
        let on = sphere_on(&k, Vec3::X, Vec3::Y);
        let away = sphere_on(&k, Vec3::Y, Vec3::new(-1.0, 0.0, 0.0));
        for s in [&on, &away] {
            assert_eq!(LineNet::of(&k, s).unwrap().unwrap().closes, [true, false]);
        }
        let typed = |s: &Surface, p: Vec3, d: Vec3| {
            let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
            typed_of(&k, s, p, d, tol, &[whole]).1
        };
        let (p, d) = (Vec3::new(-10.0, 0.5 * tol, 1.0), Vec3::new(20.0, 0.0, 0.0));
        let exit = |c: &Components| {
            let e: Vec<(Contact, Typed)> = c
                .list
                .iter()
                .filter(|x| x.t.lo > 0.5)
                .map(|x| (x.contact, x.typed))
                .collect();
            e
        };
        let (a, b) = (typed(&on, p, d), typed(&away, p, d));
        assert_eq!(
            exit(&a),
            vec![(Contact::Crossing, Typed::Count(1))],
            "{:?}",
            a.list
        );
        assert_eq!(exit(&a), exit(&b), "{:?}", b.list);
        for gap in [0.0, 0.5 * tol] {
            let q = Vec3::new(4.0, 0.0, 3.0) * (1.0 + gap / 5.0);
            let (p, d) = (q - Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.0, 20.0, 0.0));
            let (a, b) = (typed(&on, p, d), typed(&away, p, d));
            assert_eq!(
                types(&a),
                vec![(Contact::Touching, Typed::Sides)],
                "gap {gap}: {:?}",
                a.list
            );
            assert!(glued(&a.list[0]), "gap {gap}: {:?}", a.list[0]);
            assert_eq!(types(&a), types(&b), "gap {gap}: {:?}", b.list);
        }
    }

    /// A line crossing the cylinder exactly on its seam's meridian (along x at y = 0, its
    /// seam toward +x) is never counted twice (answer10, Q1, condition 6): no root on the
    /// seam itself is certified from either end (Krawczyk's operator must lie strictly in a
    /// box on the knots' range), so the boxes about it are left at the floor on both ends,
    /// one component joined across the seam, a crossing by the side function (the radius
    /// past the cylinder's changes sign along the line); a root whose enclosure reached the
    /// seam would leave it undecided. Before the join, the two ends were two components
    /// whose line parameters overlap, each undecided. The crossing at `x = −1` is one root,
    /// inside the range.
    #[test]
    fn a_crossing_on_the_seam_is_never_counted_twice() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (_, c) = typed_of(
            &k,
            &s,
            Vec3::new(-2.0, 0.0, 0.5),
            Vec3::new(4.0, 0.0, 0.0),
            1.0e-5,
            &[whole],
        );
        assert!(
            c.list.iter().all(|x| x.typed != Typed::Count(2)),
            "{:?}",
            types(&c)
        );
        let seam: Vec<&Component> = c.list.iter().filter(|x| x.t.lo > 0.5).collect();
        assert_eq!(seam.len(), 1, "{:?}", c.list);
        assert_eq!(
            (seam[0].contact, seam[0].typed),
            (Contact::Crossing, Typed::Sides),
            "{:?}",
            seam[0]
        );
        assert!(glued(seam[0]), "{:?}", seam[0]);
        let far: Vec<&Component> = c.list.iter().filter(|x| x.t.hi < 0.5).collect();
        assert_eq!(far.len(), 1, "{:?}", c.list);
        assert_eq!(far[0].typed, Typed::Count(1), "{:?}", far[0]);
    }

    /// A closed quadratic B-spline ring about z through the control points `points` (the
    /// first and the last one point, the seam), z from 0 to 1 along v, on the knots `0, 0,
    /// 0, 0.1, 0.5, 0.7, 1, 1, 1`: its first and last rows are one, so it closes exactly, and
    /// its end spans differ (0.1 and 0.3), so `S_u` jumps at the seam whatever its
    /// directions there.
    fn ring_of(points: [[f64; 2]; 6]) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let net = points
            .iter()
            .map(|&[x, y]| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 1.0, NOW)])
            .collect();
        Surface::from(BSplineSurface::from_nurb(
            NlSurface::new(
                net,
                2,
                1,
                vec![0.0, 0.0, 0.0, 0.1, 0.5, 0.7, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            false,
        ))
    }

    /// The ring of [`ring_of`] through `(1, 0)`, `(1, 1)`, `(−1, 1)`, `(−1, −1)`, `(1, −1)`,
    /// `(1, 0)`: its seam at `(1, 0)`, `u = 0`, which it leaves along +y at the low end (`y
    /// ≈ 20 u`, `S_u = 2 (P₁ − P₀) / 0.1 = (0, 20)`) and reaches from −y at the high end
    /// (`S_u = 2 (P₅ − P₄) / 0.3 = (0, 6.7)`): one direction, two lengths, so `G¹` and not
    /// `C¹`. Every point has `x ≤ 1`, equal only on the seam (each end span's hull touches
    /// `x = 1` along its end edge only).
    fn crease_ring() -> Surface {
        ring_of([
            [1.0, 0.0],
            [1.0, 1.0],
            [-1.0, 1.0],
            [-1.0, -1.0],
            [1.0, -1.0],
            [1.0, 0.0],
        ])
    }

    /// The ring of [`ring_of`] through `(1, 0)`, `(2, −½)`, `(3, −3)`, `(−1, −3)`, `(1,
    /// −1)`, `(1, 0)`: it reaches its seam `(1, 0)` from −y as [`crease_ring`] does (`S_u =
    /// (0, 6.7)`, `x ≤ 1` on its last span, equal at the seam only) and leaves it back and
    /// outward, along `(1, −½)` (`S_u = 2 (P₁ − P₀) / 0.1 = (20, −10)`): a fold. With `S_v =
    /// (0, 0, 1)`, `S_u × S_v` is `(−10, −20, 0)` on the low end and `(6.7, 0, 0)` on the
    /// high end, their product −67 negative: more than a quarter turn apart (117°). It
    /// stays in `x > 1` from the seam down to below `y = −1`, so a line along y at `x ≤ 1`
    /// over `y` from −1 to 1 meets only its last span.
    fn fold_ring() -> Surface {
        ring_of([
            [1.0, 0.0],
            [2.0, -0.5],
            [3.0, -3.0],
            [-1.0, -3.0],
            [1.0, -1.0],
            [1.0, 0.0],
        ])
    }

    /// A seam the net is not proved `C¹` across is crossed by the foot along a frame, not by
    /// the closest-point foot (answer10, Q1, condition 3; answer12, Q2), on [`crease_ring`]
    /// and the line along y at `x = 1 + tol / 2`, `z = ½`: it passes the seam within the
    /// tolerance, and the component is joined there. Its closest-point foot box would
    /// straddle the seam, which that rule refuses (a crease); the foot along a frame needs
    /// `S` continuous only, which the exact closure gives, with the hull of both ends'
    /// `S_u` (`(0, 20)` and `(0, 6.7)`: a contraction of a half). Every point of the ring
    /// has `x ≤ 1` and the line lies at `x > 1`: it does not cross, so both its ends lie on
    /// one side, touching. (Before answer12's rule: undecided at the crease.)
    #[test]
    fn a_seam_not_proved_c1_is_crossed_by_the_foot_along_a_frame() {
        let k = Kernel::default();
        let s = crease_ring();
        let line = LineNet::of(&k, &s).unwrap().unwrap();
        assert_eq!(line.closes, [true, false]);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let tol = 1.0e-6;
        let (_, c) = typed_of(
            &k,
            &s,
            Vec3::new(1.0 + 0.5 * tol, -1.0, 0.5),
            Vec3::new(0.0, 2.0, 0.0),
            tol,
            &[whole],
        );
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert!(glued(&c.list[0]), "{:?}", c.list[0]);
        assert_eq!(
            (c.list[0].contact, c.list[0].typed),
            (Contact::Touching, Typed::FrameFoot),
            "{:?}",
            c.list[0]
        );
        // (the seam is a crease, no boundary)
        assert!(!c.list[0].at_boundary, "{:?}", c.list[0]);
    }

    /// Newton's steps toward the closest-point foot that leave the knots' range are told by
    /// where they leave it (answer12, Q1), on the ring of [`crease_ring`] and the line along y
    /// at `x = 1 + tol / 2`. From `(u, v) = (0.005, ½)` (the low end, `y ≈ 0.1`) toward the
    /// foot of the line's point at `y = −0.05` (`t = 0.475`), which lies across the seam on
    /// the high end, the first step asks for `u ≈ −0.003` (to first order `0.005 − 0.15 / 20`,
    /// the curvature term making it a little longer): off the low end of
    /// u alone, v unmoved (the point's height ½ is the start's). The solve over the whole
    /// range wraps in u, so the steps stopped at the seam a foot box would straddle: a
    /// crease. The same steps in a solve over half the range in u (no wrap: its border there
    /// is a boundary) leave past a border: `NewtonOff`, as before. So do steps past the high
    /// end of v, which never wraps here (the ring is open along z): toward a point at height
    /// `1.5`, with u leaving too (`y = −0.05`) or not (`y = 0.1`, `t = 0.55`). A foot on the
    /// range is found (`y = 0.1` at height ½).
    #[test]
    fn newton_leaving_only_past_a_wrapped_end_stops_at_a_crease() {
        let k = Kernel::default();
        let s = crease_ring();
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (whole.min(), whole.max());
        let part = Extent2d::from_bounds(lo.x, lo.y, 0.5 * (lo.x + hi.x), hi.y);
        assert_eq!(net.seams(&whole).wrap, [true, false]);
        assert_eq!(net.seams(&part).wrap, [false, false]);
        let tol = 1.0e-6;
        let scratch = |solve: Extent2d, z: f64| {
            ScratchLine::of(
                &PassLine {
                    point: Vec3::new(1.0 + 0.5 * tol, -1.0, z),
                    vector: Vec3::new(0.0, 2.0, 0.0),
                    span: [0.0, 1.0],
                    solve_domain: solve,
                    tol,
                },
                &Extent1d::from_min_max(0.0, 1.0),
            )
            .unwrap()
        };
        let start = [0.005, 0.5];
        let foot =
            |solve: Extent2d, z: f64, t: f64| newton_foot(&net, &scratch(solve, z), t, start);
        assert_eq!(foot(whole, 0.5, 0.475), Err(Stretch::Crease));
        assert_eq!(foot(part, 0.5, 0.475), Err(Stretch::NewtonOff));
        assert_eq!(foot(whole, 1.5, 0.475), Err(Stretch::NewtonOff));
        assert_eq!(foot(whole, 1.5, 0.55), Err(Stretch::NewtonOff));
        let [u, v] = foot(whole, 0.5, 0.55).unwrap();
        assert!(u > 0.0 && u < 0.1 && (v - 0.5).abs() < 1.0e-9, "{u} {v}");
    }

    /// A crossing beside a seam the net is not proved `C¹` across (answer11, the 8 + 2
    /// points; answer12, Q2). The invariant: the solution point at each certified root is
    /// never typed as another contact than a crossing, and where it is undecided its
    /// component is undecided at that crease (`FootNotShown(Floor(Crease))`).
    ///
    /// On [`crease_ring`] (seam at `(1, 0)`, `x ≤ 1` with equality on the seam only), lines a
    /// hair to one side of the seam's meridian (along −x at `y = ε`, `|ε|` from a quarter of
    /// the tolerance to twice it) and along it (along y at `x = 1 − δ`, two shallow
    /// crossings, one on each end, beside the line's tangency at the seam, `δ` from a quarter
    /// of the tolerance to 64 times it). Where the line passes within the tolerance of the
    /// seam the two ends join into one component; with boxes left at the floor there (`δ`
    /// up to the tolerance) the closest-point foot box would straddle the seam, and the foot
    /// along a frame types it: touching (the line is outside the ring, `x > ` the ring's,
    /// before its first crossing and after its second, so its ends lie on one side), each
    /// root's point a crossing. No root's point is undecided on this ring any more (before
    /// answer12's rule the three closest lines along the meridian were undecided at the
    /// crease, and the test asked for one such case here).
    ///
    /// The case that must stay undecided is a fold at the seam ([`fold_ring`]): the two
    /// ends' normals are more than a quarter turn apart, so `(e₁ × e₂) · (S_u × S_v)` has
    /// opposite signs on the two ends whichever end's box gives the frame, the Jacobian of
    /// the foot along it holds a singular matrix over any box across the seam, and
    /// Krawczyk's operator cannot lie inside it. The lines along y at `x = 1 − δ`, `δ` a
    /// quarter of the tolerance, a half and the whole, cross the ring's last span once,
    /// shallowly, beside the seam, within the tolerance of it: one component joined there
    /// with boxes left at the floor, undecided at the crease by the closest-point foot and
    /// by its contraction along the frame, its roots' points undecided. At least one such
    /// point is required, so the test reads the case the invariant is about.
    #[test]
    fn a_crossing_beside_a_crease_seam_is_a_crossing_or_undecided_at_the_crease() {
        let k = Kernel::default();
        let tol = 1.0e-6;
        let at_the_crease = Typed::Undecided(Why::FootNotShown(FootWhy::Floor(Stretch::Crease)));
        // the points at the certified roots of each line: how many are undecided, and
        // the components typed by the foot along a frame
        let sweep = |s: &Surface, lines: &[(Vec3, Vec3)], folded: bool| {
            let line_net = LineNet::of(&k, s).unwrap().unwrap();
            let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
            let (mut undecided, mut by_frame) = (0, 0);
            for &(p, d) in lines {
                let line = PassLine {
                    point: p,
                    vector: d,
                    span: [0.0, 1.0],
                    solve_domain: whole,
                    tol,
                };
                let (_, c) = typed_of(&k, s, p, d, tol, &[whole]);
                for comp in &c.list {
                    by_frame += usize::from(comp.typed == Typed::FrameFoot);
                    for root in &comp.roots {
                        let [u, v, t] = root.point;
                        let at = [SolutionAt::Point([t, u, v])];
                        let (typed, _) = type_solutions(&line_net, &line, &c, &at, false);
                        match typed[0].map(|x| x.0) {
                            Some(Contact::Crossing) => {}
                            Some(Contact::Undecided) => {
                                undecided += 1;
                                assert_eq!(comp.typed, at_the_crease, "{p:?}: {comp:?}");
                                // (and there only through the fold: no contraction)
                                assert!(folded, "{p:?}: {comp:?}");
                                assert_eq!(
                                    comp.frame_why,
                                    Some(Why::FootNotShown(FootWhy::Floor(Stretch::NoContraction))),
                                    "{p:?}: {comp:?}"
                                );
                            }
                            other => panic!("{p:?}: {other:?}, {comp:?}"),
                        }
                    }
                }
            }
            (undecided, by_frame)
        };
        // across the seam's meridian a hair to one side (along −x at y = ε), and along it
        // (along y at x = 1 − δ: two shallow crossings, one on each end, beside the tangency
        // at the seam)
        let along = |f: f64| {
            (
                Vec3::new(1.0 - f * tol, -1.0, 0.5),
                Vec3::new(0.0, 2.0, 0.0),
            )
        };
        let mut lines: Vec<(Vec3, Vec3)> = [-2.0, -0.5, -0.25, 0.25, 0.5, 2.0]
            .map(|f| (Vec3::new(2.0, f * tol, 0.5), Vec3::new(-2.0, 0.0, 0.0)))
            .to_vec();
        lines.extend([0.25, 0.5, 1.0, 2.0, 4.0, 16.0, 64.0].map(along));
        let (undecided, by_frame) = sweep(&crease_ring(), &lines, false);
        assert_eq!(undecided, 0);
        // (the three closest lines along the meridian)
        assert_eq!(by_frame, 3);
        let (undecided, by_frame) = sweep(&fold_ring(), &[0.25, 0.5, 1.0].map(along), true);
        // (the case the invariant is about occurs in the sweep)
        assert!(undecided > 0);
        assert_eq!(by_frame, 0);
    }

    /// A component around the whole turn holding boxes left at the floor stays undecided
    /// (answer10, Q1, condition 7; answer11, Q3: its sides and foot read a lift): a
    /// cylinder of radius `4·10⁻⁴` and height `2·10⁻³` about z lies within the tolerance
    /// `10⁻³` of the line along z through it all round, so its boxes cover the whole knots'
    /// range in u, which the solve wraps: no lift of the component is a rectangle less than
    /// a turn wide.
    #[test]
    fn a_component_around_the_whole_turn_is_undecided() {
        let k = Kernel::default();
        let mut c = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            4.0e-4,
            0.0,
            360.0,
            2.0e-3,
            false,
            false,
            true,
        );
        c.make_nurb(&k).unwrap();
        let s = Surface::from(c);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (_, c) = typed_of(
            &k,
            &s,
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(0.0, 0.0, 3.0),
            TOL,
            &[whole],
        );
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert!(c.list[0].whole_turn, "{:?}", c.list[0]);
        assert_eq!(
            (c.list[0].contact, c.list[0].typed),
            (Contact::Undecided, Typed::Undecided(Why::WholeTurn)),
            "{:?}",
            c.list[0]
        );
    }

    /// A component around the whole turn whose boxes are all regular is typed by its count
    /// (answer11, Q3): the count reads no lift (every box regular, a root unique in its native
    /// box and off the seam, the end certificate and the placing box by box), so a whole turn
    /// does not refuse it. On records over the unit cylinder's net: two boxes with no root
    /// covering the whole turn in u, one band in v, their line parameters overlapping, are one
    /// component covering the whole range, a count of no root, touching (before, undecided
    /// by its whole turn); with a box left at the floor among them it stays undecided by its
    /// whole turn (the side chart and the foot chain read a lift).
    #[test]
    fn a_whole_turn_of_regular_boxes_is_typed_by_its_count() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let [[u0, u1], [v0, v1]] = net.range;
        let (um, vm) = (0.5 * (u0 + u1), 0.5 * (v0 + v1));
        let h = 1.0e-3 * (v1 - v0);
        let line = PassLine {
            point: Vec3::new(-2.0, 0.0, 0.5),
            vector: Vec3::new(4.0, 0.0, 0.0),
            span: [0.0, 1.0],
            solve_domain: whole,
            tol: 1.0e-2,
        };
        let seams = net.seams(&whole);
        let sides = leaf_sides(&[whole], &whole, seams);
        let typed = |second: FloorKind| {
            let at = |kind: FloorKind, [a, b]: [f64; 2]| FloorBox {
                t: Some(Ivl::new(0.4, 0.6)),
                ..rec(kind, [a, b], [vm - h, vm + h])
            };
            let floor = vec![at(FloorKind::NoRoot, [u0, um]), at(second, [um, u1])];
            let leaves = [leaf_of(whole, Stop::Finished, Some(floor))];
            let mut c = components(&leaves, &sides, [0.0, 1.0], seams);
            type_components(&net, &line, &leaves, &sides, &mut c, None).unwrap();
            c
        };
        let c = typed(FloorKind::NoRoot);
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert!(c.list[0].whole_turn, "{:?}", c.list[0]);
        assert_eq!(
            (c.list[0].contact, c.list[0].typed),
            (Contact::Touching, Typed::Count(0)),
            "{:?}",
            c.list[0]
        );
        let c = typed(FloorKind::Left);
        assert!(c.list[0].whole_turn, "{:?}", c.list[0]);
        assert_eq!(
            (c.list[0].contact, c.list[0].typed),
            (Contact::Undecided, Typed::Undecided(Why::WholeTurn)),
            "{:?}",
            c.list[0]
        );
    }

    /// The join across a seam on records alone (module docs, "The seam"), one leaf over the
    /// whole range `[0, 1]²`: two boxes on opposite ends of u whose v stretches meet and
    /// whose line parameters overlap are one component, its hull in u the piece at the high
    /// end glued to the one at the low end; with their line parameters apart, or no wrap,
    /// two components. Boxes whose stretches cover the whole range are a whole turn (two
    /// meeting at ½, or one box over the range, joined to itself across the seam). At a
    /// corner of a solve wrapping in both directions, boxes on opposite corners meet across
    /// both seams and are glued in both.
    #[test]
    fn boxes_on_opposite_ends_join_across_a_seam() {
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let at = |u: [f64; 2], v: [f64; 2], t: [f64; 2]| FloorBox {
            t: Some(Ivl::new(t[0], t[1])),
            ..rec(FloorKind::Left, u, v)
        };
        let seams = |wu: bool, wv: bool| Seams {
            range: [[0.0, 1.0], [0.0, 1.0]],
            wrap: [wu, wv],
        };
        let run = |floor: Vec<FloorBox>, s: Seams| {
            let leaves = [leaf_of(dom, Stop::Finished, Some(floor))];
            components(&leaves, &leaf_sides(&[dom], &dom, s), [0.0, 1.0], s)
        };
        let (a, b) = (
            at([0.9, 1.0], [0.4, 0.5], [0.2, 0.3]),
            at([0.0, 0.1], [0.45, 0.55], [0.25, 0.35]),
        );
        let c = run(vec![a, b], seams(true, false));
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert_eq!(
            c.list[0].hull[0],
            Span {
                first: Ivl::new(0.9, 1.0),
                then: Some(Ivl::new(0.0, 0.1)),
            }
        );
        assert_eq!(c.list[0].hull[1], Span::native(Ivl::new(0.4, 0.55)));
        assert!(!c.list[0].whole_turn);
        assert_eq!(run(vec![a, b], seams(false, false)).list.len(), 2);
        let apart = at([0.0, 0.1], [0.45, 0.55], [0.5, 0.6]);
        assert_eq!(run(vec![a, apart], seams(true, false)).list.len(), 2);
        let halves = vec![
            at([0.5, 1.0], [0.4, 0.5], [0.2, 0.3]),
            at([0.0, 0.5], [0.4, 0.5], [0.2, 0.3]),
        ];
        let c = run(halves, seams(true, false));
        assert_eq!(c.list.len(), 1);
        assert!(c.list[0].whole_turn, "{:?}", c.list[0]);
        let c = run(
            vec![at([0.0, 1.0], [0.4, 0.5], [0.2, 0.3])],
            seams(true, false),
        );
        assert!(c.list[0].whole_turn, "{:?}", c.list[0]);
        let corner = vec![
            at([0.9, 1.0], [0.9, 1.0], [0.2, 0.3]),
            at([0.0, 0.1], [0.0, 0.1], [0.2, 0.3]),
        ];
        assert_eq!(run(corner.clone(), seams(true, false)).list.len(), 2);
        let c = run(corner, seams(true, true));
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert!(
            c.list[0].hull.iter().all(|h| h.then.is_some()),
            "{:?}",
            c.list[0]
        );
        assert!(!c.list[0].whole_turn);
    }

    /// The test of the seam pair (answer11, Q1): over every component the solutions
    /// stand for, the crossings among the points placed in it, a linked pair counted once,
    /// add up to its parity mod 2.
    fn points_add_up(
        net: &LineNet,
        line: &PassLine,
        comps: &Components,
        at: &[SolutionAt],
        (typed, stood): (&[Option<Typing>], &[bool]),
    ) -> bool {
        let holds = |[qu, qv]: [Ivl; 2], u: f64, v: f64| {
            qu.lo <= u && u <= qu.hi && qv.lo <= v && v <= qv.hi
        };
        comps.list.iter().enumerate().all(|(c, comp)| {
            if !stood.get(c).copied().unwrap_or(false) {
                return true;
            }
            let mut links: Vec<ContactId> = Vec::new();
            let mut crossings = 0_usize;
            for (a, t) in at.iter().zip(typed) {
                let SolutionAt::Point(p) = *a else {
                    continue;
                };
                let mine = match place(net, line, comps, p, holds) {
                    Placing::Carrier { comp: pc, .. } | Placing::Other { comp: pc } => pc == c,
                    Placing::Undecided => false,
                };
                match t {
                    Some((Contact::Crossing, _, link)) if mine => match link {
                        Some(l) if links.contains(l) => {}
                        Some(l) => {
                            links.push(*l);
                            crossings += 1;
                        }
                        None => crossings += 1,
                    },
                    _ => {}
                }
            }
            crossings % 2 == usize::from(comp.contact == Contact::Crossing)
        })
    }

    /// A crossing on the seam reported on both ends of the range is one contact (answer11,
    /// Q1): the line along x at y = 0, z = ½ crosses the unit cylinder (seam toward +x)
    /// exactly on its seam's meridian at `t = ¾`, one component joined across the seam, a
    /// crossing by its sides with no certified root. The two points `(¾, u₀, v)` and
    /// `(¾, u₁, v)` (the same point of the net, on the two ends) are one seam location: both
    /// crossings, linked, and the component stood for; answer11's sum over the component counts
    /// the pair once. Without the pair rule they were two other points of an odd rest,
    /// undecided.
    #[test]
    fn a_seam_crossing_reported_on_both_ends_is_one_contact() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let (p, d, tol) = (Vec3::new(-2.0, 0.0, 0.5), Vec3::new(4.0, 0.0, 0.0), 1.0e-5);
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: whole,
            tol,
        };
        let (_, c) = typed_of(&k, &s, p, d, tol, &[whole]);
        let seam = c.list.iter().position(|x| x.t.lo > 0.5).unwrap();
        assert_eq!(
            (c.list[seam].contact, c.list[seam].typed),
            (Contact::Crossing, Typed::Sides)
        );
        assert!(glued(&c.list[seam]) && c.list[seam].classes.is_empty());
        let [[u0, u1], [v0, v1]] = net.range;
        let vm = 0.5 * (v0 + v1);
        let at = [
            SolutionAt::Point([0.75, u0, vm]),
            SolutionAt::Point([0.75, u1, vm]),
        ];
        let (typed, stood) = type_solutions(&net, &line, &c, &at, false);
        let link = typed[0].and_then(|(_, _, l)| l);
        assert!(link.is_some(), "{typed:?}");
        assert_eq!(typed[0], Some((Contact::Crossing, None, link)));
        assert_eq!(typed[1], Some((Contact::Crossing, None, link)));
        assert!(stood[seam]);
        assert!(points_add_up(&net, &line, &c, &at, (&typed, &stood)));
    }

    /// A scene of [`seam_records`]: the surface, the line's point and vector, and the solve's
    /// domain (`None` for the whole).
    type SeamScene<'a> = (&'a Surface, Vec3, Vec3, Option<Extent2d>);

    /// The unit cylinder and the line along x at y = 0, z = ½ through its seam point
    /// `(1, 0, ½)` at `t = ¾`, over the solve `solve`.
    fn cylinder_seam(s: &Surface, solve: Option<Extent2d>) -> SeamScene<'_> {
        (
            s,
            Vec3::new(-2.0, 0.0, 0.5),
            Vec3::new(4.0, 0.0, 0.0),
            solve,
        )
    }

    /// The records of a seam pair (answer11, Q1) on the net of the scene's surface, its line
    /// through a seam point at `t = ¾` (tolerance 10⁻²): boxes `(u, v, t)` of one leaf over
    /// the solve's domain, joined into components, the one holding `t = ¾` typed a crossing
    /// by its sides with no root (`inside` its leaves), and the solutions `at` typed.
    fn seam_records(
        (s, point, vector, solve): SeamScene<'_>,
        boxes: &[([f64; 2], [f64; 2], [f64; 2])],
        at: &[[f64; 3]],
        edit: impl Fn(&mut Components),
    ) -> (Components, Vec<Option<Typing>>, Vec<bool>, bool) {
        let k = Kernel::default();
        let whole = solve.unwrap_or_else(|| s.natural_uv_domain_with_nurb(&k).unwrap());
        let net = LineNet::of(&k, s).unwrap().unwrap();
        let line = PassLine {
            point,
            vector,
            span: [0.0, 1.0],
            solve_domain: whole,
            tol: 1.0e-2,
        };
        let floor = boxes
            .iter()
            .map(|&(u, v, [t0, t1])| FloorBox {
                t: Some(Ivl::new(t0, t1)),
                ..rec(FloorKind::Left, u, v)
            })
            .collect();
        let seams = net.seams(&whole);
        let leaves = [leaf_of(whole, Stop::Finished, Some(floor))];
        let mut c = components(
            &leaves,
            &leaf_sides(&[whole], &whole, seams),
            [0.0, 1.0],
            seams,
        );
        for x in &mut c.list {
            if x.t.lo <= 0.75 && 0.75 <= x.t.hi {
                x.contact = Contact::Crossing;
                x.typed = Typed::Sides;
            }
        }
        edit(&mut c);
        let at: Vec<SolutionAt> = at.iter().map(|&p| SolutionAt::Point(p)).collect();
        let (typed, stood) = type_solutions(&net, &line, &c, &at, false);
        let adds = points_add_up(&net, &line, &c, &at, (&typed, &stood));
        (c, typed, stood, adds)
    }

    /// Each condition of the seam pair (answer11, Q1) failing on its own leaves the two
    /// points unlinked (undecided; or, with one not placed, the other the single point of the
    /// rest; or, each in a root's unique box, two carriers): on the cylinder's records of [`seam_records`], with `A` a box on the low
    /// end of u and `B` one on the high end, joined across the seam, `p` in `A` and `q` in
    /// `B` at the seam point (both linked crossings, the case that passes, and two touching
    /// for an even rest). Failing: a third other point; `A` and `B` joined only through a
    /// third box (`A`'s stretch along the seam apart from `B`'s, `C` on the high end meeting
    /// both); `p`'s line parameter outside the meet of `A`'s and `B`'s, or its coordinate
    /// along the seam outside the meet of their stretches (for an odd rest and for an even
    /// one: two unlinked points are never both touching); `q`'s gap at or above the
    /// tolerance (not placed: `p` alone carries the rest, unlinked); the component in leaves
    /// not all inside the face; certified roots in unique boxes about `p` and `q` (each a
    /// carrier, no pair); and the component not joined across the seam. At a corner of the
    /// torus (both directions wrap), boxes on opposite corners meet across both seams: the
    /// two points at the corner are linked, a point inside its corner box is not.
    #[test]
    fn a_seam_pair_needs_every_condition() {
        let k = Kernel::default();
        let cyl = cylinder(&k);
        let net = LineNet::of(&k, &cyl).unwrap().unwrap();
        let cyl_records = |boxes: &[([f64; 2], [f64; 2], [f64; 2])],
                           at: &[[f64; 3]],
                           edit: &dyn Fn(&mut Components)| {
            seam_records(cylinder_seam(&cyl, None), boxes, at, edit)
        };
        let [[u0, u1], [v0, v1]] = net.range;
        let vm = 0.5 * (v0 + v1);
        let h = 1.0e-3 * (u1 - u0).min(v1 - v0);
        let a = ([u0, u0 + h], [vm - h, vm + h], [0.749, 0.7505]);
        let b = ([u1 - h, u1], [vm - h, vm + h], [0.7495, 0.751]);
        let (p, q) = ([0.75, u0, vm], [0.75, u1, vm]);
        let linked =
            |typed: &[Option<Typing>]| typed.iter().any(|t| t.is_some_and(|x| x.2.is_some()));
        // passes
        let (c, typed, stood, adds) = cyl_records(&[a, b], &[p, q], &|_| {});
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        let l = typed[0].and_then(|x| x.2);
        assert!(l.is_some() && typed[1].and_then(|x| x.2) == l, "{typed:?}");
        assert!(typed
            .iter()
            .all(|t| t.is_some_and(|x| x.0 == Contact::Crossing)));
        assert!(stood[0] && adds);
        // an even rest: both touching, still one location
        let (_, typed, stood, adds) = cyl_records(&[a, b], &[p, q], &|c| {
            c.list[0].contact = Contact::Touching;
        });
        assert!(typed
            .iter()
            .all(|t| t.is_some_and(|x| x.0 == Contact::Touching)));
        assert!(linked(&typed) && stood[0] && adds);
        let undecided = |typed: &[Option<Typing>], stood: &[bool]| {
            typed
                .iter()
                .all(|t| *t == Some((Contact::Undecided, None, None)))
                && !stood[0]
        };
        // three other points
        let third = [0.75, u0 + 0.5 * h, vm];
        let (_, typed, stood, _) = cyl_records(&[a, b], &[p, q, third], &|_| {});
        assert!(undecided(&typed, &stood), "{typed:?}");
        // joined only through the rest of the component: A's stretch along the seam apart
        // from B's, C on the high end meeting A across the seam and B natively
        let a_up = ([u0, u0 + h], [vm + 2.0 * h, vm + 3.0 * h], a.2);
        let b_down = ([u1 - h, u1], [vm - h, vm], b.2);
        let c_mid = ([u1 - h, u1], [vm, vm + 3.0 * h], b.2);
        let p_up = [0.75, u0, vm + 2.5 * h];
        let q_down = [0.75, u1, vm - 0.5 * h];
        let (c, typed, stood, _) = cyl_records(&[a_up, b_down, c_mid], &[p_up, q_down], &|_| {});
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert!(undecided(&typed, &stood), "{typed:?}");
        // p's line parameter outside the meet of A's and B's (0.7492 < 0.7495), gap 0.0032
        let (_, typed, stood, _) = cyl_records(&[a, b], &[[0.7492, u0, vm], q], &|_| {});
        assert!(undecided(&typed, &stood), "{typed:?}");
        // p along the seam outside the meet of the two stretches
        let b_high = ([u1 - h, u1], [vm, vm + 2.0 * h], b.2);
        let (_, typed, stood, _) =
            cyl_records(&[a, b_high], &[[0.75, u0, vm - 0.5 * h], q], &|_| {});
        assert!(undecided(&typed, &stood), "{typed:?}");
        // the same two unlinked points of an even rest: two crossings and two touching
        // points are both even, so neither is touching, and the component is not stood for
        let (_, typed, stood, _) =
            cyl_records(&[a, b_high], &[[0.75, u0, vm - 0.5 * h], q], &|c| {
                c.list[0].contact = Contact::Touching;
            });
        assert!(undecided(&typed, &stood), "{typed:?}");
        // q's gap above the tolerance: not placed, p alone carries the odd rest, unlinked
        let wide = ([u1 - h, u1], [vm - h, vm + h], [0.7495, 0.77]);
        let (_, typed, stood, adds) = cyl_records(&[a, wide], &[p, [0.76, u1, vm]], &|_| {});
        assert_eq!(typed[0], Some((Contact::Crossing, None, None)), "{typed:?}");
        assert_eq!(
            typed[1],
            Some((Contact::Undecided, None, None)),
            "{typed:?}"
        );
        assert!(stood[0] && adds);
        // the component in leaves not all inside the face (it may straddle its border)
        let (_, typed, stood, _) = cyl_records(&[a, b], &[p, q], &|c| c.list[0].inside = false);
        assert!(undecided(&typed, &stood), "{typed:?}");
        // certified roots about the seam: each point a root's carrier, no pair
        let (_, typed, stood, adds) = cyl_records(&[a, b], &[p, q], &|c| {
            c.list[0].contact = Contact::Touching;
            c.list[0].classes = vec![
                vec![[Ivl::new(u0, u0 + h), Ivl::new(vm - h, vm + h)]],
                vec![[Ivl::new(u1 - h, u1), Ivl::new(vm - h, vm + h)]],
            ];
        });
        assert!(typed
            .iter()
            .all(|t| t.is_some_and(|x| x.0 == Contact::Crossing && x.1.is_some())));
        assert!(!linked(&typed) && stood[0] && adds);
        // the component not joined across the seam (its hull one native piece)
        let (_, typed, stood, _) = cyl_records(&[a, b], &[p, q], &|c| {
            c.list[0].hull[0] = Span::native(c.list[0].u);
        });
        assert!(undecided(&typed, &stood), "{typed:?}");
        // at a corner of the torus (both directions wrap): boxes on opposite corners meet
        // across both seams, and the two points at the corner are one location; a point
        // inside its corner box, on neither seam line, is not
        let tor = torus(&k);
        let tn = LineNet::of(&k, &tor).unwrap().unwrap();
        assert_eq!(tn.closes, [true, true]);
        let [[a0, a1], [b0, b1]] = tn.range;
        // (a turn of 2π·10⁻⁵ moves a point 0.0022 at the torus's outer radius 35: placed)
        let g = 1.0e-5 * (a1 - a0).min(b1 - b0);
        let corner = (
            &tor,
            Vec3::new(38.0, 0.0, 0.0),
            Vec3::new(-4.0, 0.0, 0.0),
            None,
        );
        let low = ([a0, a0 + g], [b0, b0 + g], [0.749, 0.7505]);
        let high = ([a1 - g, a1], [b1 - g, b1], [0.7495, 0.751]);
        let (c, typed, stood, adds) = seam_records(
            corner,
            &[low, high],
            &[[0.75, a0, b0], [0.75, a1, b1]],
            |_| {},
        );
        assert_eq!(c.list.len(), 1, "{:?}", c.list);
        assert!(
            c.list[0].hull.iter().all(|h| h.then.is_some()),
            "{:?}",
            c.list[0]
        );
        assert!(typed
            .iter()
            .all(|t| t.is_some_and(|x| x.0 == Contact::Crossing)));
        assert!(linked(&typed) && stood[0] && adds, "{typed:?}");
        let inner = [0.75, a1 - 0.5 * g, b1 - 0.5 * g];
        let (_, typed, stood, _) =
            seam_records(corner, &[low, high], &[[0.75, a0, b0], inner], |_| {});
        assert!(undecided(&typed, &stood), "{typed:?}");
    }

    /// A patch of degrees (2, 1) with a crease along `u = ½` (a double knot there; with
    /// `broken`, a triple one and the crease's control row twice: the same surface, stored
    /// as two patches the net is not continuous across by its knots): a profile in the xz
    /// plane swept along y from 0 to 1. For `u ≤ ½` the dome `z = −0.2 x²` over `x` from −1
    /// to 0 (control points `(−1, −0.2)`, `(−½, 0)`, `(0, 0)`), horizontal at the ridge `x
    /// = z = 0`; for `u ≥ ½`, with `τ = (cos b, −sin b)` the direction turned down by the
    /// bend `b` and `ν = (sin b, cos b)` its normal, the parabola `ξ τ + ½ ξ² ν` over `ξ`
    /// from 0 to 1 (control points `0`, `½ τ`, `τ + ½ ν`; `ξ = 2u − 1`), leaving the ridge
    /// along `τ`. `S_u × S_v` is `(0, 0, 2)` on the dome's side of the ridge and `2 ν` on
    /// the other: `b` apart.
    fn creased(bend: f64, broken: bool) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let (sin, cos) = det::sin_cos(bend.to_radians());
        let mut profile = vec![[-1.0, -0.2], [-0.5, 0.0], [0.0, 0.0]];
        let mut knots = vec![0.0, 0.0, 0.0, 0.5, 0.5];
        if broken {
            profile.push([0.0, 0.0]);
            knots.push(0.5);
        }
        profile.push([0.5 * cos, -0.5 * sin]);
        profile.push([cos + 0.5 * sin, -sin + 0.5 * cos]);
        knots.extend([1.0, 1.0, 1.0]);
        let net = profile
            .iter()
            .map(|&[x, z]| vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 1.0, z, NOW)])
            .collect();
        Surface::from(BSplineSurface::from_nurb(
            NlSurface::new(net, 2, 1, knots, vec![0.0, 0.0, 1.0, 1.0]).unwrap(),
            false,
        ))
    }

    /// The lines of the crease tests on [`creased`] with the bend `bend`, each through or
    /// over the ridge point `(0, ½, 0)` (`u = v = ½`) at `t = ½`, of length 2: along `τ −
    /// 10⁻³ ν` and along `τ + ⅛ tol ν` through it (each starts at the ridge point less its
    /// direction, and its direction doubled is its vector, so the stored line passes through
    /// the ridge point exactly), and along x half the tolerance above it.
    fn crease_lines(bend: f64, tol: f64) -> [(Vec3, Vec3); 3] {
        let (sin, cos) = det::sin_cos(bend.to_radians());
        let (along, out) = (Vec3::new(cos, 0.0, -sin), Vec3::new(sin, 0.0, cos));
        let ridge = Vec3::new(0.0, 0.5, 0.0);
        let through = |d: Vec3| (ridge - d, d * 2.0);
        [
            through(along - out * 1.0e-3),
            through(along + out * (0.125 * tol)),
            (Vec3::new(-1.0, 0.5, 0.5 * tol), Vec3::new(2.0, 0.0, 0.0)),
        ]
    }

    /// The leaves of the crease tests: the patch's domain cut at `u` = 0.4375, ½, 0.5625 and
    /// `v` = 0.4375, 0.5625, so that the leaves about the ridge point `(½, ½)` are small
    /// (each leaf's pass and exclusion phase have their own budgets).
    fn crease_leaves() -> Vec<Extent2d> {
        let (us, vs) = ([0.0, 0.4375, 0.5, 0.5625, 1.0], [0.0, 0.4375, 0.5625, 1.0]);
        us.windows(2)
            .flat_map(|u| {
                vs.windows(2)
                    .map(move |v| Extent2d::from_bounds(u[0], v[0], u[1], v[1]))
            })
            .collect()
    }

    /// The foot along a frame across an interior crease with a real angle (answer12, Q2):
    /// [`creased`] bent by 30°, crossed by grazing lines whose boxes are left at the floor,
    /// so no count decides them, and whose closest-point foot box would cross the crease
    /// (refused: the second partials are read there). With `τ` the direction the far side
    /// leaves the ridge along and `ν` its normal:
    ///
    /// - through the ridge point along `τ − 10⁻³ ν`: before the ridge the line rises at 30°
    ///   and more over the dome (`z ≤ 0` there, the line at `z > 0`); past it, at `ξ` along
    ///   `τ`, it lies `10⁻³ ξ + ½ ξ²` below the far side. One crossing, exactly on the crease
    ///   curve, at a milliradian to the far side: a crossing;
    /// - through the ridge point along `τ + ⅛ tol ν`: past the ridge it lies `⅛ tol ξ − ½
    ///   ξ²` above the far side, so it touches the ridge and crosses the far side once at
    ///   `ξ = ¼ tol`: `2.5·10⁻⁷` in model units from the crease along the surface (`u = ½ +
    ///   1.25·10⁻⁷`), at an angle of `1.25·10⁻⁷`, where the box left at the floor that holds
    ///   the crossing has its side on the crease (the boxes there are `2.4·10⁻⁷` wide in
    ///   u). One crossing: a crossing;
    /// - along x at half the tolerance above the ridge, on the convex side: the dome and
    ///   the far side both fall away below `z = 0`. No crossing, a near miss within half the
    ///   tolerance: touching.
    ///
    /// Each is one component, typed by the foot along a frame.
    #[test]
    fn the_foot_along_a_frame_types_contacts_at_a_crease() {
        let k = Kernel::default();
        let tol = 1.0e-6;
        let s = creased(30.0, false);
        let want = [Contact::Crossing, Contact::Crossing, Contact::Touching];
        for (i, ((p, d), contact)) in crease_lines(30.0, tol).into_iter().zip(want).enumerate() {
            let (_, c) = typed_of(&k, &s, p, d, tol, &crease_leaves());
            assert_eq!(
                types(&c),
                vec![(contact, Typed::FrameFoot)],
                "line {i}: {:?}",
                c.list
            );
            assert!(c.list[0].holds.left > 0, "line {i}: {:?}", c.list[0]);
            // (it holds boxes on both sides of the crease)
            assert!(c.list[0].u.lo < 0.5 && c.list[0].u.hi > 0.5, "line {i}");
            if i == 1 {
                // the box left at the floor holding the crossing meets the crease
                let at = 0.5 + 0.125 * tol;
                assert!(
                    c.boxes
                        .iter()
                        .any(|b| b.part == Part::Floor(FloorKind::Left)
                            && b.u.lo == 0.5
                            && b.u.hi > at
                            && b.v.lo <= 0.5
                            && b.v.hi >= 0.5),
                    "{:?}",
                    c.list
                );
            }
        }
    }

    /// A crease that folds the surface over relative to the frame stays undecided (answer12,
    /// Q2, condition 3): [`creased`] bent by 150°, so that `S_u × S_v` on the two sides of
    /// the ridge, `(0, 0, 2)` and `2 ν = (1, 0, −√3)`, are 150° apart, and `(e₁ × e₂) ·
    /// (S_u × S_v)`, the determinant of the Jacobian of the foot along the frame, has
    /// opposite signs on the two sides whichever side's box gives the frame (read here from
    /// each component's own frame). Its enclosure
    /// over a box across the crease holds a singular matrix, so the contraction is not below
    /// 1 and no box is certified: every component of the three lines of
    /// [`the_foot_along_a_frame_types_contacts_at_a_crease`] (the same directions about this
    /// bend's `τ` and `ν`) is undecided, by the closest-point foot at a stretch at the floor
    /// and by the foot along a frame at its contraction, never typed.
    #[test]
    fn a_crease_folding_the_surface_over_the_frame_is_undecided() {
        let k = Kernel::default();
        let tol = 1.0e-6;
        let s = creased(150.0, false);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        // the frame's determinant on the two sides, for the frame of either side's normal
        let normal = |u: f64| {
            let [_, s_u, s_v] = net.over(Ivl::from(u), Ivl::from(0.5), [0.0; 3]).unwrap();
            mids(&cross_i(&s_u, &s_v))
        };
        let (near, far) = (normal(0.25), normal(0.75));
        let along: f64 = near.iter().zip(&far).map(|(a, b)| a * b).sum();
        assert!(along < 0.0, "{near:?} {far:?}");
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        for (i, (p, d)) in crease_lines(150.0, tol).into_iter().enumerate() {
            let (_, c) = typed_of(&k, &s, p, d, tol, &crease_leaves());
            assert!(!c.list.is_empty(), "line {i}");
            let scratch = ScratchLine::of(
                &PassLine {
                    point: p,
                    vector: d,
                    span: [0.0, 1.0],
                    solve_domain: whole,
                    tol,
                },
                &Extent1d::from_min_max(0.0, 1.0),
            )
            .unwrap();
            for x in &c.list {
                // the component's own frame: `(e₁ × e₂) · (S_u × S_v)` on the two sides
                let boxes: Vec<PlacedBox> = x.boxes.iter().map(|&b| c.boxes[b]).collect();
                let frame = Frame::of(&net, &scratch, &boxes, x.t).unwrap();
                let [[ax, ay, az], [bx, by, bz]] = frame.e;
                let w = [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
                let det = |n: [f64; 3]| -> f64 { w.iter().zip(&n).map(|(a, b)| a * b).sum() };
                assert!(det(near) * det(far) < 0.0, "line {i}: {frame:?}");
                assert!(
                    matches!(
                        x.typed,
                        Typed::Undecided(Why::FootNotShown(FootWhy::Floor(_)))
                    ),
                    "line {i}: {x:?}"
                );
                assert_eq!(x.contact, Contact::Undecided, "line {i}: {x:?}");
                assert_eq!(
                    x.frame_why,
                    Some(Why::FootNotShown(FootWhy::Floor(Stretch::NoContraction))),
                    "line {i}: {x:?}"
                );
            }
        }
    }

    /// A break of the net is never crossed (answer12, Q2, condition 2): [`creased`] bent by
    /// 30° with the knot at the crease of multiplicity 3, one above the degree, and the
    /// crease's control row stored twice. The surface is the same point set as
    /// [`the_foot_along_a_frame_types_contacts_at_a_crease`]'s, but its net is not continuous
    /// across that knot line by its knots, and no enclosure crosses it. The same three
    /// lines are undecided: the foot along a frame refuses the box at the break.
    #[test]
    fn a_break_of_the_net_is_not_crossed_by_the_foot_along_a_frame() {
        let k = Kernel::default();
        let tol = 1.0e-6;
        let s = creased(30.0, true);
        for (i, (p, d)) in crease_lines(30.0, tol).into_iter().enumerate() {
            let (_, c) = typed_of(&k, &s, p, d, tol, &crease_leaves());
            assert_eq!(c.list.len(), 1, "line {i}: {:?}", c.list);
            let x = &c.list[0];
            assert!(
                matches!(
                    x.typed,
                    Typed::Undecided(Why::FootNotShown(FootWhy::Floor(_)))
                ),
                "line {i}: {x:?}"
            );
            assert_eq!(x.contact, Contact::Undecided, "line {i}: {x:?}");
            assert_eq!(
                x.frame_why,
                Some(Why::FootNotShown(FootWhy::Floor(Stretch::Break))),
                "line {i}: {x:?}"
            );
        }
    }

    /// The foot along a frame crosses the ends of the knots' range only where the solve
    /// wraps (answer12, Q2, condition 2): the net of [`crease_ring`] with one coordinate of
    /// its last row moved by one ulp does not close, so nothing wraps, and the line of
    /// [`a_seam_not_proved_c1_is_crossed_by_the_foot_along_a_frame`] (touching by that rule
    /// on the closed net, its box two pieces glued at the seam) leaves two components, one
    /// on each end of the range, never joined. The rule asked of each directly (their line
    /// parameters meet, so the typing does not reach it) certifies no box: the range's end
    /// is a border there, which its boxes may not reach (the component's boxes lie on it) and
    /// its Newton steps may not pass.
    #[test]
    fn a_net_one_ulp_from_closing_is_not_crossed_at_its_ends() {
        let k = Kernel::default();
        let s = crease_ring();
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let whole = s.natural_uv_domain_with_nurb(&k).unwrap();
        let tol = 1.0e-6;
        let (p, d) = (
            Vec3::new(1.0 + 0.5 * tol, -1.0, 0.5),
            Vec3::new(0.0, 2.0, 0.0),
        );
        // (the x coordinate, 1, of the last row's first point)
        let at = (net.net.nu - 1) * net.net.nv * 4;
        assert_eq!(net.net.pw[at], 1.0);
        let mut open = net.clone();
        open.net.pw[at] = open.net.pw[at].next_up();
        open.closes = [
            closes_exactly(&open.net, true),
            closes_exactly(&open.net, false),
        ];
        assert_eq!(open.closes, [false, false]);
        assert_eq!(open.seams(&whole).wrap, [false, false]);
        let scratch = ScratchLine::of(
            &PassLine {
                point: p,
                vector: d,
                span: [0.0, 1.0],
                solve_domain: whole,
                tol,
            },
            &Extent1d::from_min_max(0.0, 1.0),
        )
        .unwrap();
        // the rule asked of every component holding a box left at the floor
        let asked = |net: &LineNet| {
            let (leaves, c) = typed_net_leaves(net, whole, p, d, tol);
            let found: Vec<(bool, core::result::Result<Contact, Why>)> = c
                .list
                .iter()
                .filter(|x| x.holds.left > 0)
                .map(|x| {
                    let boxes: Vec<PlacedBox> = x.boxes.iter().map(|&i| c.boxes[i]).collect();
                    (glued(x), by_frame(net, &scratch, &leaves, &boxes, x, x.t))
                })
                .collect();
            found
        };
        assert_eq!(asked(&net), vec![(true, Ok(Contact::Touching))]);
        let ends = asked(&open);
        assert_eq!(ends.len(), 2, "{ends:?}");
        for (joined, found) in ends {
            assert!(!joined);
            assert!(
                matches!(
                    found,
                    Err(Why::FootNotShown(FootWhy::Floor(
                        Stretch::LeavesDomain | Stretch::NewtonOff
                    )))
                ),
                "{found:?}"
            );
        }
    }

    /// A search kept in a [`LinePasses`] (module docs, "Reuse within an operation") is found
    /// under a key equal word for word to its own and under no key that differs in one
    /// input: a net with one control point a rounding away, another kind of net, a line one
    /// rounding over, a negative zero for a zero, a tolerance a rounding wider, a leaf's inside
    /// flag, one strip more.
    #[test]
    fn a_kept_search_is_found_only_under_its_own_inputs_bit_for_bit() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (p, d) = across(0.25);
        let line = PassLine {
            point: p,
            vector: d,
            span: [0.0, 1.0],
            solve_domain: solve,
            tol: TOL,
        };
        let leaf = SolvedLeaf {
            domain: solve,
            interval: Extent1d::from_min_max(0.0, 1.0),
            inside: true,
        };
        let strip = Extent2d::from_points(
            crate::math::Point2::new(solve.min().x, solve.min().y),
            crate::math::Point2::new(0.0, solve.max().y),
        );
        let key = |net: &LineNet, line: &PassLine, leaf: SolvedLeaf, strips: &[Extent2d]| {
            PassKey::of(net, line, &[leaf], strips)
        };
        let search = Arc::new(Search {
            leaves: vec![SearchedLeaf {
                domain: solve,
                stop: Stop::Finished,
                floor: Some(Vec::new()),
                roots: Vec::new(),
                strip: false,
                inside: true,
            }],
            components: Components::default(),
        });
        let mut passes = LinePasses::default();
        passes.keep(key(&net, &line, leaf, &[]), &search);
        assert_eq!(
            passes.found(&key(&net, &line, leaf, &[])),
            Some(Arc::clone(&search))
        );
        let mut nudged = net.clone();
        let w = nudged.net.pw.first_mut().unwrap();
        *w = f64::from_bits(w.to_bits() + 1);
        let other = LineNet::of(&k, &torus(&k)).unwrap().unwrap();
        let over = |x: f64| f64::from_bits(x.to_bits() + 1);
        let lines = [
            PassLine {
                point: Vec3::new(over(p.x), p.y, p.z),
                ..line
            },
            PassLine {
                span: [-0.0, 1.0],
                ..line
            },
            PassLine {
                tol: over(TOL),
                ..line
            },
        ];
        let mut missed = vec![
            key(&nudged, &line, leaf, &[]),
            key(&other, &line, leaf, &[]),
            key(
                &net,
                &line,
                SolvedLeaf {
                    inside: false,
                    ..leaf
                },
                &[],
            ),
            key(&net, &line, leaf, &[strip]),
        ];
        missed.extend(lines.iter().map(|l| key(&net, l, leaf, &[])));
        for miss in &missed {
            assert_eq!(passes.found(miss), None, "{miss:?}");
        }
    }

    /// A [`LinePasses`] keeps at most [`MAX_KEPT_SEARCHES`] searches: one past the bound is
    /// not kept, and the searches kept before it are still found.
    #[test]
    fn kept_searches_stop_at_their_bound() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (p, d) = across(0.25);
        let key = |i: usize| {
            let line = PassLine {
                point: p,
                vector: d,
                span: [0.0, f64::from(u32::try_from(i).unwrap())],
                solve_domain: solve,
                tol: TOL,
            };
            PassKey::of(&net, &line, &[], &[])
        };
        let search = Arc::new(Search::default());
        let mut passes = LinePasses::default();
        for i in 0..=MAX_KEPT_SEARCHES {
            passes.keep(key(i), &search);
        }
        assert!(passes.found(&key(0)).is_some());
        assert!(passes.found(&key(MAX_KEPT_SEARCHES - 1)).is_some());
        assert_eq!(passes.found(&key(MAX_KEPT_SEARCHES)), None);
    }

    /// A search whose lists hold more than [`MAX_KEPT_BYTES`] (counted by their capacity,
    /// which a drop's `retain` keeps) is not kept, and takes nothing of the budget: a small
    /// search after it is kept.
    #[test]
    fn a_search_past_the_byte_bound_is_not_kept() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (p, d) = across(0.25);
        let key = |end: f64| {
            let line = PassLine {
                point: p,
                vector: d,
                span: [0.0, end],
                solve_domain: solve,
                tol: TOL,
            };
            PassKey::of(&net, &line, &[], &[])
        };
        let room = MAX_KEPT_BYTES / size_of::<FloorBox>() + 1;
        let big = Arc::new(Search {
            leaves: vec![SearchedLeaf {
                domain: solve,
                stop: Stop::Finished,
                floor: Some(Vec::with_capacity(room)),
                roots: Vec::new(),
                strip: false,
                inside: true,
            }],
            components: Components::default(),
        });
        assert!(big.held_bytes() > MAX_KEPT_BYTES);
        let mut passes = LinePasses::default();
        passes.keep(key(1.0), &big);
        assert_eq!(passes.found(&key(1.0)), None);
        let small = Arc::new(Search::default());
        passes.keep(key(2.0), &small);
        assert_eq!(passes.found(&key(2.0)), Some(small));
    }

    /// A key is charged by the storage it is kept with, not by its words alone: a key that
    /// grew room for more than [`MAX_KEPT_BYTES`] is kept shrunk to its words, and the bytes
    /// held are exactly the capacity of the lists kept (each net once).
    #[test]
    fn a_kept_key_is_charged_by_its_storage() {
        let k = Kernel::default();
        let s = cylinder(&k);
        let net = LineNet::of(&k, &s).unwrap().unwrap();
        let solve = s.natural_uv_domain_with_nurb(&k).unwrap();
        let (p, d) = across(0.25);
        let key = |end: f64| {
            let line = PassLine {
                point: p,
                vector: d,
                span: [0.0, end],
                solve_domain: solve,
                tol: TOL,
            };
            PassKey::of(&net, &line, &[], &[])
        };
        let mut roomy = key(1.0);
        roomy.rest.reserve(MAX_KEPT_BYTES / size_of::<u64>() + 1);
        roomy.net.reserve(MAX_KEPT_BYTES / size_of::<u64>() + 1);
        let search = Arc::new(Search::default());
        let mut passes = LinePasses::default();
        passes.keep(roomy, &search);
        passes.keep(key(2.0), &search);
        assert!(passes.found(&key(1.0)).is_some());
        assert!(passes.found(&key(2.0)).is_some());
        let held: usize = passes
            .nets
            .keys()
            .map(Vec::capacity)
            .chain(
                passes
                    .searches
                    .values()
                    .flat_map(|m| m.keys().map(Vec::capacity)),
            )
            .sum::<usize>()
            * size_of::<u64>();
        assert_eq!(passes.bytes, held);
        assert!(held < MAX_KEPT_BYTES / 1024, "{held}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
