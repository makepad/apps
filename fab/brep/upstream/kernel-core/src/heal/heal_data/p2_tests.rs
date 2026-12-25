
    use super::*;
    use crate::intersect::point_class::{ClassObject, ClassObjectKind};

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H;
    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Other
        }
    }
    impl LoopObject for H {
        fn from_loop(_l: LoopId) -> Self {
            H
        }
    }

    /// #21097 review of #25838: a raise holds only where every edge that needs its certified bound
    /// holds one under the raised limit. A kept edge read at the size class's limit (1e-2) whose
    /// formula lies a hair under it needs its bound; where none can be had, the edge branch falls
    /// back to its sampled formula at the raised body, 0.00998, under the limit, so no tolerance
    /// past the limit would be uncertified, but the edge would drop from its read tolerance to a
    /// sample. The raise is refused for it, as for one whose bound passes the raised limit. An
    /// edge that needs no bound, or holds one, keeps the raise.
    #[test]
    fn a_raise_holds_only_where_every_edge_that_needs_a_bound_holds_one() {
        let branch = |tolerance, needs_bound, covered: Option<f64>, certified| EdgeBranch {
            tolerance,
            needs_bound,
            covered,
            certified,
        };
        // kept at the limit, no bound to be had: the sampled formula under the limit
        assert!(!branch(0.009_98, true, None, false).raise_holds());
        // a bound past the raised limit (3.03e-2): the formula stands
        assert!(!branch(0.0331, true, Some(0.031), false).raise_holds());
        // the bound held
        assert!(branch(0.0091, true, Some(0.0091), true).raise_holds());
        // no bound needed: a sample under the limit, as without a raise
        assert!(branch(0.005, false, None, false).raise_holds());
    }

    #[test]
    fn edge_len_index_buckets_by_decade() {
        assert_eq!(edge_len_histogram_index(1e-6).unwrap(), 0);
        assert_eq!(edge_len_histogram_index(5e-5).unwrap(), 1);
        assert_eq!(edge_len_histogram_index(0.5).unwrap(), 5);
        assert_eq!(edge_len_histogram_index(5.0).unwrap(), 6);
        assert_eq!(edge_len_histogram_index(9999.0).unwrap(), 9);
        assert_eq!(edge_len_histogram_index(1e5).unwrap(), 10);
        assert!(edge_len_histogram_index(f64::NAN).is_err());
    }

    #[test]
    fn pair_remove_keeps_upstream_skip() {
        let mut arena: PropsArena<VertexPropsId, VertexProps> = PropsArena::default();
        let ids: Vec<_> = (0..4).map(|_| arena.alloc(VertexProps::new())).collect();
        let mut a: PairProbArray<VertexPropsId, VertexFlag> =
            PairProbArray::new(HealerOpType::None);
        a.base.setup(
            HealerOpType::CacheCoinVertices,
            Some(VertexFlag::BadCoincidentVertex),
        );
        for &i in &ids {
            a.base.add(&mut arena, i, true).unwrap();
        }
        assert!(a.remove(&arena, ids[2]).unwrap());
        assert_eq!(a.base.prob_array, vec![ids[0], ids[1]]);
        // a single trailing TRUE member of an odd list reads past the end upstream
        let mut b: PairProbArray<VertexPropsId, VertexFlag> =
            PairProbArray::new(HealerOpType::None);
        b.base
            .setup(HealerOpType::None, Some(VertexFlag::BadCoincidentVertex));
        b.base.add(&mut arena, ids[0], true).unwrap();
        assert!(b.remove(&arena, ids[1]).is_err());
    }

    /// `PairProbArray::remove` as it was before #35833, shifting the list at each removal.
    fn pair_remove_by_shifting<S: PropsStore<VertexPropsId, Props = VertexProps>>(
        me: &mut PairProbArray<VertexPropsId, VertexFlag>,
        store: &S,
        e: VertexPropsId,
    ) -> Result<bool> {
        let flag = |store: &S, x: Option<VertexPropsId>| -> Result<u64> {
            let x = x.ok_or_else(|| SolidError::invalid_input(OP_PAIR, "read past the end"))?;
            let link = me
                .base
                .obj_prob_flag
                .ok_or_else(|| SolidError::invalid_input(OP_PAIR, "no member flag"))?;
            Ok(link.get(store.props(x)?))
        };

        // manage coin pairs
        let mut curr_cnt: usize = 0;
        let mut removed_pair = false;
        let mut rtn = false;
        let mut ii: usize = 0;
        while ii < me.base.prob_array.len() + if removed_pair { 2 } else { 0 } {
            if removed_pair {
                ii -= 2;
                removed_pair = false;
            }
            // when past the list of current problems
            let size = me.base.prob_array.len();
            if ii + 1 > size
                || flag(store, me.base.prob_array.get(ii).copied())? != 1
                || flag(store, me.base.prob_array.get(ii + 1).copied())? != 1
            {
                break;
            }
            curr_cnt += 1;

            // when this coincident pair contains the TgtElement
            if me.base.prob_array.get(ii) == Some(&e) || me.base.prob_array.get(ii + 1) == Some(&e)
            {
                me.base.prob_array.drain(ii..ii + 2);
                curr_cnt -= 1;
                removed_pair = true;
                rtn = true;
            }
            ii += 2;
        }

        // manage fixed single entries
        let mut ii = 2 * curr_cnt;
        while ii < me.base.prob_array.len() {
            // when this is the TgtElement
            if me.base.prob_array.get(ii) == Some(&e) {
                me.base.prob_array.remove(ii);
                rtn = true;
            }
            ii += 1;
        }
        Ok(rtn)
    }

    /// The one-pass `remove` leaves the same list and answer as the shifting one it
    /// replaces (#35833), the skip after a removed single member, repeats and errors
    /// included: every list of up to six members drawn from two flagged and two unflagged
    /// ids, removing each id.
    #[test]
    fn pair_remove_matches_the_shifting_remove() {
        let mut arena: PropsArena<VertexPropsId, VertexProps> = PropsArena::default();
        let ids: Vec<_> = (0..4).map(|_| arena.alloc(VertexProps::new())).collect();
        let mut seed: PairProbArray<VertexPropsId, VertexFlag> =
            PairProbArray::new(HealerOpType::None);
        seed.base
            .setup(HealerOpType::None, Some(VertexFlag::BadCoincidentVertex));
        for (n, &i) in ids.iter().enumerate() {
            seed.base.add(&mut arena, i, n < 2).unwrap();
        }
        let mut checked = 0;
        for len in 0..=6u32 {
            for code in 0..4usize.pow(len) {
                let list: Vec<_> = (0..len).map(|k| ids[(code / 4usize.pow(k)) % 4]).collect();
                for &e in &ids {
                    let mut new = seed.clone();
                    new.base.prob_array = list.clone();
                    let mut old = new.clone();
                    let new_result = new.remove(&arena, e);
                    let old_result = pair_remove_by_shifting(&mut old, &arena, e);
                    assert_eq!(
                        new_result.as_ref().ok(),
                        old_result.as_ref().ok(),
                        "{list:?} {e:?}"
                    );
                    assert_eq!(new.base.prob_array, old.base.prob_array, "{list:?} {e:?}");
                    checked += 1;
                }
            }
        }
        assert_eq!(
            checked,
            4 * (1..=6).map(|n| 4usize.pow(n)).sum::<usize>() + 4
        );
    }

    /// Removing several entries in one pass leaves what removing the first of each in turn left
    /// (#35833), entries listed twice, asked for twice or not listed included: every list of up
    /// to five entries and every request of up to three, from three values.
    #[test]
    fn remove_firsts_matches_removing_one_at_a_time() {
        let words = |longest: u32| -> Vec<Vec<usize>> {
            (0..=longest)
                .flat_map(|len| (0..3usize.pow(len)).map(move |code| (len, code)))
                .map(|(len, code)| (0..len).map(|k| code / 3usize.pow(k) % 3).collect())
                .collect()
        };
        for list in words(5) {
            for gone in words(3) {
                let (mut one, mut all) = (list.clone(), list.clone());
                let removed = gone.iter().filter(|x| remove_first(&mut one, x)).count();
                assert_eq!(remove_firsts(&mut all, &gone), removed, "{list:?} {gone:?}");
                assert_eq!(all, one, "{list:?} {gone:?}");
            }
        }
    }

    /// Removing and freeing several targets together leaves the whole of the heal data as
    /// removing and freeing them one at a time did (#35833), in any order, and with the same error
    /// where one is asked for twice (its record is freed) or a pair list ends in half a pair.
    #[test]
    fn removing_targets_together_matches_one_at_a_time() {
        let (vs, es, fs): (Vec<_>, Vec<_>, Vec<_>) = (
            (0..4).map(VertexId::from_index).collect(),
            (0..4).map(EdgeId::from_index).collect(),
            (0..4).map(FaceId::from_index).collect(),
        );
        let seed = |half_pair: bool| {
            let mut h = HealData::<H>::with_targets(&vs, &es, &fs);
            let (v, e, f) = (
                h.tgt_vertex_props.clone(),
                h.tgt_edge_props.clone(),
                h.tgt_face_props.clone(),
            );
            for i in 0..4 {
                h.vertex_props.get_mut(v[i]).unwrap().vertex = Some(vs[i]);
                h.edge_props.get_mut(e[i]).unwrap().edge = Some(es[i]);
                h.face_props.get_mut(f[i]).unwrap().props.face = Some(fs[i]);
            }
            h.bad_obj_props_back_pointers.prob_array = vec![
                PropsRef::Face(f[1]),
                PropsRef::Vertex(v[2]),
                PropsRef::Edge(e[0]),
                PropsRef::Vertex(v[0]),
                PropsRef::Face(f[3]),
            ];
            h.bad_vertex_props_small_zone_tol_3d.prob_array = vec![v[2], v[0], v[2], v[3]];
            h.warn_vertex_props_large_gap_3d.prob_array = vec![v[1]];
            h.bad_edge_props_uncontained.prob_array = vec![e[3], e[1], e[1], e[0]];
            h.bad_edge_props_degen_edges.prob_array = vec![e[2], e[3]];
            h.not_yet_face_props.prob_array = vec![f[0], f[2]];
            h.face_props_sheets.base.prob_array = vec![f[3], f[3], f[1]];
            h.ran_face_props_split_face_at_seam.base.prob_array = vec![f[2], f[0], f[1]];
            let half = usize::from(half_pair);
            h.bad_vertex_props_coin_vertices
                .base
                .setup(HealerOpType::None, Some(VertexFlag::BadCoincidentVertex));
            for &i in &[v[0], v[1], v[2], v[0], v[3]][..4 + half] {
                h.bad_vertex_props_coin_vertices
                    .base
                    .add(&mut h.vertex_props, i, true)
                    .unwrap();
            }
            h
        };
        let (mut failed, mut passed) = (0, 0);
        for half_pair in [false, true] {
            for order in [
                vec![],
                vec![1],
                vec![0, 2],
                vec![3, 1, 0],
                vec![2, 0, 3, 1],
                vec![1, 1],
                vec![0, 3, 0, 2],
            ] {
                let (mut one, mut all) = (seed(half_pair), seed(half_pair));
                let faces: Vec<_> = order.iter().map(|&i| one.tgt_face_props[i]).collect();
                let edges: Vec<_> = order.iter().map(|&i| one.tgt_edge_props[i]).collect();
                let vertices: Vec<_> = order.iter().map(|&i| one.tgt_vertex_props[i]).collect();
                let by_one: [Result<()>; 3] = [
                    faces.iter().try_for_each(|&id| {
                        one.remove_face_props_from_lists(id)?;
                        one.face_props.free(id);
                        Ok(())
                    }),
                    edges.iter().try_for_each(|&id| {
                        one.remove_edge_props_from_lists(id)?;
                        one.edge_props.free(id);
                        Ok(())
                    }),
                    vertices.iter().try_for_each(|&id| {
                        one.remove_vertex_props_from_lists(id)?;
                        one.vertex_props.free(id);
                        Ok(())
                    }),
                ];
                let together: [Result<()>; 3] = [
                    all.remove_and_free_face_props(&faces),
                    all.remove_and_free_edge_props(&edges),
                    all.remove_and_free_vertex_props(&vertices),
                ];
                assert_eq!(
                    format!("{together:?}"),
                    format!("{by_one:?}"),
                    "{order:?} {half_pair}"
                );
                assert_eq!(
                    format!("{all:?}"),
                    format!("{one:?}"),
                    "{order:?} {half_pair}"
                );
                for r in &together {
                    *(if r.is_ok() { &mut passed } else { &mut failed }) += 1;
                }
            }
        }
        assert!(
            passed > 20 && failed > 10,
            "{passed} passed, {failed} failed"
        );
    }

    /// Indexing the targets once gives what searching them for each wanted target gave
    /// (#35833): the props at a target's first place, in wanted order, repeats kept,
    /// and nothing for a target not on the list or past the end of the props.
    #[test]
    fn props_for_targets_matches_a_search_per_target() {
        let by_search = |targets: &[u32], props: &[char], wanted: &[u32]| -> Vec<char> {
            wanted
                .iter()
                .filter_map(|w| targets.iter().position(|t| t == w))
                .filter_map(|i| props.get(i).copied())
                .collect()
        };
        let targets = [4, 2, 7, 2, 9, 4, 1];
        let props = ['a', 'b', 'c', 'd', 'e', 'f'];
        for wanted in [
            vec![],
            vec![2],
            vec![1],
            vec![8],
            vec![4, 2, 4, 9, 7, 2, 8, 1, 1],
            vec![9, 9, 7, 3, 4],
        ] {
            assert_eq!(
                props_for_targets(&targets, &props, wanted.iter().copied()),
                by_search(&targets, &props, &wanted),
                "{wanted:?}"
            );
        }
        assert_eq!(
            props_for_targets(&targets, &props, [4, 2, 1].into_iter()),
            vec!['a', 'b']
        );
    }

    #[test]
    fn fresh_heal_data_is_set_up() {
        let h: HealData<H> = HealData::with_targets(&[], &[], &[]);
        assert_eq!(
            h.bad_edge_props_degen_edges.get_healer_op,
            HealerOpType::CacheEdgeprops
        );
        assert_eq!(h.non_degen_min_edge_length, BIG_DOUBLE);
        assert_eq!(h.edge_len_3d_histogram.len(), EDGELEN_BUCKET_CNT);
        assert_eq!(h.bad_face_props_missing_pole.prob_label, " - Bad ");
    }

    /// The certified edge/face gap on a procedural blend is to its definition S, not only to
    /// its net. S is the ball of radius 2 rolled between the planes y = 0 and z = 0 along x
    /// (a quarter cylinder about the line y = z = 2), its side t = 0 the line (x, 0, 2). The
    /// face is the strip t in [0, 0.01] on a net B that is S along v = 0 but for a cubic bump
    /// of height `h` towards -y over u in [0.3912, 0.3944], between two of the points the bound
    /// probes the net at (the edge's 257 equally spaced parameters, 100/256 and 101/256). Its
    /// stated bound is `h`. The edge on v = 0 is the net's own row, so it lies on B (bound to B
    /// about 0) and is off S by the bump, whose peak is `2h/3` (a uniform cubic B-spline's).
    /// The sum with a blend's bound is rounded up: `1 + 2^-53` rounds to 1 to nearest, under
    /// the two bounds' sum. Without a bound to add the gap's bound is kept bit for bit.
    #[test]
    fn a_blend_s_bound_is_added_rounded_up() {
        let tiny = f64::EPSILON / 2.0;
        assert_eq!(1.0 + tiny, 1.0);
        let sum = plus_net_bound(1.0, tiny).unwrap();
        assert!(sum > 1.0, "{sum}");
        assert!(sum <= 1.0 + 4.0 * f64::EPSILON, "{sum}");
        let g = 0.1 + 0.2;
        assert_eq!(plus_net_bound(g, 0.0).map(f64::to_bits), Some(g.to_bits()));
        assert_eq!(plus_net_bound(f64::MAX, f64::MAX), None);
        assert_eq!(plus_net_bound(1.0, -1e-9), None);
        assert_eq!(plus_net_bound(1.0, f64::NAN), None);
    }

    #[test]
    fn a_procedural_blend_s_gap_bound_is_to_its_definition() {
        use crate::blend::fillet_section::section::GnSectionFsg;
        use crate::curve::curve::Curve;
        use crate::geom::extent1d::Extent1d;
        use crate::math::{Point2, Point3};
        use crate::nurbs::b_spline_curve::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        use crate::surface::procedural_blend::{BlendDefinitionInput, ProceduralBlend};
        use crate::surface::surface::Surface;

        const L: f64 = 10.0;
        const R: f64 = 2.0;
        const DV: f64 = 0.01;
        let h = 1.5e-3;
        let mut k = Kernel::default();
        let plane = |p: [Point3; 4]| {
            Surface::from(BSplineSurface::create_bilinear_surface(p[0], p[1], p[2], p[3]).unwrap())
        };
        let o = Point3::new(0.0, 0.0, 0.0);
        let side = plane([
            o,
            Point3::new(L, 0.0, 0.0),
            Point3::new(0.0, 0.0, L),
            Point3::new(L, 0.0, L),
        ]);
        let floor_plane = plane([
            o,
            Point3::new(L, 0.0, 0.0),
            Point3::new(0.0, L, 0.0),
            Point3::new(L, L, 0.0),
        ]);
        let line = |a: Point3, b: Point3| BSplineCurve::create_line_segment(3, a, b).unwrap();
        let leader = line(Point3::new(0.0, R, R), Point3::new(L, R, R));
        let seed = line(Point3::new(0.0, R / L, 0.0), Point3::new(1.0, R / L, 0.0));
        let blend = |net: &BSplineSurface| {
            let input = BlendDefinitionInput {
                supports: [&side, &floor_plane],
                sides: [-1.0, 1.0],
                offsets: [R, R],
                law: None,
                order: 1,
                thumbweight: 0.0,
                leader: &leader,
                seeds: [&seed, &seed],
                bound: h,
                chamfer: None,
            };
            ProceduralBlend::create(&k, net, &input, |n, w| {
                GnSectionFsg::is_valid(n as usize, w)
            })
            .unwrap()
        };
        // S's section at t = 0 and t = DV, with its t-derivative (the same at every s)
        let any = BSplineSurface::create_bilinear_surface(
            o,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        let probe = blend(&any);
        let at = |t: f64| {
            let d = probe.evaluate_definition(&k, 0.5, t, 0, 1).unwrap();
            (d[0][0], d[0][1])
        };
        let ((p0, d0), (p1, d1)) = (at(0.0), at(DV));
        assert!(
            (p0 - Point3::new(L / 2.0, 0.0, R)).length() < 1e-12,
            "{p0:?}"
        );
        // the cubic Hermite in v through the section's ends: within 1e-9 of S on the strip
        let section = [p0, p0 + d0 * (DV / 3.0), p1 - d1 * (DV / 3.0), p1];
        let u_knots = [
            0.0, 0.1, 0.2, 0.3, 0.3912, 0.392, 0.3928, 0.3936, 0.3944, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0,
        ];
        let mut u_mults = vec![1; u_knots.len()];
        u_mults[0] = 4;
        u_mults[u_knots.len() - 1] = 4;
        let full: Vec<f64> = u_knots
            .iter()
            .zip(&u_mults)
            .flat_map(|(&t, &m)| std::iter::repeat_n(t, m))
            .collect();
        // Greville abscissae: x = L u exactly along the net; the control point whose basis
        // spans the five knots from 0.3912 to 0.3944 carries the bump
        let greville: Vec<f64> = full
            .windows(4)
            .skip(1)
            .map(|w| w[..3].iter().sum::<f64>() / 3.0)
            .collect();
        let bumped = 7;
        assert_eq!(full[bumped], 0.3912);
        assert_eq!(full[bumped + 4], 0.3944);
        let mut cps = Vec::new();
        for (i, &g) in greville.iter().enumerate() {
            for (j, q) in section.iter().enumerate() {
                let dy = if i == bumped && j == 0 { -h } else { 0.0 };
                cps.push(Point3::new(L * g, q.y + dy, q.z));
            }
        }
        let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 3,
            v_degree: 3,
            control_points: &cps,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &u_mults,
            v_multiplicities: &[4, 4],
            u_knots: &u_knots,
            v_knots: &[0.0, DV],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        let surface = Surface::from(blend(&net));
        // premise: the net is within its stated bound of S, and S is the quarter cylinder
        let mut most_off = 0.0_f64;
        for i in 0..=400 {
            for j in 0..=4 {
                let uv = Point2::new(f64::from(i) / 400.0, DV * f64::from(j) / 4.0);
                let s = surface.evaluate_point(&k, uv).unwrap();
                let r = det::hypot(s.y - R, s.z - R);
                assert!(
                    (r - R).abs() < 1e-12 && (s.x - L * uv.x).abs() < 1e-12,
                    "{s:?}"
                );
                most_off = most_off.max((net.evaluate_point(uv).unwrap() - s).length());
            }
        }
        assert!(most_off <= h, "{most_off}");
        // the edge on v = 0: the net's row, and its distance to S (|r - R| off the cylinder)
        let row: Vec<Point3> = cps.iter().step_by(section.len()).copied().collect();
        let curve = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 3,
            control_points: &row,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &u_mults,
            knots: &u_knots,
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let mut gap = 0.0_f64;
        for i in 0..=20_000 {
            let p = curve.evaluate_point(f64::from(i) / 20_000.0).unwrap();
            gap = gap.max((det::hypot(p.y - R, p.z - R) - R).abs());
        }
        assert!(gap > 0.66 * h && gap <= 2.0 * h / 3.0 + 1e-12, "{gap}");
        let (mut b, _) = crate::topology::brep::sheet::sheet_on(&mut k, surface, 1e-5).unwrap();
        let on_v0 = crate::topology::brep::p1::edges(&b, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let [a, z] = b.edge(e).unwrap().vertices;
                let (pa, pz) = (b.vertex(a).unwrap().point, b.vertex(z).unwrap().point);
                pa.y.abs() < 1e-9 && pz.y.abs() < 1e-9 && (pa.x - pz.x).abs() > L / 2.0
            })
            .unwrap();
        let edge = b.edge_mut(on_v0).unwrap();
        edge.curve = Some(Curve::from(curve));
        edge.interval = Extent1d::from_min_max(0.0, 1.0);
        let bound = certified_edge_face_gap(&k, &b, on_v0, 1e-4)
            .unwrap()
            .unwrap();
        // the net's bound alone is about 0: the bound to S holds the edge's gap
        assert!(
            bound >= gap,
            "bound {bound} under the edge's gap to S {gap}"
        );
        assert!(bound <= h + 1e-4, "{bound}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
