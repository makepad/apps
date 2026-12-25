
    use super::*;
    use crate::curve::curve::p2::CurveKind;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::curve::line::Line;
    use crate::error::{SM_ERR, SM_ERR_INVALID_INPUT};

    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::math::CPoint;
    use crate::topology::database_io::DatabaseWriter;

    /// SCX catalogue 126: the derivatives of a perspective projection. The line
    /// P(t) = (t, 0, 1 + t) seen from the origin on the plane z = 1 is Q(t) = (t / (1 + t),
    /// 0, 1), so at t = 0.5: Q = (1/3, 0, 1), Q' = (1/(1+t)^2, 0, 0) = (4/9, 0, 0) and
    /// Q'' = (-2/(1+t)^3, 0, 0) = (-16/27, 0, 0) (upstream: 1/3 and 0). On the Hermite base
    /// seen from (0.3, -2, -4) on a tilted plane, the derivatives match central differences
    /// of the projected points.
    #[test]
    fn perspective_derivatives_are_the_projected_curves() {
        let k = Kernel::default();
        let line = Curve::from(
            Line::create_line_segment(3, Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 2.0), None)
                .unwrap(),
        );
        let pc = ProjectedCurve::new(
            line,
            Some(Vec3::new(0.0, 0.0, 1.0)),
            Some(Vec3::new(0.0, 0.0, 1.0)),
            Some(Vec3::ZERO),
            ProjectionType::Perspective,
            OwnsCurve::No,
        )
        .unwrap();
        let ivl = pc.curve().natural_interval();
        // the segment's parameter at P = (0.5, 0, 1.5)
        let t = ivl.min() + 0.5 * (ivl.max() - ivl.min());
        let scale = ivl.max() - ivl.min();
        let r = pc.evaluate(&k, t, 2, true, false).unwrap();
        let want = [
            Vec3::new(1.0 / 3.0, 0.0, 1.0),
            Vec3::new(4.0 / 9.0 / scale, 0.0, 0.0),
            Vec3::new(-16.0 / 27.0 / (scale * scale), 0.0, 0.0),
        ];
        for (i, (got, w)) in r.iter().zip(want).enumerate() {
            assert!(
                (*got - w).length() < 1e-12,
                "derivative {i}: {got:?} against {w:?}"
            );
        }

        let n = Vec3::new(0.2, -0.1, 1.0).unitize().unwrap();
        let pc = ProjectedCurve::new(
            base(),
            Some(Vec3::new(0.0, 0.0, 6.0)),
            Some(n),
            Some(Vec3::new(0.3, -2.0, -4.0)),
            ProjectionType::Perspective,
            OwnsCurve::No,
        )
        .unwrap();
        let h = 1e-4;
        for t in [0.2, 0.5, 0.8] {
            let r = pc.evaluate(&k, t, 2, true, false).unwrap();
            let q = |s: f64| pc.evaluate(&k, s, 0, true, false).unwrap()[0];
            let d1 = (q(t + h) - q(t - h)) / (2.0 * h);
            let d2 = (q(t + h) - q(t) * 2.0 + q(t - h)) / (h * h);
            assert!(
                (r[1] - d1).length() < 1e-6 * (1.0 + d1.length()),
                "t {t}: {:?} against {d1:?}",
                r[1]
            );
            assert!(
                (r[2] - d2).length() < 1e-4 * (1.0 + d2.length()),
                "t {t}: {:?} against {d2:?}",
                r[2]
            );
        }
    }

    fn base() -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 2.0),
            Vec3::new(2.0, 1.0, 3.0),
            Vec3::new(1.0, 1.0, 0.0),
            3,
        ))
    }

    #[test]
    fn set_canonical_rejects_excessive_nesting_without_changing_fields() {
        use crate::surface::surface::p2::MAX_GEOMETRY_NESTING;

        let mut curve = base();
        for _ in 0..MAX_GEOMETRY_NESTING {
            curve = Curve::from(
                ProjectedCurve::new(
                    curve,
                    None,
                    None,
                    None,
                    ProjectionType::Parallel,
                    OwnsCurve::No,
                )
                .unwrap(),
            );
        }
        let mut projected = ProjectedCurve::new(
            base(),
            None,
            None,
            None,
            ProjectionType::Unknown,
            OwnsCurve::No,
        )
        .unwrap();
        let before = format!("{projected:?}");
        assert!(matches!(
            projected.set_canonical(
                curve,
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::ZERO,
                ProjectionType::Rotation,
                OwnsCurve::Yes,
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(format!("{projected:?}"), before);
        // a zero projection vector fails, the fields are set anyway
        assert!(projected
            .set_canonical(
                base(),
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::ZERO,
                ProjectionType::Parallel,
                OwnsCurve::Yes,
            )
            .is_err());
        assert_eq!(projected.proj_type(), ProjectionType::Parallel);
        assert!(projected
            .set_canonical(
                base(),
                Vec3::ZERO,
                Vec3::Z,
                Vec3::ZERO,
                ProjectionType::Parallel,
                OwnsCurve::Yes,
            )
            .is_ok());
    }

    #[test]
    fn nonzero_proj_vec_is_unitized() {
        let mut c = ProjectedCurve::new(
            base(),
            Some(Vec3::new(0.0, 0.0, 0.0)),
            Some(Vec3::new(0.0, 0.0, 2.0)),
            None,
            ProjectionType::Parallel,
            OwnsCurve::No,
        )
        .unwrap();
        assert_eq!(c.proj_vec(), Vec3::Z);
        assert!(c.make_ortho_normal().is_ok());
    }

    #[test]
    fn rotation_aux_is_made_orthonormal() {
        let mut c = ProjectedCurve::new(
            base(),
            Some(Vec3::new(0.0, 0.0, 0.0)),
            Some(Vec3::new(0.0, 0.0, 2.0)),
            Some(Vec3::new(3.0, 0.0, 5.0)),
            ProjectionType::Rotation,
            OwnsCurve::No,
        )
        .unwrap();
        assert_eq!(c.proj_vec(), Vec3::Z);
        assert!((c.aux_data() - Vec3::X).length() < 1e-15);
        assert!(c.make_ortho_normal().is_ok());
        // an auxiliary vector along the projection vector has no normal part
        c.aux_data = Vec3::new(0.0, 0.0, 4.0);
        assert_eq!(
            status_of(c.make_ortho_normal()),
            Err(upstream_err(SM_ERR_INVALID_INPUT))
        );
        assert_eq!(c.aux_data(), Vec3::Z);
    }

    #[test]
    fn zero_proj_vec_is_rejected() {
        let mut c = ProjectedCurve::new(
            base(),
            Some(Vec3::new(0.0, 0.0, 0.0)),
            Some(Vec3::new(0.0, 0.0, 0.0)),
            Some(Vec3::new(0.0, 0.0, 0.0)),
            ProjectionType::Rotation,
            OwnsCurve::No,
        )
        .unwrap();
        assert_eq!(c.proj_vec(), Vec3::ZERO);
        assert_eq!(c.aux_data(), Vec3::ZERO);
        let err = c.make_ortho_normal().unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::ProjectionVectorZero)
        );
        assert_eq!(crate::error::upstream_status(&err), Some(SM_ERR));
        // a rotation's auxiliary vector: zero, then along the projection vector
        c.proj_vec = Vec3::Z;
        let err = c.make_ortho_normal().unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::AuxiliaryVectorZero)
        );
        assert_eq!(crate::error::upstream_status(&err), Some(SM_ERR));
        c.aux_data = Vec3::new(0.0, 0.0, 2.0);
        let err = c.make_ortho_normal().unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::AuxiliaryAlongProjection)
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(SM_ERR_INVALID_INPUT)
        );
    }

    #[test]
    fn parallel_projection_flattens() {
        let k = &Kernel::default();
        let c = ProjectedCurve::new(
            base(),
            Some(Vec3::new(0.0, 0.0, -1.0)),
            None,
            None,
            ProjectionType::Parallel,
            OwnsCurve::No,
        )
        .unwrap();
        let mut c2 = c.clone();
        c2.proj_vec = Vec3::Z;
        let p = c2.evaluate_point(k, 0.5).expect("eval");
        assert!((p.z + 1.0).abs() < 1e-12);
        let pd = c2.evaluate(k, 0.3, 2, true, false).expect("eval");
        assert_eq!(pd.len(), 3);
        for v in pd.iter().skip(1) {
            assert!(v.z.abs() < 1e-12);
        }
        assert!(c.approx_eq(k, &c.clone()).unwrap());
        assert!(!c.approx_eq(k, &c2).unwrap());
    }

    #[test]
    fn edits_respect_ownership() {
        let k = Kernel::default();
        let mut c = ProjectedCurve::new(
            base(),
            None,
            None,
            None,
            ProjectionType::Parallel,
            OwnsCurve::No,
        )
        .unwrap();
        let err = c
            .edit_parameterization(&k, &Extent1d::from_min_max(0.0, 2.0))
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Reparametrise
            })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(SM_ERR));
        let mut a = Axis2Placement::new(Vec3::new(1.0, 0.0, 0.0), Vec3::X, Vec3::Y);
        assert_eq!(
            c.transform(&k, &a, None).unwrap_err().curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Transform
            })
        );
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        assert_eq!(
            c.reverse_parameterization(&k, &ivl)
                .unwrap_err()
                .curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Reparametrise
            })
        );
        let mut trim = Extent1d::from_min_max(0.2, 0.8);
        assert_eq!(
            c.trim(&k, &mut trim, TrimMode::Notify)
                .unwrap_err()
                .curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Trim
            })
        );
        a = Axis2Placement::new(Vec3::new(0.0, 0.0, 0.0), Vec3::X, Vec3::Y);
        assert!(c.transform(&k, &a, None).is_ok());
        let (_, mults) = c.knots(&k, None).expect("knots");
        assert_eq!(
            c.number_natural_knots(&k).expect("knots"),
            mults.iter().sum::<usize>()
        );
        // owned Hermite base has no Copy
        c.owns_curve = OwnsCurve::Yes;
        assert!(c.copy(&k).is_err());
    }

    #[test]
    fn reads_ascii() {
        let text = "1 2 3 c\n0 0 1 c\n4 5 6 c\n1 c\n ProjectedCurve->ProjectedCurve \n\
                    Object Type 14034\nCurve Dim 3\n\
                    0 0 0\n1 0 0\n1 1 0\n0 1 0\n0 0 0\n0 0 0\n";
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let c = ProjectedCurve::read_from_db(&Kernel::default(), &mut db, 36).expect("read");
        assert_eq!(c.proj_point(), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(c.aux_data(), Vec3::new(4.0, 5.0, 6.0));
        assert_eq!(c.proj_type(), ProjectionType::Perspective);
        assert_eq!(c.owns_curve(), OwnsCurve::Yes);
        assert_eq!(c.curve().type_code(), HermiteCurve::TYPE);
    }

    /// The operation and upstream status of an error from this module's routines.
    type Status = (&'static str, Option<i32>);

    /// What [`status_of`] gives for a failure of [`OP`] with `code`.
    fn upstream_err(code: i32) -> Status {
        (OP, Some(code))
    }

    /// `r` with its error as its operation and upstream status.
    fn status_of<T>(r: Result<T>) -> core::result::Result<T, Status> {
        r.map_err(|e| (e.operation(), crate::error::upstream_status(&e)))
    }

    /// WR-28 (fixed in v1.0.1 `3fd5b95`): `SmProjectedCurve::MakeOrthoNormal` unitizes a
    /// non-unit parallel view normal `(0, 0, 2)` to `(0, 0, 1)` so `Evaluate` and
    /// `EvaluatePoint` match `(0, 0, 1)` without skew.
    #[test]
    fn wr28_parallel_non_unit_proj_vec_evaluates_without_skew() {
        let k = Kernel::default();
        let plane_pt = Vec3::new(0.0, 0.0, -1.0);
        let non_unit = Vec3::new(0.0, 0.0, 2.0);

        let mut from_new = ProjectedCurve::new(
            base(),
            Some(plane_pt),
            Some(non_unit),
            None,
            ProjectionType::Parallel,
            OwnsCurve::No,
        )
        .unwrap();
        assert_eq!(from_new.proj_vec(), Vec3::Z);
        assert_eq!(from_new.make_ortho_normal(), Ok(()));
        assert_eq!(from_new.proj_vec(), Vec3::Z);

        let mut from_set = ProjectedCurve::new(
            base(),
            None,
            None,
            None,
            ProjectionType::Unknown,
            OwnsCurve::No,
        )
        .unwrap();
        let res = from_set.set_canonical(
            base(),
            plane_pt,
            non_unit,
            Vec3::UNDEF,
            ProjectionType::Parallel,
            OwnsCurve::No,
        );
        assert_eq!(res, Ok(()));
        assert_eq!(from_set.proj_vec(), Vec3::Z);

        let unit_ref = ProjectedCurve::new(
            base(),
            Some(plane_pt),
            Some(Vec3::Z),
            None,
            ProjectionType::Parallel,
            OwnsCurve::No,
        )
        .unwrap();
        assert!(from_new.approx_eq(&k, &unit_ref).unwrap());
        assert!(from_set.approx_eq(&k, &unit_ref).unwrap());

        for t in [0.0, 0.3, 0.5, 1.0] {
            let p_ref = unit_ref.evaluate_point(&k, t).unwrap();
            let p_new = from_new.evaluate_point(&k, t).unwrap();
            let p_set = from_set.evaluate_point(&k, t).unwrap();
            assert!((p_ref.z + 1.0).abs() < 1e-12);
            assert_eq!(p_new, p_ref);
            assert_eq!(p_set, p_ref);

            let d_ref = unit_ref.evaluate(&k, t, 2, true, false).unwrap();
            let d_new = from_new.evaluate(&k, t, 2, true, false).unwrap();
            let d_set = from_set.evaluate(&k, t, 2, true, false).unwrap();
            assert_eq!(d_new, d_ref);
            assert_eq!(d_set, d_ref);
            for deriv in d_ref.iter().skip(1) {
                assert!(deriv.z.abs() < 1e-12);
            }
        }
    }

    /// WR-28 (fixed in v1.0.1 `3fd5b95`): zero `(0, 0, 0)` and uninitialised `Vec3::UNDEF`
    /// projection vectors fail in `make_ortho_normal` and `set_canonical` with `SM_ERR`.
    #[test]
    fn wr28_zero_and_uninitialized_proj_vec_fail_with_sm_err() {
        let partial_undef = Vec3::new(Vec3::UNDEF.x, 0.0, 2.0);
        for bad_proj in [Vec3::ZERO, Vec3::UNDEF, partial_undef] {
            let mut from_new = ProjectedCurve::new(
                base(),
                Some(Vec3::ZERO),
                Some(bad_proj),
                None,
                ProjectionType::Parallel,
                OwnsCurve::No,
            )
            .unwrap();
            assert_eq!(from_new.proj_vec(), bad_proj);
            let err = from_new.make_ortho_normal();
            assert_eq!(status_of(err), Err(upstream_err(SM_ERR)));
            assert_eq!(from_new.proj_vec(), bad_proj);

            let mut from_set = ProjectedCurve::new(
                base(),
                None,
                None,
                None,
                ProjectionType::Unknown,
                OwnsCurve::No,
            )
            .unwrap();
            let err = from_set.set_canonical(
                base(),
                Vec3::ZERO,
                bad_proj,
                Vec3::ZERO,
                ProjectionType::Parallel,
                OwnsCurve::Yes,
            );
            assert_eq!(status_of(err), Err(upstream_err(SM_ERR)));
            assert_eq!(from_set.proj_vec(), bad_proj);
        }

        let mut omitted = ProjectedCurve::new(
            base(),
            Some(Vec3::ZERO),
            None,
            None,
            ProjectionType::Parallel,
            OwnsCurve::No,
        )
        .unwrap();
        assert_eq!(omitted.proj_vec(), Vec3::UNDEF);
        let err = omitted.make_ortho_normal();
        assert_eq!(status_of(err), Err(upstream_err(SM_ERR)));
    }

    /// WR-28 (fixed in v1.0.1 `3fd5b95`): `ProjectionType::Rotation` orthonormalizes non-unit
    /// non-orthogonal `proj_vec` and `aux_data`, rejects zero or uninitialised `aux_data`
    /// with `SM_ERR`, and rejects parallel `aux_data` with `SM_ERR_INVALID_INPUT` after
    /// setting `aux_data` to `(0, 0, 1)`.
    #[test]
    fn wr28_rotation_orthonormalizes_and_rejects_degenerate_aux_data() {
        let k = Kernel::default();
        let axis_pt = Vec3::new(1.0, -1.0, 0.0);
        let raw_proj = Vec3::new(0.0, 0.0, 2.0);
        let raw_aux = Vec3::new(3.0, 4.0, 7.0);
        let unit_aux = Vec3::new(0.6, 0.8, 0.0);

        let mut rot_new = ProjectedCurve::new(
            base(),
            Some(axis_pt),
            Some(raw_proj),
            Some(raw_aux),
            ProjectionType::Rotation,
            OwnsCurve::No,
        )
        .unwrap();
        assert_eq!(rot_new.proj_vec(), Vec3::Z);
        assert!((rot_new.aux_data() - unit_aux).length() < 1e-15);
        assert!(rot_new.proj_vec().dot(rot_new.aux_data()).abs() < 1e-15);
        assert_eq!(rot_new.make_ortho_normal(), Ok(()));

        let mut rot_set = ProjectedCurve::new(
            base(),
            None,
            None,
            None,
            ProjectionType::Unknown,
            OwnsCurve::No,
        )
        .unwrap();
        let res = rot_set.set_canonical(
            base(),
            axis_pt,
            raw_proj,
            raw_aux,
            ProjectionType::Rotation,
            OwnsCurve::No,
        );
        assert_eq!(res, Ok(()));
        assert_eq!(rot_set.proj_vec(), Vec3::Z);
        assert!((rot_set.aux_data() - unit_aux).length() < 1e-15);

        let rot_ref = ProjectedCurve::new(
            base(),
            Some(axis_pt),
            Some(Vec3::Z),
            Some(unit_aux),
            ProjectionType::Rotation,
            OwnsCurve::No,
        )
        .unwrap();
        assert!(rot_new.approx_eq(&k, &rot_ref).unwrap());
        assert!(rot_set.approx_eq(&k, &rot_ref).unwrap());
        for t in [0.0, 0.4, 1.0] {
            let d_new = rot_new.evaluate(&k, t, 2, true, false).unwrap();
            let d_ref = rot_ref.evaluate(&k, t, 2, true, false).unwrap();
            for (&a, &b) in d_new.iter().zip(&d_ref) {
                assert!((a - b).length() < 1e-14);
            }
        }

        let partial_undef = Vec3::new(Vec3::UNDEF.x, 3.0, 0.0);
        for bad_aux in [Vec3::ZERO, Vec3::UNDEF, partial_undef] {
            let err = rot_set.set_canonical(
                base(),
                axis_pt,
                raw_proj,
                bad_aux,
                ProjectionType::Rotation,
                OwnsCurve::No,
            );
            assert_eq!(status_of(err), Err(upstream_err(SM_ERR)));
            assert_eq!(rot_set.proj_vec(), Vec3::Z);
            assert_eq!(rot_set.aux_data(), bad_aux);
        }

        let mut omitted_aux = ProjectedCurve::new(
            base(),
            Some(axis_pt),
            Some(raw_proj),
            None,
            ProjectionType::Rotation,
            OwnsCurve::No,
        )
        .unwrap();
        assert_eq!(omitted_aux.proj_vec(), Vec3::Z);
        assert_eq!(omitted_aux.aux_data(), Vec3::UNDEF);
        let err = omitted_aux.make_ortho_normal();
        assert_eq!(status_of(err), Err(upstream_err(SM_ERR)));

        for par_aux in [Vec3::new(0.0, 5.0, 0.0), Vec3::new(0.0, -3.0, 0.0)] {
            let err = rot_set.set_canonical(
                base(),
                axis_pt,
                Vec3::new(0.0, 2.0, 0.0),
                par_aux,
                ProjectionType::Rotation,
                OwnsCurve::No,
            );
            assert_eq!(status_of(err), Err(upstream_err(SM_ERR_INVALID_INPUT)));
            assert_eq!(rot_set.proj_vec(), Vec3::Y);
            assert_eq!(rot_set.aux_data(), Vec3::Z);
        }
    }

    fn wr29_line_base() -> Curve {
        Curve::from(
            Line::create_line_segment(3, Vec3::new(0.4, -0.3, 1.2), Vec3::new(1.8, 0.9, 2.6), None)
                .unwrap(),
        )
    }

    fn wr29_bspline_base() -> Curve {
        let cpts = [
            CPoint::from_point(Vec3::new(0.2, -0.5, 1.1)),
            CPoint::from_point(Vec3::new(0.7, 0.8, 1.9)),
            CPoint::from_point(Vec3::new(1.5, -0.2, 2.4)),
            CPoint::from_point(Vec3::new(2.1, 0.6, 2.8)),
        ];
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        Curve::from(BSplineCurve::from_data(3, 3, 7, 3, &cpts, &knots).unwrap())
    }

    fn wr29_general_projections(make_base: fn() -> Curve, owns: OwnsCurve) -> [ProjectedCurve; 3] {
        [
            ProjectedCurve::new(
                make_base(),
                Some(Vec3::new(-0.3, 0.4, -0.5)),
                Some(Vec3::new(1.0, -2.0, 3.0)),
                None,
                ProjectionType::Parallel,
                owns,
            )
            .unwrap(),
            ProjectedCurve::new(
                make_base(),
                Some(Vec3::new(-0.2, 0.3, -0.4)),
                Some(Vec3::new(0.2, -0.3, 1.0)),
                Some(Vec3::new(0.5, -0.4, 9.0)),
                ProjectionType::Perspective,
                owns,
            )
            .unwrap(),
            ProjectedCurve::new(
                make_base(),
                Some(Vec3::new(0.1, -0.2, 0.3)),
                Some(Vec3::new(1.0, 1.0, 2.0)),
                Some(Vec3::new(2.0, -1.0, 0.5)),
                ProjectionType::Rotation,
                owns,
            )
            .unwrap(),
        ]
    }

    fn wr29_axis_aligned_projections(
        make_base: fn() -> Curve,
        owns: OwnsCurve,
    ) -> [ProjectedCurve; 3] {
        let plane_pt = Vec3::new(0.2, -0.4, -0.6);
        [
            ProjectedCurve::new(
                make_base(),
                Some(plane_pt),
                Some(Vec3::Z),
                None,
                ProjectionType::Parallel,
                owns,
            )
            .unwrap(),
            ProjectedCurve::new(
                make_base(),
                Some(plane_pt),
                Some(Vec3::Z),
                Some(Vec3::new(0.5, -0.3, 9.0)),
                ProjectionType::Perspective,
                owns,
            )
            .unwrap(),
            ProjectedCurve::new(
                make_base(),
                Some(plane_pt),
                Some(Vec3::Z),
                Some(Vec3::X),
                ProjectionType::Rotation,
                owns,
            )
            .unwrap(),
        ]
    }

    fn wr29_rigid_placement() -> Axis2Placement {
        let mut a = Axis2Placement::IDENTITY;
        a.rotate_about_axis(0.65, Vec3::new(1.0, 2.0, -1.5));
        a.translate(Vec3::new(3.25, -1.75, 0.85));
        a
    }

    fn wr29_origin_rotation_placement() -> Axis2Placement {
        let mut a = Axis2Placement::IDENTITY;
        a.rotate_about_axis(-0.45, Vec3::new(2.0, -1.0, 1.5));
        a
    }

    /// WR-29: `ProjectedCurve` with `OwnsCurve::Yes` transforms across `Parallel`, `Perspective`
    /// and `Rotation` projections for rigid transforms, isotropic scale + rotation, and
    /// anisotropic scale (both direct `ProjectedCurve::transform` and polymorphic
    /// `Curve::transform`, including nested `ProjectedCurve`).
    #[test]
    fn wr29_owned_projected_curve_transforms_all_projection_types() {
        assert_eq!(SM_ERR, 1001);
        let k_fix = Kernel::default();

        let rigid = wr29_rigid_placement();
        let rot_origin = wr29_origin_rotation_placement();
        let iso_scale = Vec3::new(2.5, 2.5, 2.5);
        let aniso_scale = Vec3::new(2.0, 3.0, 0.5);

        for make_base in [wr29_line_base, wr29_bspline_base] {
            // (a) General 3D rigid rotation + non-zero translation (`scale = None`) and
            // (b) isotropic scale + 3D rotation about the origin.
            for orig in wr29_general_projections(make_base, OwnsCurve::Yes) {
                for (placement, scale) in [(&rigid, None), (&rot_origin, Some(iso_scale))] {
                    let mut pc_fix = orig.clone();
                    pc_fix.transform(&k_fix, placement, scale).unwrap();
                    let mut crv_fix = Curve::from(orig.clone());
                    crv_fix.transform(&k_fix, placement, scale).unwrap();

                    for t in [0.0, 0.35, 0.75, 1.0] {
                        let pre = orig.evaluate(&k_fix, t, 1, true, false).unwrap();
                        let mut exp_p = placement.transform_point(pre[0]);
                        let mut exp_d = placement.transform_vector(pre[1]);
                        if let Some(s) = scale {
                            exp_p = exp_p.multiply(s);
                            exp_d = exp_d.multiply(s);
                        }

                        let post = pc_fix.evaluate(&k_fix, t, 1, true, false).unwrap();
                        let post_pt = pc_fix.evaluate_point(&k_fix, t).unwrap();
                        let post_crv = crv_fix.evaluate(&k_fix, t, 1, true, false).unwrap();
                        assert!((post[0] - exp_p).length() < 1e-12);
                        assert!((post[1] - exp_d).length() < 1e-12);
                        assert!((post_pt - exp_p).length() < 1e-12);
                        assert_eq!(post_crv[0], post[0]);
                        assert_eq!(post_crv[1], post[1]);
                    }
                }
            }

            // (c) Anisotropic scale `(2.0, 3.0, 0.5)` across all three projection types.
            for orig in wr29_axis_aligned_projections(make_base, OwnsCurve::Yes) {
                let mut pc_fix = orig.clone();
                pc_fix
                    .transform(&k_fix, &Axis2Placement::IDENTITY, Some(aniso_scale))
                    .unwrap();
                for t in [0.0, 0.25, 0.6, 1.0] {
                    let pre = orig.evaluate(&k_fix, t, 1, true, false).unwrap();
                    let exp_p = pre[0].multiply(aniso_scale);
                    let exp_d = pre[1].multiply(aniso_scale);
                    let post = pc_fix.evaluate(&k_fix, t, 1, true, false).unwrap();
                    assert!((post[0] - exp_p).length() < 1e-12);
                    assert!((post[1] - exp_d).length() < 1e-12);
                }
            }
        }

        // Nested `ProjectedCurve` (`OwnsCurve::Yes` wrapping `OwnsCurve::Yes`) through `Curve::transform`.
        let inner = ProjectedCurve::new(
            wr29_bspline_base(),
            Some(Vec3::new(0.0, 0.0, -0.5)),
            Some(Vec3::new(0.0, 0.6, 0.8)),
            None,
            ProjectionType::Parallel,
            OwnsCurve::Yes,
        )
        .unwrap();
        let outer = ProjectedCurve::new(
            Curve::from(inner),
            Some(Vec3::new(0.2, -0.1, 0.3)),
            Some(Vec3::new(0.8, 0.0, 0.6)),
            None,
            ProjectionType::Parallel,
            OwnsCurve::Yes,
        )
        .unwrap();

        let mut nested_fix = Curve::from(outer.clone());
        nested_fix.transform(&k_fix, &rigid, None).unwrap();
        for t in [0.0, 0.5, 1.0] {
            let pre = outer.evaluate(&k_fix, t, 1, true, false).unwrap();
            let post = nested_fix.evaluate(&k_fix, t, 1, true, false).unwrap();
            assert!((post[0] - rigid.transform_point(pre[0])).length() < 1e-12);
            assert!((post[1] - rigid.transform_vector(pre[1])).length() < 1e-12);
        }
    }

    /// WR-29: `OwnsCurve::No` still fails with `SM_ERR` (except early identity return),
    /// while `OwnsCurve::Unsure` succeeds.
    #[test]
    fn wr29_borrowed_still_rejected_and_unsure_and_identity_unchanged() {
        let k_fix = Kernel::default();

        let rigid = wr29_rigid_placement();
        let non_unit_scale = Vec3::new(2.0, 1.5, 0.75);
        let unit_scale = Vec3::new(1.0, 1.0, 1.0);

        for orig in wr29_general_projections(wr29_bspline_base, OwnsCurve::No) {
            {
                let k = &k_fix;
                let mut pc = orig.clone();
                let snap = format!("{pc:?}");
                assert_eq!(
                    status_of(pc.transform(k, &rigid, None)),
                    Err(upstream_err(SM_ERR))
                );
                assert_eq!(format!("{pc:?}"), snap);
                assert_eq!(
                    status_of(pc.transform(k, &Axis2Placement::IDENTITY, Some(non_unit_scale))),
                    Err(upstream_err(SM_ERR))
                );
                assert_eq!(format!("{pc:?}"), snap);

                let mut crv = Curve::from(orig.clone());
                assert_eq!(
                    status_of(crv.transform(k, &rigid, None)),
                    Err(upstream_err(SM_ERR))
                );

                // Identity placement with `None` or unit scale returns `Ok(())` early.
                assert_eq!(pc.transform(k, &Axis2Placement::IDENTITY, None), Ok(()));
                assert_eq!(
                    pc.transform(k, &Axis2Placement::IDENTITY, Some(unit_scale)),
                    Ok(())
                );
                assert_eq!(format!("{pc:?}"), snap);
            }
        }

        for orig in wr29_general_projections(wr29_bspline_base, OwnsCurve::Unsure) {
            for scale in [None, Some(non_unit_scale)] {
                let mut pc_fix = orig.clone();
                pc_fix.transform(&k_fix, &rigid, scale).unwrap();
            }
        }
    }

    fn wr29_write_projected_line_db(
        file_type: FileType,
        proj_point: Point3,
        proj_vec: Vec3,
        aux_data: Vec3,
        proj_type: ProjectionType,
        line: &Line,
    ) -> Vec<u8> {
        let mut w = DatabaseWriter::open_for_write(file_type).with_round_trip_doubles(true);
        w.reals(&[proj_point.x, proj_point.y, proj_point.z]);
        w.reals(&[proj_vec.x, proj_vec.y, proj_vec.z]);
        w.reals(&[aux_data.x, aux_data.y, aux_data.z]);
        if file_type == FileType::Ascii {
            w.out_u64(proj_type as u64).out_str("\n");
            w.out_str(" ProjectedCurve->ProjectedCurve \n");
        } else {
            w.write_longs(&[proj_type as u64]);
        }
        w.write_type(Line::TYPE, Some(3));
        line.write_to_db(&mut w, 36).unwrap();
        w.into_bytes()
    }

    /// WR-29: `ProjectedCurve::read_from_db` sets `OwnsCurve::Yes`, so deserialized projected
    /// curves transform cleanly.
    #[test]
    fn wr29_read_from_db_projected_curve_transforms() {
        let k_fix = Kernel::default();

        let line = Line::create_line_segment(
            3,
            Vec3::new(0.25, -0.5, 1.5),
            Vec3::new(1.75, 0.75, 2.75),
            None,
        )
        .unwrap();
        let proj_point = Vec3::new(0.1, -0.2, -0.5);
        // Exact IEEE-754 unit normal: 0.6^2 + 0.8^2 == 1.0 (`read_from_db` does not unitize).
        let proj_vec = Vec3::new(0.0, 0.6, 0.8);
        let eye_point = Vec3::new(0.5, -0.4, 9.0);
        let rigid = wr29_rigid_placement();

        for file_type in [FileType::Binary, FileType::Ascii] {
            let bytes = wr29_write_projected_line_db(
                file_type,
                proj_point,
                proj_vec,
                eye_point,
                ProjectionType::Perspective,
                &line,
            );

            let mut db = DatabaseReader::new();
            db.open_for_read(bytes.clone(), file_type);
            let crv_orig =
                Curve::read_from_db(&k_fix, PROJECTED_CURVE_TYPE, &mut db, 3, 36).unwrap();
            let CurveKind::Projected(pc_inner) = crv_orig.kind() else {
                panic!("expected CurveKind::Projected");
            };
            assert_eq!(pc_inner.owns_curve(), OwnsCurve::Yes);
            assert_eq!(pc_inner.proj_type(), ProjectionType::Perspective);

            let mut db_direct = DatabaseReader::new();
            db_direct.open_for_read(bytes, file_type);
            let mut pc_direct = ProjectedCurve::read_from_db(&k_fix, &mut db_direct, 36).unwrap();
            assert_eq!(pc_direct.owns_curve(), OwnsCurve::Yes);

            let mut crv_fix = crv_orig.clone();
            crv_fix.transform(&k_fix, &rigid, None).unwrap();
            pc_direct.transform(&k_fix, &rigid, None).unwrap();

            for t in [0.0, 0.4, 1.0] {
                let pre = crv_orig.evaluate(&k_fix, t, 1, true, false).unwrap();
                let post_crv = crv_fix.evaluate(&k_fix, t, 1, true, false).unwrap();
                let post_pc = pc_direct.evaluate(&k_fix, t, 1, true, false).unwrap();
                let exp_p = rigid.transform_point(pre[0]);
                let exp_d = rigid.transform_vector(pre[1]);
                assert!((post_crv[0] - exp_p).length() < 1e-12);
                assert!((post_crv[1] - exp_d).length() < 1e-12);
                assert_eq!(post_crv[0], post_pc[0]);
                assert_eq!(post_crv[1], post_pc[1]);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
