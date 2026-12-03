
    use super::*;
    use crate::math::det;
    use crate::primitive::api_curves as curves;

    fn line(a: Point3, b: Point3) -> Curve {
        Curve::from(curves::create_line_segment(a, b).unwrap())
    }

    fn arc(centre: (f64, f64), r: f64, from: f64, to: f64) -> Curve {
        Curve::from(curves::create_arc(Point3::new(centre.0, centre.1, 0.0), r, from, to).unwrap())
    }

    fn whole(c: &Curve) -> Extent1d {
        c.natural_interval()
    }

    /// The grazing arc of #16640 against the line piece that joins its ends: within a micron.
    #[test]
    fn a_grazing_arc_piece_is_within_tolerance_of_its_chord() {
        // radius 5 about (5, 10) over 0.02 degrees from (10, 10): 1.75e-3 long, its sagitta
        // over the chord 5 (1 - cos 0.01°) = 7.6e-8
        let (r, deg) = (5.0_f64, 0.02_f64);
        let a = arc((5.0, 10.0), r, 0.0, deg);
        let end = Point3::new(
            5.0 + r * det::cos(deg.to_radians()),
            10.0 + r * det::sin(deg.to_radians()),
            0.0,
        );
        let l = line(Point3::new(10.0, 10.0, 0.0), end);
        let sagitta = r * (1.0 - det::cos(deg.to_radians() / 2.0));
        let d = certified_line_gap(&l, &whole(&l), &a, &whole(&a), false).unwrap();
        assert!(d >= sagitta, "{d} below the sagitta {sagitta}");
        assert!(d < 1e-5, "{d}");
        // either order, either direction
        let d2 = certified_line_gap(&a, &whole(&a), &l, &whole(&l), false).unwrap();
        assert!(d2 < 1e-5, "{d2}");
        let back = line(end, Point3::new(10.0, 10.0, 0.0));
        let d3 = certified_line_gap(&back, &whole(&back), &a, &whole(&a), true).unwrap();
        assert!(d3 < 1e-5, "{d3}");
    }

    /// Two arcs that join the same two points but bow to opposite sides are not one edge.
    #[test]
    fn two_arcs_that_share_ends_are_not_certified() {
        let up = arc((0.0, 0.0), 1.0, 0.0, 90.0);
        let down = arc((1.0, 1.0), 1.0, 180.0, 270.0);
        assert!(certified_line_gap(&up, &whole(&up), &down, &whole(&down), false).is_none());
        assert!(certified_line_gap(&up, &whole(&up), &down, &whole(&down), true).is_none());
    }

    /// A line and an arc that join the same two points with a sagitta far past tolerance:
    /// the bound is at least the sagitta, so no tolerance below it relates them.
    #[test]
    fn a_bowed_arc_and_its_chord_are_farther_than_the_sagitta() {
        let a = arc((0.0, 0.0), 1.0, 0.0, 90.0);
        let l = line(Point3::new(1.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0));
        let sagitta = 1.0 - det::cos((45.0_f64).to_radians());
        let d = certified_line_gap(&l, &whole(&l), &a, &whole(&a), false).unwrap();
        assert!(d >= sagitta, "{d} below the sagitta {sagitta}");
        // reversed pairing of the ends is farther still
        let r = certified_line_gap(&l, &whole(&l), &a, &whole(&a), true).unwrap();
        assert!(r >= 1.0, "{r}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
