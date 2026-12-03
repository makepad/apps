
    use super::*;
    use crate::curve::curve::Curve;
    use crate::nurbs::math::NOW;
    use crate::primitive::api_curves::{create_arc, create_line_segment};
    use crate::sweep::api_surfaces::create_skin_primitive;
    use crate::topology::EdgeId;

    /// A row of the crease's net at `x`, `z`: y from 0 to 4.
    fn row(x: f64, z: f64) -> Vec<CPoint> {
        vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 4.0, z, NOW)]
    }

    /// A surface of degree 1 both ways on the rows at `(x, z)`, over u knots `u`.
    fn spline(rows: &[(f64, f64)], u: &[f64]) -> NurbSurface {
        NurbSurface::new(
            rows.iter().map(|&(x, z)| row(x, z)).collect(),
            1,
            1,
            u.to_vec(),
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap()
    }

    /// The crease: flat from x = 0 to 5, then up to z = 5; its knot u = 0.5 the crease.
    fn crease() -> NurbSurface {
        spline(
            &[(0.0, 0.0), (5.0, 0.0), (5.0, 5.0)],
            &[0.0, 0.0, 0.5, 1.0, 1.0],
        )
    }

    fn of(n: &NurbSurface) -> Surface {
        Surface::from(BSplineSurface::from_gw_nurb(n))
    }

    /// The net and knots, bit for bit.
    fn bits(s: &NurbSurface) -> (Vec<u64>, Vec<u64>, Vec<[u64; 4]>) {
        let knots = |x: &[f64]| x.iter().map(|t| t.to_bits()).collect();
        let net = s
            .rows()
            .flatten()
            .map(|c| [c.x.to_bits(), c.y.to_bits(), c.z.to_bits(), c.w.to_bits()])
            .collect();
        (knots(s.u_knots()), knots(s.v_knots()), net)
    }

    #[test]
    fn a_sheet_cut_from_a_surface_gives_the_surface_back() {
        let mut k = Kernel::default();
        let s = crease();
        let (b, made) = sheet_of(&mut k, of(&s), &[0.5], &[], 1e-6).unwrap();
        assert_eq!(made.len(), 2);
        let pieces = one_surface(&k, &b).unwrap().unwrap();
        assert_eq!(pieces.u_cuts, [0.5]);
        assert!(pieces.v_cuts.is_empty());
        // the faces in the order the sheet made them
        let ids = |x: &[(FaceId, Extent2d)]| x.iter().map(|(f, _)| *f).collect::<Vec<_>>();
        assert_eq!(ids(&pieces.faces), ids(&made));
        let SurfaceKind::BSpline(back) = pieces.surface.kind() else {
            panic!("not a B-spline: {:?}", pieces.surface.kind());
        };
        assert_eq!(bits(back.gw_nurb().unwrap()), bits(&s));
        // the first piece is on the whole box's u min side and both v sides, not its u max
        let (_, first) = made[0];
        assert!(pieces.on_side(&first, BoxSide::UMin));
        assert!(!pieces.on_side(&first, BoxSide::UMax));
        assert!(pieces.on_side(&first, BoxSide::VMin) && pieces.on_side(&first, BoxSide::VMax));
    }

    #[test]
    fn faces_that_do_not_continue_each_other_are_not_one_surface() {
        let mut k = Kernel::default();
        let left = spline(&[(0.0, 0.0), (5.0, 0.0)], &[0.0, 0.0, 0.5, 0.5]);
        let sheet = |k: &mut Kernel, right: &NurbSurface| {
            let mut b = new_brep(k, USE_DEFAULT, USE_DEFAULT).unwrap();
            for n in [&left, right] {
                let s = of(n);
                let bx = s.natural_uv_domain_with_nurb(k).unwrap();
                face_on(k, &mut b, s, &bx).unwrap();
            }
            b.refresh_cached_topology();
            b
        };
        // the right piece where the left one ends: one surface
        let meets = spline(&[(5.0, 0.0), (5.0, 5.0)], &[0.5, 0.5, 1.0, 1.0]);
        let b = sheet(&mut k, &meets);
        assert!(one_surface(&k, &b).unwrap().is_some());
        // lifted off it by 1: not
        let lifted = spline(&[(5.0, 1.0), (5.0, 6.0)], &[0.5, 0.5, 1.0, 1.0]);
        let b = sheet(&mut k, &lifted);
        assert!(one_surface(&k, &b).unwrap().is_none());
    }

    /// The flat arch: the line from (10, 0) to (0, 0) and the half circle about (5, 5) of
    /// radius 5 from (10, 5) over (5, 10) to (0, 5) (two quadratic spans at a double knot),
    /// skinned in the plane z = 0.
    fn flat_arch(k: &mut Kernel) -> Brep {
        let line = Curve::from(
            create_line_segment(Point3::new(10.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0)).unwrap(),
        );
        let arc = Curve::from(create_arc(Point3::new(5.0, 5.0, 0.0), 5.0, 0.0, 180.0).unwrap());
        create_skin_primitive(k, &[1, 1], &[Some(&line), Some(&arc)], 1, false)
            .unwrap()
            .brep
    }

    /// The edge of `b` through `p`.
    fn edge_through(k: &Kernel, b: &Brep, p: [f64; 3]) -> EdgeId {
        let p = Point3::new(p[0], p[1], p[2]);
        crate::topology::brep::p1::edges(b, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                crate::query::api_queries::edge_closest_point(k, b, e, p)
                    .is_ok_and(|c| c.closest.distance < 1e-9)
            })
            .unwrap_or_else(|| panic!("no edge through {p:?}"))
    }

    fn mapped(m: &Merged, e: EdgeId) -> Option<EdgeId> {
        m.edges.iter().find(|(o, _)| *o == e).unwrap().1
    }

    /// tangency-labs/solidcraft#16634: a seam 5e-6 mm from the sheet's boundary, on a body with a
    /// 1e-6 tolerance, is not the boundary edge. It is gone, so the two faces it joined merge.
    #[test]
    fn a_seam_within_ten_tolerances_of_a_boundary_edge_is_gone_and_its_faces_merge() {
        let mut k = Kernel::default();
        let s = spline(&[(0.0, 0.0), (10.0, 0.0)], &[0.0, 0.0, 1.0, 1.0]);
        let (b, _) = sheet_of(&mut k, of(&s), &[5e-7], &[], 1e-6).unwrap();
        assert_eq!(b.face_list().len(), 2);
        let m = merged_faces(&mut k, &b).expect("the seam is gone, so the two faces merge");
        assert_eq!(faces(&m.brep, None).unwrap().len(), 1);
    }

    /// A real join still maps after the ten-tolerance window is narrowed (#16634). The tiny
    /// boundary pieces of a sheet cut ten tolerances from its edge are five tolerances from that
    /// edge's start; they lie on the joined edge, so they map to it. Only the parallel seam, ten
    /// tolerances from the boundary, is gone.
    #[test]
    fn a_joined_boundary_piece_at_five_tolerances_still_maps_to_its_joined_edge() {
        let mut k = Kernel::default();
        let s = spline(&[(0.0, 0.0), (10.0, 0.0)], &[0.0, 0.0, 1.0, 1.0]);
        let (b, _) = sheet_of(&mut k, of(&s), &[1e-6], &[], 1e-6).unwrap();
        let tiny_bottom = edge_through(&k, &b, [5e-6, 0.0, 0.0]);
        let tiny_top = edge_through(&k, &b, [5e-6, 4.0, 0.0]);
        let seam = edge_through(&k, &b, [1e-5, 2.0, 0.0]);
        let m = merged_faces(&mut k, &b).unwrap();
        let bottom = edge_through(&k, &m.brep, [5.0, 0.0, 0.0]);
        let top = edge_through(&k, &m.brep, [5.0, 4.0, 0.0]);
        assert_eq!(mapped(&m, tiny_bottom), Some(bottom));
        assert_eq!(mapped(&m, tiny_top), Some(top));
        assert_eq!(mapped(&m, seam), None);
    }

    #[test]
    fn the_flat_arch_merges_into_one_face_its_halves_into_one_edge() {
        let mut k = Kernel::default();
        let b = flat_arch(&mut k);
        // the skin split the wall at the arc's double knot: two faces, their seam x = 5
        assert_eq!(b.face_list().len(), 2);
        let d = 5.0 * std::f64::consts::FRAC_1_SQRT_2;
        let halves = [
            edge_through(&k, &b, [5.0 + d, 5.0 + d, 0.0]),
            edge_through(&k, &b, [5.0 - d, 5.0 + d, 0.0]),
        ];
        let bottom = [
            edge_through(&k, &b, [7.5, 0.0, 0.0]),
            edge_through(&k, &b, [2.5, 0.0, 0.0]),
        ];
        let seam = edge_through(&k, &b, [5.0, 5.0, 0.0]);
        assert_ne!(halves[0], halves[1]);
        let (faces_before, edges_before) = (b.face_list().to_vec(), b.edge_list().to_vec());

        let m = merged_faces(&mut k, &b).unwrap();
        // one face of four edges: the bottom, the two sides and the arc
        let faces = faces(&m.brep, None).unwrap();
        assert_eq!(faces.len(), 1);
        assert_eq!(
            crate::topology::brep::p1::edges(&m.brep, None)
                .unwrap()
                .len(),
            4
        );
        // both half arcs are one edge now, and so are both halves of the bottom
        let arc = mapped(&m, halves[0]);
        assert!(arc.is_some());
        assert_eq!(mapped(&m, halves[1]), arc);
        let line = mapped(&m, bottom[0]);
        assert!(line.is_some() && line != arc);
        assert_eq!(mapped(&m, bottom[1]), line);
        // the seam is gone
        assert_eq!(mapped(&m, seam), None);
        // both faces are the merged face
        assert_eq!(m.faces.len(), 2);
        assert!(m.faces.iter().all(|&(_, f)| f == faces[0]));
        // every edge of the sheet is mapped, and the sheet is unchanged
        assert_eq!(m.edges.len(), edges_before.len());
        assert_eq!(b.face_list(), faces_before.as_slice());
        assert_eq!(b.edge_list(), edges_before.as_slice());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
