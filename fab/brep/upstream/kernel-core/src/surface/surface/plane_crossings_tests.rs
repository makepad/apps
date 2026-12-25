
    use super::*;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::math::CPoint;

    /// The curve parameters [`crossings_left_out`] gives for the plane y = 0 over 0 <= x <= `reach`
    /// and a cubic with control points (i, `heights`) and simple knots, to a tolerance of 5e-6.
    fn left_out(heights: &[f64], reach: f64) -> Vec<f64> {
        let k = Kernel::default();
        let cpts = (0_u32..)
            .zip(heights)
            .map(|(i, &y)| CPoint::new(f64::from(i), y, 0.0, 1.0))
            .collect();
        let spans = heights.len() - 3;
        let mut knots = vec![0.0; 4];
        knots.extend((1_u32..).take(spans - 1).map(f64::from));
        let last = knots.last().expect("knot") + 1.0;
        knots.extend([last; 4]);
        let nurb = NlCurve::new(cpts, 3, knots).expect("curve");
        let curve = Curve::from(BSplineCurve::from_nurb(nurb.clone(), 3, false));
        crossings_left_out(
            &k,
            &curve,
            &nurb,
            &Extent1d::from_min_max(0.0, last),
            (Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            5e-6,
            |p| p.x >= 0.0 && p.x <= reach,
            |_| false,
        )
        .expect("crossings")
        .0
        .iter()
        .map(|c| c.t)
        .collect()
    }

    /// #36862: a clean crossing is given; one whose rise the bodies' tolerance hides is not; and
    /// none is where the curve goes from one side to the other along a stretch on the plane that the
    /// face reaches.
    #[test]
    fn a_crossing_is_given_only_where_every_change_of_side_is_one() {
        // the curve rises, dips through the plane in the span between knots 2 and 3 or so, once
        let clean = left_out(&[0.0, 0.0, 0.0, 0.1, -1.0, 0.0, 0.0, 0.0], 100.0);
        assert_eq!(clean.len(), 1, "{clean:?}");
        // the same with a rise of less than 1e-5
        let shallow = left_out(&[0.0, 0.0, 0.0, 5e-5, -1.0, 0.0, 0.0, 0.0], 100.0);
        assert!(shallow.is_empty(), "{shallow:?}");
        // a crossing 1.6e-4 high on one side and as deep on the other, beside contacts
        let thin = left_out(&[0.0, 0.0, 0.0, 3e-4, -3e-4, 0.0, 0.0, 0.0], 100.0);
        assert!(thin.is_empty(), "{thin:?}");
        // the same ten times as deep
        let deeper = left_out(&[0.0, 0.0, 0.0, 3e-3, -3e-3, 0.0, 0.0, 0.0], 100.0);
        assert_eq!(deeper.len(), 1, "{deeper:?}");
        // on the plane between knots 6 and 8, below it before and above it after
        let along = [
            0.0, 0.0, 0.0, 0.1, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0,
        ];
        let through = left_out(&along, 100.0);
        assert!(through.is_empty(), "{through:?}");
        // the face ends before that stretch
        let short = left_out(&along, 4.0);
        assert_eq!(short.len(), 1, "{short:?}");
        // back to the side it came from: no change of side
        let mut back = along;
        back[10] = -0.5;
        let back = left_out(&back, 100.0);
        assert_eq!(back.len(), 1, "{back:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
