
    use super::*;
    use crate::error::blend::BlendFailure;
    use crate::error::SM_ERR_NULL_POINTER;
    use crate::nurbs::b_spline_curve::KnotType;
    use crate::nurbs::b_spline_surface::{
        BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
    };

    /// A solver without a surface generator has no contact order: a defect with its
    /// reason, that keeps the bare `Upstream`'s status (#13790, #15034).
    #[test]
    fn a_solver_without_surface_generator_has_no_contact_order() {
        let solver = FilletSolver::new(1e-5, 1e-3, 0.017);
        let e = section_contact_order(&solver).unwrap_err();
        assert_eq!(e.operation(), OP_ORDER);
        assert_eq!(
            (e.blend_failure(), e.upstream_status()),
            (
                Some(&BlendFailure::Defect {
                    why: NO_SURFACE_GENERATOR
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
    }

    /// The fillet surface `S(u, v) = (2v − 1, u, 0)` (its section along u, its rails at
    /// u = 0 and 1) and an end surface `E(u, v) = (u − 1/2 + b(u), u, 2v − 1)` that holds the
    /// rib `x = y − 1/2 + b(y)`: `b` is one cubic B-spline of height `bump` on
    /// `[0.38, 0.42]`, between the station t = 3/8 and its span's midpoint 7/16, zero at
    /// every station and midpoint of 8 spans.
    fn bumped_rib_surfaces(bump: f64) -> (Surface, Surface) {
        bumped_rib_surfaces_at(bump, 0.38)
    }

    /// [`bumped_rib_surfaces`] with the bump on `[from, from + 0.04]`.
    fn bumped_rib_surfaces_at(bump: f64, from: f64) -> (Surface, Surface) {
        let p = Point3::new;
        let fillet = BSplineSurface::create_bilinear_surface(
            p(-1.0, 0.0, 0.0),
            p(-1.0, 1.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
        )
        .unwrap();
        let knots = [
            0.0,
            0.25,
            from,
            from + 0.01,
            from + 0.02,
            from + 0.03,
            from + 0.04,
            0.5,
            0.75,
            1.0,
        ];
        let mult = [4, 1, 1, 1, 1, 1, 1, 1, 1, 4];
        let full: Vec<f64> = knots
            .iter()
            .zip(mult)
            .flat_map(|(&x, m)| std::iter::repeat_n(x, m))
            .collect();
        let mut pts = Vec::new();
        for i in 0..full.len() - 4 {
            // the Greville abscissa: y = u exactly, and x = y − 1/2 off the bump
            let y = (full[i + 1] + full[i + 2] + full[i + 3]) / 3.0;
            let x = y - 0.5 + if i == 5 { bump } else { 0.0 };
            pts.push(p(x, y, -1.0));
            pts.push(p(x, y, 1.0));
        }
        let end = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 3,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &mult,
            v_multiplicities: &[2, 2],
            u_knots: &knots,
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        (Surface::from(fillet), Surface::from(end))
    }

    /// A rib that passes every span's midpoint but leaves the end surface between the
    /// stations (#17744): the bump of 1e-3 on the end surface lies between a station and
    /// the next midpoint of 8 spans. On `main` it is returned 4.7e-4 off the end surface;
    /// the certificate refines it until it follows the bump, its three curves within its
    /// bound and the bound within the tolerance.
    #[test]
    fn a_rib_off_the_end_surface_between_its_stations_is_refined() {
        let k = Kernel::default();
        let tol = 1e-5;
        let (fillet, end) = bumped_rib_surfaces(1e-3);
        let rib = tangent_end_rib(
            &k,
            &fillet,
            &end,
            2,
            Point3::new(-0.5, 0.0, 0.0),
            Point3::new(0.5, 1.0, 0.0),
            None,
            false,
            tol,
            0.0,
        )
        .unwrap();
        let worst = farthest_off(&k, &rib, &fillet, &end);
        assert!(
            worst <= tol,
            "the rib is {worst:e} off a surface (tolerance {tol:e})"
        );
        let bound = rib.bound.unwrap();
        assert!(bound <= tol, "{bound:e}");
        assert!(worst <= bound + 1e-12, "{worst:e} > {bound:e}");
        let same = same_parameter_off(&k, &rib, &fillet, &end, &|t| on_bumped_rib(&k, &end, t));
        assert!(same <= bound + 1e-12, "{same:e} > {bound:e}");
    }

    /// "Certify geometry" off: the same rib is sampled, not certified (no bound), and its
    /// quarter-point samples refine it past the bump that its midpoints miss: its curves are
    /// within the tolerance of both surfaces at 1001 parameters. Sampled at the midpoints
    /// alone (upstream's check, the certified kernel's on faces it cannot enclose), it is
    /// returned 4.7e-4 off the end surface.
    #[test]
    fn a_fast_rib_off_the_end_surface_between_its_stations_is_refined_by_its_samples() {
        let k = Kernel {
            certify_geometry: false,
            ..Kernel::default()
        };
        let tol = 1e-5;
        let (fillet, end) = bumped_rib_surfaces(1e-3);
        let rib = tangent_end_rib(
            &k,
            &fillet,
            &end,
            2,
            Point3::new(-0.5, 0.0, 0.0),
            Point3::new(0.5, 1.0, 0.0),
            None,
            false,
            tol,
            0.0,
        )
        .unwrap();
        assert_eq!(rib.bound, None);
        let worst = farthest_off(&k, &rib, &fillet, &end);
        assert!(
            worst <= tol,
            "the rib is {worst:e} off a surface (tolerance {tol:e})"
        );
        let same = same_parameter_off(&k, &rib, &fillet, &end, &|t| on_bumped_rib(&k, &end, t));
        assert!(same <= tol, "{same:e} > {tol:e}");
        // the certified kernel's rib of the same surfaces is the certified one, bounded
        let certified = tangent_end_rib(
            &Kernel::default(),
            &fillet,
            &end,
            2,
            Point3::new(-0.5, 0.0, 0.0),
            Point3::new(0.5, 1.0, 0.0),
            None,
            false,
            tol,
            0.0,
        )
        .unwrap();
        assert!(certified.bound.is_some_and(|b| b <= tol));
    }

    /// The bumped surfaces' rib point at `t`: the section is `y = t` (the fillet surface's
    /// u), on the end surface at `(t, 1/2)` (its `y` is `u`, its `z` is `2v − 1`).
    fn on_bumped_rib(k: &Kernel, end: &Surface, t: f64) -> Point3 {
        end.evaluate_point(k, Point2::new(t, 0.5)).unwrap()
    }

    /// The farthest each of the rib's curves is from the rib point `exact(t)` at the same
    /// parameter, at 1001 parameters: the 3D curve's point, and each UV curve's point on its
    /// surface. The bound claims this distance.
    fn same_parameter_off(
        k: &Kernel,
        rib: &TangentEndRib,
        fillet: &Surface,
        end: &Surface,
        exact: &dyn Fn(f64) -> Point3,
    ) -> f64 {
        let ivl = rib.curve_3d.natural_interval();
        let on = |c: &BSplineCurve, s: &Surface, t: f64| {
            let p = c.evaluate_point(t).unwrap();
            s.evaluate_point(k, Point2::new(p.x, p.y)).unwrap()
        };
        let mut worst: f64 = 0.0;
        for i in 0..=1000 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 1000.0;
            let x = exact(t);
            for y in [
                rib.curve_3d.evaluate_point(t).unwrap(),
                on(&rib.fillet_uv, fillet, t),
                on(&rib.end_uv, end, t),
            ] {
                worst = worst.max(y.distance(x));
            }
        }
        worst
    }

    /// [`same_parameter_off`] at the parameters `2^-k` of the way from the rib's start,
    /// `k = 1..=48`: toward its tangent end, below where its graded pieces stop.
    fn near_end_off(
        k: &Kernel,
        rib: &TangentEndRib,
        fillet: &Surface,
        end: &Surface,
        exact: &dyn Fn(f64) -> Point3,
    ) -> f64 {
        let ivl = rib.curve_3d.natural_interval();
        let on = |c: &BSplineCurve, s: &Surface, t: f64| {
            let p = c.evaluate_point(t).unwrap();
            s.evaluate_point(k, Point2::new(p.x, p.y)).unwrap()
        };
        let mut worst: f64 = 0.0;
        for i in 1..=48 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * det::powi(0.5_f64, i);
            let x = exact(t);
            for y in [
                rib.curve_3d.evaluate_point(t).unwrap(),
                on(&rib.fillet_uv, fillet, t),
                on(&rib.end_uv, end, t),
            ] {
                worst = worst.max(y.distance(x));
            }
        }
        worst
    }

    /// The farthest the rib's curves are from the surfaces, at 1001 parameters: the 3D
    /// curve from either surface, the fillet UV curve's point from the end surface, the end
    /// UV curve's point from the fillet surface. Each is at most the curve's distance from
    /// the rib point at the same parameter, which lies on both.
    fn farthest_off(k: &Kernel, rib: &TangentEndRib, fillet: &Surface, end: &Surface) -> f64 {
        let opts = DropPointOptions::default();
        let ivl = rib.curve_3d.natural_interval();
        let on = |c: &BSplineCurve, s: &Surface, t: f64| {
            let p = c.evaluate_point(t).unwrap();
            s.evaluate_point(k, Point2::new(p.x, p.y)).unwrap()
        };
        let mut worst: f64 = 0.0;
        for i in 0..=1000 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 1000.0;
            let x = rib.curve_3d.evaluate_point(t).unwrap();
            let points = [
                (x, fillet),
                (x, end),
                (on(&rib.fillet_uv, fillet, t), end),
                (on(&rib.end_uv, end, t), fillet),
            ];
            for (x, s) in points {
                let dom = s.natural_uv_domain_with_nurb(k).unwrap();
                let d = s
                    .drop_point::<crate::surface::surface::p4::NoObject>(k, x, &dom, &opts)
                    .unwrap();
                assert!(d.success);
                worst = worst.max(d.gap);
            }
        }
        worst
    }

    /// A face the certificate does not enclose (#17744): the clean rib's fillet plane as an
    /// offset surface (0.1 off, the plane `z = c`), the rib the line `x = y − 1/2` there.
    /// It is built as `main` builds it, on its spans' midpoints, and claims no bound.
    #[test]
    fn a_rib_on_a_face_not_enclosed_is_built_without_a_bound() {
        let k = Kernel::default();
        let (plane, end) = bumped_rib_surfaces(0.0);
        let fillet = Surface::from(
            crate::surface::offset_surface::OffsetSurface::new(
                &k,
                0.1,
                plane,
                true,
                crate::surface::offset_surface::SS_UNKNOWN,
            )
            .unwrap(),
        );
        let c = fillet.evaluate_point(&k, Point2::new(0.5, 0.5)).unwrap().z;
        let (p, q) = (Point3::new(-0.5, 0.0, c), Point3::new(0.5, 1.0, c));
        let tol = 1e-5;
        let rib = tangent_end_rib(&k, &fillet, &end, 2, p, q, None, false, tol, 0.0).unwrap();
        assert_eq!(rib.bound, None);
        let worst = farthest_off(&k, &rib, &fillet, &end);
        assert!(worst <= tol, "{worst:e}");
    }

    /// A rib on a face the certificate does not enclose (the offset of the flat fillet) to
    /// the end surface bumped on `[0.42, 0.46]`, over the midpoint 7/16 of 8 spans, asked
    /// within 1e-9: the cubic through 1024 stations still
    /// misses the bump's third-derivative jumps by more at a span's midpoint, so no station
    /// count fits it. Not within the tolerance, with its stations and halvings, keeping
    /// upstream's `SM_ERR`.
    /// A regular rib on a face not enclosed (the offset of the flat fillet; the rib is a
    /// line, which any count fits) whose first station stops at every span count up to 512,
    /// so each moves on to the next, and whose first midpoint stops at 1024 spans, the cap,
    /// after all its stations solved: the fit built there is never measured. The stopped
    /// midpoint is reported at its t = 1/2048, keeping upstream's `SM_ERR`, not as a fit past
    /// its cap.
    #[test]
    fn a_rib_whose_last_midpoint_solve_stops_names_the_midpoint() {
        let k = Kernel::default();
        let (plane, end) = bumped_rib_surfaces(0.0);
        let fillet = Surface::from(
            crate::surface::offset_surface::OffsetSurface::new(
                &k,
                0.1,
                plane,
                true,
                crate::surface::offset_surface::SS_UNKNOWN,
            )
            .unwrap(),
        );
        let c = fillet.evaluate_point(&k, Point2::new(0.5, 0.5)).unwrap().z;
        let (p, q) = (Point3::new(-0.5, 0.0, c), Point3::new(0.5, 1.0, c));
        // the first station of 1024 spans is the first solve let through; after it, only the
        // first midpoint, 1/2048, stops
        let at_cap = std::cell::Cell::new(false);
        let stopping = |solve: &RibSolve<'_>, t: f64, alpha: f64, uv: Point2| {
            if t == 1.0 / 1024.0 {
                at_cap.set(true);
            }
            if !at_cap.get() || t == 1.0 / 2048.0 {
                return Ok(None);
            }
            solve(t, alpha, uv)
        };
        let err = tangent_end_rib_with(
            &k,
            &fillet,
            &end,
            2,
            [p, q],
            None,
            false,
            1e-6,
            None,
            &core::cell::Cell::new(false),
            true,
            &stopping,
        )
        .unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::RibStationNotSolved { t: 1.0 / 2048.0 }),
            "{err:?}"
        );
        assert!(!matches!(
            err.blend_failure(),
            Some(BlendFailure::RibFitCap { .. })
        ));
        assert_eq!(err.upstream_status(), Some(crate::error::SM_ERR));
        // the same rib through the routine's own solve builds
        assert!(tangent_end_rib(&k, &fillet, &end, 2, p, q, None, false, 1e-6, 0.0).is_ok());
    }

    #[test]
    fn a_rib_on_a_face_not_enclosed_that_no_station_count_fits_names_the_cap() {
        let k = Kernel::default();
        let (plane, end) = bumped_rib_surfaces_at(1e-3, 0.42);
        let fillet = Surface::from(
            crate::surface::offset_surface::OffsetSurface::new(
                &k,
                0.1,
                plane,
                true,
                crate::surface::offset_surface::SS_UNKNOWN,
            )
            .unwrap(),
        );
        let c = fillet.evaluate_point(&k, Point2::new(0.5, 0.5)).unwrap().z;
        let (p, q) = (Point3::new(-0.5, 0.0, c), Point3::new(0.5, 1.0, c));
        let err = tangent_end_rib(&k, &fillet, &end, 2, p, q, None, false, 1e-9, 0.0).unwrap_err();
        assert!(
            matches!(err.blend_failure(), Some(BlendFailure::RibFitCap { .. })),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::NotWithinTolerance);
        assert!(!err.is_defect() && !err.is_refusal());
        assert_eq!(err.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// An end surface that is the fillet surface itself: both ends lie on both, but at every
    /// station the rib point's Newton system is singular (the end surface's tangent plane
    /// holds the fillet's along direction), so no span count gets its stations and no fit is
    /// built. The stopped solve is reported at the last station tried (t = 1/1024 of the cap's
    /// span count), not as a fit past its cap or not certified, keeping upstream's `SM_ERR`.
    #[test]
    fn a_rib_whose_stations_never_solve_names_the_stopped_station() {
        let k = Kernel::default();
        let (fillet, _) = bumped_rib_surfaces(0.0);
        let end = fillet.clone();
        let err = tangent_end_rib(
            &k,
            &fillet,
            &end,
            2,
            Point3::new(-0.5, 0.0, 0.0),
            Point3::new(0.5, 1.0, 0.0),
            None,
            false,
            1e-6,
            0.0,
        )
        .unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::RibStationNotSolved { t: 1.0 / 1024.0 }),
            "{err:?}"
        );
        assert!(err.is_defect() && !err.is_refusal());
        assert_eq!(err.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// A zero-speed rib (contact order 3) whose end surface is singular at the tangent end:
    /// `E(u, v) = (u − 1/2, u, (2v − 1) u)` collapses its row u = 0 to the tangent end, so its
    /// derivatives there span no plane. No zero-speed rib is built at a singular point: a
    /// construction not built, named with the end surface's parameters there, keeping
    /// upstream's `SM_ERR`.
    #[test]
    fn a_zero_speed_rib_at_a_singular_end_surface_is_not_built() {
        let k = Kernel::default();
        let p = Point3::new;
        let (fillet, _) = bumped_rib_surfaces(0.0);
        let end = Surface::from(
            BSplineSurface::create_bilinear_surface(
                p(-0.5, 0.0, 0.0),
                p(0.5, 1.0, -1.0),
                p(-0.5, 0.0, 0.0),
                p(0.5, 1.0, 1.0),
            )
            .unwrap(),
        );
        let err = tangent_end_rib(
            &k,
            &fillet,
            &end,
            3,
            p(-0.5, 0.0, 0.0),
            p(0.5, 1.0, 0.0),
            None,
            false,
            1e-6,
            0.0,
        )
        .unwrap_err();
        assert!(
            matches!(
                err.blend_failure(),
                Some(BlendFailure::TangentEndSingular { u, .. }) if *u == 0.0
            ),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::Unsupported);
        assert!(!err.is_defect() && !err.is_refusal());
        assert_eq!(err.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// The same surfaces without the bump: the rib is the line `x = y − 1/2` on `z = 0`. It
    /// is certified, the tangent end's span included ([`certificate`]'s graded pieces and
    /// its bound near the end), with a stored bound within the tolerance that holds the
    /// sampled distances (the rib lies on both surfaces, so a curve point's distance from
    /// one is at most its distance from the rib point; 1e-12 for the projection's rounding).
    #[test]
    fn a_rib_on_its_surfaces_is_certified_within_the_tolerance() {
        let k = Kernel::default();
        let tol = 1e-5;
        let (fillet, end) = bumped_rib_surfaces(0.0);
        let rib = tangent_end_rib(
            &k,
            &fillet,
            &end,
            2,
            Point3::new(-0.5, 0.0, 0.0),
            Point3::new(0.5, 1.0, 0.0),
            None,
            false,
            tol,
            0.0,
        )
        .unwrap();
        let bound = rib.bound.unwrap();
        assert!(bound <= tol, "{bound:e}");
        let worst = farthest_off(&k, &rib, &fillet, &end);
        assert!(worst <= bound + 1e-12, "{worst:e} > {bound:e}");
        let same = same_parameter_off(&k, &rib, &fillet, &end, &|t| on_bumped_rib(&k, &end, t));
        assert!(same <= bound + 1e-12, "{same:e} > {bound:e}");
    }

    /// A quarter cylinder of radius `r` round the y axis lifted by `r`, its section along u
    /// (the rail u = 0 the line `x = z = 0`, u = 1 the line `x = z = r`), and an end surface
    /// `z = (x² / 2 + 2 y²) / (2 r)`, biquadratic, that touches it at the origin with a
    /// curvature across the section half the cylinder's: a true tangent end of contact
    /// order 2, the rib `y ≈ x / 2` from it. Returned with the rib's other end.
    fn tangent_end_surfaces(r: f64) -> (Surface, Surface, Point3) {
        let p = Point3::new;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let (y0, y1) = (-r, r);
        let mut pts = Vec::new();
        for q in [p(0.0, 0.0, 0.0), p(r, 0.0, 0.0), p(r, 0.0, r)] {
            pts.push(p(q.x, y0, q.z));
            pts.push(p(q.x, y1, q.z));
        }
        let fillet = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0, 1.0, w, w, 1.0, 1.0]),
            uv_domain: None,
        })
        .unwrap();
        // z = c x² + b y² over x in [−r/4, 5r/4], y in [−r, r]: a quadratic's Bernstein
        // coefficients on [x0, x0 + h] are c x0², c x0 (x0 + h), c (x0 + h)²
        let (c, b) = (1.0 / (4.0 * r), 1.0 / r);
        let bern =
            |k: f64, x0: f64, h: f64| [k * x0 * x0, k * x0 * (x0 + h), k * (x0 + h) * (x0 + h)];
        let (x0, hx, hy) = (-0.25 * r, 1.5 * r, 2.0 * r);
        let (zx, zy) = (bern(c, x0, hx), bern(b, y0, hy));
        let mut pts = Vec::new();
        let halves = [0.0, 0.5, 1.0];
        for (fx, zi) in halves.iter().zip(zx) {
            for (fy, zj) in halves.iter().zip(zy) {
                pts.push(p(x0 + hx * fx, y0 + hy * fy, zi + zj));
            }
        }
        let end = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 2,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        // the other rail: x = z = r, on the end surface where b y² = r − c r²
        let other = p(r, ((r - c * r * r) / b).sqrt(), r);
        (Surface::from(fillet), Surface::from(end), other)
    }

    /// The third outcome of the tangent end's span (#17744, the maintainer's answer on
    /// #18674): on a true tangent end of a larger round (radius 160), both faces enclosed
    /// (NURBS), the certificate's graded pieces stop at `t*` near the tangent end, where the
    /// bound over `[0, t*]` is not within the tolerance, neither by the ring about the tangent
    /// end nor by the bands about the fillet UV curve. The span is accepted on `main`'s
    /// midpoint check, every other span certified, and the rib makes no claim.
    #[test]
    fn a_rib_whose_tangent_end_is_not_bounded_is_built_without_a_bound() {
        let k = Kernel::default();
        let tol = 1e-5;
        let (fillet, end, other) = tangent_end_surfaces(160.0);
        assert!(certificate::Face::of(&k, &fillet).unwrap().is_some());
        assert!(certificate::Face::of(&k, &end).unwrap().is_some());
        let p = Point3::new(0.0, 0.0, 0.0);
        let rib = tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, 0.0).unwrap();
        assert_eq!(rib.bound, None);
        let worst = farthest_off(&k, &rib, &fillet, &end);
        assert!(worst <= tol, "{worst:e}");
    }

    /// A rib on a face not enclosed keeps upstream's points (bherbruck on #18674): only a
    /// rib on enclosed faces settles them ([`settled_point`]). The large round of
    /// [`tangent_end_surfaces`] (radius 40) with its end surface as a zero offset of itself,
    /// which is not enclosed: at each station the 3D curve passes through the point
    /// [`tangent_end_rib_point`] solves from upstream's guess (within 1e-13), as on `main`, where
    /// settling would have moved a station by more than 1e-12.
    #[test]
    fn a_rib_on_a_face_not_enclosed_keeps_upstreams_points() {
        use crate::surface::offset_surface::{OffsetSurface, SS_UNKNOWN};
        let k = Kernel::default();
        let tol = 1e-5;
        let (fillet, base, other) = tangent_end_surfaces(40.0);
        let end = Surface::from(OffsetSurface::new(&k, 0.0, base, true, SS_UNKNOWN).unwrap());
        assert!(certificate::Face::of(&k, &end).unwrap().is_none());
        let p = Point3::new(0.0, 0.0, 0.0);
        let rib = tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, 0.0).unwrap();
        assert_eq!(rib.bound, None);
        // upstream's stations t = j / n (a cubic through n + 1 points has n + 1 control
        // points), each solved from the chord's guess, then the last two points carried
        // on, the last from the other end's
        let n = rib.curve_3d.number_control_points().unwrap() - 1;
        let opts = DropPointOptions::default();
        let drop = |s: &Surface, x: Point3| {
            let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
            s.drop_point::<crate::surface::surface::p4::NoObject>(&k, x, &dom, &opts)
                .unwrap()
                .result_uv
        };
        let (f0, f1, e0, e1) = (
            drop(&fillet, p),
            drop(&fillet, other),
            drop(&end, p),
            drop(&end, other),
        );
        // the section along u: sigma is u, alpha v
        assert!(
            f0.x.abs() < 1e-9 && (f1.x - 1.0).abs() < 1e-9,
            "{f0:?} {f1:?}"
        );
        let (mut alphas, mut es) = (vec![f0.y], vec![e0]);
        let (mut off_main, mut moved) = (0.0_f64, 0.0_f64);
        for j in 1..=n {
            #[allow(clippy::cast_precision_loss)]
            let t = j as f64 / n as f64;
            let (alpha, uv) = if j == n {
                (f1.y, e1)
            } else if j == 1 {
                (
                    f0.y + (f1.y - f0.y) * t,
                    Point2::new(e0.x + (e1.x - e0.x) * t, e0.y + (e1.y - e0.y) * t),
                )
            } else {
                let (a1, a2, u1, u2) = (alphas[j - 1], alphas[j - 2], es[j - 1], es[j - 2]);
                (
                    2.0 * a1 - a2,
                    Point2::new(2.0 * u1.x - u2.x, 2.0 * u1.y - u2.y),
                )
            };
            let sigma = f0.x + (f1.x - f0.x) * t;
            let point = tangent_end_rib_point(&k, &fillet, &end, 0, sigma, alpha, uv, None)
                .unwrap()
                .unwrap();
            let (a, e, x) = point;
            alphas.push(a);
            es.push(e);
            let settled = settled_point(&k, &fillet, &end, 0, sigma, point, None).unwrap();
            moved = moved.max(settled.2.distance(x));
            if j < n {
                off_main = off_main.max(rib.curve_3d.evaluate_point(t).unwrap().distance(x));
            }
        }
        println!("stations {n}: off main's points {off_main:e}, settling moves {moved:e}");
        assert!(off_main <= 1e-13, "{off_main:e}");
        assert!(moved > 1e-12, "{moved:e}");
    }

    /// The rib point at `t` of [`tangent_end_surfaces`]: the section `sigma = t` gives the
    /// cylinder's `x` and `z`, and the end surface `y = sqrt(r z − x² / 4)`.
    fn on_tangent_rib(k: &Kernel, fillet: &Surface, r: f64, t: f64) -> Point3 {
        let q = fillet.evaluate_point(k, Point2::new(t, 0.5)).unwrap();
        Point3::new(q.x, (r * q.z - q.x * q.x / 4.0).max(0.0).sqrt(), q.z)
    }

    /// A true tangent end of contact order 2 on a small round (radius 1, the surfaces of
    /// [`tangent_end_surfaces`]): the first span is certified to the tangent end, its
    /// `[0, t*]` bounded without the Jacobian, and the bound holds each curve's distance
    /// from the closed-form rib at the same parameter.
    #[test]
    fn a_rib_at_a_true_tangent_end_is_certified_within_the_tolerance() {
        let k = Kernel::default();
        let tol = 1e-5;
        let r = 1.0;
        let (fillet, end, other) = tangent_end_surfaces(r);
        let p = Point3::new(0.0, 0.0, 0.0);
        let rib = tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, 0.0).unwrap();
        let bound = rib.bound.unwrap();
        assert!(bound <= tol, "{bound:e}");
        let same = same_parameter_off(&k, &rib, &fillet, &end, &|t| {
            on_tangent_rib(&k, &fillet, r, t)
        });
        assert!(same <= bound + 1e-12, "{same:e} > {bound:e}");
    }

    /// A true tangent end of contact order 2 on a large round (radius 40, the surfaces of
    /// [`tangent_end_surfaces`], both NURBS; #19140): the graded pieces stop at `t*` near
    /// the tangent end, where a ring about the fixed centre `alpha0` costs more than the
    /// tolerance. The rib is still bounded up to its tangent end, and the bound holds each
    /// curve's distance from the closed-form rib at the same parameter, also at parameters
    /// down to `2^-48`, inside the part next to the tangent end.
    #[test]
    fn a_rib_at_a_true_tangent_end_of_a_large_round_is_certified_within_the_tolerance() {
        let k = Kernel::default();
        let tol = 1e-5;
        let r = 40.0;
        let (fillet, end, other) = tangent_end_surfaces(r);
        let p = Point3::new(0.0, 0.0, 0.0);
        let rib = tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, 0.0).unwrap();
        let bound = rib.bound.unwrap();
        assert!(bound <= tol, "{bound:e}");
        let exact = |t| on_tangent_rib(&k, &fillet, r, t);
        let same = same_parameter_off(&k, &rib, &fillet, &end, &exact);
        assert!(same <= bound + 1e-12, "{same:e} > {bound:e}");
        let near = near_end_off(&k, &rib, &fillet, &end, &exact);
        assert!(near <= bound + 1e-12, "{near:e} > {bound:e}");
    }

    /// [`tangent_end_surfaces`] with its end surface lifted by `d` along z, its normal at the
    /// tangent end (the origin): `z = x² / (4 r) + y² / r + d`. It stands `d` off the tangent
    /// end, as the end face of a seam held as a touch does. The fillet surface
    /// (`z = r − sqrt(r² − x²)`) meets it on `y² = r z − x² / 4 − r d`: lowered (`d < 0`), a
    /// curve that reaches the rail `sqrt(r |d|)` along it from the tangent end; lifted, one
    /// that stops short of the rail, at `x ≈ 2 sqrt(r d)`. Returned with the rib's other
    /// end, on the rail `x = z = r`.
    fn standoff_surfaces(r: f64, d: f64) -> (Surface, Surface, Point3) {
        let p = Point3::new;
        let (fillet, _, _) = tangent_end_surfaces(r);
        let (y0, c, b) = (-r, 1.0 / (4.0 * r), 1.0 / r);
        let bern =
            |k: f64, x0: f64, h: f64| [k * x0 * x0, k * x0 * (x0 + h), k * (x0 + h) * (x0 + h)];
        let (x0, hx, hy) = (-0.25 * r, 1.5 * r, 2.0 * r);
        let (zx, zy) = (bern(c, x0, hx), bern(b, y0, hy));
        let mut pts = Vec::new();
        let halves = [0.0, 0.5, 1.0];
        for (fx, zi) in halves.iter().zip(zx) {
            for (fy, zj) in halves.iter().zip(zy) {
                pts.push(p(x0 + hx * fx, y0 + hy * fy, zi + zj + d));
            }
        }
        let end = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 2,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        let other = p(r, ((r - c * r * r - d) / b).sqrt(), r);
        (fillet, Surface::from(end), other)
    }

    /// The point of [`standoff_surfaces`]' rib of the standoff `d` at `t`: on the fillet
    /// surface's section `t`, with the point `d (1 − t²)` above it on the end surface
    /// (contact order 2, the section parameter `t` itself): `y² = r z − x² / 4 − r d t²`.
    fn on_standoff_rib(k: &Kernel, fillet: &Surface, r: f64, d: f64, t: f64) -> Point3 {
        let q = fillet.evaluate_point(k, Point2::new(t, 0.5)).unwrap();
        let y2 = r * q.z - q.x * q.x / 4.0 - r * d * t * t;
        Point3::new(q.x, y2.max(0.0).sqrt(), q.z)
    }

    /// As [`same_parameter_off`] for a rib of a standoff: the 3D curve and the fillet UV
    /// curve's point from the rib point `exact(t)`, the end UV curve's point from that
    /// point's foot on the end surface, `exact(t) + shift(t)`.
    fn standoff_parameter_off(
        k: &Kernel,
        rib: &TangentEndRib,
        fillet: &Surface,
        end: &Surface,
        exact: &dyn Fn(f64) -> Point3,
        shift: &dyn Fn(f64) -> Vec3,
    ) -> f64 {
        let ivl = rib.curve_3d.natural_interval();
        let on = |c: &BSplineCurve, s: &Surface, t: f64| {
            let p = c.evaluate_point(t).unwrap();
            s.evaluate_point(k, Point2::new(p.x, p.y)).unwrap()
        };
        let mut worst: f64 = 0.0;
        for i in 0..=1000 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 1000.0;
            let x = exact(t);
            worst = worst
                .max(rib.curve_3d.evaluate_point(t).unwrap().distance(x))
                .max(on(&rib.fillet_uv, fillet, t).distance(x))
                .max(on(&rib.end_uv, end, t).distance(x + shift(t)));
        }
        worst
    }

    /// A tangent end whose end surface stands off it, as a seam the model holds as a touch
    /// leaves it (a side a hair inside or outside a cylinder's tangent plane), either way and
    /// at two sizes. The surfaces as they are meet on a curve that misses the tangent end, so
    /// no station count certifies a curve from it, and with no standoff allowed, or less
    /// than the surface's, the rib is refused as before. With the standoff allowed it is the
    /// rib of the end surface moved to the tangent end, the move taken off toward the other
    /// rail: it runs from the tangent end to the other end exactly, each curve within the
    /// bound (the tolerance where the rib claims none) of the closed-form rib at the same
    /// parameter, the end surface's from that rib's foot on it; and no curve is farther
    /// from either surface than that plus the standoff.
    #[test]
    fn a_rib_at_a_standoff_within_what_the_model_allows_is_the_rib_of_that_standoff() {
        let k = Kernel::default();
        let (tol, r) = (1e-5, 1.0);
        let p = Point3::new(0.0, 0.0, 0.0);
        for d in [-1e-7, 1e-7, -4e-6, 4e-6] {
            let (fillet, end, other) = standoff_surfaces(r, d);
            for allowed in [0.0, 0.5 * f64::abs(d)] {
                let e = tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, allowed)
                    .unwrap_err();
                // not certified, or the stations stopped: the surfaces meet off the tangent end
                assert!(
                    matches!(
                        e.blend_failure(),
                        Some(
                            BlendFailure::NotCertified { .. }
                                | BlendFailure::RibStationNotSolved { .. }
                        )
                    ),
                    "{d:e} {allowed:e}: {e:?}"
                );
            }
            let rib =
                tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, 2e-5).unwrap();
            let lambda0 = rib.standoff.unwrap();
            assert!((lambda0 - d).abs() <= 1e-15, "{d:e}: {lambda0:e}");
            let ivl = rib.curve_3d.natural_interval();
            assert_eq!(rib.curve_3d.evaluate_point(ivl.min()).unwrap(), p, "{d:e}");
            assert_eq!(
                rib.curve_3d.evaluate_point(ivl.max()).unwrap(),
                other,
                "{d:e}"
            );
            let limit = rib.bound.unwrap_or(tol);
            assert!(limit <= tol, "{d:e}: {limit:e}");
            let same = standoff_parameter_off(
                &k,
                &rib,
                &fillet,
                &end,
                &|t| on_standoff_rib(&k, &fillet, r, d, t),
                &|t| Vec3::new(0.0, 0.0, d * (1.0 - t * t)),
            );
            assert!(same <= limit + 1e-12, "{d:e}: {same:e} > {limit:e}");
            let worst = farthest_off(&k, &rib, &fillet, &end);
            assert!(worst <= limit + d.abs() + 1e-12, "{d:e}: {worst:e}");
        }
    }

    /// Why a curve from the tangent end cannot be certified against the surfaces of a
    /// standoff as they are ([`standoff_surfaces`], closed form). Lowered by `d`, the
    /// surfaces meet at the section `t = 1/2048` at `y = sqrt(r z − x² / 4 + r d)`, at least
    /// `sqrt(r d)` along the rail from the tangent end however near the section is to it
    /// (316 times the tolerance of 1e-6 at `d` = 1e-7). Lifted by `d`, no point of the
    /// section `t = 1/4096` is on the end surface: they meet only past `x ≈ 2 sqrt(r d)`.
    #[test]
    fn the_surfaces_of_a_standoff_meet_off_the_tangent_end() {
        let k = Kernel::default();
        let (r, d, t) = (1.0, 1e-7, 1.0 / 2048.0);
        // the guesses: the fillet surface's v and the end surface's uv of (x, y)
        let guess = |x: f64, y: f64| {
            (
                (y + r) / (2.0 * r),
                Point2::new((x + 0.25 * r) / (1.5 * r), (y + r) / (2.0 * r)),
            )
        };
        let (fillet, end, _) = standoff_surfaces(r, -d);
        let q = fillet.evaluate_point(&k, Point2::new(t, 0.5)).unwrap();
        let y = (r * q.z - q.x * q.x / 4.0 + r * d).sqrt();
        assert!(y >= (r * d).sqrt() && (r * d).sqrt() > 316.0 * 1e-6);
        let (alpha, uv) = guess(q.x, 1.1 * y);
        let (_, _, x) = tangent_end_rib_point(&k, &fillet, &end, 0, t, alpha, uv, None)
            .unwrap()
            .unwrap();
        assert!((x.y - y).abs() <= 1e-12, "{:e} {y:e}", x.y);
        assert!((x.x - q.x).abs() <= 1e-12 && (x.z - q.z).abs() <= 1e-12);

        // (a section nearer the rail: x is about sqrt(2) t there)
        let t = 1.0 / 4096.0;
        let (fillet, end, _) = standoff_surfaces(r, d);
        let q = fillet.evaluate_point(&k, Point2::new(t, 0.5)).unwrap();
        assert!(q.x < 2.0 * (r * d).sqrt());
        assert!(r * q.z - q.x * q.x / 4.0 - r * d < 0.0);
        let (alpha, uv) = guess(q.x, (r * d).sqrt());
        assert!(
            tangent_end_rib_point(&k, &fillet, &end, 0, t, alpha, uv, None)
                .unwrap()
                .is_none()
        );
    }

    /// A rib that is certified against the surfaces as they are takes no standoff, however
    /// much the model allows: the true tangent end of radius 1, and one whose end surface
    /// is 1e-13 off it (under the tolerance's reach of the meeting curve), are built as
    /// without the allowance, curve for curve.
    #[test]
    fn a_rib_that_is_certified_takes_no_standoff() {
        let k = Kernel::default();
        let (tol, r) = (1e-5, 1.0);
        let p = Point3::new(0.0, 0.0, 0.0);
        for d in [0.0, -1e-13] {
            let (fillet, end, other) = standoff_surfaces(r, d);
            let plain =
                tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, 0.0).unwrap();
            let rib =
                tangent_end_rib(&k, &fillet, &end, 2, p, other, None, false, tol, 2e-5).unwrap();
            assert_eq!(rib.standoff, None, "{d:e}");
            assert_eq!(rib.bound, plain.bound, "{d:e}");
            let ivl = rib.curve_3d.natural_interval();
            for i in 0..=100 {
                let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 100.0;
                assert_eq!(
                    rib.curve_3d.evaluate_point(t).unwrap(),
                    plain.curve_3d.evaluate_point(t).unwrap()
                );
                assert_eq!(
                    rib.end_uv.evaluate_point(t).unwrap(),
                    plain.end_uv.evaluate_point(t).unwrap()
                );
            }
        }
    }

    /// An end surface with a kink: `x = y − 1/2 + d(y)`, `d` the tent of height 0.1 at
    /// `y = 0.4`, degree 1, so the rib bends there by a slope step of 0.42 and 0.4 is never
    /// a station (the stations are dyadic). No station count bounds the cubic curves
    /// within 1e-6 across the kink, and the rib is refused as not certified.
    #[test]
    fn a_rib_no_station_count_certifies_is_refused() {
        let k = Kernel::default();
        let p = Point3::new;
        let fillet = BSplineSurface::create_bilinear_surface(
            p(-1.0, 0.0, 0.0),
            p(-1.0, 1.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
        )
        .unwrap();
        let mut pts = Vec::new();
        for (x, y) in [(-0.5, 0.0), (0.0, 0.4), (0.5, 1.0)] {
            pts.push(p(x, y, -1.0));
            pts.push(p(x, y, 1.0));
        }
        let end = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 1, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 0.4, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        let (fillet, end) = (Surface::from(fillet), Surface::from(end));
        let e = tangent_end_rib(
            &k,
            &fillet,
            &end,
            2,
            p(-0.5, 0.0, 0.0),
            p(0.5, 1.0, 0.0),
            None,
            false,
            1e-6,
            0.0,
        )
        .unwrap_err();
        assert_eq!(e.operation(), OP_RIB);
        assert!(
            matches!(e.blend_failure(), Some(BlendFailure::NotCertified { .. })),
            "{e:?}"
        );
    }

    /// The certificate's loops poll the kernel's cancellation: the clean rib cancelled at
    /// its first poll, half way and at its last returns cancelled every time.
    #[test]
    fn a_rib_cancelled_while_it_is_certified_returns_cancelled() {
        use crate::kernel::CancelToken;
        let (fillet, end) = bumped_rib_surfaces(0.0);
        let run = |n: u64| {
            let mut k = Kernel::default();
            let token = CancelToken::after_polls(n);
            k.set_cancel_token(token.clone());
            let r = tangent_end_rib(
                &k,
                &fillet,
                &end,
                2,
                Point3::new(-0.5, 0.0, 0.0),
                Point3::new(0.5, 1.0, 0.0),
                None,
                false,
                1e-5,
                0.0,
            );
            (token.polls().unwrap(), r)
        };
        let (all, r) = run(u64::MAX);
        assert!(r.is_ok());
        assert!(all > 2, "the certificate polls {all} times");
        for n in [1, all / 2, all] {
            let (_, r) = run(n);
            assert!(
                r.is_err_and(|e| e.is_cancelled()),
                "cancelled at poll {n} of {all}"
            );
        }
    }

    /// #3694: the 45-degree chamfer `x + y = 33.5` between the faces `y = 30` and `x = 5`, a
    /// plane whose `v` runs over its whole domain `[0, 1]` from the rail on `y = 30` (`x =
    /// 3.5`) to the rail on `x = 5` (`y = 28.5`), meets a round of radius 10 about the line
    /// `y = 20, z = 10` (a rational quarter cylinder along `x`) tangent to `y = 30` at the
    /// first rail. The rib's far end is on the plane's domain end `v = 1`, past which the
    /// plane (it clamps its parameters) is not enclosed: the sections' enclosure stays
    /// within the rib's sections and the curves' widened boxes within the plane's domain,
    /// so the last span is certified as the others are and the rib is built (it was refused
    /// as not certified, 1016 spans halved), within the tolerance of both surfaces; the
    /// same with the plane's axes swapped, its sections along `u`.
    #[test]
    fn a_planar_chamfer_rib_ending_on_the_planes_domain_end_is_built() {
        use crate::geom::extent2d::Extent2d;
        use crate::geom::vector2d::Vec2;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        let p = Point3::new;
        let (along, across) = (Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, -1.0, 0.0));
        let (length, width) = (45.0, 1.5 * core::f64::consts::SQRT_2);
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let mut pts = Vec::new();
        for (y, z) in [(30.0, 10.0), (30.0, 20.0), (20.0, 20.0)] {
            for x in [2.5, 12.5] {
                pts.push(p(x, y, z));
            }
        }
        let end = Surface::from(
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
                weights: Some(&[1.0, 1.0, w, w, 1.0, 1.0]),
                uv_domain: None,
            })
            .unwrap(),
        );
        let start = p(3.5, 30.0, 10.0);
        let other = p(5.0, 28.5, 10.0 + (100.0_f64 - 8.5 * 8.5).sqrt());
        let tol = 4e-5;
        // the plane with its sections along `v` (the report's) and along `u`
        for (x, y, scale) in [
            (along, across, Vec2::new(length, width)),
            (across, along, Vec2::new(width, length)),
        ] {
            let unit = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            let fillet = Surface::from(Plane::new(p(3.5, 30.0, -5.0), x, y, scale, &unit));
            let rib = tangent_end_rib(&k, &fillet, &end, 1, start, other, None, false, tol, 0.0)
                .unwrap_or_else(|e| panic!("{e:?}"));
            let worst = farthest_off(&k, &rib, &fillet, &end);
            assert!(worst <= tol, "{worst:e}");
        }
    }

    /// A rational 45-degree chamfer surface (`u_degree = 1`, `v_degree = 2`) on a vertical
    /// cylinder of radius `r`, spanning `[-10 deg, 80 deg]` in azimuth (`u = 0` on the cylinder
    /// at `z = -width`, `u = 1` at radius `r + width` on `z = 0`), together with the vertical
    /// end plane `y = r * cos(angle_deg)` that crosses the cylinder transversely at `angle_deg`
    /// (tangent at `0 deg`, extending `r * (1 - cos(angle_deg))` past the plane when positive).
    fn transverse_chamfer_surfaces(
        r: f64,
        width: f64,
        angle_deg: f64,
    ) -> (Surface, Surface, Point3, Point3) {
        use crate::math::det;

        let p = Point3::new;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let a0 = -10.0_f64.to_radians();
        let (s0, c0) = det::sin_cos(a0);
        let mut pts = Vec::new();
        for (rho, z) in [(r, -width), (r + width, 0.0)] {
            let (p0x, p0y) = (rho * s0, rho * c0);
            let (p2x, p2y) = (rho * c0, -rho * s0);
            pts.push(p(p0x, p0y, z));
            pts.push(p(p0x + p2x, p0y + p2y, z));
            pts.push(p(p2x, p2y, z));
        }
        let fillet = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 2,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0, w, 1.0, 1.0, w, 1.0]),
            uv_domain: None,
        })
        .unwrap();
        let theta = angle_deg.to_radians();
        let y_plane = r * det::cos(theta);
        let (x0, x1) = (-0.5 * r, r + width + 0.5 * r);
        let (z0, z1) = (-width - 0.5 * r, 0.5 * r);
        let end = BSplineSurface::create_bilinear_surface(
            p(x0, y_plane, z0),
            p(x0, y_plane, z1),
            p(x1, y_plane, z0),
            p(x1, y_plane, z1),
        )
        .unwrap();
        let start = p(r * det::sin(theta), y_plane, -width);
        let other = p(
            ((r + width) * (r + width) - y_plane * y_plane).sqrt(),
            y_plane,
            0.0,
        );
        (Surface::from(fillet), Surface::from(end), start, other)
    }

    /// A rational circular round surface (`u_degree = 2`, `v_degree = 2`, torus patch of minor
    /// radius `round_r`) tangent to a vertical cylinder of radius `r` at `u = 0, z = -round_r`
    /// and to `z = 0` at `u = 1`, together with the end plane `y = r * cos(angle_deg)`.
    fn transverse_round_surfaces(
        r: f64,
        round_r: f64,
        angle_deg: f64,
    ) -> (Surface, Surface, Point3, Point3) {
        use crate::math::det;

        let p = Point3::new;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let a0 = -10.0_f64.to_radians();
        let (s0, c0) = det::sin_cos(a0);
        let mut pts = Vec::new();
        let mut weights = Vec::new();
        for (rho, z, wu) in [(r, -round_r, 1.0), (r, 0.0, w), (r + round_r, 0.0, 1.0)] {
            let (p0x, p0y) = (rho * s0, rho * c0);
            let (p2x, p2y) = (rho * c0, -rho * s0);
            pts.push(p(p0x, p0y, z));
            pts.push(p(p0x + p2x, p0y + p2y, z));
            pts.push(p(p2x, p2y, z));
            weights.extend_from_slice(&[wu, wu * w, wu]);
        }
        let fillet = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 2,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&weights),
            uv_domain: None,
        })
        .unwrap();
        let theta = angle_deg.to_radians();
        let y_plane = r * det::cos(theta);
        let (x0, x1) = (-0.5 * r, r + round_r + 0.5 * r);
        let (z0, z1) = (-round_r - 0.5 * r, 0.5 * r);
        let end = BSplineSurface::create_bilinear_surface(
            p(x0, y_plane, z0),
            p(x0, y_plane, z1),
            p(x1, y_plane, z0),
            p(x1, y_plane, z1),
        )
        .unwrap();
        let start = p(r * det::sin(theta), y_plane, -round_r);
        let other = p(
            ((r + round_r) * (r + round_r) - y_plane * y_plane).sqrt(),
            y_plane,
            0.0,
        );
        (Surface::from(fillet), Surface::from(end), start, other)
    }

    /// A chamfer (`order = 1`) on a cylinder of radius 0.45 mm meeting an end plane transversely
    /// at a shallow acute angle (including 0.64 deg, where the cylinder extends ~28 nm past the
    /// plane with zero standoff) and at an exact 0 deg tangency: the quadratic section
    /// reparameterisation removes the hyperbolic knee so the rib certifies cleanly with a small
    /// station count instead of exhausting the 1024-span budget.
    #[test]
    fn a_chamfer_rib_at_a_shallow_transverse_crossing_certifies_cleanly() {
        use crate::math::det;

        let k = Kernel::default();
        let r = 0.45;
        let protrusion = r * (1.0 - det::cos(0.64_f64.to_radians()));
        assert!(
            (protrusion - 2.8e-5).abs() < 1e-6,
            "expected ~28 nm protrusion, got {protrusion:e}"
        );
        for (width, tol) in [(0.25, 1e-5), (1.0, 1e-6)] {
            for angle_deg in [0.0, 0.01, 0.05, 0.64, 2.0, 5.0] {
                let (fillet, end, start, other) = transverse_chamfer_surfaces(r, width, angle_deg);
                let rib =
                    tangent_end_rib(&k, &fillet, &end, 1, start, other, None, false, tol, 0.0)
                        .unwrap_or_else(|e| panic!("w={width} angle={angle_deg}: {e:?}"));
                assert_eq!(rib.standoff, None, "w={width} angle={angle_deg}");
                let bound = rib.bound.unwrap();
                assert!(bound <= tol, "w={width} angle={angle_deg}: {bound:e}");
                let cpts = rib.curve_3d.number_control_points().unwrap();
                assert!(cpts <= 64, "w={width} angle={angle_deg}: {cpts} cpts");
                let y_plane = r * det::cos(angle_deg.to_radians());
                let exact = |t: f64| {
                    let u = rib.fillet_uv.evaluate_point(t).unwrap().x;
                    let rho = r + width * u;
                    let x = (rho * rho - y_plane * y_plane).max(0.0).sqrt();
                    Point3::new(x, y_plane, -width * (1.0 - u))
                };
                let same = same_parameter_off(&k, &rib, &fillet, &end, &exact);
                assert!(
                    same <= bound + 1e-12,
                    "w={width} angle={angle_deg}: {same:e} > {bound:e}"
                );
                let near = near_end_off(&k, &rib, &fillet, &end, &exact);
                assert!(
                    near <= bound + 1e-12,
                    "w={width} angle={angle_deg}: near {near:e} > {bound:e}"
                );
                let worst = farthest_off(&k, &rib, &fillet, &end);
                assert!(
                    worst <= bound + 1e-12,
                    "w={width} angle={angle_deg}: worst {worst:e} > {bound:e}"
                );
            }
        }
    }

    /// A circular round (`order = 2`) on a cylinder meeting an end plane transversely at a small
    /// acute angle (with zero standoff) certifies cleanly via adaptive span refinement across
    /// the hyperbolic knee, while preserving exact 0 deg tangent ends.
    #[test]
    fn a_round_rib_at_a_shallow_transverse_crossing_certifies_cleanly() {
        use crate::math::det;

        let k = Kernel::default();
        for (r, round_r, tol) in [(0.45, 0.2, 1e-6), (12.5, 2.0, 1e-5)] {
            for angle_deg in [0.0, 0.05, 0.64, 2.0] {
                let (fillet, end, start, other) = transverse_round_surfaces(r, round_r, angle_deg);
                let rib =
                    tangent_end_rib(&k, &fillet, &end, 2, start, other, None, false, tol, 0.0)
                        .unwrap_or_else(|e| {
                            panic!("r={r} round={round_r} angle={angle_deg}: {e:?}")
                        });
                assert_eq!(rib.standoff, None, "r={r} angle={angle_deg}");
                let bound = rib.bound.unwrap();
                assert!(bound <= tol, "r={r} angle={angle_deg}: {bound:e}");
                let cpts = rib.curve_3d.number_control_points().unwrap();
                assert!(cpts <= 128, "r={r} angle={angle_deg}: {cpts} cpts");
                let y_plane = r * det::cos(angle_deg.to_radians());
                let exact = |t: f64| {
                    let q = fillet.evaluate_point(&k, Point2::new(t, 0.0)).unwrap();
                    let rho = det::hypot(q.x, q.y);
                    let x = (rho * rho - y_plane * y_plane).max(0.0).sqrt();
                    Point3::new(x, y_plane, q.z)
                };
                let same = same_parameter_off(&k, &rib, &fillet, &end, &exact);
                assert!(
                    same <= bound + 1e-12,
                    "r={r} angle={angle_deg}: {same:e} > {bound:e}"
                );
                let near = near_end_off(&k, &rib, &fillet, &end, &exact);
                assert!(
                    near <= bound + 1e-12,
                    "r={r} angle={angle_deg}: near {near:e} > {bound:e}"
                );
            }
        }
    }

    /// The knee of a round's rib at a shallow transverse crossing, in closed form. On
    /// [`transverse_round_surfaces`] the rib lies in the plane `y = r cos(theta)`: at the
    /// section angle `psi` from the cylinder's rail the section stands `rho = r + round_r
    /// (1 - cos psi)` off the axis, and the rib's angle `phi` round the axis there has
    /// `cos phi = r cos(theta) / rho`, so `phi^2 = theta^2 + (round_r / r) psi^2` to the
    /// leading order: `phi - theta = theta (sqrt(1 + (psi / psi0)^2) - 1)`, the hyperbola's
    /// branch through the tangent end with its knee at `psi0 = theta sqrt(r / round_r)`. The
    /// section is a rational quadratic quarter circle (weights 1, 1/sqrt 2, 1), on which
    /// `d psi / du = sqrt 2` at `u = 0`, so the knee is at `t0 = theta sqrt(r / (2
    /// round_r))` in the rib's parameter, to the order of `t0` itself. An exact tangent end
    /// has no knee.
    #[test]
    fn a_round_rib_at_a_shallow_transverse_crossing_gives_its_knee() {
        let k = Kernel::default();
        for (r, round_r, tol) in [(0.45, 0.2, 1e-6), (12.5, 2.0, 1e-5)] {
            for angle_deg in [0.05_f64, 0.64] {
                let (fillet, end, start, other) = transverse_round_surfaces(r, round_r, angle_deg);
                let rib =
                    tangent_end_rib(&k, &fillet, &end, 2, start, other, None, false, tol, 0.0)
                        .unwrap();
                let want = angle_deg.to_radians() * (r / (2.0 * round_r)).sqrt();
                let knee = rib.knee.unwrap();
                assert!(
                    (knee - want).abs() <= 3.0 * want * want,
                    "r={r} angle={angle_deg}: {knee:e} against {want:e}"
                );
                // reversed, the rib runs to the tangent end: the knee from its other end
                let back =
                    tangent_end_rib(&k, &fillet, &end, 2, start, other, None, true, tol, 0.0)
                        .unwrap();
                let ivl = back.curve_3d.natural_interval();
                assert_eq!(back.knee, Some(ivl.min() + ivl.max() - knee));
            }
            let (fillet, end, start, other) = transverse_round_surfaces(r, round_r, 0.0);
            let rib =
                tangent_end_rib(&k, &fillet, &end, 2, start, other, None, false, tol, 0.0).unwrap();
            assert_eq!(rib.knee, None, "r={r}");
        }
    }

    /// A round's rib at a shallow transverse crossing of an end face the certificate does
    /// not enclose: [`transverse_round_surfaces`]' end plane as an offset surface (the plane
    /// 0.1 behind it, offset by 0.1). The knee, `theta sqrt(r / (2 round_r))` = 9.3e-4 of
    /// the rib's parameter at 0.05 degrees, is shorter than a span of 1024 uniform ones, and
    /// the rib there is `theta / (1 / r)` = 3.9e-4 off its asymptote, so no uniform station
    /// count fits it within 1e-6; its spans are halved at the knee, each compared at its
    /// midpoint as a rib on such a face is, and the rib is built within the tolerance of the
    /// rib of the surfaces, with no bound and with its knee.
    #[test]
    fn a_round_rib_at_a_shallow_transverse_crossing_of_a_face_not_enclosed_is_built() {
        use crate::math::det;
        use crate::surface::offset_surface::{OffsetSurface, SS_UNKNOWN};

        let k = Kernel::default();
        let (r, round_r, tol) = (0.45, 0.2, 1e-6);
        // the plane `y = at` over the extent of `transverse_round_surfaces`' end plane
        let plane_at = |at: f64| {
            let (x0, x1) = (-0.5 * r, r + round_r + 0.5 * r);
            let (z0, z1) = (-round_r - 0.5 * r, 0.5 * r);
            Surface::from(
                BSplineSurface::create_bilinear_surface(
                    Point3::new(x0, at, z0),
                    Point3::new(x0, at, z1),
                    Point3::new(x1, at, z0),
                    Point3::new(x1, at, z1),
                )
                .unwrap(),
            )
        };
        let offset_of = |plane: Surface| {
            Surface::from(OffsetSurface::new(&k, 0.1, plane, true, SS_UNKNOWN).unwrap())
        };
        // the side the offset goes to, read from the plane `y = 0`
        let side = offset_of(plane_at(0.0))
            .evaluate_point(&k, Point2::new(0.5, 0.5))
            .unwrap()
            .y;
        assert!((side.abs() - 0.1).abs() < 1e-12, "{side}");
        for angle_deg in [0.05_f64, 0.64, 2.0] {
            let (fillet, _, start, other) = transverse_round_surfaces(r, round_r, angle_deg);
            let y_plane = r * det::cos(angle_deg.to_radians());
            let end = offset_of(plane_at(y_plane - side));
            let rib = tangent_end_rib(&k, &fillet, &end, 2, start, other, None, false, tol, 0.0)
                .unwrap_or_else(|e| panic!("angle={angle_deg}: {e:?}"));
            assert_eq!(rib.bound, None, "angle={angle_deg}");
            assert!(rib.knee.is_some(), "angle={angle_deg}");
            let worst = farthest_off(&k, &rib, &fillet, &end);
            assert!(worst <= tol, "angle={angle_deg}: {worst:e}");
        }
    }

    /// A chamfer plane ending tangentially on a closed cylinder right at its seam
    /// (`tangent_end` on `u = 0` while `other_end` lies near `u = 2*pi`) aligns `end0`
    /// to the `u = 2*pi` seam twin and certifies cleanly on the short arc.
    #[test]
    fn tangent_end_rib_on_closed_cylinder_seam_uses_near_seam_twin() {
        use crate::geom::vector2d::Vec2;
        use crate::surface::cone::Cone;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        // Cylinder of radius 10 about (25, 0, z), with seam along -y: (25, -10, z).
        let end = Surface::from(
            Cone::new_cylinder_unbounded(
                &k,
                Point3::new(25.0, 0.0, 0.0),
                -Vec3::Y,
                Vec3::X,
                10.0,
                false,
                false,
            )
            .unwrap(),
        );
        // 45-degree chamfer plane along y = -10, z = 10: P(u, v) = (-25 + 50*v, -10 + u, 10 - u),
        // with section u in [0, 1] and spine v in [0, 1].
        let across = Vec3::new(0.0, 1.0, -1.0).unitize().unwrap();
        let unit = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(
            Point3::new(-25.0, -10.0, 10.0),
            across,
            Vec3::X,
            Vec2::new(2.0_f64.sqrt(), 50.0),
            &unit,
        );
        let fillet = Surface::from(plane);

        let start = Point3::new(25.0, -10.0, 10.0);
        let other = Point3::new(25.0 - 19.0_f64.sqrt(), -9.0, 9.0);
        let tol = 1e-5;
        let rib = tangent_end_rib(&k, &fillet, &end, 1, start, other, None, false, tol, 0.0)
            .expect("rib at cylinder seam must succeed");
        // Verify the end-surface UV stays on the short arc near u = 2*pi*R (no wrap across period).
        let ivl = rib.end_uv.natural_interval();
        let u0 = rib.end_uv.evaluate_point(ivl.min()).unwrap().x;
        let u1 = rib.end_uv.evaluate_point(ivl.max()).unwrap().x;
        let expected_arc = 10.0 * det::acos(0.9);
        assert!(
            ((u0 - u1).abs() - expected_arc).abs() < 0.2,
            "expected short UV arc ~{expected_arc} near seam, got u0={u0} u1={u1}"
        );
        let exact = |t: f64| {
            let s = rib.fillet_uv.evaluate_point(t).unwrap().x;
            let y = -10.0 + s;
            let x = 25.0 - (100.0 - y * y).max(0.0).sqrt();
            Point3::new(x, y, 10.0 - s)
        };
        let same = same_parameter_off(&k, &rib, &fillet, &end, &exact);
        assert!(same <= tol, "same {same:e} > {tol:e}");
        let worst = farthest_off(&k, &rib, &fillet, &end);
        assert!(worst <= tol, "worst {worst:e} > {tol:e}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
