
    use super::*;

    /// A 45° cone opening upwards about (0, 0) from z = -4, as a chamfer round a hole of radius 4
    /// at z = 0 leaves it.
    fn countersink() -> GapCone {
        GapCone {
            apex: Vec3::new(0.0, 0.0, -4.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            half: std::f64::consts::FRAC_PI_4,
        }
    }

    #[test]
    fn a_line_meets_the_cone_where_it_crosses_and_grazes() {
        let c = countersink();
        // The top (z = 2) and a wall at y = 4 meet in a line crossing the cone at r = 6.
        let hits = c.line_hits(Vec3::new(0.0, 4.0, 2.0), Vec3::new(1.0, 0.0, 0.0), 1e-9);
        assert_eq!(hits.len(), 2, "{hits:?}");
        for h in &hits {
            assert!((h.x.abs() - 20.0_f64.sqrt()).abs() < 1e-9, "{h:?}");
        }
        // At z = 0 the wall grazes the cone's circle of radius 4.
        let graze = c.line_hits(Vec3::new(0.0, 4.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 1e-9);
        assert!(
            !graze.is_empty()
                && graze
                    .iter()
                    .all(|p| p.distance(Vec3::new(0.0, 4.0, 0.0)) < 1e-6),
            "{graze:?}"
        );
        // A line across the axis through the apex touches the nappe at the apex alone: once.
        let apex = c.line_hits(Vec3::new(-3.0, 0.0, -4.0), Vec3::new(1.0, 0.0, 0.0), 1e-9);
        assert_eq!(apex.len(), 1, "{apex:?}");
        assert!(
            apex[0].distance(Vec3::new(0.0, 0.0, -4.0)) < 1e-9,
            "{apex:?}"
        );
    }

    /// Points of a rational quadratic arc at 21 even steps.
    fn arc_points(arc: &ConicArc) -> Vec<Vec3> {
        (0..=20)
            .map(|i| {
                let t = f64::from(i) / 20.0;
                let basis = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
                let mut hom = [0.0; 4];
                for (row, bi) in arc.iter().zip(basis) {
                    for (h, x) in hom.iter_mut().zip(row) {
                        *h += bi * x;
                    }
                }
                Vec3::new(hom[0] / hom[3], hom[1] / hom[3], hom[2] / hom[3])
            })
            .collect()
    }

    /// The cone x² + y² = z² (apex at the origin, axis +z) cut by the plane z = x + 1, a
    /// parabola, from (0, -1, 1) to (4, 3, 5): the tangent at the start points away from the
    /// chord (its dot with it is -4), so a sense taken from the chord turns it the wrong way.
    #[test]
    fn an_end_tangent_pointing_away_from_the_chord_still_gives_the_arc() {
        let c = GapCone {
            apex: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            half: std::f64::consts::FRAC_PI_4,
        };
        let n = Vec3::new(-1.0, 0.0, 1.0) * (1.0 / 2.0_f64.sqrt());
        let (a, b) = (Vec3::new(0.0, -1.0, 1.0), Vec3::new(4.0, 3.0, 5.0));
        let arc = c.section(n, a, b, 1e-9).expect("a section");
        let pts = arc_points(&arc);
        assert!(arc[1][3] > 0.0, "a positive middle weight");
        for p in &pts {
            assert!(
                c.on_wall(*p, 1e-9) && (p.z - p.x - 1.0).abs() < 1e-9,
                "{p:?}"
            );
        }
        assert!(pts[0].distance(a) < 1e-12 && pts[20].distance(b) < 1e-12);
    }

    #[test]
    fn a_wall_parallel_to_the_axis_cuts_the_cone_in_an_exact_hyperbola() {
        let c = countersink();
        // The wall y = 4 from where it grazes the cone (0, 4, 0) up to the top z = 2.
        let (a, b) = (
            Vec3::new(0.0, 4.0, 0.0),
            Vec3::new(20.0_f64.sqrt(), 4.0, 2.0),
        );
        let arc = c
            .section(Vec3::new(0.0, 1.0, 0.0), a, b, 1e-9)
            .expect("a section");
        for i in 0..=20 {
            let t = f64::from(i) / 20.0;
            let basis = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
            let mut hom = [0.0; 4];
            for (row, bi) in arc.iter().zip(basis) {
                for (h, x) in hom.iter_mut().zip(row) {
                    *h += bi * x;
                }
            }
            let p = Vec3::new(hom[0] / hom[3], hom[1] / hom[3], hom[2] / hom[3]);
            assert!(c.on_wall(p, 1e-9) && (p.y - 4.0).abs() < 1e-9, "{p:?}");
        }
    }

    #[test]
    fn a_corner_moves_the_way_the_deleted_face_lay() {
        let p = Vec3::new(0.0, 0.0, 0.0);
        let (left, right) = (Vec3::new(-2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0));
        // the deleted face's corners lie on the right: the corner goes right
        let deleted = [Vec3::new(1.0, 1.0, 0.0), Vec3::new(3.0, -1.0, 0.0)];
        assert_eq!(corners_ahead(p, &[left, right], &deleted), vec![right]);
        // with no deleted corners, or none ahead, every corner stays a candidate
        assert_eq!(corners_ahead(p, &[left, right], &[]), vec![left, right]);
        let above = [Vec3::new(0.0, 5.0, 0.0)];
        assert_eq!(corners_ahead(p, &[left, right], &above), vec![left, right]);
    }

    #[test]
    fn two_countersink_ends_meet_halfway_between_them() {
        let a = countersink();
        let b = GapCone {
            apex: Vec3::new(2.5, 0.0, -4.0),
            ..a
        };
        let (n, d) = a.meeting(&b, 1e-9).expect("a meeting plane");
        assert!(
            (n.x - 1.0).abs() < 1e-12 && (d - 1.25).abs() < 1e-12,
            "{n:?} {d}"
        );
        assert!(a.meeting(&a, 1e-9).is_none());
        let tilted = GapCone {
            apex: Vec3::new(2.5, 0.0, -3.0),
            ..a
        };
        assert!(a.meeting(&tilted, 1e-9).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
