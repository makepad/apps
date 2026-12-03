
    use super::{centre_wide_vertices, ends_within};
    use crate::error::Result;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::vector3d::Vec3;
    use crate::kernel::Kernel;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::Brep;
    use crate::Point3;

    /// `f` on a 10 mm box at the origin, in a kernel of its own.
    fn with_box(f: impl FnOnce(&mut Kernel, &mut Brep) -> Result<()>) -> Result<()> {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0)?;
        f(&mut k, &mut b)
    }

    /// Every vertex's point and tolerance and every edge's tolerance, to compare bit for bit.
    fn tolerance_state(b: &Brep) -> Vec<u64> {
        let mut s = Vec::new();
        for &v in b.vertex_list() {
            let r = b.vertex(v).unwrap();
            s.extend([r.point.x, r.point.y, r.point.z, r.tolerance].map(f64::to_bits));
        }
        for &e in b.edge_list() {
            s.push(b.edge(e).unwrap().tolerance.to_bits());
        }
        s
    }

    /// A box corner pushed 4 µm off its edges' ends with a tolerance past `Test #82`'s limit, as a
    /// grazing cut leaves one: `centre_wide_vertices` puts it back on the ends and sets a tolerance
    /// inside the limit that still covers every edge end there, 3D curve and UV trim.
    #[test]
    fn a_wide_vertex_is_centred_on_its_edges_ends() {
        with_box(|k, b| {
            let limit = crate::geom::tol::LARGE_SMALL_SIZE_RATIO * b.tolerance();
            let v = b.vertex_list()[0];
            let corner = b.vertex(v)?.point;
            b.vertex_mut(v)?.point = corner + Vec3::new(0.004, 0.0, 0.0);
            b.vertex_mut(v)?.tolerance = 5.0 * limit;
            centre_wide_vertices(k, b)?;
            let r = b.vertex(v)?;
            assert!(
                r.point.distance(corner) < 1e-9,
                "{:?} for {corner:?}",
                r.point
            );
            assert!(r.tolerance <= limit, "{} > {limit}", r.tolerance);
            for &w in b.vertex_list() {
                assert!(b.vertex(w)?.tolerance <= limit);
                assert!(ends_within(k, b, w)?, "an edge end outside vertex {w:?}");
            }
            Ok(())
        })
        .unwrap();
    }

    /// The same corner with an edge already wider than the limit: no tolerance it could get would
    /// pass, so the vertex and every tolerance stay exactly as they were.
    #[test]
    fn a_vertex_whose_move_does_not_fit_is_left_as_it_was() {
        with_box(|k, b| {
            let limit = crate::geom::tol::LARGE_SMALL_SIZE_RATIO * b.tolerance();
            let v = b.vertex_list()[0];
            let corner = b.vertex(v)?.point;
            b.vertex_mut(v)?.point = corner + Vec3::new(0.004, 0.0, 0.0);
            b.vertex_mut(v)?.tolerance = 5.0 * limit;
            let e = crate::topology::vertex::edges(b, v, None)?[0];
            b.edge_mut(e)?.tolerance = 2.0 * limit;
            let before = tolerance_state(b);
            centre_wide_vertices(k, b)?;
            assert_eq!(tolerance_state(b), before);
            Ok(())
        })
        .unwrap();
    }

    /// A body whose vertices are all inside the limit is not touched.
    #[test]
    fn a_body_inside_the_limit_is_unchanged() {
        with_box(|k, b| {
            let before = tolerance_state(b);
            centre_wide_vertices(k, b)?;
            assert_eq!(tolerance_state(b), before);
            Ok(())
        })
        .unwrap();
    }

    /// Corner 0 of a 10 mm box, the box's `Test #82` limit, and the vertex.
    fn corner_and_limit(b: &Brep) -> (crate::topology::VertexId, Point3, f64) {
        let v = b.vertex_list()[0];
        let limit = crate::geom::tol::LARGE_SMALL_SIZE_RATIO * b.tolerance();
        (v, b.vertex(v).unwrap().point, limit)
    }

    /// Moves the UV trim of one use of an edge at `v` by `du` along u, every 3D curve left as it
    /// is; how far its points moved on its face's (planar) surface. Panics without a trim there.
    fn shift_a_trim(
        k: &Kernel,
        b: &mut Brep,
        v: crate::topology::VertexId,
        du: f64,
    ) -> std::result::Result<f64, crate::SolidError> {
        use crate::topology::{edgeuse, vertex};
        use crate::{Point2, Point3};

        for e in vertex::edges(b, v, None)? {
            for eu in b.edge(e)?.edgeuses.clone() {
                let Some(f) = edgeuse::p1::face(b, eu)? else {
                    continue;
                };
                let (Some(trim), Some(surface)) = (
                    b.edgeuse(eu)?.uv_trim_curve.as_ref(),
                    b.face(f)?.surface.as_ref(),
                ) else {
                    continue;
                };
                let t = trim.natural_interval().min();
                let was = trim.evaluate_point(k, t)?;
                let was = surface.evaluate_point(k, Point2::new(was.x, was.y))?;
                let along_u = Axis2Placement::new(
                    Point3::new(du, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                );
                let trim = b
                    .edgeuse_mut(eu)?
                    .uv_trim_curve
                    .as_mut()
                    .expect("the trim read above");
                trim.transform(k, &along_u, None)?;
                let now = trim.evaluate_point(k, t)?;
                let surface = b.face(f)?.surface.as_ref().expect("the surface read above");
                let moved = surface
                    .evaluate_point(k, Point2::new(now.x, now.y))?
                    .distance(was);
                if moved > 0.5 * du.abs() {
                    return Ok(moved);
                }
                // the trim ends on the surface's edge, where it is clamped: shift it inward instead
                let back = Axis2Placement::new(
                    Point3::new(-2.0 * du, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                );
                let trim = b
                    .edgeuse_mut(eu)?
                    .uv_trim_curve
                    .as_mut()
                    .expect("the trim read above");
                trim.transform(k, &back, None)?;
                let now = trim.evaluate_point(k, t)?;
                let surface = b.face(f)?.surface.as_ref().expect("the surface read above");
                return Ok(surface
                    .evaluate_point(k, Point2::new(now.x, now.y))?
                    .distance(was));
            }
        }
        panic!("no edge at the corner has a UV trim");
    }

    /// `ends_within` against an independent distance: with every edge end at a box corner, the
    /// vertex moved off by less than its tolerance plus its tightest edge's has them within, and by
    /// more than its tolerance plus its widest edge's has them outside.
    #[test]
    fn ends_within_measures_each_end_against_both_tolerances() {
        with_box(|k, b| {
            let (v, corner, _) = corner_and_limit(b);
            let edge_tols: Vec<f64> = crate::topology::vertex::edges(b, v, None)?
                .iter()
                .map(|&e| b.edge(e).unwrap().tolerance)
                .collect();
            let vt = b.vertex(v)?.tolerance;
            let tightest = vt + edge_tols.iter().copied().fold(f64::MAX, f64::min);
            let widest = vt + edge_tols.iter().copied().fold(0.0, f64::max);
            b.vertex_mut(v)?.point = corner + Vec3::new(0.99 * tightest, 0.0, 0.0);
            assert!(
                ends_within(k, b, v)?,
                "{} inside {tightest}",
                0.99 * tightest
            );
            b.vertex_mut(v)?.point = corner + Vec3::new(1.01 * widest, 0.0, 0.0);
            assert!(!ends_within(k, b, v)?, "{} outside {widest}", 1.01 * widest);
            Ok(())
        })
        .unwrap();
    }

    /// A UV trim whose end is off the vertex is caught although every 3D curve end is on it.
    #[test]
    fn ends_within_sees_a_trim_end_off_its_vertex() {
        with_box(|k, b| {
            let (v, _, limit) = corner_and_limit(b);
            assert!(ends_within(k, b, v)?);
            let moved = shift_a_trim(k, b, v, 0.05)?;
            assert!(moved > 2.0 * limit, "the trim moved {moved}");
            assert!(!ends_within(k, b, v)?);
            Ok(())
        })
        .unwrap();
    }

    /// Corner 0 pushed 4 µm off with a tolerance five times the limit, and one of its edges ending
    /// 3 µm short of it, so a kept move spreads that edge's tolerance and its far vertex's; with
    /// `trim_off` a UV trim at the corner is also moved 50 µm. The corner vertex, the far vertex and
    /// the far vertex's tolerance before.
    fn spread_corner(
        k: &Kernel,
        b: &mut Brep,
        trim_off: bool,
    ) -> std::result::Result<
        (crate::topology::VertexId, crate::topology::VertexId, f64),
        crate::SolidError,
    > {
        use crate::topology::{edge, vertex};

        let (v, corner, limit) = corner_and_limit(b);
        let e = vertex::edges(b, v, None)?[0];
        let ivl = edge::interval(b, e)?;
        let length = {
            let c = edge::curve(b, e)?.expect("a box edge has a curve");
            c.evaluate_point(k, ivl.min())?
                .distance(c.evaluate_point(k, ivl.max())?)
        };
        let dt = 0.003 * (ivl.max() - ivl.min()) / length;
        let mut short = ivl;
        if edge::start_end_vertices(b, e)?.0 == Some(v) {
            short.set_min(ivl.min() + dt)?;
        } else {
            short.set_max(ivl.max() - dt)?;
        }
        edge::set_interval(b, e, &short)?;
        let c = edge::curve(b, e)?.expect("a box edge has a curve");
        let nearest = c
            .evaluate_point(k, short.min())?
            .distance(corner)
            .min(c.evaluate_point(k, short.max())?.distance(corner));
        assert!(
            (nearest - 0.003).abs() < 1e-9,
            "the edge ends {nearest} from the corner"
        );
        b.vertex_mut(v)?.point = corner + Vec3::new(0.004, 0.0, 0.0);
        b.vertex_mut(v)?.tolerance = 5.0 * limit;
        if trim_off {
            let moved = shift_a_trim(k, b, v, 0.05)?;
            assert!(moved > 2.0 * limit, "the trim moved {moved}");
        }
        let far = edge::other_vertex(b, e, Some(v))?.expect("a box edge has two vertices");
        Ok((v, far, b.vertex(far)?.tolerance))
    }

    /// The control for the next test: without the trim off, the move is kept and spreads the
    /// shortened edge's tolerance to its far vertex.
    #[test]
    fn a_kept_move_spreads_its_edges_tolerances() {
        with_box(|k, b| {
            let (v, corner, limit) = corner_and_limit(b);
            let (_, far, far_was) = spread_corner(k, b, false)?;
            centre_wide_vertices(k, b)?;
            assert!(
                b.vertex(v)?.point.distance(corner) < 0.002,
                "{:?}",
                b.vertex(v)?.point
            );
            assert!(
                b.vertex(far)?.tolerance > far_was,
                "far vertex {} not spread",
                b.vertex(far)?.tolerance
            );
            for &w in b.vertex_list() {
                assert!(b.vertex(w)?.tolerance < limit);
                assert!(ends_within(k, b, w)?, "an edge end outside vertex {w:?}");
            }
            Ok(())
        })
        .unwrap();
    }

    /// The same corner with a UV trim end 50 µm off: the move reaches the spread of the edges'
    /// tolerances and is then refused, so every point and tolerance (the far vertex's included) is
    /// put back bit for bit, and the corner's cached gaps are those of where it is again.
    #[test]
    fn a_move_refused_after_its_tolerances_spread_is_put_back() {
        use crate::topology::{vertex, vertexuse};

        with_box(|k, b| {
            let (v, far, far_was) = spread_corner(k, b, true)?;
            let before = tolerance_state(b);
            centre_wide_vertices(k, b)?;
            assert_eq!(tolerance_state(b), before);
            assert_eq!(b.vertex(far)?.tolerance.to_bits(), far_was.to_bits());
            for vu in vertex::vertexuses(b, v)? {
                let cached =
                    vertexuse::vertex_edge_gap(k, b, vu, false)?.map(|g| g.gap_3d.to_bits());
                let fresh = vertexuse::vertex_edge_gap(k, b, vu, true)?.map(|g| g.gap_3d.to_bits());
                assert_eq!(cached, fresh, "a stale vertex/edge gap");
                let cached =
                    vertexuse::vertex_face_gap(k, b, vu, false)?.map(|g| g.gap_3d.to_bits());
                let fresh = vertexuse::vertex_face_gap(k, b, vu, true)?.map(|g| g.gap_3d.to_bits());
                assert_eq!(cached, fresh, "a stale vertex/face gap");
            }
            Ok(())
        })
        .unwrap();
    }

    /// Failed test numbers of the level-2 check of `b`.
    fn failed_tests(k: &mut Kernel, b: &mut Brep) -> Vec<u32> {
        use crate::topology::brep::validation::{check_brep, CheckLevel};
        let c = check_brep(k, b, CheckLevel::Level2).unwrap();
        c.pointer_reports
            .reports()
            .iter()
            .chain(c.reports.reports())
            .filter(|r| !r.ok)
            .map(|r| r.test_index as u32)
            .collect()
    }

    /// `Test #82` holds under `LARGE_SMALL_SIZE_RATIO` times the body's tolerance as before. From
    /// that limit up to `GROWTH_PAST_RATIO` times it the ratio no longer decides: the vertex is
    /// accepted when its ball reaches no face or edge it does not bound, refused (test 82) when it
    /// does. Past that a tolerance would be absorbing a misplaced vertex: refused whatever its
    /// ball clears. In the 10 x 10 x 10 box the nearest non-incident face is 10 away, so 1 x and
    /// 2 x the limit clear and 2.5 x and 50 x are refused. In a box 1.5 x the limit wide the
    /// nearest is that far: a corner tolerance of 0.9 of it clears, 1.1 and 1.2 pass
    /// through it.
    #[test]
    fn a_vertex_past_the_ratio_limit_is_accepted_only_where_its_ball_clears_other_topology() {
        for (factor, refused) in [
            (0.999_999, false),
            (1.0, false),
            (2.0, false),
            (2.5, true),
            (50.0, true),
        ] {
            with_box(|k, b| {
                let (v, _, limit) = corner_and_limit(b);
                b.vertex_mut(v)?.tolerance = factor * limit;
                let failed = failed_tests(k, b);
                assert_eq!(
                    failed.contains(&82),
                    refused,
                    "at {factor} x limit: {failed:?}"
                );
                Ok(())
            })
            .unwrap();
        }
        for (radius, refused) in [(0.9, false), (1.1, true), (1.2, true)] {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 2.0, 3.0).unwrap();
            // a body tolerance whose limit is 1000 / 1500: the nearest non-incident face (x = 1)
            // is 1.5 x the limit away, so the radii below are 1.35 x to 1.8 x it
            b.set_tolerance(1.0 / 1500.0);
            // Tests 6 and 83 hold the face and vertex zones above 0.99 x the body's, so the
            // coarser body takes its zones with it.
            for f in b.face_list().to_vec() {
                b.face_mut(f).unwrap().tolerance = 1.0 / 1500.0;
            }
            for e in b.edge_list().to_vec() {
                b.edge_mut(e).unwrap().tolerance = 1.0 / 1500.0;
            }
            for w in b.vertex_list().to_vec() {
                b.vertex_mut(w).unwrap().tolerance = 1.0 / 1500.0;
            }
            let v = b.vertex_list()[0];
            b.vertex_mut(v).unwrap().tolerance = radius;
            assert_eq!(
                failed_tests(&mut k, &mut b).contains(&82),
                refused,
                "1 x 2 x 3 box, corner tolerance {radius}"
            );
        }
    }

    /// So the pass treats the limit itself as outside: a vertex at it is centred to a tolerance
    /// under it, and a move that would need exactly the limit is not kept.
    #[test]
    fn the_limit_itself_is_outside() {
        with_box(|k, b| {
            let (v, corner, limit) = corner_and_limit(b);
            b.vertex_mut(v)?.point = corner + Vec3::new(0.004, 0.0, 0.0);
            b.vertex_mut(v)?.tolerance = limit;
            centre_wide_vertices(k, b)?;
            assert!(b.vertex(v)?.point.distance(corner) < 1e-9);
            assert!(
                b.vertex(v)?.tolerance < limit,
                "{} at {limit}",
                b.vertex(v)?.tolerance
            );
            Ok(())
        })
        .unwrap();
        with_box(|k, b| {
            let (v, corner, limit) = corner_and_limit(b);
            b.vertex_mut(v)?.point = corner + Vec3::new(0.004, 0.0, 0.0);
            b.vertex_mut(v)?.tolerance = 5.0 * limit;
            let e = crate::topology::vertex::edges(b, v, None)?[0];
            b.edge_mut(e)?.tolerance = limit;
            let before = tolerance_state(b);
            centre_wide_vertices(k, b)?;
            assert_eq!(tolerance_state(b), before);
            Ok(())
        })
        .unwrap();
    }

    /// Cancelled at any poll of the pass, on a move that would be kept and spreads its edges'
    /// tolerances: the pass returns `Cancelled`, never a quiet fallback, and puts every point and
    /// tolerance back bit for bit, wherever the cancellation fell (before or after the spread).
    #[test]
    fn a_cancelled_pass_returns_cancelled_and_puts_everything_back() {
        use crate::kernel::CancelToken;

        // (polls made, and for a pass that failed: whether it was `Cancelled`, whether all is back)
        let polls = |n: u64| {
            let mut out = None;
            with_box(|k, b| {
                spread_corner(k, b, false)?;
                let before = tolerance_state(b);
                let token = CancelToken::after_polls(n);
                let was = k.cancel.replace(token.clone());
                let r = centre_wide_vertices(k, b);
                k.cancel = was;
                let made = token.polls().unwrap();
                out = Some(match r {
                    Ok(()) => (made, None),
                    Err(e) => (made, Some((e.is_cancelled(), tolerance_state(b) == before))),
                });
                Ok(())
            })
            .unwrap();
            out.unwrap()
        };
        let (all, finished) = polls(u64::MAX);
        assert!(finished.is_none(), "uncancelled, the pass runs through");
        assert!(all > 0, "the pass never polls its kernel");
        for n in 1..=all {
            let (_, r) = polls(n);
            assert_eq!(r, Some((true, true)), "cancelled at poll {n} of {all}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
