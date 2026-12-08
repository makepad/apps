
    use std::f64::consts::FRAC_PI_2;

    use super::*;
    use crate::curve::arc::ArcDefinition;
    use crate::curve::ellipse::Ellipse;
    use crate::topology::brep::p2::is_manifold_solid;

    const TOL: PathTolerances = PathTolerances {
        gap: 1e-9,
        turn: 1e-12,
        length: 1e-12,
        closed: 1e-6,
    };

    /// A circle of radius `r` about the origin in the plane x = 0.
    fn disc(k: &Kernel, r: f64) -> Vec<Curve> {
        let d = ArcDefinition {
            centre: Point3::ZERO,
            axis: Vec3::X,
            reference: Vec3::Y,
            radius: r,
            start: 0.0,
            end: TAU,
        };
        vec![Curve::from(Ellipse::arc(k, &d).unwrap())]
    }

    /// Along x for 4, then a turn of `angle` about z through (4, 2, 0), radius 2.
    fn bent(angle: f64) -> [Segment; 2] {
        [
            Segment::Line {
                start: Point3::ZERO,
                end: Point3::new(4.0, 0.0, 0.0),
            },
            Segment::Arc {
                start: Point3::new(4.0, 0.0, 0.0),
                centre: Point3::new(4.0, 2.0, 0.0),
                axis: Vec3::Z,
                angle,
            },
        ]
    }

    #[test]
    fn a_bent_rod_is_a_cylinder_into_a_quarter_torus() {
        let mut k = Kernel::default();
        let profile = disc(&k, 0.5);
        let segments = bent(FRAC_PI_2);
        let (b, placed) = sweep_along_segments(&mut k, &profile, &segments, true, &TOL).unwrap();
        assert!(is_manifold_solid(&b).unwrap());
        // The end: turned a quarter about z, at (6, 2, 0).
        let end = placed[2];
        assert!((end.transform_point(Point3::ZERO) - Point3::new(6.0, 2.0, 0.0)).length() < 1e-12);
        assert!((end.transform_vector(Vec3::X) - Vec3::Y).length() < 1e-15);
        // Half way along (2 + pi / 2 of 4 + pi): still on the line, not turned.
        let half = 0.5 * (4.0 + 2.0 * FRAC_PI_2);
        let mid = placed[1].transform_point(Point3::ZERO);
        assert!((mid - Point3::new(half, 0.0, 0.0)).length() < 1e-12);
        assert!((placed[1].transform_vector(Vec3::X) - Vec3::X).length() < 1e-15);
        assert_eq!(placed[0], Transform::IDENTITY);
        // Walls and caps: the cylinder, the torus piece, two discs.
        assert_eq!(brep_p1::faces(&b, None).unwrap().len(), 4);
    }

    #[test]
    fn placements_of_a_straight_sweep_and_a_turn() {
        let l = line_placements(Vec3::new(0.0, 0.6, 0.8), 10.0);
        assert_eq!(
            l[1].transform_point(Point3::ZERO),
            Point3::new(0.0, 3.0, 4.0)
        );
        assert_eq!(
            l[2].transform_point(Point3::ZERO),
            Point3::new(0.0, 6.0, 8.0)
        );
        // A half turn about z through (1, 0, 0): the origin goes to (2, 0, 0), a quarter
        // turn half way to (1, -1, 0).
        let t =
            turn_placements(Point3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 3.0), 180.0).unwrap();
        assert!(
            (t[1].transform_point(Point3::ZERO) - Point3::new(1.0, -1.0, 0.0)).length() < 1e-15
        );
        assert!((t[2].transform_point(Point3::ZERO) - Point3::new(2.0, 0.0, 0.0)).length() < 1e-15);
        assert!((t[2].transform_vector(Vec3::X) + Vec3::X).length() < 1e-15);
        assert!(turn_placements(Point3::ZERO, Vec3::ZERO, 90.0).is_err());
    }

    #[test]
    fn segments_that_do_not_make_one_path_are_refused() {
        let mut k = Kernel::default();
        let profile = disc(&k, 0.5);
        let refused = |k: &mut Kernel, segments: &[Segment]| {
            matches!(
                sweep_along_segments(k, &profile, segments, true, &TOL),
                Err(SolidError::InvalidInput { .. })
            )
        };
        assert!(refused(&mut k, &[]));
        // A kink: along x, then along y (the second leg would sweep the disc in its own
        // plane).
        let kink = [
            Segment::Line {
                start: Point3::ZERO,
                end: Point3::new(4.0, 0.0, 0.0),
            },
            Segment::Line {
                start: Point3::new(4.0, 0.0, 0.0),
                end: Point3::new(4.0, 4.0, 0.0),
            },
        ];
        assert!(refused(&mut k, &kink));
        // An arc turning backwards into the line's wall.
        assert!(refused(&mut k, &bent(-FRAC_PI_2)));
        // A line of no length.
        let zero = [Segment::Line {
            start: Point3::ZERO,
            end: Point3::ZERO,
        }];
        assert!(refused(&mut k, &zero));
        // The arc starting off the line's end.
        let [l, a] = bent(FRAC_PI_2);
        let Segment::Arc {
            centre,
            axis,
            angle,
            ..
        } = a
        else {
            panic!()
        };
        let apart = [
            l,
            Segment::Arc {
                start: Point3::new(4.0, 1e-6, 0.0),
                centre,
                axis,
                angle,
            },
        ];
        assert!(refused(&mut k, &apart));
    }

    #[test]
    fn an_uncapped_profile_with_a_short_segment_keeps_every_wall() {
        // #18515: a 1 x 1 loop in the plane x = 0 whose top side ends in a segment 1.7e-4
        // long, swept with no caps along x for 4 and a quarter turn of radius 2. Each
        // profile curve sweeps one wall per segment, so the sheet has 10 walls, the
        // profile's 5 edges at each of the 3 sections, 5 side edges per segment, and a
        // vertex per profile vertex at each section. The short curve's edge at every
        // section is 1.7e-4 long: shorter than the stitch's second tolerance (4e-4).
        use crate::curve::line::Line;
        use crate::topology::brep::validation::{check_brep, CheckLevel};
        use crate::topology::{edge, vertex};
        let len = 1.7e-4;
        let p = [
            Point3::ZERO,
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 1.0, 1.0),
            Point3::new(0.0, len, 1.0),
            Point3::new(0.0, 0.0, 1.0),
        ];
        let profile: Vec<Curve> = (0..5)
            .map(|i| Curve::from(Line::create_line_segment(3, p[i], p[(i + 1) % 5], None).unwrap()))
            .collect();
        let mut k = Kernel::default();
        let (mut b, _) =
            sweep_along_segments(&mut k, &profile, &bent(FRAC_PI_2), false, &TOL).unwrap();
        assert_eq!(
            (
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len()
            ),
            (10, 25, 15),
            "faces, edges, vertices"
        );
        let short = b
            .edge_list()
            .iter()
            .filter(|&&e| {
                let s = edge::start_vertex(&b, e).unwrap().unwrap();
                let o = edge::other_vertex(&b, e, Some(s)).unwrap().unwrap();
                let d = vertex::point(&b, s)
                    .unwrap()
                    .distance(vertex::point(&b, o).unwrap());
                (d - len).abs() <= 1e-12
            })
            .count();
        assert_eq!(short, 3, "the short curve's edge at each section");
        let check = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert!(check.is_valid(), "{:?}", check.lines());
    }

    /// A disc of radius 2.5 at the start of the bent path (its turn of radius 2 about (4, 2,
    /// 0)) reaches 0.5 past the turn's axis: the arc (segment 1), reach 2.5, radius 2. One of
    /// radius 1.9 stays short of it, and one tilted out of square to the path is not tested.
    /// A cancelled job stops.
    #[test]
    fn a_disc_wider_than_the_bend_reaches_past_its_corner() {
        let k = Kernel::default();
        let disc = |r: f64, axis: Vec3| {
            let d = ArcDefinition {
                centre: Point3::ZERO,
                axis,
                reference: Vec3::Y,
                radius: r,
                start: 0.0,
                end: TAU,
            };
            vec![PathPiece::of_arc(&k, &d).unwrap()]
        };
        let segments = bent(FRAC_PI_2);
        let past = section_past_corner(&k, &disc(2.5, Vec3::X), &segments, 1e-9)
            .unwrap()
            .unwrap();
        assert_eq!(past.segment, 1);
        assert!((past.reach - 2.5).abs() < 1e-12, "{}", past.reach);
        assert!((past.radius - 2.0).abs() < 1e-12, "{}", past.radius);
        let short = section_past_corner(&k, &disc(1.9, Vec3::X), &segments, 1e-9).unwrap();
        assert_eq!(short, None);
        let tilted = Vec3::new(1.0, 0.0, 0.1);
        let off = section_past_corner(&k, &disc(2.5, tilted), &segments, 1e-9).unwrap();
        assert_eq!(off, None);

        let mut k = Kernel::default();
        let token = crate::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let got = section_past_corner(&k, &disc(2.5, Vec3::X), &segments, 1e-9);
        assert!(matches!(got, Err(SolidError::Cancelled { .. })), "{got:?}");
    }

    /// The bent path (in z = 0, its turn about +z) lies square to +z and to -z, not to +x or
    /// to an up tilted 1e-6 off z (its sine 1e-6 > 1e-9); a line climbing out of z = 0 is not
    /// square to +z; an up of no length and no segments are square to nothing.
    #[test]
    fn a_flat_path_is_square_to_its_normal() {
        let segments = bent(FRAC_PI_2);
        assert!(segments_square_to(&segments, Vec3::Z, 1e-9));
        assert!(segments_square_to(&segments, -Vec3::Z, 1e-9));
        assert!(!segments_square_to(&segments, Vec3::X, 1e-9));
        assert!(!segments_square_to(
            &segments,
            Vec3::new(1e-6, 0.0, 1.0),
            1e-9
        ));
        let climbing = [Segment::Line {
            start: Point3::ZERO,
            end: Point3::new(1.0, 0.0, 1.0),
        }];
        assert!(!segments_square_to(&climbing, Vec3::Z, 1e-9));
        assert!(!segments_square_to(&segments, Vec3::ZERO, 1e-9));
        assert!(!segments_square_to(&[], Vec3::Z, 1e-9));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
