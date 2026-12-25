
    use super::*;

    #[test]
    fn match_side_prefers_aligned_side_and_refuses_ambiguous_or_perpendicular() {
        let plane = Surface::Plane {
            origin: [0.0, 0.0, 0.0],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
        };
        let surf = ExactSurface::new(&plane).unwrap();
        let ranges = [(0.0, 20.0), (0.0, 20.0)];

        // Y-parallel target at x = 12 picks U1 (x = 20), not perpendicular V0 (y = 0).
        let line_at = |x: f64| [Vec3::new(x, -5.0, 3.0), Vec3::new(x, 25.0, 3.0)];
        assert_eq!(surf.match_side(ranges, &line_at(14.0)), Ok(MatchSide::U1));
        assert_eq!(surf.match_side(ranges, &line_at(12.0)), Ok(MatchSide::U1));
        assert_eq!(surf.match_side(ranges, &line_at(8.0)), Ok(MatchSide::U0));
        assert_eq!(surf.match_side(ranges, &line_at(6.0)), Ok(MatchSide::U0));

        // Exact midpoint x = 10 is ambiguous between U0 and U1.
        assert_eq!(
            surf.match_side(ranges, &line_at(10.0)),
            Err(MatchSideError::Ambiguous)
        );

        // Purely vertical Z target is perpendicular to every side of the XY plane.
        let vertical = [Vec3::new(12.0, 10.0, 0.0), Vec3::new(12.0, 10.0, 10.0)];
        assert_eq!(
            surf.match_side(ranges, &vertical),
            Err(MatchSideError::NoAlignedSide)
        );

        // Zero-length target is rejected cleanly.
        assert_eq!(
            surf.match_side(
                ranges,
                &[Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 2.0, 3.0)]
            ),
            Err(MatchSideError::DegenerateTarget)
        );

        // A slender 20 x 3000 face with a target coincident with x = 20 picks U1 cleanly:
        // boundary length along the target must not inflate the transverse ambiguity scale.
        assert_eq!(
            surf.match_side(
                [(0.0, 20.0), (0.0, 3000.0)],
                &[Vec3::new(20.0, 0.0, 0.0), Vec3::new(20.0, 3000.0, 0.0)]
            ),
            Ok(MatchSide::U1)
        );

        // Scaled parameterisation with small derivative magnitude (|dv| = 1e-10) on a
        // physically 20 x 20 face still normalises its tangent and picks U1.
        let scaled_plane = Surface::Plane {
            origin: [0.0, 0.0, 0.0],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1e-10, 0.0],
        };
        let scaled_surf = ExactSurface::new(&scaled_plane).unwrap();
        assert_eq!(
            scaled_surf.match_side(
                [(0.0, 20.0), (0.0, 2e11)],
                &[Vec3::new(20.0, 0.0, 0.0), Vec3::new(20.0, 20.0, 0.0)]
            ),
            Ok(MatchSide::U1)
        );

        // Curved targets standing on / running along side y = 0 (V0) must keep V0, never
        // twisting to U0/U1 or refusing as NoAlignedSide/Ambiguous:
        let n = 32_i32;
        // Exact rational semicircle (r = 10, centre x = 10): s in [-1, 1] maps
        // (1 - s^2)/(1 + s^2) and 2s/(1 + s^2) around the full 180-degree arc without trig.
        let semi = |i: i32| -> (f64, f64) {
            let s = 2.0 * f64::from(i) / f64::from(n) - 1.0;
            let d = 1.0 + s * s;
            (10.0 + 10.0 * (2.0 * s / d), 10.0 * ((1.0 - s * s) / d))
        };
        // 1. Semicircle arch (r = 10) standing in XZ on side y = 0.
        let arch_xz: Vec<Vec3> = (0..=n)
            .map(|i| {
                let (x, h) = semi(i);
                Vec3::new(x, 0.0, h)
            })
            .collect();
        assert_eq!(surf.match_side(ranges, &arch_xz), Ok(MatchSide::V0));

        // 2. Semicircle arc (r = 10) lying in the plate's XY plane (bulging into the plate).
        let arc_xy: Vec<Vec3> = (0..=n)
            .map(|i| {
                let (x, h) = semi(i);
                Vec3::new(x, h, 0.0)
            })
            .collect();
        assert_eq!(surf.match_side(ranges, &arc_xy), Ok(MatchSide::V0));

        // 3. Semicircle arc offset below/above the plate at z = 5 (both in XZ and in XY).
        let arc_z5_xy: Vec<Vec3> = arc_xy.iter().map(|&p| Vec3::new(p.x, p.y, 5.0)).collect();
        let arc_z5_xz: Vec<Vec3> = arch_xz
            .iter()
            .map(|&p| Vec3::new(p.x, p.y, p.z + 5.0))
            .collect();
        assert_eq!(surf.match_side(ranges, &arc_z5_xy), Ok(MatchSide::V0));
        assert_eq!(surf.match_side(ranges, &arc_z5_xz), Ok(MatchSide::V0));

        // 4. S-wave (amplitude ~6) along side y = 0.
        let s_wave: Vec<Vec3> = (0..=n)
            .map(|i| {
                let t = f64::from(i) / f64::from(n);
                let y = 62.353_829 * t * (1.0 - t) * (1.0 - 2.0 * t);
                Vec3::new(20.0 * t, y, 0.0)
            })
            .collect();
        assert_eq!(surf.match_side(ranges, &s_wave), Ok(MatchSide::V0));

        // 5. Long overhanging target beside a narrow 100 x 2 strip: paired scores fall within
        // 1% because of the 100 mm overhang at each end, so mean nearest-point distance breaks
        // the tie in favour of the nearer long side while exact midpoint stays ambiguous.
        let strip_ranges = [(0.0, 100.0), (0.0, 2.0)];
        assert_eq!(
            surf.match_side(
                strip_ranges,
                &[Vec3::new(-100.0, -1.0, 3.0), Vec3::new(200.0, -1.0, 3.0)]
            ),
            Ok(MatchSide::V0)
        );
        assert_eq!(
            surf.match_side(
                strip_ranges,
                &[Vec3::new(-100.0, 3.0, 3.0), Vec3::new(200.0, 3.0, 3.0)]
            ),
            Ok(MatchSide::V1)
        );
        assert_eq!(
            surf.match_side(
                strip_ranges,
                &[Vec3::new(-100.0, 1.0, 3.0), Vec3::new(200.0, 1.0, 3.0)]
            ),
            Err(MatchSideError::Ambiguous)
        );

        // 6. Quarter cylinder sheet (r = 10, z in [0, 20]) matched to a full circular rim
        // (r = 12 at z = 25): paired alignment over the whole circle is below 0.5, but mean
        // nearest-segment alignment along the quarter arc is ~1.0, picking the top arc V1.
        let cyl = Surface::Cylinder {
            frame: solidcore_record::brep::Frame {
                origin: [0.0, 0.0, 0.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 10.0,
        };
        let cyl_surf = ExactSurface::new(&cyl).unwrap();
        let mut full_rim: Vec<Vec3> = Vec::new();
        for half in 0..2 {
            let sign = if half == 0 { 1.0 } else { -1.0 };
            for i in 0..32_i32 {
                let s = 2.0 * f64::from(i) / 32.0 - 1.0;
                let d = 1.0 + s * s;
                let x = sign * 12.0 * ((1.0 - s * s) / d);
                let y = sign * 12.0 * (2.0 * s / d);
                full_rim.push(Vec3::new(x, y, 25.0));
            }
        }
        if let Some(&first) = full_rim.first() {
            full_rim.push(first);
        }
        assert_eq!(
            cyl_surf.match_side(
                [(0.0, core::f64::consts::FRAC_PI_2), (0.0, 20.0)],
                &full_rim
            ),
            Ok(MatchSide::V1)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
