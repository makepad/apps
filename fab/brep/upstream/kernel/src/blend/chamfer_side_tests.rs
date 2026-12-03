
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_cylinder};
    use crate::query::api_queries::edge_closest_point;

    /// A unit box's top front edge: its top face leans 1 along +z, its front face 0.
    #[test]
    fn the_top_face_of_a_box_edge_leans_up() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let p = Vec3::new(0.5, 0.0, 1.0);
        let e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| edge_closest_point(&k, &b, e, p).unwrap().closest.distance < 1e-12)
            .unwrap();
        let leans = faces_along(&k, &mut b, e, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let mut ups: Vec<f64> = leans.iter().map(|(_, l)| *l).collect();
        ups.sort_by(f64::total_cmp);
        assert!(
            ups[0].abs() < 1e-12 && (ups[1] - 1.0).abs() < 1e-12,
            "{ups:?}"
        );
        assert_ne!(leans[0].0, leans[1].0);
        assert!(faces_along(&k, &mut b, e, Vec3::new(f64::NAN, 0.0, 0.0)).is_err());
    }

    /// The faces of every edge of a box meet square: the wedge at its middle is a right angle.
    #[test]
    fn the_wedge_at_a_box_edge_s_middle_is_a_right_angle() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(0.0, 0.0, 0.0), 1.0, 2.0, 3.0).unwrap();
        for e in b.edge_list().to_vec() {
            let w = wedge_at_middle(&k, &mut b, e).unwrap();
            assert!((w - std::f64::consts::FRAC_PI_2).abs() < 1e-12, "{w}");
        }
    }

    /// A box edge's faces meet square all along it: the bound is a right angle, from above,
    /// within the gap asked (`c` within 1e-9 of 0: the wedge within about 1e-9 of pi / 2).
    #[test]
    fn a_box_edge_s_widest_wedge_is_a_right_angle_from_above() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let p = Vec3::new(0.5, 0.0, 1.0);
        let e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| edge_closest_point(&k, &b, e, p).unwrap().closest.distance < 1e-12)
            .unwrap();
        // the binormals the trim curves are read with
        faces_along(&k, &mut b, e, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let w = widest_wedge_bound(&k, &mut b, e, 1e-9).unwrap().wedge;
        let right = 0.5 * crate::math::PI;
        assert!(w >= right && w - right < 2e-9, "{w}");
    }

    /// The box's top front edge.
    fn box_top_front(k: &mut Kernel) -> (Brep, EdgeId) {
        let b = create_box(k, Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let p = Vec3::new(0.5, 0.0, 1.0);
        let e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| edge_closest_point(k, &b, e, p).unwrap().closest.distance < 1e-12)
            .unwrap();
        (b, e)
    }

    /// A gap no enclosure meets: the pieces stop at the cap, and the bound stands, from above.
    #[test]
    fn a_gap_never_met_stops_at_the_cap_with_a_bound_from_above() {
        let mut k = Kernel::default();
        let (mut b, e) = box_top_front(&mut k);
        faces_along(&k, &mut b, e, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let w = widest_wedge_bound(&k, &mut b, e, -1.0).unwrap();
        assert!(w.pieces > MAX_WEDGE_PIECES, "{w:?}");
        assert!(w.wedge >= 0.5 * crate::math::PI, "{w:?}");
    }

    /// A face whose surface is an offset surface is enclosed by its base's net: the top made
    /// the offset by 0 of its own plane meets the front square, as before.
    #[test]
    fn an_offset_surface_face_is_enclosed_by_its_base() {
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::surface::Surface;
        let mut k = Kernel::default();
        let (mut b, e) = box_top_front(&mut k);
        let [(f0, l0), (f1, _)] = faces_along(&k, &mut b, e, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let top = if l0 > 0.5 { f0 } else { f1 };
        let plane = b.face(top).unwrap().surface.clone().unwrap();
        let offset = OffsetSurface::new(&k, 0.0, plane, true, 0).unwrap();
        b.face_mut(top).unwrap().surface = Some(Surface::from(offset));
        let w = widest_wedge_bound(&k, &mut b, e, 1e-9).unwrap().wedge;
        let right = 0.5 * crate::math::PI;
        assert!(w >= right && w - right < 2e-9, "{w}");
    }

    /// #19691: a normal enclosed over a piece of an edge can hold 0 in a component (one wide
    /// across a knot of a face's net) and still be far from 0; its squared length stays at
    /// least the other components' squares, where `dot(n, n)` reaches below 0.
    #[test]
    fn a_normal_s_squared_length_never_reaches_below_its_components_squares() {
        let n = V3 {
            x: Ivl::new(0.48, 0.56),
            y: Ivl::new(-58.0, 60.0),
            z: Ivl::new(-1e-11, 1e-11),
        };
        assert!(dot(n, n).lo < 0.0);
        let l = length_squared(n);
        assert!(l.lo >= 0.48 * 0.48 * (1.0 - 1e-15), "{l:?}");
        assert!(l.hi >= 0.56 * 0.56 + 60.0 * 60.0, "{l:?}");
        assert_eq!(squared(Ivl::new(-2.0, 3.0)), Ivl::checked(0.0, 9.0));
        assert_eq!(squared(Ivl::new(-3.0, -2.0)), Ivl::checked(4.0, 9.0));
    }

    /// #19691: a small cylinder's rims meet their faces square all round (a plane and the
    /// cylinder). The bound is a right angle from above within the gap, never the whole half
    /// turn a length enclosed at 0 or below gave.
    #[test]
    fn a_small_cylinder_s_rims_widest_wedge_is_a_right_angle() {
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::new(500.0, 0.0, 0.0), 0.24, 0.5).unwrap();
        let right = 0.5 * crate::math::PI;
        let mut rims = 0;
        for e in b.edge_list().to_vec() {
            let Ok(w) = widest_wedge_bound(&k, &mut b, e, 1e-9) else {
                continue;
            };
            if (wedge_at_middle(&k, &mut b, e).unwrap() - right).abs() > 1e-9 {
                continue;
            }
            rims += 1;
            assert!(w.wedge >= right && w.wedge - right < 1e-6, "{e:?}: {w:?}");
        }
        assert_eq!(rims, 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
