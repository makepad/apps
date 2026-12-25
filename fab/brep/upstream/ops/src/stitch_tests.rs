
    use super::*;
    use crate::boolean::{boolean, BooleanOp};
    use crate::measure::tests::kernel_order;
    use crate::{make_box, session};
    use solidcore::blend::fillet_executive::api::create_face_from_surface;
    use solidcore::geom::extent2d::Extent2d;
    use solidcore::primitive::api_primitives::create_box;
    use solidcore::surface::plane::Plane;
    use solidcore::surface::surface::Surface;
    use solidcore::{Point3, Vec2};

    fn all_fixes() {
        session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
    }

    /// The cap of the box [0, 10]^2 x [10, 15], its bottom open: five planar faces, each its own
    /// face with its own edges, added to `b`.
    fn add_cap(k: &mut Kernel, b: &mut Brep) {
        type Side = ([f64; 3], [f64; 3], [f64; 3], [f64; 2]);
        let sides: [Side; 5] = [
            (
                [0.0, 0.0, 10.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [10.0, 5.0],
            ),
            (
                [0.0, 10.0, 10.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [10.0, 5.0],
            ),
            (
                [0.0, 0.0, 10.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [10.0, 5.0],
            ),
            (
                [10.0, 0.0, 10.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [10.0, 5.0],
            ),
            (
                [0.0, 0.0, 15.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [10.0, 10.0],
            ),
        ];
        for (o, u, v, [du, dv]) in sides {
            let p = Plane::new(
                Point3::new(o[0], o[1], o[2]),
                solidcore::Vec3::new(u[0], u[1], u[2]),
                solidcore::Vec3::new(v[0], v[1], v[2]),
                Vec2::new(1.0, 1.0),
                &Extent2d::from_bounds(0.0, 0.0, du, dv),
            );
            create_face_from_surface(k, b, &Surface::from(p)).unwrap();
        }
        b.refresh_cached_topology();
    }

    /// What a 10 mm cube is merged with before the cap goes on.
    #[derive(Clone, Copy)]
    enum Beside {
        Nothing,
        /// The cube [3, 7]^3 inside it, a second material region.
        Inner,
        /// The cube [10, 20] x [0, 10]^2 beside it: their shared face is a partition, whose
        /// rim edges at x = 10 have three faces each.
        Next,
    }

    /// A 10 mm cube, merged with `beside`, and the cap of [0, 10]^2 x [10, 15] laid on the
    /// cube's top edges.
    fn capped(beside: Beside) -> Body {
        session::run("capped", |k| {
            let mut b = create_box(k, Point3::ZERO, 10.0, 10.0, 10.0)?;
            let other = match beside {
                Beside::Nothing => None,
                Beside::Inner => Some(create_box(k, Point3::new(3.0, 3.0, 3.0), 4.0, 4.0, 4.0)?),
                Beside::Next => Some(create_box(
                    k,
                    Point3::new(10.0, 0.0, 0.0),
                    10.0,
                    10.0,
                    10.0,
                )?),
            };
            if let Some(c) = other {
                b = solidcore::boolean::api_brep::boolean_merge(k, b, c)?;
            }
            add_cap(k, &mut b);
            Ok(b)
        })
        .map(Body::new)
        .unwrap()
    }

    fn partitions(b: &Body) -> usize {
        faces_between_material(&b.lock()).unwrap().len()
    }

    /// The cap's rim lies on the cube's top edges, which two faces already share: the second
    /// pass glues it there, closing the space under it, and the cube's top, now inside, goes: a
    /// 10 x 10 x 15 box.
    #[test]
    fn a_cap_on_a_cube_s_top_edges_closes_into_one_box() {
        all_fixes();
        let b = capped(Beside::Nothing);
        assert_eq!(b.counts().unwrap()[0], 11);
        let (s, closed) = stitch(b, 1e-6).unwrap();
        assert!(closed);
        assert_eq!(s.counts().unwrap(), [10, 20, 12]);
        assert!((s.volume(1e-8).unwrap() - 1500.0).abs() < 1e-6);
    }

    /// A partition the body came with (the inner cube's six faces, between it and the rest of
    /// the cube, both material) survives the second pass; only the face the gluing put inside
    /// (the cube's top) goes. Before: 6 + 6 + 5 faces, 6 of them partitions; after: 16, the same
    /// 6 partitions.
    #[test]
    fn a_partition_the_body_came_with_survives_the_stitch() {
        all_fixes();
        let b = capped(Beside::Inner);
        assert_eq!(b.counts().unwrap()[0], 17);
        assert_eq!(partitions(&b), 6);
        let (s, _) = stitch(b, 1e-6).unwrap();
        assert_eq!(s.counts().unwrap()[0], 16, "{:?}", s.counts());
        assert_eq!(partitions(&s), 6);
    }

    /// A lid laid on a blind pocket's rim (the 10 mm cube less [3, 7]^2 x [5, 10], 920 mm^3)
    /// closes the pocket off from the outside: it becomes material, its walls and floor go,
    /// and the lid is part of the top: one closed 1000 mm^3 box.
    #[test]
    fn a_lid_on_a_pocket_s_rim_fills_the_pocket() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]).unwrap();
        let t = make_box([3.0, 3.0, 5.0], [4.0, 4.0, 6.0]).unwrap();
        let b = boolean(a, t, BooleanOp::Subtract).unwrap().unwrap();
        assert!((b.volume(1e-8).unwrap() - 920.0).abs() < 1e-6);
        assert_eq!(b.counts().unwrap()[0], 11);
        session::run("lid", |k| {
            let mut g = b.lock();
            let p = Plane::new(
                Point3::new(3.0, 3.0, 10.0),
                solidcore::Vec3::new(1.0, 0.0, 0.0),
                solidcore::Vec3::new(0.0, 1.0, 0.0),
                Vec2::new(1.0, 1.0),
                &Extent2d::from_bounds(0.0, 0.0, 4.0, 4.0),
            );
            create_face_from_surface(k, &mut g, &Surface::from(p))?;
            g.refresh_cached_topology();
            Ok(())
        })
        .unwrap();
        let (s, closed) = stitch(b, 1e-6).unwrap();
        assert!(closed);
        assert_eq!(s.counts().unwrap(), [7, 16, 12]);
        assert!((s.volume(1e-8).unwrap() - 1000.0).abs() < 1e-6);
    }

    /// Edges of more than two faces the body came with (where the partition between two
    /// merged cubes meets their boundary) are not the gluing's: the cap over the first cube
    /// is glued, the first cube's top goes, the partition stays. Before: 11 + 5 faces, one
    /// partition, four edges of three faces; after: 15 faces, the same partition.
    #[test]
    fn edges_of_three_faces_the_body_came_with_do_not_refuse_the_stitch() {
        all_fixes();
        let b = capped(Beside::Next);
        assert_eq!(b.counts().unwrap()[0], 16);
        assert_eq!(partitions(&b), 1);
        assert_eq!(spine_edges(&b.lock()).unwrap().len(), 4);
        let (s, _) = stitch(b, 1e-6).unwrap();
        assert_eq!(s.counts().unwrap()[0], 15, "{:?}", s.counts());
        assert_eq!(partitions(&s), 1);
        assert!((s.volume(1e-8).unwrap() - 2500.0).abs() < 1e-6);
    }

    /// The gluing is judged side by side: a material side that is not material after it is
    /// an opened solid, whatever new material it closed (the region counts can still rise).
    /// Here the first cube's region is made void after a gluing that closed the cap's space:
    /// there are as many material regions as before, but the cube's sides were opened.
    #[test]
    fn a_material_side_lost_is_an_opened_solid_whatever_the_counts() {
        all_fixes();
        let b = capped(Beside::Inner);
        session::run("judge", |k| {
            let mut c = brep_copy(k, &b.lock())?;
            let before = material_sides(&c)?;
            stitch_faces(k, &mut c, 1e-6, None, true)?;
            assert_eq!(material_change(&before, &c)?, (false, true));
            // the outer cube's region (not the inner cube's, not the cap's) made void: the
            // region beside its face at x = 0
            let infinite = c.infinite_region();
            let side = bl::faces(&c, None)?
                .into_iter()
                .find(|&f| {
                    solidcore::query::api_queries::face_bounding_box(k, &c, f, true)
                        .is_ok_and(|x| x.max().x < 1e-9)
                })
                .unwrap();
            let outer = face_side_regions(&c, side)?
                .into_iter()
                .flatten()
                .find(|&r| Some(r) != infinite)
                .unwrap();
            c.region_mut(outer)?.set_is_void(1);
            assert_eq!(material_change(&before, &c)?, (true, true));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn two_boxes_side_by_side_merge_into_one_box() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let b = make_box([1.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let u = boolean(a, b, BooleanOp::Union).unwrap().unwrap();
        let order = kernel_order(&u);
        let m = merge_faces(u, &order, &[]).unwrap();
        assert_eq!(m.counts().unwrap(), [6, 12, 8]);
        assert!((m.volume(1e-8).unwrap() - 2.0).abs() < 1e-9);
        let c = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let order = kernel_order(&c);
        assert_eq!(merge_faces(c, &order, &[99]).unwrap_err(), Error::Argument);
    }

    /// Kept edges stay: a 2 mm cube imprinted across x = 1 has its four side faces split
    /// there (10 faces); merged keeping the four edges at x = 1 it stays so, merged keeping
    /// none it is the cube again.
    #[test]
    fn merge_faces_keeps_the_record_edges_it_is_given() {
        all_fixes();
        let cut = || {
            let body = make_box([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]).unwrap();
            let tool = make_box([1.0, -1.0, -1.0], [4.0, 4.0, 4.0]).unwrap();
            crate::boolean::imprint(body, tool).unwrap().0
        };
        let u = cut();
        assert_eq!(u.counts().unwrap()[0], 10);
        let order = kernel_order(&u);
        let across: Vec<usize> = {
            let k = u.lock();
            order
                .edges
                .iter()
                .enumerate()
                .filter(|&(_, &e)| {
                    let x = edge::vertices(&k, e, None).unwrap();
                    x.len() == 2
                        && x.iter().all(|v| {
                            v.is_some_and(|v| (k.vertex(v).unwrap().point.x - 1.0).abs() < 1e-12)
                        })
                })
                .map(|(i, _)| i)
                .collect()
        };
        assert_eq!(across.len(), 4, "the cut's four edges");
        let kept = merge_faces(u, &order, &across).unwrap();
        assert_eq!(kept.counts().unwrap(), [10, 20, 12]);
        let u = cut();
        let order = kernel_order(&u);
        assert_eq!(
            merge_faces(u, &order, &[]).unwrap().counts().unwrap(),
            [6, 12, 8]
        );
    }

    /// The same kept edges named three ways give the same body: by record index, by native
    /// index, and by a point at each edge's midpoint. A point near no edge comes back as its
    /// miss, an index past the edges as [`Error::Argument`], and the closed contract with
    /// tolerances grown keeps the same faces.
    #[test]
    fn merge_faces_with_keeps_the_same_edges_by_index_or_point() {
        all_fixes();
        let cut = || {
            let body = make_box([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]).unwrap();
            let tool = make_box([1.0, -1.0, -1.0], [4.0, 4.0, 4.0]).unwrap();
            crate::boolean::imprint(body, tool).unwrap().0
        };
        let u = cut();
        let order = kernel_order(&u);
        let (record, native, mids): (Vec<usize>, Vec<usize>, Vec<[f64; 3]>) = {
            let k = u.lock();
            let list = k.edge_list().to_vec();
            let mut record = Vec::new();
            let mut native = Vec::new();
            let mut mids = Vec::new();
            for (i, &e) in order.edges.iter().enumerate() {
                let x = edge::vertices(&k, e, None).unwrap();
                let ends: Vec<_> = x
                    .iter()
                    .flatten()
                    .map(|&v| k.vertex(v).unwrap().point)
                    .collect();
                if ends.len() == 2 && ends.iter().all(|p| (p.x - 1.0).abs() < 1e-12) {
                    record.push(i);
                    native.push(list.iter().position(|&n| n == e).unwrap());
                    mids.push([
                        1.0,
                        (ends[0].y + ends[1].y) / 2.0,
                        (ends[0].z + ends[1].z) / 2.0,
                    ]);
                }
            }
            (record, native, mids)
        };
        assert_eq!(record.len(), 4, "the cut's four edges");
        let proved = MergeOptions {
            contract: Contract::Proved,
            grow_tolerances: false,
        };
        let by_record = merge_faces_with(
            cut(),
            KeptEdges::Record {
                order: &order,
                edges: &record,
            },
            proved,
        )
        .unwrap()
        .unwrap();
        let by_native = merge_faces_with(cut(), KeptEdges::Native(&native), proved)
            .unwrap()
            .unwrap();
        let near = KeptEdges::Nearest {
            points: &mids,
            tolerance: 1e-3,
        };
        let by_point = merge_faces_with(cut(), near, proved).unwrap().unwrap();
        let bytes = |b: &Body| b.to_smb(false).unwrap();
        assert_eq!(by_record.counts().unwrap(), [10, 20, 12]);
        assert_eq!(bytes(&by_native), bytes(&by_record));
        assert_eq!(bytes(&by_point), bytes(&by_record));
        let far = KeptEdges::Nearest {
            points: &[[50.0, 50.0, 50.0]],
            tolerance: 1e-3,
        };
        assert_eq!(
            merge_faces_with(cut(), far, proved).unwrap().unwrap_err(),
            Miss::None(0)
        );
        assert_eq!(
            merge_faces_with(cut(), KeptEdges::Native(&[usize::MAX]), proved).unwrap_err(),
            Error::Argument
        );
        let closed = MergeOptions {
            contract: Contract::Closed,
            grow_tolerances: true,
        };
        let grown = merge_faces_with(cut(), KeptEdges::Native(&native), closed)
            .unwrap()
            .unwrap();
        assert_eq!(grown.counts().unwrap(), [10, 20, 12]);
    }

    /// #16866, #15715, #15661: a rod of radius 6 threaded M12 x 1.75 (cut by the screw sweep of
    /// a 60-degree groove: root flat P/4 wide at radius 6 - 5H/8, H = sqrt(3)/2 P, flanks out
    /// past the crest), then merged as SolidCraft cleans a body up before Offset Faces. The
    /// sweep's root wall is a cylinder in half-turn faces, each on its own cylinder turned half
    /// a turn from the last: merged, a face takes in the next one across its surface's seam.
    /// The merged face keeps a seam, as a face on a periodic surface has it (WR-599): without
    /// it, its loop's UV trims jumped by the period and the check found the loop's orientation
    /// wrong. The merge leaves a valid solid of the same volume.
    #[test]
    fn a_thread_s_root_merged_across_its_seam_stays_valid() {
        use crate::CheckLevel;
        all_fixes();
        let pitch = 1.75;
        // H = sqrt(3)/2 P = 1.5155444566227676; the root at 6 - 5H/8, the profile out at
        // 6 + P/20; a flank's rise across them (out - root) tan 30 degrees.
        let (root, out) = (5.0527847146107705, 6.0875);
        let flank = 0.5973931485540923;
        let (low, high) = (-pitch - pitch / 8.0, -pitch + pitch / 8.0);
        let corners = [
            [0.0, root, low],
            [0.0, out, low - flank],
            [0.0, out, high + flank],
            [0.0, root, high],
        ];
        let groove: Vec<crate::sweep::Curve> = (0..4)
            .map(|i| crate::sweep::Curve::Line {
                start: corners[i],
                end: corners[(i + 1) % 4],
            })
            .collect();
        // two pitches of rod (z 0 to 3.5); the groove from z -2.6 to 5.2, past both ends
        let tool = crate::sweep::screw_sweep(
            &groove,
            [0.0, 0.0, -pitch],
            [0.0, 0.0, 1.0],
            pitch,
            3.5,
            None,
            pitch / 1e4,
        )
        .unwrap();
        let rod = crate::make_cylinder([0.0; 3], 6.0, 2.0 * pitch).unwrap();
        let cut = boolean(rod, tool, BooleanOp::Subtract).unwrap().unwrap();
        assert!(cut.check(CheckLevel::All).unwrap().is_valid());
        // each volume within its relative accuracy: the two agree within twice it
        let accuracy = 1e-8;
        let volume = cut.volume(accuracy).unwrap();
        let order = kernel_order(&cut);
        let merged = merge_faces(cut, &order, &[]).unwrap();
        let report = merged.check(CheckLevel::All).unwrap();
        assert!(report.is_valid(), "{report}");
        // Faces: the two caps; the crest (the rod's own cylinder) in its 3 turn pieces, apart
        // at the rod's seam; the flanks in the 10 pieces the sweep made, cut to the rod; the
        // root's 6 half-turn faces merged in pairs, each pair kept apart from the next at the
        // kept surface's seam: 3. 2 + 3 + 10 + 3 = 18. Edges, by the faces they join: flank
        // and flank 8, flank and crest 14, flank and root 14, flank and cap 4, crest and cap
        // 2, root and cap 4, and the seams, 2 on the crest and 2 completed on the root: 50.
        // One shell of faces with one loop each: V = 2 - F + E = 34.
        assert_eq!(merged.counts().unwrap(), [18, 50, 34]);
        // The completed seams: the axial edges between two root faces (their ends on the
        // root's radius within the edge's tolerance) lie on both faces' surfaces within that
        // tolerance, every sample's distance with its proved rounding bound.
        let order = kernel_order(&merged);
        let seams: Vec<(usize, Vec<usize>, f64)> = {
            let g = merged.lock();
            order
                .edges
                .iter()
                .enumerate()
                .filter_map(|(i, &e)| {
                    let tol = g.edge(e).unwrap().tolerance;
                    let ends: Vec<_> = edge::vertices(&g, e, None)
                        .unwrap()
                        .into_iter()
                        .flatten()
                        .map(|v| g.vertex(v).unwrap().point)
                        .collect();
                    let [a, b] = ends.as_slice() else { return None };
                    let (dx, dy) = (a.x - b.x, a.y - b.y);
                    let axial = dx * dx + dy * dy <= tol * tol;
                    // |r - root| <= tol, squared
                    let on_root = [a, b].iter().all(|p| {
                        let r2 = p.x * p.x + p.y * p.y;
                        (root - tol) * (root - tol) <= r2 && r2 <= (root + tol) * (root + tol)
                    });
                    let faces: Vec<usize> = edge::faces(&g, e, None)
                        .unwrap()
                        .iter()
                        .map(|f| order.faces.iter().position(|x| x == f).unwrap())
                        .collect();
                    (axial && on_root).then_some((i, faces, tol))
                })
                .collect()
        };
        assert_eq!(seams.len(), 2, "the root's two completed seams");
        for (e, faces, tol) in seams {
            assert_eq!(faces.len(), 2);
            for f in faces {
                for s in merged.edge_face_gap_samples(&order, e, f).unwrap() {
                    let gap = s.distance.value + s.distance.bound;
                    assert!(gap <= tol, "seam {e} is {gap} off face {f}");
                }
            }
        }
        let merged_volume = merged.volume(accuracy).unwrap();
        assert!(
            (merged_volume - volume).abs() <= 2.0 * accuracy * volume,
            "{merged_volume} != {volume}"
        );
    }

    /// The square sheet [0, 10]^2 in z = 0 (one face, four edges, four vertices), each edge
    /// `split` (by its index in the kernel's list) cut at the middle of its interval: a vertex
    /// put there, on the edge's own line. With the record indices of those vertices.
    fn square(split: &[usize]) -> (Body, Vec<usize>) {
        square_edited(split, |_, _| {})
    }

    /// [`square`], its B-rep then edited by `edit` before it is made a body.
    fn square_edited(
        split: &[usize],
        edit: impl FnOnce(&mut Kernel, &mut Brep),
    ) -> (Body, Vec<usize>) {
        let mut k = Kernel::default();
        let p = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            solidcore::Vec3::new(1.0, 0.0, 0.0),
            solidcore::Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
        );
        let (mut b, _) =
            solidcore::topology::brep::sheet::sheet_on(&mut k, Surface::from(p), 1e-6).unwrap();
        let edges = b.edge_list().to_vec();
        let corners = b.vertex_list().to_vec();
        for &i in split {
            let e = edges[i];
            let t = b.edge(e).unwrap().interval.mid();
            b.set_editing_enabled(true);
            with_kernel_callbacks(&mut k, &mut b, |k, b, env| {
                solidcore::topology::brep::p9::make_vertex_split_edge(
                    k,
                    b,
                    e,
                    t,
                    env,
                    &crate::split::curve_ref,
                )
            })
            .unwrap();
            b.set_editing_enabled(false);
            b.refresh_cached_topology();
        }
        edit(&mut k, &mut b);
        b.refresh_cached_topology();
        let sheet = Body::new(b);
        let cut = sheet
            .own_order()
            .vertices
            .iter()
            .enumerate()
            .filter(|(_, v)| !corners.contains(v))
            .map(|(i, _)| i)
            .collect();
        (sheet, cut)
    }

    /// A corner of the square, where its two edges turn, is no join: refused, the sheet as it
    /// was. No vertex, or one past the list, is a bad ask.
    #[test]
    fn a_corner_where_the_edges_turn_is_not_joined() {
        all_fixes();
        let (sheet, _) = square(&[]);
        let order = sheet.own_order();
        assert_eq!(sheet.counts().unwrap(), [1, 4, 4]);
        assert!(matches!(
            join_edges_at(&sheet, &order, &[0]),
            Err(Error::Unsupported(_))
        ));
        assert_eq!(
            join_edges_at(&sheet, &order, &[]).err(),
            Some(Error::Argument)
        );
        assert_eq!(
            join_edges_at(&sheet, &order, &[99]).err(),
            Some(Error::Argument)
        );
        assert_eq!(sheet.counts().unwrap(), [1, 4, 4]);
    }

    /// A vertex that only marks a point inside the square (a vertex loop) has no two edges to
    /// join: refused, the loop kept. (The kernel's join deletes such a vertex with its loop, and
    /// the vertex gone read as a join.)
    #[test]
    fn a_point_on_the_face_is_no_join() {
        use solidcore::nurbs::b_spline_surface_n_lib::p2::OrientType;
        all_fixes();
        let (sheet, point) = square_edited(&[], |k, b| {
            let face = b.face_list()[0];
            b.set_editing_enabled(true);
            with_kernel_callbacks(k, b, |_, b, env| {
                solidcore::topology::brep::p9::make_vertex_loop(
                    b,
                    face,
                    Point3::new(5.0, 5.0, 0.0),
                    OrientType::Opposite,
                    env,
                )
            })
            .unwrap();
            b.set_editing_enabled(false);
        });
        assert_eq!(sheet.counts().unwrap(), [1, 4, 5]);
        assert_eq!(point.len(), 1);
        let order = sheet.own_order();
        assert!(matches!(
            join_edges_at(&sheet, &order, &point),
            Err(Error::Unsupported(_))
        ));
        assert_eq!(sheet.counts().unwrap(), [1, 4, 5]);
    }

    /// A square cut on one side, another side (two corners its ends) without its UV trims and its
    /// line lifted 1e-5 off the plane, the sheet's tolerance 1e-6: joining the cut side again
    /// touches no other edge, but writing the result out builds the lifted side's trims and
    /// raises it. Refused: every edge and vertex keeps its tolerance.
    #[test]
    fn a_join_whose_written_result_widens_another_edge_is_refused() {
        use solidcore::curve::curve::Curve;
        use solidcore::curve::line::Line;
        all_fixes();
        let corners = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
        ];
        let (sheet, cut) = square_edited(&[0], |k, b| {
            let ends = |b: &Brep, e: EdgeId| {
                let [a, z] = b.edge(e).unwrap().vertices;
                [b.vertex(a).unwrap().point, b.vertex(z).unwrap().point]
            };
            let side = b
                .edge_list()
                .iter()
                .copied()
                .find(|&e| ends(b, e).iter().all(|p| corners.contains(p)))
                .unwrap();
            let [a, z] = ends(b, side);
            let line = Curve::from(Line::from_points(
                Point3::new(a.x, a.y, 1e-5),
                Point3::new(z.x, z.y, 1e-5),
                3,
            ));
            // its old curve and, through the change notification, its uses' UV trims deleted
            b.set_editing_enabled(true);
            with_kernel_callbacks(k, b, |_, b, env| {
                edge::replace_3d_curve(b, side, Some(line), env)
            })
            .unwrap();
            b.set_editing_enabled(false);
            for eu in b.edge(side).unwrap().edgeuses.clone() {
                b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
            }
        });
        assert_eq!(sheet.counts().unwrap(), [1, 5, 5]);
        let order = sheet.own_order();
        assert!(matches!(
            join_edges_at(&sheet, &order, &cut),
            Err(Error::Unsupported(_))
        ));
        assert_eq!(sheet.counts().unwrap(), [1, 5, 5]);
    }

    /// A straight edge cut in two is joined back where it was cut: one face (kept, the sheet's
    /// own), four edges, four vertices; the joined edge comes from both pieces, every other
    /// edge from itself. Two cut edges are joined in one call. The sheet itself is unchanged.
    #[test]
    fn a_straight_edge_cut_in_two_is_joined_again() {
        all_fixes();
        let (sheet, cut) = square(&[0]);
        assert_eq!(sheet.counts().unwrap(), [1, 5, 5]);
        let order = sheet.own_order();
        assert_eq!(cut.len(), 1);
        let (joined, history) = join_edges_at(&sheet, &order, &cut).unwrap();
        assert_eq!(joined.counts().unwrap(), [1, 4, 4]);
        assert_eq!(sheet.counts().unwrap(), [1, 5, 5]);
        assert_eq!(history.faces.len(), 1);
        assert_eq!(history.faces[0].origins, vec![history::FaceOrigin::Face(0)]);
        let mut from: Vec<usize> = history.edges.iter().map(Vec::len).collect();
        from.sort_unstable();
        assert_eq!(from, vec![1, 1, 1, 2], "{:?}", history.edges);

        let (two, cut) = square(&[0, 2]);
        assert_eq!(two.counts().unwrap(), [1, 6, 6]);
        let order = two.own_order();
        assert_eq!(cut.len(), 2);
        let (joined, _) = join_edges_at(&two, &order, &cut).unwrap();
        assert_eq!(joined.counts().unwrap(), [1, 4, 4]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
