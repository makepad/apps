
    use super::*;
    use crate::error::surface::SurfaceFailure;

    fn canonical(k: &Kernel, swap: bool, inside_out: bool) -> Torus {
        let frame = Axis2Placement::new(
            Vec3::new(1.0, 2.0, 0.5),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        Torus::create_canonical(
            k,
            &frame,
            3.0,
            1.0,
            TorusOptions {
                swap_uv: swap,
                inside_out,
                circle_nurb: None,
            },
            None,
        )
        .expect("torus")
    }

    #[test]
    fn iso_circle_full_turn_domains_and_conversions() {
        let k = Kernel::default();
        let frames = [
            Axis2Placement::IDENTITY,
            Axis2Placement::new(
                Vec3::new(1.0, 2.0, 0.5),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ),
        ];
        for frame in &frames {
            for shift in [0.0, 45.0] {
                let analytic = Extent2d::from_bounds(shift, shift, shift + 360.0, shift + 360.0);
                for swap in [false, true] {
                    for inside_out in [false, true] {
                        let mut t = Torus::create_canonical(
                            &k,
                            frame,
                            3.0,
                            1.0,
                            TorusOptions {
                                swap_uv: swap,
                                inside_out,
                                circle_nurb: None,
                            },
                            Some(&analytic),
                        )
                        .expect("torus");

                        // The constructor orients the generator but
                        // deliberately leaves the torus flag false. Exercise
                        // consistently oriented iso circles here.
                        t.inside_out = inside_out;
                        let domain = t.base.base.natural_uv_domain();
                        for minor in [true, false] {
                            let param = if minor == swap {
                                SurfParamType::V
                            } else {
                                SurfParamType::U
                            };
                            let fixed = if param == SurfParamType::U {
                                domain.u_interval().evaluate(0.25)
                            } else {
                                domain.v_interval().evaluate(0.25)
                            };
                            for explicit in [false, true] {
                                let iso = t
                                    .create_iso_parametric_curve(
                                        &k,
                                        param,
                                        fixed,
                                        explicit.then_some(&domain),
                                        false,
                                    )
                                    .expect("iso circle");
                                let CurveKind::Ellipse(circle) = iso.curve.kind() else {
                                    panic!("expected circle");
                                };
                                let interval = circle.step_interval();
                                assert!(
                                    (interval.min() - shift).abs() < 1e-9
                                        && (interval.max() - (shift + 360.0)).abs() < 1e-9,
                                    "minor={minor} explicit={explicit} swap={swap} inside_out={inside_out}: {interval:?}"
                                );
                                for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
                                    let step = interval.evaluate(fraction);
                                    let nurb = circle
                                        .convert_t_from_step_to_nurbs(&k, step)
                                        .expect("STEP to NURBS");
                                    assert!(nurb.is_finite());
                                    let back = circle
                                        .convert_t_from_nurbs_to_step(&k, nurb)
                                        .expect("NURBS to STEP");
                                    assert!(back.is_finite());
                                    let p =
                                        circle.base().evaluate_point(nurb).expect("NURBS point");
                                    let requested = circle
                                        .evaluate_step_point(step)
                                        .expect("requested STEP point");
                                    let returned = circle
                                        .evaluate_step_point(back)
                                        .expect("returned STEP point");
                                    assert!((p - requested).length() < 1e-9);
                                    assert!((p - returned).length() < 1e-9);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn step_and_nurb_points_agree() {
        let k = Kernel::default();
        for swap in [false, true] {
            for inside_out in [false, true] {
                let t = canonical(&k, swap, inside_out);
                assert!(t.base.have_polar_conversion());
                for (u, v) in [(10.0, 20.0), (100.0, 250.0), (359.0, 1.0), (0.0, 0.0)] {
                    let step = Point2::new(u, v);
                    let p = t.evaluate_step_point(step).expect("eval");
                    let nurb = t.convert_uv_from_step_to_nurbs(&k, step).expect("to nurbs");
                    let q = t.base.base.evaluate_point(nurb).expect("nurb eval");
                    assert!((p - q).length() < 1e-9, "{swap} {inside_out} {u} {v}");
                    let back = t.convert_uv_from_nurbs_to_step(&k, nurb).expect("to step");
                    let r = t.evaluate_step_point(back).expect("eval back");
                    assert!((p - r).length() < 1e-9);
                }
            }
        }
    }

    #[test]
    fn trim_with_domain_keeps_the_shape() {
        let k = Kernel::default();
        for swap in [false, true] {
            let mut t = canonical(&k, swap, false);
            let d = t.base.base.natural_uv_domain();
            let (lo, hi) = (d.min(), d.max());
            let trim = Extent2d::from_bounds(
                lo.x + 0.25 * (hi.x - lo.x),
                lo.y + 0.125 * (hi.y - lo.y),
                lo.x + 0.75 * (hi.x - lo.x),
                lo.y + 0.5 * (hi.y - lo.y),
            );
            t.trim_with_domain(&k, &trim).expect("trim");
            let nd = t.base.base.natural_uv_domain();
            assert!(nd.is_contained_by(&trim, 1e-12) && trim.is_contained_by(&nd, 1e-12));
            let p = t.base.base.evaluate_point(trim.min()).expect("eval");
            let back = t
                .convert_uv_from_nurbs_to_step(&k, trim.min())
                .expect("to step");
            let q = t.evaluate_step_point(back).expect("eval step");
            assert!((p - q).length() < 1e-9, "{swap}");
            let big = Extent2d::from_bounds(lo.x - 1.0, lo.y, hi.x, hi.y);
            assert!(t.trim_with_domain(&k, &big).is_err());
        }
    }

    #[test]
    fn rejects_degenerate_radii() {
        let k = Kernel::default();
        let frame = Axis2Placement::IDENTITY;
        for (a, b) in [(0.0, 1.0), (1.0, 0.0), (f64::NAN, 1.0), (-1.0, 0.5)] {
            let e = Torus::create_canonical(&k, &frame, a, b, TorusOptions::default(), None)
                .unwrap_err();
            assert_eq!(e.upstream_status(), Some(SM_ERR));
            assert_eq!(e.operation(), OP_CANONICAL);
            assert_eq!(
                e.surface_failure(),
                Some(&SurfaceFailure::RadiusNotPositive)
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        }
    }

    /// The torus's failures carry a typed reason and keep the status, kind and operation
    /// of the bare status each replaced.
    #[test]
    fn torus_failures_keep_their_upstream_answers() {
        let k = Kernel::default();
        let mut t = canonical(&k, false, false);
        let e = t.evaluate_step(Point2::new(0.0, 0.0), 4, 4).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.operation(), OP_EVAL_STEP);
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::DerivativeOrderTooHigh { max: 3 })
        );
        let e = t
            .transform(
                &k,
                &Axis2Placement::IDENTITY,
                Some(Vec3::new(1.0, 2.0, 1.0)),
            )
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.operation(), OP_TRANSFORM);
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::ScaleNotUniform));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        let e = gen_circle(None, OP_NEW).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.operation(), OP_NEW);
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::SurfaceWithoutGenerator)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            e.to_string(),
            format!("{OP_NEW}: the surface has no generator curve")
        );
        // an offset of a torus without a NURB form is the caller's
        let mut bare = canonical(&k, false, false);
        bare.base.base.nurb = None.into();
        let e = bare.create_offset_surface(&k, 0.1, 1e-6).unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.operation(), OP_OFFSET);
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NoNurb));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    #[test]
    fn offset_keeps_major_radius() {
        let k = Kernel::default();
        let t = canonical(&k, false, false);
        let off = t
            .create_offset_surface(&k, 0.25, 1e-6)
            .expect("offset")
            .expect("surface");
        assert!((off.minor_radius() - 1.25).abs() < 1e-15);
        let nurb = off
            .convert_uv_from_step_to_nurbs(&k, Point2::new(30.0, 60.0))
            .expect("uv");
        let p = off.base.base.evaluate_point(nurb).expect("eval");
        let q = off
            .evaluate_step_point(Point2::new(30.0, 60.0))
            .expect("step");
        assert!((p - q).length() < 1e-9);
        assert!(t
            .create_offset_surface(&k, -2.0, 1e-6)
            .expect("offset")
            .is_none());
    }

    #[test]
    fn offset_follows_the_nurb_normal_in_every_orientation() {
        let k = Kernel::default();
        for swap in [false, true] {
            for inside_out in [false, true] {
                let t = canonical(&k, swap, inside_out);
                let source = t.base.base();
                let domain = source.natural_uv_domain();
                for distance in [-0.25, 0.0, 0.25] {
                    let offset = t
                        .create_offset_surface(&k, distance, 1e-6)
                        .unwrap()
                        .unwrap();
                    assert_eq!(offset.major_radius(), t.major_radius());
                    for u in [0.1, 0.3, 0.5, 0.7, 0.9] {
                        for v in [0.1, 0.3, 0.5, 0.7, 0.9] {
                            let uv = domain.evaluate(u, v);
                            let derivatives = source
                                .evaluate_simple(uv, 1, 1, false, false, false)
                                .unwrap();
                            let normal = derivatives[1][0].cross(derivatives[0][1]);
                            let expected =
                                derivatives[0][0] + distance * (normal / normal.length());
                            let actual = offset.base.base().evaluate_point(uv).unwrap();
                            assert!(
                                (actual - expected).length() < 1e-9,
                                "swap={swap}, inside_out={inside_out}, distance={distance}, uv={uv:?}: {actual:?} vs {expected:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn offset_collapse_follows_the_nurb_normal_in_every_orientation() {
        let k = Kernel::default();
        // A binary fraction makes the radius exactly equal to the tolerance at the boundary.
        let tolerance = 1.0 / 1048576.0;
        for (swap, inside_out, outward) in [
            (false, false, 1.0),
            (false, true, -1.0),
            (true, false, -1.0),
            (true, true, 1.0),
        ] {
            let t = canonical(&k, swap, inside_out);
            for (radial_change, collapses) in [
                (-1.5, true),
                (-1.0, true),
                (-1.0 + tolerance * 0.5, true),
                (-1.0 + tolerance, false),
                (-1.0 + tolerance * 2.0, false),
                (0.0, false),
                (0.25, false),
            ] {
                let distance = outward * radial_change;
                assert_eq!(
                    t.offset_collapses(distance, tolerance),
                    collapses,
                    "swap={swap}, inside_out={inside_out}, distance={distance}"
                );
                assert_eq!(
                    t.create_offset_surface(&k, distance, tolerance)
                        .unwrap()
                        .is_none(),
                    collapses,
                    "swap={swap}, inside_out={inside_out}, distance={distance}"
                );
            }
        }
    }

    #[test]
    fn rebuild_recovers_the_torus() {
        let k = Kernel::default();
        let t = canonical(&k, false, false);
        let mut r = t.clone();
        r.rebuild_step_from_nurb_parameters(&k).expect("rebuild");
        assert!((r.major_radius() - 3.0).abs() < 1e-9);
        assert!((r.minor_radius() - 1.0).abs() < 1e-9);
        assert!(t.approx_eq(&r));
    }

    /// A genuine tube phase below the seam snapping threshold must survive
    /// reconstruction. The surface and retained iso circle share one parameter map.
    #[test]
    fn reconstructed_torus_uses_final_generator_interval() {
        let k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Default::default()
        };
        let frame = Axis2Placement::IDENTITY;
        let phase = 1e-9_f64.to_degrees();
        for swap in [false, true] {
            for inside_out in [false, true] {
                let mut original = Torus::create_canonical(
                    &k,
                    &frame,
                    62.0,
                    0.5,
                    TorusOptions {
                        swap_uv: swap,
                        inside_out,
                        circle_nurb: None,
                    },
                    Some(&Extent2d::from_bounds(0.0, phase, 60.0, 180.0 + phase)),
                )
                .unwrap();
                original.inside_out = inside_out;
                let form = plain(&original);
                let mut found = Torus::is_nurb_surface_torus(&k, &form, 1.0)
                    .unwrap()
                    .expect("torus");
                let check = |t: &Torus| {
                    let CurveKind::Ellipse(circle) = t.base.gen_curve.as_ref().unwrap().kind()
                    else {
                        panic!("circle generator")
                    };
                    assert!(
                        circle.step_interval().min() > 0.0,
                        "the tube phase survives"
                    );
                    assert_eq!(
                        t.base.anal_uv_domain.v_interval(),
                        circle.step_interval(),
                        "swap={swap}, inside_out={inside_out}"
                    );
                };
                check(&found);
                found.on_support(&k, frame, 62.0, 0.5, form).unwrap();
                check(&found);
                original.rebuild_step_from_nurb_parameters(&k).unwrap();
                check(&original);
            }
        }
    }

    /// A support's own numbers on its form are the same torus to the last bit whether the
    /// form's conventions are read about the support's axis (`of_support`) or taken from the
    /// torus the recogniser finds in the form, wherever it finds one: quarter, half and whole
    /// sweeps, the tube on the outside, the inside, across the top and whole, the sweep along
    /// u and along v, the tube either way round, at the origin and on a frame off it and
    /// askew; and a spindle torus (its tube's radius above its major radius), with the arc
    /// that shows on its tube centre's side and with it past the axis. The same holds for a
    /// support that is not the form's own (its frame turned a tenth of a radian about the
    /// axis, a radius a tenth off), which the caller then refuses.
    #[test]
    fn a_support_on_its_form_reads_the_conventions_the_recogniser_finds() {
        let k = Kernel::default();
        let askew = {
            let z = Vec3::new(1.0, 2.0, 3.0).unitize().unwrap();
            let x = Vec3::new(3.0, -1.0, 0.0);
            let x = (x - z * x.dot(z)).unitize().unwrap();
            Axis2Placement::new(Vec3::new(197.06, 33.35, -56.318), x, z.cross(x))
        };
        let mut compared = 0;
        for frame in [Axis2Placement::IDENTITY, askew] {
            for (of_major, of_minor, dom) in [
                (10.0, 3.0, Extent2d::from_bounds(0.0, 0.0, 90.0, 90.0)),
                (10.0, 3.0, Extent2d::from_bounds(0.0, -60.0, 30.0, 60.0)),
                (10.0, 3.0, Extent2d::from_bounds(0.0, 120.0, 180.0, 240.0)),
                (10.0, 3.0, Extent2d::from_bounds(0.0, 30.0, 270.0, 300.0)),
                (10.0, 3.0, Extent2d::from_bounds(0.0, 80.0, 60.0, 100.0)),
                (10.0, 3.0, Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0)),
                (1.0, 2.0, Extent2d::from_bounds(0.0, -60.0, 90.0, 60.0)),
                (1.0, 2.0, Extent2d::from_bounds(0.0, 150.0, 90.0, 210.0)),
            ] {
                for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
                    let t = Torus::create_canonical(
                        &k,
                        &frame,
                        of_major,
                        of_minor,
                        TorusOptions {
                            swap_uv: swap,
                            inside_out: inside,
                            circle_nurb: None,
                        },
                        Some(&dom),
                    )
                    .unwrap();
                    let form = plain(&t);
                    let (x, y) = (frame.x_axis(), frame.y_axis());
                    let turned = Axis2Placement::new(
                        frame.origin(),
                        x * det::cos(0.1_f64) + y * det::sin(0.1_f64),
                        y * det::cos(0.1_f64) - x * det::sin(0.1_f64),
                    );
                    for (own, placement, major, minor) in [
                        (true, frame, of_major, of_minor),
                        (false, turned, of_major, of_minor),
                        (false, frame, of_major + 0.1, of_minor),
                        (false, frame, of_major, of_minor - 0.1),
                    ] {
                        let at = format!(
                            "R {of_major} r {of_minor} over {dom:?} swap {swap} inside out \
                             {inside}: R {major} r {minor} on {placement:?}"
                        );
                        let mut found = Torus::is_nurb_surface_torus(&k, &form, 1.0)
                            .unwrap()
                            .unwrap_or_else(|| panic!("{at}: no torus found"));
                        let by_recognition =
                            found.on_support(&k, placement, major, minor, form.copy());
                        let by_reading = Torus::of_support(&k, placement, major, minor, &form);
                        match (by_recognition, by_reading) {
                            (Ok(()), Ok(Some(read))) => {
                                assert_eq!(format!("{read:?}"), format!("{found:?}"), "{at}");
                                compared += usize::from(own);
                            }
                            (Err(a), Err(b)) if !own => {
                                assert_eq!(a.to_string(), b.to_string(), "{at}");
                            }
                            (a, b) => panic!("{at}: recognition {a:?}, reading {b:?}"),
                        }
                    }
                }
            }
        }
        // every support that is its form's own was carried both ways and compared
        assert_eq!(compared, 2 * 8 * 4);
    }

    /// A support reads its form's conventions as the form was made, where no torus can be
    /// fitted to the form too: the sweep along u or along v and the tube either way round,
    /// on tubes that show 2, 0.02 and 0.002 degrees; on a horn torus whose tube runs from the
    /// axis round to the axis again (both its end rows are points, so the end columns alone
    /// would not say which way the sweep runs); and on a spindle torus (R 1, r 2) whose tube
    /// shows an arc on its centre's side, an arc past the axis (150 to 210 degrees: every
    /// point of it lies on the far side from its tube's centre), a short one there, and one
    /// that crosses the axis; at the origin and on a frame off it and askew.
    ///
    /// Where the arc keeps to its tube centre's side the support then stands on its form
    /// (`AnalyticSupport::build`'s proof passes). A spindle torus's arcs past or across its
    /// axis are read for their conventions only: the proof refuses the 150 to 210 degree arc
    /// on the recogniser's route as well, which makes the same torus there
    /// (`a_support_on_its_form_reads_the_conventions_the_recogniser_finds`).
    #[test]
    fn a_support_reads_its_forms_conventions_off_the_net() {
        let k = Kernel::default();
        let askew = {
            let z = Vec3::new(1.0, 2.0, 3.0).unitize().unwrap();
            let x = Vec3::new(3.0, -1.0, 0.0);
            let x = (x - z * x.dot(z)).unitize().unwrap();
            Axis2Placement::new(Vec3::new(197.06, 33.35, -56.318), x, z.cross(x))
        };
        let on = Extent2d::from_bounds;
        for frame in [Axis2Placement::IDENTITY, askew] {
            // R, r, the part of the torus, and whether the arc keeps to its tube centre's side
            for (major, minor, dom, on_centre_side) in [
                (10.0, 3.0, on(0.0, 179.0, 90.0, 181.0), true),
                (10.0, 3.0, on(0.0, 89.99, 90.0, 90.01), true),
                (38.725, 13.725, on(0.0, 179.99, 90.0, 180.01), true),
                (38.725, 13.725, on(0.0, -0.001, 30.0, 0.001), true),
                (5.0, 5.0, on(0.0, 180.0, 90.0, 540.0), true),
                (5.0, 5.0, on(0.0, 180.0, 360.0, 540.0), true),
                (1.0, 2.0, on(0.0, -60.0, 90.0, 60.0), true),
                (1.0, 2.0, on(0.0, 150.0, 90.0, 210.0), false),
                (1.0, 2.0, on(0.0, 179.99, 90.0, 180.01), false),
                (1.0, 2.0, on(0.0, 100.0, 90.0, 140.0), false),
            ] {
                for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
                    let at = format!(
                        "R {major} r {minor} over {dom:?}, swap {swap}, inside out {inside}, on \
                         {frame:?}"
                    );
                    let t = Torus::create_canonical(
                        &k,
                        &frame,
                        major,
                        minor,
                        TorusOptions {
                            swap_uv: swap,
                            inside_out: inside,
                            circle_nurb: None,
                        },
                        Some(&dom),
                    )
                    .unwrap();
                    let form = plain(&t);
                    let read = Torus::of_support(&k, frame, major, minor, &form)
                        .unwrap_or_else(|e| panic!("{at}: {e}"))
                        .unwrap_or_else(|| panic!("{at}: no reading"));
                    assert_eq!((read.base.swap_uv, read.inside_out), (swap, inside), "{at}");
                    assert_eq!(
                        (read.major_radius, read.minor_radius),
                        (major, minor),
                        "{at}"
                    );
                    // and the support stands on its form: the kernel's proof passes
                    if on_centre_side {
                        let support = crate::surface::implicit::AnalyticSupport::Torus {
                            placement: frame,
                            major_radius: major,
                            minor_radius: minor,
                        };
                        support
                            .build(&k, form)
                            .unwrap_or_else(|e| panic!("{at}: {e}"));
                    }
                }
            }
        }
    }

    #[test]
    fn read_reaches_the_base_record() {
        let mut db = DatabaseReader::new();
        let r = Torus::read_from_db(&Kernel::default(), &mut db, 0);
        assert!(r.is_err());
    }

    /// A quarter turn of a torus whose generating interval runs below its equator
    /// (-90 to 90 degrees, the outer half of the tube), rebuilt from its NURB as
    /// `SmFace::SwapUV` does: the interval is the outer half again (270 to 450, the same
    /// arc); upstream's unsigned angles give 90 to 450, the inner half (WR-408).
    #[test]
    fn issue_1112_rebuilt_torus_keeps_an_interval_below_its_equator() {
        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let t = Torus::create_canonical(
            &k,
            &frame,
            14.0,
            7.0,
            TorusOptions::default(),
            Some(&Extent2d::from_bounds(0.0, -90.0, 90.0, 90.0)),
        )
        .unwrap();
        let mut r = t.clone();
        r.rebuild_step_from_nurb_parameters(&k).expect("rebuild");
        let v = r.base.anal_uv_domain.v_interval();
        assert!((v.length() - 180.0).abs() < 1e-9, "v {v:?}");
        let turn = (v.min() - 270.0).rem_euclid(360.0);
        assert!(turn < 1e-9 || turn > 360.0 - 1e-9, "v {v:?}");
        // the same points as the original's
        for (u, f) in [(10.0, 0.25), (45.0, 0.5), (80.0, 0.75)] {
            let p = t
                .evaluate_step_point(Point2::new(u, -90.0 + 180.0 * f))
                .unwrap();
            let q = r
                .evaluate_step_point(Point2::new(u, v.min() + v.length() * f))
                .unwrap();
            assert!((p - q).length() < 1e-9, "{p:?} {q:?}");
        }
    }

    /// A torus record read with its generator flagged non-planar takes the inherited
    /// general-solver branch of `STEPInversion`, converting through the torus's own
    /// parameter conversions: it finds the parameters the analytic branch finds.
    #[test]
    fn non_planar_flag_step_inversion_converts_through_the_torus() {
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        for swap in [false, true] {
            for inside_out in [false, true] {
                let planar = canonical(&k, swap, inside_out);
                let mut non_planar = planar.clone();
                non_planar.base.planar_generator = false;
                let dom = planar.base.anal_uv_domain;
                let (u, v) = (dom.u_interval(), dom.v_interval());
                let sp = Surface::from(planar.clone());
                let sn = Surface::from(non_planar);
                for (fu, fv) in [(0.3, 0.4), (0.7, 0.15), (0.55, 0.8)] {
                    let step = Point2::new(
                        u.min() + fu * (u.max() - u.min()),
                        v.min() + fv * (v.max() - v.min()),
                    );
                    let p = planar.evaluate_step_point(step).unwrap();
                    let (a, la) = sp.step_inversion(&k, &dom, p, 1e-7, None).unwrap();
                    let (b, lb) = sn.step_inversion(&k, &dom, p, 1e-7, None).unwrap();
                    assert!((a - step).length() < 1e-6, "{a:?} {step:?}");
                    assert!(
                        (a - b).length() < 1e-6,
                        "{a:?} {b:?} swap={swap} io={inside_out}"
                    );
                    assert_eq!(la, lb);
                }
            }
        }
    }

    /// The control points and knots of two NURBs agree bit for bit.
    fn same_nurb(a: &BSplineSurface, b: &BSplineSurface) -> bool {
        match (a.gw_nurb(), b.gw_nurb()) {
            (Some(a), Some(b)) => {
                let rows = |s: &crate::nurbs::srf_basic::Surface| {
                    s.rows()
                        .flat_map(|r| r.iter().map(|p| [p.x, p.y, p.z, p.w]))
                        .collect::<Vec<_>>()
                };
                rows(a) == rows(b) && a.u_knots() == b.u_knots() && a.v_knots() == b.v_knots()
            }
            _ => false,
        }
    }

    fn plain(t: &Torus) -> BSplineSurface {
        BSplineSurface::from_gw_nurb(t.base().base().gw_nurb().expect("nurb"))
    }

    /// tangency-labs/solidcore#1433: the torus R 10, r 3 is found in its NURB form;
    /// it keeps exactly that NURB (WR-493; upstream keeps the one made from the fitted
    /// circles, ~1e-11 off).
    #[test]
    fn issue_1433_torus_found_in_its_nurb_keeps_it() {
        let k = Kernel::default();
        let t = Torus::create_canonical(
            &k,
            &Axis2Placement::default(),
            10.0,
            3.0,
            TorusOptions::default(),
            None,
        )
        .unwrap();
        let nurbs = plain(&t);

        let found = Torus::is_nurb_surface_torus(&k, &nurbs, 1.0)
            .unwrap()
            .expect("a torus");
        assert!(same_nurb(found.base().base(), &nurbs));
        assert!((found.major_radius() - 10.0).abs() < 1e-9);
        assert!((found.minor_radius() - 3.0).abs() < 1e-9);
        let z = found.base().position().z_axis();
        assert!(z.is_parallel_to(Vec3::new(0.0, 0.0, 1.0), 1e-9), "{z:?}");
        let o = found.base().position().origin();
        assert!(o.length() < 1e-9, "{o:?}");
    }

    /// #18195: a torus found in its NURB keeps that NURB, so its analytic radii must lie
    /// on it. The rebuild's horn snap (radii within a thousand times the recognition's
    /// tolerance merge) would make a ring torus a hundred thousand units out, 1e-3 short
    /// of a horn, a horn torus 1e-3 off the NURB: it keeps the NURB made from its fitted
    /// circles instead, as upstream, and its own radii, every point of that NURB on it.
    /// Nearer the origin the same torus keeps the tested NURB with its own radii, and a
    /// horn torus stays a horn torus.
    #[test]
    fn torus_found_in_its_nurb_keeps_radii_on_the_nurb() {
        let k = Kernel::default();
        let found = |cx: f64, maj: f64, min: f64| {
            let frame = Axis2Placement::new(
                Vec3::new(cx, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            );
            let t = Torus::create_canonical(&k, &frame, maj, min, TorusOptions::default(), None)
                .unwrap();
            let nurbs = plain(&t);
            Torus::is_nurb_surface_torus(&k, &nurbs, 1.0)
                .unwrap()
                .map(|f| {
                    (
                        f.major_radius(),
                        f.minor_radius(),
                        on_own_nurb(&f),
                        same_nurb(f.base().base(), &nurbs),
                    )
                })
        };
        // the snap's tolerance: 2e-2 at 1e5, 2e-3 at 1e4
        for (cx, min, kept) in [
            (1.0e5, 9.999, false),
            (1.0e5, 9.99, false),
            (1.0e4, 9.999, false),
            (1.0e4, 9.99, true),
            (0.0, 9.999, true),
        ] {
            let (maj, got, off, tested) = found(cx, 10.0, min).expect("a torus");
            assert!(
                (maj - 10.0).abs() < 1e-9 && (got - min).abs() < 1e-9,
                "cx {cx} minor {min}: {maj} {got}"
            );
            assert!(
                off < 1e-9 * (1.0 + cx),
                "cx {cx} minor {min}: {off} off its NURB"
            );
            assert_eq!(tested, kept, "cx {cx} minor {min}: keeps the tested NURB");
        }
        for cx in [0.0, 1.0e5] {
            let (maj, min, _, _) = found(cx, 10.0, 10.0).expect("a horn torus");
            assert_eq!(maj, min, "cx {cx}");
            assert!((maj - 10.0).abs() < 1e-9, "cx {cx}: {maj}");
        }
    }

    /// The largest distance from the torus of its own NURB's points on a 9 × 9 grid of
    /// its domain.
    fn on_own_nurb(t: &Torus) -> f64 {
        let s = t.base().base();
        let (o, z) = (t.base().position().origin(), t.base().position().z_axis());
        let d = s.natural_uv_domain();
        let mut worst = 0.0_f64;
        for i in 0..9 {
            for j in 0..9 {
                let p = s
                    .evaluate_point(d.evaluate(f64::from(i) / 8.0, f64::from(j) / 8.0))
                    .unwrap();
                let v = p - o;
                let h = v.dot(z);
                let rho = (v - z * h).length();
                let off = (det::powi(rho - t.major_radius(), 2) + h * h).sqrt() - t.minor_radius();
                worst = worst.max(off.abs());
            }
        }
        worst
    }

    /// A fillet torus a STEP file writes with its major radius a hair above its minor
    /// (0.25 mm, 9e-10 mm more: a tube a rounding short of its axis), a millimetre or so
    /// from the origin, is found with its own radii: the rebuild's horn snap would move it
    /// 9e-10 off the tested NURB, above the 4e-10 the circles were found within, so it
    /// keeps the NURB made from them. Before, it was not a torus, and a face on it with its
    /// NURBS form was refused ("a NURBS form that is not its analytic surface").
    #[test]
    fn a_torus_a_rounding_short_of_a_horn_is_found_with_its_radii() {
        let k = Kernel::default();
        let (maj, min) = (0.25 + 9e-10, 0.25);
        let (cx, cy, cz) = (-1.175, -1.625, 0.422);
        let frame = Axis2Placement::new(
            Vec3::new(cx, cy, cz),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        // A quarter of the sweep over the tube's outer and lower quarters, clear of its inner
        // equator (a circle of radius 9e-10, too small to be found as one).
        for dom in [
            Extent2d::from_bounds(0.0, 0.0, 90.0, 90.0),
            Extent2d::from_bounds(90.0, -90.0, 180.0, 0.0),
        ] {
            let t =
                Torus::create_canonical(&k, &frame, maj, min, TorusOptions::default(), Some(&dom))
                    .unwrap();
            let found = Torus::is_nurb_surface_torus(&k, &plain(&t), 1.0)
                .unwrap()
                .expect("a torus");
            let (r, s, off) = (
                found.major_radius(),
                found.minor_radius(),
                on_own_nurb(&found),
            );
            assert!(
                (r - maj).abs() < 1e-12 && (s - min).abs() < 1e-12,
                "{dom:?}: {r} {s}"
            );
            assert!(off < 1e-12, "{dom:?}: {off} off its NURB");
        }
    }

    /// Partial tori (swapped, inside out, below the equator, scaled, tiny) are found
    /// and keep their NURB; a perturbed NURB is not a torus.
    #[test]
    fn torus_recognition_partial_scaled_and_non_matching() {
        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Vec3::new(1.0, 2.0, 0.5),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        for (scale, dom) in [
            (1.0, Extent2d::from_bounds(10.0, 0.0, 100.0, 90.0)),
            (1.0, Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0)),
            (1e3, Extent2d::from_bounds(0.0, 30.0, 270.0, 300.0)),
            (1e-3, Extent2d::from_bounds(45.0, 0.0, 135.0, 360.0)),
        ] {
            for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
                let t = Torus::create_canonical(
                    &k,
                    &frame,
                    10.0 * scale,
                    3.0 * scale,
                    TorusOptions {
                        swap_uv: swap,
                        inside_out: inside,
                        circle_nurb: None,
                    },
                    Some(&dom),
                )
                .unwrap();
                let nurbs = plain(&t);
                let found = Torus::is_nurb_surface_torus(&k, &nurbs, 1.0)
                    .unwrap()
                    .expect("a torus");
                assert!(same_nurb(found.base().base(), &nurbs));
                assert!((found.major_radius() - 10.0 * scale).abs() < 1e-9 * scale);
                assert!((found.minor_radius() - 3.0 * scale).abs() < 1e-9 * scale);
                // the found torus is the tested surface
                let d = nurbs.natural_uv_domain();
                for (a, b) in [(0.25, 0.5), (0.5, 0.75), (0.9, 0.1)] {
                    let uv = d.evaluate(a, b);
                    let p = nurbs.evaluate_point(uv).unwrap();
                    let step = found.convert_uv_from_nurbs_to_step(&k, uv).unwrap();
                    let q = found.evaluate_step_point(step).unwrap();
                    assert!((p - q).length() < 1e-9 * scale, "{p:?} {q:?}");
                }
            }
        }

        // (a sphere's NURB passes upstream's torus test too, its meridians' planes
        // through the axis: the C++ comparison covers it in the surface.torus difftest)

        let t = canonical(&k, false, false);
        let mut bent = plain(&t);
        let p = bent.get_or_create_gw_nurb().unwrap().cpt_mut(2, 3).unwrap();
        p.z += 0.05;
        assert!(Torus::is_nurb_surface_torus(&k, &bent, 1.0)
            .unwrap()
            .is_none());
    }

    /// A half torus of minor radius 0.1 at coordinates of about 200: the minor circles at its
    /// two ends lie in one plane to rounding, which `test_for_iso_circles` takes for parallel (not
    /// a line off the axis, WR-743), so it is found.
    #[test]
    fn small_far_half_torus_is_found_with_near_parallel_iso_planes() {
        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Vec3::new(197.06, 33.35, 56.318),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        let dom = Extent2d::from_bounds(0.0, 0.0, 180.0, 90.0);
        let t = Torus::create_canonical(&k, &frame, 5.8, 0.1, TorusOptions::default(), Some(&dom))
            .unwrap();
        let nurbs = plain(&t);
        assert!(Torus::is_nurb_surface_torus(&k, &nurbs, 1.0)
            .unwrap()
            .is_some());
    }

    /// A torus with a very short sweep (1e-4 rad) has end circles whose normals differ by less than
    /// the angle tolerance but whose planes cross at the axis: they are not one plane, so they are
    /// left to the intersection and the torus is found.
    #[test]
    fn short_sweep_torus_is_found_with_near_parallel_iso_planes() {
        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        let dom = Extent2d::from_bounds(0.0, 0.0, 1e-4_f64.to_degrees(), 90.0);
        let t = Torus::create_canonical(&k, &frame, 5.8, 0.1, TorusOptions::default(), Some(&dom))
            .unwrap();
        let nurbs = plain(&t);
        assert!(Torus::is_nurb_surface_torus(&k, &nurbs, 1000.0)
            .unwrap()
            .is_some());
    }

    /// tangency-labs/solidcore#1470 and #1471 (WR-501, WR-408): a torus R 13.1934, r 1.25,
    /// 80 mm out, whose NURB runs once round its tube from the bottom (-90 to 270
    /// degrees). Its first sweep circle sits at the bottom, off the equator, so upstream
    /// measures R as sqrt(R^2 + r^2) (13.2525); here R is measured from the torus origin.
    /// The two tube ends differ by rounding only, which the signed generator interval
    /// must take for a full turn, not a sliver.
    #[test]
    fn issue_1470_1471_tube_turn_from_bottom_is_found_with_its_radii() {
        let (big, small) = (13.1934, 1.25);
        let frame = Axis2Placement::new(
            Vec3::new(80.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let dom = Extent2d::from_bounds(10.0, -90.0, 100.0, 270.0);
        for swap in [false, true] {
            let t = Torus::create_canonical(
                &Kernel::default(),
                &frame,
                big,
                small,
                TorusOptions {
                    swap_uv: swap,
                    inside_out: false,
                    circle_nurb: None,
                },
                Some(&dom),
            )
            .unwrap();
            let nurbs = plain(&t);

            let k = Kernel::default();
            let found = Torus::is_nurb_surface_torus(&k, &nurbs, 1.0)
                .unwrap()
                .expect("a torus");
            assert!(
                (found.major_radius() - big).abs() < 1e-9 * big,
                "swap {swap}: major {}",
                found.major_radius()
            );
            assert!(
                (found.minor_radius() - small).abs() < 1e-9 * small,
                "swap {swap}: minor {}",
                found.minor_radius()
            );
            let v = found.base.anal_uv_domain.v_interval();
            assert!(
                (v.min() + 90.0).abs() < 1e-9 && (v.length() - 360.0).abs() < 1e-9,
                "swap {swap}: tube interval {v:?}"
            );
        }
    }

    /// The Dutchman stress corpus S0049 and S0332: a circle r 0.05 swept a quarter turn round
    /// an arc r 0.3 at z = 1000 is a torus whose NURB runs once round its tube. Its two tube
    /// ends are one point but carry the rounding of coordinates near 1000, about 1.6e-9
    /// degrees of a 0.05 tube; taken as not quite a turn, the tube interval ended short of its
    /// generator's and the check refused the torus. The tube is a whole turn, exactly.
    #[test]
    fn a_thin_tube_far_from_the_origin_is_one_whole_turn() {
        let frame = Axis2Placement::new(
            Vec3::new(0.0, 0.3, 1000.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let dom = Extent2d::from_bounds(0.0, -90.0, 90.0, 270.0);
        for swap in [false, true] {
            let k = Kernel::default();
            let t = Torus::create_canonical(
                &k,
                &frame,
                0.3,
                0.05,
                TorusOptions {
                    swap_uv: swap,
                    inside_out: false,
                    circle_nurb: None,
                },
                Some(&dom),
            )
            .unwrap();
            let found = Torus::is_nurb_surface_torus(&k, &plain(&t), 1.0)
                .unwrap()
                .expect("a torus");
            let v = found.base.anal_uv_domain.v_interval();
            assert!(
                (v.length() - 360.0).abs() <= 1e-12 * 360.0,
                "swap {swap}: tube interval {v:?}"
            );
        }
    }

    /// tangency-labs/solidcore#1514 (WR-504; tangency-labs/smlib#40): a horn torus (R 5,
    /// r 5) whose tube starts at 180 degrees touches the axis at the torus origin, so each
    /// minor iso circle starts there. `CreateIsoParametricCurve` finds no direction from
    /// the start point and falls back to the midpoint; the circle gets that direction and
    /// its analytic domain, and it starts at the origin.
    #[test]
    fn issue_1514_horn_torus_minor_iso_circle_takes_direction_from_midpoint() {
        let frame = Axis2Placement::IDENTITY;
        let dom = Extent2d::from_bounds(0.0, 180.0, 360.0, 540.0);
        let t = Torus::create_canonical(
            &Kernel::default(),
            &frame,
            5.0,
            5.0,
            TorusOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            },
            Some(&dom),
        )
        .expect("horn torus");
        let domain = t.base.base.natural_uv_domain();
        let fixed = domain.u_interval().evaluate(0.25);

        let k = Kernel::default();
        let iso = t
            .create_iso_parametric_curve(&k, SurfParamType::U, fixed, None, false)
            .expect("minor iso circle");
        let CurveKind::Ellipse(circle) = iso.curve.kind() else {
            panic!("expected a circle");
        };
        let x = circle.position().x_axis();
        assert!((x.length() - 1.0).abs() < 1e-9, "x axis not unit: {x:?}");
        assert!(
            (circle.x_radius() - 5.0).abs() < 1e-9,
            "radius {}",
            circle.x_radius()
        );
        assert!(circle.is_analytic(), "no analytic domain");
        let ivl = circle.step_interval();
        assert!(
            (ivl.length() - 360.0).abs() < 1e-9,
            "analytic domain {ivl:?}"
        );
        let start = circle.evaluate_step_point(ivl.min()).expect("start point");
        assert!(
            (start - frame.origin()).length() < 1e-9,
            "start {start:?} is not the torus origin"
        );
    }

    /// A spindle torus (R 1, r 2) with its tube on `v0..v1`, its minor iso circle at u 0
    /// checked against closed form: centre `+X R`, the analytic circle through the torus
    /// points at `v0`, the mid angle and `v1`, and the circle's NURB at its mid parameter
    /// on the torus point at the mid angle.
    fn assert_spindle_minor_iso_circle(v0: f64, v1: f64) {
        let frame = Axis2Placement::IDENTITY;
        let dom = Extent2d::from_bounds(0.0, v0, 90.0, v1);
        let (big, small) = (1.0_f64, 2.0_f64);
        let t = Torus::create_canonical(
            &Kernel::default(),
            &frame,
            big,
            small,
            TorusOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            },
            Some(&dom),
        )
        .expect("spindle torus");
        let domain = t.base.base.natural_uv_domain();
        let k = Kernel::default();
        let fixed = domain.u_interval().min();
        // the domain starts at u 0 (STEP conversion is ambiguous on the folded part, where
        // u 0 and u 180 meet)
        let radial = Vec3::new(1.0, 0.0, 0.0);
        let torus_point = |v_deg: f64| {
            let v = v_deg.to_radians();
            (big + small * det::cos(v)) * radial + small * det::sin(v) * Vec3::new(0.0, 0.0, 1.0)
        };
        let iso = t
            .create_iso_parametric_curve(&k, SurfParamType::U, fixed, None, false)
            .expect("minor iso circle");
        let CurveKind::Ellipse(circle) = iso.curve.kind() else {
            panic!("v {v0}..{v1}: expected a circle");
        };
        assert!(
            (circle.position().origin() - big * radial).length() < 1e-12,
            "v {v0}..{v1}: centre {:?}, want {:?}",
            circle.position().origin(),
            big * radial
        );
        let ivl = circle.step_interval();
        let v_mid = 0.5 * (v0 + v1);
        for v_deg in [v0, v_mid, v1] {
            let want = torus_point(v_deg);
            let got = circle
                .evaluate_step_point(ivl.min() + (v_deg - v0))
                .expect("analytic point");
            assert!(
                (got - want).length() < 1e-12,
                "v {v0}..{v1} at {v_deg}: {got:?}, want {want:?}"
            );
        }
        let mid = iso
            .curve
            .evaluate_point(&k, iso.curve.natural_interval().evaluate(0.5))
            .expect("nurb mid");
        let want = torus_point(v_mid);
        assert!(
            (mid - want).length() < 1e-12,
            "v {v0}..{v1}: nurb mid {mid:?}, want {want:?}"
        );
    }

    /// From the #17008 review: a spindle torus (R 1, r 2) whose tube runs 120..240 degrees
    /// starts on the axis (`R + r cos 120 = 0`), and its whole tube lies on the far
    /// side of the axis: the mid point (v 180) is at `-X` while the minor circle's centre is
    /// at `+X R`. The midpoint fallback must still put the centre at `+X R`.
    #[test]
    fn spindle_minor_iso_circle_from_axis_start_keeps_the_tube_centre() {
        assert_spindle_minor_iso_circle(120.0, 240.0);
    }

    /// A spindle tube that starts on the folded part (`R + r cos v0 < 0`, start point at
    /// `-X` side, off the axis), not on the axis: the start vector gives the direction.
    #[test]
    fn spindle_minor_iso_circle_from_folded_start_keeps_the_tube_centre() {
        assert_spindle_minor_iso_circle(150.0, 210.0);
        assert_spindle_minor_iso_circle(140.0, 200.0);
    }

    /// A straight tube of radius 2 and length 40, degree 2 and rational both ways, with 40
    /// spans along its length and a full circle (four spans) around: every iso curve at a
    /// fixed length parameter is a circle, every one at a fixed angle a straight line.
    fn long_tube() -> BSplineSurface {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let r = 2.0;
        let ring = [
            (r, 0.0, 1.0),
            (r, r, w),
            (0.0, r, 1.0),
            (-r, r, w),
            (-r, 0.0, 1.0),
            (-r, -r, w),
            (0.0, -r, 1.0),
            (r, -r, w),
            (r, 0.0, 1.0),
        ];
        let spans = 40usize;
        let net = (0..spans + 2)
            .map(|i| {
                let x = 40.0 * (i as f64) / ((spans + 1) as f64);
                ring.iter()
                    .map(|&(y, z, wt)| CPoint::new(x * wt, y * wt, z * wt, wt))
                    .collect()
            })
            .collect();
        let mut u = vec![0.0, 0.0];
        u.extend((0..=spans).map(|i| i as f64));
        u.extend([spans as f64, spans as f64]);
        let v = vec![
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        BSplineSurface::from_gw_nurb(&NurbSurface::new(net, 2, 2, u, v).expect("a tube"))
    }

    /// #25640: a tube along a path is no sphere and no torus, and the fits refuse it after
    /// one iso curve the other way, not after a circle at each of the path's knots. The
    /// tube has 40 spans along its length (u) and 4 around (v); the u test makes a circle
    /// at every u knot and two between (121 here, about 190 on the 40-turn coil of the
    /// issue) before the v test refuses at its first, straight, iso curve. The fits now
    /// test the direction with fewer knots first: one line, and the answer is the same.
    #[test]
    fn a_long_tube_is_refused_as_sphere_and_torus_after_few_iso_curves() {
        use crate::surface::surf_of_revolution::p1::ISO_CURVES_TESTED;
        let k = Kernel::default();
        let tube = long_tube();
        let (u_knots, _) = tube.knots(SurfParamType::U, None).unwrap();
        assert_eq!(u_knots.len(), 41, "the fixture's spans along the tube");
        let made = |f: &dyn Fn() -> bool| {
            ISO_CURVES_TESTED.with(|n| n.set(0));
            let refused = f();
            (refused, ISO_CURVES_TESTED.with(std::cell::Cell::get))
        };
        let (torus_refused, torus_curves) = made(&|| {
            Torus::is_nurb_surface_torus(&k, &tube, 1.0)
                .unwrap()
                .is_none()
        });
        let (sphere_refused, sphere_curves) = made(&|| {
            crate::surface::sphere::Sphere::is_nurb_surface_sphere(&k, &tube, 1.0)
                .unwrap()
                .is_none()
        });
        assert!(
            torus_refused && sphere_refused,
            "a straight tube is no torus and no sphere"
        );
        // the v direction first: its first iso curve is a line; testing u first made 121
        for (what, n) in [("torus", torus_curves), ("sphere", sphere_curves)] {
            assert!(
                n <= 3,
                "{what}: {n} iso curves made to refuse a straight tube"
            );
        }
    }

    /// The order of the two directions changes nothing in what is found: a torus with
    /// sixteen more knots in u than in v (so v is now tested first) is found with the same
    /// radii, axis and centre as the same torus without them, its u and v results not
    /// swapped.
    #[test]
    fn a_torus_with_more_u_knots_is_found_as_without_them() {
        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        let t =
            Torus::create_canonical(&k, &frame, 10.0, 3.0, TorusOptions::default(), None).unwrap();
        let nurbs = plain(&t);
        let mut refined = nurbs.clone();
        let d = refined.natural_uv_domain();
        let (u0, u1) = (d.min().x, d.max().x);
        let extra: Vec<f64> = (1..17)
            .map(|j| u0 + (u1 - u0) * f64::from(j) / 17.0)
            .collect();
        refined.insert_knots(SurfParamType::U, &extra).unwrap();
        let (ku, _) = refined.knots(SurfParamType::U, None).unwrap();
        let (kv, _) = refined.knots(SurfParamType::V, None).unwrap();
        assert!(
            kv.len() < ku.len(),
            "the fixture must have v tested first: {kv:?} {ku:?}"
        );
        let found = |s: &BSplineSurface| {
            let f = Torus::is_nurb_surface_torus(&k, s, 1.0)
                .unwrap()
                .expect("a torus");
            let p = f.base().position();
            (f.major_radius(), f.minor_radius(), p.z_axis(), p.origin())
        };
        let (maj, min, z, o) = found(&refined);
        let (maj0, min0, z0, o0) = found(&nurbs);
        assert!(
            (maj - 10.0).abs() < 1e-9 && (min - 3.0).abs() < 1e-9,
            "{maj} {min}"
        );
        assert!((maj - maj0).abs() < 1e-9 && (min - min0).abs() < 1e-9);
        assert!(
            z.is_parallel_to(z0, 1e-9) && (o - o0).length() < 1e-9,
            "{z:?} {o:?}"
        );
    }

    /// SCX catalogue 85: the nearest point of a spindle torus (tube radius `r` above major
    /// radius `R`). In the plane through the axis and a point at distance `rho` from the
    /// axis and height `h`, the torus is two circles of radius `r` centred at `+R` and `-R`,
    /// so the distance is `min(|d1 - r|, |d2 - r|)`, `d1 = |(rho - R, h)|`,
    /// `d2 = |(rho + R, h)|`. The `-R` circle is the tube's part past the axis swung to the
    /// far side; the drop must reach it. The returned point is on the torus at that distance.
    #[test]
    fn spindle_torus_nearest_point_reaches_the_tube_past_the_axis() {
        use crate::geom::global_solver::{SolutionRequested, SolverOperation};
        use crate::surface::surface::p4::NoObject;
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        for (big, small, q) in [
            (1.3558, 2.4325, [0.3, 0.0, 0.0]),
            (1.3558, 2.4325, [0.2, 0.3, 0.5]),
            (1.3558, 2.4325, [-0.7, -0.4, 0.1]),
            (1.1456, 2.0119, [0.1, 0.05, 0.9]),
            (1.0, 0.5, [2.0, 0.3, 0.2]),
            (1.0, 0.5, [0.2, -0.1, 0.05]),
        ] {
            let t = Torus::create_canonical(
                &k,
                &Axis2Placement::IDENTITY,
                big,
                small,
                TorusOptions::default(),
                None,
            )
            .expect("torus");
            let surface = Surface::from(t);
            let dom = surface.natural_uv_domain_with_nurb(&k).expect("domain");
            let q = Vec3::new(q[0], q[1], q[2]);
            let sols = surface
                .global_point_solve::<NoObject>(
                    &k,
                    None,
                    &dom,
                    SolverOperation::Minimize,
                    q,
                    1e-10,
                    None,
                    SolutionRequested::Single,
                )
                .expect("solve");
            let got = sols
                .as_slice()
                .iter()
                .map(|sol| {
                    let uv = Point2::new(sol.start.param(0).unwrap(), sol.start.param(1).unwrap());
                    surface.evaluate_point(&k, uv).unwrap()
                })
                .min_by(|a, b| a.distance(q).total_cmp(&b.distance(q)))
                .expect("an answer");
            let rho = det::hypot(q.x, q.y);
            let d1 = det::hypot(rho - big, q.z);
            let d2 = det::hypot(rho + big, q.z);
            let want = (d1 - small).abs().min((d2 - small).abs());
            assert!(
                (got.distance(q) - want).abs() < 1e-8,
                "R {big} r {small} q {q:?}: {} against {want}",
                got.distance(q)
            );
            // on the torus: |(|xy| - R, z)| = r for the near circle or |(|xy| + R, z)| = r
            // for the far one, with the point on the far side of the axis from q
            let g_rho = det::hypot(got.x, got.y);
            let on_near = (det::hypot(g_rho - big, got.z) - small).abs();
            let on_far = (det::hypot(g_rho + big, got.z) - small).abs();
            assert!(
                on_near.min(on_far) < 1e-8,
                "R {big} r {small}: {got:?} off the torus"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
