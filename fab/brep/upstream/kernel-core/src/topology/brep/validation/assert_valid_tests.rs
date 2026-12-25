
    use super::*;
    use crate::curve::curve::Curve;
    use crate::geom::assert_array::labels::BREP_TYPE;
    use crate::geom::extent1d::Extent1d;
    use crate::geom::vector3d::Vec3;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::BSplineCurve;

    /// An edge use end without vertex makes the tolerance update an `SM_ERR` that says
    /// so.
    #[test]
    fn an_edge_use_end_without_vertex_is_a_typed_failure() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::ZERO,
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        let e = b.edge_list()[0];
        let eu = b.edge(e).unwrap().edgeuses[0];
        let vu = crate::topology::edgeuse::p1::vertexuse(&b, eu)
            .unwrap()
            .unwrap();
        b.vertexuse_mut(vu).unwrap().vertex = None;
        let err = validate_and_update_tolerances(&mut k, &mut b, true, None, 0).unwrap_err();
        assert_eq!(err.upstream_status(), Some(crate::error::SM_ERR), "{err:?}");
        assert_eq!(
            err.operation(),
            "topology::brep::validation::validate_and_update_tolerances"
        );
        assert_eq!(
            err.topology_failure(),
            Some(&crate::error::topology::TopologyFailure::VertexuseWithoutVertex)
        );
    }

    /// A `SmBrep::AssertValid` check (`assert_valid`) whose list holds the failed report
    /// of `SmBrep` test `index` (list 0) with owner type `owner`.
    fn check(assert_valid: bool, index: u64, owner: Option<&'static str>) -> BrepCheck {
        let mut reports = AssertArray::new();
        reports.add_unique_delete_duplicate(
            AssertReport::new(ReportSpec {
                test_index: index,
                test_class: BREP_TYPE,
                owner_type_string: owner,
                ..ReportSpec::default()
            })
            .unwrap(),
        );
        BrepCheck {
            pointers: PointerCheck::Passed,
            pointer_reports: AssertArray::new(),
            assert_valid: Some(assert_valid),
            reports,
        }
    }

    /// A report naming no owner type has no owner tag (#2013).
    #[test]
    fn line_omits_an_absent_owner_type() {
        let line = "SmBrep::Test #19 Region Connectivity: Regions found by topology \
                    traversal should be the same as the Brep's region list";
        assert_eq!(check(false, 19, None).lines(), [line]);
        let tagged = format!("{line} [owner SmBrep]");
        assert_eq!(check(false, 19, Some("SmBrep")).lines(), [tagged]);
    }

    /// The warning (test 21) stays listed and reachable but is not a failure line.
    #[test]
    fn warning_is_not_a_failure() {
        let c = check(true, 21, Some("SmBrep"));
        assert!(c.is_valid());
        assert_eq!(c.failure_count(), 0);
        assert_eq!(c.failures().count(), 0);
        let warnings: Vec<u64> = c.warnings().map(|r| r.test_index).collect();
        assert_eq!(warnings, [21]);
        assert_eq!(c.reports.len(), 1);
    }

    /// `AssertValid` returning `false` with only a warning listed still gives a line, so
    /// `is_valid` never contradicts it; a failure gives its own line instead.
    #[test]
    fn failed_assert_valid_with_only_a_warning_is_invalid() {
        let c = check(false, 21, Some("SmBrep"));
        assert_eq!(c.lines(), ["SmBrep::AssertValid failed without a report"]);
        assert!(!c.is_valid());
        let lines = check(false, 22, Some("SmBrep")).lines();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("SmBrep::Test #22 "), "{lines:?}");
    }

    /// A 10 mm box in a kernel of its own, with the check's memos and shortcuts on or off.
    fn checked_box(memoize: bool) -> (Kernel, Brep) {
        let mut k = Kernel {
            memoize_curve_caches: memoize,
            ..Kernel::default()
        };
        let b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::ZERO,
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        (k, b)
    }

    /// `check_brep` of `b`, with how many `ValidatePointers` passes `AssertValid` ran.
    fn check_counting(k: &mut Kernel, b: &mut Brep) -> (BrepCheck, usize) {
        check_brep_counted(k, b, CheckLevel::Level2, ValidityScope::Body).unwrap()
    }

    /// The whole check, as the reports and statuses print.
    fn printed(check: &BrepCheck) -> String {
        format!("{check:?}")
    }

    /// The second `ValidatePointers` (in `AssertValid`) is skipped after a first pass that
    /// reported nothing and wrote nothing, and the check says what it said with it.
    #[test]
    fn a_pointer_pass_that_writes_nothing_is_not_run_again() {
        let (mut k, mut b) = checked_box(true);
        // (a first check may store what the body lacks, such as its gaps)
        check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        let (skipped, passes) = check_counting(&mut k, &mut b);
        assert_eq!(passes, 0, "the second pointer pass ran");
        assert!(skipped.is_valid(), "{:?}", skipped.lines());

        let (mut k, mut b) = checked_box(false);
        check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        let (full, passes) = check_counting(&mut k, &mut b);
        assert_eq!(passes, 1, "without the shortcut the second pass runs");
        assert_eq!(printed(&skipped), printed(&full));
    }

    /// A check leaves a body it has checked before as it was (#21105): the gaps it stores
    /// are stored already, the tolerance pass takes `bValidateOnly` as its argument instead
    /// of setting and restoring it on the body, and no curve is repaired. Compared by
    /// value, not by write stamps: the vertex/face gap refresh clears the caches of the
    /// vertex's other uses on the face and stores only its own (`CalcVertexFaceGap`), so a
    /// later read of a sibling computes its gap again and stores the same value.
    #[test]
    fn a_repeated_check_leaves_the_body_as_it_was() {
        for memoize in [true, false] {
            let (mut k, mut b) = checked_box(memoize);
            check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
            let before = format!("{b:?}");
            let check = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
            assert!(check.is_valid(), "{:?}", check.lines());
            assert!(
                format!("{b:?}") == before,
                "a repeated check changed the body (memoize {memoize})"
            );
        }
    }

    /// What attaching a UV trim writes, entity by entity: each edge use's own trim slot and
    /// drop record, and the edge and vertex tolerances an attached trim raises. Not the gaps
    /// ([`written_fields`]): #21105 keeps a check's stored gaps as derived values.
    fn trims_and_tolerances(b: &Brep) -> Vec<String> {
        let mut out = Vec::new();
        for &e in b.edge_list() {
            let edge = b.edge(e).unwrap();
            out.push(format!("{e:?} {:x}", edge.tolerance.to_bits()));
            for &eu in &edge.edgeuses {
                let u = b.edgeuse(eu).unwrap();
                out.push(format!(
                    "{eu:?} {:?} {:?}",
                    u.uv_trim_curve, u.drop_curve_fail
                ));
            }
        }
        for &v in b.vertex_list() {
            let tolerance = b.vertex(v).unwrap().tolerance;
            out.push(format!("{v:?} {:x}", tolerance.to_bits()));
        }
        out
    }

    /// #21105 step 1: a check never creates a UV trim on the body it was given. A body whose
    /// faces lack trims keeps its trims and tolerances through `check_brep` at levels 2 and 0
    /// and through `assert_valid` with the walk, and a second check reports what the first
    /// did (invariant 11 of `docs/validity-and-tolerances.md`).
    #[test]
    fn a_check_of_faces_without_trims_leaves_their_trims_and_tolerances() {
        for level in [CheckLevel::Level2, CheckLevel::Level0] {
            let (mut k, mut b) = box_and_cylinder(true);
            let lacking = b
                .face_list()
                .iter()
                .filter(|&&f| {
                    !crate::topology::trimming_tools::face_uv_curves_present(&b, f).unwrap()
                })
                .count();
            assert!(lacking > 0, "the united body already has every trim");
            let before = trims_and_tolerances(&b);
            let first = check_brep(&mut k, &mut b, level).unwrap();
            assert!(first.is_valid(), "{level:?}: {:?}", first.lines());
            assert_eq!(
                trims_and_tolerances(&b),
                before,
                "{level:?}: the check wrote trims or tolerances on the body"
            );
            let second = check_brep(&mut k, &mut b, level).unwrap();
            assert_eq!(printed(&second), printed(&first), "{level:?}");
            assert_eq!(trims_and_tolerances(&b), before, "{level:?}: second check");
        }
        let (mut k, mut b) = box_and_cylinder(true);
        let before = trims_and_tolerances(&b);
        let naming = b.naming();
        let recorded = b.geometry_owner_keys().clone();
        let keys =
            |e: EntityRef| crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e);
        assert!(assert_valid(&mut k, &mut b, None, 2, true, &keys).unwrap());
        assert_eq!(
            trims_and_tolerances(&b),
            before,
            "AssertValid with the walk wrote trims or tolerances on the body"
        );
        // a level past 4 is refused before any copy is made
        let err = assert_valid(&mut k, &mut b, None, 5, true, &keys).unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
    }

    /// Replaces the curve of the box's first edge by a cubic B-spline along the same line
    /// whose second control point lies 0.001 of the edge behind its start: `ValidatePointers` takes the
    /// polygon for a reversal and straightens it, a write to the body.
    fn bend_first_edge(k: &Kernel, b: &mut Brep) -> crate::topology::EdgeId {
        use crate::nurbs::b_spline_curve::p1::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };
        let e = b.edge_list()[0];
        let ivl = b.edge(e).unwrap().interval;
        // (a copy of a curve has no owner: read it from the edge's own curve)
        let owner = b.edge(e).unwrap().curve.as_ref().unwrap().owner();
        let old = b.edge(e).unwrap().curve.clone().unwrap();
        let start = old.evaluate_point(k, ivl.min()).unwrap();
        let end = old.evaluate_point(k, ivl.max()).unwrap();
        let along = end - start;
        let control = [
            start,
            start - along * 0.001,
            start + along * 0.3,
            start + along * 0.7,
            end,
        ];
        let curve = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 3,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[4, 1, 4],
            knots: &[ivl.min(), 0.5 * (ivl.min() + ivl.max()), ivl.max()],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let mut bent = Curve::from(curve);
        bent.set_owner(owner, None);
        b.edge_mut(e).unwrap().curve = Some(bent);
        e
    }

    /// The second polygon point of edge `e`'s B-spline curve.
    fn second_control_point(b: &Brep, e: crate::topology::EdgeId) -> crate::math::Point3 {
        let crate::curve::curve::CurveKind::BSpline(base) =
            b.edge(e).unwrap().curve.as_ref().unwrap().kind()
        else {
            panic!("the bent edge is a B-spline");
        };
        base.gw_nurb().unwrap().cpts()[1].to_euclid()
    }

    /// A reversed curve end is reported, not repaired (#21105 step 2): the check leaves the
    /// edge curve as it is and says so in one warning (test 147, which does not fail the
    /// check), the same with and without the memoized pass. The bent curve doubles back
    /// along its line, so its speed vanishes inside it: the check now sees that too
    /// (`SmBSplineCurve` test 12), where upstream straightened the end first and then
    /// checked the straightened curve. The explicit fix path
    /// (`ValidateGeometry(bFixTolerances = TRUE)`) still straightens the end, and the
    /// body it leaves checks valid with no warning.
    #[test]
    fn a_reversed_end_is_reported_not_repaired() {
        let (mut k, mut b) = checked_box(true);
        let e = bend_first_edge(&k, &mut b);
        let bent = second_control_point(&b, e);
        let (reported, _) = check_counting(&mut k, &mut b);
        assert_eq!(
            second_control_point(&b, e),
            bent,
            "the check repaired the reversed end"
        );
        let warnings: Vec<_> = reported.warnings().map(|r| r.test_index).collect();
        assert_eq!(warnings, [147], "{reported:?}");
        let failures: Vec<_> = reported
            .failures()
            .map(|r| (r.reporting_type, r.test_index))
            .collect();
        assert_eq!(
            failures,
            [(crate::geom::assert_array::labels::B_SPLINE_CURVE_TYPE, 12)],
            "{:?}",
            reported.lines()
        );

        let (mut k, mut full_b) = checked_box(false);
        let e = bend_first_edge(&k, &mut full_b);
        let (full, _) = check_counting(&mut k, &mut full_b);
        assert_eq!(printed(&reported), printed(&full));
        assert_eq!(second_control_point(&full_b, e), bent);

        let naming = b.naming();
        let recorded = b.geometry_owner_keys().clone();
        let keys =
            |e: EntityRef| crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e);
        super::super::validate_geometry(&k, &mut b, e, true, &keys).unwrap();
        assert_ne!(
            second_control_point(&b, e),
            bent,
            "the fix path left the end reversed"
        );
        let (fixed, _) = check_counting(&mut k, &mut b);
        assert!(fixed.is_valid(), "{:?}", fixed.lines());
        assert_eq!(fixed.warnings().count(), 0, "{:?}", fixed.lines());
    }

    /// A face without UV trims is checked on a copy standing for the body, which the first
    /// pass shares between faces. A second pass would make its own copy from the same body
    /// and check the same faces the same way, so the copy leaves the pass whole (#21131);
    /// the check says what the full check says.
    #[test]
    fn a_face_checked_on_a_standing_copy_leaves_the_pass_whole() {
        let strip = |b: &mut Brep| {
            let f = b.face_list()[0];
            for l in crate::topology::face::p2::loops(b, f, false, None).unwrap() {
                let lu = b.loop_(l).unwrap().loopuse.unwrap();
                for eu in crate::topology::loopuse::edgeuses(b, lu, None, None).unwrap() {
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
                }
            }
        };
        let (mut k, mut b) = checked_box(true);
        check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        strip(&mut b);
        assert!(
            !crate::topology::trimming_tools::face_uv_curves_present(&b, b.face_list()[0]).unwrap()
        );
        assert!(
            pass_whole(&k, &b),
            "a face checked on the standing copy left the pass not whole"
        );
        let (standing, _) = check_counting(&mut k, &mut b);
        assert!(standing.assert_valid.is_some(), "{:?}", standing.lines());

        let (mut k, mut b) = checked_box(false);
        check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        strip(&mut b);
        let (full, _) = check_counting(&mut k, &mut b);
        assert_eq!(printed(&standing), printed(&full));
    }

    /// Whether the first pointer pass of `b`'s check (on a copy, so `b` is left as it is)
    /// checks every face to the end (`faces_whole`).
    fn pass_whole(k: &Kernel, b: &Brep) -> bool {
        let naming = b.naming();
        let recorded = b.geometry_owner_keys().clone();
        let keys =
            |e: EntityRef| crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e);
        let mut copy = b.clone_standing_for_self().unwrap();
        let mut whole = true;
        let mut reports = AssertArray::new();
        let _ = validate_pointers_traced(
            k,
            &mut copy,
            Some(&mut reports),
            2,
            false,
            &keys,
            &mut whole,
            false,
            &BTreeSet::new(),
        );
        whole
    }

    /// A 10 mm cube united with a cylinder of radius 4 standing on its x = 10 face: a
    /// boolean result whose new faces have no UV trim curves yet.
    fn box_and_cylinder(memoize: bool) -> (Kernel, Brep) {
        let mut k = Kernel {
            memoize_curve_caches: memoize,
            ..Kernel::default()
        };
        let bx = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::ZERO,
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let cyl = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            crate::math::Point3::new(10.0, 5.0, 0.0),
            4.0,
            10.0,
        )
        .unwrap();
        let b = crate::boolean::api_brep::boolean_union(&mut k, bx, cyl).unwrap();
        (k, b)
    }

    /// The fields a check may write, entity by entity: edge use trims and gaps, edge and
    /// vertex tolerances, vertex use gaps and UV points.
    fn written_fields(b: &Brep) -> Vec<String> {
        let mut out = Vec::new();
        for &e in b.edge_list() {
            let edge = b.edge(e).unwrap();
            out.push(format!(
                "{e:?} {:x} {:?}",
                edge.tolerance.to_bits(),
                edge.interval
            ));
            for &eu in &edge.edgeuses {
                let u = b.edgeuse(eu).unwrap();
                out.push(format!(
                    "{eu:?} {:?} {:?} {:?} {:?}",
                    u.uv_trim_curve, u.max_edge_face_gap, u.edge_ccw_edge_gap, u.drop_curve_fail
                ));
                if let Some(vu) = u.vertexuse {
                    let v = b.vertexuse(vu).unwrap();
                    out.push(format!(
                        "{vu:?} {:?} {:?} {:?}",
                        v.vertex_edge_gap, v.vertex_face_gap, v.uv_point
                    ));
                }
            }
        }
        for &v in b.vertex_list() {
            out.push(format!(
                "{v:?} {:x}",
                b.vertex(v).unwrap().tolerance.to_bits()
            ));
        }
        out
    }

    /// #21131: the first check of a body whose faces have no UV trims yet checks those faces
    /// on a copy standing for the body and writes nothing to the body in its first pointer
    /// pass, so the second pass is skipped. The check, and the body after it, are those of the
    /// full check.
    #[test]
    fn a_first_check_on_faces_without_trims_runs_one_pointer_pass() {
        let (mut k, mut b) = box_and_cylinder(true);
        assert!(
            b.face_list()
                .iter()
                .any(|&f| !crate::topology::trimming_tools::face_uv_curves_present(&b, f).unwrap()),
            "the united body already has every trim"
        );
        let (once, passes) = check_counting(&mut k, &mut b);
        assert!(once.is_valid(), "{:?}", once.lines());
        assert_eq!(
            passes, 0,
            "the second pointer pass ran after a first pass that wrote nothing"
        );

        let (mut k, mut full_b) = box_and_cylinder(false);
        let (full, passes) = check_counting(&mut k, &mut full_b);
        assert_eq!(passes, 1, "without the shortcut the second pass runs");
        assert_eq!(printed(&once), printed(&full));
        assert_eq!(written_fields(&b), written_fields(&full_b));
    }

    /// The UV trims `b` lacks, counted as the builds that give a copy of it its missing
    /// trims ([`create_missing_uv_trim_curves`](crate::topology::brep::p2::create_missing_uv_trim_curves)).
    fn missing_builds(k: &Kernel, b: &Brep) -> u64 {
        let mut copy = b.clone_standing_for_self().unwrap();
        let before = k.work_counters.uv_trim_builds();
        crate::topology::brep::p2::create_missing_uv_trim_curves(k, &mut copy).unwrap();
        k.work_counters.uv_trim_builds() - before
    }

    /// #21131: a check of a body whose faces lack UV trims builds each missing trim once,
    /// on its copy: `check_brep` at levels 2 and 0, with the memoized pointer pass and
    /// without it (where the second pointer pass runs), and `assert_valid` with the walk.
    #[test]
    fn a_check_builds_each_missing_trim_once() {
        for memoize in [true, false] {
            for level in [CheckLevel::Level2, CheckLevel::Level0] {
                let (mut k, mut b) = box_and_cylinder(memoize);
                let missing = missing_builds(&k, &b);
                assert!(missing > 0, "the united body already has every trim");
                let before = k.work_counters.uv_trim_builds();
                let check = check_brep(&mut k, &mut b, level).unwrap();
                assert!(check.is_valid(), "{level:?}: {:?}", check.lines());
                assert_eq!(
                    k.work_counters.uv_trim_builds() - before,
                    missing,
                    "{level:?}, memoize {memoize}: trims built by one check"
                );
            }
            let (mut k, mut b) = box_and_cylinder(memoize);
            let missing = missing_builds(&k, &b);
            let naming = b.naming();
            let recorded = b.geometry_owner_keys().clone();
            let keys = |e: EntityRef| {
                crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e)
            };
            let before = k.work_counters.uv_trim_builds();
            assert!(assert_valid(&mut k, &mut b, None, 2, true, &keys).unwrap());
            assert_eq!(
                k.work_counters.uv_trim_builds() - before,
                missing,
                "memoize {memoize}: trims built by AssertValid with the walk"
            );
        }
    }

    /// #21131: a repeated check of a body the memo found clean builds fewer trims than the
    /// first: the faces it skips are not given trims before it runs.
    #[test]
    fn a_repeated_check_builds_fewer_trims_than_the_first() {
        let (mut k, mut b) = box_and_cylinder(true);
        let mut builds = Vec::new();
        for _ in 0..2 {
            let before = k.work_counters.uv_trim_builds();
            assert!(check_brep(&mut k, &mut b, CheckLevel::Level2)
                .unwrap()
                .is_valid());
            builds.push(k.work_counters.uv_trim_builds() - before);
        }
        assert!(builds[1] < builds[0], "builds per check: {builds:?}");
    }

    /// #21131: the trims a check builds before its passes leave the tolerances its tests
    /// judge as they are. A box's edge moved 1e-3 off its face, whose trims are dropped, is
    /// still reported (`ValidateGeometry`, Brep test 61): attaching the face's trims would
    /// otherwise raise that edge's tolerance past the gap before the pointer pass reads it.
    #[test]
    fn a_check_of_a_face_without_trims_reports_an_edge_off_it() {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let (mut k, mut b) = checked_box(true);
        assert!(check_brep(&mut k, &mut b, CheckLevel::Level2)
            .unwrap()
            .is_valid());
        let f = b.face_list()[0];
        let mut first = None;
        for l in crate::topology::face::p2::loops(&b, f, false, None).unwrap() {
            let lu = b.loop_(l).unwrap().loopuse.unwrap();
            for eu in crate::topology::loopuse::edgeuses(&b, lu, None, None).unwrap() {
                b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
                if first.is_none() {
                    first = crate::topology::edgeuse::p1::edge(&b, eu).unwrap();
                }
            }
        }
        let e = first.unwrap();
        let interval = b.edge(e).unwrap().interval;
        let old = b.edge(e).unwrap().curve.clone().unwrap();
        let start = old.evaluate_point(&k, interval.min()).unwrap();
        let end = old.evaluate_point(&k, interval.max()).unwrap();
        let along = end - start;
        let axis = if along.x.abs() < 0.5 * along.length() {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let across = along.cross(axis);
        let off = across * (1e-3 / across.length());
        let control = [start + off, end + off];
        let line = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[2, 2],
            knots: &[interval.min(), interval.max()],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let mut moved = Curve::from(line);
        moved.set_owner(old.owner(), None);
        b.edge_mut(e).unwrap().curve = Some(moved);
        for level in [CheckLevel::Level2, CheckLevel::Level0] {
            let c = check_brep(&mut k, &mut b, level).unwrap();
            assert!(
                c.lines().iter().any(|l| l.contains("Test #61")),
                "{level:?}: {:?}",
                c.lines()
            );
        }
    }

    /// #21131: a check of a body whose faces lack their trims reports a corner moved 1e-3
    /// off its edges (`ValidateGeometry`, Brep test 61), as main does. Checking a face reads
    /// its surface cache, whose trims grow the corner's tolerance over the gap they find; the
    /// check builds those trims before its passes, so its pointer pass checks those faces on a
    /// copy of its own, as it checks a face without trims, and the corner keeps its tolerance.
    /// `assert_valid`, whose only pointer pass is `AssertValid`'s own, reports it too.
    #[test]
    fn a_check_of_faces_without_trims_reports_a_corner_off_its_edges() {
        let (mut k, mut b) = checked_box(true);
        assert!(check_brep(&mut k, &mut b, CheckLevel::Level2)
            .unwrap()
            .is_valid());
        for f in b.face_list().to_vec() {
            for l in crate::topology::face::p2::loops(&b, f, false, None).unwrap() {
                let lu = b.loop_(l).unwrap().loopuse.unwrap();
                for eu in crate::topology::loopuse::edgeuses(&b, lu, None, None).unwrap() {
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
                }
            }
        }
        let v = b.vertex_list()[0];
        let point = b.vertex(v).unwrap().point;
        b.vertex_mut(v).unwrap().point = point + Vec3::new(1.0, 1.0, 1.0) * (1e-3 / 3f64.sqrt());
        for level in [CheckLevel::Level2, CheckLevel::Level0] {
            let c = check_brep(&mut k, &mut b, level).unwrap();
            assert!(
                c.lines().iter().any(|l| l.contains("Test #61")),
                "{level:?}: {:?}",
                c.lines()
            );
        }
        let naming = b.naming();
        let recorded = b.geometry_owner_keys().clone();
        let keys =
            |e: EntityRef| crate::topology::owner_identity_of(naming, recorded.get(&e).copied(), e);
        let mut reports = AssertArray::new();
        assert!(!assert_valid(&mut k, &mut b, Some(&mut reports), 2, true, &keys).unwrap());
        let lines: Vec<String> = reports.reports().iter().map(report_line).collect();
        assert!(
            lines.iter().any(|l| l.contains("Test #61")),
            "assert_valid: {lines:?}"
        );
    }

    /// #18212: the two edges of face 9 of the `blend.feature_executive` case
    /// `single_face_fillet1019_6` (its base body) that start at the same vertex: e21, a
    /// line along -y, and e24, a cubic B-spline. e24 leaves the vertex with a hook (its
    /// tangent turns back within its first two spans, 1e-5 long), then runs off at about
    /// 38 degrees to the line. The hook makes every piece of e24 that holds its start
    /// half closed, so the coincidence check splits e24 toward the vertex again and
    /// again (`split_in_three`).
    const E24_POINTS: [[f64; 3]; 49] = [
        [-23.583494549520516, -18.522825108202344, 20.76275230723294],
        [-23.58349459143391, -18.52282395378618, 20.762751828162166],
        [-23.583494595634157, -18.5228233855534, 20.762751780152975],
        [-23.583494490683165, -18.52282618259411, 20.762752979743382],
        [-23.583494480323253, -18.522826458695306, 20.76275309815723],
        [-23.583494475854078, -18.522826775110488, 20.76275314923958],
        [-23.583494459603386, -18.52282701089772, 20.762753334984925],
        [-23.57975849664189, -18.577033463388723, 20.80545537693825],
        [-23.576299150809056, -18.59481795336009, 20.840961491732475],
        [-23.570566298018644, -18.641506058425936, 20.891588722963668],
        [-23.54654350148155, -18.837146673962945, 21.103735749857037],
        [-23.50653855063268, -19.044679767419034, 21.327508136798212],
        [-23.455165778582174, -19.239079127244253, 21.53590303455785],
        [-23.40349431437229, -19.434608766052875, 21.745509584317777],
        [-23.335658662649085, -19.63623910179359, 21.96038290867134],
        [-23.256275701436827, -19.828640610325692, 22.164139357777195],
        [-23.074565734169486, -20.269053405258784, 22.630543950552934],
        [-22.819172928322157, -20.701735998971227, 23.082036679774845],
        [-22.487751803872957, -21.10604782090713, 23.495808567678164],
        [-22.340142761229725, -21.286121076842413, 23.6800951678386],
        [-22.184240193141484, -21.453672645044414, 23.849943504779972],
        [-22.005844048743693, -21.621357645936385, 24.017970032779992],
        [-21.887249900768204, -21.7328312423876, 24.1296706695438],
        [-21.767080516242284, -21.836521080702738, 24.232709389564906],
        [-21.63461668383053, -21.940843293861924, 24.335365007227068],
        [-21.50189328039518, -22.04536993281161, 24.438221784883392],
        [-21.3695751656428, -22.14064516919224, 24.53098268154603],
        [-21.22296483491195, -22.236366133425825, 24.62298129408234],
        [-21.07615235958569, -22.3322190765963, 24.715106753220912],
        [-20.932020914683036, -22.41755908610193, 24.795953912783766],
        [-20.771654379641078, -22.502666145431935, 24.875125579042553],
        [-20.61121003287725, -22.58781449970435, 24.95433566032149],
        [-20.455930010450004, -22.661498076158615, 25.021442324367364],
        [-20.282825292484432, -22.733707553710197, 25.085375223486487],
        [-20.168212803509658, -22.78151738839882, 25.127705142517772],
        [-20.056935280731047, -22.823934953036566, 25.164421683625797],
        [-19.937305755801546, -22.86516127680678, 25.19910297484565],
        [-19.81778136440151, -22.906351369814335, 25.233753787247217],
        [-19.702341267930038, -22.942088438398383, 25.262790246539474],
        [-19.57848521208208, -22.976010541556747, 25.28910281100417],
        [-19.454798265032633, -23.009886328642242, 25.315379449198392],
        [-19.33589327912489, -23.038354204575455, 25.336152176336377],
        [-19.208765003590884, -23.06433026986784, 25.353476642490936],
        [-19.081869599573096, -23.090258752624514, 25.37076937396897],
        [-18.960376411451612, -23.11093009443519, 25.382777570192548],
        [-18.83112589494237, -23.128431954946468, 25.390636145229386],
        [-18.72734100533557, -23.142485505447727, 25.3969463818512],
        [-18.627420157321055, -23.1532564794986, 25.399999883347043],
        [-18.522831575897523, -23.161612169449725, 25.399999999996652],
    ];
    /// e24's knots: its breakpoints, the ends four times and the others three times
    /// (a C0 piecewise cubic).
    const E24_BREAKS: [f64; 17] = [
        1.3321546162e-5,
        2.2457257262e-5,
        2.335906065e-5,
        0.207344008492958,
        1.076095040715497,
        1.949897175135157,
        3.950056337993551,
        4.840891464011217,
        5.433100634861487,
        6.026470275991541,
        6.620658048186671,
        7.215134127251169,
        7.608736241961278,
        8.001992448923703,
        8.394711717387553,
        8.78671160905571,
        9.101477588963798,
    ];
    const E21_POINTS: [[f64; 3]; 2] = [
        [-23.583494648739176, -18.522825582433015, 20.762751173157692],
        [-23.58349464873918, -23.58349464873912, 20.76275117315766],
    ];
    const E21_KNOTS: [f64; 4] = [
        0.6216137551118551,
        0.6216137551118551,
        0.6548401635662747,
        0.6548401635662747,
    ];
    const E21_POINT: [f64; 3] = [-23.583494648739105, 76.15431973709104, 20.762751173158243];
    const E21_VECTOR: [f64; 3] = [-7.464240906760062e-16, -1.0, -5.8314382084062985e-15];
    const E21_DOMAIN: [f64; 2] = [0.6216137551118551, 0.6548401635662747];
    const E21_SCALE: f64 = 152.3086394741821;

    /// e21 (the line) and e24 (the B-spline) with their edge intervals.
    fn issue_18212_edges() -> ((Curve, Extent1d), (Curve, Extent1d)) {
        use crate::curve::line::Line;
        use crate::nurbs::math::{CPoint, NOW};
        let cpoint = |p: &[f64; 3]| CPoint {
            x: p[0],
            y: p[1],
            z: p[2],
            w: NOW,
        };
        let e24_points: Vec<CPoint> = E24_POINTS.iter().map(cpoint).collect();
        let last = E24_BREAKS.len() - 1;
        let e24_knots: Vec<f64> = E24_BREAKS
            .iter()
            .enumerate()
            .flat_map(|(i, &u)| std::iter::repeat_n(u, if i == 0 || i == last { 4 } else { 3 }))
            .collect();
        assert_eq!(e24_knots.len(), 53);
        let e24 = BSplineCurve::from_data(3, 48, 52, 3, &e24_points, &e24_knots).unwrap();
        let e24_interval = Extent1d::from_min_max(E24_BREAKS[0], E24_BREAKS[last]);
        let e21_points: Vec<CPoint> = E21_POINTS.iter().map(cpoint).collect();
        let e21_base = BSplineCurve::from_data(3, 1, 3, 1, &e21_points, &E21_KNOTS).unwrap();
        let [x, y, z] = E21_POINT;
        let [vx, vy, vz] = E21_VECTOR;
        let e21 = Line::from_parts(
            e21_base,
            Vec3::new(x, y, z),
            Vec3::new(vx, vy, vz),
            Extent1d::from_min_max(E21_DOMAIN[0], E21_DOMAIN[1]),
            E21_SCALE,
            false,
        );
        let e21_interval = Extent1d::from_min_max(E21_DOMAIN[0], E21_DOMAIN[1]);
        (
            (Curve::from(e21), e21_interval),
            (Curve::from(e24), e24_interval),
        )
    }

    /// #18212: test 34 does not report e21 and e24, which only share a vertex, as
    /// partially coincident at any tolerance. Before, it did at every tolerance whose
    /// split put a piece of e24 inside the stretch next to the vertex where the two
    /// run within the tolerance of each other (1.4e-3, 1.4897e-3, 2.5e-3, 4e-3 and
    /// 1e-2 among the issue's), and not at the tolerances between.
    #[test]
    fn face34_edges_that_only_share_a_vertex_are_not_partially_coincident() {
        let k = Kernel::default();
        let ((c21, i21), (c24, i24)) = issue_18212_edges();
        let issue = [
            1e-4, 5e-4, 1e-3, 1.3e-3, 1.4e-3, 1.4897e-3, 2e-3, 2.5e-3, 2.889e-3, 4e-3, 1e-2,
        ];
        // and 200 tolerances spaced evenly in log from 1e-5 to 2e-2
        let sweep = (0..200).map(|i| 1e-5 * det::powf(2000.0_f64, f64::from(i) / 199.0));
        for t in issue.into_iter().chain(sweep) {
            let found = face::partially_coincident(&k, &c21, &i21, &c24, &i24, t).unwrap();
            assert!(!found, "tol {t:e}");
            let found = face::partially_coincident(&k, &c24, &i24, &c21, &i21, t).unwrap();
            assert!(!found, "tol {t:e}, e24 first");
        }
    }

    /// #18212, the counter-cases: edges that really share a stretch stay partially
    /// coincident, from the shared vertex on (the first half of e21 against e21) and
    /// through the hook's splits (e24 over [1, 3] against e24, all of e24 against
    /// itself).
    #[test]
    fn face34_edges_that_share_a_stretch_stay_partially_coincident() {
        let k = Kernel::default();
        let ((c21, i21), (c24, i24)) = issue_18212_edges();
        let half = Extent1d::from_min_max(i21.min(), 0.5 * (i21.min() + i21.max()));
        let middle = Extent1d::from_min_max(1.0, 3.0);
        for t in [1e-5, 1.4e-3, 2.889e-3, 4e-3, 1e-2] {
            let found = face::partially_coincident(&k, &c21, &half, &c21, &i21, t).unwrap();
            assert!(found, "tol {t:e}, half of e21");
            let found = face::partially_coincident(&k, &c24, &middle, &c24, &i24, t).unwrap();
            assert!(found, "tol {t:e}, e24 over [1, 3]");
            let found = face::partially_coincident(&k, &c24, &i24, &c24, &i24, t).unwrap();
            assert!(found, "tol {t:e}, all of e24");
        }
    }

    /// The edge of a key the check gives an edge, an edge use, a trim or an edge's curve is read
    /// back through the encoders' own keys, so a change to the keying fails here.
    #[test]
    fn edge_of_report_key_reads_back_every_key_the_check_gives_an_edge() {
        use crate::topology::brep::validation::{
            edge_of_report_key, EDGE_CURVE_SPACE, UV_TRIM_SPACE,
        };
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::ZERO,
            1.0,
            1.0,
            1.0,
        )
        .unwrap();
        crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
        let key_of = |object| object_info(&b, object).unwrap().0;
        let mut trims = 0;
        for &e in b.edge_list() {
            assert_eq!(
                edge_of_report_key(&b, key_of(Object::Topology(EntityRef::Edge(e)))),
                Some(e)
            );
            assert_eq!(
                edge_of_report_key(&b, geometry_key(EDGE_CURVE_SPACE, e.index())),
                Some(e)
            );
            for &eu in &b.edge(e).unwrap().edgeuses {
                let of_use = key_of(Object::Topology(EntityRef::Edgeuse(eu)));
                assert_eq!(edge_of_report_key(&b, of_use), Some(e));
                assert_eq!(edge_of_report_key(&b, uv_trim_reporter(eu)), Some(e));
                if let Ok((trim, ..)) = object_info(&b, Object::Trim(eu)) {
                    trims += 1;
                    assert_eq!(edge_of_report_key(&b, trim), Some(e));
                    assert_eq!(trim.0 >> 32, UV_TRIM_SPACE);
                }
            }
        }
        assert!(trims > 0);

        let e = b.edge_list()[0];
        let edge_key = key_of(Object::Topology(EntityRef::Edge(e)));
        let face = b.face_list()[0];
        let vertex = b.vertex_list()[0];
        let other_keys = [
            key_of(Object::Topology(EntityRef::Face(face))),
            key_of(Object::Topology(EntityRef::Vertex(vertex))),
            key_of(Object::Topology(EntityRef::Brep(BrepId::from_index(0)))),
            key_of(Object::Surface(face)),
            ObjectKey(edge_key.0 | (1 << 48)),
            geometry_key(EDGE_CURVE_SPACE, u32::MAX),
            ObjectKey(edge_key.0 | u64::from(u32::MAX)),
        ];
        for key in other_keys {
            assert_eq!(edge_of_report_key(&b, key), None, "{key:?}");
        }
    }

    /// Step 6 validation fast paths (planar Test 12, planar vertexuse Test 5, lazy `edge_ends`,
    /// borrowed UV-trim length, `FaceSurfaceCache`, skip `is_tangent_sector`, certified polyline
    /// loop orientation, indexed face37/face38) must match `check_brep_full` (`memoize_curve_caches = false`)
    /// bit-for-bit on valid bodies, tangent edges, multi-hole faces, and invalid bodies alike.
    #[test]
    fn check_brep_fast_paths_match_check_brep_full_parity() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::math::Point3;
        use crate::primitive::api_primitives::{create_box, create_cylinder};

        let mut bodies: Vec<(&str, Brep)> = Vec::new();

        // 1. Valid box with a through-cylinder hole (planar + cylindrical faces, circles + lines).
        {
            let mut k = Kernel::default();
            let a = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
            let c = create_cylinder(&mut k, Point3::new(5.0, 5.0, -1.0), 2.0, 12.0).unwrap();
            bodies.push(("box_minus_cyl", boolean_difference(&mut k, a, c).unwrap()));
        }

        // 2. WR-540 tangent cylinder resting on box face (exercises tangent sectors + WR-668).
        {
            let mut k = Kernel::default();
            let block = create_box(&mut k, Point3::new(20.0, 5.0, 5.0), 15.0, 15.0, 27.5).unwrap();
            let pin = create_cylinder(&mut k, Point3::new(25.0, 12.5, 22.5), 5.0, 25.0).unwrap();
            bodies.push((
                "wr_540_tangent",
                boolean_difference(&mut k, block, pin).unwrap(),
            ));
        }

        // 3. Invalid box: vertex displaced well off its faces (exercises failing Test 12 & tolerances).
        {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
            let v = b.vertex_list()[0];
            let p = b.vertex(v).unwrap().point;
            b.vertex_mut(v).unwrap().point = Point3::new(p.x + 0.5, p.y + 0.5, p.z + 0.5);
            bodies.push(("displaced_vertex_box", b));
        }

        // 4. Small-scale tolerances (< VERTEXUSE_ZONE_TOL_3D = 1e-5) with vertex displaced
        //    between `face_tol` and `0.5 * VERTEXUSE_ZONE_TOL_3D` -> Test 12 must NOT falsely pass.
        {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            b.set_tolerance(1e-7);
            for f in b.face_list().to_vec() {
                b.face_mut(f).unwrap().tolerance = 1e-7;
            }
            for e in b.edge_list().to_vec() {
                b.edge_mut(e).unwrap().tolerance = 1e-7;
            }
            for v in b.vertex_list().to_vec() {
                b.vertex_mut(v).unwrap().tolerance = 1e-7;
            }
            let v = b.vertex_list()[0];
            let p = b.vertex(v).unwrap().point;
            b.vertex_mut(v).unwrap().point = Point3::new(p.x + 3e-6, p.y + 3e-6, p.z + 3e-6);
            bodies.push(("small_tol_displaced_vertex", b));
        }

        // 5. Planar face with shrunk UV domain excluding a corner vertex -> Test 12 parity.
        {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            let f = b.face_list()[0];
            let d = b.face(f).unwrap().uv_domain;
            let shrunk = crate::geom::extent2d::Extent2d::from_bounds(
                d.min().x + 2.0,
                d.min().y + 2.0,
                d.max().x - 2.0,
                d.max().y - 2.0,
            );
            b.face_mut(f).unwrap().uv_domain = shrunk;
            bodies.push(("shrunk_uv_domain_box", b));
        }

        // 6. Box with circular through-hole (exercises Plane + Ellipse gap certification
        //    and degree-2 rational Bezier loop orientation parity).
        {
            let mut k = Kernel::default();
            let block = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 10.0).unwrap();
            let hole = create_cylinder(&mut k, Point3::new(10.0, 10.0, -2.0), 3.0, 14.0).unwrap();
            bodies.push((
                "box_with_cyl_hole",
                boolean_difference(&mut k, block, hole).unwrap(),
            ));
        }

        // 7. Invalid box: edge curve displaced off its planar faces -> must NOT falsely pass
        //    Plane + Line edge-face gap certification.
        {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            let e = b.edge_list()[0];
            let ivl = b.edge(e).unwrap().interval;
            let p0 = b
                .edge(e)
                .unwrap()
                .curve
                .as_ref()
                .unwrap()
                .evaluate_point(&k, ivl.min())
                .unwrap();
            let p1 = b
                .edge(e)
                .unwrap()
                .curve
                .as_ref()
                .unwrap()
                .evaluate_point(&k, ivl.max())
                .unwrap();
            let shift = Vec3::new(0.25, 0.25, 0.25);
            let shifted =
                crate::primitive::api_curves::create_line_segment(p0 + shift, p1 + shift).unwrap();
            b.edge_mut(e).unwrap().interval = shifted.natural_interval();
            b.edge_mut(e).unwrap().curve = Some(Curve::from(shifted));
            bodies.push(("displaced_edge_curve_box", b));
        }

        // 8. Box with a stale bad cached vertex_face_gap on one sibling vertexuse (must
        //    match check_brep_full whether visited before or after its uncached sibling).
        {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            let vu = b.vertexuses().ids().next().unwrap();
            b.vertexuse_mut(vu).unwrap().vertex_face_gap.vertexuse = Some(vu);
            b.vertexuse_mut(vu).unwrap().vertex_face_gap.gap_3d = 1.0;
            bodies.push(("stale_cached_vfg_box", b));
        }

        // 9. Out-of-bounds plane whose `face.uv_domain` is wider than its surface's
        //    `natural_uv_domain`: edge outside the surface's natural domain must NOT be
        //    falsely certified against `face.uv_domain`.
        {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            let f = b.face_list()[0];
            if let Some(surf) = b.face_mut(f).unwrap().surface.as_mut() {
                if let crate::surface::surface::SurfaceKind::Plane(plane) = surf.kind_mut() {
                    let nat = plane.step_uv_domain();
                    let shrunk = crate::geom::extent2d::Extent2d::from_bounds(
                        nat.min().x + 2.0,
                        nat.min().y + 2.0,
                        nat.max().x - 2.0,
                        nat.max().y - 2.0,
                    );
                    *plane.out_of_bounds_enabled_mut() = true;
                    plane.adjust_step_uv_domain(&shrunk).unwrap();
                }
            }
            bodies.push(("oob_plane_shrunk_natural_domain", b));
        }

        // 10. Cylinder closed edge (`start_v == end_v && start_vu != end_vu`) with stale
        //     cached gaps on `start_vu` while `end_vu` is uncached -> `end_vu` must fall
        //     back so sibling overwrite/reset on `start_vu` matches `check_brep_full`.
        {
            let mut k = Kernel::default();
            let mut b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
            crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut b).unwrap();
            let mut seeded = false;
            for &f in &b.face_list().to_vec() {
                let fu = crate::topology::face::p2::upward_faceuse(&b, f)
                    .unwrap()
                    .unwrap();
                for eu in
                    crate::topology::edgeuse::p1::faceuse_edgeuses(&b, fu, false, None).unwrap()
                {
                    let Some(mate) = crate::topology::edgeuse::p1::mate(&b, eu).unwrap() else {
                        continue;
                    };
                    let start_vu = crate::topology::edgeuse::p1::vertexuse(&b, eu)
                        .unwrap()
                        .unwrap();
                    let end_vu = crate::topology::edgeuse::p1::vertexuse(&b, mate)
                        .unwrap()
                        .unwrap();
                    let start_v = crate::topology::vertexuse::vertex(&b, start_vu).unwrap();
                    let end_v = crate::topology::vertexuse::vertex(&b, end_vu).unwrap();
                    if start_v == end_v && start_vu != end_vu {
                        b.vertexuse_mut(start_vu).unwrap().vertex_edge_gap.vertexuse =
                            Some(start_vu);
                        b.vertexuse_mut(start_vu).unwrap().vertex_edge_gap.gap_3d = 1.0;
                        b.vertexuse_mut(start_vu).unwrap().vertex_face_gap.vertexuse =
                            Some(start_vu);
                        b.vertexuse_mut(start_vu).unwrap().vertex_face_gap.gap_3d = 1.0;
                        seeded = true;
                        break;
                    }
                }
                if seeded {
                    break;
                }
            }
            assert!(seeded, "cylinder should have a closed circular edge");
            bodies.push(("closed_edge_stale_start_vu_cyl", b));
        }

        for (label, b) in bodies {
            let mut k_fast = Kernel::default();
            let mut b_fast = b.clone_standing_for_self().unwrap();
            let fast = check_brep_scoped(
                &mut k_fast,
                &mut b_fast,
                CheckLevel::Level2,
                ValidityScope::Body,
            )
            .unwrap();

            let mut k_full = Kernel::default();
            let mut b_full = b.clone_standing_for_self().unwrap();
            let full = check_brep_full(
                &mut k_full,
                &mut b_full,
                CheckLevel::Level2,
                ValidityScope::Body,
            )
            .unwrap();

            assert_eq!(fast.is_valid(), full.is_valid(), "{label} is_valid");
            assert_eq!(fast.lines(), full.lines(), "{label} lines");
            assert_eq!(
                fast.pointer_reports.len(),
                full.pointer_reports.len(),
                "{label} pointer_reports"
            );
            assert_eq!(fast.reports.len(), full.reports.len(), "{label} reports");
        }
    }

    #[test]
    fn valid_planar_box_check_once_leaves_write_stamps_unchanged() {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p2::create_missing_uv_trim_curves;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        create_missing_uv_trim_curves(&k, &mut b).unwrap();
        // Ensure edge/trim NURBs are materialized (as on freshly built boolean bodies).
        for e in b.edge_list().to_vec() {
            if let Some(c) = b.edge_mut(e).unwrap().curve.as_mut() {
                if let crate::curve::curve::CurveKind::Line(l) = c.kind_mut() {
                    l.ensure_nurb_for_assert().unwrap();
                }
            }
        }
        let before = b.write_stamps();
        let naming = b.naming();
        let keys = |e: EntityRef| crate::topology::scheme_owner_identity(naming, e);
        let (check, _, _) = check_once(
            &mut k,
            &mut b,
            CheckLevel::Level2,
            &keys,
            ValidityScope::Body,
            &BTreeSet::new(),
        )
        .unwrap();
        assert!(check.is_valid(), "lines: {:?}", check.lines());
        assert_eq!(
            b.write_stamps(),
            before,
            "Plane gap certification + read-only curve check must keep write_stamps unchanged so check_with_keys_counted skips the second Stars::of"
        );
    }

    #[test]
    fn closed_edge_bad_start_preserves_end_report_parity_with_full_check() {
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_cylinder;
        use crate::topology::edge;

        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0).unwrap();
        // Find a closed circular edge (same start and end vertex) and shorten its interval
        // min so the start endpoint moves past `vertex.tolerance / 2` while the end stays at
        // the vertex. Neither vertexuse carries a cached vertex_edge_gap.
        let closed_e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                let (v0, v1) = edge::start_end_vertices(&b, e).unwrap();
                v0.is_some() && v0 == v1
            })
            .expect("cylinder should have a closed circular edge");
        let ivl = b.edge(closed_e).unwrap().interval;
        b.edge_mut(closed_e).unwrap().interval =
            Extent1d::from_min_max(ivl.min() + 0.05, ivl.max());
        for eu in b.edge(closed_e).unwrap().edgeuses.clone() {
            if let Some(vu) = b.edgeuse(eu).unwrap().vertexuse {
                b.vertexuse_mut(vu).unwrap().vertex_edge_gap.reset();
                b.vertexuse_mut(vu).unwrap().vertex_face_gap.reset();
            }
        }
        let mut b_fast = b.clone_standing_for_self().unwrap();
        let mut b_full = b;
        let fast = check_brep_scoped(&mut k, &mut b_fast, CheckLevel::Level2, ValidityScope::Body)
            .unwrap();
        let full =
            check_brep_full(&mut k, &mut b_full, CheckLevel::Level2, ValidityScope::Body).unwrap();
        assert!(!fast.is_valid());
        assert_eq!(fast.is_valid(), full.is_valid());
        assert_eq!(fast.lines(), full.lines());
        assert_eq!(fast.reports.len(), full.reports.len());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
