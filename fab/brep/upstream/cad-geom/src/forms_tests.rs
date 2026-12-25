
    use super::*;

    /// A cylinder face short of a turn whose boundary needs the four quarters of one turn has a form
    /// that closes on itself, its seam on the quarter line the face starts or ends on. Radius 10 at a
    /// tolerance of 1e-7 mm reaches 1e-8 rad. A 300 degree face that starts within that reach of the
    /// line at 0 and not on it lay beside the form's seam (after the line) or across it (before), its
    /// arcs' cut forms starting with a span of that sliver whose chord, at most 1e-7 mm, is within the
    /// check's pole tolerance (1e-6 mm, test #15): it counts five quarters, so its frame is turned
    /// ([`turned`]), as one starting farther off the line does, and so does one whose end lies
    /// a sliver past the line four quarters on. A start on the line or a rounding off it counts four;
    /// a face on three quarters, whose form does not close, three. At a tolerance of 0.02 mm (reach
    /// 2e-3 rad) a sliver across the seam whose span's chord 2 r sin(d / 2) is over the pole tolerance
    /// keeps its frame (its arcs' cut forms are sound): the sliver of chord exactly the pole tolerance
    /// is d = 2 asin(1e-6 / 20); half of it counts five, twice it four, and so does 1e-4 rad. With no
    /// tolerance a face counts the quarters it needs, a sliver off the line or not.
    #[test]
    fn a_face_short_of_a_turn_a_sliver_off_its_whole_turn_forms_seam_needs_its_frame_turned() {
        let cylinder = Round::Cylinder { radius: 10. };
        let v = [0., 2.];
        let (sweep, short) = (5. * TAU / 6., 5. * TAU / 9.);
        let pole = 2. * det::asin(1e-6 / 20.);
        for (u, tol, quarters, what) in [
            ([0., sweep], 1e-7, 4, "on the line"),
            (
                [-1e-14, -1e-14 + sweep],
                1e-7,
                4,
                "a rounding before the line",
            ),
            ([1e-14, 1e-14 + sweep], 1e-7, 4, "a rounding after the line"),
            ([1e-10, 1e-10 + sweep], 1e-7, 5, "1e-10 after the line"),
            ([-1e-10, -1e-10 + sweep], 1e-7, 5, "1e-10 before the line"),
            ([-5e-9, -5e-9 + sweep], 1e-7, 5, "5e-9 before the line"),
            (
                [-3e-8, -3e-8 + sweep],
                1e-7,
                5,
                "past the reach before the line",
            ),
            (
                [TAU / 12., TAU + 1e-10],
                1e-7,
                5,
                "ending 1e-10 past the line",
            ),
            ([-1e-10, -1e-10 + short], 1e-7, 3, "three quarters"),
            (
                [-pole / 2., -pole / 2. + sweep],
                0.02,
                5,
                "a pole's sliver before the line",
            ),
            (
                [-2. * pole, -2. * pole + sweep],
                0.02,
                4,
                "twice a pole's sliver before the line",
            ),
            ([-1e-4, -1e-4 + sweep], 0.02, 4, "1e-4 before the line"),
            (
                [TAU / 12., TAU + 1e-4],
                0.02,
                4,
                "ending 1e-4 past the line",
            ),
            ([1e-4, 1e-4 + sweep], 0.02, 5, "1e-4 after the line"),
            (
                [1e-10, 1e-10 + sweep],
                0.,
                4,
                "1e-10 after the line, no tolerance",
            ),
            (
                [-1e-10, -1e-10 + sweep],
                0.,
                5,
                "1e-10 before the line, no tolerance",
            ),
        ] {
            assert_eq!(
                turn_quarters(&cylinder, [u, v], tol),
                Some(quarters),
                "{what}: {u:?}"
            );
            // Turned to start on the line, it needs four.
            if quarters == 5 {
                assert_eq!(
                    turn_quarters(&cylinder, [[0., u[1] - u[0]], v], tol),
                    Some(4),
                    "{what} turned: {u:?}"
                );
            }
        }
    }

    /// A ball of radius 10 stretched 1.25 times along its axis (1, 2, 2) / 3 and centred at
    /// (1e5, -2e5, 5e4), as a placed revolution's record holds it: the meridian's five control
    /// points (south pole, corner, equator, corner, north pole) in the half-plane of
    /// (2, 1, -2) / 3, and the record's origin the foot of the world origin on the axis,
    /// 200 000 / 3 mm along it from the centre. The frame starts at the axis point nearest the
    /// profile's first control point, the south pole, and its x axis, the equator's direction
    /// (2, 1, -2) / 3, is square to the axis to the rounding of one unit vector. Before, the
    /// frame's point was the record's origin and x leaned along the axis.
    #[test]
    fn a_revolution_far_from_the_origin_starts_its_frame_beside_its_profile() {
        let k = Vec3::new(1.0, 2.0, 2.0) * (1.0 / 3.0);
        let e = Vec3::new(2.0, 1.0, -2.0) * (1.0 / 3.0);
        let c = Vec3::new(1e5, -2e5, 5e4);
        let w = FRAC_1_SQRT_2;
        let meridian = [
            (0.0, -1.0, 1.0),
            (1.0, -1.0, w),
            (1.0, 0.0, 1.0),
            (1.0, 1.0, w),
            (0.0, 1.0, 1.0),
        ];
        let profile: Vec<[f64; 4]> = meridian
            .iter()
            .map(|&(a, z, wt)| {
                let p = c + e * (10.0 * a) + k * (12.5 * z);
                [p.x * wt, p.y * wt, p.z * wt, wt]
            })
            .collect();
        let origin = c - k * c.dot(k);
        let [o, x, y, axis] = revolution_axes_of(&profile, arr(origin), arr(k)).unwrap();
        let (o, x, y, axis) = (v3(o), v3(x), v3(y), v3(axis));
        let south = c - k * 12.5;
        assert!(
            (o - south).len() < 1e-9,
            "frame point {o:?} against the south pole {south:?}"
        );
        assert!(
            x.dot(axis).abs() <= 4.0 * f64::EPSILON,
            "x leans along the axis by {}",
            x.dot(axis)
        );
        assert!((x - e).len() < 1e-9, "x {x:?} against {e:?}");
        assert!((y - axis.cross(x)).len() < 1e-15);
        // The app's frame of the same record, placed by the identity, is this frame.
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let [fo, fx, _] = revolution_frame(&profile, arr(origin), arr(k), &identity).unwrap();
        assert!((v3(fo) - o).len() < 1e-9 && (v3(fx) - x).len() < 1e-9);
    }

    #[test]
    fn params_returns_nan_without_panicking_on_nan_quarter() {
        let bad = params([0.0, 1.0], (f64::NAN, 1));
        assert!(bad.iter().all(|v| v.is_nan()));
        assert_eq!(params([0.0, FRAC_PI_2], (0.0, 1)), [0.0, 1.0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
