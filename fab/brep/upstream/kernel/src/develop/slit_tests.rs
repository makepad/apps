
    use super::*;
    use crate::develop::seg::{ccw, polygon};

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Loop2 {
        ccw(polygon(&[
            Vec2::new(x0, y0),
            Vec2::new(x1, y0),
            Vec2::new(x1, y1),
            Vec2::new(x0, y1),
        ]))
    }

    /// A flange 30 long along its anchor (its chart's x) and 20 out from it (its chart's y),
    /// laid in the flat with its anchor's start at (0, 5), so the flange lies out toward +y from
    /// y = 5.
    fn flange() -> (Anchor, Loop2, Rigid2) {
        let ends = Anchor {
            panel: 1,
            origin: Vec2::ZERO,
            dir: Vec2::new(1.0, 0.0),
        };
        let place = Rigid2 {
            cos: 1.0,
            sin: 0.0,
            shift: Vec2::new(0.0, 5.0),
        };
        (ends, rect(0.0, 0.0, 30.0, 20.0), place)
    }

    #[test]
    fn a_tear_slit_runs_from_inside_the_panel_that_runs_on_to_the_ending_panels_far_edge() {
        let (ends, outline, place) = flange();
        // The zone's end at x = 30 (the anchor's length): from the base's tangent line at y = 0
        // up to the flange's tangent line at y = 5, 2 deep into the base.
        let s = tear_slit(
            Vec2::new(30.0, 0.0),
            Vec2::new(30.0, 5.0),
            2.0,
            &ends,
            30.0,
            &outline,
            &place,
        )
        .unwrap();
        // The flange's corners on x = 30 are (30, 0) and (30, 20), placed at y = 5 and y = 25.
        assert_eq!(s, [Vec2::new(30.0, -2.0), Vec2::new(30.0, 25.0)]);
        // At the anchor's start, the corners on x = 0.
        let s = tear_slit(
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 5.0),
            1.5,
            &ends,
            0.0,
            &outline,
            &place,
        )
        .unwrap();
        assert_eq!(s, [Vec2::new(0.0, -1.5), Vec2::new(0.0, 25.0)]);
    }

    #[test]
    fn a_tear_slit_is_as_the_application_cut_it() {
        // Off the axes: the same sums, in the order the application made them.
        let (ends, outline, _) = flange();
        let place = Rigid2 {
            cos: 0.6,
            sin: 0.8,
            shift: Vec2::new(1.25, -3.5),
        };
        let (from, to, depth, at) = (Vec2::new(17.0, -9.0), Vec2::new(14.0, -5.0), 0.75, 30.0);
        let n = (to - from).normalized().unwrap();
        let reach = [Vec2::new(30.0, 0.0), Vec2::new(30.0, 20.0)]
            .map(|v| place.point(v).dot(n))
            .into_iter()
            .reduce(f64::max)
            .unwrap();
        let along = from.dot(n);
        let want = [from - n * depth, from + n * (reach - along)];
        let got = tear_slit(from, to, depth, &ends, at, &outline, &place).unwrap();
        assert_eq!(got, want, "bit for bit");
    }

    #[test]
    fn no_tear_slit_without_a_way_or_a_reach() {
        let (ends, outline, place) = flange();
        let p = Vec2::new(30.0, 0.0);
        assert_eq!(
            tear_slit(p, p, 2.0, &ends, 30.0, &outline, &place),
            None,
            "from and to one point"
        );
        // No corner on the line at 12 along the anchor.
        assert_eq!(
            tear_slit(p, Vec2::new(30.0, 5.0), 2.0, &ends, 12.0, &outline, &place),
            None,
            "no corner on the line"
        );
        // The flange lies behind `from`: nothing reaches past it.
        assert_eq!(
            tear_slit(
                Vec2::new(30.0, 40.0),
                Vec2::new(30.0, 45.0),
                2.0,
                &ends,
                30.0,
                &outline,
                &place
            ),
            None,
            "nothing past from"
        );
        assert_eq!(
            tear_slit(
                Vec2::new(30.0, f64::NAN),
                Vec2::new(30.0, 5.0),
                2.0,
                &ends,
                30.0,
                &outline,
                &place
            ),
            None,
            "not finite"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
