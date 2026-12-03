
    use super::*;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    /// A clamped degree-`p` curve with the radii `xs` as x coordinates over `[a, b]`.
    fn radius_curve(xs: &[f64], p: usize, a: f64, b: f64) -> BSplineCurve {
        let pw = xs.iter().map(|&x| CPoint::new(x, 0.0, 0.0, NOW)).collect();
        let spans = xs.len() - p;
        let mut u = vec![a; p + 1];
        for i in 1..spans {
            u.push(a + (b - a) * i as f64 / spans as f64);
        }
        u.extend(std::iter::repeat_n(b, p + 1));
        BSplineCurve::from_nurb(NurbCurve::new(pw, p, u).expect("curve"), 3, false)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * (1.0 + a.abs().max(b.abs()))
    }

    fn linear(r0: f64, r1: f64) -> FilletLaw {
        FilletLaw::new(FilletLawKind::Linear {
            start_radius: r0,
            end_radius: r1,
        })
    }

    fn bspline(law_curve: BSplineCurve, map: Extent1d) -> FilletLaw {
        let mut law = FilletLaw::new(FilletLawKind::BSpline {
            law_curve,
            extended_law: None,
        });
        law.edge_map = map;
        law
    }

    #[test]
    fn linear_law_values_and_reverse() {
        let mut law = linear(2.0, 0.0);
        assert_eq!(law.edge_map.min(), 0.0);
        assert_eq!(law.edge_map.max(), 1.0);
        assert_eq!(law.edge_arc_length, 0.0);
        let ivl = Extent1d::from_min_max(0.0, 10.0);
        assert_eq!(
            law.evaluate(2.5, &ivl, false).expect("eval"),
            [1.5, -0.2, 0.0]
        );
        assert_eq!(
            law.evaluate(2.5, &ivl, true).expect("eval"),
            [0.5, 0.2, 0.0]
        );
        // a sub-map: only [0.5, 1] of the function maps to the edge
        let mut law = linear(2.0, 0.0);
        law.edge_map = Extent1d::from_min_max(0.5, 1.0);
        assert_eq!(
            law.evaluate(0.0, &ivl, false).expect("eval"),
            [1.0, -0.1, 0.0]
        );
        // a zero-length map means none
        assert!(law.is_linear_law().expect("linear"));
        assert_eq!(law.type_code(), LINEAR_FILLET_LAW_TYPE);
        assert!(law.is_kind_of(FILLET_LAW_TYPE));
        assert!(law.is_kind_of(11001));
        assert!(!law.is_kind_of(BSPLINE_FILLET_LAW_TYPE));
    }

    #[test]
    fn base_law_errors() {
        let mut law = FilletLaw::new(FilletLawKind::Base);
        assert!(law
            .evaluate(0.5, &Extent1d::from_min_max(0.0, 1.0), false)
            .is_err());
        assert_eq!(law.type_string(), "SmFilletLaw_TYPE");
        assert!(law.is_kind_of(FILLET_LAW_TYPE));
        assert!(!law.is_linear_law().expect("linear"));
    }

    #[test]
    fn bspline_law_inside_snap_and_extension() {
        // a degree-1 law from 1 to 3 over [0, 2], mapped onto the edge interval [10, 14]
        let mut law = bspline(
            radius_curve(&[1.0, 3.0], 1, 0.0, 2.0),
            Extent1d::from_min_max(0.0, 2.0),
        );
        assert!(law.is_linear_law().expect("linear"));
        assert_eq!(law.type_code(), BSPLINE_FILLET_LAW_TYPE);
        let ivl = Extent1d::from_min_max(10.0, 14.0);
        let v = law.evaluate(11.0, &ivl, false).expect("eval");
        assert!(
            close(v[0], 1.5) && close(v[1], 0.5) && close(v[2], 0.0),
            "{v:?}"
        );
        let v = law.evaluate(11.0, &ivl, true).expect("eval");
        assert!(close(v[0], 2.5) && close(v[1], -0.5), "{v:?}");
        assert!(law.extended_curve().is_none());
        // just outside: snaps to the end
        let v = law.evaluate(14.0 + 1e-13, &ivl, false).expect("eval");
        assert!(close(v[0], 3.0), "{v:?}");
        assert!(law.extended_curve().is_none());
        // further outside: extends the line (to at least a tenth of the domain)
        let v = law.evaluate(15.0, &ivl, false).expect("eval");
        assert!(close(v[0], 3.5) && close(v[1], 0.5), "{v:?}");
        let ext = law.extended_curve().expect("extended").natural_interval();
        assert!(ext.max() >= 3.0 && ext.min() <= 0.0, "{ext:?}");
        // zero-length interval
        assert!(law
            .evaluate(1.0, &Extent1d::from_min_max(3.0, 3.0), false)
            .is_err());
    }

    #[test]
    fn closed_law_curve_is_continued_as_its_cubic() {
        // smFilletTest.cpp:307's cubic r, 1.2r, 0.8r, r, its control points on the x axis,
        // is G1-closed as a curve in space. Upstream hands back an unextended copy and the
        // evaluation clamps to the end (1.0 at 12); the law is the function x(t), so it is
        // continued as its cubic, the radius the same radii give with a curve that is not
        // closed, its control points' y the Greville abscissae (#2706).
        let closed = radius_curve(&[1.0, 1.2, 0.8, 1.0], 3, 0.0, 10.0);
        let pw = [(1.0, 0.0), (1.2, 1.0 / 3.0), (0.8, 2.0 / 3.0), (1.0, 1.0)]
            .map(|(x, y)| CPoint::new(x, y, 0.0, NOW))
            .to_vec();
        let u = [0.0, 0.0, 0.0, 0.0, 10.0, 10.0, 10.0, 10.0].to_vec();
        let open = BSplineCurve::from_nurb(NurbCurve::new(pw, 3, u).expect("curve"), 3, false);
        let mut law = bspline(closed, Extent1d::from_min_max(0.0, 10.0));
        let mut graded = bspline(open, Extent1d::from_min_max(0.0, 10.0));
        let ivl = Extent1d::from_min_max(0.0, 10.0);
        let v = law.evaluate(5.0, &ivl, false).expect("eval");
        assert!(close(v[0], 1.0), "{v:?}");
        // the cubic at u = 1.2: -0.008 + 0.1728 - 0.6912 + 1.728
        let v = law.evaluate(12.0, &ivl, false).expect("eval");
        assert!(close(v[0], 1.2016), "{v:?}");
        let ext = law.extended_curve().expect("extended").natural_interval();
        assert!(ext.max() >= 12.0, "{ext:?}");
        for t in [-3.0, 5.0, 12.0] {
            let a = law.evaluate(t, &ivl, false).expect("eval");
            let b = graded.evaluate(t, &ivl, false).expect("eval");
            assert!(
                a.iter().zip(b).all(|(&a, b)| close(a, b)),
                "at {t}: {a:?} {b:?}"
            );
        }
    }

    #[test]
    fn single_point_law_curve_is_continued_as_its_constant() {
        // #2706: every control point (3, 0, 0), so the curve is one point and its end
        // derivatives vanish; the law is the constant 3 on and past the curve
        let mut law = bspline(
            radius_curve(&[3.0, 3.0], 1, 0.0, 1.0),
            Extent1d::from_min_max(0.0, 1.0),
        );
        let ivl = Extent1d::from_min_max(0.0, 20.0);
        for t in [-5.0, 0.0, 10.0, 20.0, 25.0] {
            assert_eq!(law.evaluate(t, &ivl, false).expect("eval"), [3.0, 0.0, 0.0]);
        }
        // the cubic of four equal radii 2 (the goldens' bspline_constant_radius_zero_tangent)
        // is the constant 2 with no slope on and past the curve, both ways (to rounding: the
        // start's continuation is 2 + 4e-16), and its continuation is that point over the
        // longer interval
        let mut law = bspline(
            radius_curve(&[2.0; 4], 3, 0.0, 1.0),
            Extent1d::from_min_max(0.0, 1.0),
        );
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        for t in [-0.5, 0.0, 0.5, 1.0, 1.5] {
            for reverse in [false, true] {
                let v = law.evaluate(t, &ivl, reverse).expect("eval");
                assert!(
                    close(v[0], 2.0) && close(v[1], 0.0) && close(v[2], 0.0),
                    "at {t}: {v:?}"
                );
            }
        }
        let ext = law.extended_curve().expect("continued");
        let nurb = ext.gw_nurb().expect("nurb");
        assert!(nurb
            .cpts()
            .iter()
            .all(|p| close(p.x, 2.0) && p.y == 0.0 && p.z == 0.0));
    }

    #[test]
    fn a_continued_radius_that_overflows_is_refused() {
        // r from 1 to 1e308 over the edge: continued as its line, 1 + (1e308 - 1) u
        // overflows past u = 1.8, so at the station 2 (law parameter 2) the radius is
        // infinite: refused, naming the station
        let mut law = bspline(
            radius_curve(&[1.0, 1e308], 1, 0.0, 1.0),
            Extent1d::from_min_max(0.0, 1.0),
        );
        let ivl = Extent1d::from_min_max(0.0, 10.0);
        assert!(law.evaluate(5.0, &ivl, false).is_ok());
        match law.evaluate(20.0, &ivl, false) {
            Err(SolidError::RoundRefused {
                refusal: RoundRefusal::LawRadiusUnusable { at, radius },
                ..
            }) => {
                assert!(close(at, 2.0), "{at}");
                assert!(!radius.is_finite(), "{radius}");
            }
            other => panic!("{other:?}"),
        }
        // reversed, the station -1 of the edge is the law's 2
        assert!(matches!(
            law.evaluate(-10.0, &ivl, true),
            Err(SolidError::RoundRefused {
                refusal: RoundRefusal::LawRadiusUnusable { .. },
                ..
            })
        ));
    }

    #[test]
    fn the_fillet_radius_keeps_the_refusal_of_a_law_narrowed_to_its_setback() {
        // The law 1 to 1e308 on the edge [0, 10], its interval narrowed to [0, 5] by a
        // corner whose setback is at 5: the edge's end, 10, is the law's parameter 2, past
        // its curve, where the continued radius overflows. The refusal naming the station
        // stays.
        let mut law = bspline(
            radius_curve(&[1.0, 1e308], 1, 0.0, 1.0),
            Extent1d::from_min_max(0.0, 1.0),
        );
        let narrowed = Extent1d::from_min_max(0.0, 5.0);
        assert!(close(
            law.fillet_radius(0.0, &narrowed, false).expect("r"),
            1.0
        ));
        match law.fillet_radius(10.0, &narrowed, false) {
            Err(SolidError::RoundRefused {
                refusal: RoundRefusal::LawRadiusUnusable { at, .. },
                ..
            }) => assert!(close(at, 2.0), "{at}"),
            other => panic!("{other:?}"),
        }
        // any other failed evaluation is its error, never its status number as a radius
        // (#21908): a base law has no value
        let mut base = FilletLaw::new(FilletLawKind::Base);
        let failed = base.fillet_radius(0.0, &narrowed, false);
        assert!(
            matches!(
                failed.as_ref().map_err(SolidError::blend_failure),
                Err(Some(BlendFailure::LawHasNoValue))
            ),
            "{failed:?}"
        );
    }

    #[test]
    fn a_continued_radius_below_zero_is_passed_on() {
        // r from 1 to 0.1 over the edge, continued as its line 1 - 0.9 u: zero at u = 1.11
        // and -0.08 at the station 1.2. The solver traces the round's run-on there, which
        // the end faces trim away, so the value is the line's, not a refusal.
        let mut law = bspline(
            radius_curve(&[1.0, 0.1], 1, 0.0, 1.0),
            Extent1d::from_min_max(0.0, 1.0),
        );
        let ivl = Extent1d::from_min_max(0.0, 10.0);
        let v = law.evaluate(12.0, &ivl, false).expect("eval");
        assert!(
            close(v[0], -0.08) && close(v[1], -0.09) && v[2] == 0.0,
            "{v:?}"
        );
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct H(u32);
    impl ClassObject for H {
        fn class_kind(&self) -> crate::intersect::point_class::ClassObjectKind {
            crate::intersect::point_class::ClassObjectKind::Other
        }
    }
    impl SolutionObject for H {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Other
        }
    }

    #[test]
    fn error_text_is_snprintf_into_the_tblock_buffer() {
        assert_eq!(tblock_text(None), "(null)");
        assert_eq!(tblock_text(Some(&"x".repeat(2000))).len(), 1023);
        // 'é' is two bytes: byte 1023 falls inside the 512th one.
        assert_eq!(tblock_text(Some(&"é".repeat(600))).len(), 1022);
    }

    #[test]
    fn note_errors_follow_the_overloads() {
        let mut e = ErrorInfo::<H>::new(Some(H(9)));
        e.note_error(FilletErrorType::BadInt, None);
        assert_eq!((e.code, e.comment.as_str()), (5, "<no comment>\n"));
        e.note_edge_error(
            None,
            FilStatus::Failure,
            FilletErrorType::BadMerge,
            Some("ignored"),
        );
        assert_eq!((e.code, e.edge), (5, None));
        e.note_merge_error(
            FilletErrorType::EdgeProblem,
            FilStatus::Failure,
            Some(H(1)),
            Some(H(2)),
            None,
            Some(H(3)),
            None,
        );
        e.note_merge_error(
            FilletErrorType::EdgeProblem,
            FilStatus::Failure,
            Some(H(1)),
            Some(H(2)),
            None,
            Some(H(3)),
            Some("again"),
        );
        assert_eq!(e.edges, vec![None]);
        assert_eq!(e.surfaces, vec![Some(H(3))]);
        assert_eq!(e.comment, "again");
        let objects = ExecutiveObjects {
            executive: H(9),
            pseudo_brep: H(10),
            edge_attribute: H(11),
        };
        let x = FilletExecutive::new(Some(H(1)), objects);
        assert!(x.intersector.ignore_tangency && !x.initialized);
        assert_eq!(
            (x.error.executive, x.pseudo_brep),
            (Some(H(9)), Some(H(10)))
        );
    }

    #[test]
    fn vertex_error_note_retains_all_fields_and_keeps_a_null_comment() {
        let mut e = ErrorInfo::<H>::new(Some(H(9)));
        let first = Point3::new(1.0, 2.0, 3.0);
        e.note_vertex_error(
            Some(H(4)),
            Some(first),
            FilStatus::Failure,
            FilletErrorType::CornerUnsupported,
            Some("Corner case not implemented"),
        );
        assert_eq!(e.vertex, Some(H(4)));
        assert_eq!(e.location, Some(first));
        assert_eq!((e.status, e.code), (2, 9));
        assert_eq!(e.comment, "Corner case not implemented");
        // The port keeps its existing codes 0..=8 (pinned 0..=7 plus `NoRoom` = 8)
        // and gives the new code 9.
        assert_eq!(FilletErrorType::CornerUnsupported as i32, 9);
        assert_eq!(FilletErrorType::NoRoom as i32, 8);
        // No edge field is touched by the vertex overload.
        assert_eq!((e.edge, e.edges.len(), e.surfaces.len()), (None, 0, 0));

        // A null comment keeps the old text (the fork's `if (cComment != NULL)`), but
        // every other field is replaced.
        let second = Point3::new(-1.0, 0.5, 7.0);
        e.note_vertex_error(
            Some(H(5)),
            Some(second),
            FilStatus::Processed,
            FilletErrorType::BadTrim,
            None,
        );
        assert_eq!(e.vertex, Some(H(5)));
        assert_eq!(e.location, Some(second));
        assert_eq!((e.status, e.code), (1, 6));
        assert_eq!(e.comment, "Corner case not implemented");

        // A null vertex records nothing, as the pinned overload returns early.
        e.note_vertex_error(
            None,
            Some(first),
            FilStatus::Failure,
            FilletErrorType::BadMerge,
            Some("ignored"),
        );
        assert_eq!(e.vertex, Some(H(5)));
        assert_eq!(e.location, Some(second));
        assert_eq!((e.status, e.code), (1, 6));
        assert_eq!(e.comment, "Corner case not implemented");
    }

    #[test]
    fn create_corners_notes_an_unsupported_vertex() {
        use crate::blend::fillet_executive::p3::VertexEntry;

        let point = Point3::new(4.0, 5.0, 6.0);
        let k = Kernel::default();
        let mut executive = corner_creation_executive();
        executive.filleted_vertices = vec![Some(H(3))];
        executive
            .vertex_corner_map
            .insert(Some(H(3)), VertexEntry::SolverEdgeuses(vec![H(20)]));
        let mut info = ErrorInfo::new(None);
        info.code = 99;
        executive
            .create_fillet_corners_recording_vertex_errors(
                &k,
                |_, _, vertex, _| {
                    assert_eq!(vertex, Some(H(3)));
                    Ok(CornerCreation::Unsupported {
                        location: Some(point),
                        cause: None,
                    })
                },
                Some(&mut info),
            )
            .unwrap();
        // The optional out-parameter copy follows upstream `operator=`, which does
        // not copy the location, comment or entity name.
        assert_eq!(
            (info.code, info.vertex, info.location),
            (9, Some(H(3)), None)
        );
        assert_eq!(info.comment, "<no comment>\n");
        assert_eq!(info.status, 2);
        assert_eq!(executive.error.status, 2);
        assert_eq!(executive.error.location, Some(point));
        assert_eq!(executive.error.comment, "Corner case not implemented");
        // Diagnostics only: the pending entry and the corner list are unchanged.
        assert!(executive.corners.is_empty());
        assert_eq!(
            executive.vertex_corner_map.get(&Some(H(3))),
            Some(&VertexEntry::SolverEdgeuses(vec![H(20)]))
        );
    }

    #[test]
    fn an_unsupported_corner_keeps_the_error_of_its_failed_classification() {
        use crate::blend::fillet_executive::p3::VertexEntry;

        let k = Kernel::default();
        let mut executive = corner_creation_executive();
        executive.filleted_vertices = vec![Some(H(3))];
        executive
            .vertex_corner_map
            .insert(Some(H(3)), VertexEntry::SolverEdgeuses(vec![H(20)]));
        let classification =
            SolidError::invalid_input("corner_creation_test", "classification failure");
        let mut info = ErrorInfo::new(None);
        executive
            .create_fillet_corners_recording_vertex_errors(
                &k,
                |_, _, _, _| {
                    Ok(CornerCreation::Unsupported {
                        location: None,
                        cause: Some(classification.clone()),
                    })
                },
                Some(&mut info),
            )
            .unwrap();
        // The corner stays unsupported, noted with the same code and status as before.
        assert!(executive.corners.is_empty());
        assert_eq!(
            (executive.error.code, executive.error.status),
            (
                FilletErrorType::CornerUnsupported as i32,
                FilStatus::Failure as i32
            )
        );
        assert_eq!(
            executive.error.unsupported_corner_cause(),
            Some(&classification)
        );
        assert_eq!(info.unsupported_corner_cause(), Some(&classification));
        // Another vertex's note is not that classification's.
        executive.error.note_vertex_error(
            Some(H(4)),
            None,
            FilStatus::Failure,
            FilletErrorType::CornerUnsupported,
            None,
        );
        assert_eq!(executive.error.unsupported_corner_cause(), None);
    }

    /// #19803: every note of the error record clears the classification's error, so a
    /// later note under the same code (a corner's own refusal, a setback not built) never
    /// reads as caused by it.
    #[test]
    fn a_later_note_of_any_kind_is_not_the_classifications() {
        let classification =
            SolidError::invalid_input("corner_creation_test", "classification failure");
        let unsupported = FilletErrorType::CornerUnsupported;
        let notes: [fn(&mut ErrorInfo<H>, FilletErrorType); 6] = [
            |e, code| e.note_error(code, None),
            |e, code| e.note_edge_error(Some(H(1)), FilStatus::Failure, code, None),
            |e, code| {
                e.note_merge_error(code, FilStatus::Failure, None, None, None, None, None);
            },
            |e, code| {
                e.note_corner_error(
                    code,
                    FilletCornerType::Unknown,
                    FilStatus::Failure,
                    None,
                    Some(H(2)),
                    [None, None],
                    [None, None],
                    None,
                );
            },
            |e, code| {
                e.note_fillet_edge_error(
                    code,
                    FilStatus::Failure,
                    FilletEdgeType::Unknown,
                    None,
                    None,
                    None,
                );
            },
            |e, code| {
                e.note_intersection_error(
                    code,
                    FilStatus::Failure,
                    None,
                    &[],
                    &[],
                    &[],
                    Point3::ZERO,
                    None,
                );
            },
        ];
        for (i, note) in notes.iter().enumerate() {
            let mut e = ErrorInfo::<H>::new(None);
            e.note_vertex_error(
                Some(H(3)),
                None,
                FilStatus::Failure,
                unsupported,
                Some("Corner case not implemented"),
            );
            e.corner_cause = Some(classification.clone());
            assert_eq!(e.unsupported_corner_cause(), Some(&classification));
            note(&mut e, unsupported);
            assert_eq!(e.code, unsupported as i32, "note {i}");
            assert_eq!(e.unsupported_corner_cause(), None, "note {i}");
        }
    }

    /// #19803: an unsupported corner at a null vertex notes nothing, as before, and leaves
    /// the earlier vertex's note and its cause alone.
    #[test]
    fn an_unsupported_corner_at_a_null_vertex_leaves_the_earlier_note() {
        use crate::blend::fillet_executive::p3::VertexEntry;

        let k = Kernel::default();
        let mut executive = corner_creation_executive();
        executive.filleted_vertices = vec![Some(H(3)), None];
        for vertex in [Some(H(3)), None] {
            executive
                .vertex_corner_map
                .insert(vertex, VertexEntry::SolverEdgeuses(vec![H(20)]));
        }
        let first = SolidError::invalid_input("corner_creation_test", "first classification");
        let second = SolidError::invalid_input("corner_creation_test", "second classification");
        executive
            .create_fillet_corners_recording_vertex_errors(
                &k,
                |_, _, vertex, _| {
                    Ok(CornerCreation::Unsupported {
                        location: None,
                        cause: Some(if vertex.is_some() {
                            first.clone()
                        } else {
                            second.clone()
                        }),
                    })
                },
                None,
            )
            .unwrap();
        assert_eq!(executive.error.vertex, Some(H(3)));
        assert_eq!(
            executive.error.code,
            FilletErrorType::CornerUnsupported as i32
        );
        assert_eq!(executive.error.unsupported_corner_cause(), Some(&first));
    }

    #[test]
    fn create_corners_original_factory_shape_still_notes_without_a_location() {
        use crate::blend::fillet_executive::p3::VertexEntry;

        let k = Kernel::default();
        let mut executive = corner_creation_executive();
        executive.filleted_vertices = vec![Some(H(3))];
        executive
            .vertex_corner_map
            .insert(Some(H(3)), VertexEntry::SolverEdgeuses(vec![H(20)]));
        executive
            .create_fillet_corners(&k, |_, _, _, _| Ok(None), None)
            .unwrap();
        assert_eq!(
            (
                executive.error.code,
                executive.error.vertex,
                executive.error.location
            ),
            (9, Some(H(3)), None)
        );
        // The `None` error-info argument still leaves the executive's own record
        // readable, with the fork's status and comment.
        assert_eq!(executive.error.status, 2);
        assert_eq!(executive.error.comment, "Corner case not implemented");
    }

    fn corner_creation_executive() -> FilletExecutive<H> {
        FilletExecutive::new(
            Some(H(1)),
            ExecutiveObjects {
                executive: H(9),
                pseudo_brep: H(10),
                edge_attribute: H(11),
            },
        )
    }

    #[test]
    fn create_corners_preserves_order_pending_and_final_error_assignment() {
        use crate::blend::fillet_executive::p3::VertexEntry;

        let k = Kernel::default();
        let mut executive = corner_creation_executive();
        executive.filleted_vertices = vec![Some(H(3)), Some(H(2)), Some(H(4))];
        for &vertex in &executive.filleted_vertices {
            executive
                .vertex_corner_map
                .insert(vertex, VertexEntry::SolverEdgeuses(vec![H(20), H(21)]));
        }
        executive.error.code = 17;
        let mut info = ErrorInfo::new(None);
        let mut seen = Vec::new();
        executive
            .create_fillet_corners(
                &k,
                |_, live, vertex, edgeuses| {
                    seen.push(vertex);
                    assert_eq!(edgeuses, &[H(20), H(21)]);
                    assert_eq!(live.corners.len(), usize::from(seen.len() > 1));
                    Ok(match vertex {
                        Some(H(3)) => Some(H(30)),
                        Some(H(4)) => Some(H(40)),
                        _ => None,
                    })
                },
                Some(&mut info),
            )
            .unwrap();
        assert_eq!(seen, executive.filleted_vertices);
        assert_eq!(executive.corners, vec![H(30), H(40)]);
        assert_eq!(
            executive.vertex_corner_map.get(&Some(H(2))),
            Some(&VertexEntry::SolverEdgeuses(vec![H(20), H(21)]))
        );
        assert_eq!(
            executive.vertex_corner_map.get(&Some(H(3))),
            Some(&VertexEntry::Corner(H(30)))
        );
        // H(2), which no corner type handles, is noted as unsupported (WR-513) and the
        // final assignment copies that note's code and vertex.
        assert_eq!(
            (info.code, info.vertex),
            (FilletErrorType::CornerUnsupported as i32, Some(H(2)))
        );
    }

    #[test]
    fn create_corners_failure_keeps_completed_prefix_and_error_output() {
        use crate::blend::fillet_executive::p3::VertexEntry;

        let k = Kernel::default();
        let mut executive = corner_creation_executive();
        executive.filleted_vertices = vec![Some(H(2)), Some(H(3)), Some(H(4))];
        for &vertex in &executive.filleted_vertices {
            executive
                .vertex_corner_map
                .insert(vertex, VertexEntry::SolverEdgeuses(vec![H(20)]));
        }
        executive.error.code = 17;
        let mut info = ErrorInfo::new(None);
        info.code = 99;
        let mut seen = Vec::new();
        let failure = SolidError::invalid_input("corner_creation_test", "factory failure");
        let result = executive.create_fillet_corners(
            &k,
            |_, _, vertex, _| {
                seen.push(vertex);
                if seen.len() == 2 {
                    Err(failure.clone())
                } else {
                    Ok(Some(H(30)))
                }
            },
            Some(&mut info),
        );
        assert_eq!(result.unwrap_err(), failure);
        assert_eq!(seen, vec![Some(H(2)), Some(H(3))]);
        assert_eq!(executive.corners, vec![H(30)]);
        assert_eq!(
            executive.vertex_corner_map.get(&Some(H(2))),
            Some(&VertexEntry::Corner(H(30)))
        );
        assert_eq!(
            executive.vertex_corner_map.get(&Some(H(3))),
            Some(&VertexEntry::SolverEdgeuses(vec![H(20)]))
        );
        assert_eq!(info.code, 99);
    }

    #[test]
    fn create_corners_missing_completed_and_null_context_guards() {
        use crate::blend::fillet_executive::p3::VertexEntry;

        let k = Kernel::default();
        let mut executive = corner_creation_executive();
        executive.filleted_vertices.push(Some(H(2)));
        let result = executive.create_fillet_corners(&k, |_, _, _, _| unreachable!(), None);
        // #13790: a typed blend failure with the status of the bare `Upstream` it replaced
        let error = result.unwrap_err();
        assert_eq!(
            error.blend_failure(),
            Some(&BlendFailure::Defect {
                why: NO_CORNER_ENTRY
            })
        );
        assert!(error.is_defect(), "{error:?}");
        assert_eq!(error.sm_status(), Some(1006));
        assert_eq!(error.upstream_status(), Some(1006));
        executive
            .vertex_corner_map
            .insert(Some(H(2)), VertexEntry::Corner(H(30)));
        let result = executive.create_fillet_corners(&k, |_, _, _, _| unreachable!(), None);
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));

        // Rust-only lifecycle guard: never pass null vertices to the native factory.
        executive.filleted_vertices = vec![None];
        executive
            .vertex_corner_map
            .insert(None, VertexEntry::SolverEdgeuses(vec![H(20)]));
        let result = executive.create_fillet_corners(
            &k,
            |_, _, vertex, _| {
                assert!(vertex.is_none());
                Err(SolidError::invalid_input(
                    "corner_creation_test",
                    "null vertex",
                ))
            },
            None,
        );
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
        assert!(executive.corners.is_empty());
        assert!(matches!(
            executive.vertex_corner_map.get(&None),
            Some(VertexEntry::SolverEdgeuses(_))
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
