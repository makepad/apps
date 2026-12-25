
    use super::*;

    #[test]
    fn glue_or_squeeze_defaults_to_glue() {
        let k = &Kernel::default();
        // no common edge: glue
        let mut b = Brep::new();
        let v1 = b
            .add_vertex(crate::math::Point3::new(0.0, 0.0, 0.0))
            .unwrap();
        let v2 = b
            .add_vertex(crate::math::Point3::new(1.0, 0.0, 0.0))
            .unwrap();
        let (glue, squeeze, e) = glue_or_squeeze(k, &b, v1, v2, 1.0).unwrap();
        assert!(glue && !squeeze && e.is_none());
    }

    #[test]
    fn empty_lists_return_at_once() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let mut cb = DefaultStitchCallback::new();
        let mut s = Stitch::new(&mut cb, 0.01, true, true);
        let r = s.stitch_vertex_list(&mut k, &mut b, &mut []).unwrap();
        assert!(r.surviving.is_empty() && r.min_unstitched_vert_gap == BIG_DOUBLE);
        let r = s
            .split_edges_with_vertices(&mut k, &mut b, &mut [], &mut Vec::new())
            .unwrap();
        assert!(r.processed.is_empty() && r.max_vertex_gap == 0.0);
    }

    /// A loose planar face of `b` bounded by `curves` (one loop, in order).
    fn add_planar_face(k: &mut Kernel, b: &mut Brep, curves: &[Curve]) {
        use crate::topology::brep::p2::ArenaNotifyState;
        use crate::topology::brep::p8::{create_planar_faces_with_3d_curves, FaceBuildEnv};
        use crate::topology::loopuse::notify_ref;
        use crate::topology::topology_traverser::Marks;

        let mut state = ArenaNotifyState::new(b);
        let mut env = state.env(None);
        let mut marks = Marks::default();
        let this_face = |f: FaceId| notify_ref(EntityRef::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &this_face,
        };
        let region = b.infinite_region();
        create_planar_faces_with_3d_curves(k, b, region, curves, 0.01, &mut fenv).unwrap();
    }

    /// The line segments from each of `corners` to the next, round to the first.
    fn polygon(corners: &[crate::math::Point3]) -> Vec<Curve> {
        use crate::primitive::api_curves::create_line_segment;
        (0..corners.len())
            .map(|i| {
                let line = create_line_segment(corners[i], corners[(i + 1) % corners.len()]);
                Curve::from(line.unwrap())
            })
            .collect()
    }

    /// The faces of the cube `[lo, hi]^3` as loose planar faces of `b`, each loop
    /// counterclockwise about the outward normal (`inward`: about the inward one, the
    /// faces of a cavity).
    fn add_cube_faces(k: &mut Kernel, b: &mut Brep, lo: f64, hi: f64, inward: bool) {
        use crate::math::Point3;

        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        let (a, c) = (lo, hi);
        // each face counterclockwise seen from outside the cube
        let faces = [
            [p(a, a, a), p(a, c, a), p(c, c, a), p(c, a, a)], // z = lo
            [p(a, a, c), p(c, a, c), p(c, c, c), p(a, c, c)], // z = hi
            [p(a, a, a), p(c, a, a), p(c, a, c), p(a, a, c)], // y = lo
            [p(a, c, a), p(a, c, c), p(c, c, c), p(c, c, a)], // y = hi
            [p(a, a, a), p(a, a, c), p(a, c, c), p(a, c, a)], // x = lo
            [p(c, a, a), p(c, c, a), p(c, c, c), p(c, a, c)], // x = hi
        ];
        for mut corners in faces {
            if inward {
                corners.reverse();
            }
            add_planar_face(k, b, &polygon(&corners));
        }
    }

    /// The number of `b`'s regions that are voids (`is_void == 1`).
    fn void_count(b: &Brep) -> usize {
        bp1::regions(b, None)
            .unwrap()
            .into_iter()
            .filter(|&r| b.region(r).unwrap().is_void == 1)
            .count()
    }

    /// A cube of side 10 with a cube cavity of side 4, as twelve loose faces: the stitch
    /// closes both shells. The region inside the inner shell is a void (WR-569, the fork's
    /// tangency-labs/smlib@351c57c), as is the infinite region; upstream leaves it solid.
    #[test]
    fn stitched_solid_cavity_is_a_void() {
        let build = || {
            let mut k = Kernel::default();
            let mut b = crate::topology::brep::p3::new_brep(
                &mut k,
                crate::geom::tol::USE_DEFAULT,
                crate::geom::tol::USE_DEFAULT,
            )
            .unwrap();
            add_cube_faces(&mut k, &mut b, 0.0, 10.0, false);
            add_cube_faces(&mut k, &mut b, 3.0, 7.0, true);
            let r = stitch_into_solid(&mut k, &mut b).unwrap();
            assert!(r.produces_a_solid, "{r:?}");
            assert_eq!(r.lamina_edges, 0);
            assert_eq!(bp1::regions(&b, None).unwrap().len(), 3);
            b
        };
        // the infinite region and the cavity are voids, between them the material
        assert_eq!(void_count(&build()), 2);
    }

    /// (#21540) The same twelve loose faces sewn by `SmBrep::StitchFaces`, the cavity's
    /// faces turned either way and given before or after the cube's: both shells close
    /// (twelve edges glued on each cube), and the region inside the inner shell is a void,
    /// so every face lies between material and a void. The infinite region holds the outer
    /// shell, the material region the outer shell's other side first, then the inner
    /// shell, the cavity the inner shell's other side.
    #[test]
    fn stitch_faces_leaves_a_closed_cavity_void() {
        for (inward, cavity_first) in [(true, false), (false, false), (true, true), (false, true)] {
            let case = format!("inward {inward}, cavity first {cavity_first}");
            let mut k = Kernel::default();
            let mut b = crate::topology::brep::p3::new_brep(
                &mut k,
                crate::geom::tol::USE_DEFAULT,
                crate::geom::tol::USE_DEFAULT,
            )
            .unwrap();
            if cavity_first {
                add_cube_faces(&mut k, &mut b, 3.0, 7.0, inward);
            }
            add_cube_faces(&mut k, &mut b, 0.0, 10.0, false);
            if !cavity_first {
                add_cube_faces(&mut k, &mut b, 3.0, 7.0, inward);
            }
            let r =
                crate::topology::brep::p4::stitch_faces(&mut k, &mut b, 0.01, None, false).unwrap();
            assert_eq!((r.stitched_edges, r.lamina_edges), (24, 0), "{case}");
            assert_eq!(bp1::faces(&b, None).unwrap().len(), 12, "{case}");
            let infinite = b.infinite_region().unwrap();
            let mut regions: Vec<(bool, i32, usize)> = bp1::regions(&b, None)
                .unwrap()
                .into_iter()
                .map(|r| {
                    let region = b.region(r).unwrap();
                    (r == infinite, region.is_void, region.shells.len())
                })
                .collect();
            regions.sort_unstable();
            // (infinite, void flag, shells): the material, the cavity, the infinite region
            assert_eq!(
                regions,
                vec![(false, 0, 2), (false, 1, 1), (true, 1, 1)],
                "{case}"
            );
            // the material region's first shell is its outer one, across from the infinite
            // region's shell
            let material = bp1::regions(&b, None)
                .unwrap()
                .into_iter()
                .find(|&r| b.region(r).unwrap().is_void == 0)
                .unwrap();
            let outer = b.region(material).unwrap().shells[0];
            let outside = b.region(infinite).unwrap().shells[0];
            let mated = b.shell(outer).unwrap().mated_shells(&mut k, &b).unwrap();
            assert_eq!(mated, vec![outside], "{case}");
        }
    }

    /// A sheet of n x n loose unit squares, every face and edge tagged as an operation's history
    /// tags them, sews with its attributes gone through once for the vertices and once for the
    /// edges, however many squares there are, and each face keeps its own tag. Once per glue, as
    /// before, a sew of 2,086 patches spent 7 of its 9 seconds on it.
    #[test]
    fn a_sew_goes_through_the_attributes_once_per_pass() {
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::math::Point3;

        const TAG: u64 = 0x7000_0761;
        for n in [2_i32, 6] {
            let mut k = Kernel::default();
            let mut b = crate::topology::brep::p3::new_brep(
                &mut k,
                crate::geom::tol::USE_DEFAULT,
                crate::geom::tol::USE_DEFAULT,
            )
            .unwrap();
            for i in 0..n * n {
                let (x, y) = (f64::from(i % n), f64::from(i / n));
                let corners = [
                    Point3::new(x, y, 0.0),
                    Point3::new(x + 1.0, y, 0.0),
                    Point3::new(x + 1.0, y + 1.0, 0.0),
                    Point3::new(x, y + 1.0, 0.0),
                ];
                add_planar_face(&mut k, &mut b, &polygon(&corners));
            }
            let faces = b.face_list().to_vec();
            let edges = b.edge_list().to_vec();
            let tagged = faces.iter().map(|&f| EntityRef::Face(f));
            let tagged = tagged.chain(edges.iter().map(|&e| EntityRef::Edge(e)));
            for (i, e) in (0_i64..).zip(tagged) {
                b.add_attribute(e, Attribute::long(TAG, i, Behavior::Copy))
                    .unwrap();
            }
            let _ = crate::topology::brep::p2::restored::take();
            let r =
                crate::topology::brep::p4::stitch_faces(&mut k, &mut b, 0.01, None, false).unwrap();
            let times = crate::topology::brep::p2::restored::take();

            let (inner, rim) = (2 * n * (n - 1), 4 * n);
            assert_eq!(i64::from(inner), i64::from(r.stitched_edges));
            assert_eq!(i64::from(rim), i64::from(r.lamina_edges));
            assert_eq!(times, 2, "{n} x {n} squares");
            for (i, &f) in (0_i64..).zip(&faces) {
                let tags: Vec<_> = b
                    .entity_attributes(EntityRef::Face(f))
                    .into_iter()
                    .map(|(_, a)| a.long_value())
                    .collect();
                assert_eq!(tags, [Some(i)], "{n} x {n} squares, face {i}");
            }
        }
    }

    /// (#2506) Four loose faces end on the z axis from the origin to (0, 0, 1): two half
    /// squares in y = 0, leaving it along +x and -x, and two half squares in x = 0
    /// bounded there by the bumps (0, ±8 t (1 - t) (t - 1/2)^2, t), leaving it along +y
    /// and -y. The bumps have the axis's end points and touch it at its mid point, but
    /// lie 0.094 off it at t = 1/4: they are not on it, so they are neither glued nor
    /// between the two faces in y = 0 round it, and those two are glued. Judging the
    /// bumps by the mid point alone counts them as on the axis, one on each side of the
    /// pair, and leaves all 16 edges lamina.
    #[test]
    fn stitch_glues_a_pair_past_curves_that_only_touch_its_mid_point() {
        use crate::math::Point3;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::primitive::api_curves::create_line_segment;

        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let (o, top) = (p(0.0, 0.0, 0.0), p(0.0, 0.0, 1.0));
        add_planar_face(
            &mut k,
            &mut b,
            &polygon(&[o, p(1.0, 0.0, 0.0), p(1.0, 0.0, 1.0), top]),
        );
        add_planar_face(
            &mut k,
            &mut b,
            &polygon(&[o, top, p(-1.0, 0.0, 1.0), p(-1.0, 0.0, 0.0)]),
        );
        for side in [1.0, -1.0] {
            // 8 t (1 - t) (t - 1/2)^2 in the Bernstein basis of degree 4, z = t
            let y = [0.0, 0.5, -2.0 / 3.0, 0.5, 0.0];
            let pw = (0..5)
                .map(|i| CPoint::new(0.0, side * y[i], i as f64 / 4.0, NOW))
                .collect();
            let knots = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
            let bump = BSplineCurve::from_nurb(NurbCurve::new(pw, 4, knots).unwrap(), 3, false);
            let line = |a: Point3, c: Point3| Curve::from(create_line_segment(a, c).unwrap());
            let curves = [
                Curve::from(bump),
                line(top, p(0.0, side, 1.0)),
                line(p(0.0, side, 1.0), p(0.0, side, 0.0)),
                line(p(0.0, side, 0.0), o),
            ];
            add_planar_face(&mut k, &mut b, &curves);
        }
        let r = stitch_into_shell(&mut k, &mut b, true, 0.01).unwrap();
        // 16 edges, the two in y = 0 on the axis glued into one
        let edges = bp1::edges(&b, None).unwrap();
        let mut lamina = 0;
        for &e in &edges {
            lamina += usize::from(edge::is_lamina(&b, e).unwrap());
        }
        assert_eq!((edges.len(), lamina), (15, 14), "{r:?}");
    }

    /// (#2506) A strip 0.02 wide in y = 0, from x = 0 to 0.02, and two faces leaving its
    /// long sides almost in its plane, one 0.01 above it and one 0.01 below (the
    /// T-junction sliver of the difftest case `cov_tjunc11`). At a stitch tolerance of
    /// 0.1 the strip's two long sides are one curve, and gluing them collapses the strip.
    /// Round that curve the strip leaves it in both directions, so it has no place in a
    /// radial order: the radial check must not hold the pair apart, though the faces'
    /// angles alone would put one neighbour on each side of it.
    #[test]
    fn radial_glue_leaves_a_face_meeting_the_curve_twice_to_the_gluing() {
        use crate::math::Point3;

        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let faces = [
            [
                p(0.0, 0.0, 0.0),
                p(0.02, 0.0, 0.0),
                p(0.02, 0.0, 1.0),
                p(0.0, 0.0, 1.0),
            ],
            [
                p(0.0, 0.0, 0.0),
                p(0.0, 0.0, 1.0),
                p(-1.0, 0.01, 1.0),
                p(-1.0, 0.01, 0.0),
            ],
            [
                p(0.02, 0.0, 0.0),
                p(1.02, -0.01, 0.0),
                p(1.02, -0.01, 1.0),
                p(0.02, 0.0, 1.0),
            ],
        ];
        for corners in &faces {
            add_planar_face(&mut k, &mut b, &polygon(corners));
        }
        // the edges from z = 0 to z = 1 at x = 0 or 0.02 in y = 0, by face
        let on_line = |k: &Kernel, b: &Brep, f: FaceId| -> Vec<EdgeId> {
            bp1::edges(b, None)
                .unwrap()
                .into_iter()
                .filter(|&e| {
                    let ivl = edge::interval(b, e).unwrap();
                    let c = curve_of(b, e).unwrap();
                    let (s, t) = (
                        c.evaluate_point(k, ivl.min()).unwrap(),
                        c.evaluate_point(k, ivl.max()).unwrap(),
                    );
                    edge::faces(b, e, None).unwrap() == [f]
                        && s.y == 0.0
                        && t.y == 0.0
                        && s.x == t.x
                        && s.z != t.z
                })
                .collect()
        };
        let all = bp1::faces(&b, None).unwrap();
        let strip = on_line(&k, &b, all[0]);
        let others: Vec<EdgeId> = all[1..].iter().flat_map(|&f| on_line(&k, &b, f)).collect();
        assert_eq!((strip.len(), others.len()), (2, 2));
        let ivl = edge::interval(&b, strip[0]).unwrap();
        let pv = curve_of(&b, strip[0])
            .unwrap()
            .evaluate(&k, ivl.mid(), 1, true, true)
            .unwrap();
        let second = edge::interval(&b, strip[1]).unwrap().mid();
        let glue = RadialGlue {
            point: pv[0],
            axis: pv[1],
            tolerance: 0.1,
            fast: true,
        };
        let crosses = glue
            .crosses(
                &mut k,
                &mut b,
                (strip[0], ivl.mid()),
                (strip[1], second),
                &others,
            )
            .unwrap();
        assert!(!crosses);
    }

    /// (#2506) Four half squares end on the z axis from the origin to (0, 0, 1) or near
    /// it, leaving it along +x, +y, -x and -y; the one along -y ends on the line x = 0.05,
    /// and its edge there has tolerance 0.1. At a stitch tolerance of 0.01 the gluing
    /// would glue that edge to the edge along +x, since their own tolerance (the sum of
    /// their edges') covers the 0.05 gap, so it is on the curve, and it lies between the
    /// faces along +x and -x on the side the face along +y does not: the pair crosses.
    /// Taking the pair's own tolerance (0.01) for every edge leaves the edge at 0.05 off
    /// the curve.
    #[test]
    fn radial_glue_takes_each_edge_on_the_curve_at_its_own_tolerance() {
        use crate::math::Point3;

        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let (o, top) = (p(0.0, 0.0, 0.0), p(0.0, 0.0, 1.0));
        let faces = [
            [o, p(1.0, 0.0, 0.0), p(1.0, 0.0, 1.0), top],
            [o, top, p(0.0, 1.0, 1.0), p(0.0, 1.0, 0.0)],
            [o, top, p(-1.0, 0.0, 1.0), p(-1.0, 0.0, 0.0)],
            [
                p(0.05, 0.0, 0.0),
                p(0.05, -1.0, 0.0),
                p(0.05, -1.0, 1.0),
                p(0.05, 0.0, 1.0),
            ],
        ];
        for corners in &faces {
            add_planar_face(&mut k, &mut b, &polygon(corners));
        }
        // each face's edge from z = 0 to z = 1 at y = 0 and x = 0 or 0.05, in the order of
        // `faces`
        let all = bp1::faces(&b, None).unwrap();
        let on_line: Vec<EdgeId> = all
            .iter()
            .map(|&f| {
                let found: Vec<EdgeId> = bp1::edges(&b, None)
                    .unwrap()
                    .into_iter()
                    .filter(|&e| {
                        let ivl = edge::interval(&b, e).unwrap();
                        let c = curve_of(&b, e).unwrap();
                        let (s, t) = (
                            c.evaluate_point(&k, ivl.min()).unwrap(),
                            c.evaluate_point(&k, ivl.max()).unwrap(),
                        );
                        edge::faces(&b, e, None).unwrap() == [f]
                            && s.y == 0.0
                            && t.y == 0.0
                            && s.x == t.x
                            && s.x.abs() < 0.1
                            && s.z != t.z
                    })
                    .collect();
                assert_eq!(found.len(), 1);
                found[0]
            })
            .collect();
        edge::set_tolerance(&mut b, on_line[3], 0.1, false, false).unwrap();
        let pair_tolerance =
            edge::tolerance(&b, on_line[0]).unwrap() + edge::tolerance(&b, on_line[2]).unwrap();
        assert!(pair_tolerance < 0.01, "{pair_tolerance}");
        let ivl = edge::interval(&b, on_line[0]).unwrap();
        let pv = curve_of(&b, on_line[0])
            .unwrap()
            .evaluate(&k, ivl.mid(), 1, true, true)
            .unwrap();
        let second = edge::interval(&b, on_line[2]).unwrap().mid();
        let glue = RadialGlue {
            point: pv[0],
            axis: pv[1],
            tolerance: 0.01,
            fast: true,
        };
        let crosses = glue
            .crosses(
                &mut k,
                &mut b,
                (on_line[0], ivl.mid()),
                (on_line[2], second),
                &[on_line[1], on_line[3]],
            )
            .unwrap();
        assert!(crosses);
    }

    #[test]
    fn shell_without_tolerance_range_is_a_no_op() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let r = stitch_into_shell(&mut k, &mut b, true, 0.0).unwrap();
        assert_eq!(r.stitched_edges, 0);
        let r = stitch_into_shell(&mut k, &mut b, false, f64::NAN).unwrap();
        assert_eq!(r.max_edge_gap, 0.0);
    }

    /// When `per_entity_candidate_split` is enabled, a candidate face whose lamina edge meets
    /// a T-junction vertex on pre-existing non-candidate faces still splits and sews along both
    /// halves even though the non-candidate vertices and edges appear earlier in traversal order.
    #[test]
    fn per_entity_candidate_split_splits_candidate_edge_after_non_candidate_entities() {
        use crate::math::Point3;
        use crate::topology::face::p4 as face4;

        let run = |per_entity: bool| -> (u64, u64) {
            let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
            let mut k = Kernel::default();
            let mut b = crate::topology::brep::p3::new_brep(
                &mut k,
                crate::geom::tol::USE_DEFAULT,
                crate::geom::tol::USE_DEFAULT,
            )
            .unwrap();
            // Two non-candidate squares sharing the T-junction vertex (1, 0, 0) along y = 0,
            // created first so their vertices and edges precede the candidate face in the B-rep.
            add_planar_face(
                &mut k,
                &mut b,
                &polygon(&[
                    p(0.0, 0.0, 0.0),
                    p(1.0, 0.0, 0.0),
                    p(1.0, 1.0, 0.0),
                    p(0.0, 1.0, 0.0),
                ]),
            );
            add_planar_face(
                &mut k,
                &mut b,
                &polygon(&[
                    p(1.0, 0.0, 0.0),
                    p(2.0, 0.0, 0.0),
                    p(2.0, 1.0, 0.0),
                    p(1.0, 1.0, 0.0),
                ]),
            );
            // Candidate face whose top edge runs straight from (0, 0, 0) to (2, 0, 0) without a
            // vertex at (1, 0, 0).
            add_planar_face(
                &mut k,
                &mut b,
                &polygon(&[
                    p(0.0, -1.0, 0.0),
                    p(2.0, -1.0, 0.0),
                    p(2.0, 0.0, 0.0),
                    p(0.0, 0.0, 0.0),
                ]),
            );
            let faces = bp1::faces(&b, None).unwrap();
            let candidate = faces[2];
            let cand_verts = face4::vertices(&b, candidate, None, false, None).unwrap();
            let cand_edges = face4::edges(&b, candidate, None, false, None).unwrap();

            let mut cb = DefaultStitchCallback::new();
            let mut stitch = Stitch::new(&mut cb, 1e-4, false, true);
            stitch.making_manifold_solid = true;
            stitch.split_edges_with_vertices = true;
            stitch.per_entity_candidate_split = per_entity;
            let r = stitch
                .do_stitching(
                    &mut k,
                    &mut b,
                    Some(&cand_verts),
                    Some(&cand_edges),
                    MinGapRequest::default(),
                )
                .unwrap();
            (r.stitched_edges, r.lamina_edges)
        };

        // Upstream behavior latches both flags to false on the first non-candidate entities,
        // so the candidate edge is never split at (1, 0, 0) and neither half sews.
        assert_eq!(run(false).0, 0);
        // With per-entity candidate splitting, (1, 0, 0) splits the candidate edge and both
        // halves sew cleanly.
        assert_eq!(run(true).0, 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
