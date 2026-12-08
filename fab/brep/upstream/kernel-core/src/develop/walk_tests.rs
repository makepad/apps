
    use super::*;
    use crate::develop::chart::Chart;
    use crate::develop::flat::certify_flat;
    use crate::develop::test_surfaces::*;
    use crate::eval::{Curve2, Frame, Surface};
    use crate::kernel::Kernel;
    use crate::math::{det, Vec2};
    use crate::nurbs::math::gamma;
    use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2};

    const TARGET: f64 = 1e-6;
    const AL: f64 = 0.4;

    fn unit() -> [[f64; 2]; 2] {
        [[0.0, 1.0], [0.0, 1.0]]
    }

    fn line(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
        }
    }

    /// The four lines of the rectangle (u0, v0) -> (u1, v0) -> (u1, v1) -> (u0, v1) -> (u0, v0).
    fn rect(u0: f64, u1: f64, v0: f64, v1: f64) -> Vec<Curve2> {
        vec![
            line([u0, v0], [u1, v0]),
            line([u1, v0], [u1, v1]),
            line([u1, v1], [u0, v1]),
            line([u0, v1], [u0, v0]),
        ]
    }

    /// The angle of `right_cone()`'s parameter u.
    fn theta(u: f64) -> f64 {
        det::atan2(
            2.0 * u * (1.0 - u) * FRAC_1_SQRT_2 + u * u,
            (1.0 - u) * (1.0 - u) + 2.0 * u * (1.0 - u) * FRAC_1_SQRT_2,
        )
    }

    fn std_frame() -> Frame {
        Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    /// The length of an edge's chord, from its first span's start to its last span's end.
    fn chord(e: &DevelopedEdge) -> f64 {
        let (Some(first), Some(last)) = (e.spans.first(), e.spans.last()) else {
            return 0.0;
        };
        (last.p[1] - first.p[0]).length()
    }

    fn start() -> Pose {
        Pose::at(Vec2::ZERO, 0.0)
    }

    /// Test 1's loop: the expected chords of the four edges on the cone of half angle AL.
    fn expected_chords() -> [f64; 4] {
        let phi = (theta(0.9) - theta(0.1)) * det::sin(AL);
        let rho = |v: f64| (1.0 + 2.0 * v * det::tan(AL)) / det::sin(AL);
        let slant = 1.2 / det::cos(AL);
        [
            2.0 * rho(0.2) * det::sin(phi / 2.0),
            slant,
            2.0 * rho(0.8) * det::sin(phi / 2.0),
            slant,
        ]
    }

    /// A loop of a cone's sector closes onto its start, its edges' chords the closed forms.
    #[test]
    fn a_cones_loop_closes_onto_its_sector() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let w = walk_face(
            &k,
            &flat,
            0.0,
            &[rect(0.1, 0.9, 0.2, 0.8)],
            &start(),
            TARGET,
        )
        .unwrap();
        assert_eq!(w.loops.len(), 1);
        let l = &w.loops[0];
        assert_eq!(l.edges.len(), 4);
        assert!(l.closure <= 2.0 * TARGET);
        for (e, want) in l.edges.iter().zip(expected_chords()) {
            assert!((chord(e) - want).abs() <= 2.0 * e.bound + gamma(64) * 8.0);
        }
    }

    /// A loop whose second pcurve starts two units in the last place off the first's end closes.
    #[test]
    fn a_loop_whose_ends_differ_by_rounding_closes() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let mut lp = rect(0.1, 0.9, 0.2, 0.8);
        lp[1] = line([f64::from_bits(0.9f64.to_bits() + 2), 0.2], [0.9, 0.8]);
        let w = walk_face(&k, &flat, 0.0, &[lp], &start(), TARGET).unwrap();
        assert!(w.loops[0].closure <= 2.0 * TARGET);
        for (e, want) in w.loops[0].edges.iter().zip(expected_chords()) {
            assert!((chord(e) - want).abs() <= 2.0 * e.bound + gamma(64) * 8.0);
        }
    }

    /// A loop round a cone's apex is open: the holonomy turns by 2 pi (sqrt 2 - 1) about the apex.
    #[test]
    fn a_loop_round_an_apex_is_open() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &double_cone_cover(), [[-1.0, 1.0], [-1.0, 1.0]]).unwrap();
        let lp = vec![
            line([0.5, -0.5], [0.5, 0.5]),
            line([0.5, 0.5], [-0.5, 0.5]),
            line([-0.5, 0.5], [-0.5, -0.5]),
            line([-0.5, -0.5], [0.5, -0.5]),
        ];
        let err = walk_face(&k, &flat, 0.0, &[lp], &start(), TARGET).unwrap_err();
        let Some(DevelopFailure::LoopOpen { index, gap, turn }) = err.develop_failure() else {
            panic!("expected LoopOpen, got {err:?}");
        };
        let c = det::sin(PI * (SQRT_2 - 1.0));
        assert_eq!(*index, 0);
        assert!(SQRT_2 * c - 4.0 * TARGET <= *gap && *gap <= SQRT_2 * c + gamma(64) * 4.0);
        assert!(0.0 < *turn && *turn <= 2.0 * c + gamma(64) * 4.0);
    }

    /// A hole is placed from the anchor: its first point is the chart's point of its parameters.
    #[test]
    fn a_hole_is_placed_from_the_anchor() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let hole = vec![
            line([0.4, 0.4], [0.4, 0.6]),
            line([0.4, 0.6], [0.6, 0.6]),
            line([0.6, 0.6], [0.6, 0.4]),
            line([0.6, 0.4], [0.4, 0.4]),
        ];
        let outer = rect(0.1, 0.9, 0.2, 0.8);
        let w = walk_face(&k, &flat, 0.0, &[outer, hole], &start(), TARGET).unwrap();
        assert!(w.loops[0].closure <= 2.0 * TARGET);
        assert!(w.loops[1].closure <= 4.0 * TARGET);
        let surface = Surface::Cone {
            frame: std_frame(),
            radius_at_origin: 1.0,
            half_angle: AL,
        };
        let c = Chart::of(&surface, 0.0).unwrap();
        let p_hole = c.point([theta(0.4), 0.8]).unwrap();
        let p_outer = c.point([theta(0.1), 0.4]).unwrap();
        let first = |i: usize| w.loops[i].edges[0].spans[0].p[0];
        let got = (first(1) - first(0)).length();
        let want = (p_hole - p_outer).length();
        let slack = w.loops[0].edges[0].bound + w.loops[1].edges[0].bound + gamma(64) * 8.0;
        assert!((got - want).abs() <= slack);
    }

    /// What cannot be walked is refused: no loop, a pcurve off the cells, one not clamped, a
    /// target not positive.
    #[test]
    fn what_cannot_be_walked_is_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let kind = |r: Result<WalkedFace>| r.unwrap_err().develop_failure().copied();
        assert!(matches!(
            kind(walk_face(&k, &flat, 0.0, &[], &start(), TARGET)),
            Some(DevelopFailure::NoLoops)
        ));
        assert!(matches!(
            kind(walk_face(&k, &flat, 0.0, &[vec![]], &start(), TARGET)),
            Some(DevelopFailure::NoLoops)
        ));
        let off = vec![line([0.5, 0.5], [1.5, 0.5])];
        assert!(matches!(
            kind(walk_face(&k, &flat, 0.0, &[off], &start(), TARGET)),
            Some(DevelopFailure::OffSurface { .. })
        ));
        let unclamped = vec![Curve2::Spline {
            knots: vec![0.0, 0.5, 1.0, 1.5],
            points: vec![[0.0, 0.0], [1.0, 1.0]],
        }];
        assert!(matches!(
            kind(walk_face(&k, &flat, 0.0, &[unclamped], &start(), TARGET)),
            Some(DevelopFailure::NotSpline)
        ));
        assert!(matches!(
            kind(walk_face(
                &k,
                &flat,
                0.0,
                &[rect(0.1, 0.9, 0.2, 0.8)],
                &start(),
                0.0
            )),
            Some(DevelopFailure::NotFinite)
        ));
    }

    /// A stand carried a rounding away widens its point by at most its length, and keeps its frame.
    #[test]
    fn a_stand_carried_a_rounding_away_widens_by_its_length() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let w = walk_face(
            &k,
            &flat,
            0.0,
            &[rect(0.1, 0.9, 0.2, 0.8)],
            &start(),
            TARGET,
        )
        .unwrap();
        let anchor = w.anchor;
        let to = [f64::from_bits(0.1f64.to_bits() + 2), 0.2, 1.0];
        let s = carry(
            &k,
            &flat,
            0.0,
            &anchor,
            to,
            TARGET,
            Join::Connect { level: None },
        )
        .unwrap()
        .joined()
        .unwrap()
        .stand;
        let widen = mid_rad(s.pose.point).1 - mid_rad(anchor.pose.point).1;
        assert!(widen <= 4.0 * f64::EPSILON * 0.1 * 2.5);
        assert!(s.slack > 0.0);
        assert_eq!(s.frame, anchor.frame);
    }

    /// A loop's edges each certify at the level, and the heading one edge hands on is carried by
    /// the level's bound, not by a per-edge share.
    #[test]
    fn an_edges_heading_is_carried_by_the_level_not_a_share() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let w = walk_face(&k, &flat, 0.0, &[rect(0.1, 0.9, 0.2, 0.8)], &start(), 1e-9).unwrap();
        for e in &w.loops[0].edges {
            assert!(e.bound <= 1e-9);
        }
        assert!(w.loops[0].closure <= 2e-9);
    }

    /// A loop whose third edge is reversed does not join its second edge's end: refused at that gap.
    #[test]
    fn a_mis_joined_loop_is_refused_at_its_gap() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let mut lp = rect(0.1, 0.9, 0.2, 0.8);
        lp[2] = line([0.1, 0.8], [0.9, 0.8]);
        let err = walk_face(&k, &flat, 0.0, &[lp], &start(), TARGET).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::VertexGap {
                loop_index: 0,
                edge: 2,
                ..
            })
        ));
    }

    /// A join whose segment passes the double cone's apex (0, 0) is refused Singular, not a gap.
    #[test]
    fn a_join_across_a_singular_point_is_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &double_cone_cover(), [[-1.0, 1.0], [-1.0, 1.0]]).unwrap();
        let mut lp = rect(-0.9, 0.9, -0.9, 0.9);
        lp[2] = line([-0.9, -0.9], [-0.9, 0.9]);
        let err = walk_face(&k, &flat, 0.0, &[lp], &start(), TARGET).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::Singular { .. })
        ));
    }

    /// A join refused on its own is the loop's refusal at the finest level, not a short level that
    /// the next level could cure.
    #[test]
    fn a_join_refusal_is_not_a_short_level() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let mut lp = rect(0.1, 0.9, 0.2, 0.8);
        lp[2] = line([0.1, 0.8], [0.9, 0.8]);
        let edges = lp
            .iter()
            .map(|c| {
                let (controls, interval) = ends(c).unwrap();
                let on = read_edge(&k, &flat, 0.0, c, interval).unwrap();
                let frames = on.frames().unwrap();
                ReadEdge {
                    on,
                    controls,
                    frames,
                    interval,
                }
            })
            .collect();
        let lp = ReadLoop { index: 0, edges };
        let anchor = Stand {
            ctrl: lp.edges[0].controls[0],
            frame: lp.edges[0].frames[0],
            slack: 0.0,
            pose: start(),
        };
        let err = chain_at(&k, &flat, 0.0, &lp, &anchor, TARGET, MAX_LEVEL).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::VertexGap { edge: 2, .. })
        ));
    }

    /// A loop's own join past its room but within the target is a short level, not a refusal: a
    /// finer level widens the room and may close it.
    #[test]
    fn a_join_past_its_room_within_target_is_a_short_level() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let w = walk_face(
            &k,
            &flat,
            0.0,
            &[rect(0.1, 0.9, 0.2, 0.8)],
            &start(),
            TARGET,
        )
        .unwrap();
        let to = [0.1 + 1e-9, 0.2, 1.0];
        match carry(
            &k,
            &flat,
            0.0,
            &w.anchor,
            to,
            1e-12,
            Join::Own {
                loop_index: 0,
                edge: 1,
                at: 0.1,
                target: TARGET,
            },
        ) {
            Ok(Carry::Short(e)) => assert!(matches!(
                e.develop_failure(),
                Some(DevelopFailure::NotCertified { .. })
            )),
            _ => panic!("a join past its room within the target was not a short level"),
        }
        let past = carry(
            &k,
            &flat,
            0.0,
            &w.anchor,
            to,
            1e-12,
            Join::Own {
                loop_index: 0,
                edge: 1,
                at: 0.1,
                target: 1e-10,
            },
        );
        assert!(matches!(
            past.err().and_then(|e| e.develop_failure().copied()),
            Some(DevelopFailure::VertexGap { edge: 1, .. })
        ));
    }

    /// A hole whose anchor segment passes the double cone's apex is refused Singular: the segment's
    /// box holds a cell whose normal is not proved non-zero.
    #[test]
    fn a_hole_whose_anchor_segment_passes_a_singular_point_is_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &double_cone_cover(), [[-1.0, 1.0], [-1.0, 1.0]]).unwrap();
        let outer = rect(-0.9, 0.9, -0.9, 0.9);
        let hole = vec![
            line([0.5, 0.5], [0.6, 0.5]),
            line([0.6, 0.5], [0.6, 0.6]),
            line([0.6, 0.6], [0.5, 0.6]),
            line([0.5, 0.6], [0.5, 0.5]),
        ];
        let err = walk_face(&k, &flat, 0.0, &[outer, hole], &start(), TARGET).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::Singular { .. })
        ));
    }

    /// A closed hole of one quadratic pcurve, round the parameter point (0.5, 0.5), starting and
    /// ending at (0.6, 0.5): its tangent there is vertical.
    fn curved_hole() -> Vec<Curve2> {
        vec![Curve2::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0],
            points: vec![
                [0.6, 0.5],
                [0.6, 0.6],
                [0.4, 0.6],
                [0.4, 0.4],
                [0.6, 0.4],
                [0.6, 0.5],
            ],
        }]
    }

    /// A segment leaving a curved hole transversally builds: its hole's start is reached along it.
    #[test]
    fn a_segment_leaving_a_curved_hole_transversally_builds() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &double_cone_cover(), [[-1.0, 1.0], [-1.0, 1.0]]).unwrap();
        let outer = vec![
            line([0.9, 0.5], [0.9, 0.9]),
            line([0.9, 0.9], [0.2, 0.9]),
            line([0.2, 0.9], [0.2, 0.2]),
            line([0.2, 0.2], [0.9, 0.2]),
            line([0.9, 0.2], [0.9, 0.5]),
        ];
        let w = walk_face(&k, &flat, 0.0, &[outer, curved_hole()], &start(), TARGET).unwrap();
        assert_eq!(w.loops.len(), 2);
    }

    /// A segment tangent to a curved hole at its start is refused as a crossing: the pcurve runs
    /// along the segment there.
    #[test]
    fn a_segment_tangent_to_a_curved_hole_is_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &double_cone_cover(), [[-1.0, 1.0], [-1.0, 1.0]]).unwrap();
        let outer = vec![
            line([0.6, 0.9], [0.2, 0.9]),
            line([0.2, 0.9], [0.2, 0.2]),
            line([0.2, 0.2], [0.9, 0.2]),
            line([0.9, 0.2], [0.9, 0.9]),
            line([0.9, 0.9], [0.6, 0.9]),
        ];
        let err = walk_face(&k, &flat, 0.0, &[outer, curved_hole()], &start(), TARGET).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::SegmentCrossesLoop { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
