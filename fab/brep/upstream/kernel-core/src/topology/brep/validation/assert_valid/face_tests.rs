
    use super::super::{
        edge, AssertArray, CheckLevel, FaceSurfaceCache, NamingScheme, NetGapCache, Rep,
    };
    use super::*;
    use crate::curve::line::Line;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_primitives::{create_cone, create_sphere};

    fn oracle_partially_coincident(
        k: &Kernel,
        c1: &Curve,
        i1: &Extent1d,
        c2: &Curve,
        i2: &Extent1d,
        t: f64,
    ) -> bool {
        let Some(found) = crate::error::ignored(
            c1.global_coincidence_checker::<crate::topology::ObjectHandle>(
                k,
                i1,
                c2,
                i2,
                t,
                true,
                [None, None],
            ),
        )
        .unwrap() else {
            return false;
        };
        for s in &found.solutions {
            if s.solution_type != SolutionType::RangeOfValues {
                continue;
            }
            let point = |c: &Curve, a: f64, b: f64| -> bool {
                crate::error::ignored(is_one_point_at(k, c, a, b, t))
                    .unwrap()
                    .unwrap_or(false)
            };
            if !point(c1, s.start.param(0).unwrap(), s.end.param(0).unwrap())
                && !point(c2, s.start.param(1).unwrap(), s.end.param(1).unwrap())
            {
                return true;
            }
        }
        false
    }

    fn line_seg(a: Point3, b: Point3) -> (Curve, Extent1d) {
        let line = Line::from_points(a, b, 3);
        let ivl = line.natural_interval();
        (Curve::from(line), ivl)
    }

    #[test]
    fn line_line_fast_path_matches_global_coincidence_checker() {
        let k = Kernel::default();
        let tol = 1.0e-5;
        let cases: &[(&str, Point3, Point3, Point3, Point3, bool, bool)] = &[
            // (name, a0, a1, b0, b1, expect_fast_proof, expect_coincident)
            (
                "orthogonal_corner",
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 10.0, 0.0),
                true,
                false,
            ),
            (
                "disjoint_parallel",
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(10.0, 1.0, 0.0),
                true,
                false,
            ),
            (
                "disjoint_skew",
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(5.0, -5.0, 1.0),
                Point3::new(5.0, 5.0, 1.0),
                true,
                false,
            ),
            (
                "collinear_overlapping",
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(5.0, 0.0, 0.0),
                Point3::new(15.0, 0.0, 0.0),
                false,
                true,
            ),
            (
                "collinear_touch_end",
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(20.0, 0.0, 0.0),
                true,
                false,
            ),
            (
                "shallow_near_overlap",
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 1.0e-7, 0.0),
                false,
                true,
            ),
            (
                "short_segment_fallback",
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0e-6, 0.0, 0.0),
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 1.0e-6, 0.0),
                false,
                false,
            ),
        ];
        for &(name, a0, a1, b0, b1, expect_fast, expect_coinc) in cases {
            let (c1, i1) = line_seg(a0, a1);
            let (c2, i2) = line_seg(b0, b1);
            let fast = lines_not_partially_coincident(&c1, &i1, &c2, &i2, tol);
            assert_eq!(fast, expect_fast, "{name}: fast-path expectation");
            let actual = partially_coincident(&k, &c1, &i1, &c2, &i2, tol).unwrap();
            let oracle = oracle_partially_coincident(&k, &c1, &i1, &c2, &i2, tol);
            assert_eq!(
                actual, oracle,
                "{name}: parity with global_coincidence_checker"
            );
            assert_eq!(actual, expect_coinc, "{name}: expected coincidence");
        }

        // Full mode (`memoize_curve_caches = false`) bypasses the line shortcut and matches.
        let k_full = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let (c1, i1) = line_seg(Point3::new(0.0, 0.0, 0.0), Point3::new(10.0, 0.0, 0.0));
        let (c2, i2) = line_seg(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 10.0, 0.0));
        assert!(!partially_coincident(&k_full, &c1, &i1, &c2, &i2, tol).unwrap());

        // Cancellation is propagated even when `lines_not_partially_coincident` holds.
        let mut k_cancel = Kernel::default();
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k_cancel.set_cancel_token(token);
        assert!(matches!(
            partially_coincident(&k_cancel, &c1, &i1, &c2, &i2, tol),
            Err(crate::error::SolidError::Cancelled { .. })
        ));

        // Ensure Vec3 import used cleanly
        let _ = Vec3::ZERO;
    }

    /// For each pole of `b`'s faces: whether [`pole_at_vertex`] takes it as marked, and the
    /// class [`point_3d_classify`] gives it, as [`face`]'s test 24 asks.
    fn poles(k: &mut Kernel, b: &mut Brep) -> Vec<(bool, PointClassType)> {
        let mut out = Vec::new();
        for f in b.face_list().to_vec() {
            let singular = b
                .face(f)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
                .get_singularities(k, true, false)
                .unwrap();
            let tol = fp2::tolerance(b, f).unwrap();
            for pole in singular.pole_points.into_iter().flatten() {
                if pole.is_undef() {
                    continue;
                }
                let mut pc = PointClassification::new(tol);
                point_3d_classify(
                    k,
                    b,
                    f,
                    pole,
                    tol,
                    true,
                    &mut pc,
                    Point3dClassifyOptions::default(),
                )
                .unwrap();
                out.push((pole_at_vertex(b, f, pole, tol).unwrap(), pc.point_class()));
            }
        }
        out
    }

    /// A sphere's two poles and a pointed cone's apex are vertices of their faces: taken as
    /// marked, and the classification skipped for them finds the vertex.
    #[test]
    fn a_pole_at_a_vertex_is_marked_as_its_classification_says() {
        let mut k = Kernel::default();
        let p = Point3::new(3.0, -2.0, 5.0);
        let mut sphere = create_sphere(&mut k, p, 4.0).unwrap();
        assert_eq!(
            poles(&mut k, &mut sphere),
            [(true, PointClassType::Vertex); 2]
        );
        let mut cone = create_cone(&mut k, p, 5.0, 0.0, 7.0).unwrap();
        assert_eq!(poles(&mut k, &mut cone), [(true, PointClassType::Vertex)]);
    }

    /// A vertex moved off its pole along the seam, by 100 times its tolerance, marks nothing:
    /// the pole goes to the classification, which finds it on the face, and test 24 fails as it
    /// does without the shortcut.
    #[test]
    fn a_pole_its_vertex_left_is_not_marked() {
        let mut k = Kernel::default();
        let mut sphere = create_sphere(&mut k, Point3::ZERO, 4.0).unwrap();
        let v = sphere.vertex_list()[0];
        let vertex = sphere.vertex_mut(v).unwrap();
        let off = 100.0 * vertex.tolerance.max(1e-4);
        vertex.point += Vec3::new(off, 0.0, 0.0);
        let found = poles(&mut k, &mut sphere);
        assert_eq!(found.iter().filter(|(marked, _)| *marked).count(), 1);
        let left = found.iter().find(|(marked, _)| !marked).unwrap();
        assert!(
            matches!(left.1, PointClassType::Face | PointClassType::Edge),
            "{:?}",
            left.1
        );
    }

    /// A vertex whose point is not a number, or was never set, marks no pole: on a sphere with
    /// its one pole at the origin, where the undefined value would lie on it, the pole of the
    /// vertex that keeps its point is the only one marked.
    #[test]
    fn a_vertex_without_a_point_marks_no_pole() {
        for lost in [Point3::new(f64::NAN, f64::NAN, f64::NAN), Point3::UNDEF] {
            let mut k = Kernel::default();
            let mut sphere = create_sphere(&mut k, Point3::new(0.0, 0.0, 4.0), 4.0).unwrap();
            let at_origin = sphere
                .vertex_list()
                .iter()
                .copied()
                .find(|&v| {
                    let point = sphere.vertex(v).unwrap().point;
                    point.closer_than(1e-9, Point3::ZERO)
                })
                .unwrap();
            sphere.vertex_mut(at_origin).unwrap().point = lost;
            let f = sphere.face_list()[0];
            let tol = fp2::tolerance(&sphere, f).unwrap();
            let marked =
                |z: f64| pole_at_vertex(&sphere, f, Point3::new(0.0, 0.0, z), tol).unwrap();
            assert!(!marked(0.0), "{lost:?}");
            assert!(marked(8.0), "{lost:?}");
        }
    }

    /// How many poles [`face`]'s test 24 reports as unmarked, over the faces of `b`.
    fn unmarked_poles(k: &mut Kernel, b: &mut Brep) -> usize {
        let mut reports = AssertArray::new();
        let keys = |e: EntityRef| crate::topology::owner_identity_of(NamingScheme::Notify, None, e);
        let index = base::Index::new(b);
        let mut cx = Cx {
            rep: Rep {
                array: Some(&mut reports),
                level: CheckLevel::Level2.code(),
                stitched: false,
            },
            keys: &keys,
            given: &std::collections::BTreeSet::new(),
            index,
            edge_sets: edge::EdgeSets::default(),
            net_gaps: NetGapCache::default(),
            face_surfaces: FaceSurfaceCache::default(),
        };
        for f in b.face_list().to_vec() {
            face(k, b, &mut cx, f).unwrap();
        }
        reports
            .reports()
            .iter()
            .filter(|r| r.test_index == 24 && r.name == "Face missing PoleVertex" && !r.ok)
            .count()
    }

    /// Test 24 itself, not only its shortcut: a sound sphere has no unmarked pole, and one with
    /// either pole's vertex moved 100 times its tolerance off it has one.
    #[test]
    fn a_sphere_whose_pole_lost_its_vertex_fails_test_24() {
        for pole in 0..2 {
            let mut k = Kernel::default();
            let mut b = create_sphere(&mut k, Point3::new(3.0, -2.0, 5.0), 4.0).unwrap();
            assert_eq!(unmarked_poles(&mut k, &mut b), 0);
            assert_eq!(b.vertex_list().len(), 2);
            let v = b.vertex_list()[pole];
            let vertex = b.vertex_mut(v).unwrap();
            vertex.point += Vec3::new(100.0 * vertex.tolerance.max(1e-4), 0.0, 0.0);
            assert_eq!(unmarked_poles(&mut k, &mut b), 1, "pole {pole}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
