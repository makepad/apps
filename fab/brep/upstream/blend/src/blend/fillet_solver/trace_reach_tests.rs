
    use super::*;
    use crate::math::det;
    use crate::nurbs::b_spline_surface::BSplineSurface;

    fn plane(_k: &Kernel) -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(0.0, 4.0, 0.0),
                Point3::new(10.0, 4.0, 0.0),
            )
            .unwrap(),
        )
    }

    #[test]
    fn no_reach_is_the_factor_times_the_size() {
        let k = Kernel::default();
        let s = FilletSolver::new(1e-6, 1e-3, 1e-6);
        let surface = plane(&k);
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let size = s.domain_extension(&k, Some(&surface), &domain).unwrap();
        let expect = 0.5 * domain.size();
        assert_eq!((size.x, size.y), (expect.x, expect.y));
        assert_eq!(s.domain_extension(&k, None, &domain).unwrap(), expect);
    }

    #[test]
    fn a_reach_grows_only_the_directions_across() {
        let k = Kernel::default();
        let mut s = FilletSolver::new(1e-6, 1e-3, 1e-6);
        let surface = plane(&k);
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let factor = 0.5 * domain.size();
        // a surface that is none of the solver's: both directions get the reach
        s.set_trace_reach(40.0, [[false, true], [true, true]]);
        let size = s.domain_extension(&k, Some(&surface), &domain).unwrap();
        let ends = domain_ends(&k, &surface, &domain).unwrap().unwrap();
        let (du, dv) = (ends[0].distance(ends[1]), ends[2].distance(ends[3]));
        assert_eq!(size.x, 40.0 * domain.size().x / du);
        assert_eq!(size.y, 40.0 * domain.size().y / dv);
        assert!(size.x > factor.x && size.y > factor.y);
    }

    /// A cylinder of radius `radius` about the z axis from height 0 to 4: its arc of `turn`
    /// degrees from the x axis, `spans` equal rational quadratic spans over u from 0 to 1
    /// (a B-spline, with no analytic kind).
    fn cylinder_arc(radius: f64, turn: f64, spans: usize) -> Surface {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{BSplineSurfaceForm, CanonicalSurfaceData};
        let step = (turn / spans as f64).to_radians();
        let mid_weight = det::cos(0.5 * step);
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for i in 0..=2 * spans {
            let angle = 0.5 * step * i as f64;
            let (r, w) = if i % 2 == 0 {
                (radius, 1.0)
            } else {
                (radius / mid_weight, mid_weight)
            };
            for z in [0.0, 4.0] {
                points.push(Point3::new(r * det::cos(angle), r * det::sin(angle), z));
                weights.push(w);
            }
        }
        let u_knots: Vec<f64> = (0..=spans).map(|i| i as f64 / spans as f64).collect();
        let mut u_mults = vec![2; spans + 1];
        u_mults[0] = 3;
        u_mults[spans] = 3;
        Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 2,
                v_degree: 1,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &u_mults,
                v_multiplicities: &[2, 2],
                u_knots: &u_knots,
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                uv_domain: None,
            })
            .unwrap(),
        )
    }

    /// How far round the axis, in degrees, the arc's own continuation has gone past its low
    /// side at `u` below its domain (the B-spline evaluated out of bounds, as a drop over the
    /// trace's domain evaluates it).
    fn turned_past_the_low_side(k: &Kernel, arc: &Surface, u: f64) -> f64 {
        use crate::surface::surface::SurfaceKind;
        let mut continued = arc.clone();
        match continued.kind_mut() {
            SurfaceKind::BSpline(b) => *b.out_of_bounds_enabled_mut() = true,
            _ => panic!("the arc is a B-spline"),
        }
        let p = continued.evaluate_point(k, Point2::new(u, 0.5)).unwrap();
        // the low side is on the x axis and the arc runs anticlockwise from it
        det::atan2(-p.y, p.x).to_degrees().rem_euclid(360.0)
    }

    #[test]
    fn a_line_that_does_not_turn_back_has_no_meeting() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let at = |px: f64, py: f64| Point3::new(px, py, 0.0);
        // a straight line; a quarter turn; a half turn (its tangent lines parallel)
        assert_eq!(
            closing_extension((at(0.0, 0.0), x), (at(5.0, 0.0), x)),
            None
        );
        assert_eq!(
            closing_extension((at(1.0, 0.0), y), (at(0.0, 1.0), -x)),
            None
        );
        assert_eq!(
            closing_extension((at(1.0, 0.0), y), (at(-1.0, 0.0), -y)),
            None
        );
        // a closed line: its ends one point, to rounding, whatever its directions there
        assert_eq!(
            closing_extension((at(1.0, 0.0), y), (at(1.0, 0.0), y)),
            None
        );
        let skew = Vec3::new(1e-16, 1.0, 3e-16);
        assert_eq!(
            closing_extension((at(1.0, 0.0), y), (at(1.0, 2e-15), skew)),
            None
        );
        // a straight line whose ends' directions differ by rounding
        let (up, down) = (Vec3::new(1.0, 1e-17, 0.0), Vec3::new(1.0, 0.0, -2e-17));
        assert_eq!(
            closing_extension((at(0.0, 0.0), up), (at(5.0, 0.0), down)),
            None
        );
        // an end with no direction
        assert_eq!(
            closing_extension((at(0.0, 0.0), Vec3::ZERO), (at(0.0, 1.0), x)),
            None
        );
    }

    #[test]
    fn three_quarters_of_a_turn_meets_a_radius_past_its_ends() {
        // the unit circle from (1, 0) anticlockwise to (0, -1), at speeds 2 and 4: the
        // tangent lines x = 1 and y = -1 meet at (1, -1), a radius from either end
        let low = (Point3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0));
        let high = (Point3::new(0.0, -1.0, 0.0), Vec3::new(4.0, 0.0, 0.0));
        let closing = closing_extension(low, high).unwrap();
        assert!((closing - 0.25).abs() < 1e-15, "{closing}");
    }

    #[test]
    fn an_arc_past_half_a_turn_is_extended_to_where_its_sides_meet() {
        let k = Kernel::default();
        let mut s = FilletSolver::new(1e-6, 1e-3, 1e-6);
        let arc = cylinder_arc(10.0, 300.0, 4);
        let domain = arc.natural_uv_domain_with_nurb(&k).unwrap();
        // the tangent lines of the sides meet 10 tan 30 from each, and a span of 75 degrees
        // over a quarter of the domain leaves its end at 8 sin 37.5 radians per unit of u
        let meeting = det::tan(30.0_f64.to_radians()) / (8.0 * det::sin(37.5_f64.to_radians()));
        let size = s.domain_extension(&k, Some(&arc), &domain).unwrap();
        assert!((size.x - meeting).abs() < 1e-13, "{} {meeting}", size.x);
        // along the axis the cylinder is straight: the factor's
        assert_eq!(size.y, 0.5);
        // a reach is stopped there too
        s.set_trace_reach(40.0, [[true, true], [true, true]]);
        let reached = s.domain_extension(&k, Some(&arc), &domain).unwrap();
        assert_eq!(reached.x, size.x);
        assert!(reached.y > size.y);
    }

    #[test]
    fn an_arc_of_at_most_half_a_turn_keeps_its_extension() {
        let k = Kernel::default();
        for (turn, spans) in [(90.0, 1), (180.0, 2), (179.999_999, 2)] {
            let mut s = FilletSolver::new(1e-6, 1e-3, 1e-6);
            let arc = cylinder_arc(10.0, turn, spans);
            let domain = arc.natural_uv_domain_with_nurb(&k).unwrap();
            let size = s.domain_extension(&k, Some(&arc), &domain).unwrap();
            assert_eq!((size.x, size.y), (0.5, 0.5), "{turn}");
            s.set_trace_reach(40.0, [[true, true], [true, true]]);
            let size = s.domain_extension(&k, Some(&arc), &domain).unwrap();
            let ends = domain_ends(&k, &arc, &domain).unwrap().unwrap();
            assert_eq!(size.x, 40.0 / ends[0].distance(ends[1]), "{turn}");
        }
    }

    /// An arc that leaves 23.6 degrees of its turn open (a chamfer's cone round most of a
    /// boss): grown by the factor alone, its own continuation crosses the gap and runs on
    /// over the arc, so parameters past the side name points the arc already holds; grown
    /// to where its sides meet, it stays inside the gap.
    #[test]
    fn an_arc_most_of_the_way_round_is_not_extended_over_itself() {
        let k = Kernel::default();
        let gap = 23.6;
        let arc = cylinder_arc(15.0, 360.0 - gap, 5);
        let domain = arc.natural_uv_domain_with_nurb(&k).unwrap();
        let mut s = FilletSolver::new(1e-6, 1e-3, 1e-6);
        s.set_trace_reach(24.8, [[true, false], [true, true]]);
        let fork = s.reaching_extension(&k, Some(&arc), &domain).unwrap();
        assert!(turned_past_the_low_side(&k, &arc, domain.min.x - fork.x) > gap);
        let factor = 0.5 * domain.size().x;
        assert!(turned_past_the_low_side(&k, &arc, domain.min.x - factor) > gap);
        let size = s.domain_extension(&k, Some(&arc), &domain).unwrap();
        assert!(size.x < factor);
        let turned = turned_past_the_low_side(&k, &arc, domain.min.x - size.x);
        assert!(turned > 0.0 && turned < 0.5 * gap + 1.0, "{turned}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
