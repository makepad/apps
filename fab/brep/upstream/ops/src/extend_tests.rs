
    use super::*;
    use solidcore::geom::axis2_placement::Axis2Placement;
    use solidcore::geom::vector3d::Vec3;
    use solidcore::surface::cone::Cone;
    use solidcore::surface::surface::SurfaceKind;

    use crate::session;
    use crate::sweep::{extrude, Curve, DraftCorner};
    use solidcore::math::det;

    /// The quarter cylinder sheet r 10, 20 high (the rig's `cov-extend-quarter-cylinder-along-
    /// its-axis`), and its order (the kernel's own lists).
    fn quarter() -> (Body, Order) {
        let mut k = Kernel::default();
        let pl = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y);
        let mut c = Cone::create_canonical(&k, &pl, 10.0, 10.0, 20.0, false, false).unwrap();
        c.adjust_step_uv_domain(&k, &Extent2d::from_bounds(0.0, 0.0, 90.0, 20.0))
            .unwrap();
        let (b, _) = sheet_on(&mut k, Surface::from(c), 1e-6).unwrap();
        let order = Order {
            split_edges: 0,
            faces: b.face_list().to_vec(),
            edges: b.edge_list().to_vec(),
            vertices: b.vertex_list().to_vec(),
        };
        (Body::new(b), order)
    }

    /// The record index of the edge through `p`.
    fn edge_at(body: &Body, order: &Order, p: [f64; 3]) -> usize {
        let k = Kernel::default();
        let b = body.lock();
        let p = solidcore::geom::vector3d::Point3::new(p[0], p[1], p[2]);
        order
            .edges
            .iter()
            .position(|&e| edge_distance(&k, &b, e, p) < 1e-9)
            .unwrap()
    }

    fn step_box(body: &Body) -> (SurfaceKind, Extent2d) {
        let k = Kernel::default();
        let b = body.lock();
        let f = b.face_list()[0];
        let s = face_p2::surface(&b, f).unwrap().unwrap();
        (s.kind().clone(), s.step_uv_domain_with_nurb(&k).unwrap())
    }

    #[test]
    fn the_quarter_cylinder_continues_along_its_axis_as_itself() {
        let (sheet, order) = quarter();
        // the top arc, through (10 cos 10, 10 sin 10, 20)
        let top = edge_at(&sheet, &order, [9.84807753012208, 1.7364817766693033, 20.0]);
        let out = extend_sheet(&sheet, &order, top, 5.0, Continuation::Natural).unwrap();
        let (kind, d) = step_box(&out);
        assert!(matches!(kind, SurfaceKind::Cone(_)));
        assert!(
            (d.min().y - 0.0).abs() < 1e-12 && (d.max().y - 25.0).abs() < 1e-12,
            "{d:?}"
        );
        assert!((d.max().x - d.min().x - 90.0).abs() < 1e-12);
        // the input is unchanged
        assert!((step_box(&sheet).1.max().y - 20.0).abs() < 1e-12);
    }

    #[test]
    fn round_the_axis_tangent_is_the_mirrored_spline() {
        let (sheet, order) = quarter();
        // the straight side at angle 90, through (0, 10, 10)
        let side = edge_at(&sheet, &order, [0.0, 10.0, 10.0]);
        let out = extend_sheet(&sheet, &order, side, 3.0, Continuation::Tangent).unwrap();
        // the kernel's Tangent run-off round the axis is the quarter's B-spline with its end
        // span mirrored, straight along the axis; given back its analytic kind (as SolidCraft's
        // Extend Sheet does) it is that spline section extruded along the axis, on the same
        // parameters, not the cylinder: the mirrored arc turns about another axis
        let kind = step_box(&out).0;
        assert!(
            matches!(kind, SurfaceKind::SurfOfExtrusion(_)),
            "{:?}",
            std::mem::discriminant(&kind)
        );
    }

    /// A body whose edge list is not in id order (as an importer may leave it): the record's
    /// edge is the sheet's own, not one of a renumbered copy (REVIEW2 finding 1).
    #[test]
    fn an_edge_list_out_of_id_order_extends_the_side_asked() {
        let (sheet, _) = quarter();
        {
            let mut b = sheet.lock();
            let mut edges = b.edge_list().to_vec();
            edges.reverse();
            b.set_edge_list(edges).unwrap();
        }
        let order = {
            let b = sheet.lock();
            Order {
                split_edges: 0,
                faces: b.face_list().to_vec(),
                edges: b.edge_list().to_vec(),
                vertices: b.vertex_list().to_vec(),
            }
        };
        let top = edge_at(&sheet, &order, [9.84807753012208, 1.7364817766693033, 20.0]);
        let out = extend_sheet(&sheet, &order, top, 5.0, Continuation::Natural).unwrap();
        let (_, d) = step_box(&out);
        assert!(
            (d.max().y - 25.0).abs() < 1e-12 && d.min().y.abs() < 1e-12,
            "{d:?}"
        );
        assert!((d.max().x - d.min().x - 90.0).abs() < 1e-12, "{d:?}");
    }

    

    /// A distance below the side's resolution grows nothing: refused as no effect, not
    /// returned as if extended.
    #[test]
    fn a_rounding_sized_distance_is_no_effect() {
        let (sheet, order) = quarter();
        let top = edge_at(&sheet, &order, [9.84807753012208, 1.7364817766693033, 20.0]);
        for d in [3.5691962659704166e-16, f64::MIN_POSITIVE] {
            assert_eq!(
                extend_sheet(&sheet, &order, top, d, Continuation::Natural).err(),
                Some(Error::NoEffect),
                "{d:e}"
            );
        }
    }

    #[test]
    fn bad_asks_are_refused() {
        let (sheet, order) = quarter();
        for d in [0.0, -1.0, f64::NAN] {
            assert_eq!(
                extend_sheet(&sheet, &order, 0, d, Continuation::Natural).err(),
                Some(Error::Argument)
            );
        }
        assert_eq!(
            extend_sheet(&sheet, &order, 99, 1.0, Continuation::Natural).err(),
            Some(Error::Argument)
        );
    }

    /// The issue's corner (tangency-labs/solidcraft#31078): the square 0..20 x 0..20 in z = 0,
    /// a ruled strip off its edge x = 20 leaning `a` degrees up, 5 long, and one off its edge
    /// y = 20 leaning `b` degrees up, 8 long, sewn into one sheet, with its order and record.
    fn corner(a: f64, b: f64) -> (Body, Order, solidcore_record::brep::Brep) {
        session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
        let line =
            |start: [f64; 3], end: [f64; 3]| solidcore_record::brep::Curve::Line { start, end };
        let (a, b) = (a.to_radians(), b.to_radians());
        let base = extrude(
            &[Curve::Line {
                start: [0.0; 3],
                end: [20.0, 0.0, 0.0],
            }],
            [0.0, 1.0, 0.0],
            20.0,
            0.0,
            DraftCorner::Curvature,
            false,
        )
        .unwrap();
        let (ax, az) = (20.0 + 5.0 * det::cos(a), 5.0 * det::sin(a));
        let strip_a = crate::surface::ruled(
            &line([20.0, 0.0, 0.0], [20.0, 20.0, 0.0]),
            &line([ax, 0.0, az], [ax, 20.0, az]),
            false,
        )
        .unwrap();
        let (by, bz) = (20.0 + 8.0 * det::cos(b), 8.0 * det::sin(b));
        let strip_b = crate::surface::ruled(
            &line([0.0, 20.0, 0.0], [20.0, 20.0, 0.0]),
            &line([0.0, by, bz], [20.0, by, bz]),
            false,
        )
        .unwrap();
        let (strip_a, _) = Body::from_record(&strip_a, true).unwrap();
        let (strip_b, _) = Body::from_record(&strip_b, true).unwrap();
        let sheet = crate::stitch::sew(&[&base, &strip_a, &strip_b], 1e-6)
            .unwrap()
            .body;
        let (record, order) = sheet.to_record().unwrap();
        (sheet, order, record)
    }

    /// The record index of the vertex at `p`.
    fn vertex_at(record: &solidcore_record::brep::Brep, p: [f64; 3]) -> usize {
        record
            .vertices
            .iter()
            .position(|v| (0..3).all(|i| (v.point[i] - p[i]).abs() < 1e-9))
            .unwrap()
    }

    /// The 30 degree strip's seam with the square, its face (the one its end edge at the corner
    /// bounds) and the corner (20, 20, 0).
    fn strip_side(body: &Body, order: &Order, record: &solidcore_record::brep::Brep) -> [usize; 3] {
        let a = 30f64.to_radians();
        let seam = edge_at(body, order, [20.0, 10.0, 0.0]);
        let end = edge_at(
            body,
            order,
            [20.0 + 2.5 * det::cos(a), 20.0, 2.5 * det::sin(a)],
        );
        let face = record.edges[end].uses[0].face as usize;
        [seam, face, vertex_at(record, [20.0, 20.0, 0.0])]
    }

    /// The 30 degree strip's seam continued past the corner (along +y): it leaves the square
    /// (a 90 degree corner turning away) and leaves the 15 degree strip's tangent plane (15
    /// degrees out of it, past the half degree asked): out of every face. With the second strip
    /// flat (0 degrees, in the square's plane) the continuation runs along that strip's end edge
    /// (x = 20, y 20..28): along. A whole degree asked leaves 15 degrees out still out.
    #[test]
    fn a_seam_continued_past_the_corner_leaves_or_runs_along() {
        let half = 0.5f64.to_radians();
        let (body, order, record) = corner(30.0, 15.0);
        let [seam, face, v] = strip_side(&body, &order, &record);
        assert_eq!(
            past_corner_ordered(&body, &order, seam, face, v, half).unwrap(),
            PastCorner::Leaves
        );
        assert_eq!(
            past_corner_ordered(&body, &order, seam, face, v, 1f64.to_radians()).unwrap(),
            PastCorner::Leaves
        );
        let (flat, order, record) = corner(30.0, 0.0);
        let [seam, face, v] = strip_side(&flat, &order, &record);
        assert_eq!(
            past_corner_ordered(&flat, &order, seam, face, v, half).unwrap(),
            PastCorner::Along
        );
        // The second strip leaning 0.4 degrees: the continuation is 0.4 degrees out of its plane,
        // within half a degree (in it, along its end edge: along) and past 0.3 (out of it).
        let (tilted, order, record) = corner(30.0, 0.4);
        let [seam, face, v] = strip_side(&tilted, &order, &record);
        assert_eq!(
            past_corner_ordered(&tilted, &order, seam, face, v, half).unwrap(),
            PastCorner::Along
        );
        assert_eq!(
            past_corner_ordered(&tilted, &order, seam, face, v, 0.3f64.to_radians()).unwrap(),
            PastCorner::Leaves
        );
    }

    /// Refused: a straight angle out of (0, pi / 2); a side that doesn't bound the face (the
    /// square's free edge y = 0 against the strip); a vertex that isn't an end of the side (the
    /// square's corner (0, 0, 0)); an index past the order.
    #[test]
    fn a_corner_asked_wrongly_is_refused() {
        let half = 0.5f64.to_radians();
        let (body, order, record) = corner(30.0, 15.0);
        let [seam, face, v] = strip_side(&body, &order, &record);
        for straight in [0.0, -1.0, std::f64::consts::FRAC_PI_2, f64::NAN] {
            assert!(past_corner_ordered(&body, &order, seam, face, v, straight).is_err());
        }
        let reason = |r: Result<PastCorner>| match r {
            Err(Error::Refused { reason, .. }) => reason,
            other => panic!("refused: {other:?}"),
        };
        // The square's edge y = 0 from its corner (0, 0, 0): a side of the square, not of the strip.
        let free = edge_at(&body, &order, [10.0, 0.0, 0.0]);
        let origin = vertex_at(&record, [0.0, 0.0, 0.0]);
        assert_eq!(
            reason(past_corner_ordered(&body, &order, free, face, origin, half)),
            "an edge that does not bound the face"
        );
        assert_eq!(
            reason(past_corner_ordered(&body, &order, seam, face, origin, half)),
            "a vertex that is not an end of the edge"
        );
        assert_eq!(
            past_corner_ordered(&body, &order, 999, face, v, half).err(),
            Some(Error::Argument)
        );
    }

    /// A closed side (a cylinder's rim, its one vertex at both ends) has no corner to run past:
    /// at its own vertex it runs along; at another vertex (the other rim's) it is refused, as an
    /// open side's foreign vertex is.
    #[test]
    fn a_closed_side_runs_along_at_its_own_vertex_only() {
        let half = 0.5f64.to_radians();
        let sheet = extrude(
            &[Curve::Arc {
                center: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                reference: [1.0, 0.0, 0.0],
                radius: 10.0,
                start: 0.0,
                end: 2.0 * std::f64::consts::PI,
            }],
            [0.0, 0.0, 1.0],
            20.0,
            0.0,
            DraftCorner::Curvature,
            false,
        )
        .unwrap();
        let (record, order) = sheet.to_record().unwrap();
        let rim = edge_at(&sheet, &order, [0.0, 10.0, 0.0]);
        let top = edge_at(&sheet, &order, [0.0, 10.0, 20.0]);
        let [own, also] = record.edges[rim].vertices;
        assert_eq!(own, also, "the rim is closed");
        let foreign = record.edges[top].vertices[0] as usize;
        assert_ne!(foreign, own as usize);
        let face = record.edges[rim].uses[0].face as usize;
        assert_eq!(
            past_corner_ordered(&sheet, &order, rim, face, own as usize, half).unwrap(),
            PastCorner::Along
        );
        match past_corner_ordered(&sheet, &order, rim, face, foreign, half) {
            Err(Error::Refused { reason, .. }) => {
                assert_eq!(reason, "a vertex that is not an end of the edge");
            }
            other => panic!("refused: {other:?}"),
        }
    }

    /// A face round the corner whose edge ends there at a sharp kink of its own curve, the curve
    /// running on past the edge: the prism on the triangle A (0, 0, 0), B (20, 0, 0), C (B + 10
    /// along 135 degrees), its side A-B-C one degree-1 spline with its knot at B, the bottom
    /// cap's two edges A-B and B-C each on that whole spline (over its parameters 0…1 and 1…2,
    /// as a trimmed edge is). The cap's corner at B is 45 degrees; each of its two edges at B
    /// continued past B (as a side of the wall standing on it) runs out of that corner. Read with
    /// the curve's tangent from the span past B (135 degrees from the edge's own), the cap's
    /// corner would turn over and take either continuation in. Both ways round the spline, so
    /// the edge ending at B is read first once.
    #[test]
    fn a_corner_at_a_kink_of_its_edges_curve_is_read_inside_the_edge() {
        let half = 0.5f64.to_radians();
        let (s, c) = (det::sin(135f64.to_radians()), det::cos(135f64.to_radians()));
        let (a, b, k) = (
            [0.0, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [20.0 + 10.0 * c, 10.0 * s, 0.0],
        );
        for reversed in [false, true] {
            let (first, last) = if reversed { (k, a) } else { (a, k) };
            let spline = Curve::Nurbs {
                degree: 1,
                points: [first, b, last].map(|p| [p[0], p[1], p[2], 1.0]).to_vec(),
                knots: vec![0.0, 0.0, 1.0, 2.0, 2.0],
            };
            let line = Curve::Line {
                start: last,
                end: first,
            };
            let prism = extrude(
                &[spline, line],
                [0.0, 0.0, 1.0],
                10.0,
                0.0,
                DraftCorner::Curvature,
                true,
            )
            .unwrap();
            // The extrusion makes each span its own curve: the cap's two edges at B are put back
            // on the whole spline, over the parameters they had.
            let (mut record, _) = prism.to_record().unwrap();
            let whole = solidcore_record::brep::Curve::Spline {
                knots: vec![0.0, 0.0, 1.0, 2.0, 2.0],
                points: vec![first, b, last],
            };
            let mut moved = 0;
            for e in &mut record.edges {
                if let solidcore_record::brep::Curve::Spline { points, .. } = &e.curve {
                    if points.iter().all(|p| p[2] == 0.0) {
                        e.curve = whole.clone();
                        moved += 1;
                    }
                }
            }
            assert_eq!(moved, 2);
            let (cut, order) = Body::from_record(&record, true).unwrap();
            let v = vertex_at(&record, b);
            let mid = |p: [f64; 3], q: [f64; 3]| [0.5 * (p[0] + q[0]), 0.5 * (p[1] + q[1]), 0.0];
            let cap_edge = edge_at(&cut, &order, mid(a, k));
            let cap: Vec<u32> = record.edges[cap_edge].uses.iter().map(|u| u.face).collect();
            for side in [
                edge_at(&cut, &order, mid(a, b)),
                edge_at(&cut, &order, mid(b, k)),
            ] {
                let wall = record.edges[side]
                    .uses
                    .iter()
                    .map(|u| u.face)
                    .find(|f| !cap.contains(f))
                    .unwrap() as usize;
                assert_eq!(
                    past_corner_ordered(&cut, &order, side, wall, v, half).unwrap(),
                    PastCorner::Leaves,
                    "reversed {reversed}, side {side}"
                );
            }
        }
    }

    /// Extending edges together refuses what it cannot take before the kernel sees it: a
    /// distance not finite and positive, no edges, an edge past the record's list (#31079).
    #[test]
    fn bad_asks_for_corner_distances_are_refused() {
        let (sheet, order) = quarter();
        let top = edge_at(&sheet, &order, [9.84807753012208, 1.7364817766693033, 20.0]);
        for d in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                extend_distances_at_corners(&sheet, &order, &[top], d, Continuation::Natural).err(),
                Some(Error::Argument),
                "{d}"
            );
        }
        assert_eq!(
            extend_distances_at_corners(&sheet, &order, &[], 1.0, Continuation::Natural).err(),
            Some(Error::Argument)
        );
        assert_eq!(
            extend_distances_at_corners(&sheet, &order, &[top, 99], 1.0, Continuation::Natural)
                .err(),
            Some(Error::Argument)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
