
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

    /// The top front edge of a unit box again: its top leans z along a direction (0, -y, z), its
    /// front y. At 45 degrees the two are alike, and a last digit either way leaves them so
    /// (#38421); 44 and 46 degrees are no tie, and neither is a difference of 1e-8. A direction
    /// of any length says the same, and one that is none is refused.
    #[test]
    fn a_direction_off_by_rounding_leaves_a_tie_a_tie() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let p = Vec3::new(0.5, 0.0, 1.0);
        let e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| edge_closest_point(&k, &b, e, p).unwrap().closest.distance < 1e-12)
            .unwrap();
        let up = faces_along(&k, &mut b, e, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let top = if up[0].1 > up[1].1 { up[0].0 } else { up[1].0 };
        let half = 0.5_f64.sqrt();
        for (y, z) in [
            (half, half),
            (half, half + 3e-16),
            (half + 3e-16, half),
            (half + 1e-11, half),
            (3.0, 3.0),
            (1e300, 1e300),
            (1e-300, 1e-300),
        ] {
            let [(f0, l0), (f1, l1)] =
                faces_along_steady(&k, &mut b, e, Vec3::new(0.0, -y, z)).unwrap();
            assert_eq!([f0, f1], [up[0].0, up[1].0], "{y} {z}");
            assert!(l0 == l1 && (l0 - half).abs() < 1e-9, "{y} {z}: {l0} {l1}");
        }
        let (s, c) = (
            det::sin(crate::math::PI * 44.0 / 180.0),
            det::cos(crate::math::PI * 44.0 / 180.0),
        );
        for (y, z, top_leans_more) in [(s, c, true), (c, s, false), (half - 1e-8, half, true)] {
            let leans = faces_along_steady(&k, &mut b, e, Vec3::new(0.0, -y, z)).unwrap();
            let more = if leans[1].1 > leans[0].1 {
                leans[1].0
            } else {
                leans[0].0
            };
            assert_eq!(more == top, top_leans_more, "{y} {z}: {leans:?}");
        }
        for bad in [0.0, f64::NAN, f64::INFINITY] {
            assert!(
                faces_along_steady(&k, &mut b, e, Vec3::new(0.0, 0.0, bad)).is_err(),
                "{bad}"
            );
        }
    }

    /// [`sides_kept_along_chains`] carries a side on only where an edge runs on into the next:
    /// the box's top front edge and its front right upright meet square, so the upright keeps
    /// its own choice, the first of its faces where they lean alike (given here as the front,
    /// which the top front edge takes its second size on, so a side carried on would be the
    /// right). Leans not one per edge are refused.
    #[test]
    fn a_square_corner_carries_no_side_on() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let near = |b: &Brep, p: Vec3| {
            b.edge_list()
                .iter()
                .copied()
                .find(|&e| edge_closest_point(&k, b, e, p).unwrap().closest.distance < 1e-12)
                .unwrap()
        };
        let top_front = near(&b, Vec3::new(0.5, 0.0, 1.0));
        let upright = near(&b, Vec3::new(1.0, 0.0, 0.5));
        let up = Vec3::new(0.0, 0.0, 1.0);
        let top_leans = faces_along(&k, &mut b, top_front, up).unwrap();
        let [(a, la), (c, lc)] = top_leans;
        let (top, front) = if la > lc { (a, c) } else { (c, a) };
        let [(u0, _), (u1, _)] = faces_along(&k, &mut b, upright, up).unwrap();
        let right = if u0 == front { u1 } else { u0 };
        let upright_leans = [(front, 0.0), (right, 0.0)];
        let first =
            sides_kept_along_chains(&k, &b, &[top_front, upright], &[top_leans, upright_leans])
                .unwrap();
        assert_eq!(first, vec![top, front]);
        assert!(sides_kept_along_chains(&k, &b, &[top_front, upright], &[top_leans]).is_err());
    }

    /// (#25844) Vertical edges on either side of the same vertical face both have tied leans
    /// along +z, yet their blend edge uses orient the shared face oppositely. Keeping tied-lean
    /// edges consistent across shared faces assigns the shared face to the same side on both
    /// edges, and assigns opposite faces of a box consistently around all four vertical edges.
    #[test]
    fn tied_edges_sharing_a_face_keep_that_face_on_one_side() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(-10.0, 0.0, 0.0), 20.0, 10.0, 10.0).unwrap();
        let near = |b: &Brep, p: Vec3| {
            b.edge_list()
                .iter()
                .copied()
                .find(|&e| edge_closest_point(&k, b, e, p).unwrap().closest.distance < 1e-12)
                .unwrap()
        };
        let fl = near(&b, Vec3::new(-10.0, 0.0, 5.0));
        let fr = near(&b, Vec3::new(10.0, 0.0, 5.0));
        let br = near(&b, Vec3::new(10.0, 10.0, 5.0));
        let bl = near(&b, Vec3::new(-10.0, 10.0, 5.0));
        let up = Vec3::new(0.0, 0.0, 1.0);

        let pair = [fl, fr];
        let pair_leans: Vec<_> = pair
            .iter()
            .map(|&e| faces_along(&k, &mut b, e, up).unwrap())
            .collect();
        let shared = [pair_leans[0][0].0, pair_leans[0][1].0]
            .into_iter()
            .find(|f| *f == pair_leans[1][0].0 || *f == pair_leans[1][1].0)
            .unwrap();
        let pair_first = sides_kept_along_chains(&k, &b, &pair, &pair_leans).unwrap();
        assert_eq!(
            pair_first[0] == shared,
            pair_first[1] == shared,
            "shared front face must get the same chamfer distance on both vertical edges: {pair_first:?}"
        );

        let all = [fl, fr, br, bl];
        let all_leans: Vec<_> = all
            .iter()
            .map(|&e| faces_along(&k, &mut b, e, up).unwrap())
            .collect();
        let all_first = sides_kept_along_chains(&k, &b, &all, &all_leans).unwrap();
        let back_shared = [all_leans[2][0].0, all_leans[2][1].0]
            .into_iter()
            .find(|f| *f == all_leans[3][0].0 || *f == all_leans[3][1].0)
            .unwrap();
        assert_eq!(all_first[0] == shared, all_first[1] == shared);
        assert_eq!(all_first[2] == back_shared, all_first[3] == back_shared);
        assert_eq!(
            all_first[0] == shared,
            all_first[2] == back_shared,
            "opposite faces of the box must stay symmetric: {all_first:?}"
        );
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

    /// Every edge of a box, and a cylinder's closed rims, meet square all along: the station
    /// where the wedge is narrowest lies on the edge, and the wedge there is a right angle.
    #[test]
    fn the_narrowest_wedge_of_a_square_edge_is_a_right_angle() {
        let mut k = Kernel::default();
        let mut boxed = create_box(&mut k, Vec3::new(0.0, 0.0, 0.0), 1.0, 2.0, 3.0).unwrap();
        let mut can = create_cylinder(&mut k, Vec3::new(0.0, 0.0, 0.0), 2.0, 5.0).unwrap();
        for b in [&mut boxed, &mut can] {
            for e in b.edge_list().to_vec() {
                let u0 = edge::blend_edgeuse(&k, b, e).unwrap();
                let Some(u0) = u0 else { continue };
                let Some(u1) = eu1::radial(b, u0).unwrap() else {
                    continue;
                };
                let t = narrowest_wedge_station(&k, b, e, 1e-9).unwrap();
                let on = b.edge(e).unwrap().interval;
                assert!(on.min() <= t && t <= on.max(), "{t} off {on:?}");
                let mut w = |u| {
                    evaluate_binormal(&k, b, u, t, false, &BinormalOptions::default())
                        .unwrap()
                        .binormal
                        .unitize()
                        .unwrap()
                };
                let (a, z) = (w(u0), w(u1));
                let wedge = det::acos(a.dot(z).clamp(-1.0, 1.0));
                assert!(
                    (wedge - std::f64::consts::FRAC_PI_2).abs() < 1e-9,
                    "{wedge}"
                );
            }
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

    /// Read at points, a box edge's widest wedge is its right angle, and so is a cylinder's
    /// closed rim's: the supplement of the normals' angle, as the bound measures it.
    #[test]
    fn the_widest_wedge_read_at_points_is_a_square_edge_s_right_angle() {
        let mut k = Kernel::default();
        let right = 0.5 * crate::math::PI;
        let (mut b, e) = box_top_front(&mut k);
        let w = widest_wedge_at_points(&k, &mut b, e).unwrap();
        assert!((w - right).abs() < 1e-12, "{w}");
        let mut can = create_cylinder(&mut k, Vec3::new(0.0, 0.0, 0.0), 2.0, 5.0).unwrap();
        let p = Vec3::new(2.0, 0.0, 5.0);
        let rim = can
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                let near = |p| edge_closest_point(&k, &can, e, p).unwrap().closest.distance;
                near(p) < 1e-9 && near(Vec3::new(-2.0, 0.0, 5.0)) < 1e-9
            })
            .unwrap();
        let w = widest_wedge_at_points(&k, &mut can, rim).unwrap();
        assert!((w - right).abs() < 1e-9, "{w}");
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

    /// #29954: a cylinder standing far from the origin in both X and Y (`(100000, -200000, 50000)`)
    /// keeps a tight right-angle `widest_wedge_bound` on both rims instead of blowing up to `PI`
    /// from unshifted rational-quotient interval width.
    #[test]
    fn a_cylinder_far_from_origin_in_x_and_y_keeps_a_right_angle_widest_wedge() {
        let mut k = Kernel::default();
        let mut b =
            create_cylinder(&mut k, Vec3::new(100000.0, -200000.0, 50000.0), 20.0, 30.0).unwrap();
        let right = 0.5 * crate::math::PI;
        let mut rims = 0;
        for e in b.edge_list().to_vec() {
            let Ok(w) = widest_wedge_bound(&k, &mut b, e, 1e-6) else {
                continue;
            };
            if (wedge_at_middle(&k, &mut b, e).unwrap() - right).abs() > 1e-9 {
                continue;
            }
            rims += 1;
            assert!(
                w.wedge >= right && w.wedge - right < 1e-5,
                "{e:?}: widest_wedge_bound blew up: {w:?}"
            );
        }
        assert_eq!(rims, 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
