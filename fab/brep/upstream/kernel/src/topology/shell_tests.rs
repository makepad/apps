
    use super::*;
    use crate::topology::Faceuse;

    /// A ray of `is_inner_shell_of` decides nothing when a crossing past its start is a
    /// limit root. Its start is the first solution where it is kept (a face use shell's
    /// face); where it was removed (a wire or vertex shell's wire edge or shell vertex), the
    /// first solution is already a crossing. A limit root at the start, or crossings that
    /// are no limit root (whatever their contact), leave the ray to decide as upstream does.
    #[test]
    fn a_limit_root_past_the_start_stops_the_ray() {
        use crate::geom::solution_array::{Contact, Solution};
        let sols =
            |roots: &[(bool, Contact)]| -> Vec<Solution<crate::topology::brep_cache::CacheObject>> {
                roots
                    .iter()
                    .map(|&(limit_root, contact)| Solution {
                        contact,
                        limit_root,
                        ..Solution::default()
                    })
                    .collect()
            };
        let (limit, plain) = (true, false);
        let kept = true;
        assert!(!limit_crossing(
            &sols(&[
                (limit, Contact::Undecided),
                (plain, Contact::Undecided),
                (plain, Contact::Crossing),
            ]),
            kept
        ));
        assert!(!limit_crossing(&sols(&[(limit, Contact::Undecided)]), kept));
        assert!(!limit_crossing(&sols(&[]), kept));
        assert!(!limit_crossing(&sols(&[]), !kept));
        assert!(limit_crossing(
            &sols(&[(plain, Contact::Crossing), (limit, Contact::Undecided)]),
            kept
        ));
        assert!(limit_crossing(
            &sols(&[(limit, Contact::Undecided), (limit, Contact::Undecided)]),
            kept
        ));
        // the start removed: the first solution is a crossing, and counts
        assert!(limit_crossing(&sols(&[(limit, Contact::Undecided)]), !kept));
        assert!(limit_crossing(
            &sols(&[(limit, Contact::Undecided), (plain, Contact::Crossing)]),
            !kept
        ));
        assert!(!limit_crossing(
            &sols(&[(plain, Contact::Crossing), (plain, Contact::Undecided)]),
            !kept
        ));
    }

    #[test]
    fn region_order_rotates_the_circular_head_without_moving_other_links() {
        let mut brep = Brep::new();
        let ids = [
            ShellType::Wire,
            ShellType::Unknown,
            ShellType::Faceuse,
            ShellType::Vertex,
        ]
        .into_iter()
        .map(|shell_type| {
            brep.add_shell_record(Shell {
                shell_type,
                ..Shell::default()
            })
            .unwrap()
        })
        .collect::<Vec<_>>();
        let region = brep
            .add_region_record(Region {
                shells: ids.clone(),
                ..Region::default()
            })
            .unwrap();
        order_region_shells(&mut Kernel::default(), &mut brep, region).unwrap();
        assert_eq!(
            brep.region(region).unwrap().shells,
            vec![ids[2], ids[3], ids[0], ids[1]]
        );
    }

    #[test]
    fn mated_shells_keep_first_seen_order_when_a_shell_reappears() {
        let mut brep = Brep::new();
        let source = brep.add_shell_record(Shell::default()).unwrap();
        let a = brep.add_shell_record(Shell::default()).unwrap();
        let b = brep.add_shell_record(Shell::default()).unwrap();
        let mut sources = Vec::new();
        for target in [b, a, b] {
            let mate = brep
                .add_faceuse_record(Faceuse {
                    shell: Some(target),
                    ..Faceuse::default()
                })
                .unwrap();
            sources.push(
                brep.add_faceuse_record(Faceuse {
                    shell: Some(source),
                    mate: Some(mate),
                    ..Faceuse::default()
                })
                .unwrap(),
            );
        }
        let shell = brep.shell_mut(source).unwrap();
        shell.shell_type = ShellType::Faceuse;
        shell.members = ShellMembers::Faceuses(sources);
        assert_eq!(
            brep.shell(source)
                .unwrap()
                .mated_shells(&mut Kernel::default(), &brep)
                .unwrap(),
            vec![b, a]
        );
        assert!(brep
            .shell(source)
            .unwrap()
            .is_closed(&brep, source)
            .unwrap());
    }

    #[test]
    fn changing_shell_type_preserves_the_list_head_and_members() {
        let members = vec![FaceuseId::from_index(2), FaceuseId::from_index(0)];
        let mut shell = Shell {
            shell_type: ShellType::Faceuse,
            members: ShellMembers::Faceuses(members.clone()),
            ..Shell::default()
        };
        shell.set_shell_type(16999);
        assert!(shell.get_faceuses().unwrap().is_empty());
        shell.set_shell_type(16022);
        assert_eq!(shell.get_faceuses().unwrap(), members);
    }

    #[test]
    fn move_faceuse_removes_then_post_inserts_and_relinks_siblings() {
        let mut brep = Brep::new();
        let from = brep.add_shell_record(Shell::default()).unwrap();
        let to = brep.add_shell_record(Shell::default()).unwrap();
        let mut ids = Vec::new();
        for shell in [from, from, to] {
            ids.push(
                brep.add_faceuse_record(Faceuse {
                    shell: Some(shell),
                    ..Faceuse::default()
                })
                .unwrap(),
            );
        }
        let (a, b, c) = (ids[0], ids[1], ids[2]);
        for (shell, list) in [(from, vec![a, b]), (to, vec![c])] {
            let s = brep.shell_mut(shell).unwrap();
            s.shell_type = ShellType::Faceuse;
            s.members = ShellMembers::Faceuses(list);
        }
        // the head moves: the source list keeps its order, the recipient gains a tail
        move_faceuse(&mut brep, a, to).unwrap();
        assert_eq!(brep.shell(from).unwrap().get_faceuses().unwrap(), vec![b]);
        assert_eq!(brep.shell(to).unwrap().get_faceuses().unwrap(), vec![c, a]);
        assert_eq!(brep.faceuse(a).unwrap().shell, Some(to));
        assert_eq!(faceuse_sibling_links(&brep, a).unwrap(), (Some(c), Some(c)));
        assert_eq!(faceuse_sibling_links(&brep, b).unwrap(), (Some(b), Some(b)));
        // the last member leaves a NULL head
        move_faceuse(&mut brep, b, to).unwrap();
        assert_eq!(brep.shell(from).unwrap().members, ShellMembers::Empty);
        assert_eq!(
            brep.shell(to).unwrap().get_faceuses().unwrap(),
            vec![c, a, b]
        );
        // a face use missing from its shell's list is an inconsistent B-rep
        brep.faceuse_mut(c).unwrap().shell = Some(from);
        assert!(move_faceuse(&mut brep, c, to).is_err());
    }

    #[test]
    fn single_member_remove_and_post_insert() {
        let mut brep = Brep::new();
        let s = brep.add_shell_record(Shell::default()).unwrap();
        let t = brep.add_shell_record(Shell::default()).unwrap();
        let mut ids = Vec::new();
        for _ in 0..3 {
            ids.push(
                brep.add_faceuse_record(Faceuse {
                    shell: Some(s),
                    ..Faceuse::default()
                })
                .unwrap(),
            );
        }
        let (a, b, c) = (ids[0], ids[1], ids[2]);
        {
            let sh = brep.shell_mut(s).unwrap();
            sh.shell_type = ShellType::Faceuse;
            sh.members = ShellMembers::Faceuses(vec![a, b, c]);
        }
        assert_eq!(shell_list_size(&brep, s).unwrap(), 3);
        // removing the head moves it to the next member and closes the ring
        shell_remove_faceuse(&mut brep, s, a).unwrap();
        assert_eq!(brep.shell(s).unwrap().get_faceuses().unwrap(), vec![b, c]);
        assert_eq!(brep.faceuse(a).unwrap().shell, None);
        assert_eq!(faceuse_sibling_links(&brep, a).unwrap(), (None, None));
        assert_eq!(faceuse_sibling_links(&brep, b).unwrap(), (Some(c), Some(c)));
        // Remove of a member that is not in the list is upstream's SM_ERR status
        let e = shell_remove_faceuse(&mut brep, s, a).unwrap_err();
        assert!(e.upstream_status().is_some());
        // PostInsert into an empty shell makes its head; the type is not touched
        shell_post_insert_faceuse(&mut brep, t, a).unwrap();
        assert_eq!(
            brep.shell(t).unwrap().members,
            ShellMembers::Faceuses(vec![a])
        );
        assert_eq!(brep.shell(t).unwrap().shell_type, ShellType::Unknown);
        assert_eq!(brep.faceuse(a).unwrap().shell, Some(t));
        assert_eq!(faceuse_sibling_links(&brep, a).unwrap(), (Some(a), Some(a)));
        // a member still listed elsewhere is refused
        assert!(shell_post_insert_faceuse(&mut brep, t, b).is_err());
        // the last member leaves a NULL head
        shell_remove_faceuse(&mut brep, s, b).unwrap();
        shell_remove_faceuse(&mut brep, s, c).unwrap();
        assert_eq!(brep.shell(s).unwrap().members, ShellMembers::Empty);
        assert_eq!(shell_list_size(&brep, s).unwrap(), 0);
    }

    #[test]
    fn region_post_insert_appends_and_owns() {
        let mut brep = Brep::new();
        let r = brep.add_region_record(Region::default()).unwrap();
        let q = brep.add_region_record(Region::default()).unwrap();
        let s1 = brep.add_shell_record(Shell::default()).unwrap();
        let s2 = brep.add_shell_record(Shell::default()).unwrap();
        region_post_insert_shell(&mut brep, r, s1).unwrap();
        region_post_insert_shell(&mut brep, r, s2).unwrap();
        assert_eq!(brep.region(r).unwrap().shells, vec![s1, s2]);
        assert_eq!(brep.shell(s2).unwrap().region, Some(r));
        // listed twice, or still in another region's list: refused
        assert!(region_post_insert_shell(&mut brep, r, s1).is_err());
        assert!(region_post_insert_shell(&mut brep, q, s1).is_err());
        region_remove_shell(&mut brep, r, s1).unwrap();
        region_post_insert_shell(&mut brep, q, s1).unwrap();
        assert_eq!(brep.region(r).unwrap().shells, vec![s2]);
        assert_eq!(brep.region(q).unwrap().shells, vec![s1]);
    }

    /// `IsInnerShellOf`'s ray (`ray_brep_solve`) along a face of a hollow box: the
    /// overlap on the cavity's floor is classified on the live B-rep, where it was
    /// "unported: `SmFace::CurveOnClassify`" (tangency-labs/solidcraft#15895, STEP solids
    /// with voids).
    #[test]
    fn ray_along_a_cavity_floor_classifies_its_overlap() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::curve::curve::Curve;
        use crate::curve::line::{BoundedLineOptions, Line};
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::extent1d::Extent1d;
        use crate::geom::solution_array::SolutionType;
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        use crate::math::{Point3, Vec3};
        use crate::primitive::api_primitives::create_box;
        use crate::query::api_queries::{edge_bounding_box, face_bounding_box};
        use crate::topology::brep::p1;
        use crate::topology::brep_cache::CacheObject;

        let mut k = Kernel::default();
        let outer = create_box(&mut k, Point3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let cavity = create_box(&mut k, Point3::new(5.0, 5.0, 5.0), 10.0, 10.0, 10.0).unwrap();
        let mut b = boolean_difference(&mut k, outer, cavity).unwrap();
        assert_eq!(p1::faces(&b, None).unwrap().len(), 12);
        assert_eq!(p1::edges(&b, None).unwrap().len(), 24);
        assert_eq!(p1::vertices(&b, None).unwrap().len(), 16);
        assert_eq!(p1::regions(&b, None).unwrap().len(), 3);
        assert_eq!(p1::shells(&mut k, &b, None).unwrap().len(), 4);
        let store = AttributeStore::default();
        let key_of = |_: crate::EntityRef| ObjectKey(0);
        let attributes = PropertyAttributes {
            store: &store,
            key_of: &key_of,
        };
        let volume = brep_volume(&k, &mut b, 1e-9, &attributes).unwrap();
        assert!((volume - 7000.0).abs() < 1e-6, "volume {volume}");

        // from x = -1 along +x in the floor's plane z = 5, through the cavity's middle
        let line = Curve::from(Line::bounded(
            Point3::new(-1.0, 10.0, 5.0),
            Vec3::new(1.0, 0.0, 0.0),
            &Extent1d::from_min_max(0.0, 22.0),
            &BoundedLineOptions {
                scale: 1.0,
                dim: 3,
                ..BoundedLineOptions::default()
            },
        ));
        let solutions = ray_brep_solve(&k, &mut b, &line, 1e-6).unwrap();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let ranges: Vec<_> = solutions
            .as_slice()
            .iter()
            .filter(|s| s.solution_type == SolutionType::RangeOfValues)
            .collect();
        assert_eq!(ranges.len(), 1, "{solutions:?}");
        let range = ranges[0];
        // x from 5 to 15, on the cavity's floor
        assert!(near(range.start.param(0).unwrap(), 6.0), "{range:?}");
        assert!(near(range.end.param(0).unwrap(), 16.0), "{range:?}");
        let Some(CacheObject::Face(floor)) = range.objects[1] else {
            panic!("the range names no face: {range:?}");
        };
        let floor_box = face_bounding_box(&k, &b, floor, true).unwrap();
        assert!(near(floor_box.min.z, 5.0) && near(floor_box.max.z, 5.0));
        assert!(near(floor_box.min.x, 5.0) && near(floor_box.max.x, 15.0));
        // the single crossings: the outer box's walls x = 0 and x = 20 at t = 1 and 21,
        // and at t = 6 and 16 the cavity's walls x = 5 and x = 15 and their edges on
        // the floor, where the ray enters and leaves the floor
        assert_eq!(solutions.len(), 7, "{solutions:?}");
        let mut crossings: Vec<(f64, &str)> = Vec::new();
        for s in solutions.as_slice() {
            if s.solution_type == SolutionType::RangeOfValues {
                continue;
            }
            assert_eq!(s.solution_type, SolutionType::SingleValue, "{s:?}");
            let t = s.start.param(0).unwrap();
            let (kind, extent) = match s.objects[1] {
                Some(CacheObject::Face(f)) => ("face", face_bounding_box(&k, &b, f, true).unwrap()),
                Some(CacheObject::Edge(e)) => ("edge", edge_bounding_box(&k, &b, e, true).unwrap()),
                _ => panic!("a crossing names no face or edge: {s:?}"),
            };
            // each lies in the plane x = t - 1 the ray crosses there
            assert!(
                near(extent.min.x, t - 1.0) && near(extent.max.x, t - 1.0),
                "{s:?}"
            );
            if kind == "edge" {
                assert!(near(extent.min.z, 5.0) && near(extent.max.z, 5.0), "{s:?}");
            }
            crossings.push((t, kind));
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
        assert_eq!(
            crossings,
            [
                (1.0, "face"),
                (6.0, "edge"),
                (6.0, "face"),
                (16.0, "edge"),
                (16.0, "face"),
                (21.0, "face")
            ]
        );
    }

    #[test]
    fn shell_ray_target_culls_outside_points_and_reuses_shape() {
        use crate::intersect::point_class::PointClassification;
        use crate::math::{Point3, Vec3};
        use crate::primitive::api_primitives::create_box;
        use crate::query::brep::BrepQuery;
        use crate::topology::brep_cache::CacheObject;
        use crate::topology::BrepId;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let solid_region = b
            .regions
            .iter()
            .find(|&(id, r)| !r.is_infinite_region(&b, id))
            .map(|(id, _)| id)
            .unwrap();
        let inner_shell = b.region(solid_region).unwrap().shells[0];
        let mut target =
            ShellRayTarget::new(&mut k, &mut b, BrepId::from_index(0), inner_shell).unwrap();

        // Point outside the [0, 10]^3 box is culled without building the Shape.
        assert!(!target.may_contain(Point3::new(25.0, 5.0, 5.0), 1e-4));
        assert!(target.shape.is_none());

        // Point inside passes the box check and lazily builds Shape once across repeated rays.
        let inside = Point3::new(5.0, 5.0, 5.0);
        assert!(target.may_contain(inside, 1e-4));
        let query = BrepQuery::of_brep(&b);
        let dir = Vec3::new(1.0, 1.0, 1.0).unitize().unwrap();
        let tol = b.tolerance();
        for p in [inside, Point3::new(2.0, 3.0, 4.0)] {
            let attempt = target.ray_fire(
                &mut k,
                &mut b,
                &query,
                ShellRayInput {
                    start: p,
                    direction: dir,
                    zone_tolerance: tol,
                    sphere_bound: Some(20.0),
                    state: ShellRayState {
                        region: None,
                        classification: PointClassification::<CacheObject>::new(tol),
                    },
                },
            );
            attempt.status.unwrap();
            assert_eq!(attempt.state.region, Some(solid_region));
            assert!(target.shape.is_some());
        }
    }

    #[test]
    fn shell_ray_target_expands_bbox_for_fitted_procedural_sweep_face() {
        use crate::math::{Point3, Vec3};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::primitive::api_primitives::create_box;
        use crate::surface::procedural_sweep::{ProceduralSweep, ScrewMotion};
        use crate::surface::surface::Surface;
        use crate::topology::BrepId;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let solid_region = b
            .regions
            .iter()
            .find(|&(id, r)| !r.is_infinite_region(&b, id))
            .map(|(id, _)| id)
            .unwrap();
        let inner_shell = b.region(solid_region).unwrap().shells[0];

        // Attach a `ProceduralSweep` definition with a positive certified bound to a B-spline
        // face of the box so its net box alone would be narrower than the true swept wall.
        let face_id = b
            .shell(inner_shell)
            .unwrap()
            .get_faceuses()
            .unwrap()
            .into_iter()
            .find_map(|fu| b.faceuse(fu).ok().and_then(|u| u.face))
            .unwrap();
        let bare = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(0.0, 10.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
            )
            .unwrap(),
        );
        let line = BSplineCurve::create_line_segment(
            3,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 1.0),
        )
        .unwrap();
        let motion = ScrewMotion::new(Vec3::ZERO, Vec3::Z, 1.5, None).unwrap();
        let sweep =
            ProceduralSweep::create(&line, motion, &[0.0, 0.5, 1.0], &[0.25, 0.25]).unwrap();
        let bound = sweep.bound();
        assert!(
            bound > 1e-4,
            "expected non-trivial sweep bound, got {bound}"
        );
        let mut swept = bare;
        swept.set_sweep_definition(sweep);
        let eval_copy = swept.clone_for_evaluation().unwrap();
        b.face_mut(face_id).unwrap().surface = Some(swept);

        let target =
            ShellRayTarget::new(&mut k, &mut b, BrepId::from_index(0), inner_shell).unwrap();
        // A point outside `[0, 10]^3` but within `bound` must NOT be culled; a point well beyond
        // `bound` is still culled.
        assert!(target.may_contain(Point3::new(10.0 + 0.5 * bound, 5.0, 5.0), 1e-6));
        assert!(!target.may_contain(Point3::new(10.0 + bound + 5.0, 5.0, 5.0), 1e-6));

        // When the fitted surface drops its definition (evaluation copy), culling is disabled.
        b.face_mut(face_id).unwrap().surface = Some(eval_copy);
        let target_copy =
            ShellRayTarget::new(&mut k, &mut b, BrepId::from_index(0), inner_shell).unwrap();
        assert!(target_copy.bbox.is_none());
        assert!(target_copy.may_contain(Point3::new(1000.0, 5.0, 5.0), 1e-6));
    }

    #[test]
    fn move_faceuses_to_shell_validates_all_sources_before_editing() {
        use crate::topology::Faceuse;

        let mut b = Brep::new();
        let src = b.add_shell_record(Shell::default()).unwrap();
        let dst = b.add_shell_record(Shell::default()).unwrap();

        let fu_keep = b
            .add_faceuse_record(Faceuse {
                shell: Some(src),
                ..Faceuse::default()
            })
            .unwrap();
        let fu_u = b
            .add_faceuse_record(Faceuse {
                shell: Some(src),
                ..Faceuse::default()
            })
            .unwrap();
        let fu_v = b
            .add_faceuse_record(Faceuse {
                shell: Some(src),
                ..Faceuse::default()
            })
            .unwrap();
        // `src` lists `fu_keep` and `fu_u`, but NOT `fu_v` (even though `fu_v.shell == Some(src)`).
        b.shell_mut(src).unwrap().members = ShellMembers::Faceuses(vec![fu_keep, fu_u]);

        assert!(move_faceuses_to_shell(&mut b, &[fu_u, fu_v], dst).is_err());
        // `src` must still list both `fu_keep` and `fu_u`, and `dst` must still be empty.
        assert_eq!(
            b.shell(src).unwrap().members,
            ShellMembers::Faceuses(vec![fu_keep, fu_u])
        );
        assert_eq!(b.shell(dst).unwrap().members, ShellMembers::Empty);
        assert_eq!(b.faceuse(fu_u).unwrap().shell, Some(src));

        // Moving just `fu_u` while `src` also retains `fu_keep` succeeds.
        move_faceuses_to_shell(&mut b, &[fu_u], dst).unwrap();
        assert_eq!(
            b.shell(src).unwrap().members,
            ShellMembers::Faceuses(vec![fu_keep])
        );
        assert_eq!(
            b.shell(dst).unwrap().members,
            ShellMembers::Faceuses(vec![fu_u])
        );
        assert_eq!(b.faceuse(fu_u).unwrap().shell, Some(dst));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
