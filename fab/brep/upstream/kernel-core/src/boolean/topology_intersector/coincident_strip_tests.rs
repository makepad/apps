
    use super::*;
    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::geom::extent1d::Extent1d;
    use crate::nurbs::b_spline_curve::{BSplineCurve, BSplineCurveForm, CanonicalData, KnotType};

    const TOL: f64 = 1e-5;
    const LEN: f64 = 10.0;
    const OFF: f64 = 5e-6;

    fn cubic(points: &[Point3; 4]) -> Curve {
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 3,
                control_points: points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[4, 4],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        )
    }

    /// Whether `curve` over `[0, 1]` lies within the band of the plane y = 0 on its side
    /// above (`.0`) and below (`.1`), by its certified hull.
    fn sides_of(curve: &Curve) -> Option<(bool, bool)> {
        let hull = curve.hull_points_over(&Extent1d::from_min_max(0.0, 1.0))?;
        let plane = PlanePos {
            origin: Point3::ZERO,
            unit_normal: Vec3::Y,
        };
        Some((
            hull_within_band_on_side(&hull, plane, 1.0, TOL),
            hull_within_band_on_side(&hull, plane, -1.0, TOL),
        ))
    }

    /// From tangency-labs/solidcraft#16146: a boundary whose start, midpoint and end lie in
    /// the band but which bows far off it in between is no bound (the samples pass, the
    /// enclosure does not), so the crossing is kept.
    #[test]
    fn a_bowed_boundary_is_no_bound() {
        let k = Kernel::default();
        let h = 100.0 * TOL;
        let curve = cubic(&[
            Point3::new(0.0, OFF, 0.0),
            Point3::new(LEN / 3.0, OFF + h, 0.0),
            Point3::new(2.0 * LEN / 3.0, OFF - h, 0.0),
            Point3::new(LEN, OFF, 0.0),
        ]);
        for t in [0.0, 0.5, 1.0] {
            let q = curve.evaluate_point(&k, t).unwrap();
            assert!(q.y.abs() < TOL, "sample {t} is in the band");
        }
        let t = (3.0 - 3.0_f64.sqrt()) / 6.0;
        let bulge = curve.evaluate_point(&k, t).unwrap().y - OFF;
        assert!(bulge > 25.0 * TOL, "bulge {bulge}");
        assert_eq!(sides_of(&curve), Some((false, false)));
    }

    /// From tangency-labs/solidcraft#16146: a B-spline whose control points lie on one line in
    /// the band, and a line segment, bound the strip, each hull point within the band.
    #[test]
    fn a_straight_spline_or_line_bounds_the_strip() {
        let straight = cubic(&[
            Point3::new(0.0, OFF, 0.0),
            Point3::new(LEN / 4.0, OFF, 0.0),
            Point3::new(LEN / 2.0, OFF, 0.0),
            Point3::new(LEN, OFF, 0.0),
        ]);
        let line = Curve::from(
            Line::create_line_segment(
                3,
                Point3::new(0.0, OFF, 0.0),
                Point3::new(LEN, OFF, 0.0),
                None,
            )
            .unwrap(),
        );
        for curve in [straight, line] {
            assert_eq!(sides_of(&curve), Some((true, true)));
        }
    }

    /// A hull point with a NaN coordinate, or a NaN error bound, never lies in the band:
    /// the comparison refuses NaN instead of dropping it as `f64::max` would.
    #[test]
    fn a_nan_hull_point_is_no_bound() {
        let plane = PlanePos {
            origin: Point3::ZERO,
            unit_normal: Vec3::Y,
        };
        let good = (Point3::new(0.0, OFF, 0.0), 0.0);
        for bad in [
            (Point3::new(1.0, f64::NAN, 0.0), 0.0),
            (Point3::new(1.0, OFF, 0.0), f64::NAN),
        ] {
            for sense in [1.0, -1.0] {
                assert!(hull_within_band_on_side(&[good], plane, sense, TOL));
                assert!(!hull_within_band_on_side(&[good, bad], plane, sense, TOL));
            }
        }
    }

    /// The face's boundary is in its own plane, within the edge's tolerance of the edge
    /// curve: a hull point 5e-6 from the other plane is in the band of 1e-5 when the edge
    /// lies on its face's plane with the default tolerance, but not when the edge sits
    /// 1.5e-5 off its face's plane, nor when its tolerance has grown to 1e-4 across a
    /// crossing of sine 0.1. Either may hide a real crossing.
    /// An edge end on the other plane within the edge's own tolerance, as along an edge two
    /// faces share, counts on neither side; past the edge's tolerance (times the planes'
    /// sine) and its offset from the face's own plane, it counts on its side. The rounding
    /// alone, as before, counted the first.
    #[test]
    fn an_edge_end_within_its_tolerance_of_the_other_plane_is_on_neither_side() {
        let other = PlanePos {
            origin: Point3::new(0.0, 0.0, 0.0),
            unit_normal: Vec3::new(0.0, 1.0, 0.0),
        };
        let own = |off: f64| PlanePos {
            origin: Point3::new(0.0, 0.0, off),
            unit_normal: Vec3::new(0.0, 0.0, 1.0),
        };
        let q = |y: f64| Point3::new(1.0, y, 0.0);
        let (sine, zone) = (1.0, 1e-7);
        assert_eq!(beside(own(0.0), other, sine, zone, q(5e-8)), (false, false));
        assert_eq!(
            beside(own(0.0), other, sine, zone, q(-5e-8)),
            (false, false)
        );
        assert_eq!(beside(own(0.0), other, sine, zone, q(2e-7)), (true, false));
        assert_eq!(beside(own(0.0), other, sine, zone, q(-2e-7)), (false, true));
        // the end 2e-7 off the face's own plane: its 2e-7 above no longer counts
        assert_eq!(
            beside(own(2e-7), other, sine, zone, q(2e-7)),
            (false, false)
        );
        assert_eq!(
            beside(own(0.0), other, sine, f64::NAN, q(1.0)),
            (false, false)
        );
    }

    #[test]
    fn an_edge_off_its_plane_or_with_a_grown_tolerance_widens_the_bound() {
        let other = PlanePos {
            origin: Point3::ZERO,
            unit_normal: Vec3::Y,
        };
        let own = |off: f64| PlanePos {
            origin: Point3::new(0.0, 0.0, off),
            unit_normal: Vec3::Z,
        };
        let q = Point3::new(1.0, 5e-6, 0.0);
        let sine = 0.1;
        let slack = |off: f64, edge_zone: f64| boundary_slack(own(off), sine, edge_zone, q, 0.0);
        let inside = |s: f64| hull_within_band_on_side(&[(q, s)], other, 1.0, TOL);
        assert!(inside(slack(0.0, 1e-5)));
        assert!(!inside(slack(1.5e-5, 1e-5)));
        assert!(!inside(slack(0.0, 1e-4)));
        assert!(boundary_slack(own(0.0), sine, f64::NAN, q, 0.0).is_nan());
    }

    /// A strip side ([`band_offset`]) 1e-3 off the crossing along x, `[0, LEN]`.
    const SIDE_OFF: f64 = 1e-3;

    /// The band offset of `curve` over `[0, 1]` from the crossing along x, `[0, LEN]`.
    fn offset_of(k: &Kernel, curve: &Curve) -> Option<Vec3> {
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let ends = [
            curve.evaluate_point(k, 0.0).unwrap(),
            curve.evaluate_point(k, 1.0).unwrap(),
        ];
        let hull = curve.hull_points_over(&ivl)?;
        band_offset(Point3::ZERO, Vec3::X, LEN, ends, &hull, TOL, TOL).map(|(off, _)| off)
    }

    /// A strip side whose start, midpoint and end lie on the band `y = SIDE_OFF` but which
    /// bows a hundred tolerances off it in between is no side: the samples pass, the
    /// enclosure over its control points does not.
    #[test]
    fn a_bowed_boundary_is_no_strip_side() {
        let k = Kernel::default();
        let h = 100.0 * TOL;
        let curve = cubic(&[
            Point3::new(0.0, SIDE_OFF, 0.0),
            Point3::new(LEN / 3.0, SIDE_OFF + h, 0.0),
            Point3::new(2.0 * LEN / 3.0, SIDE_OFF - h, 0.0),
            Point3::new(LEN, SIDE_OFF, 0.0),
        ]);
        for t in [0.0, 0.5, 1.0] {
            let q = curve.evaluate_point(&k, t).unwrap();
            assert!((q.y - SIDE_OFF).abs() <= TOL, "sample {t} is on the band");
        }
        assert_eq!(offset_of(&k, &curve), None);
    }

    /// A B-spline whose control points lie on the band, and a line segment, are strip sides.
    #[test]
    fn a_straight_spline_or_line_is_a_strip_side() {
        let k = Kernel::default();
        let straight = cubic(&[
            Point3::new(0.0, SIDE_OFF, 0.0),
            Point3::new(LEN / 4.0, SIDE_OFF, 0.0),
            Point3::new(LEN / 2.0, SIDE_OFF, 0.0),
            Point3::new(LEN, SIDE_OFF, 0.0),
        ]);
        let off = offset_of(&k, &straight).unwrap();
        assert!((off.y - SIDE_OFF).abs() <= TOL && off.x.abs() <= TOL);
        let line = Curve::from(
            Line::create_line_segment(
                3,
                Point3::new(0.0, SIDE_OFF, 0.0),
                Point3::new(LEN, SIDE_OFF, 0.0),
                None,
            )
            .unwrap(),
        );
        let off = offset_of(&k, &line).unwrap();
        assert!((off.y - SIDE_OFF).abs() <= TOL);
    }

    fn side(y: f64) -> Side {
        Side {
            off: Vec3::new(0.0, y, 0.0),
            end_tol: TOL,
            slack: 0.0,
        }
    }

    /// Two parallel hole edges on one side of the crossing, the farther listed first: the
    /// strip closes at the nearer one, and a side of either kind between a pair and the
    /// crossing keeps that pair from closing it.
    #[test]
    fn the_strip_closes_at_its_innermost_sides() {
        let (near, far, below) = (side(1e-3), side(3e-3), side(-2e-3));
        let [a, b] = closing_pair(&[far, near], &[below], &[]).unwrap();
        assert_eq!((a.off, b.off), (near.off, below.off));
        // an edge of the other kind nearer the line on the same side
        assert!(closing_pair(&[far], &[below], &[near]).is_none());
        assert!(closing_pair(&[near], &[side(-3e-3)], &[side(-1e-3)]).is_none());
        // nothing on the other side
        assert!(closing_pair(&[near, far], &[], &[]).is_none());
        let only = [near, far, below];
        let inner: Vec<f64> = only
            .iter()
            .filter(|s| is_innermost(s, &only))
            .map(|s| s.off.y)
            .collect();
        assert_eq!(inner, vec![1e-3, -2e-3]);
    }

    /// A strip side whose end the band test accepts at its extreme, `end_tol` short of the
    /// crossing's end along it and nearly the tolerance off the band across it (its ends
    /// 0.9 tolerances apart across): the contact at the crossing's end reaches that edge
    /// end, the half strip's and the closed strip's alike. Within `end_tol` alone it is
    /// not (`hypot(0.99, 0.45) > 1`).
    #[test]
    fn a_contact_reaches_an_edge_end_the_band_accepts_at_its_extreme() {
        let end_tol = TOL;
        let q0 = Point3::new(0.99 * end_tol, SIDE_OFF + 0.45 * TOL, 0.0);
        let q1 = Point3::new(LEN, SIDE_OFF - 0.45 * TOL, 0.0);
        let hull = [(q0, 0.0), (q1, 0.0)];
        let (off, slack) =
            band_offset(Point3::ZERO, Vec3::X, LEN, [q0, q1], &hull, TOL, end_tol).unwrap();
        assert!((off.y - SIDE_OFF).abs() <= 1e-15, "{off:?}");
        let up = Side {
            off,
            end_tol,
            slack,
        };
        let old = DeclaredContact {
            a: Point3::ZERO,
            b: off,
            radius: end_tol,
        };
        assert!(!old.holds(q0));
        let half = Strip {
            sides: vec![up],
            closed: None,
        };
        let closed = Strip {
            sides: vec![up, side(-SIDE_OFF)],
            closed: Some([up, side(-SIDE_OFF)]),
        };
        for strip in [half, closed] {
            let contacts = strip.contacts_at(Point3::ZERO);
            assert_eq!(contacts.len(), 1);
            assert!(contacts[0].holds(q0), "{:?}", contacts[0]);
            assert!(contacts[0].holds(Point3::ZERO));
        }
        // a point a tolerance farther along stays out
        let past = Point3::new(q0.x + 2.0 * TOL, q0.y, 0.0);
        assert!(!Strip {
            sides: vec![up],
            closed: None
        }
        .contacts_at(Point3::ZERO)[0]
            .holds(past));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
