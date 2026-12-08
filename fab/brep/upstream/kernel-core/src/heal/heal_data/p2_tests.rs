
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
