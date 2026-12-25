
    use super::seam_faults::{SeamFaults, FAULTS};
    use super::*;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_cylinder;
    use crate::surface::surface::SurfaceKind;

    fn wall_of_a_cylinder(k: &mut Kernel) -> (Brep, FaceId) {
        let b = create_cylinder(k, Point3::ZERO, 5.0, 3.0).unwrap();
        let wall = b
            .faces()
            .ids()
            .find(|&f| {
                b.face(f)
                    .unwrap()
                    .surface
                    .as_ref()
                    .is_some_and(|s| matches!(s.kind(), SurfaceKind::Cone(_)))
            })
            .unwrap();
        (b, wall)
    }

    #[test]
    fn seam_endpoint_overshoot_within_edge_tolerance() {
        use crate::eval::{Curve as RecordCurve, Surface as Record};
        use crate::nurbs::b_spline_curve::p1::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as Net;
        use crate::nurbs::math::{CPoint, NOW};
        let mut k = Kernel::default();
        let (mut b, face) = wall_of_a_cylinder(&mut k);
        let record = Record::PlacedRevolution {
            profile: Box::new(RecordCurve::Spline {
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                points: vec![[5.0, 0.0, 0.0], [6.0, 0.0, 1.5], [5.0, 0.0, 3.0]],
            }),
            origin: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            matrix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            forward: false,
        };
        let surface = crate::surface::face_surface::face_surface(
            &k,
            &record,
            None,
            [[0.0, core::f64::consts::TAU], [0.0, 1.0]],
            &[],
        )
        .unwrap()
        .surface;
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let range = domain.u_interval();
        assert_eq!(range.length(), 4.0);
        let hi = range.max();
        let lo = hi - 0.4;
        let eu = b
            .edgeuses()
            .ids()
            .find(|&eu| eu1::face(&b, eu).unwrap() == Some(face))
            .unwrap();
        let e = eu1::edge(&b, eu).unwrap().unwrap();
        let iso = surface
            .create_iso_parametric_curve(
                &k,
                SurfParamType::V,
                domain.v_interval().min(),
                1e-7,
                None,
                false,
            )
            .unwrap();
        let mut edge = iso.curve;
        let mut ivl = Extent1d::from_min_max(lo, hi);
        edge.trim(&k, &mut ivl, TrimMode::Notify).unwrap();
        let ivl = Extent1d::from_min_max(2.0, 2.01);
        edge.edit_parameterization(&k, &ivl).unwrap();
        b.edge_mut(e).unwrap().curve = Some(edge);
        b.edge_mut(e).unwrap().interval = ivl;
        b.face_mut(face).unwrap().surface = Some(surface);
        // A cubic straight pcurve with a short parameter interval: the geometric
        // sliver is larger than period rounding but smaller than knot snapping.
        let controls = (0..4)
            .map(|i| CPoint::new(lo + (hi + 5e-9 - lo) * f64::from(i) / 3.0, 0.0, 0.0, NOW))
            .collect();
        let mut trim = Curve::from(BSplineCurve::from_nurb(
            Net::new(controls, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap(),
            2,
            false,
        ));
        trim.edit_parameterization(&k, &ivl).unwrap();
        eu1::set_uv_trim_curve(
            &mut b,
            eu,
            eu1::UvTrimCurveArg::New(Box::new(trim)),
            0.0,
            true,
            None,
        )
        .unwrap();
        end_trim_on_seam(&k, &mut b, face, eu).unwrap();
        let trim = get_or_create_uv_trim_curve(&k, &mut b, eu).unwrap();
        assert!(
            imported_trim_shift(&k, &b, face, &trim).unwrap().is_some(),
            "seam edit left a trim crossing the base period"
        );
    }

    #[test]
    fn seam_endpoint_overshoot_with_sentinel_pcurve() {
        use crate::eval::{Curve as RecordCurve, Surface as Record};
        use crate::nurbs::b_spline_curve::p1::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as Net;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        let mut k = Kernel::default();
        let (mut b, face) = wall_of_a_cylinder(&mut k);
        let record = Record::PlacedRevolution {
            profile: Box::new(RecordCurve::Spline {
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                points: vec![[5.0, 0.0, 0.0], [6.0, 0.0, 1.5], [5.0, 0.0, 3.0]],
            }),
            origin: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            matrix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            forward: false,
        };
        let surface = crate::surface::face_surface::face_surface(
            &k,
            &record,
            None,
            [[0.0, core::f64::consts::TAU], [0.0, 1.0]],
            &[],
        )
        .unwrap()
        .surface;
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let range = domain.u_interval();
        assert_eq!(range.length(), 4.0);
        let hi = range.max();
        let lo = hi - 0.405;
        let eu = b
            .edgeuses()
            .ids()
            .find(|&eu| eu1::face(&b, eu).unwrap() == Some(face))
            .unwrap();
        let e = eu1::edge(&b, eu).unwrap().unwrap();
        let iso = surface
            .create_iso_parametric_curve(
                &k,
                SurfParamType::V,
                domain.v_interval().min(),
                1e-7,
                None,
                false,
            )
            .unwrap();
        let mut edge = iso.curve;
        let mut ivl = Extent1d::from_min_max(lo, hi);
        edge.trim(&k, &mut ivl, TrimMode::Notify).unwrap();
        let ivl = Extent1d::from_min_max(2.0, 2.405);
        edge.edit_parameterization(&k, &ivl).unwrap();
        b.edge_mut(e).unwrap().curve = Some(edge);
        b.edge_mut(e).unwrap().interval = ivl;
        b.face_mut(face).unwrap().surface = Some(surface);
        // Greville abscissae reproduce an affine UV line exactly on ten cubic spans.
        let mut knots = vec![0.0; 4];
        knots.extend((1..10).map(|i| f64::from(i) / 10.0));
        knots.extend([1.0; 4]);
        let controls = (0..13)
            .map(|i| {
                let g = (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0;
                CPoint::new(lo + (hi + 4.67e-9 - lo) * g, 0.0, NOZ, NOW)
            })
            .collect();
        let mut trim = Curve::from(BSplineCurve::from_nurb(
            Net::new(controls, 3, knots).unwrap(),
            2,
            false,
        ));
        // Imported pcurve bounds can differ from the edge by a few ulps.
        let trim_start = f64::from_bits(2.0_f64.to_bits() + 6);
        let trim_ivl = Extent1d::from_min_max(trim_start, ivl.max());
        trim.edit_parameterization(&k, &trim_ivl).unwrap();
        b.edge_mut(e).unwrap().tolerance = 5e-3;
        eu1::set_uv_trim_curve(
            &mut b,
            eu,
            eu1::UvTrimCurveArg::New(Box::new(trim)),
            0.0,
            true,
            None,
        )
        .unwrap();
        end_trim_on_seam(&k, &mut b, face, eu).unwrap();
        let trim = get_or_create_uv_trim_curve(&k, &mut b, eu).unwrap();
        assert!(
            imported_trim_shift(&k, &b, face, &trim).unwrap().is_some(),
            "seam edit left a trim crossing the base period"
        );
        // Reject the start-side sliver: the retained trim must still start at the
        // original low u and cover the full edge parameter interval.
        assert!((trim.evaluate_point(&k, ivl.min()).unwrap().x - lo).abs() < 1e-10);
        assert!((trim.evaluate_point(&k, ivl.max()).unwrap().x - hi).abs() < 1e-10);
        assert_eq!(trim.natural_interval(), ivl);
        assert!(on_edge_within(&k, &b, face, eu, &trim, 5e-3).unwrap());
    }

    /// #20575: the retained-seam attempt of the seam completion (the one made when deleting
    /// the marked seam would insert none) hands an error that is not the untranslatable-trim
    /// case to its caller, and the body is as it was. The error is injected after the attempt
    /// has edited the body ([`seam_faults`]); an attempt that turned every error into "leave
    /// the face as imported" would return `Ok(None)` here.
    #[test]
    fn the_retained_seam_attempt_returns_an_error_that_is_not_the_untranslatable_trim() {
        let mut k = Kernel::default();
        let (mut b, wall) = wall_of_a_cylinder(&mut k);
        let before = (b.faces().ids().count(), b.edgeuses().iter().count());
        FAULTS.set(SeamFaults {
            force_redundant: true,
            first_inserts_nothing: true,
            retained_cancelled: true,
        });
        let r = complete_imported_face_seams(&mut k, &mut b, wall);
        FAULTS.set(SeamFaults::default());
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
        assert_eq!(
            (b.faces().ids().count(), b.edgeuses().iter().count()),
            before
        );
        // the seam is still there, used twice by the wall
        let seam_uses = |b: &Brep| {
            b.edges()
                .ids()
                .filter(|&e| {
                    let uses = crate::topology::edge::edgeuses(b, e, None, None).unwrap();
                    uses.len() > 1
                        && uses
                            .iter()
                            .all(|&eu| eu1::face(b, eu).unwrap() == Some(wall))
                })
                .count()
        };
        assert_eq!(seam_uses(&b), 1);
    }

    /// The same face reaches the retained-seam attempt and, with nothing injected into it,
    /// the attempt completes: the seam is kept and the face's pieces come back.
    #[test]
    fn the_retained_seam_attempt_keeps_the_seam_when_it_succeeds() {
        let mut k = Kernel::default();
        let (mut b, wall) = wall_of_a_cylinder(&mut k);
        FAULTS.set(SeamFaults {
            force_redundant: true,
            first_inserts_nothing: true,
            retained_cancelled: false,
        });
        let r = complete_imported_face_seams(&mut k, &mut b, wall);
        FAULTS.set(SeamFaults::default());
        assert_eq!(r.unwrap(), Some(vec![wall]));
    }

    /// #21218: when every internal seam of a single-face doubly-periodic body is marked for
    /// replacement, seam completion must not destroy the face and fail with `face 0 not found`.
    #[test]
    fn complete_imported_face_seams_on_a_torus_with_all_seams_redundant_keeps_the_face() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_torus(&mut k, Point3::ZERO, 10.0, 3.0)
            .unwrap();
        let face = b.face_list()[0];
        FAULTS.set(SeamFaults {
            force_redundant: true,
            first_inserts_nothing: false,
            retained_cancelled: false,
        });
        let r = complete_imported_face_seams(&mut k, &mut b, face);
        FAULTS.set(SeamFaults::default());
        assert_eq!(r.unwrap(), Some(vec![face]));
        assert_eq!(b.face_list(), &[face]);
        assert!(b.face(face).is_ok());
        assert_eq!(b.edge_list().len(), 2);
        assert_eq!(
            crate::topology::face::p4::upward_edgeuses(&b, face, false, None)
                .unwrap()
                .len(),
            4
        );
        for e in b.edge_list().to_vec() {
            assert!(crate::topology::edge::is_manifold(&b, e).unwrap());
        }
    }

    /// #28425: when all internal seams of a doubly-periodic face with a shifted imported UV
    /// domain are replaced (leaving an oblique vertex on the V seam so V splits into two
    /// sub-intervals), seam completion refreshes `face.uv_domain` before rebuilding trims so
    /// every seam edge gets opposite seam sides rather than duplicating one side.
    #[test]
    fn complete_imported_face_seams_with_shifted_uv_domain_assigns_opposite_seam_sides() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_torus(&mut k, Point3::ZERO, 10.0, 3.0)
            .unwrap();
        let face = b.face_list()[0];
        let surface = surface_deref(&b, face).unwrap().clone();
        let natural = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let u_period = natural.u_interval().length();
        // Move the torus's single seam vertex to u = 0.5 (45° on the outer equator) and shift
        // the cached face UV domain to [0.5, 4.5] x [0, 4], reproducing an imported face with
        // an oblique meridian seam.
        let v = b.vertex_list()[0];
        let oblique_pt = surface
            .evaluate_point(&k, Point2::new(natural.u_min() + 0.5, natural.v_min()))
            .unwrap();
        b.vertex_mut(v).unwrap().point = oblique_pt;
        let shifted = Extent2d::from_bounds(
            natural.u_min() + 0.5,
            natural.v_min(),
            natural.u_max() + 0.5,
            natural.v_max(),
        );
        fp2::set_uv_domain(&mut b, face, &shifted).unwrap();

        FAULTS.set(SeamFaults {
            force_redundant: true,
            first_inserts_nothing: false,
            retained_cancelled: false,
        });
        let r = complete_imported_face_seams(&mut k, &mut b, face);
        FAULTS.set(SeamFaults::default());
        assert_eq!(r.unwrap(), Some(vec![face]));
        assert!(fp2::uv_domain(&b, face).unwrap().are_equal(&natural, 1e-6));

        // Every upward seam edge pair on `face` must lie on opposite sides of the seam.
        let eus = crate::topology::face::p4::upward_edgeuses(&b, face, false, None).unwrap();
        assert_eq!(
            eus.len(),
            6,
            "expected 1 U seam + 2 V seam segments (6 uses)"
        );
        for e in b.edge_list().to_vec() {
            let pair: Vec<EdgeuseId> = eus
                .iter()
                .copied()
                .filter(|&eu| eu1::edge(&b, eu).unwrap() == Some(e))
                .collect();
            assert_eq!(
                pair.len(),
                2,
                "edge {e:?} should have 2 upward uses on face"
            );
            let mut mid_uv = |eu: EdgeuseId| {
                let trim = get_or_create_uv_trim_curve(&k, &mut b, eu).unwrap();
                let ivl = trim.natural_interval();
                trim.evaluate_point(&k, ivl.evaluate(0.5)).unwrap()
            };
            let p0 = mid_uv(pair[0]);
            let p1 = mid_uv(pair[1]);
            let sep = (p0.x - p1.x).abs().max((p0.y - p1.y).abs());
            assert!(
                (sep - u_period).abs() < 1e-6,
                "seam edge {e:?} uses lie on the same side: {p0:?} vs {p1:?}"
            );
        }
    }

    #[test]
    fn remove_uv_trim_curves_clears_present_and_noop_when_absent() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let f0 = b.face_list()[0];
        let fu = fp2::upward_faceuse(&b, f0).unwrap().unwrap();
        let eus = eu1::faceuse_edgeuses(&b, fu, false, None).unwrap();
        assert_eq!(eus.len(), 4);

        // Safe no-op when trims are absent.
        remove_uv_trim_curves(&mut b, f0).unwrap();
        for &eu in &eus {
            assert!(eu1::uv_trim_curve(&b, eu).unwrap().0.is_none());
        }

        // Install trims on every edgeuse of `f0`, then remove them.
        for &eu in &eus {
            let _ = get_or_create_uv_trim_curve(&k, &mut b, eu).unwrap();
        }
        assert!(eus
            .iter()
            .all(|&eu| eu1::uv_trim_curve(&b, eu).unwrap().0.is_some()));

        remove_uv_trim_curves(&mut b, f0).unwrap();
        for &eu in &eus {
            assert!(eu1::uv_trim_curve(&b, eu).unwrap().0.is_none());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
