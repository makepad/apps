
    use super::*;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as Nurb;
    use crate::nurbs::math::{CPoint, NOW, NOZ};

    /// A cubic with one interior knot, at 1; rational (one weight 2) when asked.
    fn parent(rational: bool) -> Curve {
        let w = if rational { 1.0 } else { NOW };
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, w),
            CPoint::new(1.0, 2.0, 0.5, w),
            if rational {
                // homogeneous: (3, 3, -1) at weight 2
                CPoint::new(6.0, 6.0, -2.0, 2.0)
            } else {
                CPoint::new(3.0, 3.0, -1.0, w)
            },
            CPoint::new(4.0, 1.0, 2.0, w),
            CPoint::new(6.0, 0.0, 1.0, w),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        Curve::from(BSplineCurve::from_gw_nurb(3, &Nurb::new(pw, 3, u).unwrap()))
    }

    fn knots_of(c: &Curve) -> Vec<f64> {
        let CurveKind::BSpline(b) = c.kind() else {
            panic!("not a B-spline")
        };
        b.nurb.as_ref().unwrap().knots().to_vec()
    }

    /// The largest distance, at 2001 parameters of the piece, between it and its parent.
    fn sampled(k: &Kernel, whole: &Curve, piece: &Curve) -> f64 {
        let u = knots_of(piece);
        let (a, b) = (u[0], u[u.len() - 1]);
        (0..=2000)
            .map(|j| {
                let t = a + (b - a) * f64::from(j) / 2000.0;
                let p = whole.evaluate_point(k, t).unwrap();
                p.distance(piece.evaluate_point(k, t).unwrap())
            })
            .fold(0.0_f64, f64::max)
    }

    /// The cubic `u = t`, `v = v(t)` over `[0, 1]`, `v` by its Bernstein coefficients.
    fn uv_cubic(v: [f64; 4]) -> Curve {
        let pw = v
            .iter()
            .enumerate()
            .map(|(i, v)| CPoint::new(i as f64 / 3.0, *v, 0.0, NOW))
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        Curve::from(BSplineCurve::from_gw_nurb(3, &Nurb::new(pw, 3, u).unwrap()))
    }

    /// On a flat face, `v = t (t - 1/2) (t - 1)` is on the side `v = 0` at both its knots and
    /// halfway between them, and 0.047 off it at `t = 1/4`: it does not run along that side. A
    /// curve that stays within the tolerance of the side does, on either side of it; one that
    /// ends three tolerances away does not.
    #[test]
    fn a_curve_runs_along_a_side_only_over_its_whole_length() {
        let k = Kernel::default();
        let tol = 1e-6;
        let square = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let face = Surface::from(crate::surface::plane::Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &square,
        ));
        let along = |v: [f64; 4]| runs_along_a_side(&k, &face, &uv_cubic(v), &square, tol).unwrap();
        // t^3 - 3/2 t^2 + t/2 in Bernstein form
        let weaving = [0.0, 1.0 / 6.0, -1.0 / 6.0, 0.0];
        let c = uv_cubic(weaving);
        for t in [0.0, 0.5, 1.0] {
            assert!(c.evaluate_point(&k, t).unwrap().y.abs() < 1e-15);
        }
        assert!((c.evaluate_point(&k, 0.25).unwrap().y - 0.046_875).abs() < 1e-15);
        assert!(!along(weaving));
        assert!(along([0.0; 4]));
        assert!(along([-1e-7, 2e-7, -2e-7, 1e-7]));
        assert!(!along([0.0, 0.0, 0.0, 3.0 * tol]));
        // beside the opposite side
        assert!(along([1.0, 1.0 + 1e-7, 1.0, 1.0]));
        assert!(!along([0.5; 4]));
    }

    /// Pieces cut away from a knot are the parent's restriction to rounding and keep its
    /// deviation bit for bit; a piece whose end span (shorter than the zone tolerance)
    /// the split's `Trim` removes is reshaped, and its deviation grows by at least the
    /// move.
    #[test]
    fn a_split_piece_s_deviation_covers_its_move_from_the_parent() {
        let k = Kernel::default();
        let dev = 0.25;
        let mut lead = parent(false);
        let tail = lead.create_by_split_curve(&k, 1.7).unwrap();
        let whole = parent(false);
        assert_eq!(piece_deviation(&whole, &lead, dev, 0.0), Some(dev));
        assert_eq!(piece_deviation(&whole, &tail, dev, 0.0), Some(dev));

        let mut lead = parent(false);
        let tail = lead.create_by_split_curve(&k, 1.0 - 1e-7).unwrap();
        // the cleanup ran: the tail lost the knot at 1
        assert!(!knots_of(&tail).contains(&1.0), "{:?}", knots_of(&tail));
        let moved = sampled(&k, &whole, &tail);
        assert!(moved > 0.0, "the tail did not move");
        let got = piece_deviation(&whole, &tail, dev, 0.0).unwrap();
        assert!(
            got >= dev + moved && got <= dev + 1e-4,
            "{got} vs {dev} + {moved}"
        );
    }

    /// A rational piece is not bounded: it keeps the parent's deviation when it holds every
    /// parent knot inside its interval, and has none (its curve stays unsplit) when the
    /// split's cleanup could have dropped one (it does not run on this rational tail, so the
    /// dropped-knot piece is built directly).
    #[test]
    fn a_rational_piece_is_kept_only_as_the_parent_s_restriction() {
        let k = Kernel::default();
        let whole = parent(true);
        let mut lead = parent(true);
        let tail = lead.create_by_split_curve(&k, 1.7).unwrap();
        assert_eq!(piece_deviation(&whole, &lead, 0.25, 0.0), Some(0.25));
        assert_eq!(piece_deviation(&whole, &tail, 0.25, 0.0), Some(0.25));
        // a rational piece over [1 - 1e-7, 2.5] without the parent's knot at 1, as a
        // cleanup would leave it
        let a = 1.0 - 1e-7;
        let pw = vec![
            CPoint::new(2.0, 2.0, 0.0, 1.0),
            CPoint::new(6.0, 6.0, -2.0, 2.0),
            CPoint::new(4.0, 1.0, 2.0, 1.0),
            CPoint::new(6.0, 0.0, 1.0, 1.0),
        ];
        let u = vec![a, a, a, a, 2.5, 2.5, 2.5, 2.5];
        let cleaned = Curve::from(BSplineCurve::from_gw_nurb(3, &Nurb::new(pw, 3, u).unwrap()));
        assert_eq!(piece_deviation(&whole, &cleaned, 0.25, 0.0), None);
    }

    /// A non-rational bilinear patch over `[0, 1]^2`: `x = u`, `y = v`, `z` from the rows
    /// `zs` (degree `zs.len() - 1` in `u`).
    fn patch(zs: &[f64]) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as Patch;
        let p = zs.len() - 1;
        let net = zs
            .iter()
            .enumerate()
            .map(|(i, &z)| {
                let x = i as f64 / p as f64;
                vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 1.0, z, NOW)]
            })
            .collect();
        let mut u = vec![0.0; p + 1];
        u.extend(vec![1.0; p + 1]);
        let net = Patch::new(net, p, 1, u, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&net))
    }

    /// The straight UV curve from `a` to `b` over `[0, 2.5]`.
    fn uv_line(a: (f64, f64), b: (f64, f64)) -> Curve {
        let pw = [
            CPoint::new(a.0, a.1, NOZ, NOW),
            CPoint::new(b.0, b.1, NOZ, NOW),
        ];
        Curve::from(BSplineCurve::from_data(2, 1, 3, 1, &pw, &[0.0, 0.0, 2.5, 2.5]).unwrap())
    }

    /// A refused split puts the parents back exactly. The plane z = 0 and the trough
    /// `z = (2u - 1)^2` have parallel normals at u = 1/2, which the second UV curve
    /// reaches at t = 1.25, so the crossing is split there. Its 3D curve is rational
    /// (unit weights) and its first span [0, 1] collapses to a pole at the start, so the
    /// split's `Trim` cleans that span off the lead piece and drops the parent's knot
    /// at 1. A rational piece cannot be bounded (`piece_deviation` is `None`) and the curve
    /// is left unsplit: the three parents must come back with their knots, control
    /// points, owner and recorded edge tolerance. A `Clone` (the copy constructor) drops
    /// the owner and the tolerance and merges the first UV curve's knots 1e-14 apart,
    /// so this fails if the parents are kept as `Clone`s. The same curve non-rational is
    /// bounded, and its split at 1.25 stands.
    #[test]
    fn a_refused_singular_split_restores_the_parents_exactly() {
        let k = Kernel::default();
        let plane = patch(&[0.0, 0.0]);
        let trough = patch(&[1.0, -1.0, 1.0]);
        // P0..P3 lie within 1e-7: the span [0, 1] collapses to a pole at the start
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, 1.0),
            CPoint::new(1e-8, 2e-8, 0.5e-8, 1.0),
            CPoint::new(3e-8, 3e-8, -1e-8, 1.0),
            CPoint::new(4e-8, 1e-8, 2e-8, 1.0),
            CPoint::new(6.0, 0.0, 1.0, 1.0),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let mut c3 = Curve::from(BSplineCurve::from_gw_nurb(3, &Nurb::new(pw, 3, u).unwrap()));
        let edge = crate::geom::object::ObjectRef {
            type_code: 16016, // SM_TYPE of an edge
            key: crate::geom::attribute::ObjectKey(7),
        };
        let _ = c3.set_owner(Some(edge), None);
        c3.set_owner_zone_tol_3d(Some(3e-6));
        // a knot pair 1e-14 apart, which the copy constructor (`Clone`) would merge
        let mut b = BSplineCurve::from_data(
            2,
            3,
            5,
            1,
            &[0.0, 1.0, 1.0 + 1e-14, 2.5].map(|t| {
                let x = 0.2 + 0.6 * t / 2.5;
                CPoint::new(x, x, NOZ, NOW)
            }),
            &[0.0, 0.0, 1.0, 1.0, 2.5, 2.5],
        )
        .unwrap();
        b.get_or_create_gw_nurb()
            .unwrap()
            .knots_mut()
            .copy_from_slice(&[0.0, 0.0, 1.0, 1.0 + 1e-14, 2.5, 2.5]);
        let mut uv1 = Curve::from(b);
        let _ = uv1.set_owner(Some(edge), None);
        assert_ne!(knots_of(&uv1.clone()), knots_of(&uv1));
        let uv2 = uv_line((0.0, 0.5), (1.0, 0.5));

        let mut curves_3d = vec![c3.clone_for_evaluation().unwrap()];
        let mut uv1_curves = vec![uv1.clone_for_evaluation().unwrap()];
        let mut uv2_curves = vec![uv2.clone_for_evaluation().unwrap()];
        let mut curve_types = vec![TsectCurveType::Crossing];
        let mut deviations = vec![0.25];
        split_curves_at_singular_points(
            &k,
            &plane,
            &trough,
            1e-12,
            [Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0); 2],
            1.0,
            &mut curves_3d,
            &mut uv1_curves,
            &mut uv2_curves,
            &mut curve_types,
            &mut deviations,
        )
        .unwrap();

        // the split at 1.25 makes a lead piece without the knot at 1, which is refused
        let mut lead = c3.clone_for_evaluation().unwrap();
        let tail = lead.create_by_split_curve(&k, 1.25).unwrap();
        assert!(!knots_of(&lead).contains(&1.0), "{:?}", knots_of(&lead));
        assert_eq!(piece_deviation(&c3, &lead, 0.25, 0.0), None);
        assert_eq!(piece_deviation(&c3, &tail, 0.25, 0.0), Some(0.25));

        assert_eq!(
            (curves_3d.len(), uv1_curves.len(), uv2_curves.len()),
            (1, 1, 1)
        );
        assert_eq!(
            (curve_types, deviations),
            (vec![TsectCurveType::Crossing], vec![0.25])
        );
        for (got, want) in [
            (&curves_3d[0], &c3),
            (&uv1_curves[0], &uv1),
            (&uv2_curves[0], &uv2),
        ] {
            let (CurveKind::BSpline(g), CurveKind::BSpline(w)) = (got.kind(), want.kind()) else {
                panic!("not a B-spline")
            };
            let (g, w) = (g.nurb.as_ref().unwrap(), w.nurb.as_ref().unwrap());
            assert_eq!(g.knots(), w.knots());
            assert_eq!(g.cpts(), w.cpts());
            assert_eq!(got.owner(), want.owner());
            assert_eq!(got.owner_zone_tol_3d(), want.owner_zone_tol_3d());
        }
        assert_eq!(curves_3d[0].owner(), Some(edge));
        assert_eq!(curves_3d[0].owner_zone_tol_3d(), Some(3e-6));
        assert_eq!(knots_of(&uv1_curves[0])[3], 1.0 + 1e-14);

        // the same curve, non-rational: its pieces are bounded and the split stands
        let CurveKind::BSpline(b) = c3.kind() else {
            panic!("not a B-spline")
        };
        let pw = b.nurb.as_ref().unwrap().cpts().iter();
        let pw = pw.map(|c| CPoint::new(c.x, c.y, c.z, NOW)).collect();
        let u = knots_of(&c3);
        let polynomial = Curve::from(BSplineCurve::from_gw_nurb(3, &Nurb::new(pw, 3, u).unwrap()));
        let mut curves_3d = vec![polynomial];
        let mut uv1_curves = vec![uv1.clone_for_evaluation().unwrap()];
        let mut uv2_curves = vec![uv2];
        let mut curve_types = vec![TsectCurveType::Crossing];
        let mut deviations = vec![0.25];
        split_curves_at_singular_points(
            &k,
            &plane,
            &trough,
            1e-12,
            [Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0); 2],
            1.0,
            &mut curves_3d,
            &mut uv1_curves,
            &mut uv2_curves,
            &mut curve_types,
            &mut deviations,
        )
        .unwrap();
        assert_eq!(curves_3d.len(), 2);
        let (lead, tail) = (knots_of(&curves_3d[0]), knots_of(&curves_3d[1]));
        assert!((lead[lead.len() - 1] - 1.25).abs() < 1e-6, "{lead:?}");
        assert!((tail[0] - 1.25).abs() < 1e-6, "{tail:?}");
    }

    /// The two saddles of [`split_beside_a_branch_point`], whose lines of intersection cross at
    /// the origin (a branch point), and a traced line of theirs: the one at 15 degrees, moved
    /// `side` aside, as a cubic on `knots` with r = 1 - t along it, with its UV curves on both
    /// (parameter for parameter). The 3D curve and the first UV curve are rational with the
    /// weights `weight_3d` and `weight_uv1` on every control point, or not ([`NOW`]).
    /// Returns the strip, the turned strip, the 3D curve, its UV curves and the strip's domain
    /// (both strips have it).
    fn beside_a_branch_point(
        k: &Kernel,
        weight_3d: f64,
        weight_uv1: f64,
        side: f64,
        knots: &[f64],
    ) -> (Surface, Surface, Curve, Curve, Curve, Extent2d) {
        use crate::math::det;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let turn = (-60.0_f64).to_radians();
        let (s, c) = det::sin_cos(turn);
        let saddle = |s: f64, c: f64| {
            let p = |x: f64, y: f64, z: f64| Vec3::new(c * x - s * y, s * x + c * y, z);
            Surface::from(
                BSplineSurface::create_bilinear_surface(
                    p(-50.0, -1.0, -0.5),
                    p(50.0, -1.0, 0.5),
                    p(-50.0, 1.0, 0.5),
                    p(50.0, 1.0, -0.5),
                )
                .unwrap(),
            )
        };
        let (strip, turned) = (saddle(0.0, 1.0), saddle(s, c));
        // the line at 15 degrees through the origin, moved `side` aside, r = 1 - t
        let d = 15.0_f64.to_radians();
        let at = |r: f64| {
            Vec3::new(
                r * det::cos(d) - side * det::sin(d),
                r * det::sin(d) + side * det::cos(d),
                0.0,
            )
        };
        // the parameters of a point of the strip's patch, and of the turned one's
        let uv = |p: Vec3| ((p.x + 50.0) / 100.0, (p.y + 1.0) / 2.0);
        let unturned = |p: Vec3| Vec3::new(c * p.x + s * p.y, -s * p.x + c * p.y, p.z);
        // a cubic on `knots` (r = 1 - t) on the strip's saddle: x and y are affine in t and
        // z = -xy/100 quadratic, so each control point is the polar form at its three knots
        // (the Greville abscissa for x and y)
        let (p0, p1) = (at(1.0), at(0.0));
        let (x1, y1) = (p1.x - p0.x, p1.y - p0.y);
        let net = |f: &dyn Fn(Vec3) -> CPoint| {
            let pw = knots
                .windows(3)
                .skip(1)
                .take(knots.len() - 4)
                .map(|w| {
                    let mean = (w[0] + w[1] + w[2]) / 3.0;
                    let pairs = (w[0] * w[1] + w[0] * w[2] + w[1] * w[2]) / 3.0;
                    let (x, y) = (p0.x + x1 * mean, p0.y + y1 * mean);
                    let z =
                        -(p0.x * p0.y + (p0.x * y1 + x1 * p0.y) * mean + x1 * y1 * pairs) / 100.0;
                    f(Vec3::new(x, y, z))
                })
                .collect();
            Curve::from(BSplineCurve::from_gw_nurb(
                3,
                &Nurb::new(pw, 3, knots.to_vec()).unwrap(),
            ))
        };
        // homogeneous control points of weight `w` (none for `NOW`)
        let weighted = |w: f64, x: f64, y: f64, z: f64| {
            if w == NOW {
                CPoint::new(x, y, z, NOW)
            } else {
                let z = if z == NOZ { NOZ } else { w * z };
                CPoint::new(w * x, w * y, z, w)
            }
        };
        let c3 = net(&|p| weighted(weight_3d, p.x, p.y, p.z));
        let uv1 = net(&|p| {
            let (u, v) = uv(p);
            weighted(weight_uv1, u, v, NOZ)
        });
        let uv2 = net(&|p| {
            let (u, v) = uv(unturned(p));
            CPoint::new(u, v, NOZ, NOW)
        });
        // the UV curves are the 3D curve's, parameter for parameter
        let last = *knots.last().unwrap();
        for t in [0.15 * last, 0.5 * last, 0.85 * last] {
            let p = c3.evaluate_point(k, t).unwrap();
            for (srf, uvc) in [(&strip, &uv1), (&turned, &uv2)] {
                let q = uvc.evaluate_point(k, t).unwrap();
                let on = srf.evaluate_point(k, Point2::new(q.x, q.y)).unwrap();
                // on the strip exactly, within 3e-7 of the turned saddle (the line is aside)
                assert!(on.distance(p) < 1e-6, "{on:?} {p:?}");
            }
        }
        let dom = strip.natural_uv_domain_with_nurb(k).unwrap();
        (strip, turned, c3, uv1, uv2, dom)
    }

    /// #19957: a crossing curve that passes a branch point a little off it, as a traced
    /// approximation may, is split at the point, and both pieces end there. The surfaces are
    /// the end faces of a 2 mm thickened ruled loft between a 100 mm line along x and one along
    /// y 100 mm above it and of its copy turned -60 degrees about z, as bilinear patches (exact
    /// saddles): z = -xy/100 over |x| <= 50, |y| <= 1, and the same turned. Both pass the origin
    /// with the normal z and cross along two lines through it, at 15 and 105 degrees; within
    /// about 0.02 of the origin they are within the tolerance 5e-6 of each other, so a traced
    /// line may pass the origin anywhere in that disc. The curve is the line at 15 degrees
    /// moved 1.2e-5 aside, as the marcher traced it in the strips' join. Split where the sine
    /// of the normals is least along it, its pieces ended at the foot of the origin, 1.2e-5
    /// away, and the other line's pieces elsewhere: no vertex held both and the join was
    /// refused with the loop left open. Each end moves by its blend along its piece, so the
    /// far ends stay. The 3D curve and the first UV curve are rational with the weights
    /// `weight_3d` and `weight_uv1` on every control point (the same curves), or not
    /// ([`NOW`]). Returns the pieces' deviations (the curve's was 1e-6).
    fn split_beside_a_branch_point(weight_3d: f64, weight_uv1: f64) -> Vec<f64> {
        let k = Kernel::default();
        let knots = [0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.5, 2.0, 2.0, 2.0, 2.0];
        let (strip, turned, c3, uv1, uv2, dom) =
            beside_a_branch_point(&k, weight_3d, weight_uv1, 1.2e-5, &knots);
        let uv = |p: Vec3| ((p.x + 50.0) / 100.0, (p.y + 1.0) / 2.0);
        let (start, end) = (
            c3.evaluate_point(&k, 0.0).unwrap(),
            c3.evaluate_point(&k, 2.0).unwrap(),
        );
        let mut curves_3d = vec![c3];
        let mut uv1_curves = vec![uv1];
        let mut uv2_curves = vec![uv2];
        let mut curve_types = vec![TsectCurveType::Crossing];
        let mut deviations = vec![1e-6];
        split_curves_at_singular_points(
            &k,
            &strip,
            &turned,
            5e-6,
            [dom; 2],
            100.0,
            &mut curves_3d,
            &mut uv1_curves,
            &mut uv2_curves,
            &mut curve_types,
            &mut deviations,
        )
        .unwrap();
        assert_eq!(curves_3d.len(), 2, "{curve_types:?}");
        let ends = |c: &Curve| {
            let ivl = c.natural_interval();
            [
                c.evaluate_point(&k, ivl.min()).unwrap(),
                c.evaluate_point(&k, ivl.max()).unwrap(),
            ]
        };
        let ([a0, a1], [b0, b1]) = (ends(&curves_3d[0]), ends(&curves_3d[1]));
        // both pieces end at the branch point, the origin; the far ends stay
        assert!(a1.length() < 1e-9 && b0.length() < 1e-9, "{a1:?} {b0:?}");
        assert!(
            a0.distance(start) < 1e-12 && b1.distance(end) < 1e-12,
            "{a0:?} {b1:?}"
        );
        // and so do the UV curves, at the origin's parameters
        for (uvs, (u, v)) in [(&uv1_curves, uv(Vec3::ZERO)), (&uv2_curves, uv(Vec3::ZERO))] {
            let (l, t) = (ends(&uvs[0])[1], ends(&uvs[1])[0]);
            for q in [l, t] {
                assert!((q.x - u).abs() < 1e-9 && (q.y - v).abs() < 1e-9, "{q:?}");
            }
        }
        deviations
    }

    /// The branch point split of `split_beside_a_branch_point` on non-rational curves: each
    /// piece's deviation covers its move, 1.2e-5.
    #[test]
    fn a_crossing_curve_is_split_at_the_branch_point_it_passes() {
        let deviations = split_beside_a_branch_point(NOW, NOW);
        assert!(
            deviations.iter().all(|&d| d >= 1e-6 + 1.2e-5 * 0.99),
            "{deviations:?}"
        );
    }

    /// The same split on a rational 3D curve (weight 2) and first UV curve (weight 3), the
    /// same curves: each homogeneous control point moves by its weight times its share of
    /// the move, so the pieces end at the branch point as well, and each piece's deviation,
    /// which keeps the parent's without a certificate (a rational piece is not bounded
    /// against it), grows by the largest move of a control point, the end's 1.2e-5, and by
    /// no more.
    #[test]
    fn a_rational_crossing_curve_is_split_at_the_branch_point_it_passes() {
        let deviations = split_beside_a_branch_point(2.0, 3.0);
        let (low, high) = (1e-6 + 1.2e-5 * 0.99, 1e-6 + 1.2e-5 * 1.01);
        assert!(
            deviations.iter().all(|d| (low..=high).contains(d)),
            "{deviations:?}"
        );
    }

    /// #25935: a crossing curve that the marcher stopped short of a branch point the
    /// intersection reported as a touching point is made to end on it. The line at 15 degrees of
    /// [`beside_a_branch_point`] (on the line, not aside), from r = 1 to r = 2e-5, ends inside
    /// both strips' domains, 2e-5 from the origin where the two lines of intersection cross and
    /// where the intersection reported a touching point: its end moves onto the origin, in 3D
    /// and in both UV curves, its far end stays, and its deviation grows by the move. The same
    /// line to r = 0.5 ends far from any singular point (the origin is beyond the tracer's node
    /// reach) and keeps its end and its deviation.
    #[test]
    fn a_crossing_curve_stopped_short_of_a_branch_point_ends_on_it() {
        let k = Kernel::default();
        let stop = 1.0 - 2e-5;
        let short = [0.0, 0.0, 0.0, 0.0, 0.5 * stop, stop, stop, stop, stop];
        let half = [0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 0.5, 0.5];
        let (strip, turned, c3, uv1, uv2, dom) = beside_a_branch_point(&k, NOW, NOW, 0.0, &short);
        let (_, _, far_3, far_uv1, far_uv2, _) = beside_a_branch_point(&k, NOW, NOW, 0.0, &half);
        let ends = |c: &Curve| {
            let ivl = c.natural_interval();
            [
                c.evaluate_point(&k, ivl.min()).unwrap(),
                c.evaluate_point(&k, ivl.max()).unwrap(),
            ]
        };
        let ([start, _], far_ends) = (ends(&c3), ends(&far_3));
        // the touching point at the origin, (0.5, 0.5) on both strips, as the intersection
        // reports it
        let point = |dim, p| Curve::from(BSplineCurve::create_degenerate_curve(dim, p).unwrap());
        let middle = Point3::new(0.5, 0.5, 0.0);
        let mut curves_3d = vec![c3, far_3, point(3, Point3::new(0.0, 0.0, 0.0))];
        let mut uv1_curves = vec![uv1, far_uv1, point(2, middle)];
        let mut uv2_curves = vec![uv2, far_uv2, point(2, middle)];
        let mut deviations = vec![1e-6, 1e-6, 0.0];
        end_curves_at_singular_points(
            &k,
            &strip,
            &turned,
            5e-6,
            [dom; 2],
            100.0,
            &mut curves_3d,
            &mut uv1_curves,
            &mut uv2_curves,
            &[
                TsectCurveType::Crossing,
                TsectCurveType::Crossing,
                TsectCurveType::Touching,
            ],
            &mut deviations,
        )
        .unwrap();
        let [a0, a1] = ends(&curves_3d[0]);
        assert!(a1.length() < 1e-9, "{a1:?}");
        assert!(a0.distance(start) < 1e-12, "{a0:?}");
        // the origin is (0.5, 0.5) on both strips
        for uvs in [&uv1_curves, &uv2_curves] {
            let q = ends(&uvs[0])[1];
            assert!(
                (q.x - 0.5).abs() < 1e-9 && (q.y - 0.5).abs() < 1e-9,
                "{q:?}"
            );
        }
        assert!(deviations[0] >= 1e-6 + 2e-5 * 0.99, "{deviations:?}");
        let [b0, b1] = ends(&curves_3d[1]);
        assert!(
            b0.distance(far_ends[0]) == 0.0 && b1.distance(far_ends[1]) == 0.0,
            "{b0:?} {b1:?}"
        );
        assert_eq!(deviations[1], 1e-6);
    }

    /// A B-spline of dimension `dim` (2: a UV curve) and degree `p` through the
    /// non-rational control points `pts` (weights `ws` when given).
    fn spline(dim: u64, p: usize, pts: &[(f64, f64, f64)], ws: &[f64], u: Vec<f64>) -> Curve {
        let pw = pts
            .iter()
            .enumerate()
            .map(|(i, &(x, y, z))| {
                let w = ws.get(i).copied().unwrap_or(NOW);
                let z = if dim == 2 { NOZ } else { z };
                if w == NOW {
                    CPoint::new(x, y, z, NOW)
                } else {
                    let wz = if z == NOZ { NOZ } else { w * z };
                    CPoint::new(w * x, w * y, wz, w)
                }
            })
            .collect();
        Curve::from(BSplineCurve::from_gw_nurb(
            dim,
            &Nurb::new(pw, p, u).unwrap(),
        ))
    }

    /// The largest v of the UV curve `uv` at 2001 parameters over `[0, 1]`.
    fn top(k: &Kernel, uv: &Curve) -> f64 {
        (0..=2000)
            .map(|j| uv.evaluate_point(k, f64::from(j) / 2000.0).unwrap().y)
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// The largest v among the control points of the UV curve `uv` (non-rational).
    fn top_control_point(uv: &Curve) -> f64 {
        let CurveKind::BSpline(b) = uv.kind() else {
            panic!("not a B-spline")
        };
        b.nurb
            .as_ref()
            .unwrap()
            .cpts()
            .iter()
            .map(|c| c.y)
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// A moved UV curve whose control points are in its domain stays in it. The parabola with
    /// the control points `(0,
    /// 0.999)`, `(0.5, 1)` and `(1, 1)` lies in `[0, 1] x [-1, 1]`, and its start moved
    /// onto `(0, 1)`, a point of the domain, by the blend alone would move its middle control
    /// point by 0.0005 in v: the curve would be `v = 1 + 0.001 t (1 - t)`, out of the domain
    /// between its ends. The middle control point stops at the side instead, and the curve
    /// stays in the domain.
    #[test]
    fn a_moved_uv_curve_stays_in_its_domain() {
        let k = Kernel::default();
        let pts = [(0.0, 0.999, 0.0), (0.5, 1.0, 0.0), (1.0, 1.0, 0.0)];
        let quad = || spline(2, 2, &pts, &[], vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let dom = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let (mut uv, mut free) = (quad(), quad());
        // the blend alone leaves the domain
        move_end(&mut free, true, 0.0, 1.0, None, None).unwrap();
        assert!(top(&k, &free) > 1.0 + 2e-4, "{}", top(&k, &free));
        // held, it does not
        move_end(&mut uv, true, 0.0, 1.0, None, Some(dom)).unwrap();
        assert_eq!(top_control_point(&uv), 1.0);
        // (to the evaluation's rounding)
        assert!(top(&k, &uv) <= 1.0 + 4.0 * f64::EPSILON, "{}", top(&k, &uv));
        let start = uv.evaluate_point(&k, 0.0).unwrap();
        assert_eq!((start.x, start.y), (0.0, 1.0));
    }

    /// The hold on a rational UV curve: the parabola of
    /// `a_moved_uv_curve_stays_in_its_domain` with the weights 1, 2, 1. Its start moved onto
    /// `(0, 1)` by the blend alone takes the middle control point to 1.0005 in v (its
    /// homogeneous point moves by its weight times the share) and the curve to 1 + 1/3000 at
    /// `t = 1/2`; held, the control point stops at 1 and the curve stays in the domain.
    #[test]
    fn a_moved_rational_uv_curve_stays_in_its_domain() {
        let k = Kernel::default();
        let pts = [(0.0, 0.999, 0.0), (0.5, 1.0, 0.0), (1.0, 1.0, 0.0)];
        let ws = [1.0, 2.0, 1.0];
        let quad = || spline(2, 2, &pts, &ws, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let dom = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        // the largest v of a control point, each by its weight
        let top_point = |uv: &Curve| {
            let CurveKind::BSpline(b) = uv.kind() else {
                panic!("not a B-spline")
            };
            let cpts = b.nurb.as_ref().unwrap().cpts();
            assert!(cpts.iter().all(|c| c.w != NOW), "not rational");
            cpts.iter()
                .map(|c| c.y / c.w)
                .fold(f64::NEG_INFINITY, f64::max)
        };
        let (mut uv, mut free) = (quad(), quad());
        // the blend alone leaves the domain
        move_end(&mut free, true, 0.0, 1.0, None, None).unwrap();
        assert!(
            (top_point(&free) - 1.0005).abs() < 1e-12,
            "{}",
            top_point(&free)
        );
        assert!(top(&k, &free) > 1.0 + 3e-4, "{}", top(&k, &free));
        // held, it does not
        move_end(&mut uv, true, 0.0, 1.0, None, Some(dom)).unwrap();
        assert_eq!(top_point(&uv), 1.0);
        // (to the evaluation's rounding)
        assert!(top(&k, &uv) <= 1.0 + 4.0 * f64::EPSILON, "{}", top(&k, &uv));
        let start = uv.evaluate_point(&k, 0.0).unwrap();
        assert_eq!((start.x, start.y), (0.0, 1.0));
    }

    /// A UV control point already out of its domain is moved no further out, and in as the
    /// blend takes it. The parabola with the control points `(0, 0.5)`, `(0.5, 1.2)` and `(1,
    /// 0.5)` is at most 0.85 in v, inside `[0, 1] x [-1, 1]`, with its middle control point
    /// outside. Its start moved onto `(0, 0.6)` would take that point to 1.25: it stays at 1.2,
    /// and the curve at most 0.9. Moved onto `(0, 0.4)`, the point goes to 1.15 and the curve
    /// to at most 0.802. Only the control points are held: moved onto `(0, 1)` instead, the
    /// middle one stays at 1.2 while the start rises to 1, and the curve reaches about 1.044,
    /// out of the domain; such a piece is not proved in its domain
    /// (`a_uv_curve_out_of_its_domain_is_not_proved_in_it`) and its curve is put back.
    #[test]
    fn a_moved_uv_control_point_outside_its_domain_goes_no_further_out() {
        let k = Kernel::default();
        let pts = [(0.0, 0.5, 0.0), (0.5, 1.2, 0.0), (1.0, 0.5, 0.0)];
        let quad = || spline(2, 2, &pts, &[], vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let dom = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let (mut out, mut back) = (quad(), quad());
        move_end(&mut out, true, 0.0, 0.6, None, Some(dom)).unwrap();
        assert_eq!(top_control_point(&out), 1.2);
        assert!(top(&k, &out) <= 0.9 + 1e-12, "{}", top(&k, &out));
        move_end(&mut back, true, 0.0, 0.4, None, Some(dom)).unwrap();
        assert!((top_control_point(&back) - 1.15).abs() < 1e-12);
        assert!(top(&k, &back) < 0.81, "{}", top(&k, &back));
    }

    /// A UV curve in its domain is proved in it by its refined control points
    /// ([`uv_curve_in_domain`]), also where a control point stands outside. The parabola of
    /// `a_moved_uv_control_point_outside_its_domain_goes_no_further_out`, `(0, 0.5)`,
    /// `(0.5, 1.2)`, `(1, 0.5)`, is at most 0.85 in v, inside `[0, 1] x [-1, 1]`; with the
    /// weights 1, 2, 1 at most `1.45 / 1.5`, about 0.967. The parabola held on the side
    /// `v = 1` (control points `(0, 1)`, `(0.5, 1)`, `(1, 1)`) runs along it: exactly on it,
    /// and proved. The quadratic with the knots 0, 0, 0, 1.25, 2.5, 2.5, 2.5 and the u
    /// coordinates 1, 0.495, 0.5052, 1 is at least `0.50005` in u (its first piece is the
    /// parabola 1, 0.495, 0.5001), inside `[0.5, 1]` with its second control point outside:
    /// proved through the knot insertion. A negative weight proves nothing.
    #[test]
    fn a_uv_curve_is_proved_in_its_domain_by_its_refined_control_points() {
        let k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let pts = [(0.0, 0.5, 0.0), (0.5, 1.2, 0.0), (1.0, 0.5, 0.0)];
        let knots = || vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        assert!(uv_curve_in_domain(&k, &spline(2, 2, &pts, &[], knots()), &dom).unwrap());
        let rational = spline(2, 2, &pts, &[1.0, 2.0, 1.0], knots());
        assert!(uv_curve_in_domain(&k, &rational, &dom).unwrap());
        let side = [(0.0, 1.0, 0.0), (0.5, 1.0, 0.0), (1.0, 1.0, 0.0)];
        assert!(uv_curve_in_domain(&k, &spline(2, 2, &side, &[], knots()), &dom).unwrap());
        let dip = [
            (1.0, 0.2, 0.0),
            (0.495, 0.4, 0.0),
            (0.5052, 0.6, 0.0),
            (1.0, 0.8, 0.0),
        ];
        let u = vec![0.0, 0.0, 0.0, 1.25, 2.5, 2.5, 2.5];
        let half = Extent2d::from_bounds(0.5, 0.0, 1.0, 1.0);
        assert!(uv_curve_in_domain(&k, &spline(2, 2, &dip, &[], u), &half).unwrap());
        let negative = spline(2, 2, &side, &[1.0, -0.5, 1.0], knots());
        assert!(!uv_curve_in_domain(&k, &negative, &dom).unwrap());
    }

    /// A UV curve out of its domain is not proved in it. The parabola of
    /// `a_moved_uv_control_point_outside_its_domain_goes_no_further_out` with its start moved
    /// onto `(0, 1)` and its middle control point held at 1.2: `v = (1 - t)^2 + 2.4 t (1 - t) +
    /// 0.5 t^2`, whose largest value is `1 + 2/45`, about 1.044, past the side `v = 1`. The
    /// same parabola before the move is proved in the domain. And the quadratic of
    /// `a_uv_curve_is_proved_in_its_domain_by_its_refined_control_points`, at least 0.50005 in
    /// u, is not proved in `[0.5005, 1] x [0, 1]`.
    #[test]
    fn a_uv_curve_out_of_its_domain_is_not_proved_in_it() {
        let k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let pts = [(0.0, 0.5, 0.0), (0.5, 1.2, 0.0), (1.0, 0.5, 0.0)];
        let mut out = spline(2, 2, &pts, &[], vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert!(uv_curve_in_domain(&k, &out, &dom).unwrap());
        move_end(&mut out, true, 0.0, 1.0, None, Some(dom)).unwrap();
        assert_eq!(top_control_point(&out), 1.2);
        assert!(top(&k, &out) > 1.044, "{}", top(&k, &out));
        assert!(!uv_curve_in_domain(&k, &out, &dom).unwrap());
        let dip = [
            (1.0, 0.2, 0.0),
            (0.495, 0.4, 0.0),
            (0.5052, 0.6, 0.0),
            (1.0, 0.8, 0.0),
        ];
        let u = vec![0.0, 0.0, 0.0, 1.25, 2.5, 2.5, 2.5];
        let past = Extent2d::from_bounds(0.5005, 0.0, 1.0, 1.0);
        assert!(!uv_curve_in_domain(&k, &spline(2, 2, &dip, &[], u), &past).unwrap());
    }

    /// A cancelled kernel stops the proof: the quadratic of
    /// `a_uv_curve_is_proved_in_its_domain_by_its_refined_control_points` in `[0.5, 1] x
    /// [0, 1]`, whose second control point is outside, needs its inner knot inserted, and the
    /// cancel token is polled there.
    #[test]
    fn a_cancelled_kernel_stops_the_proof_of_a_uv_curve_in_its_domain() {
        let dip = [
            (1.0, 0.2, 0.0),
            (0.495, 0.4, 0.0),
            (0.5052, 0.6, 0.0),
            (1.0, 0.8, 0.0),
        ];
        let u = vec![0.0, 0.0, 0.0, 1.25, 2.5, 2.5, 2.5];
        let half = Extent2d::from_bounds(0.5, 0.0, 1.0, 1.0);
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        token.cancel();
        let r = uv_curve_in_domain(&k, &spline(2, 2, &dip, &[], u), &half);
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
    }

    /// The crossing of `a_curve_whose_first_move_fails_is_put_back` (the plane and the trough,
    /// split at t = 1.25, where the second UV curve reaches u = 1/2), with a polynomial 3D
    /// curve and a first UV curve that dips towards the side `u = u_lo` of its domain
    /// `[u_lo, 1] x [0, 1]`: the quadratic with the knots 0, 0, 0, 1.25, 2.5, 2.5, 2.5 and the
    /// control points `(1, 0.2)`, `(b, 0.4)`, `(1.0002 - b, 0.6)`, `(1, 0.8)`, which passes
    /// `(0.5001, 0.5)` at the split. The branch point is on the line u = 1/2 of both surfaces,
    /// so the first UV curve's lead piece, the parabola `1, b, 0.5001` in u, has its end moved
    /// to u = 1/2 with its middle control point held at `b`. Returns the three arrays after the
    /// split, and the first UV curve as it was.
    fn split_with_a_dipping_uv_curve(b: f64, u_lo: f64) -> [Vec<Curve>; 4] {
        let k = Kernel::default();
        let plane = patch(&[0.0, 0.0]);
        let trough = patch(&[1.0, -1.0, 1.0]);
        let along = |t: f64| {
            let x = 0.2 + 0.6 * t / 2.5;
            (x, x, 0.0)
        };
        let greville = [0.0, 1.0 / 3.0, 7.0 / 6.0, 2.0, 2.5].map(along);
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let c3 = spline(3, 3, &greville, &[], u);
        let dip = [
            (1.0, 0.2, 0.0),
            (b, 0.4, 0.0),
            (1.0002 - b, 0.6, 0.0),
            (1.0, 0.8, 0.0),
        ];
        let uv1 = spline(2, 2, &dip, &[], vec![0.0, 0.0, 0.0, 1.25, 2.5, 2.5, 2.5]);
        let uv2 = uv_line((0.0, 0.5), (1.0, 0.5));
        let mut curves_3d = vec![c3];
        let mut uv1_curves = vec![uv1.clone_for_evaluation().unwrap()];
        let mut uv2_curves = vec![uv2];
        let mut curve_types = vec![TsectCurveType::Crossing];
        let mut deviations = vec![1e-6];
        split_curves_at_singular_points(
            &k,
            &plane,
            &trough,
            1e-12,
            [
                Extent2d::from_bounds(u_lo, 0.0, 1.0, 1.0),
                Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            ],
            1.0,
            &mut curves_3d,
            &mut uv1_curves,
            &mut uv2_curves,
            &mut curve_types,
            &mut deviations,
        )
        .unwrap();
        [curves_3d, uv1_curves, uv2_curves, vec![uv1]]
    }

    /// The least u of the UV curve `uv` at 2001 parameters over its natural interval.
    fn least_u(k: &Kernel, uv: &Curve) -> f64 {
        let ivl = uv.natural_interval();
        (0..=2000)
            .map(|j| {
                let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(j) / 2000.0;
                uv.evaluate_point(k, t).unwrap().x
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// A split whose moved UV curve is proved in its domain stays, though a control point of
    /// it stands outside: `split_with_a_dipping_uv_curve` with `b = 0.4` in `[0.45, 1] x
    /// [0, 1]`. The lead piece, the parabola `1, 0.4, 0.5` in u after the move, is at least
    /// `0.34 / 0.7`, about 0.486, its middle control point 0.05 past the side.
    #[test]
    fn a_split_whose_moved_uv_curve_is_proved_in_its_domain_stays() {
        let k = Kernel::default();
        let [curves_3d, uv1s, _, _] = split_with_a_dipping_uv_curve(0.4, 0.45);
        assert_eq!((curves_3d.len(), uv1s.len()), (2, 2));
        let lead = &uv1s[0];
        let CurveKind::BSpline(b) = lead.kind() else {
            panic!("not a B-spline")
        };
        let us: Vec<f64> = b
            .nurb
            .as_ref()
            .unwrap()
            .cpts()
            .iter()
            .map(|c| c.x)
            .collect();
        assert!(us.iter().any(|&u| u < 0.45), "{us:?}");
        assert!(least_u(&k, lead) > 0.48, "{}", least_u(&k, lead));
        let end = lead
            .evaluate_point(&k, lead.natural_interval().max())
            .unwrap();
        assert!((end.x - 0.5).abs() < 1e-9, "{end:?}");
    }

    /// A split whose moved UV curve leaves its domain is put back:
    /// `split_with_a_dipping_uv_curve` with `b = 0.495` in `[0.5, 1] x [0, 1]`. The first UV
    /// curve is in its domain, at least 0.50005 in u, but its lead piece moved, the parabola
    /// `1, 0.495, 0.5` in u, is at least `0.254975 / 0.51`, about 0.49995: out of the domain
    /// by 4.9e-5 near its end, although each control point was moved no further out. The
    /// curve is left unsplit, its three parents as they were.
    #[test]
    fn a_split_whose_moved_uv_curve_leaves_its_domain_is_put_back() {
        let k = Kernel::default();
        let dom = Extent2d::from_bounds(0.5, 0.0, 1.0, 1.0);
        let [curves_3d, uv1s, uv2s, parent] = split_with_a_dipping_uv_curve(0.495, 0.5);
        // the parent is in the domain; its lead piece, moved, is not
        assert!(
            least_u(&k, &parent[0]) > 0.5 + 4e-5,
            "{}",
            least_u(&k, &parent[0])
        );
        let mut lead = parent[0].clone_for_evaluation().unwrap();
        lead.create_by_split_curve(&k, 1.25).unwrap();
        move_end(&mut lead, false, 0.5, 0.5, None, Some(dom)).unwrap();
        assert!(least_u(&k, &lead) < 0.5 - 4e-5, "{}", least_u(&k, &lead));
        // so the curve is not split
        assert_eq!((curves_3d.len(), uv1s.len(), uv2s.len()), (1, 1, 1));
        assert_eq!(knots_of(&uv1s[0]), knots_of(&parent[0]));
        let (CurveKind::BSpline(g), CurveKind::BSpline(w)) = (uv1s[0].kind(), parent[0].kind())
        else {
            panic!("not a B-spline")
        };
        assert_eq!(
            g.nurb.as_ref().unwrap().cpts(),
            w.nurb.as_ref().unwrap().cpts()
        );
    }

    /// A curve whose first move fails after its cut is put back. The crossing of
    /// `a_refused_singular_split_restores_the_parents_exactly` (the plane and the trough, split
    /// at t = 1.25) with a 3D curve of a negative weight, on the lead's side: the cut holds,
    /// the move of the lead's end cannot be bounded ([`move_end`] is `None`) and no tail is
    /// made. The three parents come back unchanged, with the parent's deviation.
    #[test]
    fn a_curve_whose_first_move_fails_is_put_back() {
        let k = Kernel::default();
        let plane = patch(&[0.0, 0.0]);
        let trough = patch(&[1.0, -1.0, 1.0]);
        let along = |t: f64| {
            let x = 0.2 + 0.6 * t / 2.5;
            (x, x, 0.0)
        };
        let greville = [0.0, 1.0 / 3.0, 7.0 / 6.0, 2.0, 2.5].map(along);
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let c3 = spline(3, 3, &greville, &[1.0, -0.1, 1.0, 1.0, 1.0], u);
        let uv1 = uv_line((0.2, 0.2), (0.8, 0.8));
        let uv2 = uv_line((0.0, 0.5), (1.0, 0.5));
        // the cut alone holds
        let mut lead = c3.clone_for_evaluation().unwrap();
        lead.create_by_split_curve(&k, 1.25).unwrap();
        assert_eq!(move_end(&mut lead, false, 0.5, 0.5, Some(0.0), None), None);

        let mut curves_3d = vec![c3.clone_for_evaluation().unwrap()];
        let mut uv1_curves = vec![uv1.clone_for_evaluation().unwrap()];
        let mut uv2_curves = vec![uv2.clone_for_evaluation().unwrap()];
        let mut curve_types = vec![TsectCurveType::Crossing];
        let mut deviations = vec![0.25];
        split_curves_at_singular_points(
            &k,
            &plane,
            &trough,
            1e-12,
            [Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0); 2],
            1.0,
            &mut curves_3d,
            &mut uv1_curves,
            &mut uv2_curves,
            &mut curve_types,
            &mut deviations,
        )
        .unwrap();
        assert_eq!(deviations, vec![0.25]);
        for (got, want) in [(&curves_3d, &c3), (&uv1_curves, &uv1), (&uv2_curves, &uv2)] {
            assert_eq!(got.len(), 1);
            assert_eq!(knots_of(&got[0]), knots_of(want));
            let (CurveKind::BSpline(g), CurveKind::BSpline(w)) = (got[0].kind(), want.kind())
            else {
                panic!("not a B-spline")
            };
            assert_eq!(
                g.nurb.as_ref().unwrap().cpts(),
                w.nurb.as_ref().unwrap().cpts()
            );
        }
    }

    /// The plane z = 0 over `[-2, 2] x [-1, 1]` (`u = (x + 2) / 4`, `v = (y + 1) / 2`, a
    /// surface that scales its parameters unevenly) and the patch `z = (x² - 1) y` over the
    /// same square and parameters, of degree 2 in u (Bernstein coefficients 3, -5, 3 of
    /// `x² - 1` on `[-2, 2]`) and 1 in v. They meet along `y = 0` and the lines `x = ±1`,
    /// crossing at the branch points `(±1, 0, 0)`, where the patch's gradient vanishes and
    /// its second derivatives `f_xx = f_yy = 0`, `f_xy = ±2` are indefinite: the branches
    /// there are the x and y axes.
    fn plane_and_two_saddles() -> (Surface, Surface) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as Patch;
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(-2.0, -1.0, 0.0),
                Vec3::new(2.0, -1.0, 0.0),
                Vec3::new(-2.0, 1.0, 0.0),
                Vec3::new(2.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let net = [(-2.0, 3.0), (0.0, -5.0), (2.0, 3.0)]
            .iter()
            .map(|&(x, b)| vec![CPoint::new(x, -1.0, -b, NOW), CPoint::new(x, 1.0, b, NOW)])
            .collect();
        let u = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = Patch::new(net, 2, 1, u, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        (plane, Surface::from(BSplineSurface::from_gw_nurb(&net)))
    }

    /// The parameters of the point `(x, y)` on both surfaces of `plane_and_two_saddles`.
    fn square_uv(x: f64, y: f64) -> (f64, f64) {
        ((x + 2.0) / 4.0, (y + 1.0) / 2.0)
    }

    /// The control points of a non-rational B-spline.
    fn cpts_of(c: &Curve) -> Vec<CPoint> {
        let CurveKind::BSpline(b) = c.kind() else {
            panic!("not a B-spline")
        };
        b.nurb.as_ref().unwrap().cpts().to_vec()
    }

    /// The unit directions of the first and the last control polygon leg of a non-rational
    /// B-spline (its end tangents, into the curve at the start and out of it at the end).
    fn end_legs(c: &Curve) -> [Vec3; 2] {
        let cp = cpts_of(c);
        let z = |p: &CPoint| if p.z == NOZ { 0.0 } else { p.z };
        let leg = |a: &CPoint, b: &CPoint| {
            Vec3::new(b.x - a.x, b.y - a.y, z(b) - z(a))
                .length_and_unit()
                .unwrap()
                .1
        };
        let n = cp.len();
        [leg(&cp[0], &cp[1]), leg(&cp[n - 2], &cp[n - 1])]
    }

    /// Where the difference of the two second fundamental forms has a zero diagonal on the
    /// tangent plane basis, the branches are that basis' axes. The plane z = 0 and the saddle
    /// `z = xy` (bilinear over `[-1, 1]²`) at the origin: `A = C = 0`, `B != 0`. Taking the
    /// lines as quotients over `A` gave an infinite coordinate there, and no branch.
    #[test]
    fn the_branches_of_a_saddle_on_its_tangent_plane_are_its_axes() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let k = Kernel::default();
        let bilinear = |z: f64| {
            Surface::from(
                BSplineSurface::create_bilinear_surface(
                    Vec3::new(-1.0, -1.0, z),
                    Vec3::new(1.0, -1.0, -z),
                    Vec3::new(-1.0, 1.0, -z),
                    Vec3::new(1.0, 1.0, z),
                )
                .unwrap(),
            )
        };
        let (plane, saddle) = (bilinear(0.0), bilinear(1.0));
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let tracer = TangentTracer::new([&plane, &saddle], [dom; 2], 1e-9, 2.0);
        let lines = branch_lines(&k, &tracer, &[0.5; 4]).unwrap().unwrap();
        let along = |d: Vec3| [d.x.abs(), d.y.abs(), d.z.abs()];
        let mut got = lines.map(along);
        got.sort_by(|a, b| b[0].total_cmp(&a[0]));
        assert_eq!(got, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], "{lines:?}");
        // and the stable forms where the diagonal is not zero: x² - 4 y² = 0, x = ±2 y
        let [(c0, s0), (c1, s1)] = null_lines(1.0, 0.0, -4.0).unwrap();
        let mut ratios = [c0 / s0, c1 / s1];
        ratios.sort_by(f64::total_cmp);
        assert_eq!(ratios, [-2.0, 2.0]);
        assert_eq!(null_lines(1.0, 0.0, 4.0), None);
    }

    /// A piece leaving the branch point `(1, 0, 0)` of `plane_and_two_saddles` along +x with a
    /// hook of 20 degrees over its first leg (0.03 long), as a trace that turned there from
    /// one branch onto the other leaves it; its UV curves are its exact images. `domain` is
    /// the plane's parameter domain, `tol` the trace's tolerance (the turn moves the control
    /// point by `2 * 0.03 * sin 10°`, 0.0104). Returns the 3D move `leave_along_branch`
    /// reports and the three curves.
    fn turned_hook(domain: Extent2d, tol: f64) -> (f64, [Curve; 3]) {
        let (s, c) = crate::math::det::sin_cos(20.0_f64.to_radians());
        let pts = [
            (1.0, 0.0),
            (1.0 + 0.03 * c, 0.03 * s),
            (1.5, 0.02),
            (1.9, 0.0),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let xyz: Vec<_> = pts.iter().map(|&(x, y)| (x, y, 0.0)).collect();
        let uvs: Vec<_> = pts
            .iter()
            .map(|&(x, y)| {
                let (u, v) = square_uv(x, y);
                (u, v, 0.0)
            })
            .collect();
        let c3 = spline(3, 3, &xyz, &[], u.clone());
        let uv1 = spline(2, 3, &uvs, &[], u.clone());
        let uv2 = spline(2, 3, &uvs, &[], u);
        turn_at_branch_point([c3, uv1, uv2], domain, tol)
    }

    /// Turns the start of a piece (its 3D curve and its UV curves on the plane and on the
    /// patch of `plane_and_two_saddles`) that leaves their branch point `(1, 0, 0)` onto its
    /// branch, the plane's parameter domain `domain`, at the trace's tolerance `tol`. Returns
    /// the 3D move `leave_along_branch` reports and the three curves.
    fn turn_at_branch_point(curves: [Curve; 3], domain: Extent2d, tol: f64) -> (f64, [Curve; 3]) {
        let k = Kernel::default();
        let (plane, saddles) = plane_and_two_saddles();
        let [mut c3, mut uv1, mut uv2] = curves;
        let full = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let tracer = TangentTracer::new([&plane, &saddles], [full; 2], 1e-9, 4.0);
        let (u0, v0) = square_uv(1.0, 0.0);
        let node = TcPt {
            x: [u0, v0, u0, v0],
            p: Vec3::new(1.0, 0.0, 0.0),
            n: Vec3::new(0.0, 0.0, 1.0),
            n2: Vec3::new(0.0, 0.0, 1.0),
            gap: 0.0,
            ang: 0.0,
        };
        // the branches there, the x and y axes
        let lines = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)];
        let moved = leave_along_branch(
            &k,
            &tracer,
            lines,
            &node,
            1e-6,
            tol,
            true,
            [&mut c3, &mut uv1, &mut uv2],
            [domain, full],
        )
        .unwrap();
        (moved, [c3, uv1, uv2])
    }

    /// A turned piece's UV curves follow its 3D curve. The hook of `turned_hook` turned onto
    /// +x: the 3D control point next to the start moves from `(1 + 0.03 cos 20°, 0.03 sin 20°)`
    /// onto `(1.03, 0)`. On the plane, which scales x by 4 and y by 2, the UV control point
    /// moves by the drop of that move, so the plane's image of the UV curve is the 3D curve
    /// (both are affine images of the same control points). Turning the UV leg onto the
    /// branch at its own length (0.0087) put its image's control point at x = 1.0349, and the
    /// curves 2e-3 apart.
    #[test]
    fn a_piece_turned_onto_its_branch_keeps_its_uv_curves_on_its_3d_curve() {
        let k = Kernel::default();
        let (plane, _) = plane_and_two_saddles();
        let (moved, [c3, uv1, _]) = turned_hook(Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0), 0.011);
        assert!(moved > 0.01 && moved < 0.011, "{moved}");
        let [start, _] = end_legs(&c3);
        assert!(start.y.abs() < 1e-15 && start.z.abs() < 1e-15, "{start:?}");
        let mut worst = 0.0_f64;
        for j in 0..=200 {
            let t = f64::from(j) / 200.0;
            let q = uv1.evaluate_point(&k, t).unwrap();
            let on = plane.evaluate_point(&k, Point2::new(q.x, q.y)).unwrap();
            worst = worst.max(on.distance(c3.evaluate_point(&k, t).unwrap()));
        }
        assert!(worst < 1e-14, "{worst}");
    }

    /// A turn whose UV control point would leave its domain leaves the piece as it was. The
    /// plane's domain is cut at u = 0.7572: the hook's UV control point next to the start is
    /// at u = 0.75705, in it, and the turn would take it to u = 0.7575, out. Holding it at
    /// the side turned the UV leg off the branch while the 3D leg was on it; the piece is not
    /// turned at all instead, in none of its three curves.
    #[test]
    fn a_turn_that_would_leave_the_domain_leaves_the_piece_as_it_was() {
        let narrow = Extent2d::from_bounds(0.0, 0.0, 0.7572, 1.0);
        let (_, wide) = turned_hook(Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0), 0.011);
        let (moved, curves) = turned_hook(narrow, 0.011);
        assert_eq!(moved, 0.0);
        let (s, c) = crate::math::det::sin_cos(20.0_f64.to_radians());
        let [c3, uv1, uv2] = &curves;
        assert_eq!(cpts_of(c3)[1].x, 1.0 + 0.03 * c);
        assert_eq!(cpts_of(c3)[1].y, 0.03 * s);
        let (u, v) = square_uv(1.0 + 0.03 * c, 0.03 * s);
        for uv in [uv1, uv2] {
            assert_eq!((cpts_of(uv)[1].x, cpts_of(uv)[1].y), (u, v));
        }
        // the same hook in a wider domain is turned
        assert_ne!(cpts_of(&wide[0])[1].y, 0.03 * s);
    }

    /// A hook further off its branch than the trace's tolerance is the curve's own shape and
    /// is not turned. The hook of `turned_hook` would move its control point by
    /// `2 * 0.03 * sin 10°`, 0.010419, and its curve, one Bézier piece, by `3 t (1 - t)²`
    /// times that: 4/9 of it at t = 1/3, 0.004631. That is past the tolerance 0.0046, and the
    /// piece is left as it was.
    #[test]
    fn a_turn_beyond_the_tolerance_leaves_the_piece_as_it_was() {
        let full = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let (moved, [c3, ..]) = turned_hook(full, 0.0046);
        assert_eq!(moved, 0.0);
        let (s, c) = crate::math::det::sin_cos(20.0_f64.to_radians());
        assert_eq!(cpts_of(&c3)[1].x, 1.0 + 0.03 * c);
        assert_eq!(cpts_of(&c3)[1].y, 0.03 * s);
    }

    /// A hook is within the trace's tolerance where its curve is, though its control point
    /// is further off the branch (#30928). The hook of `turned_hook` moves its control point
    /// by 0.010419 and no point of its curve by more than 4/9 of that, 0.004631: at the
    /// tolerance 0.0047 it is turned, and the move reported is the control point's. Held to
    /// the control point's move the turn was refused, and the piece went on past the side
    /// of its domain.
    #[test]
    fn a_turn_whose_curve_stays_within_the_tolerance_is_made() {
        let full = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let (moved, [c3, ..]) = turned_hook(full, 0.0047);
        assert!(moved > 0.0104 && moved < 0.0105, "{moved}");
        let [start, _] = end_legs(&c3);
        assert!(start.y.abs() < 1e-15 && start.z.abs() < 1e-15, "{start:?}");
    }

    /// A UV curve whose end span is not its 3D curve's still leaves the branch point as the
    /// 3D curve does (#30928). The hook of `turned_hook`, with its 3D curve and the patch's
    /// UV curve cut at t = 1/2 (de Casteljau: the same curves, their first span 1/2 and
    /// their first leg half as long, 0.015) and the plane's UV curve left whole (span 1,
    /// its leg the image of the whole 0.03). The 3D leg turns onto +x at its length: its
    /// end derivative is `3 * 0.015 / (1/2)` along +x. The plane's UV curve has that end
    /// derivative with its leg's image at `(0.03, 0)` from the branch point. Moved by the
    /// drop of the 3D control point's move, the image of its leg was at
    /// `(0.03 cos 20° + 0.015 (1 - cos 20°), 0.015 sin 20°)`, 9.6 degrees off the branch.
    #[test]
    fn a_uv_curve_with_another_end_span_follows_the_turned_3d_curve() {
        let (s, c) = crate::math::det::sin_cos(20.0_f64.to_radians());
        let whole = [
            (1.0, 0.0),
            (1.0 + 0.03 * c, 0.03 * s),
            (1.5, 0.02),
            (1.9, 0.0),
        ];
        // the two halves of the Bézier piece `whole`
        let mid = |a: (f64, f64), b: (f64, f64)| (0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
        let [b0, b1, b2, b3] = whole;
        let (l1, m, r2) = (mid(b0, b1), mid(b1, b2), mid(b2, b3));
        let (l2, r1) = (mid(l1, m), mid(m, r2));
        let cut = [b0, l1, l2, mid(l2, r1), r1, r2, b3];
        let cut_u = vec![0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0];
        let whole_u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let xyz: Vec<_> = cut.iter().map(|&(x, y)| (x, y, 0.0)).collect();
        let image = |pts: &[(f64, f64)]| -> Vec<(f64, f64, f64)> {
            pts.iter()
                .map(|&(x, y)| {
                    let (u, v) = square_uv(x, y);
                    (u, v, 0.0)
                })
                .collect()
        };
        let c3 = spline(3, 3, &xyz, &[], cut_u.clone());
        let uv1 = spline(2, 3, &image(&whole), &[], whole_u);
        let uv2 = spline(2, 3, &image(&cut), &[], cut_u);
        let full = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let (moved, [c3, uv1, uv2]) = turn_at_branch_point([c3, uv1, uv2], full, 0.006);
        assert!(moved > 0.0052 && moved < 0.0053, "{moved}");
        // the 3D leg, 0.015 along +x
        let p = cpts_of(&c3)[1];
        assert!((p.x - 1.015).abs() < 1e-14 && p.y.abs() < 1e-14, "{p:?}");
        // the legs' images on the plane (x = 4 u - 2, y = 2 v - 1)
        let on_plane = |uv: &Curve| {
            let q = cpts_of(uv)[1];
            (4.0 * q.x - 2.0, 2.0 * q.y - 1.0)
        };
        let (x, y) = on_plane(&uv1);
        assert!((x - 1.03).abs() < 1e-14 && y.abs() < 1e-14, "({x}, {y})");
        let (x, y) = on_plane(&uv2);
        assert!((x - 1.015).abs() < 1e-14 && y.abs() < 1e-14, "({x}, {y})");
    }

    /// Splits the 3D curve `xyz` (a cubic with the knots `u`, on the plane z = 0) of
    /// `plane_and_two_saddles`, with its UV curves its exact images on both surfaces, at the
    /// branch points it passes; returns the pieces' 3D curves, the plane's UV curves, the
    /// saddles' and the deviations (the curve's was 1e-6).
    fn split_on_plane_and_two_saddles(xyz: &[(f64, f64, f64)], u: Vec<f64>) -> [Vec<Curve>; 3] {
        let k = Kernel::default();
        let (plane, saddles) = plane_and_two_saddles();
        let uvs: Vec<_> = xyz
            .iter()
            .map(|&(x, y, _)| {
                let (u, v) = square_uv(x, y);
                (u, v, 0.0)
            })
            .collect();
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut curves_3d = vec![spline(3, 3, xyz, &[], u.clone())];
        let mut uv1_curves = vec![spline(2, 3, &uvs, &[], u.clone())];
        let mut uv2_curves = vec![spline(2, 3, &uvs, &[], u)];
        let mut curve_types = vec![TsectCurveType::Crossing];
        let mut deviations = vec![1e-6];
        split_curves_at_singular_points(
            &k,
            &plane,
            &saddles,
            5e-6,
            [dom; 2],
            4.0,
            &mut curves_3d,
            &mut uv1_curves,
            &mut uv2_curves,
            &mut curve_types,
            &mut deviations,
        )
        .unwrap();
        assert!(deviations.iter().all(|&d| d >= 1e-6), "{deviations:?}");
        [curves_3d, uv1_curves, uv2_curves]
    }

    /// A curve that turns from one branch onto the other at two branch points leaves each
    /// along its branches. The trace of `plane_and_two_saddles` up the line x = -1 to the
    /// branch point `(-1, 0, 0)`, along y = 0 to `(1, 0, 0)` and up x = 1: a cubic through
    /// both points (knots of multiplicity 3 there), each leg next to them (1e-5 long) hooked
    /// 20 degrees towards the way the trace goes on, as a trace that turns there keeps one
    /// tangent; turning it moves its control point by 3.5e-6, within the tolerance 5e-6. It
    /// is split at both points into three pieces, and the control point next to each piece's
    /// end at a branch point is turned onto that piece's branch, in 3D and in both UV curves:
    /// the middle piece at both its ends. Without the turns every such leg was 20 degrees off
    /// its branch.
    #[test]
    fn a_curve_turning_at_two_branch_points_leaves_each_along_its_branches() {
        let (s, c) = crate::math::det::sin_cos(20.0_f64.to_radians());
        let h = 1e-5;
        let xyz = [
            (-1.0, -1.0),
            (-1.0, -0.6),
            (-1.0 - h * s, -h * c),
            (-1.0, 0.0),
            (-1.0 + h * c, h * s),
            (-0.3, 0.0),
            (0.3, 0.0),
            (1.0 - h * c, -h * s),
            (1.0, 0.0),
            (1.0 + h * s, h * c),
            (1.0, 0.6),
            (1.0, 1.0),
        ]
        .map(|(x, y)| (x, y, 0.0));
        let u = vec![
            0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 3.0, 4.0, 4.0, 4.0, 5.0, 5.0, 5.0, 5.0,
        ];
        let [curves_3d, uv1_curves, uv2_curves] = split_on_plane_and_two_saddles(&xyz, u);
        assert_eq!(curves_3d.len(), 3);
        // the lead (up x = -1), the tail (up x = 1), the middle (along y = 0): each end at a
        // branch point, and whether its branch is x (or y)
        let at_branch = [(0, 1, false), (1, 0, false), (2, 0, true), (2, 1, true)];
        for (piece, end, along_x) in at_branch {
            for (curves, what) in [
                (&curves_3d, "3D"),
                (&uv1_curves, "uv1"),
                (&uv2_curves, "uv2"),
            ] {
                let d = end_legs(&curves[piece])[end];
                let off = if along_x { d.y } else { d.x };
                // (a leg of 1e-5 holds its points to about 1e-16, a direction to 1e-11)
                assert!(
                    off.abs() < 1e-9 && d.z.abs() < 1e-9,
                    "piece {piece} end {end} {what}: {d:?}"
                );
            }
        }
    }

    /// A curve that passes through branch points along one branch is not turned there: it
    /// leaves them along that branch already, to the trace's tolerance. The line `y = 2e-7`
    /// from x = -2 to 2 on the plane of `plane_and_two_saddles`, a cubic with interior knots,
    /// passes 2e-7 beside both branch points `(±1, 0, 0)`; it is split at both and its three
    /// pieces moved onto them, by the move's blend, which leaves the control point next to
    /// the lead's end and the tail's start beside the branch (a share of the move; the middle
    /// piece's two moves, shares summing to one at each control point, take all of it onto
    /// the line). Turning those onto the branch, as for a trace that turned there, bent a
    /// crossing's pieces at their ends, and booleans that joined through such points
    /// (`boolean_regression_tests`) were refused.
    #[test]
    fn a_curve_passing_through_branch_points_is_not_turned() {
        let aside = 2e-7;
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.0, 1.0, 1.0];
        // x = 4 t - 2: the control points at the Greville abscissae
        let xyz: Vec<_> = u
            .windows(3)
            .skip(1)
            .take(8)
            .map(|w| (4.0 * w.iter().sum::<f64>() / 3.0 - 2.0, aside, 0.0))
            .collect();
        let [curves_3d, ..] = split_on_plane_and_two_saddles(&xyz, u);
        assert_eq!(curves_3d.len(), 3);
        // the lead [-2, -1] and the tail [1, 2]
        for (piece, end) in [(0, 1), (1, 0)] {
            let cp = cpts_of(&curves_3d[piece]);
            let next = if end == 0 { cp[1] } else { cp[cp.len() - 2] };
            assert!(
                next.y > 0.0 && next.y < aside,
                "piece {piece} end {end}: {next:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
