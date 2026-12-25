
    use super::*;

    /// The energy rows of a net as the G2 fill lays them out (its `energy`): per Gauss
    /// point, `R_uu`, `sqrt 2 R_uv`, `R_vv` of each coordinate times the point's weight.
    fn energy_rows(net: &Net) -> Vec<f64> {
        let mut out = Vec::new();
        for (&gx1, &gw1) in GX.iter().zip(&GW) {
            for (&gx2, &gw2) in GX.iter().zip(&GW) {
                let [ruu, ruv, rvv] = second(net, gx1, gx2).unwrap();
                let w = sqrt(gw1 * gw2);
                for c in 0..3 {
                    out.push(w * ruu.component(c));
                    out.push(w * sqrt(2.0) * ruv.component(c));
                    out.push(w * rvv.component(c));
                }
            }
        }
        out
    }

    /// A rational net of degree (5, 7) with weights of 0.6 .. 1.4 and points spread over a
    /// few units, and one moved in some of its points' coordinates, its weights kept.
    fn net_and_moved(seed: u64) -> (Net, Net) {
        let mut x = seed;
        let mut next = move || {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((x >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let (p, q) = (5, 7);
        let mut pts = Vec::new();
        for _ in 0..(p + 1) * (q + 1) {
            let w = 0.6 + 0.8 * next();
            pts.push([4.0 * next() * w, 4.0 * next() * w, 4.0 * next() * w, w]);
        }
        let net = Net { p, q, pts };
        let mut moved = net.clone();
        for (i, h) in moved.pts.iter_mut().enumerate() {
            if i % 3 == 0 {
                h[i % 2] += 2.0 * next() - 1.0;
            }
            if i % 7 == 0 {
                h[2] -= next();
            }
        }
        (net, moved)
    }

    /// The G2 fill's energy columns by [`EnergyMap`]: the energy's change from a net to one
    /// whose points moved and weights did not is the map applied to the move, to the
    /// rounding of the energies themselves (their difference, as the fill worked it out
    /// before); a net whose weight moved is left to that difference.
    #[test]
    fn an_energy_map_s_change_is_the_change_of_the_energy() {
        for seed in 1..6 {
            let (net, moved) = net_and_moved(seed);
            let mut bases = GaussBases::default();
            let map = EnergyMap::of(&net, &mut bases).unwrap();
            let mut out = vec![0.0; GX.len() * GX.len() * 9];
            assert!(map.change(&net, &moved, &mut out).unwrap().is_some());
            let (e1, e0) = (energy_rows(&moved), energy_rows(&net));
            let scale = e1.iter().chain(&e0).fold(0.0f64, |m, x| m.max(x.abs()));
            assert!(scale > 1.0);
            let mut moved_rows = 0;
            for (i, ((&o, &a), &b)) in out.iter().zip(&e1).zip(&e0).enumerate() {
                assert!(
                    (o - (a - b)).abs() <= 1e-12 * scale,
                    "seed {seed} row {i}: {o} vs {}",
                    a - b
                );
                if (a - b).abs() > 1e-6 * scale {
                    moved_rows += 1;
                }
            }
            assert!(moved_rows > out.len() / 4, "{moved_rows}");
            // no move, no change
            assert!(map.change(&net, &net, &mut out).unwrap().is_some());
            assert!(out.iter().all(|&x| x == 0.0));
            // a weight moved: not the map's
            let mut heavier = moved.clone();
            heavier.pts[5][3] *= 1.5;
            assert!(map.change(&net, &heavier, &mut out).unwrap().is_none());
        }
    }

    fn smoothstep(s: f64) -> f64 {
        10.0 * s * s * s - 15.0 * s * s * s * s + 6.0 * s * s * s * s * s
    }

    fn bernstein(coef: &[f64], s: f64) -> f64 {
        let n = coef.len() - 1;
        coef.iter()
            .enumerate()
            .map(|(i, c)| {
                c * binomial(n, i).unwrap()
                    * det::powi(s, i as i32)
                    * det::powi(1.0 - s, (n - i) as i32)
            })
            .sum()
    }

    /// A quarter of the unit circle about the z axis from (1, 0) to (0, 1), as the rational
    /// quadratic arc, carried up z from 0 to 1: a one-span patch of degree (2, 1).
    fn quarter_cylinder() -> BSplineSurface {
        let h = 0.5f64.sqrt();
        let mut pts = Vec::new();
        let mut ws = Vec::new();
        for (x, y, w) in [(1.0, 0.0, 1.0), (1.0, 1.0, h), (0.0, 1.0, 1.0)] {
            for z in [0.0, 1.0] {
                pts.push(Point3::new(x, y, z));
                ws.push(w);
            }
        }
        BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(ws.as_slice()),
            uv_domain: None,
        })
        .unwrap()
    }

    /// The quarter cylinder stands at most 1 past the plane through the axis square to
    /// (1, 1, 0) / sqrt 2 (at 45 degrees), its control net sqrt 2 (the arc's middle point). The
    /// bound is the net's where that is within the tolerance; past it, it is taken on the patch:
    /// never below the patch's own 1, within a tolerance a thousandth above 1 (the halved nets
    /// close in on the arc quadratically), and still past one below.
    #[test]
    fn a_patch_past_a_plane_is_bounded_on_itself_where_its_net_passes_the_tolerance() {
        let fill = Fill {
            patches: vec![quarter_cylinder()],
            round: Vec::new(),
            face: Vec::new(),
            reversed: Vec::new(),
            degree: 2,
        };
        let k = Kernel::default();
        let n = Vec3::new(1.0, 1.0, 0.0) * 0.5f64.sqrt();
        let plane = [Face::plane(Point3::new(0.0, 0.0, 0.0), n)];
        let net = containment(&k, &fill, &plane, true, 2.0).unwrap();
        assert!((net - 2f64.sqrt()).abs() < 1e-15, "{net}");
        let within = containment(&k, &fill, &plane, true, 1.001).unwrap();
        assert!((1.0..=1.001).contains(&within), "{within}");
        let past = containment(&k, &fill, &plane, true, 0.9).unwrap();
        assert!(past >= 1.0 && past < 2f64.sqrt(), "{past}");
        // on a concave corner's side the net is within any tolerance: its ends, -1 / sqrt 2
        let concave = containment(&k, &fill, &plane, false, 1e-6).unwrap();
        assert!((concave + 0.5f64.sqrt()).abs() < 1e-15, "{concave}");
        // the halving polls the kernel's cancel token; the net's bound needs none
        let mut k = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        token.cancel();
        assert_eq!(
            containment(&k, &fill, &plane, true, 0.9),
            Err(SolidError::cancelled(OP))
        );
        assert!(containment(&k, &fill, &plane, true, 2.0).is_ok());
    }

    #[test]
    fn the_law_restricted_to_a_span_is_the_smoothstep_there() {
        let ramps = [EaseRamp { from: 2.0, to: 6.0 }];
        let coef = ease_law_on_span(&ramps, 3.0, 5.0).unwrap();
        for s in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let x = 3.0 + 2.0 * s;
            let w = smoothstep((x - 2.0) / 4.0);
            assert!((bernstein(&coef, s) - w).abs() < 1e-14, "{s}");
        }
        // falling ramp: 1 at its `to` (the smaller parameter)
        let ramps = [EaseRamp { from: 6.0, to: 2.0 }];
        let coef = ease_law_on_span(&ramps, 2.0, 6.0).unwrap();
        assert!((bernstein(&coef, 0.0) - 1.0).abs() < 1e-15);
        assert!(bernstein(&coef, 1.0).abs() < 1e-15);
        // beyond `to` the law is 1, before `from` 0
        assert_eq!(ease_law_on_span(&ramps, 0.0, 2.0).unwrap(), vec![1.0; 6]);
        assert_eq!(ease_law_on_span(&ramps, 6.0, 9.0).unwrap(), vec![0.0; 6]);
    }

    #[test]
    fn two_ramps_over_one_span_are_refused() {
        let ramps = [
            EaseRamp { from: 0.0, to: 4.0 },
            EaseRamp { from: 1.0, to: 5.0 },
        ];
        assert!(ease_law_on_span(&ramps, 2.0, 3.0).is_err());
        // one easing where another is already through
        let ramps = [
            EaseRamp { from: 0.0, to: 1.0 },
            EaseRamp { from: 2.0, to: 4.0 },
        ];
        assert!(ease_law_on_span(&ramps, 2.5, 3.0).is_err());
    }

    /// Two ramps over one span are a typed `Failed`, with the `SM_ERR` status the bare
    /// status had; a refusal's error carries its reason.
    #[test]
    fn a_round_of_degree_zero_across_is_invalid_input() {
        let mut h = vec![vec![[0.0, 0.0, 0.0, 1.0]; 1]; 2];
        let refusal = standard_form_across(&mut h, 0, 1).unwrap_err();
        assert_eq!(
            refusal.error.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::RoundOfDegreeZeroAcross,
                entity: None,
            })
        );
        assert_eq!(refusal.error.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            crate::error::upstream_status(&refusal.error),
            Some(crate::error::SM_ERR)
        );
    }

    #[test]
    fn two_ramps_over_one_span_overlap() {
        let ramps = [
            EaseRamp { from: 0.0, to: 4.0 },
            EaseRamp { from: 1.0, to: 5.0 },
        ];
        let err = ease_law_on_span(&ramps, 2.0, 3.0).unwrap_err();
        assert!(matches!(
            err.blend_failure(),
            Some(BlendFailure::EaseNotBuilt(EaseStop::RampsOverlap))
        ));
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        let refusal = Refusal::unbuildable(CornerStep::SetbackFillNotCertified, "why");
        assert_eq!(refusal.reason, Some("why"));
        assert_eq!(
            refusal.error.blend_failure(),
            Some(&BlendFailure::CornerUnbuildable(
                CornerStep::SetbackFillNotCertified
            ))
        );
        assert_eq!(
            crate::error::upstream_status(&refusal.error),
            Some(crate::error::SM_ERR)
        );
    }

    /// The setback corner's geometric stops are named steps of its construction, refusals
    /// of the geometry, each with the `SM_ERR` status the bare status had.
    #[test]
    fn the_setback_stops_are_named_steps_with_their_status() {
        use crate::error::ErrorKind;
        for (step, kind) in [
            (CornerStep::RoundEndCurvatureUnbounded, ErrorKind::NotFound),
            (CornerStep::SetbackBasePointsCoincide, ErrorKind::Degenerate),
            (CornerStep::SetbackBaseSidesParallel, ErrorKind::Degenerate),
            (
                CornerStep::SetbackFacePointOffFace,
                ErrorKind::NotWithinTolerance,
            ),
            (CornerStep::SetbackFacesMeetInNoPoint, ErrorKind::Degenerate),
            (CornerStep::SetbackFillNotCertified, ErrorKind::NotFound),
            (CornerStep::SetbackMarginInfeasible, ErrorKind::NotFound),
            (CornerStep::SetbackMarginUnresolved, ErrorKind::NotFound),
            (CornerStep::SetbackRailEndsCoincide, ErrorKind::Degenerate),
            (
                CornerStep::SetbackSpringEndsHalfTurnApart,
                ErrorKind::Unsupported,
            ),
            (CornerStep::SetbackSpringPointAtPole, ErrorKind::Degenerate),
            (CornerStep::SetbackSpringPointOnAxis, ErrorKind::Degenerate),
        ] {
            let err = corner_step(step);
            assert_eq!(
                err.blend_failure(),
                Some(&BlendFailure::CornerUnbuildable(step))
            );
            assert_eq!(err.kind(), kind, "{step:?}");
            assert!(!err.is_defect(), "{step:?}");
            assert_eq!(
                crate::error::upstream_status(&err),
                Some(crate::error::SM_ERR),
                "{step:?}"
            );
            // a refusal from a step keeps no reason, as the bare status's did
            assert_eq!(Refusal::from(err).reason, None);
        }
    }

    /// An index past one of the fill's tables is a `Defect` with the `SM_ERR` status the
    /// bare status had.
    #[test]
    fn an_index_past_a_table_is_a_defect() {
        let err = el(&[1.0, 2.0], 2).unwrap_err();
        assert_eq!(err, past_table());
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::Defect { why: WHY_TABLE })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    /// A fill whose face indices are past the faces given is not the setback split's: the
    /// caller's input, checked on entry, not an index past a table.
    #[test]
    fn a_kept_containment_with_a_face_past_the_faces_is_invalid_input() {
        let fill = Fill {
            patches: vec![quarter_cylinder(); 6],
            round: vec![0, 1, 2],
            face: vec![0, 0, 1],
            reversed: vec![false; 3],
            degree: 2,
        };
        let plane = [Face::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        )];
        let err = containment_kept(&Kernel::default(), &fill, &plane, 1e-6).unwrap_err();
        assert_eq!(err, fill_not_from_split());
        assert_eq!(err.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    /// A patch whose knots repeat past its degree has more control points than a one-span
    /// net of its degrees holds: the caller's fill, invalid input with `SM_ERR`, not an index
    /// past a table.
    #[test]
    fn a_patch_with_more_points_than_its_net_is_invalid_input() {
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        // knots 0^4 1^4 at degree 2: one span with 5 points in u, where (p+1) is 3 (the
        // NLib net takes them as given; create_canonical would clamp them away)
        let net = (0..5)
            .map(|i| {
                [0.0, 1.0]
                    .into_iter()
                    .map(|z| CPoint::new(f64::from(i), 1.0, z, NOW))
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 1.0, 1.0];
        let patch = BSplineSurface::from_gw_nurb(&NurbSurface::new(net, 2, 1, u, v).unwrap());
        let canonical = patch.canonical().unwrap();
        assert_eq!(canonical.u_multiplicities, vec![4, 4]);
        assert_eq!(canonical.control_points.len(), 10);
        let fill = Fill {
            patches: vec![patch],
            round: Vec::new(),
            face: Vec::new(),
            reversed: Vec::new(),
            degree: 2,
        };
        let plane = [Face::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )];
        // the hull stands 1 past the plane, past the tolerance: the bound is taken on the net
        let err = containment(&Kernel::default(), &fill, &plane, true, 0.5).unwrap_err();
        assert_eq!(err, fill_not_from_split());
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    /// Faces whose planes are parallel meet in no one point: a degenerate corner, with the
    /// `SM_ERR` status the bare status had.
    #[test]
    fn faces_meeting_in_no_point_are_degenerate() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let faces = [
            Face::plane(Point3::new(0.0, 0.0, 0.0), z),
            Face::plane(Point3::new(0.0, 0.0, 1.0), z),
            Face::plane(Point3::new(0.0, 0.0, 2.0), z),
        ];
        assert_eq!(graph::faces_common_point(&faces), None);
        let err = corner_step(CornerStep::SetbackFacesMeetInNoPoint);
        assert_eq!(err.kind(), crate::error::ErrorKind::Degenerate);
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    /// A bilinear patch over the unit square in the plane through `c` square to z; its
    /// `(0, 0.5)` is `c + (0, 0.5, 0)`.
    fn flat_patch(c: Point3) -> BSplineSurface {
        let mut pts = Vec::new();
        for x in [0.0, 1.0] {
            for y in [0.0, 1.0] {
                pts.push(Point3::new(c.x + x, c.y + y, c.z));
            }
        }
        BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap()
    }

    /// A fill of three rounds whose first and third setback patches lie behind their faces
    /// (convex) and whose second lies in front (concave): a corner of mixed convexity, so
    /// [`containment_kept`] looks for the faces' common point. With the faces of a box corner
    /// it has one and the saddle test runs; with three parallel planes it has none, and the
    /// stop is the degenerate step [`CornerStep::SetbackFacesMeetInNoPoint`].
    #[test]
    fn a_mixed_convexity_fill_on_faces_with_no_common_point_is_a_degenerate_step() {
        let mixed = |c: [Point3; 3]| Fill {
            patches: (0..6).map(|m| flat_patch(c[m % 3])).collect(),
            round: vec![0, 1, 2],
            face: vec![0, 1, 2],
            reversed: vec![false; 3],
            degree: 2,
        };
        let k = Kernel::default();
        let origin = Point3::new(0.0, 0.0, 0.0);

        let corner = [
            Face::plane(origin, Vec3::new(1.0, 0.0, 0.0)),
            Face::plane(origin, Vec3::new(0.0, 1.0, 0.0)),
            Face::plane(origin, Vec3::new(0.0, 0.0, 1.0)),
        ];
        let fill = mixed([
            Point3::new(-1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, -1.0),
        ]);
        // the control: a common point exists, so the stop is not taken
        assert!(containment_kept(&k, &fill, &corner, 1e-9).is_ok());

        let z = Vec3::new(0.0, 0.0, 1.0);
        let parallel = [
            Face::plane(Point3::new(0.0, 0.0, 0.0), z),
            Face::plane(Point3::new(0.0, 0.0, 1.0), z),
            Face::plane(Point3::new(0.0, 0.0, 2.0), z),
        ];
        let fill = mixed([
            Point3::new(0.0, 0.0, -1.0),
            Point3::new(0.0, 0.0, 2.0),
            Point3::new(0.0, 0.0, 1.0),
        ]);
        let err = containment_kept(&k, &fill, &parallel, 1e-9).unwrap_err();
        assert_eq!(err, corner_step(CornerStep::SetbackFacesMeetInNoPoint));
        assert_eq!(err.kind(), crate::error::ErrorKind::Degenerate);
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    /// The round of radius r along axis a of the box corner `x, y, z >= 0` over `[s, s + len]`,
    /// u along it, v across from its rail on face `(a + 1) % 3` to its rail on face
    /// `(a + 2) % 3`. Order 1: the ball's circle, the rational quadratic arc (`along` 1: linear
    /// along; 2: quadratic along, its middle row at a quarter of the way, so its speed varies;
    /// `c`: the arc's weights `1, c sqrt(1/2), c^2`, the same arc at another parameter). Order 2:
    /// the order-2 section at thumbweight 0, linear along.
    fn box_corner_round(
        a: usize,
        r: f64,
        s: f64,
        len: f64,
        order: usize,
        along: usize,
        c: f64,
    ) -> Surface {
        let (f, g) = ((a + 1) % 3, (a + 2) % 3);
        let at = |t: f64, at_f: f64, at_g: f64| {
            let mut p = [0.0; 3];
            p[a] = t;
            p[f] = at_f;
            p[g] = at_g;
            Point3::new(p[0], p[1], p[2])
        };
        let ts: Vec<f64> = if along == 1 {
            vec![s, s + len]
        } else {
            vec![s, s + 0.25 * len, s + len]
        };
        let (mut pts, mut w) = (Vec::new(), Vec::new());
        let nv = if order == 1 { 3 } else { 6 };
        for &t in &ts {
            let (r1, e, r2) = (at(t, 0.0, r), at(t, 0.0, 0.0), at(t, r, 0.0));
            if order == 1 {
                pts.extend([r1, e, r2]);
                w.extend([1.0, c * 0.5f64.sqrt(), c * c]);
            } else {
                pts.extend([r1, (r1 + e) * 0.5, e, e, (e + r2) * 0.5, r2]);
                w.extend([1.0, 0.4, 0.1, 0.1, 0.4, 1.0]);
            }
        }
        Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: ts.len() - 1,
                v_degree: nv - 1,
                control_points: &pts,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[ts.len(), ts.len()],
                v_multiplicities: &[nv, nv],
                u_knots: &[s, s + len],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&w),
                uv_domain: None,
            })
            .unwrap(),
        )
    }

    fn box_corner_faces() -> Vec<Face> {
        (0..3)
            .map(|f| {
                let mut n = [0.0; 3];
                n[f] = -1.0;
                Face {
                    point: Point3::new(0.0, 0.0, 0.0),
                    normal: Vec3::new(n[0], n[1], n[2]),
                    ..Face::default()
                }
            })
            .collect()
    }

    fn box_corner_edges(r: f64) -> Vec<Edge> {
        (0..3)
            .map(|a| {
                let mut d = [0.0; 3];
                d[a] = 1.0;
                Edge {
                    away: Vec3::new(d[0], d[1], d[2]),
                    radius: r,
                    faces: [(a + 1) % 3, (a + 2) % 3],
                }
            })
            .collect()
    }

    fn same_fill(a: &Fill, b: &Fill) {
        assert_eq!(a.round, b.round);
        assert_eq!(a.face, b.face);
        assert_eq!(a.reversed, b.reversed);
        assert_eq!(a.degree, b.degree);
        assert_eq!(a.patches.len(), b.patches.len());
        for (pa, pb) in a.patches.iter().zip(&b.patches) {
            let (ca, cb) = (pa.canonical().unwrap(), pb.canonical().unwrap());
            assert_eq!(ca.control_points, cb.control_points);
            assert_eq!(ca.weights, cb.weights);
        }
    }

    /// `fill_hole(k)` is `fill_hole_to` with both orders k: the G1 fill of three r 2 rounds
    /// set back by the rule at the least certifying scale, and the G2 fill of three order-2
    /// rounds.
    #[test]
    fn fill_hole_is_fill_hole_to_both_orders() {
        let k = Kernel::default();
        let faces = box_corner_faces();
        for order in [1, 2] {
            let r = 2.0;
            let mut setbacks = distances(&faces, &box_corner_edges(r)).unwrap().setbacks;
            if order == 1 {
                let scale = certified_scale(&k, &faces, &box_corner_edges(r), &setbacks, None)
                    .unwrap()
                    .scale;
                for x in &mut setbacks {
                    *x *= scale;
                }
            } else {
                // the G2 fill is certified convex only past the least scale of the
                // setbacks that certifies it (about five radii, #13775): the first on
                // this grid that does
                for scale in [4.0f64, 5.0, 5.5, 6.0, 8.0, 12.0] {
                    let grown: Vec<f64> = setbacks.iter().map(|&x| x * scale).collect();
                    let probe_rounds: Vec<Surface> = (0..3)
                        .map(|a| box_corner_round(a, r, grown[a], 10.0, order, 1, 1.0))
                        .collect();
                    let input: Vec<Round<'_>> = probe_rounds
                        .iter()
                        .zip(&grown)
                        .map(|(surface, &end)| Round {
                            surface,
                            along: SurfParamType::U,
                            end,
                            corner_above: false,
                        })
                        .collect();
                    if fill_hole(&k, &faces, &input, order, 1e-9).is_ok() {
                        setbacks = grown;
                        break;
                    }
                }
            }
            let rounds: Vec<Surface> = (0..3)
                .map(|a| box_corner_round(a, r, setbacks[a], 10.0, order, 1, 1.0))
                .collect();
            let input: Vec<Round<'_>> = rounds
                .iter()
                .zip(&setbacks)
                .map(|(surface, &end)| Round {
                    surface,
                    along: SurfParamType::U,
                    end,
                    corner_above: false,
                })
                .collect();
            let both = FillOrders {
                rounds: order,
                faces: order,
            };
            let a = fill_hole(&k, &faces, &input, order, 1e-9).unwrap();
            let b = fill_hole_to(&k, &faces, &input, both, 1e-9).unwrap();
            same_fill(&a, &b);
            if order == 1 {
                let mut stats = FillStats::default();
                let mut probe = Probe {
                    fill: true,
                    ..Probe::default()
                };
                let measured =
                    fill_hole_probe(&k, &faces, &input, 1e-9, &mut probe, &mut stats).unwrap();
                same_fill(&a, &measured);
                assert!(stats.qp_rows_built > 0);
                assert!(stats.qp_peak_rows_held <= stats.qp_rows_built);
                let first = stats;
                let repeated =
                    fill_hole_probe(&k, &faces, &input, 1e-9, &mut probe, &mut stats).unwrap();
                same_fill(&measured, &repeated);
                assert_eq!(
                    first, stats,
                    "work counters reset and repeat deterministically"
                );
            }
        }
        // a face order above the rounds' is refused
        let rounds: Vec<Surface> = (0..3)
            .map(|a| box_corner_round(a, 2.0, 3.0, 10.0, 1, 1, 1.0))
            .collect();
        let input: Vec<Round<'_>> = rounds
            .iter()
            .map(|surface| Round {
                surface,
                along: SurfParamType::U,
                end: 3.0,
                corner_above: false,
            })
            .collect();
        let up = FillOrders {
            rounds: 1,
            faces: 2,
        };
        assert!(fill_hole_to(&k, &faces, &input, up, 1e-9).is_err());
    }

    /// A circular round's geometric rows are its geometry's: two parametrizations of one round
    /// (linear along with the arc's own weights, against quadratic along at an uneven speed with
    /// the arc's weights scaled `1, 2, 4`) give the same rows to order 1 and 2, and the same
    /// jets (by the rails' mean arc length, in the section's standard form across); and a
    /// section that is no circular arc is refused.
    #[test]
    fn geometric_rows_are_the_geometry() {
        let k = Kernel::default();
        let (r, s, len) = (2.0, 3.0, 10.0);
        for order in [1, 2] {
            let mut out = Vec::new();
            let mut raw = Vec::new();
            for (along, c) in [(1, 1.0), (2, 2.0)] {
                let surface = box_corner_round(1, r, s, len, 1, along, c);
                let round = Round {
                    surface: &surface,
                    along: SurfParamType::U,
                    end: s,
                    corner_above: false,
                };
                let jets = round_jets(&k, &round, order).unwrap();
                let (rows, q) = geometric_rows(&jets.h, jets.q, order).unwrap();
                assert_eq!(rows.len(), order + 1);
                raw.push(jets.h);
                out.push((rows, q));
            }
            let ((ra, qa), (rb, qb)) = (&out[0], &out[1]);
            assert_eq!(qa, qb);
            let mut most = 0.0f64;
            for (row_a, row_b) in ra.iter().zip(rb) {
                for (ha, hb) in row_a.iter().zip(row_b) {
                    for c in 0..4 {
                        most = most.max((ha[c] - hb[c]).abs());
                    }
                }
            }
            assert!(
                most <= 1e-12 * (1.0 + r + s),
                "order {order}: rows differ by {most}"
            );
            // and so do their jets, the rows in the section's standard form across
            let mut jet_gap = 0.0f64;
            for (row_a, row_b) in raw[0].iter().zip(&raw[1]) {
                for (ha, hb) in row_a.iter().zip(row_b) {
                    for c in 0..4 {
                        jet_gap = jet_gap.max((ha[c] - hb[c]).abs());
                    }
                }
            }
            assert!(
                jet_gap <= 1e-12 * (1.0 + r + s),
                "order {order}: the jets differ by {jet_gap}"
            );
            // row 0 is the end section: its ends are the rails' ends
            let row0 = &ra[0];
            let (pa, pb) = (euclid(&row0[0]), euclid(&row0[*qa]));
            assert!(pa.distance(Point3::new(r, s, 0.0)) <= 1e-14 * (1.0 + s));
            assert!(pb.distance(Point3::new(0.0, s, r)) <= 1e-14 * (1.0 + s));
        }
        // an order-2 section is no circular arc
        let surface = box_corner_round(1, r, s, len, 2, 1, 1.0);
        let round = Round {
            surface: &surface,
            along: SurfParamType::U,
            end: s,
            corner_above: false,
        };
        let jets = round_jets(&k, &round, 1).unwrap();
        assert!(geometric_rows(&jets.h, jets.q, 1).is_err());
    }

    /// A certified fill's definition, refilled with its own certificate, rebuilds the
    /// fill's own patches (the certified degree is kept, not a lower one the certificate
    /// would have skipped past, #13775).
    #[test]
    fn a_certified_fill_s_refill_keeps_its_degree() {
        let k = Kernel::default();
        let faces = box_corner_faces();
        let r = 2.0;
        // the least setback whose fill certifies convex (bisection, the fork's harness)
        let setback = 10.347_656_25;
        let rounds: Vec<Surface> = (0..3)
            .map(|a| box_corner_round(a, r, setback, 10.0, 2, 1, 1.0))
            .collect();
        let input: Vec<Round<'_>> = rounds
            .iter()
            .zip([setback; 3])
            .map(|(surface, end)| Round {
                surface,
                along: SurfParamType::U,
                end,
                corner_above: false,
            })
            .collect();
        let fill = fill_hole(&k, &faces, &input, 2, 1e-9).unwrap();
        assert!(!fill.patches.is_empty());
        let definition = crate::surface::procedural_blend::corner::SetbackFill::create(
            &k, &faces, &input, 2, 1e-9, true, 0.0, true,
        )
        .unwrap();
        // the refill with the certificate the definition carries rebuilds the same patches
        assert!(
            definition.is_fill(&definition.refill(&k, true).unwrap(), &fill.patches),
            "the certified refill must keep the fill's own degree"
        );
    }

    #[test]
    fn binomials() {
        assert_eq!(binomial(5, 0).unwrap(), 1.0);
        assert_eq!(binomial(5, 2).unwrap(), 10.0);
        assert_eq!(binomial(8, 4).unwrap(), 70.0);
    }

    /// A fixed stream of test values: mixed signs and sizes, with exact zeros (both signs)
    /// and repeats, so the products and sums meet signed zeros and rounding ties.
    struct Values(u64);

    impl Values {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            let pick = self.0 % 16;
            let unit = (self.0 >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
            match pick {
                0 => 0.0,
                1 => -0.0,
                2 => 1.0,
                3 => -0.5,
                4 => unit * 1.0e-9,
                5 => unit * 1.0e6,
                _ => unit,
            }
        }

        fn many(&mut self, len: usize) -> Vec<f64> {
            (0..len).map(|_| self.next()).collect()
        }
    }

    fn same_bits(a: &[f64], b: &[f64]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    /// The energy's rows as the fill computed them before [`energy_over`]: each entry its
    /// own dot product, `u` by `u`.
    fn energy_over_by_entry(
        ae: &[f64],
        e0: &[f64],
        xp: &[f64],
        z: &[Vec<f64>],
        unknowns: usize,
    ) -> (Vec<f64>, Vec<f64>) {
        let (le, free) = (e0.len(), z.len());
        let mut mm = vec![0.0; le * free];
        let mut rr = vec![0.0; le];
        for i in 0..le {
            let mut s = e0[i];
            for u in 0..unknowns {
                s += ae[i * unknowns + u] * xp[u];
            }
            rr[i] = -s;
            for (f, zf) in z.iter().enumerate() {
                let mut t = 0.0;
                for u in 0..unknowns {
                    t += ae[i * unknowns + u] * zf[u];
                }
                mm[i * free + f] = t;
            }
        }
        (mm, rr)
    }

    /// [`least_squares`] as it was before its columns were summed in one pass: each
    /// column's reflection summed and applied in turn.
    fn least_squares_by_column(
        mut mm: Vec<f64>,
        mut c: Vec<f64>,
        rows: usize,
        cols: usize,
        tol: f64,
    ) -> Option<Vec<f64>> {
        if rows < cols {
            return None;
        }
        let mut diag = vec![0.0; cols];
        for k in 0..cols {
            let mut norm = 0.0;
            for i in k..rows {
                norm += mm[i * cols + k] * mm[i * cols + k];
            }
            let norm = sqrt(norm);
            if !(norm > 0.0) {
                return None;
            }
            let alpha = if mm[k * cols + k] > 0.0 { -norm } else { norm };
            let mut v: Vec<f64> = (k..rows).map(|i| mm[i * cols + k]).collect();
            v[0] -= alpha;
            let dv: f64 = v.iter().fold(0.0, |d, &vi| d + vi * vi);
            if dv > 0.0 {
                for j in k..cols {
                    let mut s = 0.0;
                    for i in k..rows {
                        s += v[i - k] * mm[i * cols + j];
                    }
                    let s = 2.0 * s / dv;
                    for i in k..rows {
                        mm[i * cols + j] -= s * v[i - k];
                    }
                }
                let mut s = 0.0;
                for i in k..rows {
                    s += v[i - k] * c[i];
                }
                let s = 2.0 * s / dv;
                for i in k..rows {
                    c[i] -= s * v[i - k];
                }
            }
            diag[k] = mm[k * cols + k];
        }
        let max = diag.iter().fold(0.0, |m: f64, d| smax(m, d.abs()));
        if diag.iter().any(|d| !(d.abs() > tol * max)) {
            return None;
        }
        let mut y = vec![0.0; cols];
        for k in (0..cols).rev() {
            let mut s = c[k];
            for j in k + 1..cols {
                s -= mm[k * cols + j] * y[j];
            }
            y[k] = s / mm[k * cols + k];
        }
        Some(y)
    }

    #[test]
    fn energy_rows_have_the_bits_of_their_dot_products() {
        let mut values = Values(0x9e37_79b9_7f4a_7c15);
        for (le, unknowns, free) in [(1, 1, 1), (7, 3, 2), (40, 17, 5), (300, 54, 12), (9, 0, 0)] {
            for _ in 0..4 {
                let ae = values.many(le * unknowns);
                let e0 = values.many(le);
                let xp = values.many(unknowns);
                let z: Vec<Vec<f64>> = (0..free).map(|_| values.many(unknowns)).collect();
                let (mm, rr) = energy_over(&ae, &e0, &xp, &z, unknowns).unwrap();
                let (want_mm, want_rr) = energy_over_by_entry(&ae, &e0, &xp, &z, unknowns);
                assert!(same_bits(&mm, &want_mm), "mm at {le} x {unknowns} x {free}");
                assert!(same_bits(&rr, &want_rr), "rr at {le} x {unknowns} x {free}");
            }
        }
        let mut values = Values(7);
        let (ae, e0, xp) = (values.many(12), values.many(4), values.many(3));
        let (mm, rr) = energy_over(&ae, &e0, &xp, &[], 3).unwrap();
        let (want_mm, want_rr) = energy_over_by_entry(&ae, &e0, &xp, &[], 3);
        assert!(
            same_bits(&mm, &want_mm) && same_bits(&rr, &want_rr),
            "no free unknowns"
        );
        assert!(energy_over(&ae, &e0, &xp, &[vec![0.0; 2]], 3).is_err());
        assert!(energy_over(&ae[1..], &e0, &xp, &[], 3).is_err());
    }

    #[test]
    fn least_squares_has_the_bits_of_its_column_by_column_reflections() {
        let mut values = Values(0x2545_f491_4f6c_dd1d);
        let mut solved = 0;
        for (rows, cols) in [
            (1, 1),
            (3, 2),
            (6, 6),
            (25, 7),
            (120, 18),
            (432, 30),
            (2, 3),
        ] {
            for _ in 0..4 {
                let mm = values.many(rows * cols);
                let c = values.many(rows);
                let got = least_squares(mm.clone(), c.clone(), rows, cols, 1.0e-12).unwrap();
                let want = least_squares_by_column(mm, c, rows, cols, 1.0e-12);
                match (&got, &want) {
                    (Some(g), Some(w)) => {
                        assert!(same_bits(g, w), "{rows} x {cols}");
                        solved += 1;
                    }
                    (None, None) => {}
                    _ => panic!("{rows} x {cols}: {got:?} against {want:?}"),
                }
            }
        }
        assert!(solved >= 20, "only {solved} systems solved");
        assert!(least_squares(vec![1.0; 5], vec![1.0; 3], 3, 2, 1.0e-12).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
