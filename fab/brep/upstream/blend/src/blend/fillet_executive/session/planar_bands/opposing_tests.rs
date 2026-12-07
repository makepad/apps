
    use super::*;

    #[test]
    fn linear_interval_clips_and_subtracts_cleanly() {
        let base = Interval::all()
            .clip_linear(0.0, 1.0, true)
            .and_then(|iv| iv.clip_linear(10.0, -1.0, true))
            .expect("non-empty [0, 10]");
        assert_eq!(base.lo, 0.0);
        assert_eq!(base.hi, 10.0);
        assert!(base.lo_closed && base.hi_closed);

        // Subtracting [0, 3] leaves (3, 10].
        let mut kept = Vec::new();
        base.subtract_closed(0.0, 3.0, &mut kept);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].lo, 3.0);
        assert_eq!(kept[0].hi, 10.0);
        assert!(!kept[0].lo_closed && kept[0].hi_closed);

        // Subtracting [5, 7] splits into (3, 5) and (7, 10].
        let mut split = Vec::new();
        for iv in kept {
            iv.subtract_closed(5.0, 7.0, &mut split);
        }
        assert_eq!(split.len(), 2);
        assert_eq!((split[0].lo, split[0].hi), (3.0, 5.0));
        assert!(!split[0].lo_closed && !split[0].hi_closed);
        assert_eq!((split[1].lo, split[1].hi), (7.0, 10.0));
        assert!(!split[1].lo_closed && split[1].hi_closed);
    }

    #[test]
    fn touching_open_and_closed_bounds_leave_empty_interval() {
        let open = Interval::all()
            .clip_linear(0.0, 1.0, false)
            .and_then(|iv| iv.clip_linear(0.0, -1.0, true));
        assert!(open.is_none());
        let closed = Interval::all()
            .clip_linear(0.0, 1.0, true)
            .and_then(|iv| iv.clip_linear(0.0, -1.0, true));
        let single = closed.expect("closed singleton [0, 0]");
        assert_eq!((single.lo, single.hi), (0.0, 0.0));
        let mut out = Vec::new();
        single.subtract_closed(0.0, 0.0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn crossing_past_a_short_convex_cap_keeps_the_open_interior_domain() {
        let face = FaceId::from_index(1);
        let z = Vec3::new(0.0, 0.0, 1.0);
        // Band A along y = 0 (x in [0, 10]), short 0.25 mm convex cap on x = 0.
        let a = PreparedOpposing {
            face,
            plane_normal: z,
            p0: Point3::new(0.0, 0.0, 0.0),
            p1: Point3::new(10.0, 0.0, 0.0),
            inward: Vec3::new(0.0, 1.0, 0.0),
            width: 1.5,
            boundaries: [
                EndBoundary {
                    origin: Point3::new(0.0, 0.0, 0.0),
                    inward: Vec3::new(1.0, 0.0, 0.0),
                    offset: 0.0,
                    edge_tol: 1e-5,
                    closed: true,
                    convex_cap: Some((Vec3::new(0.0, 1.0, 0.0), 0.25)),
                },
                EndBoundary {
                    origin: Point3::new(10.0, 0.0, 0.0),
                    inward: Vec3::new(-1.0, 0.0, 0.0),
                    offset: 0.0,
                    edge_tol: 1e-5,
                    closed: true,
                    convex_cap: None,
                },
            ],
        };
        // Band B slightly skewed: (0, 2.0) -> (10, 2.1), inward normal roughly -Y.
        let eb = Vec3::new(10.0, 0.1, 0.0).unitize().unwrap();
        let nb = Vec3::new(eb.y, -eb.x, 0.0);
        let b = PreparedOpposing {
            face,
            plane_normal: z,
            p0: Point3::new(0.0, 2.0, 0.0),
            p1: Point3::new(10.0, 2.1, 0.0),
            inward: nb,
            width: 1.5,
            boundaries: [
                EndBoundary {
                    origin: Point3::new(0.0, 2.0, 0.0),
                    inward: Vec3::new(1.0, 0.0, 0.0),
                    offset: 0.0,
                    edge_tol: 1e-5,
                    closed: true,
                    convex_cap: None,
                },
                EndBoundary {
                    origin: Point3::new(10.0, 2.1, 0.0),
                    inward: Vec3::new(-1.0, 0.0, 0.0),
                    offset: 0.0,
                    edge_tol: 1e-5,
                    closed: true,
                    convex_cap: None,
                },
            ],
        };
        // Bisector meets x = 0 at y ~ 1.0 > 0.25 (past cap_len): the lower bound
        // becomes open (excluding only the crossing on x = 0), while the domain
        // x in (0, 10] stays non-empty and reports overlap.
        let bisector = OpposingBisector::from_prepared(&a, &b).expect("domain remains non-empty");
        assert!(!bisector.domain.lo_closed);
        assert!(bisector.domain.hi_closed);
        assert!(overlap_candidate_prepared(&a, &b));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
