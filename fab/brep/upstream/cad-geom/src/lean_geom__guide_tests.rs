
    use super::*;

    fn v(x: f64, y: f64) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    #[test]
    fn the_shortest_path_uses_the_exposed_quarter_even_past_half_a_turn() {
        let guide = GuideProfile {
            join: Vec3::Y,
            along: Vec3::X,
            centre: Vec3::ZERO,
            radius: 1.0,
        };
        let a = v(-4.0, 1.0);
        let b = Vec3::new(1.0, -3.0, 5.0);
        // Both ends on the flats: four along the support, the full quarter,
        // then three down the far edge, gaining five axially at a uniform slope.
        let expected = (7.0 + std::f64::consts::FRAC_PI_2).det_hypot(5.0);
        for (p, q) in [(a, b), (b, a)] {
            assert!((guide.shortest_length(p, q).unwrap() - expected).abs() < 1e-12);
        }
        assert_eq!(guide.wall_at(a).outward(a), Some(Vec3::Y));
        assert_eq!(guide.wall_at(b).outward(b), Some(Vec3::X));
        assert!(matches!(
            guide.wall_at(v(1.0, 1.0)),
            LeanWall::Cylinder { .. }
        ));
        assert_eq!(guide.shortest_length(a, v(4.0, 1.0)), Some(8.0));
        assert_eq!(guide.shortest_length(a, v(-2.0, 0.5)), None);
    }

    #[test]
    fn the_sharp_fixed_cut_is_short_by_the_departure_tangent() {
        let guide = GuideProfile {
            join: v(-0.5, 2.0),
            along: Vec3::X,
            centre: v(-0.5, -0.5),
            radius: 2.5,
        };
        // At -60 degrees, A to the join is 47.5. B's tangent has length
        // t = sqrt(|B-C|² - 2.5²); its radius makes the angle phi with +x.
        let a = v(-48.0, 2.0);
        let b = v(27.5, -27.5 * 3.0_f64.sqrt());
        let d = b - guide.centre;
        let t = (d.len2() - 2.5 * 2.5).sqrt();
        let phi = d.y.det_atan2(d.x) + t.det_atan2(2.5);
        let expected = 47.5 + 2.5 * (std::f64::consts::FRAC_PI_2 - phi) + t;
        assert!((expected - 104.96510).abs() < 5e-6);
        assert!((guide.shortest_length(a, b).unwrap() - expected).abs() < 1e-12);
    }

    #[test]
    fn an_oblique_segment_can_cut_the_corner_far_along_the_prism() {
        let guide = GuideProfile {
            join: v(0.0, 10.0),
            along: Vec3::X,
            centre: Vec3::ZERO,
            radius: 10.0,
        };
        // Both ends clear. The shadow of the midpoint is (6, 6), inside R10,
        // though the 3D point nearest the centre is close to the first end.
        let a = v(1.0, 11.0);
        let b = Vec3::new(11.0, 1.0, 100.0);
        assert!(guide.clearance(a) > 0.0 && guide.clearance(b) > 0.0);
        assert!(!guide.segment_clears(a, b, 0.0));
        // The line 3x + 4y = 50 touches the corner at (6, 8).
        assert!(guide.segment_clears(v(2.0, 11.0), Vec3::new(14.0, 2.0, 100.0), -1e-12));
    }

    #[test]
    fn the_guides_own_path_walks_line_then_corner() {
        // The fixed-cut guide's R8 corner: the join at (-8, 2), the centre at (-8, -8), the
        // centreline's own radius 10.
        let g = GuideProfile {
            join: v(-8.0, 2.0),
            along: v(1.0, 0.0),
            centre: v(-8.0, -8.0),
            radius: 10.0,
        };
        // The line: 40 mm back from the join is the eye A's own station.
        let a = g.point(-40.0);
        assert!(
            (a.x - (-48.0)).abs() < 1e-9 && (a.y - 2.0).abs() < 1e-9,
            "{a:?}"
        );
        assert!((g.param(a) - (-40.0)).abs() < 1e-9);
        // The join itself: the line's tangent and the arc's meet.
        assert!((g.point(0.0) - g.join).len() < 1e-9);
        assert!((g.tangent(0.0) - g.along).len() < 1e-9);
        // A quarter turn: the arc's own rightmost point, the tangent pointing down.
        let q = g.point(10.0 * std::f64::consts::FRAC_PI_2);
        assert!(
            (q.x - 2.0).abs() < 1e-9 && (q.y - (-8.0)).abs() < 1e-9,
            "{q:?}"
        );
        let t = g.tangent(10.0 * std::f64::consts::FRAC_PI_2);
        assert!(
            (t.x - 0.0).abs() < 1e-9 && (t.y - (-1.0)).abs() < 1e-9,
            "{t:?}"
        );
        assert!((g.param(q) - 10.0 * std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        // The clearance: above the line and outside the corner, the nearer of the two.
        assert!((g.clearance(v(-20.0, 5.0)) - 3.0).abs() < 1e-9);
        assert!((g.clearance(v(5.0, -8.0)) - 3.0).abs() < 1e-9);
        assert!(
            g.clearance(v(-20.0, 0.0)) < 0.0,
            "inside the guide's offset"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
