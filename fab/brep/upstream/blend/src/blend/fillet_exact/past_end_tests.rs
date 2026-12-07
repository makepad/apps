
    use super::*;

    /// The enclosures of cos and sin hold the values at 10,001 points of spans across the
    /// extremes and the turns (sampled: a check of the construction, not its proof).
    #[test]
    fn cos_sin_holds_every_value_in_the_span() {
        for (lo, hi) in [
            (-0.3, 0.4),
            (1.2, 2.0),
            (3.0, 3.3),
            (-1.7, -1.4),
            (4.6, 4.8),
            (-6.4, -6.2),
        ] {
            let (c, s) = cos_sin(Ivl::new(lo, hi)).unwrap();
            for i in 0..=10_000 {
                let t = lo + (hi - lo) * f64::from(i) / 10_000.0;
                assert!(c.lo <= det::cos(t) && det::cos(t) <= c.hi, "cos {t}");
                assert!(s.lo <= det::sin(t) && det::sin(t) <= s.hi, "sin {t}");
            }
        }
        assert!(cos_sin(Ivl::new(0.0, 2.0)).is_none());
    }

    fn axis_frame() -> FaceChart {
        let q = BlendQuadric {
            kind: QuadricKind::Cylinder,
            point: Point3::new(0.0, 0.0, 0.0),
            dir: Vec3::new(0.0, 0.0, 1.0),
            radius: 1.0,
            side: 1.0,
            ..BlendQuadric::default()
        };
        FaceChart::cylinder(
            &q,
            Point3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            0.5,
        )
        .unwrap()
    }

    /// The angle about the axis of the world point `(x, y)` in the chart's own frame.
    fn chart_angle(chart: &FaceChart, x: f64, y: f64) -> f64 {
        let FaceChart::Cylinder { u, v, .. } = chart else {
            panic!("not a cylinder")
        };
        let p = ivec(Vec3::new(x, y, 0.0));
        det::atan2(idot(p, *v).mid(), idot(p, *u).mid())
    }

    /// A box clear of the axis has the angle range its corners span, across the turn too.
    #[test]
    fn a_box_off_the_axis_is_seen_within_its_corners_angles() {
        let chart = axis_frame();
        // a box whose angles about the axis run either side of the chart's own half turn
        let back = chart_angle(&chart, -1.0, 0.0);
        let (bc, bs) = (det::cos(back), det::sin(back));
        let bx = [
            Ivl::new(1.5 * bc - 0.5, 1.5 * bc + 0.5),
            Ivl::new(1.5 * bs - 0.5, 1.5 * bs + 0.5),
            Ivl::new(3.0, 4.0),
        ];
        let (s, h) = chart.coordinates(bx).unwrap();
        let s = s.unwrap();
        for (x, y) in [
            (bx[0].lo, bx[1].lo),
            (bx[0].lo, bx[1].hi),
            (bx[0].hi, bx[1].lo),
            (bx[0].hi, bx[1].hi),
        ] {
            let t = chart_angle(&chart, x, y);
            assert!(meets(true, Some(s), Ivl::new(t, t)), "{t} in {s:?}");
        }
        let front = chart_angle(&chart, 1.0, 0.0);
        assert!(!meets(true, Some(s), Ivl::new(front, front)));
        assert!(h.lo <= 3.0 && h.hi >= 4.0);
        let around = [Ivl::new(-1.0, 1.0), Ivl::new(-1.0, 1.0), Ivl::new(0.0, 1.0)];
        assert_eq!(chart.coordinates(around).unwrap().0, None);
    }

    /// The certificate on a unit square of the plane z = 0, the balls of radius 0.5 above it
    /// touching the plane x = 0.3: their centres are (0.3, y, 0.5), y in [0, 1]. Against the
    /// plane through (0, -d, 0) facing -y, the nearest lies -d from it: proven past a margin
    /// of 1e-3 for d = 0.01; not for d = 0.0009 (the ball at y = 0 lies within the margin, a
    /// near miss) nor for d = -0.5 (the plane cuts the square).
    #[test]
    fn the_certificate_proves_only_what_holds_past_the_margin() {
        let k = Kernel::default();
        let plane = BlendQuadric {
            kind: QuadricKind::Plane,
            point: Point3::new(0.0, 0.0, 0.0),
            dir: Vec3::new(0.0, 0.0, 1.0),
            ..BlendQuadric::default()
        };
        let chart = FaceChart::plane(&plane, Vec3::new(0.0, 0.0, 1.0), 0.5).unwrap();
        let edge = |x: [f64; 2], y: [f64; 2]| {
            chart
                .coordinates([Ivl::new(x[0], x[1]), Ivl::new(y[0], y[1]), Ivl::from(0.0)])
                .unwrap()
        };
        let pieces = [
            edge([0.0, 1.0], [0.0, 0.0]),
            edge([1.0, 1.0], [0.0, 1.0]),
            edge([0.0, 1.0], [1.0, 1.0]),
            edge([0.0, 0.0], [0.0, 1.0]),
        ];
        let other = BlendQuadric {
            kind: QuadricKind::Plane,
            point: Point3::new(0.3, 0.0, 0.0),
            dir: Vec3::new(1.0, 0.0, 0.0),
            ..BlendQuadric::default()
        };
        let past = |d: f64| {
            let at = (Point3::new(0.0, -d, 0.0), Vec3::new(0.0, -1.0, 0.0));
            every_ball_over_pieces(&k, &pieces, &chart, &other, 0.0, at, 1e-3).unwrap()
        };
        assert!(past(0.01));
        assert!(!past(0.0009));
        assert!(!past(-0.5));
    }

    /// The moved quadrics vanish on the centres they stand for: a sphere moved out, a
    /// cylinder moved in, a plane and a cone moved by their normal.
    #[test]
    fn the_moved_quadrics_vanish_on_their_points() {
        let point = |p: Point3| [Ivl::from(p.x), Ivl::from(p.y), Ivl::from(p.z)];
        let holds = |q: &BlendQuadric, dist: f64, p: Point3| {
            let v = offset_value(q, dist, point(p)).unwrap();
            v.lo <= 1e-12 && v.hi >= -1e-12
        };
        let sphere = BlendQuadric {
            kind: QuadricKind::Sphere,
            point: Point3::new(2.5, 50.0, 0.0),
            radius: 10.0,
            side: -1.0,
            ..BlendQuadric::default()
        };
        // a concave pocket (normal toward its centre) moved out by 2: radius 12
        assert!(holds(&sphere, -2.0, Point3::new(2.5, 38.0, 0.0)));
        assert!(!holds(&sphere, -2.0, Point3::new(2.5, 40.0, 0.0)));
        let cylinder = BlendQuadric {
            kind: QuadricKind::Cylinder,
            point: Point3::new(3.0, 0.0, 4.5),
            dir: Vec3::new(0.0, 1.0, 0.0),
            radius: 3.0,
            side: 1.0,
            ..BlendQuadric::default()
        };
        assert!(holds(&cylinder, -1.0, Point3::new(3.0, 7.0, 6.5)));
        let plane = BlendQuadric {
            kind: QuadricKind::Plane,
            point: Point3::new(0.0, 0.0, 7.5),
            dir: Vec3::new(0.0, 0.0, 1.0),
            ..BlendQuadric::default()
        };
        assert!(holds(&plane, -2.0, Point3::new(4.0, 1.0, 5.5)));
        let angle = 0.5_f64;
        let cone = BlendQuadric {
            kind: QuadricKind::Cone,
            point: Point3::new(0.0, 0.0, 0.0),
            dir: Vec3::new(0.0, 0.0, 1.0),
            angle,
            side: 1.0,
            ..BlendQuadric::default()
        };
        // the point at height 2 on the cone, moved out by 0.25 along its normal
        let (r, z) = (2.0 * det::tan(angle), 2.0);
        let moved = Point3::new(r + 0.25 * det::cos(angle), 0.0, z - 0.25 * det::sin(angle));
        assert!(holds(&cone, 0.25, moved));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
