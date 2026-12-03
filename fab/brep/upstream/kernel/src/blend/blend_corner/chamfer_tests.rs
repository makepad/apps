
    use super::*;
    use crate::math::det;

    /// A caller's corner with no chamfer event (the entry point is public and takes a
    /// caller-built corner) is refused as the caller's input, with the
    /// `SM_ERR_NULL_POINTER` status the missing event had (#20725's second review).
    #[test]
    fn a_caller_corner_without_its_event_is_invalid_input() {
        use crate::blend::fillet_corner::p3::FilletCornerKind;
        let corner = FilletCorner::new(FilletCornerKind::NByTwo, None, None, None, 1e-6, 1e-3);
        let err = place_chamfer_vertices(&mut FilletBrep::new(), &corner).unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::EventNotSet,
                entity: None,
            }),
            "{err:?}"
        );
        assert!(!err.is_defect(), "{err:?}");
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(SM_ERR_NULL_POINTER)
        );
    }

    /// A caller's facet event with no normal is refused as the caller's input with the
    /// `SM_ERR` status the site had before (a failed check, not the kind's
    /// `SM_ERR_NULL_POINTER` default; #20725's third review).
    #[test]
    fn a_facet_event_without_its_normal_keeps_the_sites_status() {
        use crate::blend::fillet_corner::p3::FilletCornerKind;
        let mut corner =
            FilletCorner::new(FilletCornerKind::ConvexNByN, None, None, None, 1e-6, 1e-3);
        corner.chamfer_corner = Some(ChamferCorner {
            definition: ChamferCornerDefinition {
                kind: BlendChamferCorner::Facet,
                vertex: Point3::ZERO,
                chamfers: Vec::new(),
                crossings: Vec::new(),
                mitre: None,
                facet_normal: None,
                patch: None,
            },
            faces: Vec::new(),
        });
        let k = Kernel::default();
        let err = chamfer_corner_edge_geom(&k, &mut FilletBrep::new(), &mut corner).unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CornerInputInvalid {
                input: CornerInput::FacetNormalNotSet,
                entity: None,
            }),
            "{err:?}"
        );
        assert_eq!(crate::error::upstream_status(&err), Some(SM_ERR));
    }

    /// The square corner's frame: the edges along u, v, w; face i between edges i - 1
    /// and i, so face 0 (edges w, u) is v = 0, face 1 (u, v) is w = 0, face 2 (v, w) is
    /// u = 0, each normal positive into the corner.
    fn square(widths: [f64; 3]) -> (Vec<Vec3>, Vec<ChamferPlane>) {
        let t = [Vec3::X, Vec3::Y, Vec3::Z];
        let w: Vec<ChamferWidth> = widths
            .iter()
            .map(|&d| ChamferWidth::Offsets { prev: d, next: d })
            .collect();
        let planes = chamfer_planes(&t, &w).unwrap();
        for ((_, s), d) in planes.iter().zip(widths) {
            assert!(
                (s[0] - d).abs() < 1e-15 && (s[1] - d).abs() < 1e-15,
                "{s:?}"
            );
        }
        (
            vec![Vec3::Y, Vec3::Z, Vec3::X],
            planes.into_iter().map(|(p, _)| p).collect(),
        )
    }

    /// `unequal_chamfers_at_a_corner`: setbacks a = 2 (along u), b = 3 (v), c = 4 (w):
    /// M = ((b + c - a) / 2, (a + c - b) / 2, (a + b - c) / 2) = (2.5, 1.5, 0.5).
    #[test]
    fn mitre_point_is_the_three_planes_solve() {
        let (mu, planes) = square([2.0, 3.0, 4.0]);
        let m = mitre_point(&planes, &[1.0; 3]).unwrap();
        assert!((m - Vec3::new(2.5, 1.5, 0.5)).length() < 1e-14, "{m:?}");
        // X on v = 0 (chamfers w: u + v = 4 and u: v + w = 2): (4, 0, 2); on w = 0:
        // (3, 2, 0); on u = 0: (0, 4, 3)
        let xs = crossings(&mu, &planes, &[1.0; 3]).unwrap();
        let want = [
            Vec3::new(4.0, 0.0, 2.0),
            Vec3::new(3.0, 2.0, 0.0),
            Vec3::new(0.0, 4.0, 3.0),
        ];
        for (x, w) in xs.iter().zip(want) {
            assert!((*x - w).length() < 1e-14, "{x:?} {w:?}");
        }
        assert!(mitre_tests(&mu, &planes, &[1.0; 3])
            .unwrap()
            .iter()
            .all(|&g| g > 0.0));
        // the facet 10u + 9v + 4w = 48 holds V on its negative side and M on V's side
        let (n, d) = facet_plane(&xs, 1e-12).unwrap();
        let want = Vec3::new(10.0, 9.0, 4.0) * (1.0 / 197.0_f64.sqrt());
        assert!((n - want).length() < 1e-14 && (d - 48.0 / 197.0_f64.sqrt()).abs() < 1e-13);
        assert_eq!(facet_fails(&mu, &planes, &xs, (n, d), 1e-12), None);
    }

    /// a = b = 1, c = 3: M = (1.5, 1.5, -0.5) is outside; c (chamfer 2) is too wide,
    /// up to a factor (a + b) / c = 2/3, and the facet cuts the chamfers.
    #[test]
    fn a_chamfer_too_wide_has_its_bound() {
        let (mu, planes) = square([1.0, 1.0, 3.0]);
        assert!(mitre_tests(&mu, &planes, &[1.0; 3])
            .unwrap()
            .iter()
            .any(|&g| g < 0.0));
        let (i, hi) = too_wide(&mu, &planes).unwrap();
        assert_eq!(i, 2);
        assert!((hi - 2.0 / 3.0).abs() < 1e-15, "{hi}");
        let xs = crossings(&mu, &planes, &[1.0; 3]).unwrap();
        let plane = facet_plane(&xs, 1e-12).unwrap();
        assert_eq!(facet_fails(&mu, &planes, &xs, plane, 1e-12), Some("cuts"));
    }

    /// A constant chord d on a square edge sets back d / sqrt 2; on a 120 degree edge
    /// d / sqrt 3.
    #[test]
    fn a_chord_sets_back_by_the_half_angle() {
        let t = [Vec3::X, Vec3::Y, Vec3::Z];
        let planes = chamfer_planes(&t, &[ChamferWidth::Chord(1.0); 3]).unwrap();
        for (_, s) in &planes {
            assert!((s[0] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
        }
        // a ball of offsets r on a wedge of angle phi touches r cot(phi / 2) from the edge
        let phi = 2.0 * std::f64::consts::PI / 3.0;
        let qa = Vec3::new(1.0, 0.0, 0.0);
        let qb = Vec3::new(det::cos(phi), det::sin(phi), 0.0);
        let t = [qa, Vec3::Z, qb];
        let planes = chamfer_planes(
            &t,
            &[ChamferWidth::Offsets {
                prev: 2.0,
                next: 2.0,
            }; 3],
        )
        .unwrap();
        let s = planes.get(1).unwrap().1;
        assert!((s[0] - 2.0 / 3.0_f64.sqrt()).abs() < 1e-14, "{s:?}");
    }

    #[test]
    fn solve3_refuses_parallel_planes() {
        assert!(solve3([Vec3::X, Vec3::X, Vec3::Z], [1.0, 2.0, 3.0]).is_none());
    }

    /// The 2/3/4 square corner's planes meet at large angles: the chamfer normals
    /// (0, 1, 1), (1, 0, 1), (1, 1, 0) over sqrt 2 have D = 2 / (2 sqrt 2) = 1/sqrt 2 and
    /// cofactors (-1, 1, 1) / 2 and its turns, each sqrt 3 / 2, so M's bound is
    /// u (s + |M|) 3 sqrt 6 / 2 with s = 4 and |M| = sqrt 8.75: about 4.5e-14. Each `X_i`'s
    /// rows, a face's axis e and the two chamfer normals through it, (e + f) / sqrt 2 and
    /// (e + g) / sqrt 2, have D = 1/2 and cofactors sqrt 3 / 2, 1/sqrt 2 and 1/sqrt 2, so
    /// 2 (sqrt 3 / 2 + sqrt 2) = 4.56; with `|X_i|` at most `|(0, 4, 3)|` = 5 their bound is at
    /// most u 9 x 4.56 = 7.3e-14. Both are under the gate 1e-13 (1 + s) even with V at the
    /// origin (at the box's corner (40, 30, 20) it is 4.5e-12).
    #[test]
    fn a_square_corner_is_determined() {
        let (mu, planes) = square([2.0, 3.0, 4.0]);
        let m = mitre_point(&planes, &[1.0; 3]).unwrap();
        let want = ROW_ULPS * f64::EPSILON * (4.0 + 8.75_f64.sqrt()) * 1.5 * 6.0_f64.sqrt();
        let got = solve3_error(mitre_rows(&planes).unwrap(), m, 4.0);
        assert!((got - want).abs() <= 1e-12 * want, "{got} {want}");
        let xs = crossings(&mu, &planes, &[1.0; 3]).unwrap();
        let cofactors = 2.0 * (0.75_f64.sqrt() + std::f64::consts::SQRT_2);
        let bound = ROW_ULPS * f64::EPSILON * 9.0 * cofactors;
        let error = points_error(&mu, &planes, &xs, 4.0);
        assert!(error <= bound * (1.0 + 1e-12), "{error} {bound}");
        assert!(bound < GATE * 5.0);
    }

    /// A low apex of three planes at V = 0: faces `z = -eps u_k . (x, y)`, the `u_k` unit at 0,
    /// 120 and 240 degrees, the ridge between the two faces other than k along
    /// `(-u_k, -eps/2)`, each chamfered by a ball of offsets r. The face normals (towards
    /// the blend's side) and chamfer planes in ring order (ridge l is edge use l; face i,
    /// between ridges i - 1 and i, is face i + 1), and the setback.
    fn low_apex(eps: f64, r: f64) -> (Vec<Vec3>, Vec<ChamferPlane>, f64) {
        let u: Vec<Vec3> = (0..3)
            .map(|k| {
                let a = f64::from(k) * 2.0 * std::f64::consts::PI / 3.0;
                Vec3::new(det::cos(a), det::sin(a), 0.0)
            })
            .collect();
        let t: Vec<Vec3> = u
            .iter()
            .map(|uk| Vec3::new(-uk.x, -uk.y, -eps / 2.0).unitize().unwrap())
            .collect();
        let planes = chamfer_planes(&t, &[ChamferWidth::Offsets { prev: r, next: r }; 3]).unwrap();
        let s = planes[0].1[0];
        let mu = (0..3)
            .map(|i| {
                let k = (i + 1) % 3;
                let m = Vec3::new(eps * u[k].x, eps * u[k].y, 1.0)
                    .unitize()
                    .unwrap();
                // the ridge not in face k is ridge k
                if m.dot(t[k]) < 0.0 {
                    -m
                } else {
                    m
                }
            })
            .collect();
        (mu, planes.into_iter().map(|(p, _)| p).collect(), s)
    }

    /// The low apex at eps = 1/100, r = 400 (`a_nearly_flat_apex_is_refused` in
    /// `wr697_ball_corner.rs` has the closed forms): the existing checks pass it (the face
    /// normals' determinant (3 sqrt 3 / 2) eps^2 / (1 + eps^2)^(3/2) = 2.6e-4 is far above
    /// the 1e-6 the event declines at; M is 0.03 inside every face and each `X_k` as far on
    /// the kept side of the third chamfer), but the points' bound, about
    /// 8 EPSILON (s + |X|) 4 / eps = 5.3e-12, is over the gate 1e-13 (1 + s) = 4.5e-13.
    /// At eps = 5/12, r = 13/5 it is about 3.4e-14 (to first order in eps), under the gate,
    /// and M = (0, 0, -5/16).
    #[test]
    fn a_nearly_flat_apex_passes_the_signs_but_is_not_determined() {
        let eps = 1.0 / 100.0;
        let (mu, planes, s) = low_apex(eps, 400.0);
        let gate = GATE * (1.0 + s);
        let det = mu[0].dot(mu[1].cross(mu[2])).abs();
        assert!(det > 100.0 * EFF_ZERO_SQRT, "{det}");
        let ones = [1.0; 3];
        let tests = mitre_tests(&mu, &planes, &ones).unwrap();
        assert!(tests.iter().all(|&g| g > 0.02), "{tests:?}");
        let xs = crossings(&mu, &planes, &ones).unwrap();
        let error = points_error(&mu, &planes, &xs, s);
        assert!(error > 5.0 * gate, "{error} {gate}");

        let (mu, planes, s) = low_apex(5.0 / 12.0, 13.0 / 5.0);
        let xs = crossings(&mu, &planes, &ones).unwrap();
        let error = points_error(&mu, &planes, &xs, s);
        assert!(error < 0.5 * GATE * (1.0 + s), "{error}");
        let m = mitre_point(&planes, &ones).unwrap();
        assert!(
            (m - Vec3::new(0.0, 0.0, -5.0 / 16.0)).length() < 1e-14,
            "{m:?}"
        );
    }
    /// The planes, face normals and forms of an inner corner of an L block (the material
    /// `x < 0` or `y < 0` below `z = 0`): the edges leave V along -z (concave), +x and +y
    /// (convex), face 0 the wall `x = 0`, face 1 the wall `y = 0`, face 2 the top, whose
    /// angle at V is reflex. The chamfers' sizes are constant balls' offsets, which are
    /// their setbacks at these right angles.
    fn l_corner(sizes: [f64; 3]) -> (Vec<Vec3>, Vec<ChamferPlane>, MitreForms) {
        let t = [
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let reflex = [false, false, true];
        let w = sizes.map(|r| ChamferWidth::Offsets { prev: r, next: r });
        let planes = chamfer_planes_at(&t, &w, &reflex).unwrap();
        let mu = vec![
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let forms = mixed_forms(&mu, &planes, &[true, false, false], &reflex).unwrap();
        let planes = planes.into_iter().map(|(p, _, _)| p).collect();
        (mu, planes, forms)
    }

    /// The L block's inner corner with chamfers of size s: the concave chamfer's plane is
    /// `x + y = s`, the convex ones' `y + z = -s` and `x + z = -s` (their rails on the top
    /// at `y = -s` and `x = -s`, on the reflex face's far side of their edges), so
    /// `M = (s / 2, s / 2, -3 s / 2)`, past the convex chamfers' rails on the walls. The
    /// crossings are `(0, s, -s)` on the wall `x = 0`, `(s, 0, -s)` on the wall `y = 0` and
    /// `(-s, -s, 0)` on the top. Every form of the mixed mitre holds; those of a corner of
    /// one convexity do not (the crossings are on V's side of the third chamfer).
    #[test]
    fn an_l_corner_s_mixed_mitre_point_is_past_the_convex_chamfers_rails() {
        let s = 2.0;
        let (mu, planes, forms) = l_corner([s; 3]);
        let ones = [1.0; 3];
        let m = mitre_point(&planes, &ones).unwrap();
        assert!(
            (m - Vec3::new(0.5 * s, 0.5 * s, -1.5 * s)).length() < 1e-14,
            "{m:?}"
        );
        let xs = crossings(&mu, &planes, &ones).unwrap();
        let want = [
            Vec3::new(0.0, s, -s),
            Vec3::new(s, 0.0, -s),
            Vec3::new(-s, -s, 0.0),
        ];
        for (x, w) in xs.iter().zip(&want) {
            assert!((*x - *w).length() < 1e-14, "{x:?} vs {w:?}");
        }
        let tests = mitre_tests_of(&mu, &planes, &forms, &ones).unwrap();
        assert!(tests.iter().all(|&g| g > 0.5), "{tests:?}");
        let one = mitre_tests(&mu, &planes, &ones).unwrap();
        assert!(one.iter().any(|&g| g < -0.5), "{one:?}");
    }

    /// With the concave chamfer c and the convex ones a (along x) and b (along y) the planes
    /// `x + y = c`, `y + z = -a` and `x + z = -b` meet at `x = (c + a - b) / 2`,
    /// `y = (c + b - a) / 2`: between the concave chamfer's rails (`x, y > 0`) where
    /// `|a - b| < c`. At c = 1/2, a = 1, b = 2 the chamfer along y is too wide, and holds
    /// up to `a + c = 3/2`, the factor 3/4 on its size; at b = 7/5 the mitre holds.
    #[test]
    fn an_l_corner_s_unequal_convex_chamfers_hold_while_they_differ_by_less_than_the_concave_one() {
        let ones = [1.0; 3];
        let (mu, planes, forms) = l_corner([0.5, 1.0, 2.0]);
        let tests = mitre_tests_of(&mu, &planes, &forms, &ones).unwrap();
        assert!(tests.iter().any(|&g| g < -0.1), "{tests:?}");
        let (i, hi, lo) = too_wide_of(&mu, &planes, &forms).unwrap();
        assert_eq!(i, 2);
        assert!((hi - 0.75).abs() < 1e-14, "{hi}");
        // and from a - c = 1/2 up, the factor 1/4
        assert!((lo - 0.25).abs() < 1e-14, "{lo}");

        let (mu, planes, forms) = l_corner([0.5, 1.0, 1.4]);
        let m = mitre_point(&planes, &ones).unwrap();
        assert!((m - Vec3::new(0.05, 0.45, -1.45)).length() < 1e-14, "{m:?}");
        let tests = mitre_tests_of(&mu, &planes, &forms, &ones).unwrap();
        assert!(tests.iter().all(|&g| g > 0.01), "{tests:?}");
    }

    /// A concave chamfer of 0.0002 with convex ones of 1 and 2: the chamfer of 2 builds only
    /// between `a - c = 0.9998` and `a + c = 1.0002`, the factors 0.4999 and 0.5001 on its
    /// size. With the fit margin of 0.001 (1000 edge tolerances of 1e-6) the fit would be
    /// 0.9992, below the sizes that build, so no size is named; with a concave chamfer of
    /// 0.01 the fit 1.009 is above the lower end 0.99 and is named.
    #[test]
    fn a_fit_the_margin_takes_below_the_sizes_that_build_is_not_named() {
        let (mu, planes, forms) = l_corner([0.0002, 1.0, 2.0]);
        let (i, hi, lo) = too_wide_of(&mu, &planes, &forms).unwrap();
        assert_eq!(i, 2);
        assert!((hi - 0.5001).abs() < 1e-12, "{hi}");
        assert!((lo - 0.4999).abs() < 1e-12, "{lo}");
        let margin = 0.001;
        assert_eq!(fit_above(hi * 2.0 - margin, lo * 2.0), None);

        let (mu, planes, forms) = l_corner([0.01, 1.0, 2.0]);
        let (_, hi, lo) = too_wide_of(&mu, &planes, &forms).unwrap();
        let fit = fit_above(hi * 2.0 - margin, lo * 2.0).unwrap();
        assert!((fit - 1.009).abs() < 1e-12, "{fit}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
