
    use super::*;
    use crate::math::Point3;
    use crate::topology::FaceId;

    fn open(k: &mut Kernel, b: &mut Brep, face: FaceId) {
        let editing = b.editing_enabled();
        b.set_editing_enabled(true);
        crate::topology::brep::p5::remove_faces(k, b, true, &[face]).unwrap();
        b.set_editing_enabled(editing);
    }

    /// A face of `b` that shares no edge with `face` (the opposite face of a box).
    fn opposite(b: &Brep, face: FaceId) -> FaceId {
        let edges = crate::topology::face::p4::edges(b, face, None, false, None).unwrap();
        p1::faces(b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                f != face
                    && crate::topology::face::p4::edges(b, f, None, false, None)
                        .unwrap()
                        .iter()
                        .all(|e| !edges.contains(e))
            })
            .unwrap()
    }

    fn a_box(k: &mut Kernel) -> Brep {
        crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 20.0, 30.0).unwrap()
    }

    /// A closed input has no boundary: a result the fillet left open is never kept.
    #[test]
    fn a_closed_input_left_open_is_refused() {
        let mut k = Kernel::default();
        let mut b = a_box(&mut k);
        let input = OpenInput::capture(&b).unwrap();
        assert!(input.boundary.is_empty());
        let face = p1::faces(&b, None).unwrap()[0];
        open(&mut k, &mut b, face);
        assert!(!input.keeps_open_result(&mut k, &mut b).unwrap());
    }

    /// An open input whose result keeps its boundary and passes the level-2 check is kept;
    /// one that gained a boundary elsewhere is not, even though it is still level-2 clean.
    #[test]
    fn an_open_input_is_kept_only_with_its_boundary() {
        let mut k = Kernel::default();
        let mut b = a_box(&mut k);
        let top = p1::faces(&b, None).unwrap()[0];
        let bottom = opposite(&b, top);
        open(&mut k, &mut b, top);
        let input = OpenInput::capture(&b).unwrap();
        assert_eq!(input.boundary.len(), 4);
        let lines = crate::topology::brep::validation::check_brep(
            &mut k,
            &mut b,
            crate::topology::brep::validation::CheckLevel::Level2,
        )
        .unwrap()
        .lines();
        assert!(lines.is_empty(), "{lines:?}");
        assert!(input.keeps_open_result(&mut k, &mut b).unwrap());
        // the opposite face's edges become boundary, and their ends lie nowhere on the
        // input's boundary. The input's faces are cleared, as if the fillet had made
        // every face, so that only the end rule can refuse (the edges also run off the
        // boundary along input faces, which `a_tube_missing_a_side_is_refused` covers).
        let mut input = input;
        input.faces.clear();
        open(&mut k, &mut b, bottom);
        let lines = crate::topology::brep::validation::check_brep(
            &mut k,
            &mut b,
            crate::topology::brep::validation::CheckLevel::Level2,
        )
        .unwrap()
        .lines();
        assert!(lines.is_empty(), "{lines:?}");
        assert!(!input.keeps_open_result(&mut k, &mut b).unwrap());
    }

    /// A tube: a box without two opposite faces.
    fn a_tube(k: &mut Kernel) -> Brep {
        let mut b = a_box(k);
        let top = p1::faces(&b, None).unwrap()[0];
        let bottom = opposite(&b, top);
        open(k, &mut b, top);
        open(k, &mut b, bottom);
        b
    }

    /// A seam the stitch left open within the tolerance is refused, even where the
    /// fillet made both faces: a tube with one side unstitched has its boundary's ends all
    /// on the tube's rims, and passes the level-2 check, but the side's two long edges
    /// each lie on a neighbour's. The input's faces are cleared here, as if the fillet
    /// had made every face, so that only the seam rule can refuse.
    #[test]
    fn an_open_seam_is_refused() {
        let mut k = Kernel::default();
        let mut b = a_tube(&mut k);
        let mut input = OpenInput::capture(&b).unwrap();
        assert_eq!(input.boundary.len(), 8);
        assert!(input.keeps_open_result(&mut k, &mut b).unwrap());
        input.faces.clear();
        let side = p1::faces(&b, None).unwrap()[0];
        crate::topology::brep::p7::unstitch(&mut k, &mut b, Some(&[side])).unwrap();
        let (lamina, _) = boundary_of(&b).unwrap();
        assert_eq!(lamina.len(), 12, "the rims and both sides of the two seams");
        let lines = crate::topology::brep::validation::check_brep(
            &mut k,
            &mut b,
            crate::topology::brep::validation::CheckLevel::Level2,
        )
        .unwrap()
        .lines();
        assert!(lines.is_empty(), "{lines:?}");
        assert!(!input.keeps_open_result(&mut k, &mut b).unwrap());
    }

    /// An open result whose boundary moved along an input face is refused, however wide
    /// the gap: a tube missing one side face (a gap of the whole side, 10 or 20 wide,
    /// far beyond any stitch tolerance) has every boundary end on the tube's rims, no
    /// two boundary edges on each other, and passes the level-2 check. Its two new
    /// boundary edges lie on the input's side faces and run across, not along, the rims.
    /// Were those faces made by the fillet, the result would be kept: the input-face
    /// rule is what refuses it.
    #[test]
    fn a_tube_missing_a_side_is_refused() {
        let mut k = Kernel::default();
        let mut b = a_tube(&mut k);
        let mut input = OpenInput::capture(&b).unwrap();
        let side = p1::faces(&b, None).unwrap()[0];
        open(&mut k, &mut b, side);
        let (lamina, _) = boundary_of(&b).unwrap();
        assert_eq!(lamina.len(), 8, "six rim edges and the two side edges");
        assert_eq!(p1::faces(&b, None).unwrap().len(), 3);
        let lines = crate::topology::brep::validation::check_brep(
            &mut k,
            &mut b,
            crate::topology::brep::validation::CheckLevel::Level2,
        )
        .unwrap()
        .lines();
        assert!(lines.is_empty(), "{lines:?}");
        assert!(!input.keeps_open_result(&mut k, &mut b).unwrap());
        input.faces.clear();
        assert!(input.keeps_open_result(&mut k, &mut b).unwrap());
    }

    /// An open cylinder: its two rims are closed edges, both ends at one vertex.
    fn a_round_tube(k: &mut Kernel) -> Brep {
        let mut b =
            crate::primitive::api_primitives::create_cylinder(k, Point3::ZERO, 15.0, 10.0).unwrap();
        let cap = p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                crate::topology::face::p4::edges(&b, f, None, false, None)
                    .unwrap()
                    .len()
                    == 1
            })
            .unwrap();
        let other = opposite(&b, cap);
        open(k, &mut b, cap);
        open(k, &mut b, other);
        b
    }

    /// core#3429: an untouched closed rim cannot be certified along a boundary piece, but
    /// it is the input's own edge, so the result is kept. The same edge id whose curve is
    /// no longer the input's is checked, and refused.
    #[test]
    fn an_untouched_closed_rim_is_kept_and_a_moved_one_refused() {
        let mut k = Kernel::default();
        let mut b = a_round_tube(&mut k);
        let input = OpenInput::capture(&b).unwrap();
        assert_eq!(input.boundary.len(), 2);
        assert!(input.keeps_open_result(&mut k, &mut b).unwrap());
        let mut moved = input.clone();
        let shift = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::new(0.0, 0.0, 1.0),
            crate::math::Vec3::new(1.0, 0.0, 0.0),
            crate::math::Vec3::new(0.0, 1.0, 0.0),
        );
        moved.boundary[0].0.transform(&k, &shift, None).unwrap();
        assert!(!moved.keeps_open_result(&mut k, &mut b).unwrap());
    }

    /// A cubic through the straight boundary piece's two ends and its middle point that
    /// leaves it in between, `(t, 16 t (t - 1/2) (t - 1), 0)`, 0.75 off at `t = 1/4`
    /// (PR #18402 review): a check of the ends and the middle point would take it as
    /// running along the piece; the certificate does not. The piece itself and a straight
    /// stretch of it are certified.
    #[test]
    fn an_edge_that_leaves_the_boundary_between_samples_is_not_along_it() {
        use crate::curve::curve::Curve;
        use crate::geom::extent1d::Extent1d;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let k = Kernel::default();
        let cubic = |ys: [f64; 4], x0: f64, x1: f64| {
            let points = ys
                .iter()
                .enumerate()
                .map(|(i, &y)| {
                    let x = x0 + (x1 - x0) * i as f64 / 3.0;
                    crate::nurbs::math::CPoint::from_point(Point3::new(x, y, 0.0))
                })
                .collect();
            let nurb = crate::nurbs::crv_basic::Curve::new(
                points,
                3,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap();
            Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
        };
        let unit = Extent1d::from_min_max(0.0, 1.0);
        let boundary = cubic([0.0; 4], 0.0, 1.0);
        let pieces = [(boundary.clone(), unit, 1e-6)];
        let wiggle = cubic([0.0, 8.0 / 3.0, -8.0 / 3.0, 0.0], 0.0, 1.0);
        // the samples a midpoint rule reads all lie on the piece
        for t in [0.0, 0.5, 1.0] {
            let p = wiggle.evaluate_point(&k, t).unwrap();
            assert!(on_one_of(&k, &pieces, p, 1e-6, false).unwrap(), "t = {t}");
        }
        let off = wiggle.evaluate_point(&k, 0.25).unwrap();
        assert!((off.y - 0.75).abs() < 1e-12, "{off:?}");
        assert!(!runs_along_one_of(&k, &pieces, &wiggle, &unit, 1e-6).unwrap());
        assert!(runs_along_one_of(&k, &pieces, &boundary, &unit, 1e-6).unwrap());
        let stretch = cubic([0.0; 4], 0.25, 0.75);
        assert!(runs_along_one_of(&k, &pieces, &stretch, &unit, 1e-6).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
