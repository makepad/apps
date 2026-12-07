
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        let p = |x: f64, y: f64| solidcore_record::Vec2::new(x, y);
        Region2 {
            outer: solidcore_record::Loop2::polygon(&[p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]),
            holes: Vec::new(),
        }
    }

    /// The box round regions' line ends: (x0, y0, x1, y1).
    fn extent(regions: &[Region2]) -> [f64; 4] {
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for r in regions {
            for seg in std::iter::once(&r.outer)
                .chain(&r.holes)
                .flat_map(|l| &l.segs)
            {
                if let solidcore_record::Seg2::Line { a, .. } = seg {
                    b = [b[0].min(a.x), b[1].min(a.y), b[2].max(a.x), b[3].max(a.y)];
                }
            }
        }
        b
    }

    #[test]
    fn a_strip_wears_away_and_a_square_beside_or_joined_to_it_does_not() {
        let (w, tol) = (0.087, 1e-6);
        // Each moved copy moves half the width, 0.0435.
        let step = 0.0435;
        let near =
            |b: [f64; 4], want: [f64; 4]| b.iter().zip(want).all(|(x, y)| (x - y).abs() < 1e-5);
        // A strip 100 x 0.01: narrower than 0.087 everywhere, nothing is left.
        let strip = rect(50.0, 9.99, 150.0, 10.0);
        assert!(eroded(std::slice::from_ref(&strip), w, tol)
            .unwrap()
            .is_empty());
        // A strip 0.08 wide, under 0.92 x 0.087 = 0.0804: nothing either.
        assert!(eroded(&[rect(0.0, 0.0, 100.0, 0.08)], w, tol)
            .unwrap()
            .is_empty());
        // A square only a little wider than the width, 1.04 x 0.087: some of it is left.
        let side = 1.04 * w;
        assert!(!eroded(&[rect(0.0, 0.0, side, side)], w, tol)
            .unwrap()
            .is_empty());
        // A 1 x 1 square: the square less the move all round.
        let square = rect(0.0, 0.0, 1.0, 1.0);
        let inner = [step, step, 1.0 - step, 1.0 - step];
        let left = eroded(std::slice::from_ref(&square), w, tol).unwrap();
        assert!(left.len() == 1 && near(extent(&left), inner), "{left:?}");
        // The square apart from the strip, and joined to it (one region): the square still
        // shows, and the strip adds nothing.
        let apart = eroded(&[square.clone(), strip.clone()], w, tol).unwrap();
        assert!(apart.len() == 1 && near(extent(&apart), inner), "{apart:?}");
        let one = planar_regions_boolean(
            &[square],
            &[rect(1.0, 0.5, 100.0, 0.51)],
            BooleanOp::Union,
            tol,
        )
        .unwrap();
        assert_eq!(one.len(), 1, "{one:?}");
        let kept = eroded(&one, w, tol).unwrap();
        // Where the strip meets it, a stub as long as the moves leave (under 0.02) stays on.
        let b = extent(&kept);
        assert!(
            kept.len() == 1 && near([b[0], b[1], inner[2], b[3]], inner) && b[2] < inner[2] + 0.02,
            "{kept:?}"
        );
        // No regions: nothing; a bad width is refused.
        assert!(eroded(&[], w, tol).unwrap().is_empty());
        assert!(eroded(std::slice::from_ref(&strip), f64::NAN, tol).is_err());
        assert!(eroded(std::slice::from_ref(&strip), 0.0, tol).is_err());
    }

    #[test]
    fn a_thin_ring_whose_copies_all_cover_its_hole_leaves_nothing() {
        // A ring 0.02 wide between two regular octagons, corners at radius 0.49 and 0.51 in the
        // eight directions the copies move in (sin 45 = cos 45 = 1 / sqrt 2, a constant: ops
        // computes no geometry), worn by a width of 1: each copy moves 0.5, so every moved copy
        // covers the ring's centre, which is no part of the ring. Nothing is left.
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let octagon = |r: f64, clockwise: bool| {
            let p = |x: f64, y: f64| solidcore_record::Vec2::new(x * r, y * r);
            let mut pts = vec![
                p(1.0, 0.0),
                p(c, c),
                p(0.0, 1.0),
                p(-c, c),
                p(-1.0, 0.0),
                p(-c, -c),
                p(0.0, -1.0),
                p(c, -c),
            ];
            if clockwise {
                pts.reverse();
            }
            solidcore_record::Loop2::polygon(&pts)
        };
        let ring = Region2 {
            outer: octagon(0.51, false),
            holes: vec![octagon(0.49, true)],
        };
        assert!(eroded(&[ring], 1.0, 1e-6).unwrap().is_empty());
    }

    #[test]
    fn a_plates_end_face_is_in_its_wall_through_ops() {
        // Top face z = 2 facing up, 2 thick: the end face's corners at z 0 and 2 are in.
        let wall = Wall::Flat {
            face: OutwardPlane {
                point: [0.0, 0.0, 2.0],
                outward: [0.0, 0.0, 1.0],
            },
            thickness: 2.0,
        };
        assert!(wall_holds(&wall, &[[40.0, 0.0, 0.0], [40.0, 30.0, 2.0]], 0.0).unwrap());
        assert!(!wall_holds(&wall, &[[40.0, 0.0, 3.0]], 1e-6).unwrap());
        assert!(wall_holds(&wall, &[[0.0, 0.0, 1.0]], f64::NAN).is_err());
        // A bore's rim between radii 8 and 10 about z.
        let tube = Wall::Round {
            axis_point: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            inner: 8.0,
            outer: 10.0,
        };
        assert!(wall_holds(&tube, &[[9.0, 0.0, 4.0], [0.0, -10.0, 0.0]], 0.0).unwrap());
    }

    #[test]
    fn area_projection_and_frames_through_ops() {
        // A 38 x 20 rectangle in y = 1: 760.
        let rect = [
            [2.0, 1.0, 0.0],
            [40.0, 1.0, 0.0],
            [40.0, 1.0, 20.0],
            [2.0, 1.0, 20.0],
        ];
        assert!((polygon_area(&rect).unwrap() - 760.0).abs() < 1e-9);
        // (5, 7, 9) dropped onto z = 1 is (5, 7, 1).
        let floor = OutwardPlane {
            point: [0.0, 0.0, 1.0],
            outward: [0.0, 0.0, -2.0],
        };
        assert_eq!(
            onto_plane(&floor, [5.0, 7.0, 9.0]).unwrap(),
            [5.0, 7.0, 1.0]
        );
        // A frame at (0, 0, 1) with axes y and -x: (5, 7, 1) reads (7, -5) and back.
        let f = Frame {
            origin: [0.0, 0.0, 1.0],
            x: [0.0, 1.0, 0.0],
            y: [-1.0, 0.0, 0.0],
        };
        assert_eq!(in_frame(&f, [5.0, 7.0, 1.0]).unwrap(), [7.0, -5.0]);
        assert_eq!(from_frame(&f, [7.0, -5.0]).unwrap(), [5.0, 7.0, 1.0]);
        assert!(polygon_area(&[[f64::NAN, 0.0, 0.0]]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
