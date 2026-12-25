
    use super::*;
    use crate::geom::context::MarkType;
    use crate::math::det;

    /// A geometry curve over a cubic NURB on `knots` with the control points `pts`.
    fn cubic(pts: &[[f64; 3]], knots: Vec<f64>) -> crate::curve::curve::p2::Curve {
        use crate::curve::curve::p2::{Curve, CurveKind};
        use crate::nurbs::b_spline_curve::p1::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let pw = pts
            .iter()
            .map(|p| CPoint::new(p[0], p[1], p[2], NOW))
            .collect();
        let nurb = crate::nurbs::crv_basic::Curve::new(pw, 3, knots).unwrap();
        Curve::new(CurveKind::BSpline(BSplineCurve::from_nurb(nurb, 3, false)))
    }

    fn segment(a: [f64; 3], z: [f64; 3]) -> crate::curve::curve::p2::Curve {
        use crate::curve::curve::p2::{Curve, CurveKind};
        let p = |v: [f64; 3]| crate::math::Point3::new(v[0], v[1], v[2]);
        Curve::new(CurveKind::Line(crate::curve::line::Line::from_points(
            p(a),
            p(z),
            3,
        )))
    }

    /// What [`glue_all_or_none`] must put back: the edge list and every edge's uses,
    /// tolerance and interval, and the counts of faces and vertices.
    fn fingerprint(b: &Brep) -> String {
        let edges: Vec<String> = b
            .edge_list()
            .iter()
            .map(|&e| {
                let d = b.edge(e).unwrap();
                format!("{e:?} {:?} {} {:?}", d.edgeuses, d.tolerance, d.interval)
            })
            .collect();
        format!("{edges:?} {} {}", b.faces().len(), b.vertices().len())
    }

    fn unit_box(k: &mut Kernel) -> Brep {
        crate::primitive::api_primitives::create_box(k, crate::math::Point3::ZERO, 1.0, 1.0, 1.0)
            .unwrap()
    }

    /// A gluing whose second pair fails after the first changed the operand and noted an
    /// upstream UB: the operand and the upstream-UB list are put back exactly.
    /// An ordinary failure (`InvalidInput`) then lets the merge go on (0 glued); a failure
    /// that stands for no upstream status (`NotFound`, a stale id) is returned.
    #[test]
    fn a_failed_gluing_restores_the_operand_and_the_ub_list() {
        use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
        let stale = SolidError::NotFound {
            operation: "test",
            entity: crate::error::EntityRef::Edge(EdgeId::from_index(9999)),
        };
        for (failure, propagates) in [
            (SolidError::invalid_input("test", "a broken link"), false),
            (stale, true),
        ] {
            let mut k = Kernel::default();
            let mut b = unit_box(&mut k);
            let (before, ub) = (fingerprint(&b), k.upstream_ub_passed.clone());
            let e = b.edge_list()[0];
            let pairs = [(e, e, OrientType::Same), (e, e, OrientType::Same)];
            let mut failure = Some(failure);
            let mut first = true;
            let r = glue_all_or_none(&mut k, &mut b, &pairs, |k, b, &(e, _, _), _| {
                if first {
                    first = false;
                    b.edge_mut(e)?.tolerance = 7.0;
                    k.note_upstream_ub("test");
                    return Ok(());
                }
                Err(failure.take().unwrap())
            });
            assert_eq!(r.is_err(), propagates, "{r:?}");
            if !propagates {
                assert_eq!(r.unwrap(), 0);
            }
            assert_eq!(fingerprint(&b), before);
            assert_eq!(k.upstream_ub_passed, ub);
        }
    }

    /// The real `GlueEdgesGeneral` through [`glue_all_or_none`]: two box edges that do not
    /// share both vertices fail its precondition (an ordinary failure: nothing glued, the
    /// operand as given), and a stale edge id is returned as an error, the operand again as
    /// given.
    #[test]
    fn glue_edges_general_failures_leave_the_operand_as_given() {
        use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
        use crate::topology::brep::p7::glue_edges_general;
        let mut k = Kernel::default();
        let mut b = unit_box(&mut k);
        let before = fingerprint(&b);
        let list = b.edge_list().to_vec();
        let (e0, far) = (
            list[0],
            *list
                .iter()
                .find(|&&f| {
                    let ends = |x| {
                        let s = crate::topology::edge::start_vertex(&b, x).unwrap();
                        (s, crate::topology::edge::other_vertex(&b, x, s).unwrap())
                    };
                    let ((a, z), (c, d)) = (ends(list[0]), ends(f));
                    a != c && a != d && z != c && z != d
                })
                .unwrap(),
        );
        let glue = |k: &mut Kernel,
                    b: &mut Brep,
                    &(s, d, o): &GluePair,
                    env: &mut crate::topology::edge::NotifyEnv<'_>| {
            glue_edges_general(k, b, Some(s), o, 0.0, true, Some(d), None, env)
        };
        let r = glue_all_or_none(&mut k, &mut b, &[(e0, far, OrientType::Same)], glue);
        assert_eq!(r.unwrap(), 0);
        assert_eq!(fingerprint(&b), before);
        let r = glue_all_or_none(
            &mut k,
            &mut b,
            &[(e0, EdgeId::from_index(9999), OrientType::Same)],
            glue,
        );
        assert!(r.is_err(), "{r:?}");
        assert_eq!(fingerprint(&b), before);
    }

    /// A [`TouchingEdge`] for [`copy_pairs`]: edge `e` between vertices 1 and 2 on `faces`
    /// in shell 0, a line.
    fn touching(e: u32, faces: &[u32], crack: bool) -> TouchingEdge {
        use crate::topology::{FaceId, ShellId, VertexId};
        let line = segment([0.0; 3], [1.0, 0.0, 0.0]);
        TouchingEdge {
            edge: EdgeId::from_index(e),
            start: VertexId::from_index(1),
            ends: (1, 2),
            shell: Some(ShellId::from_index(0)),
            faces: faces.iter().map(|&f| FaceId::from_index(f)).collect(),
            crack,
            kind: Some(core::mem::discriminant(line.kind())),
        }
    }

    fn glued(touches: &[TouchingEdge], coincide: bool) -> Vec<(u32, u32)> {
        let bucket: Vec<usize> = (0..touches.len()).collect();
        copy_pairs(touches, &[bucket], |_, _| Ok(coincide))
            .unwrap()
            .into_iter()
            .map(|(a, b, _)| (a.index(), b.index()))
            .collect()
    }

    /// Split-end copies are kept glued only when every pair that needed its vertices glued ended
    /// in one edge (#15449). Three copies A, B, C of a line: A and B within the tolerance, B and C
    /// within it, A and C not, so the edge glue (each copy into the first of the bucket it
    /// matches) glues B into A and leaves C. The pair B, C then lies apart and the vertex glues
    /// are undone; with C also glued into A, or B and C both into A through a chain, it holds.
    #[test]
    fn split_end_copies_are_kept_only_when_every_needed_pair_ends_in_one_edge() {
        let e = EdgeId::from_index;
        let (a, b, c) = (e(1), e(2), e(3));
        // nothing needed, nothing glued
        assert!(copies_all_glued(&[], &[]));
        // the pair glued directly, either way round
        assert!(copies_all_glued(&[(a, b)], &[(a, b)]));
        assert!(copies_all_glued(&[(a, b)], &[(b, a)]));
        // a needed pair the glue did not touch
        assert!(!copies_all_glued(&[(a, b)], &[]));
        // A-B and B-C needed, only B into A glued: C stays apart
        assert!(!copies_all_glued(&[(a, b), (b, c)], &[(a, b)]));
        // both into A: B and C end in one edge
        assert!(copies_all_glued(&[(a, b), (b, c)], &[(a, b), (a, c)]));
        // a chain: C into B, B into A
        assert!(copies_all_glued(&[(a, c)], &[(b, c), (a, b)]));
    }

    /// The vertices one glue joins are a class, and every two of them must coincide, not only the
    /// pairs a copy pair compared (#15449): A, B, C on a line at 0, 0.75 t and 1.5 t with
    /// tolerance t give A-B and B-C but not A-C, and the class {A, B, C} is refused; with A-C too
    /// it is kept. Two separate classes are judged each on its own.
    #[test]
    fn a_join_class_whose_ends_lie_apart_is_refused() {
        use crate::topology::VertexId;
        use std::collections::{BTreeMap, BTreeSet};

        let v = VertexId::from_index;
        let (a, b, c, d, f) = (v(1), v(2), v(3), v(4), v(5));
        // B and C joined into A, F into D (each class into its lowest index)
        let mut root = BTreeMap::new();
        root.insert(b, a);
        root.insert(c, a);
        root.insert(f, d);
        let pairs = |list: &[(VertexId, VertexId)]| -> BTreeSet<(VertexId, VertexId)> {
            list.iter().map(|&(x, y)| (x.min(y), x.max(y))).collect()
        };
        let coincide = |close: BTreeSet<(VertexId, VertexId)>| {
            move |x: VertexId, y: VertexId| x == y || close.contains(&(x.min(y), x.max(y)))
        };
        // A-B, B-C, D-F: A and C lie apart
        let chain = pairs(&[(a, b), (b, c), (d, f)]);
        assert!(!classes_coincide(&root, coincide(chain)));
        // with A-C too, both classes hold
        let all = pairs(&[(a, b), (b, c), (a, c), (d, f)]);
        assert!(classes_coincide(&root, coincide(all)));
        // the second class alone failing refuses as well
        let no_df = pairs(&[(a, b), (b, c), (a, c)]);
        assert!(!classes_coincide(&root, coincide(no_df)));
    }

    /// A vertex's grid scale makes its cells at least twice its tolerance, a power of two; zero
    /// and subnormal tolerances, and coordinates too far out for the cells, search exact points
    /// only; a partner within the tolerance is at most one cell away on each axis.
    #[test]
    fn a_grid_scale_holds_every_partner_within_the_tolerance_one_cell_away() {
        use crate::math::Point3;

        let o = Point3::new(0.0, 0.0, 0.0);
        for tol in [5e-4, 1e-7, 1.0, 0.75, 3.0e3] {
            let s = tolerance_scale(tol, o).unwrap();
            let cell = power_of_two(s).unwrap();
            assert!(cell >= 2.0 * tol && cell <= 4.0 * tol, "{tol}: cell {cell}");
            // a partner at the tolerance on each axis, from a point just below a cell boundary
            let p = Point3::new(cell - 1e-3 * tol, 7.0 * cell - 1e-3 * tol, -3.0 * cell);
            let q = Point3::new(p.x + tol, p.y - tol, p.z + tol);
            let (cp, cq) = (grid_cell(Some(s), p), grid_cell(Some(s), q));
            assert!(cp.iter().zip(&cq).all(|(x, y)| (x - y).abs() <= 1), "{tol}");
        }
        assert_eq!(tolerance_scale(0.0, o), None);
        assert_eq!(tolerance_scale(f64::MIN_POSITIVE / 4.0, o), None);
        assert_eq!(tolerance_scale(1e-9, Point3::new(1e12, 0.0, 0.0)), None);
        // exact cells: -0 and 0 are one point
        let z = grid_cell(None, Point3::new(-0.0, 0.0, 0.0));
        assert_eq!(z, grid_cell(None, o));
    }

    /// Three coincident edges in one bucket: the copies are checked against every face
    /// already glued, not only the first edge's, so no face ends up on both sides of the
    /// glued edge. Crack edges (a face on both sides) are never glued; true copies on distinct
    /// faces all glue into the first; unproved geometry glues nothing.
    #[test]
    fn copies_are_checked_against_every_face_already_glued() {
        // two copies on face 5 and a first edge on faces 1, 2: only one copy on face 5 joins
        let t = [
            touching(0, &[1, 2], false),
            touching(1, &[5, 6], false),
            touching(2, &[5, 7], false),
        ];
        assert_eq!(glued(&t, true), vec![(0, 1)]);
        // three copies on distinct faces all glue into the first
        let t = [
            touching(0, &[1, 2], false),
            touching(1, &[3, 4], false),
            touching(2, &[5, 6], false),
        ];
        assert_eq!(glued(&t, true), vec![(0, 1), (0, 2)]);
        // a crack edge (face 5 on both sides) is not glued, as first or as copy
        let t = [touching(0, &[5], true), touching(1, &[3, 4], false)];
        assert_eq!(glued(&t, true), Vec::<(u32, u32)>::new());
        let t = [touching(0, &[3, 4], false), touching(1, &[5], true)];
        assert_eq!(glued(&t, true), Vec::<(u32, u32)>::new());
        // a shared face with the first edge, or no coincidence proof: nothing
        let t = [touching(0, &[1, 2], false), touching(1, &[2, 3], false)];
        assert_eq!(glued(&t, true), Vec::<(u32, u32)>::new());
        let t = [touching(0, &[1, 2], false), touching(1, &[3, 4], false)];
        assert_eq!(glued(&t, false), Vec::<(u32, u32)>::new());
    }

    /// Two lines between the same ends, either way round, are within rounding of each other;
    /// a line whose far end is 3e-6 off is bounded by at least that (the bound is sound) and
    /// barely more (it is tight), so with a tolerance of 1e-6 it is not glued.
    #[test]
    fn the_coincidence_bound_of_two_lines_is_their_end_distance() {
        let ivl = crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0);
        let a = segment([1.0, 2.0, 3.0], [11.0, 2.0, 3.0]);
        let same = segment([1.0, 2.0, 3.0], [11.0, 2.0, 3.0]);
        let reversed = segment([11.0, 2.0, 3.0], [1.0, 2.0, 3.0]);
        for b in [&same, &reversed] {
            let d = coincidence_bound(&a, &ivl, b, &ivl).unwrap();
            assert!(d <= 1e-13, "{d}");
        }
        let off = segment([1.0, 2.0, 3.0], [11.0, 2.0 + 3e-6, 3.0]);
        let d = coincidence_bound(&a, &ivl, &off, &ivl).unwrap();
        assert!((3e-6..=3e-6 + 1e-13).contains(&d), "{d}");
        assert!(d > 1e-6);
        // a NaN end has no bound
        let nan = segment([1.0, 2.0, 3.0], [f64::NAN, 2.0, 3.0]);
        assert!(coincidence_bound(&a, &ivl, &nan, &ivl).is_none());
    }

    /// #21801: a circular arc (an ellipse, its rational quadratic NURB) and a polynomial
    /// cubic along it, raised by 1e-6, parameterised apart (as a section curve along a fillet
    /// is): the pair has a certified bound, at least the cubic's sampled distance from the
    /// circle (a lower bound of the Hausdorff distance) and within three times it; before
    /// the fix an ellipse against a B-spline had none. A cubic half a turn away has none.
    #[test]
    fn an_arc_and_a_cubic_along_it_have_a_bound() {
        use crate::curve::curve::p2::{Curve, CurveKind};
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::geom::extent1d::Extent1d;
        use crate::math::{Point3, Vec3};
        let k = Kernel::default();
        let (r, rise) = (1.15, 1e-6);
        let half_pi = std::f64::consts::FRAC_PI_2;
        let arc = Ellipse::new_circle(
            &k,
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            // the ellipse's domain is in degrees
            Extent1d::from_min_max(0.0, 90.0),
            r,
            &EllipseOptions::default(),
        )
        .unwrap();
        let knots = arc.base().nurb_ref().unwrap().knots().to_vec();
        let ia = Extent1d::from_min_max(knots[0], knots[knots.len() - 1]);
        let arc = Curve::new(CurveKind::Ellipse(arc));
        // two Hermite spans of the quarter (ends and tangents on the circle)
        let along = |a0: f64, dz: f64| {
            let h = half_pi / 2.0;
            let t = 4.0 / 3.0 * det::tan(h / 4.0);
            let mut pts = vec![];
            for i in 0..2 {
                let (a, b) = (a0 + h * f64::from(i), a0 + h * f64::from(i + 1));
                let p = |u: f64| [r * det::cos(u), r * det::sin(u)];
                let d = |u: f64| [-r * det::sin(u), r * det::cos(u)];
                let (pa, pb, da, db) = (p(a), p(b), d(a), d(b));
                if i == 0 {
                    pts.push([pa[0], pa[1], dz]);
                }
                pts.push([pa[0] + t * da[0], pa[1] + t * da[1], dz]);
                pts.push([pb[0] - t * db[0], pb[1] - t * db[1], dz]);
                pts.push([pb[0], pb[1], dz]);
            }
            cubic(
                &pts,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0],
            )
        };
        let ib = Extent1d::from_min_max(0.0, 2.0);
        let b = along(0.0, rise);
        // each point's distance from the circle: a lower bound of the Hausdorff distance
        let off_circle = (0..=2000)
            .map(|i| {
                let p = b.evaluate_point(&k, f64::from(i) / 1000.0).unwrap();
                (det::powi(det::hypot(p.x, p.y) - r, 2) + p.z * p.z).sqrt()
            })
            .fold(0.0, f64::max);
        assert!(off_circle >= rise);
        for d in [
            coincidence_bound(&arc, &ia, &b, &ib).unwrap(),
            coincidence_bound(&b, &ib, &arc, &ia).unwrap(),
        ] {
            assert!(
                d >= off_circle && d <= 3.0 * off_circle,
                "{d} vs {off_circle}"
            );
        }
        let off = along(std::f64::consts::PI, 0.0);
        assert!(coincidence_bound(&arc, &ia, &off, &ib).is_none());
    }

    /// The real defect three samples miss: two cubics between the same ends, one straight and
    /// one with a bump of 1e-4 confined to its first eighth (one control point lifted, whose
    /// basis function vanishes outside [0, 1/8]). At t = 1/4, 1/2 and 3/4 they agree exactly,
    /// which the sampled check accepted; the bound over the whole span is at least the bump's
    /// height there, so the pair is not glued. A copy of the straight cubic is within the bound's rounding allowance.
    #[test]
    fn a_bump_between_the_samples_is_not_coincident() {
        let knots = vec![
            0.0, 0.0, 0.0, 0.0, 0.0625, 0.125, 0.1875, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0,
        ];
        // the Greville abscissae, so the straight cubic is the line x = 10 t
        let greville: Vec<f64> = (0..10)
            .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
            .collect();
        let straight: Vec<[f64; 3]> = greville.iter().map(|&g| [10.0 * g, 0.0, 0.0]).collect();
        let mut bumped = straight.clone();
        bumped[1][1] = 1e-4;
        let (a, b) = (
            cubic(&straight, knots.clone()),
            cubic(&bumped, knots.clone()),
        );
        let k = Kernel::default();
        for t in [0.25, 0.5, 0.75] {
            let (p, q) = (
                a.evaluate_point(&k, t).unwrap(),
                b.evaluate_point(&k, t).unwrap(),
            );
            assert_eq!(p.distance(q), 0.0, "t = {t}");
        }
        let peak = (0..=1000)
            .map(|i| {
                let t = 0.125 * f64::from(i) / 1000.0;
                a.evaluate_point(&k, t)
                    .unwrap()
                    .distance(b.evaluate_point(&k, t).unwrap())
            })
            .fold(0.0, f64::max);
        let ivl = crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0);
        let d = coincidence_bound(&a, &ivl, &b, &ivl).unwrap();
        assert!(peak > 1e-5 && d >= peak, "bound {d}, peak {peak}");
        assert!(d > 1e-6);
        let copy = cubic(&straight, knots.clone());
        let d = coincidence_bound(&a, &ivl, &copy, &ivl).unwrap();
        // the hull bound charges the rounding of its refinement and elevation
        assert!(d <= 1e-11, "{d}");
        // over half its interval the copy ends 5 short of the straight cubic's end (x = 10 t)
        let half = crate::geom::extent1d::Extent1d::from_min_max(0.0, 0.5);
        let d = coincidence_bound(&a, &ivl, &copy, &half).unwrap();
        assert!(d >= 5.0, "{d}");
        // a line along the straight cubic is within rounding of it; the bumped one is not
        let line = segment([0.0; 3], [10.0, 0.0, 0.0]);
        let d = coincidence_bound(&a, &ivl, &line, &ivl).unwrap();
        assert!(d <= 1e-10, "{d}");
        let d = coincidence_bound(&line, &ivl, &b, &ivl).unwrap();
        assert!(d >= peak, "bound {d}, peak {peak}");
    }

    /// A line edge and a curve an intersection computed along it, as where a straight wall
    /// stands on the line where a small rounding of the other body starts (the wall meets the
    /// rounding along the line edge, a cubic at its own speed): the pair has a certified
    /// bound, so two edges of one operand at one place are known as one. The cubic runs from
    /// x = 0 to 10 with its inner control points at x = 1 and 7, so it does not keep pace with
    /// the line's parameter, which pairing equal parameters would read as far apart. Lifted
    /// by h in its middle, the bound is at least the lift's peak, 3/4 h, and at most h and
    /// rounding (each gate at the part-scale floor, 1e-10); a cubic ending 1 short is at least
    /// 1 from the line's end; either way round, and with the line reversed, the bound is the
    /// same.
    #[test]
    fn a_line_and_a_cubic_along_it_at_another_speed_are_one_edge() {
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let ivl = crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0);
        let line = segment([0.0; 3], [10.0, 0.0, 0.0]);
        let reversed = segment([10.0, 0.0, 0.0], [0.0; 3]);
        let along = cubic(
            &[[0.0; 3], [1.0, 0.0, 0.0], [7.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
            knots.clone(),
        );
        for l in [&line, &reversed] {
            let d = coincidence_bound(l, &ivl, &along, &ivl).unwrap();
            assert!(d <= 1e-10, "{d}");
            let back = coincidence_bound(&along, &ivl, l, &ivl).unwrap();
            assert_eq!(d, back);
        }
        let h = 1e-4;
        let lifted = cubic(
            &[[0.0; 3], [1.0, h, 0.0], [7.0, h, 0.0], [10.0, 0.0, 0.0]],
            knots.clone(),
        );
        let d = coincidence_bound(&line, &ivl, &lifted, &ivl).unwrap();
        assert!((0.75 * h..=h + 1e-10).contains(&d), "{d}");
        let short = cubic(
            &[[0.0; 3], [1.0, 0.0, 0.0], [7.0, 0.0, 0.0], [9.0, 0.0, 0.0]],
            knots.clone(),
        );
        let d = coincidence_bound(&line, &ivl, &short, &ivl).unwrap();
        assert!((1.0..=1.0 + 1e-10).contains(&d), "{d}");
        // part of the cubic, over the part of the line it runs along
        let first = crate::geom::extent1d::Extent1d::from_min_max(0.0, 0.5);
        let mid = along.evaluate_point(&Kernel::default(), 0.5).unwrap();
        let to_mid = segment([0.0; 3], [mid.x, mid.y, mid.z]);
        let d = coincidence_bound(&to_mid, &ivl, &along, &first).unwrap();
        assert!(d <= 1e-10, "{d}");
    }

    /// A STEP part's two edges along one curve, written over unrelated parameter ranges (as
    /// in an imported drip tray: `[2.66, 2.96]` against `[0, 0.5]`) and 1e-4 apart: pairing
    /// equal parameters has no bound for them, so the bound comes from the chain of segments,
    /// within a few percent of the gap, either way round.
    #[test]
    fn two_cubics_along_one_curve_over_unrelated_ranges_have_a_bound() {
        let h = 1e-4;
        let bow = [[0.0; 3], [1.0, 0.3, 0.0], [2.0, 0.3, 0.0], [3.0, 0.0, 0.0]];
        let lifted = bow.map(|[x, y, z]| [x, y, z + h]);
        let a = cubic(&bow, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        let (lo, hi) = (2.656, 2.957);
        let b = cubic(&lifted, vec![lo, lo, lo, lo, hi, hi, hi, hi]);
        let ia = crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0);
        let ib = crate::geom::extent1d::Extent1d::from_min_max(lo, hi);
        for (x, ix, y, iy) in [(&a, &ia, &b, &ib), (&b, &ib, &a, &ia)] {
            let d = coincidence_bound(x, ix, y, iy).unwrap();
            assert!((h..=1.05 * h).contains(&d), "{d}");
        }
    }

    /// #11652: two edges at one place in the boolean of an imported body with the half-space box
    /// of Split Body (the report's `RhinoPlakat.sc`, plane XY), as the kernel held them: cubics
    /// through the same 22 control points to about 1e-15, between the same two vertices, each
    /// with two faces. Computed apart, their knots, and so their intervals, differ in the last
    /// bits (`0.00012764260588014642` against `…645`, `126.8710252329722` against `…217`).
    /// They are proved within far less than their tolerances (8.86e-5 each), so #16991's pinch
    /// exception (`edges_coincide`) relates the other operand's edge to only one of them.
    #[test]
    fn two_edges_whose_ends_differ_by_rounding_are_proved_coincident() {
        #[rustfmt::skip] // one control point per line
        let a_points = [
            [156.0578566425621, 99.86439419188874, 7.49400541496626e-16],
            [150.5818825877453, 100.1386840106007, 7.493897724062234e-16],
            [145.10590793006884, 100.41296179401826, 5.551115123125783e-17],
            [139.6299326177337, 100.68722650624295, 5.551115123125783e-17],
            [134.1539148106672, 100.96149334682005, 5.551115123125783e-17],
            [128.677896359317, 101.2357473237368, 4.961309141293668e-16],
            [123.20187747919184, 101.50999273876144, 4.961309141293668e-16],
            [110.88083499507144, 102.12704492275914, 4.961309141293668e-16],
            [98.5597904443212, 102.74405584050828, 2.1467203015212988e-16],
            [86.23874741728524, 103.3610971836975, 2.1467203015212988e-16],
            [80.76272828778677, 103.63533778098956, 2.1467203015212988e-16],
            [75.28670944763674, 103.90958415606923, 4.4994390158148434e-17],
            [69.81069097348343, 104.18383783893943, 4.4994390158148434e-17],
            [64.3346724995315, 104.45809152179953, 4.4994390158148434e-17],
            [58.85865439969237, 104.7323526745608, -4.794545294638242e-16],
            [53.382636427839834, 105.00661638264718, -4.794545294638242e-16],
            [47.90661845949938, 105.28088009055766, -4.794545294638242e-16],
            [42.430600626725905, 105.55514650533922, -4.0015318735950843e-16],
            [36.95458224280134, 105.82940191546724, -4.0015318735950843e-16],
            [34.41831277492078, 105.9564258906151, -4.0015318735950843e-16],
            [31.882043182242988, 106.0834473740443, 4.571367831276203e-16],
            [29.345773356827202, 106.21046421013982, 5.708602497135071e-16],
        ];
        let a_knots = [
            (0.00012764260588014642, 4),
            (16.448645532770932, 3),
            (32.89729106692796, 3),
            (69.90674353031204, 3),
            (86.35538908873193, 3),
            (102.80403464654692, 3),
            (119.25268019381248, 3),
            (126.8710252329722, 4),
        ];
        #[rustfmt::skip] // one control point per line
        let b_points = [
            [156.0578566425621, 99.86439419188874, 4.163336341579674e-16],
            [150.5818825877453, 100.1386840106007, 4.163270650128218e-16],
            [145.10590793006884, 100.41296179401824, -6.938893903907228e-18],
            [139.6299326177337, 100.68722650624294, -6.938893903907228e-18],
            [134.1539148106672, 100.96149334682003, -6.938893903907228e-18],
            [128.677896359317, 101.23574732373677, -3.2959746043559335e-16],
            [123.20187747919182, 101.50999273876141, -3.2959746043559335e-16],
            [110.88083499507142, 102.12704492275911, -3.2959746043559335e-16],
            [98.55979044432118, 102.7440558405083, -5.2909066017292616e-17],
            [86.23874741728523, 103.36109718369751, -5.2909066017292616e-17],
            [80.76272828778676, 103.63533778098957, -5.2909066017292616e-17],
            [75.28670944763674, 103.90958415606923, 3.08455518072126e-17],
            [69.81069097348343, 104.18383783893943, 3.08455518072126e-17],
            [64.33467249953148, 104.45809152179955, 3.08455518072126e-17],
            [58.858654399692355, 104.7323526745608, 6.305719835175694e-16],
            [53.38263642783981, 105.00661638264718, 6.305719835175694e-16],
            [47.90661845949936, 105.28088009055766, 6.305719835175694e-16],
            [42.430600626725884, 105.55514650533921, 4.279037601867926e-16],
            [36.95458224280132, 105.82940191546723, 4.279037601867926e-16],
            [34.41831277492077, 105.95642589061507, 4.279037601867926e-16],
            [31.882043182242978, 106.08344737404431, 3.6067510972517887e-16],
            [29.345773356827205, 106.21046421013982, 3.5175691932567927e-16],
        ];
        let b_knots = [
            (0.00012764260588014645, 4),
            (16.448645532770932, 3),
            (32.89729106692798, 3),
            (69.90674353031204, 3),
            (86.35538908873191, 3),
            (102.80403464654694, 3),
            (119.25268019381248, 3),
            (126.87102523297217, 4),
        ];
        let expand = |runs: &[(f64, usize)]| -> Vec<f64> {
            runs.iter()
                .flat_map(|&(k, m)| std::iter::repeat_n(k, m))
                .collect()
        };
        let (a, b) = (
            cubic(&a_points, expand(&a_knots)),
            cubic(&b_points, expand(&b_knots)),
        );
        // each edge's interval is its knots' domain
        let domain = |runs: &[(f64, usize)]| {
            crate::geom::extent1d::Extent1d::from_min_max(runs[0].0, runs[runs.len() - 1].0)
        };
        let (ia, ib) = (domain(&a_knots), domain(&b_knots));
        for (x, ix, y, iy) in [(&a, &ia, &b, &ib), (&b, &ib, &a, &ia)] {
            let d = coincidence_bound(x, ix, y, iy).unwrap();
            assert!(d <= 1e-9, "{d}");
        }
    }

    /// `TestSmTessellateBoundaries` (`tests/SM_API_test/src/TestSmBrep.cpp:1328`): a
    /// box's 12 edges are 2 points each; an edge without curve has none and makes the
    /// result incomplete; an invalid angle tolerance is refused.
    #[test]
    fn tessellate_boundaries_of_a_box() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::ZERO,
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let t = tessellate_boundaries(&k, &b, 5.0).unwrap();
        assert!(t.complete);
        assert_eq!(t.edges.len(), 12);
        assert_eq!(t.vertex_counts, vec![2; 12]);
        assert_eq!(t.points.len(), 24);

        b.edge_mut(t.edges[0]).unwrap().curve = None;
        let t = tessellate_boundaries(&k, &b, 5.0).unwrap();
        assert!(!t.complete);
        assert_eq!(t.vertex_counts.len(), 12);
        assert_eq!(t.vertex_counts[0], 0);
        assert_eq!(t.points.len(), 22);

        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                tessellate_boundaries(&k, &b, bad),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    const ALL: [BooleanOperation; 11] = [
        BooleanOperation::Unknown,
        BooleanOperation::Union,
        BooleanOperation::Intersection,
        BooleanOperation::Difference,
        BooleanOperation::ExclusiveOr,
        BooleanOperation::Merge,
        BooleanOperation::PartialMerge,
        BooleanOperation::Imprint,
        BooleanOperation::ImprintClassify,
        BooleanOperation::ExtractSeparate,
        BooleanOperation::Slice,
    ];

    #[test]
    fn kernel_operation_mapping() {
        for op in ALL {
            let expect = match op {
                BooleanOperation::Union => Some(0),
                BooleanOperation::Intersection => Some(1),
                BooleanOperation::Difference => Some(2),
                BooleanOperation::Merge => Some(3),
                _ => None,
            };
            assert_eq!(merge_breps_kernel_operation(op), expect, "{op:?}");
        }
    }

    #[test]
    fn extract_separate_is_rejected() {
        let mut k = Kernel::default();
        let e = boolean(
            &mut k,
            Brep::new(),
            Brep::new(),
            BooleanOperation::ExtractSeparate,
        )
        .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }));
        let e = boolean_with_options(
            &mut k,
            Brep::new(),
            Brep::new(),
            BooleanOperation::ExtractSeparate,
            MergeOptions::default(),
        )
        .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }));
    }

    /// Whether `call` reached the merge engine: it takes a mark (`SmNewMarkAndLock`),
    /// which the API's input validation never does. (On the empty operands of these
    /// tests its outcome is not compared with upstream.)
    fn reaches_merge<T>(k: &mut Kernel, call: impl FnOnce(&mut Kernel) -> Result<T>) -> bool {
        let next = k.context.current_mark(MarkType::NoMark);
        let _ = call(k);
        k.context.current_mark(MarkType::NoMark) != next
    }

    #[test]
    fn valid_operands_reach_the_merge() {
        let mut k = Kernel::default();
        for op in ALL {
            if op == BooleanOperation::ExtractSeparate {
                continue;
            }
            // The merge is built with a computed tolerance; the empty operands are not
            // manifold solids, and NonManifoldBoolean runs merge_p4's ManifoldBoolean on
            // the constructed engine.
            assert!(
                reaches_merge(&mut k, |k| boolean(k, Brep::new(), Brep::new(), op)),
                "{op:?}"
            );
        }
        assert!(reaches_merge(&mut k, |k| boolean_union(
            k,
            Brep::new(),
            Brep::new()
        )));
        assert!(reaches_merge(&mut k, |k| boolean_difference(
            k,
            Brep::new(),
            Brep::new()
        )));
        assert!(reaches_merge(&mut k, |k| boolean_intersection(
            k,
            Brep::new(),
            Brep::new()
        )));
        assert!(reaches_merge(&mut k, |k| boolean_merge(
            k,
            Brep::new(),
            Brep::new()
        )));
    }

    #[test]
    fn merge_breps_rejects_without_consuming() {
        let mut k = Kernel::default();
        for n in 0..2 {
            let mut breps: Vec<Brep> = (0..n).map(|_| Brep::new()).collect();
            let e = merge_breps(&mut k, &mut breps, BooleanOperation::Union).unwrap_err();
            assert!(matches!(e, SolidError::InvalidInput { .. }));
            assert_eq!(breps.len(), n);
        }
        for op in ALL {
            let mut breps: Vec<Brep> = (0..3).map(|_| Brep::new()).collect();
            if merge_breps_kernel_operation(op).is_some() {
                // The merge is constructed and runs.
                assert!(
                    reaches_merge(&mut k, |k| merge_breps(k, &mut breps, op)),
                    "{op:?}"
                );
            } else {
                let e = merge_breps(&mut k, &mut breps, op).unwrap_err();
                assert!(matches!(e, SolidError::InvalidInput { .. }), "{op:?}");
                assert_eq!(breps.len(), 3);
            }
        }
    }

    #[test]
    fn lists_and_trees_reach_the_merge() {
        let mut k = Kernel::default();
        let e = boolean_lists(&mut k, &[Brep::new()], &[], &[Brep::new()], &[], 1).unwrap_err();
        // the list operands are copied (topology.brep_p3) and the merge engine runs
        // (topology.brep_p4 is ported); on empty operands it fails in the engine
        assert!(
            !e.is_unported() && e.operation().starts_with("boolean::merge"),
            "{e:?}"
        );
        let mut breps = vec![Some(Brep::new()), Some(Brep::new())];
        let tree = vec![0, 1, -1];
        // The merge is constructed and runs.
        assert!(reaches_merge(&mut k, |k| boolean_trees(
            k, &mut breps, &tree
        )));
    }
    #[test]
    fn tree_api_preserves_defined_null_outputs_and_failure_slots() {
        let mut k = Kernel::default();
        let mut breps = vec![Some(Brep::new()), Some(Brep::new())];
        boolean_trees(&mut k, &mut breps, &[0, 0]).unwrap();
        assert_eq!(breps.len(), 3);
        assert!(breps.first().unwrap().is_some());
        assert!(breps.get(1).unwrap().is_none());
        assert!(breps.get(2).unwrap().is_some());
        let mut breps = vec![Some(Brep::new()), Some(Brep::new())];
        assert!(boolean_trees(&mut k, &mut breps, &[0, -1]).is_err());
        assert!(breps.first().unwrap().is_none());
        assert!(breps.get(1).unwrap().is_some());
    }

    #[test]
    fn combine_disjoint_breps_preserves_every_entity_attribute() {
        use crate::geom::attribute::{ids, Attribute, AttributeValue, Behavior};
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p1;
        use crate::EntityRef;

        let mut k = Kernel::default();
        let n = 100_u32;
        let mut breps = Vec::new();
        for i in 0..n {
            let mut b = create_box(
                &mut k,
                Point3::new(f64::from(i) * 20.0, 0.0, 0.0),
                10.0,
                10.0,
                10.0,
            )
            .unwrap();
            for (fi, f) in (0_u32..).zip(p1::faces(&b, None).unwrap()) {
                b.add_attribute(
                    EntityRef::Face(f),
                    Attribute::with_value(
                        ids::USER_1,
                        Behavior::Copy,
                        AttributeValue::Long(i64::from(i) * 100 + i64::from(fi)),
                    ),
                )
                .unwrap();
            }
            for (ei, e) in (0_u32..).zip(p1::edges(&b, None).unwrap()) {
                b.add_attribute(
                    EntityRef::Edge(e),
                    Attribute::with_value(
                        ids::USER_1,
                        Behavior::Copy,
                        AttributeValue::Long(100_000 + i64::from(i) * 100 + i64::from(ei)),
                    ),
                )
                .unwrap();
            }
            breps.push(b);
        }
        let merged = combine_disjoint_breps(&mut k, breps).unwrap();
        let faces = p1::faces(&merged, None).unwrap();
        let edges = p1::edges(&merged, None).unwrap();
        assert_eq!(faces.len(), (n as usize) * 6);
        assert_eq!(edges.len(), (n as usize) * 12);
        let mut face_tags: Vec<i64> = faces
            .iter()
            .map(|&f| {
                merged
                    .entity_attributes(EntityRef::Face(f))
                    .into_iter()
                    .find(|(_, a)| a.attribute_id() == ids::USER_1)
                    .and_then(|(_, a)| match a.value() {
                        AttributeValue::Long(v) => Some(*v),
                        _ => None,
                    })
                    .expect("missing face attribute")
            })
            .collect();
        face_tags.sort_unstable();
        let expected_faces: Vec<i64> = (0..n)
            .flat_map(|i| (0..6_u32).map(move |fi| i64::from(i) * 100 + i64::from(fi)))
            .collect();
        assert_eq!(face_tags, expected_faces);

        let mut edge_tags: Vec<i64> = edges
            .iter()
            .map(|&e| {
                merged
                    .entity_attributes(EntityRef::Edge(e))
                    .into_iter()
                    .find(|(_, a)| a.attribute_id() == ids::USER_1)
                    .and_then(|(_, a)| match a.value() {
                        AttributeValue::Long(v) => Some(*v),
                        _ => None,
                    })
                    .expect("missing edge attribute")
            })
            .collect();
        edge_tags.sort_unstable();
        let expected_edges: Vec<i64> = (0..n)
            .flat_map(|i| (0..12_u32).map(move |ei| 100_000 + i64::from(i) * 100 + i64::from(ei)))
            .collect();
        assert_eq!(edge_tags, expected_edges);
    }

    #[test]
    fn split_end_joins_single_and_multi_scale_match_exact_pairs() {
        use crate::math::Vec3;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::vertex;

        let mut k = Kernel::default();
        // Two boxes touching along the shared edge (x=10, y=10, z in [0,10]):
        // vertices along that edge coincide while living on separate shells.
        let a = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let b = create_box(&mut k, Vec3::new(10.0, 10.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let combined = combine_disjoint_breps(&mut k, vec![a, b]).unwrap();

        // Case 1: Single tolerance scale across all vertices (exercises the 14-cell half grid).
        let single = split_end_joins(&k, &combined).unwrap();
        assert_eq!(single.vertices.len(), 2);
        assert_eq!(single.edges.len(), 1);
        for &(keep, drop) in &single.vertices {
            let p = combined.vertex(keep).unwrap().point;
            let q = combined.vertex(drop).unwrap().point;
            assert!((p - q).length() <= 1e-6);
        }

        // Case 2: Perturb one shared vertex slightly across a cell boundary within tol and mix
        // tolerances (zero, tight 1e-6, and coarse 1e-2) so multi-scale grid runs.
        let mut multi_b = combined;
        let v_list = multi_b.vertex_list().to_vec();
        let (keep0, drop0) = single.vertices[0];
        multi_b.vertex_mut(drop0).unwrap().point += Vec3::new(2.0e-7, -2.0e-7, 1.0e-7);
        for (idx, &v) in v_list.iter().enumerate() {
            if v == keep0 || v == drop0 {
                continue;
            }
            if idx % 3 == 0 {
                multi_b.vertex_mut(v).unwrap().tolerance = 1.0e-2;
            } else if idx % 3 == 1 && !single.vertices.iter().any(|&(a, b)| a == v || b == v) {
                multi_b.vertex_mut(v).unwrap().tolerance = 0.0;
            }
        }
        let multi = split_end_joins(&k, &multi_b).unwrap();
        assert_eq!(multi.vertices, single.vertices);
        assert_eq!(multi.edges, single.edges);
        // Sanity check: every joined vertex pair still has live incident edges.
        for &(keep, drop) in &multi.vertices {
            assert!(!vertex::edges(&multi_b, keep, None).unwrap().is_empty());
            assert!(!vertex::edges(&multi_b, drop, None).unwrap().is_empty());
        }

        // Case 3: Singleton vertex polls cancellation / fuel once before returning no joins,
        // while an empty B-rep stays poll-free.
        let empty_b = Brep::default();
        let mut one_v_b = Brep::default();
        let _ = one_v_b.add_vertex(Vec3::ZERO);
        let mut k_zero_fuel = Kernel::default();
        k_zero_fuel.set_cancel_token(crate::kernel::CancelToken::with_fuel(0));
        assert!(split_end_joins(&k_zero_fuel, &empty_b).is_ok());
        assert!(matches!(
            split_end_joins(&k_zero_fuel, &one_v_b),
            Err(SolidError::OutOfFuel { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
