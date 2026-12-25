
    use super::super::{move_rail_station, station_map, turn_map};
    use super::{side_planes, SidePlane, FLAT, ROUNDING};
    use crate::math::{Point3, Vec3};
    use crate::sweep::loft_sections::runs::SectionCurve;
    use crate::sweep::stations::RailFit;

    const SIZE: f64 = 10.0;

    /// Kept planes and the station's guided points with their rails' points.
    type Case<'a> = (&'a [SidePlane], Vec<(Point3, Point3)>);

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn plane(origin: Point3, normal: Vec3) -> SidePlane {
        SidePlane { origin, normal }
    }

    fn near(a: Point3, b: Point3) -> bool {
        a.distance(b) <= 1e-12
    }

    /// One kept plane x = 0, the loft along y, two rails: the first guided point stays on its
    /// rail at the origin, the second's chord (2, 0, 3) goes to (3, 0, 6), so the station is
    /// sized 2 along z (in the plane) and 1.5 along x (its normal): (1, 0, 1) goes to
    /// (1.5, 0, 2), the guided points land and the plane maps into itself.
    #[test]
    fn two_rails_and_one_plane_size_along_and_across_it() {
        let x0 = [plane(p(0.0, 0.0, 0.0), Vec3::X)];
        let pairs = [
            (p(0.0, 0.0, 0.0), p(0.0, 0.0, 0.0)),
            (p(2.0, 0.0, 3.0), p(3.0, 0.0, 6.0)),
        ];
        for fit in [RailFit::Scale, RailFit::Stretch] {
            let m = station_map(&pairs, &x0, p(1.0, 0.0, 1.0), Vec3::Y, fit, SIZE).unwrap();
            assert!(
                near(m.apply(p(1.0, 0.0, 1.0)), p(1.5, 0.0, 2.0)),
                "{:?}",
                m.apply(p(1.0, 0.0, 1.0))
            );
            for (g, r) in pairs {
                assert!(near(m.apply(g), r), "{g:?} went to {:?}", m.apply(g));
            }
            for x in [p(0.0, 4.0, -7.0), p(0.0, -3.0, 5.0)] {
                assert_eq!(m.apply(x).x, 0.0, "{x:?} left x = 0");
            }
        }
    }

    /// Two kept planes x = 0 and z = 0, the loft along y: the guided point (0, 0, 3) of the rail
    /// in x = 0 goes to (0, 0, 6), the one at (2, 0, 0) in z = 0 to (3, 0, 0), so z is sized 2
    /// and x 1.5 about the first: (1, 0, 1) goes to (1.5, 0, 2), and both planes map into
    /// themselves.
    #[test]
    fn two_rails_and_two_planes_size_along_each() {
        let planes = [
            plane(p(0.0, 0.0, 0.0), Vec3::X),
            plane(p(0.0, 0.0, 0.0), Vec3::Z),
        ];
        let pairs = [
            (p(0.0, 0.0, 3.0), p(0.0, 0.0, 6.0)),
            (p(2.0, 0.0, 0.0), p(3.0, 0.0, 0.0)),
        ];
        let m = station_map(
            &pairs,
            &planes,
            p(1.0, 0.0, 1.0),
            Vec3::Y,
            RailFit::Scale,
            SIZE,
        )
        .unwrap();
        assert!(
            near(m.apply(p(1.0, 0.0, 1.0)), p(1.5, 0.0, 2.0)),
            "{:?}",
            m.apply(p(1.0, 0.0, 1.0))
        );
        assert!(
            near(m.apply(p(0.0, 5.0, 7.0)), p(0.0, 5.0, 14.0)),
            "{:?}",
            m.apply(p(0.0, 5.0, 7.0))
        );
        assert!(
            near(m.apply(p(4.0, 1.0, 0.0)), p(6.0, 1.0, 0.0)),
            "{:?}",
            m.apply(p(4.0, 1.0, 0.0))
        );
        for (g, r) in pairs {
            assert!(near(m.apply(g), r), "{g:?} went to {:?}", m.apply(g));
        }
    }

    /// One rail in the kept plane x = 0, the station's middle at (6, 0, 0): the guided point
    /// (0, 0, 8) is 10 from it across the loft and the rail's point (0, 1, 4.5) 7.5, so the
    /// turn's size is 0.75. Scaled 0.75 both ways about the guided point and carried onto the
    /// rail, (2, 0, 0) goes to (1.5, 1, -1.5) and (0, 3, 5) to (0, 4, 2.25), still on x = 0;
    /// stretched, the sizes are 1 - 0.25 * 0.8^2 = 0.84 along z and 1 - 0.25 * 0.6^2 = 0.91
    /// along x, so (2, 0, 0) goes to (1.82, 1, -2.22). The turn instead tilts x = 0.
    #[test]
    fn one_rail_in_a_plane_sizes_the_station_as_the_turn_without_turning_it() {
        let x0 = [plane(p(0.0, 0.0, 0.0), Vec3::X)];
        let pairs = [(p(0.0, 0.0, 8.0), p(0.0, 1.0, 4.5))];
        let middle = p(6.0, 0.0, 0.0);
        let m = station_map(&pairs, &x0, middle, Vec3::Y, RailFit::Scale, SIZE).unwrap();
        assert!(
            near(m.apply(p(2.0, 0.0, 0.0)), p(1.5, 1.0, -1.5)),
            "{:?}",
            m.apply(p(2.0, 0.0, 0.0))
        );
        assert!(
            near(m.apply(p(0.0, 3.0, 5.0)), p(0.0, 4.0, 2.25)),
            "{:?}",
            m.apply(p(0.0, 3.0, 5.0))
        );
        assert!(near(m.apply(pairs[0].0), pairs[0].1));
        let m = station_map(&pairs, &x0, middle, Vec3::Y, RailFit::Stretch, SIZE).unwrap();
        assert!(
            near(m.apply(p(2.0, 0.0, 0.0)), p(1.82, 1.0, -2.22)),
            "{:?}",
            m.apply(p(2.0, 0.0, 0.0))
        );
        assert!(near(m.apply(pairs[0].0), pairs[0].1));
        let turn = turn_map(&pairs, middle, Vec3::Y, RailFit::Scale, SIZE).unwrap();
        assert!(
            turn.apply(p(0.0, 3.0, 5.0)).x.abs() > 0.1,
            "{:?}",
            turn.apply(p(0.0, 3.0, 5.0))
        );
    }

    /// One rail in x = 0 a hair above and below the foot of the station's middle (the middle
    /// at (0.42, 0, 0), the guided point at z = 0.001): the size stays the turn's, within 1e-5
    /// of one, instead of 1.5 or a refusal.
    #[test]
    fn one_rail_near_the_middle_line_keeps_the_turns_size() {
        let x0 = [plane(p(0.0, 0.0, 0.0), Vec3::X)];
        let middle = p(0.42, 0.0, 0.0);
        for z in [0.0015, -0.002] {
            let pairs = [(p(0.0, 0.0, 0.001), p(0.0, 0.0, z))];
            let m = station_map(&pairs, &x0, middle, Vec3::Y, RailFit::Scale, SIZE).unwrap();
            let size = m
                .apply(p(1.0, 0.0, 0.0))
                .distance(m.apply(p(0.0, 0.0, 0.0)));
            assert!((size - 1.0).abs() <= 1e-5, "z {z}: size {size}");
            assert!(near(m.apply(pairs[0].0), pairs[0].1));
            assert_eq!(m.apply(p(0.0, 2.0, 3.0)).x, 0.0);
        }
    }

    /// Where the kept move cannot follow the rails the station turns as before, with no
    /// refusal and no miss: a rail crossing the kept plane (a size through zero), rails nearly
    /// level along the plane moving apart along it (a way the chord does not run, just under
    /// and just over the tiny chord), a guided point off the plane its rail lies in.
    #[test]
    fn stations_the_kept_move_cannot_make_turn_as_before() {
        let x0 = [plane(p(0.0, 0.0, 0.0), Vec3::X)];
        let z0 = [plane(p(0.0, 0.0, 0.0), Vec3::Z)];
        let o = p(0.0, 0.0, 0.0);
        let cases: [Case<'_>; 5] = [
            (&x0, vec![(o, o), (p(2.0, 0.0, 3.0), p(-1.0, 0.0, 3.0))]),
            (
                &z0,
                vec![
                    (p(1.0, 0.0, 0.0), p(1.0, 0.0, 0.0)),
                    (p(1.0, 0.0, 5.0), p(3.0, 0.0, 5.0)),
                ],
            ),
            (
                &z0,
                vec![
                    (p(1.0, 0.0, 0.0), p(1.0, 0.0, 0.0)),
                    (p(1.0 + 1.1e-6 * SIZE, 0.0, 5.0), p(3.0, 0.0, 5.0)),
                ],
            ),
            (
                &z0,
                vec![
                    (p(1.0, 0.0, 0.0), p(1.0, 0.0, 0.0)),
                    (p(1.0 + 0.9e-6 * SIZE, 0.0, 5.0), p(3.0, 0.0, 5.0)),
                ],
            ),
            (&x0, vec![(p(0.5, 0.0, 3.0), p(0.0, 0.0, 4.0))]),
        ];
        for (planes, pairs) in cases {
            let middle = p(2.0, 0.0, 1.0);
            let m = station_map(&pairs, planes, middle, Vec3::Y, RailFit::Scale, SIZE).unwrap();
            let turn = turn_map(&pairs, middle, Vec3::Y, RailFit::Scale, SIZE).unwrap();
            for x in [p(1.0, 2.0, 3.0), p(-4.0, 0.5, 2.0)] {
                assert!(near(m.apply(x), turn.apply(x)), "{pairs:?}: not the turn");
            }
            for (g, r) in &pairs {
                assert!(
                    m.apply(*g).distance(*r) <= 1e-12,
                    "{pairs:?}: {g:?} went to {:?}",
                    m.apply(*g)
                );
            }
        }
    }

    /// Without planes the move is the turn, and its refusals stay the turn's.
    #[test]
    fn the_turns_refusals_come_first() {
        let x0 = [plane(p(0.0, 0.0, 0.0), Vec3::X)];
        let pairs = [
            (p(0.0, 0.0, 1.0), p(0.0, 3.0, 1.0)),
            (p(0.0, 1.0, 1.0), p(0.0, 4.0, 1.0)),
        ];
        let Err(err) = station_map(&pairs, &x0, p(1.0, 0.0, 0.0), Vec3::Y, RailFit::Scale, SIZE)
        else {
            unreachable!("rails coming together were not refused");
        };
        assert!(format!("{err:?}").contains("come together"), "{err:?}");
    }

    fn square_column(x: f64) -> Vec<Vec<Point3>> {
        vec![
            vec![p(x, 0.0, 0.0), p(x, 0.0, 4.0)],
            vec![p(x, 10.0, 0.0), p(x, 10.0, 4.0)],
        ]
    }

    /// Which planes a loft keeps: a column in x = 0 with a rail in it; not with the rail
    /// 2e-9 of the size off it; nothing for a value not finite; a flat side split in two
    /// columns with 1e-10 of noise is one plane; two parallel sides each with a rail are both
    /// kept; three directions keep none; two planes 2e-7 rad apart through one line are two.
    #[test]
    fn the_planes_a_loft_keeps() {
        let rail_in = |x: f64| vec![p(x, 0.0, 4.0), p(x, 10.0, 4.0)];
        let kept = side_planes(&[square_column(0.0)], &[rail_in(0.0)], SIZE);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].normal.cross(Vec3::X).length() <= 1e-15, "{kept:?}");
        assert!(side_planes(&[square_column(0.0)], &[rail_in(2e-9 * SIZE)], SIZE).is_empty());
        assert!(
            side_planes(&[square_column(0.0)], &[vec![p(f64::NAN, 0.0, 0.0)]], SIZE).is_empty()
        );
        let noisy = vec![
            vec![p(0.0, 0.0, 0.0), p(1e-10 * SIZE, 0.0, 2.0)],
            vec![p(0.0, 10.0, 0.0), p(0.0, 10.0, 2.0)],
        ];
        let upper = vec![
            vec![p(0.0, 0.0, 2.0), p(-1e-10 * SIZE, 0.0, 4.0)],
            vec![p(0.0, 10.0, 2.0), p(0.0, 10.0, 4.0)],
        ];
        assert_eq!(side_planes(&[noisy, upper], &[rail_in(0.0)], SIZE).len(), 1);
        let both = side_planes(
            &[square_column(0.0), square_column(3.0)],
            &[rail_in(0.0), rail_in(3.0)],
            SIZE,
        );
        assert_eq!(both.len(), 2, "{both:?}");
        let bottom = vec![
            vec![p(0.0, 0.0, 0.0), p(3.0, 0.0, 0.0)],
            vec![p(0.0, 10.0, 0.0), p(3.0, 10.0, 0.0)],
        ];
        let slope = vec![
            vec![p(3.0, 0.0, 0.0), p(0.0, 0.0, 4.0)],
            vec![p(3.0, 10.0, 0.0), p(0.0, 10.0, 4.0)],
        ];
        let corner = vec![p(0.0, 0.0, 0.0), p(0.0, 10.0, 0.0)];
        let slope_rail = vec![p(3.0, 0.0, 0.0), p(0.0, 0.0, 4.0), p(0.0, 10.0, 4.0)];
        assert!(side_planes(
            &[square_column(0.0), bottom, slope],
            &[corner, slope_rail],
            SIZE
        )
        .is_empty());
        let nearly = vec![
            vec![p(0.0, 0.0, 0.0), p(0.0, 0.0, 4.0)],
            vec![p(2e-6, 10.0, 0.0), p(2e-6, 10.0, 4.0)],
        ];
        let nearly_rail = vec![p(0.0, 0.0, 4.0), p(2e-6, 10.0, 4.0)];
        let two = side_planes(
            &[square_column(0.0), nearly],
            &[rail_in(0.0), nearly_rail],
            SIZE,
        );
        assert_eq!(
            two.len(),
            2,
            "two planes 2e-7 rad apart through one line part by 2e-6 over the loft: {two:?}"
        );
    }

    /// The planes x = 0 and x = 2e-7 y meet on the loft's z axis but part by 2e-6 at y = -10,
    /// 200 times the tolerance: both are kept, not one for their angle and a shared point. A
    /// rail on the z axis (in both) and one in x = 0 going from y = 10 to y = 20, so the
    /// station at z = 5 has its guided point (0, 10, 5) go to (0, 15, 5). Stretched, the rails
    /// size y by 1.5 and keep x, and the second plane's normal leans 2e-7 along y: its tilt is
    /// sized 1.5 against its heights' 1, 1e-7 over each unit, 1e-6 over the loft (the second
    /// side's point (-2e-6, -10, 5) would go to (-2e-6, -15, 5), 1e-6 off its plane). With
    /// both planes found that decides the turn before any move is built: this is the two-plane
    /// case where the sections turn. Scaled, x is sized 1.5 too and both planes are kept.
    #[test]
    fn two_planes_through_one_line_a_hair_apart_are_both_kept_and_moved() {
        let col = |x: f64, y: f64| {
            vec![
                vec![p(0.0, 0.0, 0.0), p(x, y, 0.0)],
                vec![p(0.0, 0.0, 10.0), p(x, y, 10.0)],
            ]
        };
        let rails = [
            vec![p(0.0, 0.0, 0.0), p(0.0, 0.0, 10.0)],
            vec![p(0.0, 10.0, 0.0), p(0.0, 20.0, 10.0)],
        ];
        let planes = side_planes(&[col(0.0, 10.0), col(-2e-6, -10.0)], &rails, SIZE);
        assert_eq!(planes.len(), 2, "{planes:?}");
        let off = |m: &super::Affine, x: Point3| {
            let y = m.apply(x);
            (y.x - 2e-7 * y.y).abs()
        };
        let side = p(-2e-6, -10.0, 5.0);
        let pairs = [
            (p(0.0, 0.0, 5.0), p(0.0, 0.0, 5.0)),
            (p(0.0, 10.0, 5.0), p(0.0, 15.0, 5.0)),
        ];
        let middle = p(0.0, 0.0, 5.0);
        let first_only = super::kept_map(
            &pairs,
            &planes[..1],
            middle,
            Vec3::Z,
            RailFit::Stretch,
            SIZE,
        )
        .unwrap();
        assert!(
            off(&first_only, side) > 9e-7,
            "{:?}",
            first_only.apply(side)
        );
        assert!(
            super::kept_map(&pairs, &planes, middle, Vec3::Z, RailFit::Stretch, SIZE).is_none(),
            "sizes tilting the second side 1e-6 off its plane over the loft kept it"
        );
        let m = station_map(&pairs, &planes, middle, Vec3::Z, RailFit::Stretch, SIZE).unwrap();
        let turn = turn_map(&pairs, middle, Vec3::Z, RailFit::Stretch, SIZE).unwrap();
        for x in [side, p(1.0, 2.0, 3.0)] {
            assert!(near(m.apply(x), turn.apply(x)), "{x:?}: not the turn");
        }
        let m = station_map(&pairs, &planes, middle, Vec3::Z, RailFit::Scale, SIZE).unwrap();
        assert!(off(&m, side) <= 1e-12, "{:?}", m.apply(side));
        assert!(m.apply(p(0.0, 3.0, 7.0)).x.abs() <= 1e-12);
        for (g, r) in pairs {
            assert!(near(m.apply(g), r), "{g:?} went to {:?}", m.apply(g));
        }
    }

    /// Two planes 1e-7 rad apart that do not meet are one direction of planes: a station that
    /// would not keep the second (its heights above the first sized by 1.5) turns as before,
    /// one that keeps both (sized 1 across them, 2 along) keeps them.
    #[test]
    fn nearly_parallel_planes_are_kept_only_where_the_move_keeps_both() {
        let planes = [
            plane(p(0.0, 0.0, 0.0), Vec3::X),
            plane(
                p(3.0, 0.0, 0.0),
                Vec3::new(1.0, -1e-7, 0.0).unitize().unwrap(),
            ),
        ];
        for (to, kept) in [(p(4.5, 0.0, 3.0), false), (p(3.0, 0.0, 6.0), true)] {
            let pairs = [(p(0.0, 0.0, 0.0), p(0.0, 0.0, 0.0)), (p(3.0, 0.0, 3.0), to)];
            let middle = p(1.0, 0.0, 1.0);
            let m = station_map(&pairs, &planes, middle, Vec3::Y, RailFit::Scale, SIZE).unwrap();
            let turn = turn_map(&pairs, middle, Vec3::Y, RailFit::Scale, SIZE).unwrap();
            let same = near(m.apply(p(0.0, 2.0, 5.0)), turn.apply(p(0.0, 2.0, 5.0)));
            assert_eq!(same, !kept, "{to:?}");
            if kept {
                assert!(
                    near(m.apply(p(0.0, 2.0, 5.0)), p(0.0, 2.0, 10.0)),
                    "{:?}",
                    m.apply(p(0.0, 2.0, 5.0))
                );
            }
        }
    }

    /// Two planes through the origin whose normals (1, 2, 3) and (1 + delta, 2, 3) cross at a
    /// sine of about 2.6e-6 (delta 1e-5, the review's case) up to about 2.6e-2 (delta 1e-1), the
    /// loft along the line they meet in, rails taking the guided point (1, 2, 0) to (1.5, 3, 0)
    /// (scaled) or to (1.5, 2.5, 0) (unequal sizes) from the origin, which stays: whatever move
    /// a station gets, its guided points land on their rails within the loft's tolerance
    /// (1e-9 of its size). Resolved along two planes crossing at 2.6e-6 the second guided point
    /// would land 2.5e-5 off (rounding over the sine squared); such planes are moved as one
    /// direction instead, and each kept plane still maps into itself.
    #[test]
    fn planes_crossing_at_a_hair_still_land_the_guided_points() {
        let o = p(0.0, 0.0, 0.0);
        let n1 = Vec3::new(1.0, 2.0, 3.0).unitize().unwrap();
        for delta in [1e-5, 1e-4, 1e-3, 1e-2, 1e-1] {
            let n2 = Vec3::new(1.0 + delta, 2.0, 3.0).unitize().unwrap();
            let planes = [plane(o, n1), plane(o, n2)];
            let dir = n1.cross(n2).unitize().unwrap();
            for to in [p(1.5, 3.0, 0.0), p(1.5, 2.5, 0.0)] {
                let pairs = [(o, o), (p(1.0, 2.0, 0.0), to)];
                for fit in [RailFit::Scale, RailFit::Stretch] {
                    let m = station_map(&pairs, &planes, p(1.0, 1.0, 1.0), dir, fit, SIZE).unwrap();
                    for (g, r) in pairs {
                        let miss = m.apply(g).distance(r);
                        assert!(miss <= 1e-9 * SIZE, "delta {delta} {to:?} {fit:?}: {miss}");
                    }
                    let Some(kept) = super::kept_map(&pairs, &planes, o, dir, fit, SIZE) else {
                        continue;
                    };
                    for pl in planes {
                        for x in [o + dir * 4.0, o + pl.normal.cross(dir) * 5.0] {
                            let off = pl.height(kept.apply(x)).abs();
                            assert!(off <= 1e-8 * SIZE, "delta {delta} {fit:?}: {off}");
                        }
                    }
                }
            }
        }
    }

    /// A half box with a flat top: its inner side on x = 0, its bottom on z = 0 and its top on
    /// z = 4, a rail along the top of the inner side (in x = 0 and z = 4) and one along the
    /// bottom's outer corner (in z = 0). The three planes run in two directions, so all three
    /// are kept: the outer corner (3, 0, 0) going to (4.5, 0, 0) sizes x by 1.5 and z by 1,
    /// so (1, 0, 1) goes to (1.5, 0, 1) and every plane maps into itself.
    #[test]
    fn a_half_box_with_a_flat_top_keeps_all_three_planes() {
        let flat = |a: [f64; 3], b: [f64; 3]| {
            vec![
                vec![p(a[0], 0.0, a[2]), p(b[0], 0.0, b[2])],
                vec![p(a[0], 10.0, a[2]), p(b[0], 10.0, b[2])],
            ]
        };
        let columns = [
            flat([0.0, 0.0, 0.0], [3.0, 0.0, 0.0]),
            flat([3.0, 0.0, 4.0], [0.0, 0.0, 4.0]),
            square_column(0.0),
        ];
        let rails = [
            vec![p(0.0, 0.0, 4.0), p(0.0, 10.0, 4.0)],
            vec![p(3.0, 0.0, 0.0), p(3.0, 10.0, 0.0)],
        ];
        let planes = side_planes(&columns, &rails, SIZE);
        assert_eq!(planes.len(), 3, "{planes:?}");
        let pairs = [
            (p(0.0, 0.0, 4.0), p(0.0, 0.0, 4.0)),
            (p(3.0, 0.0, 0.0), p(4.5, 0.0, 0.0)),
        ];
        let m = station_map(
            &pairs,
            &planes,
            p(1.0, 0.0, 2.0),
            Vec3::Y,
            RailFit::Scale,
            SIZE,
        )
        .unwrap();
        for (x, want) in [
            (p(1.0, 0.0, 1.0), p(1.5, 0.0, 1.0)),
            (p(2.0, 5.0, 4.0), p(3.0, 5.0, 4.0)),
            (p(2.0, 1.0, 0.0), p(3.0, 1.0, 0.0)),
            (p(0.0, 3.0, 2.0), p(0.0, 3.0, 2.0)),
        ] {
            assert!(near(m.apply(x), want), "{x:?} went to {:?}", m.apply(x));
        }
    }

    /// The rounding of a point stored at `x`, `EPSILON |x| / 2` (module docs, "What a kept move
    /// guarantees").
    fn stored(x: Point3) -> f64 {
        0.5 * f64::EPSILON * x.distance(p(0.0, 0.0, 0.0))
    }

    /// The rounding a turned station's guided points land within (module docs, "When the
    /// station turns instead"): `4 ROUNDING reach (1 + k + |lean|)`, with the turn's own size
    /// `k` and lean, both over the chord's measure of its part across the loft's direction.
    fn turn_rounding(pairs: &[(Point3, Point3)], middle: Point3, dir: Vec3, size: f64) -> f64 {
        let (a, r, two) = match pairs {
            [(g, q)] => (*g - middle, *q - middle, false),
            [(g1, q1), (g2, q2)] => (*g2 - *g1, *q2 - *q1, true),
            _ => unreachable!("one or two rails"),
        };
        let flat = |v: Vec3| v - dir * v.dot(dir);
        let across = a.dot(flat(a).unitize().unwrap());
        let k = flat(r).length() / across;
        let lean = if two {
            (r - a).dot(dir).abs() / across
        } else {
            0.0
        };
        let reach = size.max(a.length()).max(r.length());
        4.0 * ROUNDING * reach * (1.0 + k + lean)
    }

    /// What a kept move guarantees (module docs), asserted on one station. Where the decision
    /// keeps the planes, the move it makes lands each guided point within `slack + 4 tol` of
    /// its rail's point and carries each kept plane's points (the plane's point, and a size
    /// away from it eight ways) within `3 slack` of the plane. Where it does not, `station_map`
    /// gives the turn. Either way `station_map` refuses what the turn refuses, and the turn,
    /// where it is not refused, lands each guided point within the rounding of its size and
    /// lean (`turn_rounding`; module docs, "When the station turns instead"). Each bound takes
    /// the rounding of the point as stored (`stored`). (That `station_map` gives the kept move
    /// where the decision keeps is a check of its wiring only: it builds that move from the
    /// same decision.) Returns whether the planes were kept.
    fn guarantee_holds(
        pairs: &[(Point3, Point3)],
        planes: &[SidePlane],
        middle: Point3,
        dir: Vec3,
        fit: RailFit,
        size: f64,
    ) -> bool {
        let what = || format!("{pairs:?} {planes:?} dir {dir:?} {fit:?} size {size}");
        let turn = turn_map(pairs, middle, dir, fit, size);
        let got = station_map(pairs, planes, middle, dir, fit, size);
        assert_eq!(got.is_ok(), turn.is_ok(), "{}: the turn's refusal", what());
        if let Ok(turn) = &turn {
            let rounding = turn_rounding(pairs, middle, dir, size);
            for (g, r) in pairs {
                let miss = turn.apply(*g).distance(*r);
                assert!(
                    miss <= rounding + stored(*r),
                    "{}: turned, {g:?} lands {miss:e} off its rail, rounding {rounding:e}",
                    what()
                );
            }
        }
        let probes = [
            middle,
            middle + Vec3::new(0.3, -0.2, 0.5) * size,
            middle + Vec3::new(-0.4, 0.1, 0.2) * size,
        ];
        let same = |a: &super::Affine, b: &super::Affine| {
            probes
                .iter()
                .all(|x| a.apply(*x).distance(b.apply(*x)) == 0.0)
        };
        let Some(kept) = super::decide(pairs, planes, middle, dir, fit, size) else {
            if let (Ok(got), Ok(turn)) = (&got, &turn) {
                assert!(same(got, turn), "{}: turned, and not the turn", what());
            }
            return false;
        };
        let s = &kept.sizing;
        let k = s.k1.max(s.k2);
        assert!(
            s.k1 > 0.0 && s.k2 > 0.0 && k.is_finite(),
            "{}: sizes {} and {}",
            what(),
            s.k1,
            s.k2
        );
        let slack = 2.0 * FLAT * size * (1.0 + k);
        let m = kept.map();
        if let Ok(got) = &got {
            assert!(same(got, &m), "{}: kept, and not the kept move", what());
        }
        for (g, r) in pairs {
            let miss = m.apply(*g).distance(*r);
            assert!(
                miss <= slack + 4.0 * FLAT * size + stored(*r),
                "{}: {g:?} lands {miss:e} off its rail, slack {slack:e}",
                what()
            );
        }
        for pl in planes {
            // two ways in the plane, square to each other
            let n = pl.normal;
            let u = [Vec3::X, Vec3::Y, Vec3::Z]
                .into_iter()
                .map(|e| e - n * e.dot(n))
                .max_by(|a, b| a.length().total_cmp(&b.length()))
                .unwrap()
                .unitize()
                .unwrap();
            let v = n.cross(u);
            for (i, j) in [
                (0.0, 0.0),
                (1.0, 0.0),
                (-1.0, 0.0),
                (0.0, 1.0),
                (0.0, -1.0),
                (0.6, 0.8),
                (-0.8, 0.6),
                (0.6, -0.8),
                (-0.8, -0.6),
            ] {
                let x = pl.origin + u * (i * size) + v * (j * size);
                let moved = m.apply(x);
                let off = pl.height(moved).abs();
                assert!(
                    off <= 3.0 * slack + stored(moved),
                    "{}: {x:?} of {pl:?} is carried {off:e} off it, slack {slack:e}",
                    what()
                );
            }
        }
        true
    }

    /// The guarantee over a grid of degenerate stations (module docs, "What a kept move
    /// guarantees"), in a frame off the axes and for lofts of three sizes:
    /// - kept planes: one; two apart, parallel and 1e-7 from parallel; two through one line
    ///   1e-9 to 5e-7 apart (one direction), crossing at a hair (2e-6 to 9e-4, moved as one
    ///   direction), crossing well (1e-3 to 45 degrees) and square;
    /// - the loft along the planes' line, off it in the first plane and out of it (1e-6 and
    ///   0.3; out of it also by 1e-9, a review's direction), and square to the first plane:
    ///   exactly, and within 1e-9, 5e-7, 2e-6 and 1e-3;
    /// - two rails: the chord between the guided points across the line by 0.9e-6 of the size
    ///   (nothing to size) up to 0.4, along it by nothing, 0.3 of the size or 20 sizes (as
    ///   near the line as 5.5e-8), lying in the first plane, along its normal, between the
    ///   two, and a hair off the plane inside and outside the tolerance; the rails asking the
    ///   same size both ways, unlike sizes, a negative one (a rail crossing the plane), a
    ///   thousandth and a thousand, and nothing left of one way; leading by nothing, a little,
    ///   half the size back and a hundred sizes;
    /// - one rail: the guided point on the planes' line, in the first plane, off it inside
    ///   and outside the tolerance; sizes of 1, 0.75, 2 and a thousandth, leading or not;
    /// - `Scale` and `Stretch`.
    ///
    /// Every station the decision keeps lands its guided points and keeps its planes within the
    /// stated bounds; every other is turned; each kind of planes has stations of both sorts;
    /// and stations whose chord is nearly along the line are kept and land too. Every station's
    /// turn that is not refused lands its guided points within the rounding of its size and
    /// lean, the stations with rails almost in line along the loft among them (a chord 20 sizes
    /// along the loft and 1.1e-6 of one across it, led by up to 100 sizes). How many stations
    /// of each kind are kept and turned is pinned.
    #[test]
    fn a_kept_move_lands_and_keeps_over_degenerate_stations() {
        let unit = |v: Vec3| v.unitize().unwrap();
        // the line `l` the planes run along, `b` across it in the first plane, `n` its normal
        let n = unit(Vec3::new(1.0, 2.0, 3.0));
        let l = unit(Vec3::new(2.0, -1.0, 0.0));
        let b = n.cross(l);
        let mut kinds: Vec<(&str, usize, usize)> = Vec::new();
        let mut tally = |kind: &'static str, kept: bool| {
            if !kinds.iter().any(|(name, _, _)| *name == kind) {
                kinds.push((kind, 0, 0));
            }
            for (name, yes, no) in &mut kinds {
                if *name == kind {
                    *(if kept { yes } else { no }) += 1;
                }
            }
        };
        let mut near_the_line = 0_usize;
        for (pass, scale) in [1.0, 1e-3, 1e3].into_iter().enumerate() {
            let size = SIZE * scale;
            let o = p(3.0 * scale, -2.0 * scale, scale);
            let through = |t: f64| vec![plane(o, n), plane(o, unit(n + b * t))];
            let up = o + n * (0.3 * size);
            let mut sets: Vec<(&'static str, Vec<SidePlane>)> = vec![
                ("one plane", vec![plane(o, n)]),
                ("two planes apart", vec![plane(o, n), plane(up, n)]),
                (
                    "two planes apart, a hair from parallel",
                    vec![plane(o, n), plane(up, unit(n + l * 1e-7))],
                ),
                ("two planes square", vec![plane(o, n), plane(o, b)]),
            ];
            for t in [1e-9, 5e-7] {
                sets.push(("two planes a hair from one", through(t)));
            }
            for t in [2e-6, 1e-4, 9e-4] {
                sets.push(("two planes crossing at a hair", through(t)));
            }
            for t in [1e-3, 1e-2, 1.0] {
                sets.push(("two planes crossing well", through(t)));
            }
            let dirs = [
                l,
                unit(l + b * 1e-6),
                unit(l + b * 0.3),
                unit(l + n * 1e-6),
                unit(l + n * 0.3),
                unit(n + l * 5e-7),
                unit(n + l * 2e-6),
                unit(n + l * 1e-3),
                unit(n + l * 1e-9),
                n,
                unit(l + n * 1e-9),
            ];
            let middle = o + (b * 0.2 + n * 0.1) * size;
            for (kind, planes) in &sets {
                for (at, dir) in dirs.iter().enumerate() {
                    // the other sizes of loft take every third direction
                    if pass > 0 && at % 3 != 0 {
                        continue;
                    }
                    for axial in [0.0, 0.3, 20.0] {
                        for across in [0.9e-6, 1.1e-6, 1e-4, 1e-2, 0.4] {
                            for (wb, wn) in
                                [(1.0, 0.0), (0.0, 1.0), (0.6, 0.8), (1.0, 1e-9), (1.0, 1e-4)]
                            {
                                for (kb, kn) in [
                                    (1.0, 1.0),
                                    (1.5, 1.5),
                                    (2.0, 0.5),
                                    (1.0, -1.0),
                                    (1e-3, 1e3),
                                    (0.0, 1.0),
                                ] {
                                    for (lead, carried) in
                                        [(0.0, 0.0), (0.01, 0.05), (-0.5, 0.0), (100.0, 0.0)]
                                    {
                                        let way = b * wb + n * wn;
                                        let sized = b * (wb * kb) + n * (wn * kn);
                                        let a = (l * axial + way * across) * size;
                                        let r = (l * (axial + lead) + sized * across) * size;
                                        let to = o + l * (carried * size);
                                        let pairs = [(o, to), (o + a, to + r)];
                                        for fit in [RailFit::Scale, RailFit::Stretch] {
                                            let kept = guarantee_holds(
                                                &pairs, planes, middle, *dir, fit, size,
                                            );
                                            tally(kind, kept);
                                            if kept && axial > 0.0 && across <= 1e-4 {
                                                near_the_line += 1;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    for (gb, gn) in [(0.0, 0.0), (0.3, 0.0), (0.3, 1e-9), (0.3, 0.05)] {
                        for k in [1.0, 0.75, 2.0, 1e-3] {
                            for lead in [0.0, 0.2] {
                                let g = o + (l * 0.1 + b * gb + n * gn) * size;
                                let r = o + (l * (0.1 + lead) + b * (gb * k)) * size;
                                for fit in [RailFit::Scale, RailFit::Stretch] {
                                    let kept =
                                        guarantee_holds(&[(g, r)], planes, middle, *dir, fit, size);
                                    tally(kind, kept);
                                }
                            }
                        }
                    }
                }
            }
        }
        for (kind, kept, turned) in &kinds {
            assert!(
                *kept > 0 && *turned > 0,
                "{kind}: {kept} kept, {turned} turned"
            );
        }
        // the counts are pinned: a change to the decision that moves one says which
        let want: &[(&str, usize, usize)] = &[
            ("one plane", 20_454, 49_162),
            ("two planes apart", 10_965, 58_651),
            ("two planes apart, a hair from parallel", 3_909, 65_707),
            ("two planes square", 31_864, 37_752),
            ("two planes a hair from one", 33_143, 106_089),
            ("two planes crossing at a hair", 36_906, 171_942),
            ("two planes crossing well", 85_034, 123_814),
        ];
        assert_eq!(
            kinds.as_slice(),
            want,
            "kept and turned stations by kind of planes"
        );
        assert_eq!(
            near_the_line, 65_983,
            "kept stations whose chord is nearly along the line"
        );
    }

    /// A chord between the two guided points almost along the loft (from a review): two kept
    /// planes crossing at 1e-5 (moved as one direction), the loft along the line they meet in,
    /// the second guided point 3 along it and 1.1e-5 across from the first, its rail's point
    /// 5 farther along. The station leans 4.5e5 along the loft for each unit across. With the
    /// lean divided by the square of the chord's computed part across, the guided point landed
    /// 1.1e-4 off its rail; divided by the chord's own measure of that part it lands within the
    /// loft's tolerance (1e-9 of its size), the planes are kept, and it is still the kept move.
    /// The same holds over 400 such chords in planes and along lofts taken at random, 1.1e-5 to
    /// 1e-2 across, half of them also running along the plane's normal, with rails leading by
    /// up to 5 either way, scaled and stretched. A chord nearer the line still is sized as any
    /// other and lands; only a lead too long for the chord's part across turns it.
    #[test]
    fn a_chord_nearly_along_the_loft_still_lands_on_its_rail() {
        let o = p(0.0, 0.0, 0.0);
        let planes = [
            plane(
                o,
                Vec3::new(
                    -0.476_346_560_389_771_86,
                    -0.874_114_619_004_648_4,
                    0.094_960_977_497_031_74,
                ),
            ),
            plane(
                o,
                Vec3::new(
                    -0.476_339_993_199_186_6,
                    -0.874_118_874_119_430_8,
                    0.094_954_751_261_732_78,
                ),
            ),
        ];
        let dir = Vec3::new(
            0.584_651_315_557_373_9,
            -0.234_221_893_156_011_14,
            0.776_738_658_741_436_7,
        );
        let pairs = [
            (o, o),
            (
                p(
                    1.753_948_706_859_957_3,
                    -0.702_675_294_728_842_4,
                    2.330_217_020_795_062_8,
                ),
                p(
                    4.677_205_284_646_827,
                    -1.873_784_760_508_898,
                    6.213_910_314_502_246,
                ),
            ),
        ];
        for fit in [RailFit::Scale, RailFit::Stretch] {
            let m = station_map(&pairs, &planes, o, dir, fit, SIZE).unwrap();
            for (g, r) in pairs {
                let miss = m.apply(g).distance(r);
                assert!(miss <= 1e-9 * SIZE, "{fit:?}: {g:?} lands {miss:e} off");
            }
            assert!(
                guarantee_holds(&pairs, &planes, o, dir, fit, SIZE),
                "{fit:?}: turned"
            );
        }
        // a stream of numbers in -1 to 1, the same every run
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            #[allow(clippy::cast_precision_loss)] // 53 bits
            let x = (seed >> 11) as f64 / (1_u64 << 53) as f64;
            2.0 * x - 1.0
        };
        for across in [1.1e-5, 1e-4, 1e-3, 1e-2] {
            let mut worst = 0.0_f64;
            for i in 0..100 {
                let dir = Vec3::new(next(), next(), next()).unitize().unwrap();
                let w = Vec3::new(next(), next(), next());
                let w = (w - dir * w.dot(dir)).unitize().unwrap();
                let normal = dir.cross(w).unitize().unwrap();
                let planes = [plane(o, normal)];
                // every other chord also runs a quarter to three quarters as far along the
                // plane's normal as across in it, and its rail sizes that way by 0.95 to 1.05
                let up = if i % 2 == 0 {
                    0.0
                } else {
                    across * (0.5 + 0.25 * next())
                };
                let a = dir * (3.0 + next()) + w * across + normal * up;
                let r = a
                    + dir * (5.0 * next())
                    + w * (across * 0.05 * next())
                    + normal * (up * 0.05 * next());
                let pairs = [(o, o), (o + a, o + r)];
                for fit in [RailFit::Scale, RailFit::Stretch] {
                    assert!(
                        guarantee_holds(&pairs, &planes, o, dir, fit, SIZE),
                        "{pairs:?} {fit:?}: turned"
                    );
                    let m = station_map(&pairs, &planes, o, dir, fit, SIZE).unwrap();
                    worst = worst.max(m.apply(o + a).distance(o + r));
                }
            }
            assert!(worst <= 1e-9 * SIZE, "{across:e} across: {worst:e} off");
        }
        // a chord 200 along the line and 1.5e-4 across it (7.5e-7 rad from it): with no lead
        // the station leans by nothing and is sized 2 across, landing (0, 200, 3e-4) exactly;
        // a lead of 5 leans it within the tolerance (`5 * 8.9e-16 * 205 * 1.5e-4 = 1.4e-16`
        // against `2.25e-8 * 1e-8`); a lead of 20 would not (`5.9e-16`), so it turns
        let x0 = [plane(o, Vec3::X)];
        let g = p(0.0, 200.0, 1.5e-4);
        for (lead, kept) in [(0.0, true), (5.0, true), (20.0, false)] {
            let r = p(0.0, 200.0 + lead, 3e-4);
            let pairs = [(o, o), (g, r)];
            let got = guarantee_holds(&pairs, &x0, o, Vec3::Y, RailFit::Scale, SIZE);
            assert_eq!(got, kept, "lead {lead}");
            let m = station_map(&pairs, &x0, o, Vec3::Y, RailFit::Scale, SIZE).unwrap();
            if lead == 0.0 {
                assert_eq!(m.apply(g).distance(r), 0.0, "{:?}", m.apply(g));
            }
            if kept {
                let miss = m.apply(g).distance(r);
                assert!(miss <= 1e-9 * SIZE, "lead {lead}: {miss:e} off");
            }
        }
    }

    /// Rails almost in line along the loft, one leading the other (from a review): the kept
    /// plane x = 0, a loft's size of 250 (a tolerance of 2.5e-7), the loft's direction
    /// (1e-9, 1, 0), the first guided point staying at the origin and the second,
    /// (0, 200, 3e-4), going to (0, 500, 6e-4). The chord runs 3e-4 across the loft and its
    /// rail leads it by 300, a lean of a million: more than the kept move carries within the
    /// tolerance (`leans_well`: `8.9e-16 * 300 * 500 * 3e-4 = 4e-14` against
    /// `9e-8 * 2.5e-7 = 2.25e-14`), so the station is turned. The direction is a unit vector
    /// only to the last bit (its length is 1 + 5e-19), which leaves the chord's part across
    /// it, (-2e-7, 0, 3e-4), 2e-16 along it, and the chord's own measure of that part (its dot
    /// with the part's unit way) 4.4e-7 of it short of the part's length. With the turn's size
    /// and lean divided by that length the second guided point landed `300 * 4.4e-7 = 1.33e-4`
    /// off its rail's point, 500 times the tolerance; divided by the chord's own measure it
    /// lands within the tolerance, here and stretched.
    #[test]
    fn rails_almost_in_line_land_their_second_guided_point_when_the_station_turns() {
        let o = p(0.0, 0.0, 0.0);
        let x0 = [plane(o, Vec3::X)];
        let dir = Vec3::new(1e-9, 1.0, 0.0);
        let (g, r) = (p(0.0, 200.0, 3e-4), p(0.0, 500.0, 6e-4));
        let pairs = [(o, o), (g, r)];
        let size = 250.0;
        for fit in [RailFit::Scale, RailFit::Stretch] {
            assert!(
                !guarantee_holds(&pairs, &x0, o, dir, fit, size),
                "{fit:?}: kept"
            );
            let m = station_map(&pairs, &x0, o, dir, fit, size).unwrap();
            let miss = m.apply(g).distance(r);
            assert!(
                miss <= FLAT * size,
                "{fit:?}: {:?} is {miss:e} off",
                m.apply(g)
            );
            assert_eq!(m.apply(o).distance(o), 0.0, "{fit:?}: {:?}", m.apply(o));
        }
    }

    /// A kept move's bounds are on the move, and the point it gives is then stored in
    /// coordinates (module docs, "What a kept move guarantees"). The plane x = 3 y through
    /// (3 * 2^20, 2^20, 0), the loft along z and of size 2^-10 (a tolerance of 9.8e-13), the
    /// station scaled 1.5 about that point, so `slack` is 4.9e-12. The plane's point 2^-31
    /// times (3, 1, 0) from it, one step of the x coordinate there, goes 1.5 times as far: 4.5
    /// steps in x, which no coordinate holds, and 3 steps of y, which one does. So the stored
    /// point is half a step of x (2.3e-10) from the point the move gives and
    /// `2.3e-10 / sqrt(10) = 7.4e-11` off the plane: past `3 slack` (1.5e-11), and within
    /// `3 slack` and the stored point's rounding (3.7e-10).
    #[test]
    fn a_kept_plane_far_from_the_origin_is_kept_to_its_coordinates_rounding() {
        // 2^-31, a step of a coordinate from 2^21 to 2^22; 2^-10; 2^20
        let step = 1.0 / 2_147_483_648.0;
        let size = 1.0 / 1024.0;
        let o = p(3.0 * 1_048_576.0, 1_048_576.0, 0.0);
        let planes = [plane(o, Vec3::new(1.0, -3.0, 0.0).unitize().unwrap())];
        let chord = Vec3::new(3.0, 1.0, 0.0) * (0.25 * size);
        let pairs = [(o, o), (o + chord, o + chord * 1.5)];
        let kept = super::decide(&pairs, &planes, o, Vec3::Z, RailFit::Scale, size).unwrap();
        let (k1, k2) = (kept.sizing.k1, kept.sizing.k2);
        assert!(
            (k1 - 1.5).abs() <= 1e-12 && (k2 - 1.5).abs() <= 1e-12,
            "{k1} {k2}"
        );
        let slack = 2.0 * FLAT * size * 2.5;
        let m = kept.map();
        for (g, r) in pairs {
            let miss = m.apply(g).distance(r);
            assert!(miss <= slack + 4.0 * FLAT * size + stored(r), "{miss:e}");
        }
        let x = o + Vec3::new(3.0, 1.0, 0.0) * step;
        // in the plane, to the last bit of its normal
        assert!(planes[0].height(x).abs() <= f64::EPSILON * step, "{x:?}");
        let moved = m.apply(x);
        assert_eq!(moved.y, o.y + 1.5 * step, "{moved:?}");
        let off = planes[0].height(moved).abs();
        let half_a_step = 0.5 * step / 10.0_f64.sqrt();
        assert!((off - half_a_step).abs() <= 1e-3 * half_a_step, "{off:e}");
        assert!(off > 3.0 * slack, "{off:e} against {:e}", 3.0 * slack);
        assert!(off <= 3.0 * slack + stored(moved), "{off:e}");
    }

    /// Sizes the move cannot carry within the tolerance turn the station (module docs, "A large
    /// size"), on the plane x = 0 with the loft along y and a loft's size of 10 (a tolerance of
    /// 1e-8): a chord of 1.2e-5 along z sized to 6 (5e5 times) is kept and lands; sized to 15
    /// (1.25e6 times, past the 7.5e5 a reach of 15 carries) the station is turned.
    #[test]
    fn sizes_the_move_cannot_carry_turn_the_station() {
        let o = p(0.0, 0.0, 0.0);
        let x0 = [plane(o, Vec3::X)];
        for (r, kept) in [(p(0.0, 0.0, 6.0), true), (p(0.0, 0.0, 15.0), false)] {
            let pairs = [(o, o), (p(0.0, 0.0, 1.2e-5), r)];
            let got = guarantee_holds(&pairs, &x0, p(1.0, 0.0, 1.0), Vec3::Y, RailFit::Scale, SIZE);
            assert_eq!(got, kept, "to {r:?}");
        }
    }

    /// A guided point a hair off the kept plane x = 0 its rail lies in, within the tolerance
    /// `side_planes` keeps a plane to (1e-8 for a loft's size of 10), keeps the plane (module
    /// docs, "Why it lands"): the rails' chord (0, 0, 3) to (0, 0, 6) sizes the station 2
    /// along z, and the way across the plane, which neither chord runs, takes that size scaled
    /// and keeps 1 stretched. So (h, 0, 3) lands at (2 h, 0, 6) scaled, `2 h` off its rail's
    /// point and within `slack` (`2e-8 * 3`), and at (h, 0, 6) stretched; the plane maps into
    /// itself either way. A point 2.5e-8 off, past twice the tolerance, runs that way and turns.
    #[test]
    fn a_guided_point_a_hair_off_a_kept_plane_keeps_it() {
        let o = p(0.0, 0.0, 0.0);
        let x0 = [plane(o, Vec3::X)];
        let r = p(0.0, 0.0, 6.0);
        let middle = p(1.0, 0.0, 1.0);
        for h in [0.9e-8, 1.5e-8] {
            let g = p(h, 0.0, 3.0);
            let pairs = [(o, o), (g, r)];
            for (fit, x) in [(RailFit::Scale, 2.0 * h), (RailFit::Stretch, h)] {
                assert!(
                    guarantee_holds(&pairs, &x0, middle, Vec3::Y, fit, SIZE),
                    "{h} {fit:?}: turned"
                );
                let m = station_map(&pairs, &x0, middle, Vec3::Y, fit, SIZE).unwrap();
                assert_eq!(m.apply(g).distance(p(x, 0.0, 6.0)), 0.0, "{:?}", m.apply(g));
                assert_eq!(m.apply(p(0.0, 4.0, -7.0)).x, 0.0, "{h} {fit:?}: left x = 0");
            }
        }
        let pairs = [(o, o), (p(2.5e-8, 0.0, 3.0), r)];
        assert!(!guarantee_holds(
            &pairs,
            &x0,
            middle,
            Vec3::Y,
            RailFit::Scale,
            SIZE
        ));
    }

    /// Two kept planes through the loft's line y, x = 0 and the plane of normal (1, 0, t),
    /// crossing at about `t` rad, a rail along y and one in x = 0 taking the guided point
    /// (0, 0, 3) to (0, 0, 4.5): the station is scaled 1.5 about the origin and keeps both
    /// planes at every angle. At 9e-4 the planes cross too closely to be sized along each
    /// (`crosses_well`), at 1e-3 they cross well but cannot carry a size of 1.5 (`sizes_well`
    /// asks about 1.2e-3), at 1e-2 they can: the first two are sized along x = 0 and its normal,
    /// the third along each plane, and all three keep the planes, so keeping does not jump
    /// back and forth with the angle.
    #[test]
    fn planes_crossing_at_a_small_angle_keep_a_station_at_every_angle() {
        let o = p(0.0, 0.0, 0.0);
        let g = p(0.0, 0.0, 3.0);
        let pairs = [(o, o), (g, p(0.0, 0.0, 4.5))];
        for t in [9e-4, 1e-3, 1e-2] {
            let planes = [
                plane(o, Vec3::X),
                plane(o, Vec3::new(1.0, 0.0, t).unitize().unwrap()),
            ];
            assert!(
                guarantee_holds(
                    &pairs,
                    &planes,
                    p(1.0, 0.0, 1.0),
                    Vec3::Y,
                    RailFit::Scale,
                    SIZE
                ),
                "{t}: turned"
            );
            // sized along planes crossing at 1e-2 the move rounds to about `4 EPSILON 3 / t^2`,
            // 2.7e-11, so the values are asked to 1e-10 (the tolerance is 1e-8)
            let m = super::kept_map(&pairs, &planes, o, Vec3::Y, RailFit::Scale, SIZE).unwrap();
            let miss = m.apply(g).distance(pairs[1].1);
            assert!(miss <= 1e-10, "{t}: {:?}", m.apply(g));
            // (-2t, 5, 2) lies in the second plane and goes to (-3t, 5, 3), still in it
            let x = m.apply(p(-2.0 * t, 5.0, 2.0));
            assert!(x.distance(p(-3.0 * t, 5.0, 3.0)) <= 1e-10, "{t}: {x:?}");
            assert!(planes[1].height(x).abs() <= 1e-10, "{t}: {x:?}");
        }
    }

    /// Values the decision cannot use keep nothing, and nothing panics: a loft's size of zero,
    /// negative or not finite, a plane's normal of no length, a loft's direction of no length,
    /// a point not finite.
    #[test]
    fn values_the_decision_cannot_use_keep_nothing() {
        let o = p(0.0, 0.0, 0.0);
        let x0 = [plane(o, Vec3::X)];
        let two = [(o, o), (p(2.0, 0.0, 3.0), p(3.0, 0.0, 6.0))];
        let one = [(p(0.0, 0.0, 8.0), p(0.0, 1.0, 4.5))];
        let middle = p(6.0, 0.0, 0.0);
        for pairs in [&two[..], &one[..]] {
            assert!(super::decide(pairs, &x0, middle, Vec3::Y, RailFit::Scale, SIZE).is_some());
            for size in [0.0, -1.0, f64::NAN, f64::INFINITY] {
                assert!(
                    super::decide(pairs, &x0, middle, Vec3::Y, RailFit::Scale, size).is_none(),
                    "a loft's size of {size} kept a plane"
                );
            }
            let flat = [plane(o, Vec3::ZERO)];
            assert!(super::decide(pairs, &flat, middle, Vec3::Y, RailFit::Scale, SIZE).is_none());
            for dir in [Vec3::ZERO, Vec3::new(f64::NAN, 1.0, 0.0)] {
                assert!(
                    super::decide(pairs, &x0, middle, dir, RailFit::Scale, SIZE).is_none(),
                    "a direction {dir:?} kept a plane"
                );
            }
        }
        let lost = [(o, o), (p(f64::NAN, 0.0, 3.0), p(3.0, 0.0, 6.0))];
        assert!(super::decide(&lost, &x0, middle, Vec3::Y, RailFit::Scale, SIZE).is_none());
        assert!(super::decide(&one, &[], middle, Vec3::Y, RailFit::Scale, SIZE).is_none());
    }

    /// A caller's planes are checked: a normal of length 2 and planes in three directions are
    /// refused with their own words, not moved wrongly or misnamed.
    #[test]
    fn a_callers_planes_are_checked() {
        let pairs = [(p(0.0, 0.0, 8.0), p(0.0, 1.0, 4.5))];
        let middle = p(6.0, 0.0, 0.0);
        let o = p(0.0, 0.0, 0.0);
        let long = [plane(o, Vec3::X * 2.0)];
        let three = [plane(o, Vec3::X), plane(o, Vec3::Z), plane(o, Vec3::Y)];
        for (planes, words) in [
            (&long[..], "a plane a loft keeps has a unit normal"),
            (
                &three[..],
                "the planes a loft keeps run in one or two directions",
            ),
        ] {
            let got = move_rail_station(&[], &pairs, middle, Vec3::Y, RailFit::Scale, SIZE, planes);
            let Err(err) = got else {
                unreachable!("{planes:?} were taken");
            };
            assert!(format!("{err:?}").contains(words), "{err:?}");
        }
    }

    /// A caller's direction within the unit-length check but not a unit vector to the last bit
    /// (from a review): the kept plane x = 0, a loft's size of 10, the direction
    /// (0, 1 + 4e-10, 0), both guided points staying on their rails, the origin and
    /// (0, 1, 2e-5). Read with that direction the chord's part across it is (0, -8e-10, 2e-5),
    /// 2e-5 long (above the turn's 1e-5), but the chord measures it -2e-5, so the turn refused
    /// "come together". Taken as its unit vector the direction is y, the chord runs 2e-5 across
    /// it, and the station is kept in place, as with y itself.
    #[test]
    fn a_callers_direction_a_hair_off_unit_length_moves_as_its_unit_vector() {
        let o = p(0.0, 0.0, 0.0);
        let x0 = [plane(o, Vec3::X)];
        let g = p(0.0, 1.0, 2e-5);
        let pairs = [(o, o), (g, g)];
        let line = SectionCurve {
            degree: 1,
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![[0.0, 1.0, 2e-5, 1.0], [0.0, 3.0, 1.0, 1.0]],
        };
        for dir in [Vec3::Y, Vec3::new(0.0, 1.0 + 4e-10, 0.0)] {
            for fit in [RailFit::Scale, RailFit::Stretch] {
                let got =
                    move_rail_station(std::slice::from_ref(&line), &pairs, o, dir, fit, SIZE, &x0);
                let Ok(moved) = got else {
                    unreachable!("{dir:?} {fit:?}: {got:?}");
                };
                let [curve] = &moved[..] else {
                    unreachable!("{dir:?} {fit:?}: {moved:?}");
                };
                for (a, b) in curve.points.iter().zip(&line.points) {
                    let off = p(a[0], a[1], a[2]).distance(p(b[0], b[1], b[2]));
                    assert!(off <= 1e-12, "{dir:?} {fit:?}: {a:?} for {b:?}");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
