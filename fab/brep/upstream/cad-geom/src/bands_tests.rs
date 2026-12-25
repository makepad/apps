
    use super::*;

    /// On a cylinder of radius 5 about z, the chord from (3, 4) to (-3, 4) has its middle at
    /// (0, 4), 1 inside; so has the slant side to (3, 4, 2), and the upright side is on it.
    #[test]
    fn the_middle_of_a_side_is_measured() {
        let on = Analytic::Cylinder {
            axis: [0.0, 0.0, 1.0],
            point: [0.0; 3],
            radius: 5.0,
        };
        let facet = [[3.0, 4.0, 0.0], [-3.0, 4.0, 0.0], [3.0, 4.0, 2.0]];
        assert!((middle_off([facet], &on) - 1.0).abs() < 1e-12);
    }

    /// Heights and radii on the circle of radius 5 about (0, 0): (0, 5), (3, 4) and (4.8, 1.4) are
    /// equal chords of √10, and (-1.4, 4.8), (3, 4) and the pole (5, 0) of √20. A flat face to the
    /// axis, a straight run on, and a chord of 4 after one of √10 are no such row.
    #[test]
    fn a_round_turns_on_alike_past_its_band() {
        let (origin, axis) = ([0.0; 3], [0.0, 0.0, 1.0]);
        // a facet across the rim at height `h`, radius `r`, to a third corner
        let past = |h: f64, r: f64, third: [f64; 3]| [[[r, 0.0, h], [0.0, r, h], third]];
        let goes_on = |circles, facets| turns_on_alike(circles, facets, origin, axis, 1e-9);
        let band = [(0.0, 5.0), (3.0, 4.0)];
        assert!(goes_on(band, past(3.0, 4.0, [1.4, 0.0, 4.8])));
        assert!(goes_on([band[1], band[0]], past(3.0, 4.0, [1.4, 0.0, 4.8])));
        assert!(goes_on(
            [(-1.4, 4.8), (3.0, 4.0)],
            past(3.0, 4.0, [0.0, 0.0, 5.0])
        ));
        assert!(!goes_on(band, past(3.0, 4.0, [4.0, 0.0, 7.0])));
        let cylinder = [(0.0, 4.0), (4.0, 4.0)];
        assert!(!goes_on(cylinder, past(4.0, 4.0, [0.0, 0.0, 4.0])));
        assert!(!goes_on(cylinder, past(4.0, 4.0, [4.0, 0.0, 8.0])));
    }

    /// From (0, 0, 1) along z: heights 0 and 4, radii 2 and 5. The chord is 5, which on an arc of
    /// radius 5 turns 2 asin(1/2), and on one of radius 1 is taken as the half circle.
    #[test]
    fn two_circles_and_the_turn_between_them() {
        let (origin, axis) = ([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]);
        let low = [[2.0, 0.0, 1.0], [0.0, 2.0, 1.0]];
        let high = [[5.0, 0.0, 5.0], [0.0, -5.0, 5.0]];
        let both = low.into_iter().chain(high);
        let circles = two_circles(both.clone(), origin, axis, 1e-9).unwrap();
        assert_eq!(circles, [(0.0, 2.0), (4.0, 5.0)]);
        assert!(two_circles(low, origin, axis, 1e-9).is_none());
        let third = both.chain([[1.0, 0.0, 9.0]]);
        assert!(two_circles(third, origin, axis, 1e-9).is_none());
        let sixth = std::f64::consts::FRAC_PI_6;
        assert!((half_turn(circles, 5.0) - sixth).abs() < 1e-12);
        assert!((half_turn(circles, 1.0) - 3.0 * sixth).abs() < 1e-12);
    }

    /// Round z, the side from (5, 0, 0) to (0, 5, 0) turns a quarter, so half of it is π/4; the other
    /// two sides climb to (3, 0, 2) and are on no circle round z.
    #[test]
    fn the_step_round_the_axis_is_of_the_sides_on_a_circle() {
        let (origin, axis) = ([0.0; 3], [0.0, 0.0, 1.0]);
        let facet = [[5.0, 0.0, 0.0], [0.0, 5.0, 0.0], [3.0, 0.0, 2.0]];
        let step = half_step([facet], origin, axis, 1e-9).unwrap();
        assert!((step - std::f64::consts::FRAC_PI_4).abs() < 1e-12);
        let slant = [[5.0, 0.0, 0.0], [0.0, 4.0, 1.0], [3.0, 0.0, 2.0]];
        assert!(half_step([slant], origin, axis, 1e-9).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
