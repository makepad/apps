
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::blend::fillet_executive::api::fillet_edges;
    use crate::boolean::api_brep::boolean_union;
    use crate::geom::attribute::AttributeStore;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_primitives::{create_box, create_cylinder};
    use crate::topology::vertex;

    /// The codes of `e`'s mark (empty without one).
    fn codes(b: &Brep, e: EntityRef) -> Vec<i64> {
        FollowedBlendMark::on(b, e)
            .map(|(_, m)| m.codes.clone())
            .unwrap_or_default()
    }

    /// The edge of `b` whose two vertices satisfy `on`.
    fn edge_where(b: &Brep, on: impl Fn(Point3) -> bool) -> EdgeId {
        b.edges()
            .ids()
            .find(|&e| {
                let (s, t) = edge::start_end_vertices(b, e).unwrap();
                on(vertex::point(b, s.unwrap()).unwrap())
                    && on(vertex::point(b, t.unwrap()).unwrap())
            })
            .unwrap()
    }

    /// The face of `b` all of whose vertices satisfy `on`.
    fn face_where(b: &Brep, on: impl Fn(Point3) -> bool) -> FaceId {
        *b.face_list()
            .iter()
            .find(|&&f| {
                face_edges(b, f).unwrap().iter().all(|&e| {
                    let (s, t) = edge::start_end_vertices(b, e).unwrap();
                    [s, t]
                        .into_iter()
                        .flatten()
                        .all(|v| on(vertex::point(b, v).unwrap()))
                })
            })
            .unwrap()
    }

    /// Whether `f`'s surface is a plane.
    fn face_surface_is_plane(b: &Brep, f: FaceId) -> bool {
        crate::topology::face::p2::surface(b, f)
            .unwrap()
            .unwrap()
            .is_kind_of(Plane::TYPE)
            .unwrap()
    }

    /// A 60 x 40 x 20 block, its top front edge rounded r 2.
    fn block_with_top_front_round(k: &mut Kernel) -> Brep {
        let mut b = create_box(k, Point3::new(0.0, 0.0, 0.0), 60.0, 40.0, 20.0).unwrap();
        let e = edge_where(&b, |p| p.y.abs() < 1e-6 && (p.z - 20.0).abs() < 1e-6);
        fillet_edges(k, &mut b, &[e], 2.0, 1, 1, 1.0).unwrap();
        b
    }

    /// The 60 x 40 x 10 plate with the boss r 10, 10 high, at (30, 20), its foot rounded
    /// r 2 (the fork's rig case shell/3468).
    fn boss_with_foot_round(k: &mut Kernel) -> Brep {
        let plate = create_box(k, Point3::new(0.0, 0.0, 0.0), 60.0, 40.0, 10.0).unwrap();
        let boss = create_cylinder(k, Vec3::new(30.0, 20.0, 10.0), 10.0, 10.0).unwrap();
        let mut b = boolean_union(k, plate, boss).unwrap();
        let foot = b
            .edges()
            .ids()
            .find(|&e| {
                let v = edge::start_vertex(&b, e).unwrap().unwrap();
                edge::is_closed(&b, e).unwrap()
                    && (vertex::point(&b, v).unwrap().z - 10.0).abs() < 1e-9
            })
            .unwrap();
        fillet_edges(k, &mut b, &[foot], 2.0, 1, 1, 1.0).unwrap();
        b
    }

    /// solidcraft#33729 review: `cut_into`'s sector test only chooses between passing a feature
    /// and keeping it, so where the test fails the answer is main's (passed) and the move goes
    /// on; a cancel still goes up. On a block every edge of the top is convex, so its side is
    /// cut in by the real test, and one sector the test calls concave keeps the feature.
    #[test]
    fn a_failing_sector_test_passes_the_feature_as_main_did() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 20.0, 10.0).unwrap();
        let top = face_where(&b, |p| (p.z - 10.0).abs() < 1e-9);
        let side = face_where(&b, |p| (p.x - 20.0).abs() < 1e-9);
        let feature = [side];

        assert!(cut_into(&k, &mut b, top, &feature, convex_on_moved).unwrap());
        assert!(!cut_into(&k, &mut b, top, &feature, |_, _, _| Ok(false)).unwrap());

        let mut asked = 0;
        let failing = |_: &Kernel, _: &mut Brep, _: EdgeuseId| -> Result<bool> {
            asked += 1;
            Err(SolidError::null_pointer(
                "IsConvexRadialSector: edge use without radial",
            ))
        };
        assert!(cut_into(&k, &mut b, top, &feature, failing).unwrap());
        assert_eq!(asked, 1, "the shared edge is tested");

        let cancelled = |_: &Kernel, _: &mut Brep, _: EdgeuseId| -> Result<bool> {
            Err(SolidError::cancelled("is_convex_radial_sector"))
        };
        assert!(cut_into(&k, &mut b, top, &feature, cancelled)
            .unwrap_err()
            .is_cancelled());
    }

    fn draft_rim_fixture() -> (Kernel, Brep, FaceId, Surface) {
        use crate::boolean::api_brep::boolean_difference;
        use crate::kernel::UpstreamFixes;
        use crate::offset::draft::{draft_surface, Draft};
        use crate::query::api_queries::face_bounding_box;

        let mut k = Kernel::default();
        for name in UpstreamFixes::NAMES {
            *k.fixes.flag_mut(name).unwrap() = true;
        }
        let cylinder = create_cylinder(&mut k, Vec3::ZERO, 20.5, 36.0).unwrap();
        let cutter = create_box(&mut k, Point3::new(-30.0, 11.0, -5.0), 60.0, 20.0, 50.0).unwrap();
        let b = boolean_difference(&mut k, cylinder, cutter).unwrap();
        let face = *b
            .face_list()
            .iter()
            .find(|&&face| {
                let bounds = face_bounding_box(&k, &b, face, true).unwrap();
                (bounds.min().y - 11.0).abs() <= b.tolerance()
                    && (bounds.max().y - 11.0).abs() <= b.tolerance()
            })
            .unwrap();
        let draft = Draft::new(
            Vec3::new(0.0, 0.0, 36.0),
            Vec3::Z,
            Vec3::Z,
            std::f64::consts::PI / 9.0,
        )
        .unwrap();
        let surface = draft_surface(&k, &b, face, &draft).unwrap().unwrap();
        (k, b, face, surface)
    }

    #[test]
    fn draft_rim_classification_error_clears_previous_diagnostics() {
        let (mut k, mut b, _, surface) = draft_rim_fixture();
        let mut executive = OffsetFacesExecutive::new();
        let _ = executive.refuse(OffsetFacesRefusal::Unsupported, "previous refusal", None);
        executive.followed = 1;
        let stamps = b.write_stamps();
        assert!(executive
            .move_draft_onto(&mut k, &mut b, &[FaceId::from_index(999)], vec![surface])
            .is_err());
        assert_eq!(executive.refusal(), OffsetFacesRefusal::None);
        assert!(executive.reason().is_empty());
        assert_eq!(executive.followed_blends(), 0);
        assert_eq!(b.write_stamps(), stamps);
    }

    #[test]
    fn draft_rim_keeps_a_certified_definition_on_the_recut_face() {
        use crate::surface::procedural_blend::convert::{draft_rebuild, draft_to_record};

        let (mut k, mut b, face, surface) = draft_rim_fixture();
        let original = draft_to_record(&k, &surface).unwrap();
        OffsetFacesExecutive::new()
            .move_draft_onto(&mut k, &mut b, &[face], vec![surface])
            .unwrap();
        let mut records = b.face_list().iter().filter_map(|&f| {
            let s = crate::topology::face::p2::surface(&b, f).unwrap()?;
            s.procedural_blend()
                .map(|_| draft_to_record(&k, s).unwrap())
        });
        let actual = records
            .next()
            .expect("the recut face lost its Draft definition");
        assert!(records.next().is_none());
        assert_eq!(actual.source, original.source);
        assert_eq!(actual.outward, original.outward);
        assert_eq!(actual.angle, original.angle);
        assert_eq!(actual.neutral_origin, original.neutral_origin);
        assert_eq!(actual.neutral_normal, original.neutral_normal);
        assert_eq!(actual.pull, original.pull);
        let rebuilt = draft_rebuild(&k, &actual).unwrap();
        assert_eq!(draft_to_record(&k, &rebuilt).unwrap(), actual);
    }

    #[test]
    fn a_certified_draft_rim_restores_the_body_on_late_chord_refusal() {
        let (mut k, mut b, face, surface) = draft_rim_fixture();
        let SurfaceKind::Plane(plane) = surface.kind() else {
            panic!("the drafted flat must remain planar");
        };
        let point = plane.position().origin();
        let normal = plane.evaluate_normal();
        let mut trial = Brep::default();
        trial.restore(b.snapshot().unwrap());
        let mut plan = draft_rim(&k, &trial, face, point, normal).unwrap().unwrap();
        // Force only the final chord check to refuse: keep the certified slice plane, but
        // ask for a chord endpoint off the cap. The unwrapped edit must reach Slice, which
        // takes its input B-rep; an earlier gate would leave the trial's faces in place.
        plan.ends[0].z -= 1.0;
        assert!(!recut_drafted_flat(&mut k, &mut trial, face, point, plan, None).unwrap());
        assert!(trial.face_list().is_empty(), "refused before slicing");

        let mut plan = draft_rim(&k, &b, face, point, normal).unwrap().unwrap();
        plan.ends[0].z -= 1.0;
        let stamps = b.write_stamps();
        let refusal = apply_draft_rim(&mut k, &mut b, face, point, plan, None).unwrap_err();
        assert!(matches!(
            refusal.offset_failure(),
            Some(OffsetFailure::ReachUncertified { face: refused }) if *refused == face
        ));
        assert_eq!(
            b.write_stamps(),
            stamps,
            "late refusal changed the original body"
        );
    }

    #[test]
    fn merged_marks_keep_both_objects_codes() {
        let mut store = AttributeStore::new();
        let (a, c) = (ObjectKey(1), ObjectKey(2));
        let ha = store
            .insert(FollowedBlendMark::attribute(vec![1, 2]))
            .unwrap();
        store.add_attribute(a, ha).unwrap();
        let hc = store
            .insert(FollowedBlendMark::attribute(vec![2, 3]))
            .unwrap();
        store.add_attribute(c, hc).unwrap();
        store.merge(ha, a, c, a).unwrap();
        let h = store.find_attribute(a, ids::FOLLOWED_BLEND).unwrap();
        let m = store
            .get(h)
            .unwrap()
            .application_value::<FollowedBlendMark>()
            .unwrap();
        assert_eq!(m.codes, [1, 2, 3]);
    }

    #[test]
    fn marks_add_has_and_clear() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let f = EntityRef::Face(b.face_list()[0]);
        FollowedBlendMark::add(&mut b, Some(f), MARK_MOVED).unwrap();
        FollowedBlendMark::add(&mut b, Some(f), 64 + MARK_SHARP).unwrap();
        FollowedBlendMark::add(&mut b, Some(f), MARK_MOVED).unwrap();
        assert_eq!(codes(&b, f), [MARK_MOVED, 64 + MARK_SHARP]);
        assert!(FollowedBlendMark::has(&b, Some(f), MARK_MOVED));
        assert!(!FollowedBlendMark::has(&b, Some(f), MARK_BEFORE));
        FollowedBlendMark::add(&mut b, None, MARK_BEFORE).unwrap();
        FollowedBlendMark::clear(&mut b, f).unwrap();
        assert!(codes(&b, f).is_empty());
        FollowedBlendMark::add(&mut b, Some(f), MARK_TARGET).unwrap();
        FollowedBlendMark::remove_from_topology(&mut b).unwrap();
        assert!(codes(&b, f).is_empty());
    }

    #[test]
    fn the_boss_foot_round_follows_the_boss_wall() {
        let mut k = Kernel::default();
        let mut b = boss_with_foot_round(&mut k);
        // the wall: the curved face all of whose vertices are at radius 10 above z 11.9
        // (its seam's ends at the top rim and at the round's rail; the top disc is flat)
        let wall = *b
            .face_list()
            .iter()
            .find(|&&f| {
                let curved = !face_surface_is_plane(&b, f);
                curved
                    && face_edges(&b, f).unwrap().iter().all(|&e| {
                        let (s, t) = edge::start_end_vertices(&b, e).unwrap();
                        [s, t].into_iter().flatten().all(|v| {
                            let p = vertex::point(&b, v).unwrap();
                            (det::powi(p.x - 30.0, 2) + det::powi(p.y - 20.0, 2)).sqrt() > 9.99
                                && p.z > 11.9
                        })
                    })
            })
            .unwrap();
        let tol = b.tolerance();
        let mut ex = OffsetFacesExecutive::new();
        let blends = ex.collect(&mut k, &mut b, &[wall], tol).unwrap();
        assert_eq!(ex.followed_blends(), 1);
        assert_eq!(ex.refusal(), OffsetFacesRefusal::None);
        let rb = &blends[0];
        assert_eq!(rb.solver, FilletSolverType::ConstRadius);
        assert!((rb.size - 2.0).abs() < 1e-9, "radius {}", rb.size);
        let blend = rb.blend.unwrap();
        let mut supports: Vec<FaceId> = rb
            .rails
            .iter()
            .map(|r| face_across(&b, r.unwrap(), blend).unwrap().unwrap())
            .collect();
        supports.sort();
        assert!(supports.contains(&wall));
        assert_eq!(supports.len(), 2);
    }

    #[test]
    fn the_top_front_round_follows_the_top_and_keeps_what_it_stood_for() {
        let mut k = Kernel::default();
        let mut b = block_with_top_front_round(&mut k);
        let top = face_where(&b, |p| (p.z - 20.0).abs() < 1e-6);
        let tol = b.tolerance();
        let mut ex = OffsetFacesExecutive::new();
        let mut blends = ex.collect(&mut k, &mut b, &[top], tol).unwrap();
        assert_eq!(blends.len(), 1);
        assert_eq!(blends[0].solver, FilletSolverType::ConstRadius);
        assert!(
            (blends[0].size - 2.0).abs() < 1e-9,
            "radius {}",
            blends[0].size
        );

        // a history tag on the round (copied with it) and a temporary one (not kept)
        let blend = blends[0].blend.unwrap();
        b.add_attribute(
            EntityRef::Face(blend),
            Attribute::long(20001, 7, Behavior::Copy),
        )
        .unwrap();
        b.add_attribute(
            EntityRef::Face(blend),
            Attribute::new(20002, Behavior::Temp),
        )
        .unwrap();
        ex.keep_and_mark(&mut b, &mut blends).unwrap();
        let kept: Vec<u64> = blends[0]
            .face_attrs
            .iter()
            .map(Attribute::attribute_id)
            .collect();
        assert_eq!(kept, [20001]);
        // the faces it rolls on and its two end faces are marked
        let front = face_where(&b, |p| (p.y - 0.0).abs() < 1e-6);
        assert!(
            FollowedBlendMark::has(&b, Some(EntityRef::Face(top)), MARK_SUPPORT)
                || FollowedBlendMark::has(&b, Some(EntityRef::Face(top)), MARK_SUPPORT + 1)
        );
        assert!(
            FollowedBlendMark::has(&b, Some(EntityRef::Face(front)), MARK_SUPPORT)
                || FollowedBlendMark::has(&b, Some(EntityRef::Face(front)), MARK_SUPPORT + 1)
        );
        assert_eq!(blends[0].end_attrs.len(), 2);
        for x in [0.0, 60.0] {
            let end = face_where(&b, |p| (p.x - x).abs() < 1e-6);
            let c = codes(&b, EntityRef::Face(end));
            assert!(
                c.contains(&MARK_END) || c.contains(&(MARK_END + 1)),
                "{c:?}"
            );
        }

        // restored onto a face beside both supports that was not there before: the
        // round itself, every other face marked as there before
        for f in b.face_list().to_vec() {
            if f != blend {
                FollowedBlendMark::add(&mut b, Some(EntityRef::Face(f)), MARK_BEFORE).unwrap();
            }
        }
        b.clear_attributes(EntityRef::Face(blend)).unwrap();
        OffsetFacesExecutive::restore(&mut b, &blends).unwrap();
        let tag = b.find_attribute(EntityRef::Face(blend), 20001).unwrap();
        assert_eq!(tag.long_value(), Some(7));
    }

    #[test]
    fn a_face_without_tangent_neighbours_has_no_followed_blend() {
        let mut k = Kernel::default();
        let mut b = block_with_top_front_round(&mut k);
        let bottom = face_where(&b, |p| (p.z - 0.0).abs() < 1e-6);
        let tol = b.tolerance();
        let mut ex = OffsetFacesExecutive::new();
        assert!(ex
            .collect(&mut k, &mut b, &[bottom], tol)
            .unwrap()
            .is_empty());
        assert_eq!(ex.followed_blends(), 0);
    }

    /// The volume at the integration tolerance 1e-9.
    /// #9347: `lies_on_offset` is a proof over the whole shared box, not agreement at
    /// samples. The base is the parabola (-10, 0), (0, 10), (10, 0) extruded 20 along z,
    /// its offset by 1 the target, and `G` that offset's certified net within 1e-6: `G` lies
    /// on the target. `H` is `G` moved along y by f(u) = u (u - 1/2) (u - 1), a cubic in u
    /// alone, added to the net by its polar form at each control point's three knots a, b
    /// and c (their product, less half the sum of their products in pairs, plus a sixth of
    /// their sum), so `H` is `G` moved by (0, f(u), 0) exactly. f vanishes at u = 0, 1/2 and 1, the parameters of the nine points of a
    /// 3 x 3 grid over the domain, so `H` meets the target there as `G` does; between them
    /// it is up to |f| = 0.048 away (at u = 1/2 -+ sqrt(3) / 6), and is not on the target.
    #[test]
    fn a_net_that_meets_an_offset_at_nine_points_only_is_not_on_it() {
        use crate::nurbs::b_spline_surface::p1::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::offset::construction::sheets::certified_offset;
        use crate::surface::offset_definition::certified_sheet_surface;
        use crate::surface::offset_surface::SS_UNKNOWN;
        let k = Kernel::default();
        let (d, tol) = (1.0, 1e-6);
        let net = [(-10.0, 0.0), (0.0, 10.0), (10.0, 0.0)]
            .iter()
            .map(|&(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 20.0, NOW)])
            .collect();
        let base = Nurb::new(
            net,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let base_surface = || Surface::from(BSplineSurface::from_nurb(base.clone(), false));
        let target = OffsetSurface::new(&k, d, base_surface(), true, SS_UNKNOWN).unwrap();
        let made = certified_offset(&k, &base, d, tol).unwrap();
        let sheet = |g: Nurb| certified_sheet_surface(g, base_surface(), d, made.bound).unwrap();
        let g = sheet(made.surface.clone());
        assert!(lies_on_offset(&k, &g, &target, tol).unwrap());

        let mut moved = made.surface.clone();
        let knots = moved.u_knots().to_vec();
        let (rows, columns, _, _) = moved.array_sizes();
        for i in 0..rows {
            let (a, b, c) = (knots[i + 1], knots[i + 2], knots[i + 3]);
            let polar = a * b * c - 0.5 * (a * b + b * c + c * a) + (a + b + c) / 6.0;
            for j in 0..columns {
                moved.cpt_mut(i, j).unwrap().y += polar;
            }
        }
        let h = sheet(moved);
        let target = Surface::from(target);
        let mut farthest: f64 = 0.0;
        for i in 0..=12u32 {
            for j in 0..3u32 {
                let uv = crate::math::Point2::new(f64::from(i) / 12.0, f64::from(j) / 2.0);
                let apart = h
                    .evaluate_point(&k, uv)
                    .unwrap()
                    .distance(target.evaluate_point(&k, uv).unwrap());
                if i % 6 == 0 {
                    assert!(apart <= tol, "{uv:?}: {apart}");
                }
                farthest = farthest.max(apart);
            }
        }
        assert!(farthest > 0.04, "{farthest}");
        let SurfaceKind::OffsetSurface(offset) = target.kind() else {
            panic!("the target is an offset surface");
        };
        assert!(!lies_on_offset(&k, &h, offset, tol).unwrap());
    }

    /// #28775 (review): a turned net is rational (its circles' weights), and lies on its
    /// target as a polynomial net does: the certificate takes its weights. The base is a
    /// quarter of the circle of radius 10 about the z axis, extruded 20 along it; its offset by
    /// 1 is built as a turn (`circle_joints`) and lies on the target. The same net moved 0.01
    /// along z does not.
    #[test]
    fn a_turned_net_lies_on_its_offset() {
        use crate::nurbs::b_spline_surface::p1::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::offset::construction::sheets::certified_offset;
        use crate::surface::offset_definition::certified_sheet_surface;
        use crate::surface::offset_surface::SS_UNKNOWN;
        let k = Kernel::default();
        let (d, tol) = (1.0, 1e-6);
        let c = core::f64::consts::FRAC_1_SQRT_2;
        let net = [(10.0, 0.0, 1.0), (10.0, 10.0, c), (0.0, 10.0, 1.0)]
            .iter()
            .map(|&(x, y, w)| {
                [0.0, 20.0]
                    .iter()
                    .map(|&z| CPoint::new(x * w, y * w, z * w, w))
                    .collect()
            })
            .collect();
        let base = Nurb::new(
            net,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .unwrap();
        let base_surface = || Surface::from(BSplineSurface::from_nurb(base.clone(), false));
        let target = OffsetSurface::new(&k, d, base_surface(), true, SS_UNKNOWN).unwrap();
        let made = certified_offset(&k, &base, d, tol).unwrap();
        assert!(made.circle_joints && made.surface.is_rational());
        let sheet = |g: Nurb| certified_sheet_surface(g, base_surface(), d, made.bound).unwrap();
        assert!(lies_on_offset(&k, &sheet(made.surface.clone()), &target, tol).unwrap());
        let mut moved = made.surface.clone();
        let (rows, columns, _, _) = moved.array_sizes();
        for i in 0..rows {
            for j in 0..columns {
                let cp = moved.cpt_mut(i, j).unwrap();
                cp.z += 0.01 * cp.w;
            }
        }
        assert!(!lies_on_offset(&k, &sheet(moved), &target, tol).unwrap());
    }

    fn volume(k: &Kernel, b: &mut Brep) -> f64 {
        let store = AttributeStore::default();
        let attrs = crate::mass::integrator::properties::PropertyAttributes {
            store: &store,
            key_of: &|_| ObjectKey(0),
        };
        crate::mass::integrator::properties::brep_volume(k, b, 1e-9, &attrs).unwrap()
    }

    #[test]
    fn moved_top_and_a_round_put_back_on_its_sharp_edge() {
        // The state after step 3 on the block's top front round: the sharp block, its
        // top front edge marked as the round's sharp edge, the top and front as the faces
        // it rolls on, the top to move.
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 60.0, 40.0, 20.0).unwrap();
        let top = face_where(&b, |p| (p.z - 20.0).abs() < 1e-6);
        let front = face_where(&b, |p| (p.y - 0.0).abs() < 1e-6);
        let sharp = edge_where(&b, |p| p.y.abs() < 1e-6 && (p.z - 20.0).abs() < 1e-6);
        FollowedBlendMark::add(&mut b, Some(EntityRef::Face(top)), MARK_MOVED).unwrap();
        FollowedBlendMark::add(&mut b, Some(EntityRef::Face(top)), MARK_SUPPORT).unwrap();
        FollowedBlendMark::add(&mut b, Some(EntityRef::Face(front)), MARK_SUPPORT + 1).unwrap();
        FollowedBlendMark::add(&mut b, Some(EntityRef::Edge(sharp)), MARK_SHARP).unwrap();
        let blends = [Followed {
            blend: None,
            rails: [None, None],
            rail_pieces: Vec::new(),
            solver: FilletSolverType::ConstRadius,
            size: 2.0,
            face_attrs: vec![Attribute::long(20001, 7, Behavior::Copy)],
            rail_attrs: [Vec::new(), Vec::new()],
            seam_attrs: Vec::new(),
            end_attrs: Vec::new(),
            end_across: Vec::new(),
            taken_off: true,
            corner_on: None,
        }];
        let tol = b.tolerance();
        let mut ex = OffsetFacesExecutive::new();
        ex.move_faces(&mut k, &mut b, 1.0, tol).unwrap();
        ex.reblend(&mut k, &mut b, &blends).unwrap();
        OffsetFacesExecutive::restore(&mut b, &blends).unwrap();
        FollowedBlendMark::remove_from_topology(&mut b).unwrap();

        // the block 21 high, its top front edge rounded r 2
        assert_eq!(b.face_list().len(), 7);
        let want = 60.0 * 40.0 * 21.0 - 60.0 * 4.0 * (1.0 - crate::math::PI / 4.0);
        let got = volume(&k, &mut b);
        assert!(
            (got - want).abs() <= 1e-9 * want,
            "volume {got}, expected {want}"
        );
        // the new round stands for the old one
        let round = *b
            .face_list()
            .iter()
            .find(|&&f| !face_surface_is_plane(&b, f))
            .unwrap();
        let tag = b.find_attribute(EntityRef::Face(round), 20001).unwrap();
        assert_eq!(tag.long_value(), Some(7));
        assert!(b
            .attributed_entities()
            .iter()
            .all(|&e| FollowedBlendMark::on(&b, e).is_none()));
    }

    #[test]
    fn a_blend_whose_edge_is_gone_no_longer_fits() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let blends = [Followed {
            blend: None,
            rails: [None, None],
            rail_pieces: Vec::new(),
            solver: FilletSolverType::ConstRadius,
            size: 1.0,
            face_attrs: Vec::new(),
            rail_attrs: [Vec::new(), Vec::new()],
            seam_attrs: Vec::new(),
            end_attrs: Vec::new(),
            end_across: Vec::new(),
            taken_off: true,
            corner_on: None,
        }];
        let mut ex = OffsetFacesExecutive::new();
        let e = ex.reblend(&mut k, &mut b, &blends).unwrap_err();
        assert_eq!(ex.refusal(), OffsetFacesRefusal::NoRoom);
        assert!(ex.reason().contains("no longer fits"), "{}", ex.reason());
        // the refusal is the error too, with the fork's `SM_ERR`
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::FacesMoveRefused {
                refusal: OffsetFacesRefusal::NoRoom
            })
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported);
        // decided from the marks themselves, not from an error the move caught
        assert!(e.cause().is_none());
    }

    /// A face move given no face, or a zero distance, is the caller's argument, with the
    /// fork's `SM_ERR_INVALID_INPUT`.
    #[test]
    fn a_move_of_no_face_or_by_nothing_is_invalid_input() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let top = face_where(&b, |p| (p.z - 10.0).abs() < 1e-6);
        for (faces, distance) in [(&[][..], 1.0), (&[top][..], 0.0)] {
            let mut ex = OffsetFacesExecutive::new();
            let e = ex
                .offset_faces(&mut k, &mut b, faces, distance)
                .unwrap_err();
            assert_eq!(
                e.offset_failure(),
                Some(&OffsetFailure::FaceMoveEmpty {
                    faces: faces.len(),
                    distance
                })
            );
            assert_eq!(e.upstream_status(), Some(SM_ERR_INVALID_INPUT));
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
            assert_eq!(ex.refusal(), OffsetFacesRefusal::None);
        }
    }

    /// A followed blend handed in without its blend face (one taken off, though not marked
    /// so) is the caller's list, not one `collect` made, with the fork's `SM_ERR_NULL_POINTER`.
    #[test]
    fn a_followed_blend_without_its_face_is_invalid_input() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let mut blends = [Followed {
            blend: None,
            rails: [None, None],
            rail_pieces: Vec::new(),
            solver: FilletSolverType::ConstRadius,
            size: 1.0,
            face_attrs: Vec::new(),
            rail_attrs: [Vec::new(), Vec::new()],
            seam_attrs: Vec::new(),
            end_attrs: Vec::new(),
            end_across: Vec::new(),
            taken_off: false,
            corner_on: None,
        }];
        let e = OffsetFacesExecutive::new()
            .keep_and_mark(&mut b, &mut blends)
            .unwrap_err();
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::FollowedBlendIncomplete)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        let e = OffsetFacesExecutive::new()
            .take_off(&mut k, &mut b, &mut blends)
            .unwrap_err();
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::FollowedBlendIncomplete)
        );
    }

    /// Blends put back whose bands overlap are refused as no room. The four vertical edges
    /// of a 14 x 6 x 10 post, blended again at r 3.5: each round's band on a 6 mm end face
    /// runs from its edge to its rail, r in from it, so past r = 3 (half the face) the two
    /// bands on each end face overlap (tangency-labs/solidcore#1073), and the bands' check
    /// (WR-542) refuses them before the post is edited. (Before that check ran by default,
    /// the default kernel built an open body here, refused after the stitch as not put
    /// back, WR-212.)
    #[test]
    fn a_put_back_whose_bands_overlap_is_refused() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 14.0, 6.0, 10.0).unwrap();
        // each vertical edge between an end face (support 0) and a side face (support 1)
        let ends = [0.0, 14.0].map(|x| face_where(&b, |p| (p.x - x).abs() < 1e-6));
        let sides = [0.0, 6.0].map(|y| face_where(&b, |p| (p.y - y).abs() < 1e-6));
        for (faces, code) in [(ends, MARK_SUPPORT), (sides, MARK_SUPPORT + 1)] {
            for f in faces {
                FollowedBlendMark::add(&mut b, Some(EntityRef::Face(f)), code).unwrap();
            }
        }
        for (x, y) in [(0.0, 0.0), (14.0, 0.0), (14.0, 6.0), (0.0, 6.0)] {
            let e = edge_where(&b, |p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6);
            FollowedBlendMark::add(&mut b, Some(EntityRef::Edge(e)), MARK_SHARP).unwrap();
        }
        let blends = [Followed {
            blend: None,
            rails: [None, None],
            rail_pieces: Vec::new(),
            solver: FilletSolverType::ConstRadius,
            size: 3.5,
            face_attrs: Vec::new(),
            rail_attrs: [Vec::new(), Vec::new()],
            seam_attrs: Vec::new(),
            end_attrs: Vec::new(),
            end_across: Vec::new(),
            taken_off: true,
            corner_on: None,
        }];
        let mut ex = OffsetFacesExecutive::new();
        let result = ex.reblend(&mut k, &mut b, &blends);
        assert!(
            result.is_err(),
            "put back: {} faces, closed {:?}",
            b.face_list().len(),
            crate::topology::brep::p2::is_closed_manifold(&b)
        );
        assert_eq!(ex.refusal(), OffsetFacesRefusal::NoRoom);
        assert!(ex.reason().contains("no longer fits"), "{}", ex.reason());
        assert!(ex.reason().contains("inside the band"), "{}", ex.reason());
        assert_eq!(b.face_list().len(), 6);
        assert!(crate::topology::brep::p2::is_closed_manifold(&b).unwrap());
    }

    #[test]
    fn a_move_onto_the_offset_surface_lies_on_it() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let top = face_where(&b, |p| (p.z - 10.0).abs() < 1e-6);
        FollowedBlendMark::add(&mut b, Some(EntityRef::Face(top)), MARK_MOVED).unwrap();
        let tol = b.tolerance();
        let mut ex = OffsetFacesExecutive::new();
        ex.move_faces(&mut k, &mut b, -2.0, tol).unwrap();
        let got = volume(&k, &mut b);
        assert!((got - 800.0).abs() <= 1e-9 * 800.0, "volume {got}");
    }

    /// A 20 x 10 x 8 box whose top lies on the spline form of its plane: of the plane's own
    /// degree and one patch, or bicubic with a break inside each way (`refined`), and with the
    /// corner at its last parameters raised by `raised`.
    fn box_with_spline_top(k: &mut Kernel, refined: bool, raised: f64) -> (Brep, FaceId) {
        use crate::nurbs::srf_basic::Direction;
        use crate::nurbs::srf_tool::p1::insert_knots;
        use crate::nurbs::srf_tool::p2::elevate_degree;
        let mut b = create_box(k, Point3::new(0.0, 0.0, 0.0), 20.0, 10.0, 8.0).unwrap();
        let top = face_where(&b, |p| (p.z - 8.0).abs() < 1e-6);
        let plane = crate::topology::face::p2::surface(&b, top)
            .unwrap()
            .unwrap()
            .clone();
        let form = as_b_spline(k, &plane).unwrap().unwrap().into_owned();
        let mut net = form.gw_nurb().unwrap().clone();
        let (last_u, last_v, _, _) = net.array_sizes();
        net.cpt_mut(last_u, last_v).unwrap().z += raised;
        if refined {
            for along in [Direction::U, Direction::V] {
                net = elevate_degree(&net, 2, along).unwrap();
                let knots = match along {
                    Direction::U => net.u_knots(),
                    _ => net.v_knots(),
                };
                let (lo, hi) = (knots[0], knots[knots.len() - 1]);
                net = insert_knots(&net, &[lo + 0.375 * (hi - lo)], along).unwrap();
            }
        }
        let mut spline = Surface::from(
            crate::nurbs::b_spline_surface::p1::BSplineSurface::from_nurb(net, false),
        );
        spline.set_owner(plane.owner());
        b.face_mut(top).unwrap().surface = Some(spline);
        assert!(!face_surface_is_plane(&b, top));
        (b, top)
    }

    /// The top of a 20 x 10 x 8 box on a spline that is flat, or flat within the tolerance (a
    /// corner 1e-7 up), moves as a plane top does: 2 out gives 20 * 10 * 10 = 2000, 2 in
    /// 20 * 10 * 6 = 1200. Raised, the top is nowhere more than 1e-7 off that plane, so the
    /// volume is within 200 * 1e-7 = 2e-5. Before, all were refused as "moved no face onto its
    /// new surface" (tangency-labs/solidcraft#37916): the moved face is a plane, its target the
    /// offset of a spline.
    #[test]
    fn a_flat_face_on_a_spline_moves_as_a_plane_does() {
        for (refined, raised) in [(false, 0.0), (true, 0.0), (false, 1e-7), (true, 1e-7)] {
            for (d, want) in [(2.0, 2000.0), (-2.0, 1200.0)] {
                let mut k = Kernel::default();
                let (mut b, top) = box_with_spline_top(&mut k, refined, raised);
                let mut ex = OffsetFacesExecutive::new();
                ex.offset_faces(&mut k, &mut b, &[top], d)
                    .unwrap_or_else(|e| panic!("{refined} {raised:e} by {d}: {e}"));
                let got = volume(&k, &mut b);
                let within = 200.0 * raised + 1e-9 * want;
                assert!(
                    (got - want).abs() <= within,
                    "{refined} {raised:e} by {d}: volume {got}"
                );
            }
        }
    }

    /// A plane is on the offset of a flat spline only at its height: the top of the box moved
    /// out 2 stands at 10, and a plane 1e-4 above that is not on the target, nor is one turned
    /// about the target's middle, which meets it there.
    #[test]
    fn a_plane_off_the_offset_of_a_flat_spline_is_not_on_it() {
        use crate::surface::offset_surface::SS_UNKNOWN;
        let mut k = Kernel::default();
        let (b, top) = box_with_spline_top(&mut k, true, 0.0);
        let base = crate::topology::face::p2::surface(&b, top)
            .unwrap()
            .unwrap()
            .clone();
        let target = OffsetSurface::new(&k, 2.0, base, true, SS_UNKNOWN).unwrap();
        // the target's plane, its far corner `tilt` up and its near one `tilt` down, all `lift` up
        let at = |lift: f64, tilt: f64| {
            let domain = target
                .base_surface()
                .natural_uv_domain_with_nurb(&k)
                .unwrap();
            let corner = |u: f64, v: f64| {
                target
                    .base_surface()
                    .evaluate_point(&k, domain.evaluate(u, v))
                    .unwrap()
            };
            let up = Vec3::new(0.0, 0.0, 1.0);
            let o = corner(0.0, 0.0) + up * (2.0 + lift - tilt);
            let x = corner(1.0, 0.0) + up * (2.0 + lift + tilt) - o;
            let y = corner(0.0, 1.0) - corner(0.0, 0.0);
            let size = domain.size();
            let scale = crate::geom::vector2d::Vec2::new(x.length() / size.x, y.length() / size.y);
            let (x, y) = (x.unitize().unwrap(), y.unitize().unwrap());
            let origin = o - x * (domain.min().x * scale.x) - y * (domain.min().y * scale.y);
            Surface::from(Plane::new(origin, x, y, scale, &domain))
        };
        assert!(lies_on_offset(&k, &at(0.0, 0.0), &target, 1e-5).unwrap());
        assert!(!lies_on_offset(&k, &at(1e-4, 0.0), &target, 1e-5).unwrap());
        assert!(!lies_on_offset(&k, &at(0.0, 1e-4), &target, 1e-5).unwrap());
    }

    /// Two adjacent walls of a 10 mm box moved out 1 each grow into each other: each lies
    /// on its new plane past the extent of the wall it was offset from. They give the
    /// 11 x 11 x 10 box (tangency-labs/solidcraft#14412).
    #[test]
    fn adjacent_walls_moved_out_grow_onto_their_planes() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let x = face_where(&b, |p| (p.x - 10.0).abs() < 1e-6);
        let y = face_where(&b, |p| (p.y - 10.0).abs() < 1e-6);
        let mut ex = OffsetFacesExecutive::new();
        ex.offset_faces(&mut k, &mut b, &[x, y], 1.0).unwrap();
        let got = volume(&k, &mut b);
        assert!((got - 1210.0).abs() <= 1e-9 * 1210.0, "volume {got}");
    }

    /// Offset Face rebuilds every edge of the body, each new vertex taking the tolerance of
    /// the original vertex it stands for, not the larger of its edge's two ends: a corner
    /// of a 10 mm box given 1e-3 leaves the corners along its edges under 1e-3 when the
    /// bottom is moved down 1, twice (tangency-labs/solidcraft#17624: each offset spread a
    /// loose tolerance one edge further, until it reached past a short edge and the merge
    /// joined that edge's ends).
    #[test]
    fn a_rebuilt_vertex_keeps_its_own_tolerance() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let at = |b: &Brep, x: f64, y: f64, z: f64| {
            b.vertices()
                .ids()
                .find(|&v| {
                    let p = vertex::point(b, v).unwrap();
                    (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6 && (p.z - z).abs() < 1e-6
                })
                .unwrap()
        };
        let loose = at(&b, 10.0, 10.0, 10.0);
        vertex::set_tolerance(&mut b, loose, 1e-3, true, true).unwrap();
        assert!(vertex::tolerance(&b, at(&b, 0.0, 10.0, 10.0)).unwrap() < 1e-3);
        for step in 1..=2 {
            let level = -f64::from(step - 1);
            let bottom = face_where(&b, |p| (p.z - level).abs() < 1e-6);
            let mut ex = OffsetFacesExecutive::new();
            ex.offset_faces(&mut k, &mut b, &[bottom], 1.0).unwrap();
            let want = 1000.0 + 100.0 * f64::from(step);
            let got = volume(&k, &mut b);
            assert!((got - want).abs() <= 1e-9 * want, "volume {got}");
            for (x, y) in [(0.0, 10.0), (10.0, 0.0)] {
                let v = at(&b, x, y, 10.0);
                let t = vertex::tolerance(&b, v).unwrap();
                assert!(t < 1e-3, "after {step}: {t:e}");
            }
            assert!(vertex::tolerance(&b, at(&b, 10.0, 10.0, 10.0)).unwrap() >= 1e-3);
        }
    }

    /// A face lies on a plane however far it reaches past the extent the plane was made
    /// over: a cap grown along its cone, here the top of a 10 mm box against the plane of
    /// a 1 mm box's top at the same height.
    #[test]
    fn a_face_past_its_target_planes_extent_lies_on_it() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let small = create_box(&mut k, Point3::new(0.0, 0.0, 9.0), 1.0, 1.0, 1.0).unwrap();
        let top = face_where(&b, |p| (p.z - 10.0).abs() < 1e-6);
        let small_top = face_where(&small, |p| (p.z - 10.0).abs() < 1e-6);
        let plane = crate::topology::face::p2::surface(&small, small_top)
            .unwrap()
            .unwrap()
            .clone();
        assert!(on_target(&k, &b, top, std::slice::from_ref(&plane), 1e-6).unwrap());
        let bottom = face_where(&b, |p| p.z.abs() < 1e-6);
        assert!(!on_target(&k, &b, bottom, &[plane], 1e-6).unwrap());
    }

    /// A 42 x 44 x 56 block, its vertical edges rounded r 12 and its top rim rounded
    /// `rim` (tangency-labs/solidcore#3755).
    fn block_with_rim(k: &mut Kernel, rim: f64) -> Brep {
        let mut b = create_box(k, Point3::new(-21.0, -22.0, 0.0), 42.0, 44.0, 56.0).unwrap();
        let vertical: Vec<EdgeId> = [(-21.0, -22.0), (21.0, -22.0), (21.0, 22.0), (-21.0, 22.0)]
            .into_iter()
            .map(|(x, y)| edge_where(&b, |p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6))
            .collect();
        fillet_edges(k, &mut b, &vertical, 12.0, 1, 1, 1.0).unwrap();
        let rim_edges: Vec<EdgeId> = b
            .edges()
            .ids()
            .filter(|&e| {
                let (s, t) = edge::start_end_vertices(&b, e).unwrap();
                [s, t]
                    .into_iter()
                    .flatten()
                    .all(|v| (vertex::point(&b, v).unwrap().z - 56.0).abs() < 1e-6)
            })
            .collect();
        assert_eq!(rim_edges.len(), 8);
        fillet_edges(k, &mut b, &rim_edges, rim, 1, 1, 1.0).unwrap();
        b
    }

    /// A rim rounded 2 over vertical rounds 5 (the #35366 box, 40 x 30 x 20): where the rim
    /// runs over a vertical round it turns the corner, a constant round of radius 2 whose
    /// rails are the edges it shares with the rim's straight rounds. Read across any of its
    /// edges, as a moved face's edge reaches it, no face is taken for a variable round: the
    /// reading forced along the other direction (its end arcs as rails, a radius law) is not
    /// a round that follows (reported on #33597; Draft refused such a body naming a variable
    /// round).
    #[test]
    fn a_rim_torus_over_a_larger_vertical_round_is_never_read_as_a_variable_round() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(-20.0, -15.0, -10.0), 40.0, 30.0, 20.0).unwrap();
        let vertical: Vec<EdgeId> = [(-20.0, -15.0), (20.0, -15.0), (20.0, 15.0), (-20.0, 15.0)]
            .into_iter()
            .map(|(x, y)| edge_where(&b, |p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6))
            .collect();
        fillet_edges(&mut k, &mut b, &vertical, 5.0, 1, 1, 1.0).unwrap();
        let rim: Vec<EdgeId> = b
            .edges()
            .ids()
            .filter(|&e| {
                let (s, t) = edge::start_end_vertices(&b, e).unwrap();
                [s, t]
                    .into_iter()
                    .flatten()
                    .all(|v| (vertex::point(&b, v).unwrap().z - 10.0).abs() < 1e-6)
            })
            .collect();
        assert_eq!(rim.len(), 8);
        fillet_edges(&mut k, &mut b, &rim, 2.0, 1, 1, 1.0).unwrap();
        // every round of this body is constant (the planes and the rounds of 5 and of 2,
        // straight or turning a corner), so no face may read as a variable one
        let faces = b.face_list().to_vec();
        let options = IdentifyFilletOptions {
            tol_3d: 1e-6,
            tangency_tol_deg: TANGENCY_TOL_DEG,
            require_tangent: true,
            require_manifold: true,
            want_min_max_radii: false,
        };
        for &f in &faces {
            for e in face_edges(&b, f).unwrap() {
                let id = identify_along(&k, &mut b, f, e, &options).unwrap();
                assert!(
                    !(id.is_fillet && id.solver_type == 2),
                    "face {f:?} across {e:?}: read as a variable round: {id:?}"
                );
            }
        }
    }

    /// tangency-labs/solidcore#3755: the top of a block whose vertical rounds and top rim
    /// are rounded alike (ball corners), or nearly alike, moves up by 22 and the rim and
    /// the corners follow it. Only the prism part grows: V = V0 + 22 A, A the rounded
    /// rectangle's area 42 * 44 - (4 - pi) * 12^2.
    #[test]
    fn a_rim_with_ball_corners_follows_the_moved_top() {
        let area = 42.0 * 44.0 - (4.0 - crate::math::PI) * 144.0;
        for rim in [12.0, 11.9] {
            // (every upstream fix on, as SolidCraft runs the kernel)
            let mut k = Kernel::default();
            for name in crate::kernel::UpstreamFixes::NAMES {
                *k.fixes.flag_mut(name).unwrap() = true;
            }
            let mut b = block_with_rim(&mut k, rim);
            let faces = b.face_list().len();
            let v0 = volume(&k, &mut b);
            let top = face_where(&b, |p| (p.z - 56.0).abs() < 1e-6);
            let mut ex = OffsetFacesExecutive::new();
            let r = ex.offset_faces(&mut k, &mut b, &[top], 22.0);
            assert!(
                r.is_ok(),
                "rim {rim}: {r:?}, {:?}: {}",
                ex.refusal(),
                ex.reason
            );
            assert_eq!(b.face_list().len(), faces, "rim {rim}");
            let want = v0 + 22.0 * area;
            let got = volume(&k, &mut b);
            assert!(
                (got - want).abs() <= 1e-9 * want,
                "rim {rim}: volume {got}, expected {want}"
            );
        }
    }

    /// #34110: `lies_on_extension` recognises a surface of revolution whose generator was
    /// extended past both ends of the target surface (preserving the target's parameterisation
    /// over their shared rectangle), and rejects a surface shifted away by `0.25`.
    #[test]
    fn lies_on_extension_recognises_extended_revolved_surface_and_rejects_shifted() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::surface::extend::Continuity;
        use crate::surface::side::BoxSide;
        use crate::surface::surf_of_revolution::SurfOfRevolution;

        let k = Kernel::default();
        let make_rev = |shift: f64| -> Surface {
            let cpts = vec![
                CPoint::new(2.0 + shift, 0.0, 0.0, NOW),
                CPoint::new(4.0 + shift, 2.0, 0.0, NOW),
                CPoint::new(2.0 + shift, 4.0, 0.0, NOW),
            ];
            let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            let nurb = crate::nurbs::crv_basic::Curve::new(cpts, 2, knots).unwrap();
            let gen = Curve::from(BSplineCurve::from_nurb(nurb, 3, false));
            Surface::from(
                SurfOfRevolution::create_canonical(
                    &k,
                    gen,
                    Point3::new(0.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                    false,
                )
                .unwrap(),
            )
        };
        let target = make_rev(0.0);
        let extended = target
            .extended_sides(
                &k,
                &[BoxSide::VMin, BoxSide::VMax],
                Continuity::Natural,
                0.5,
            )
            .unwrap()
            .surface;
        let shifted = make_rev(0.25);

        assert!(lies_on_extension(&k, &extended, &target, 1e-6).unwrap());
        assert!(!lies_on_extension(&k, &shifted, &target, 1e-6).unwrap());
    }

    /// Regression for exact knot union and outward-rounded acceptance bounds in
    /// `lies_on_extension`:
    /// 1. Two quadratic surfaces with identical control polygons but distinct interior knots
    ///    `0.5` vs `0.500000005` differ by ~0.01118 and must not be merged by knot snapping.
    /// 2. Two rational surfaces with homogeneous x/weight pairs `(1, 3)` vs
    ///    `(2.333333333333333, 7)` differ by ~4.23e-17 even though nearest-rounded division is
    ///    equal, so `tol = 0.0` must reject them.
    #[test]
    fn lies_on_extension_preserves_nearby_knots_and_bounds_rational_rounding() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();

        // 1. Nearby distinct knots `0.5` vs `0.500000005` with large control polygon.
        let make_quad = |mid_knot: f64| -> Surface {
            let pts = [(0.0, 0.0), (1e6, 2e6), (2e6, 0.0), (3e6, 1e6)];
            let cpts: Vec<Vec<CPoint>> = pts
                .into_iter()
                .map(|(x, y)| vec![CPoint::new(x, y, 0.0, NOW), CPoint::new(x, y, 1.0, NOW)])
                .collect();
            let u_knots = vec![0.0, 0.0, 0.0, mid_knot, 1.0, 1.0, 1.0];
            let v_knots = vec![0.0, 0.0, 1.0, 1.0];
            let nurb = NurbSurface::new(cpts, 2, 1, u_knots, v_knots).unwrap();
            Surface::from(BSplineSurface::from_nurb(nurb, false))
        };
        let s_a = make_quad(0.5);
        let s_b = make_quad(0.500_000_005);
        assert!(
            !lies_on_extension(&k, &s_a, &s_b, 1e-6).unwrap(),
            "distinct nearby knots 0.5 vs 0.500000005 must not be snapped together"
        );

        // 2. Homogeneous rounding probe at `tol = 0.0`: `(1, 3)` vs `(2.333333333333333, 7)`.
        let make_rat = |x: f64, w: f64| -> Surface {
            let row0 = vec![CPoint::new(x, 0.0, 0.0, w), CPoint::new(x + w, 0.0, 0.0, w)];
            let row1 = vec![CPoint::new(x, w, 0.0, w), CPoint::new(x + w, w, 0.0, w)];
            let knots = vec![0.0, 0.0, 1.0, 1.0];
            let nurb = NurbSurface::new(vec![row0, row1], 1, 1, knots.clone(), knots).unwrap();
            Surface::from(BSplineSurface::from_nurb(nurb, false))
        };
        let r_a = make_rat(1.0, 3.0);
        let r_b = make_rat(2.333_333_333_333_333, 7.0);
        assert!(
            !lies_on_extension(&k, &r_a, &r_b, 0.0).unwrap(),
            "rational rounding error must be enclosed at tol = 0.0"
        );
        // Exact bit-identical non-rational surface still passes at `tol = 0.0`.
        assert!(lies_on_extension(&k, &s_a, &s_a, 0.0).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
