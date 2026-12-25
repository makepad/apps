
    use super::*;

    /// A line of 20 along x whose knots leave a very short span at its middle, as a tangent joint
    /// can: the point at 10.4 is on the wide span after it, though the sample nearest it is the
    /// short span's end. It is found there, at its share of that span.
    #[test]
    fn the_nearest_point_beside_a_very_short_span_is_found_on_the_wide_one() {
        let run = runs::SectionCurve {
            degree: 1,
            knots: vec![0.0, 0.0, 0.5, 0.500_001, 1.0, 1.0],
            points: [0.0, 10.0, 10.00001, 20.0]
                .iter()
                .map(|x| [*x, 0.0, 0.0, 1.0])
                .collect(),
        };
        let c = run_curve(&run).unwrap();
        for (x, t) in [
            (10.4, 0.500_001 + 0.499_999 * (0.39999 / 9.99999)),
            (9.6, 0.48),
        ] {
            let (at, gap) = nearest_on_curve(&c, Vec3::new(x, 0.0, 0.0)).unwrap();
            assert!(
                gap < 1e-9 && (at - t).abs() < 1e-9,
                "{at} for {t}, {gap} off"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
