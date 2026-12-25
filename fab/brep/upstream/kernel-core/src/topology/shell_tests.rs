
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
    fn thin_shell_face_tol_cap_separates_disjoint_shells_only() {
        use crate::geom::solution_array::{Solution, SolutionEnd};
        use crate::intersect::point_class::ClassGeometry;
        use crate::topology::brep_cache::CacheObject;
        use crate::topology::Face;

        let mut brep = Brep::new();
        let make_shell = |b: &mut Brep| {
            b.add_shell_record(Shell {
                shell_type: ShellType::Faceuse,
                ..Shell::default()
            })
            .unwrap()
        };
        let (s_in, s_void, s_out, s_inf, s_far, s_far_mate) = (
            make_shell(&mut brep),
            make_shell(&mut brep),
            make_shell(&mut brep),
            make_shell(&mut brep),
            make_shell(&mut brep),
            make_shell(&mut brep),
        );
        let make_face = |b: &mut Brep, s1: ShellId, s2: ShellId, tolerance: f64| {
            let mut face_rec = Face::new(s1);
            face_rec.tolerance = tolerance;
            let f = b.add_face_record(face_rec).unwrap();
            let fu1 = b
                .add_faceuse_record(Faceuse {
                    face: Some(f),
                    shell: Some(s1),
                    ..Faceuse::default()
                })
                .unwrap();
            let fu2 = b
                .add_faceuse_record(Faceuse {
                    face: Some(f),
                    shell: Some(s2),
                    mate: Some(fu1),
                    ..Faceuse::default()
                })
                .unwrap();
            b.faceuse_mut(fu1).unwrap().mate = Some(fu2);
            b.face_mut(f).unwrap().faceuse = Some(fu1);
            f
        };
        let f_in = make_face(&mut brep, s_in, s_void, 1e-5);
        let f_in2 = make_face(&mut brep, s_in, s_void, 1e-5);
        let f_out = make_face(&mut brep, s_out, s_inf, 1e-5);
        let f_far = make_face(&mut brep, s_far, s_far_mate, 1e-3);
        let sol = |t: f64, f: crate::FaceId| {
            let mut s = Solution::<CacheObject>::default();
            s.objects[1] = Some(CacheObject::Face(f));
            let mut pt = SolutionEnd::default();
            pt.parameters[0] = t;
            s.start = pt;
            s
        };
        let cap_for = |caps: &[(crate::FaceId, f64)], f: crate::FaceId| {
            caps.iter().find(|&&(id, _)| id == f).map(|&(_, c)| c)
        };
        let ray_tol = 1.4e-7;
        // Distinct shells separated by 2e-5 (above max(tol_a, tol_b) = 1e-5 and at most
        // tol_a + tol_b = 2e-5): only the two qualifying faces are capped at 5e-6; an
        // unrelated tolerant face elsewhere on the same ray keeps its stored tolerance.
        let caps = thin_shell_face_tol_caps(
            &brep,
            &[sol(0.0, f_in), sol(2e-5, f_out), sol(10.0, f_far)],
            ray_tol,
        )
        .unwrap();
        assert_eq!(cap_for(&caps, f_in), Some(5e-6));
        assert_eq!(cap_for(&caps, f_out), Some(5e-6));
        assert_eq!(cap_for(&caps, f_far), None);
        let line = crate::curve::curve::Curve::from(crate::curve::line::Line::infinite(
            Point3::ZERO,
            Vec3::X,
            3,
            false,
        ));
        let geom = RayGeometry {
            b: &brep,
            line: &line,
            face_tol_caps: caps,
        };
        assert_eq!(
            geom.topology_zone_tol_3d(CacheObject::Face(f_in)),
            Some(5e-6)
        );
        assert_eq!(
            geom.topology_zone_tol_3d(CacheObject::Face(f_out)),
            Some(5e-6)
        );
        assert_eq!(
            geom.topology_zone_tol_3d(CacheObject::Face(f_far)),
            Some(1e-3)
        );
        // Gap below one face tolerance (5e-6 <= max(1e-5, 1e-5)): untouched.
        assert!(
            thin_shell_face_tol_caps(&brep, &[sol(0.0, f_in), sol(5e-6, f_out)], ray_tol)
                .unwrap()
                .is_empty()
        );
        // Gap equal to one face tolerance (1e-5 <= max(1e-5, 1e-5)): untouched.
        assert!(
            thin_shell_face_tol_caps(&brep, &[sol(0.0, f_in), sol(1e-5, f_out)], ray_tol)
                .unwrap()
                .is_empty()
        );
        // Same shell (two faces sharing s_in/s_void): untouched.
        assert!(
            thin_shell_face_tol_caps(&brep, &[sol(0.0, f_in), sol(2e-5, f_in2)], ray_tol)
                .unwrap()
                .is_empty()
        );
        // Coincident shells (<= 4 * ray_tol): untouched.
        assert!(
            thin_shell_face_tol_caps(&brep, &[sol(0.0, f_in), sol(2e-7, f_out)], ray_tol)
                .unwrap()
                .is_empty()
        );
        // Well-separated shells (> sum of face tolerances): untouched.
        assert!(
            thin_shell_face_tol_caps(&brep, &[sol(0.0, f_in), sol(1e-3, f_out)], ray_tol)
                .unwrap()
                .is_empty()
        );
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
    fn shell_ray_at_start_reports_distance_and_tolerance() {
        use crate::intersect::point_class::PointClassification;
        use crate::math::{Point3, Vec3, EFF_ZERO};
        use crate::primitive::api_primitives::create_box;
        use crate::query::brep::BrepQuery;
        use crate::topology::brep_cache::CacheObject;
        use crate::topology::BrepId;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let region = b
            .regions
            .iter()
            .find(|&(id, r)| !r.is_infinite_region(&b, id))
            .map(|(id, _)| id)
            .unwrap();
        let shell = b.region(region).unwrap().shells[0];
        let query = BrepQuery::of_brep(&b);
        let tol = b.tolerance();
        // The x = 0 face is met at t = 0; the opposite face is at t = 10.
        // max_dimension((0, 5, 5)) = 5, hence the refusal tolerance is 6 * EFF_ZERO.
        let attempt = ray_fire(
            &mut k,
            &mut b,
            BrepId::from_index(0),
            shell,
            &query,
            ShellRayInput {
                start: Point3::new(0.0, 5.0, 5.0),
                direction: Vec3::new(1.0, 0.0, 0.0),
                zone_tolerance: tol,
                sphere_bound: Some(20.0),
                state: ShellRayState {
                    region: None,
                    classification: PointClassification::<CacheObject>::new(tol),
                },
            },
        );
        let error = attempt.status.unwrap_err();
        match error.topology_failure() {
            Some(TopologyFailure::HitAtRayStart {
                distance,
                tolerance,
            }) => {
                assert!(distance.abs() < EFF_ZERO, "{error}");
                assert_eq!(*tolerance, 6.0 * EFF_ZERO);
            }
            other => panic!("expected HitAtRayStart with its measurements, got {other:?}"),
        }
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

    // ---- #26758: rays of the inner-shell test on a body with many cavities ---------------

    use crate::intersect::topology_solver::p2::tests::without_segment_cull;
    use crate::math::{Point3, Vec3};

    /// The side of the cube [`cavity_grid_body`] cuts.
    const GRID_SIDE: f64 = 30.0;

    /// The corners of the 2 mm cube cavities of [`cavity_grid_body`]: a 3 x 3 x 3 grid
    /// at 10 mm spacing, centred in the cells of the 30 mm cube.
    fn grid_cavities() -> Vec<Point3> {
        let at = |n: u8| 4.0 + 10.0 * f64::from(n);
        let mut corners = Vec::new();
        for i in 0..3_u8 {
            for j in 0..3_u8 {
                for l in 0..3_u8 {
                    corners.push(Point3::new(at(i), at(j), at(l)));
                }
            }
        }
        corners
    }

    /// A 30 mm cube with 27 sealed 2 mm cube cavities: the shape of #26758 (a solid with
    /// many closed cavities), 168 faces in 28 shells.
    fn cavity_grid_body(k: &mut Kernel) -> Brep {
        use crate::boolean::api_brep::boolean;
        use crate::geom::a_object::BooleanOperation;
        use crate::primitive::api_primitives::create_box;
        let mut body = create_box(k, Point3::ZERO, GRID_SIDE, GRID_SIDE, GRID_SIDE).unwrap();
        for corner in grid_cavities() {
            let cavity = create_box(k, corner, 2.0, 2.0, 2.0).unwrap();
            body = boolean(k, body, cavity, BooleanOperation::Difference)
                .unwrap()
                .result;
        }
        body
    }

    /// The parameters at which the segment from `start` along the unit `direction` for
    /// `length` crosses the faces of the cube at `corner` with side `side`, by clipping
    /// it against the cube's slabs. Each crossing is asserted to be at least `clear`
    /// from every edge of the cube, so it is one face's, not an edge's.
    fn cube_crossings(ray: (Point3, Vec3, f64), corner: Point3, side: f64, clear: f64) -> Vec<f64> {
        let (start, direction, length) = ray;
        let axes = [
            (start.x, direction.x, corner.x),
            (start.y, direction.y, corner.y),
            (start.z, direction.z, corner.z),
        ];
        let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
        for (s, d, c) in axes {
            let (a, b) = ((c - s) / d, (c + side - s) / d);
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        let mut crossings = Vec::new();
        if enter < leave {
            for t in [enter, leave] {
                if (0.0..=length).contains(&t) {
                    let p = start + t * direction;
                    let inside = [(p.x, corner.x), (p.y, corner.y), (p.z, corner.z)]
                        .iter()
                        .filter(|(v, c)| *v > c + clear && *v < c + side - clear)
                        .count();
                    assert_eq!(inside, 2, "the crossing at {t} is near an edge of the cube");
                    crossings.push(t);
                }
            }
        }
        crossings
    }

    /// A ray as [`is_inner_shell_of`] fires one: from the first cavity's centre, oblique
    /// to every axis, twice the body's diagonal long.
    fn oblique_ray() -> (Point3, Vec3, f64) {
        let direction = Vec3::new(1.0, 0.43, 0.71);
        (
            Point3::new(5.0, 5.0, 5.0),
            direction / direction.length(),
            2.0 * GRID_SIDE * 3.0_f64.sqrt(),
        )
    }

    fn ray_line((start, direction, length): (Point3, Vec3, f64)) -> crate::curve::curve::Curve {
        use crate::curve::line::{BoundedLineOptions, Line};
        use crate::geom::extent1d::Extent1d;
        crate::curve::curve::Curve::from(Line::bounded(
            start,
            direction,
            &Extent1d::from_min_max(0.0, length),
            &BoundedLineOptions {
                scale: 1.0,
                dim: 3,
                ..BoundedLineOptions::default()
            },
        ))
    }

    /// The ray's solutions and its count of local solves, on a new cache of `b`.
    fn solve_ray(k: &Kernel, b: &mut Brep, ray: (Point3, Vec3, f64)) -> RaySolve {
        ray_brep_solve_counted(k, b, &ray_line(ray), 1e-6).unwrap()
    }

    /// A review case on #26759: a face whose box is made from its edges but which leaves
    /// that box. The box's bottom face is given a spline linear in both directions with two
    /// spans each, its edges the box's at z = 0 and its inner corner pulled to (5, 5, -5): a
    /// pyramid under the face that no edge holds, so the face's box is flat at z = 0. Such a
    /// face is not one whose box holds it (`face_box_holds_surface`), so the B-rep cache's
    /// surface tree is built not exact, and the segment cull keeps every face of it; the
    /// planes of the box alone leave the tree exact.
    #[test]
    fn a_spline_face_off_its_edge_box_is_kept_by_the_segment_cull() {
        use crate::intersect::topology_solver::p2::face_box_holds_surface;
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        use crate::primitive::api_primitives::create_box;
        use crate::surface::surface::Surface;
        use crate::topology::brep_cache::{make_brep_cache, CacheObject, CacheSource};
        use crate::topology::loopuse::notify_ref;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let keys = |o: CacheObject| crate::topology::brep::p2::caller_cache_key(&notify_ref, o);
        let exact = |k: &Kernel, b: &Brep| {
            make_brep_cache(k, CacheSource::Brep(b), &keys)
                .unwrap()
                .surface_tree()
                .unwrap()
                .surface_boxes_exact()
        };
        let faces = crate::topology::brep::faces(&b, None).unwrap();
        for &f in &faces {
            let surface = b.face(f).unwrap().surface.as_ref().unwrap();
            assert!(face_box_holds_surface(surface), "a plane of the box");
        }
        assert!(exact(&k, &b), "a box of planes");

        let bottom = faces
            .into_iter()
            .find(|&f| {
                let fb =
                    crate::query::face::p1::calculate_bounding_box(&k, &mut b, f, false).unwrap();
                fb.max().z.abs() < 1e-3
            })
            .unwrap();
        let mut points = Vec::new();
        for i in 0..3u8 {
            for j in 0..3u8 {
                let z = if i == 1 && j == 1 { -5.0 } else { 0.0 };
                points.push(Point3::new(5.0 * f64::from(i), 5.0 * f64::from(j), z));
            }
        }
        let pyramid = Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 1,
                v_degree: 1,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[2, 1, 2],
                v_multiplicities: &[2, 1, 2],
                u_knots: &[0.0, 5.0, 10.0],
                v_knots: &[0.0, 5.0, 10.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                uv_domain: None,
            })
            .unwrap(),
        );
        assert!(!face_box_holds_surface(&pyramid), "a spline of two spans");
        b.face_mut(bottom).unwrap().surface = Some(pyramid);
        assert!(!exact(&k, &b), "a box with a spline face");
    }

    /// A review question on #26759: a face whose net is fitted to a procedural
    /// definition (a swept wall, `bound` above the cull's reach) has a cache box around
    /// its net, not around the definition. The local curve/face solve evaluates such a
    /// surface on its net too (`Surface::certified_net`; the certified line solve refuses
    /// a fitted net and keeps the guesses on it), so every answer lies on the net, inside
    /// the box: rays passing within `bound` of the net but beyond the reach, and rays
    /// crossing it, give the same solutions with the segment cull as without it.
    #[test]
    fn a_fitted_procedural_face_keeps_every_answer_of_the_box_cull() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::primitive::api_primitives::create_box;
        use crate::surface::procedural_sweep::{ProceduralSweep, ScrewMotion};
        use crate::surface::surface::Surface;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        // the bottom face, z = 0, given a bilinear net with a swept definition kept on it
        let bottom = crate::topology::brep::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let fb =
                    crate::query::face::p1::calculate_bounding_box(&k, &mut b, f, false).unwrap();
                fb.max().z.abs() < 1e-3
            })
            .unwrap();
        let mut swept = Surface::from(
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
        assert!(bound > 1e-4, "{bound}");
        swept.set_sweep_definition(sweep);
        assert!(swept.net_is_fitted());
        b.face_mut(bottom).unwrap().surface = Some(swept);

        let unit = |v: Vec3| v / v.length();
        let rays = [
            // past the face's corner (10, 10, 0), half the bound out where it crosses z = 0:
            // its box holds the face's box, the segment stays beyond the cull's reach
            (
                Point3::new(4.0, 16.0 + bound, -1.0),
                unit(Vec3::new(12.0 + bound, -12.0 - bound, 2.0)),
                2.0 * (12.0 + bound) * 1.5,
            ),
            // the same past the corner (0, 0, 0), under the face
            (
                Point3::new(-6.0 - bound, 6.0, -1.0),
                unit(Vec3::new(12.0 + bound, -12.0 - bound, 2.0)),
                2.0 * (12.0 + bound) * 1.5,
            ),
            // through the face, oblique
            (
                Point3::new(3.0, 4.0, -5.0),
                unit(Vec3::new(0.2, 0.1, 1.0)),
                30.0,
            ),
            // through the face, straight up
            (Point3::new(5.0, 5.0, -5.0), Vec3::new(0.0, 0.0, 1.0), 30.0),
        ];
        let mut counts = Vec::new();
        for ray in rays {
            let (solutions, culled) = solve_ray(&k, &mut b, ray);
            let (before, boxes_only) = without_segment_cull(|| solve_ray(&k, &mut b, ray));
            assert_eq!(solutions.as_slice(), before.as_slice(), "{ray:?}");
            counts.push((culled, boxes_only));
        }
        // the rays past the corners reach the cull: the box cull solves the 10 faces, edges
        // and vertices round each corner; the segment cull skips the edges and vertices but
        // keeps the 3 faces, as this B-rep holds a fitted face, whose solve may leave the box
        // of its net. The rays through the face solve it either way.
        assert_eq!(counts, [(3, 10), (3, 10), (1, 1), (1, 1)]);
    }

    /// A review case on #26759, through the solver: lines through a corner of a box from
    /// far away (base points 1e9 to 1e13 mm out), each over a short stretch round the
    /// corner. Their computed ends round by up to about 1e-3 mm, more than the cull's
    /// reach, so without the ends' rounding enclosure in the slack the segment between the
    /// rounded ends can pass the corner beyond the reach and the cull drops what the box
    /// cull finds: 20 of these 160 lines lost an answer that way (for example the line
    /// along (7, 3, 8) from 1e11 mm out, over 1 ± 2^-26, found nothing). With the
    /// enclosure, every line gives the box cull's solutions.
    #[test]
    fn far_lines_through_a_corner_keep_every_answer_of_the_box_cull() {
        use crate::curve::line::{BoundedLineOptions, Line};
        use crate::geom::extent1d::Extent1d;
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        // the box x 0..10, y -10..0, z -10..0: a line through (0, 0, 0) along a direction
        // with every component positive meets it at that corner alone
        let mut b = create_box(&mut k, Point3::new(0.0, -10.0, -10.0), 10.0, 10.0, 10.0).unwrap();
        // `point + s * scale * unit(vector)`, the scale `|vector|`: the parameter of
        // `Line::infinite(point, vector)`, which is the corner at s = 1
        let line = |vector: Vec3, h: f64| {
            crate::curve::curve::Curve::from(Line::bounded(
                Point3::new(-vector.x, -vector.y, -vector.z),
                vector,
                &Extent1d::from_min_max(1.0 - h, 1.0 + h),
                &BoundedLineOptions {
                    scale: vector.length(),
                    dim: 3,
                    ..BoundedLineOptions::default()
                },
            ))
        };
        let directions = [
            (6.0, 8.0, 5.0),
            (3.0, 7.0, 2.0),
            (9.0, 1.0, 4.0),
            (5.0, 5.0, 3.0),
            (7.0, 3.0, 8.0),
            (1.0, 9.0, 6.0),
            (2.0, 3.0, 9.0),
            (8.0, 6.0, 1.0),
        ];
        let mut found = 0;
        for (x, y, z) in directions {
            for far in [1e9, 1e10, 1e11, 1e12, 1e13] {
                for n in [20u64, 24, 26, 30] {
                    let h = f64::from_bits((1023 - n) << 52); // 2^-n
                    let line = line(Vec3::new(x * far, y * far, z * far), h);
                    let (solutions, _) = ray_brep_solve_counted(&k, &mut b, &line, 1e-6).unwrap();
                    let (before, _) = without_segment_cull(|| {
                        ray_brep_solve_counted(&k, &mut b, &line, 1e-6).unwrap()
                    });
                    assert_eq!(
                        solutions.as_slice(),
                        before.as_slice(),
                        "{x} {y} {z} {far} {h}"
                    );
                    found += solutions.as_slice().len();
                }
            }
        }
        assert!(found > 0, "no line found the corner");
        // the example above: found by the box cull, and kept
        let example = line(
            Vec3::new(7e11, 3e11, 8e11),
            f64::from_bits((1023 - 26) << 52),
        );
        let (solutions, _) = ray_brep_solve_counted(&k, &mut b, &example, 1e-6).unwrap();
        assert_eq!(solutions.as_slice().len(), 1);
    }

    /// The root cause of #26758, counted. An oblique ray's one box spans nearly the
    /// whole body, so the box cull alone keeps nearly every vertex, edge and face for an
    /// exact solve; the segment cull keeps only those near the ray. The solutions are
    /// the same either way and are the crossings the cubes' slabs give.
    #[test]
    fn an_oblique_ray_solves_only_the_objects_near_it() {
        let mut k = Kernel::default();
        let mut b = cavity_grid_body(&mut k);
        assert_eq!(crate::topology::brep::faces(&b, None).unwrap().len(), 168);
        let ray = oblique_ray();
        let (solutions, culled) = solve_ray(&k, &mut b, ray);
        let (before, boxes_only) = without_segment_cull(|| solve_ray(&k, &mut b, ray));
        assert_eq!(solutions.as_slice(), before.as_slice());

        let mut expected = cube_crossings(ray, Point3::ZERO, GRID_SIDE, 0.1);
        for corner in grid_cavities() {
            expected.extend(cube_crossings(ray, corner, 2.0, 0.1));
        }
        expected.sort_by(f64::total_cmp);
        let mut found: Vec<f64> = solutions
            .as_slice()
            .iter()
            .map(|s| s.start.parameters[0])
            .collect();
        found.sort_by(f64::total_cmp);
        assert_eq!(found.len(), expected.len(), "{found:?} vs {expected:?}");
        for (f, e) in found.iter().zip(&expected) {
            assert!((f - e).abs() < 1e-6, "{found:?} vs {expected:?}");
        }
        // the box cull alone solves 492 of the body's 560 vertices, edges and faces for
        // this ray; the segment cull, the two faces it crosses
        assert!(
            boxes_only > 400,
            "{boxes_only} local solves with the box cull alone"
        );
        assert!(
            culled <= 10,
            "{culled} local solves for {} crossings",
            expected.len()
        );
    }

    /// The cull's own cost, counted: a B-rep cache's tree holds each vertex, edge curve
    /// and face surface grown by its own tolerance, so the cull reads no object
    /// tolerance there. Before this, it looked up the tolerance of every object the box
    /// cull kept (an owner search each), and on a 27-cavity mesh sphere that cost as
    /// much as the solves it saved. The cull must still keep only the objects near the
    /// ray, and give the box cull's solutions.
    #[test]
    fn a_ray_against_a_brep_cache_looks_up_no_object_tolerance() {
        use crate::intersect::topology_solver::p2::tests::TOLERANCE_LOOKUPS;
        let mut k = Kernel::default();
        let mut b = cavity_grid_body(&mut k);
        let ray = oblique_ray();
        TOLERANCE_LOOKUPS.with(|c| c.set(0));
        let (solutions, culled) = solve_ray(&k, &mut b, ray);
        let lookups = TOLERANCE_LOOKUPS.with(std::cell::Cell::get);
        let (before, _) = without_segment_cull(|| solve_ray(&k, &mut b, ray));
        assert_eq!(solutions.as_slice(), before.as_slice());
        assert!(culled <= 10, "{culled} local solves");
        assert_eq!(lookups, 0, "{lookups} object tolerances looked up");
    }

    /// The cull keeps every answer at the boundaries where one could be lost: rays
    /// through a corner and an edge of the cube and of a cavity, along an edge, lying in
    /// a face, ending on a face or just short of it, and oblique rays from every cavity.
    /// Each gives exactly the solutions of the box cull alone, which solves every object
    /// whose box meets the ray's.
    #[test]
    fn the_segment_cull_keeps_every_answer_of_the_box_cull() {
        let mut k = Kernel::default();
        let mut b = cavity_grid_body(&mut k);
        let unit = |v: Vec3| v / v.length();
        let diagonal = unit(Vec3::new(1.0, 1.0, 1.0));
        let mut rays = vec![
            // through the cube's corners and a cavity's corners (the main diagonal)
            (Point3::new(-5.0, -5.0, -5.0), diagonal, 60.0),
            // through a cavity's edge, oblique in the plane z = 5
            (
                Point3::new(-1.0, -1.0, 5.0),
                unit(Vec3::new(1.0, 1.0, 0.0)),
                50.0,
            ),
            // along an edge of the cube
            (Point3::new(-5.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 40.0),
            // lying in a cavity's face, along it
            (Point3::new(-5.0, 4.0, 5.0), Vec3::new(1.0, 0.0, 0.0), 40.0),
            // lying in the cube's top face, oblique
            (
                Point3::new(-2.0, 3.0, 30.0),
                unit(Vec3::new(1.0, 0.7, 0.0)),
                40.0,
            ),
            // ending on a cavity's face, and 1e-7 short of it
            (Point3::new(0.0, 5.0, 5.0), Vec3::new(1.0, 0.0, 0.0), 4.0),
            (
                Point3::new(0.0, 5.0, 5.0),
                Vec3::new(1.0, 0.0, 0.0),
                4.0 - 1e-7,
            ),
            // starting outside the cube, oblique, missing it
            (
                Point3::new(-10.0, 40.0, 0.0),
                unit(Vec3::new(1.0, 0.2, 0.9)),
                50.0,
            ),
        ];
        // as the inner-shell test fires them: from each cavity, oblique
        for (i, corner) in grid_cavities().into_iter().enumerate() {
            let f = f64::from(u8::try_from(i).unwrap());
            let direction = unit(Vec3::new(1.0, 0.31 + 0.02 * f, -0.67 + 0.05 * f));
            rays.push((
                corner + Vec3::new(1.0, 1.0, 1.0),
                direction,
                2.0 * GRID_SIDE * 3.0_f64.sqrt(),
            ));
        }
        let (mut culled, mut boxes_only) = (0, 0);
        for ray in rays {
            let (with_cull, n) = solve_ray(&k, &mut b, ray);
            let (before, m) = without_segment_cull(|| solve_ray(&k, &mut b, ray));
            assert_eq!(with_cull.as_slice(), before.as_slice(), "ray {ray:?}");
            assert!(n <= m, "ray {ray:?}: {n} local solves, {m} before");
            culled += n;
            boxes_only += m;
        }
        // 164 local solves for the 35 rays, 3707 with the box cull alone
        assert!(
            culled * 10 < boxes_only,
            "{culled} local solves, {boxes_only} before"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
