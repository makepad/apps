
    use super::{prismatic_profile, seam_side_hint, section_seeds, Profile, SectionSeed};
    use crate::blend::fillet_solver::p1::FilletSolver;
    use crate::curve::curve::Curve;
    use crate::kernel::Kernel;
    use crate::math::det;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_curves::{create_arc, create_ellipse, create_line_segment};
    use crate::sweep::api_brep::create_linear_sweep;
    use crate::topology::{edge, Brep, EdgeId, FaceId};

    /// The R3 arc's extrusion is the same exact cylinder as a cylinder-kind support,
    /// although arc sweeps keep their extrusion kind by default. An ellipse's extrusion
    /// and an oblique extrusion of the arc cannot supply that exact cylinder profile.
    #[test]
    fn a_circular_extrusion_has_a_certified_cylinder_profile_only_along_its_axis() {
        let mut k = Kernel::default();
        let centre = Point3::new(2.0, 5.0, 0.0);
        let arc = Curve::from(create_arc(centre, 3.0, -135.0, 45.0).unwrap());
        let ellipse = Curve::from(create_ellipse(&k, centre, 3.0, 4.0).unwrap());
        let z = Vec3::new(0.0, 0.0, 1.0);
        for (curve, direction, circular) in [
            (&arc, z, true),
            (&arc, -z, true),
            (&ellipse, z, false),
            (&arc, Vec3::new(0.1, 0.0, 1.0), false),
        ] {
            let b = create_linear_sweep(&mut k, &[Some(curve)], direction, 10.0, false).unwrap();
            let face = b.faces().ids().next().unwrap();
            assert!(matches!(
                crate::topology::face::p2::surface(&b, face)
                    .unwrap()
                    .unwrap()
                    .kind(),
                crate::surface::surface::SurfaceKind::SurfOfExtrusion(_)
            ));
            let middle = centre + direction.unitize().unwrap() * 5.0;
            let at = middle + Vec3::new(3.0, 0.0, 0.0);
            let profile = prismatic_profile(
                &k,
                &b,
                face,
                at,
                middle,
                [z, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
                b.tolerance(),
            )
            .unwrap();
            if circular {
                let Some(Profile::Circle { c, radius, side }) = profile else {
                    panic!("a parallel circular extrusion has no cylinder profile");
                };
                assert!((radius - 3.0).abs() <= 1e-12, "radius {radius}");
                assert!(c.0.abs() <= 1e-12 && c.1.abs() <= 1e-12, "centre {c:?}");
                assert_eq!(side, direction.z.signum(), "the extrusion's own normal");
            } else {
                assert!(profile.is_none(), "a noncylindrical extrusion: {profile:?}");
            }
        }
    }

    /// A line swept obliquely to itself keeps the extrusion kind but defines a plane.
    /// Its section is the same line as before circular extrusions were classified.
    #[test]
    fn a_planar_extrusion_keeps_its_line_profile() {
        let mut k = Kernel::default();
        let line = Curve::from(
            create_line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(3.0, 0.0, 0.0)).unwrap(),
        );
        let b = create_linear_sweep(
            &mut k,
            &[Some(&line)],
            Vec3::new(0.1, 0.0, 1.0),
            10.0,
            false,
        )
        .unwrap();
        let face = b.faces().ids().next().unwrap();
        assert!(matches!(
            crate::topology::face::p2::surface(&b, face)
                .unwrap()
                .unwrap()
                .kind(),
            crate::surface::surface::SurfaceKind::SurfOfExtrusion(_)
        ));
        let profile = prismatic_profile(
            &k,
            &b,
            face,
            Point3::new(2.0, 0.0, 5.0),
            Point3::new(0.0, 0.0, 5.0),
            [
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            b.tolerance(),
        )
        .unwrap();
        assert!(matches!(profile, Some(Profile::Line { .. })), "{profile:?}");
    }

    /// The one edge of `b` from `p` to `q` (either way round).
    fn edge_from_to(b: &Brep, p: Point3, q: Point3) -> EdgeId {
        let at = |v: Option<crate::topology::VertexId>| b.vertex(v.unwrap()).unwrap().point;
        let found: Vec<EdgeId> = b
            .edge_list()
            .iter()
            .copied()
            .filter(|&e| {
                let (s, t) = (
                    at(edge::start_vertex(b, e).unwrap()),
                    at(edge::end_vertex(b, e).unwrap()),
                );
                (s.distance(p) < 1e-9 && t.distance(q) < 1e-9)
                    || (s.distance(q) < 1e-9 && t.distance(p) < 1e-9)
            })
            .collect();
        assert_eq!(found.len(), 1, "edges {p:?} to {q:?}: {found:?}");
        found[0]
    }

    /// A rolled rail's seed where the filleted edge's point lies on the rolled-over edge, old to
    /// new (#16354's zero seam hint). The prism 10 tall on the polygon (0, -20), (40, -20),
    /// (40, 0.1), (20, 0), (0, 0): its side faces S (y = 0) and X (on to (40, 0.1)) meet along
    /// the vertical edge T at (20, 0), smooth (a crease of atan(0.1 / 20) = 0.005 rad within
    /// the solver's tangency tolerance 0.01). The round is on S's top edge from (0, 0, 10) to
    /// T's top V = (20, 0, 10), its rail rolled from S onto X. At V itself and 0.5 tol short of
    /// it along the edge (tol the body's tolerance), the rolled-over edge's nearest point is V,
    /// within tol of the edge's point: the seed is V with no seam-side hint (before #16354 the
    /// hint was the zero or near-zero vector `V - point`), still solved on the extended surface
    /// (`rolled`). At (10, 0, 10) the hint is the direction to V, (10, 0, 0). The other rail is
    /// does not roll; its seed is the edge's point, with no hint.
    #[test]
    fn a_rolled_seed_on_the_rolled_over_edge_has_no_seam_side_hint() {
        let mut k = Kernel::default();
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let poly = [
            p(0.0, -20.0),
            p(40.0, -20.0),
            p(40.0, 0.1),
            p(20.0, 0.0),
            p(0.0, 0.0),
        ];
        let sides: Vec<Curve> = (0..poly.len())
            .map(|i| Curve::from(create_line_segment(poly[i], poly[(i + 1) % poly.len()]).unwrap()))
            .collect();
        let refs: Vec<Option<&Curve>> = sides.iter().map(Some).collect();
        let mut b =
            create_linear_sweep(&mut k, &refs, Vec3::new(0.0, 0.0, 1.0), 10.0, true).unwrap();
        let v = Point3::new(20.0, 0.0, 10.0);
        let filleted = edge_from_to(&b, Point3::new(0.0, 0.0, 10.0), v);
        let t = edge_from_to(&b, Point3::new(20.0, 0.0, 0.0), v);
        let t_faces = edge::faces(&b, t, None).unwrap();
        let s = *edge::faces(&b, filleted, None)
            .unwrap()
            .iter()
            .find(|f| t_faces.contains(f))
            .unwrap();
        let x: FaceId = *t_faces.iter().find(|&&f| f != s).unwrap();
        let on_s = edge::edgeuses(&b, filleted, None, None)
            .unwrap()
            .into_iter()
            .find(|&eu| crate::topology::edgeuse::p1::face(&b, eu).unwrap() == Some(s))
            .unwrap();
        let mut solver = FilletSolver::new(1e-6, 0.1, 0.01);
        solver.edgeuses = [Some(on_s), None];
        solver.rolled_faces = [Some(x), None];
        let tol = b.tolerance();
        assert!(tol > 0.0);
        let hint = Point3::new(10.0, 0.0, 10.0);
        for (point, seam_side) in [
            (v, None),
            (v - Vec3::new(0.5 * tol, 0.0, 0.0), None),
            (hint, Some(v - hint)),
        ] {
            let seeds = section_seeds(&k, &mut b, &solver, point).unwrap();
            assert!(
                seeds[0].point.distance(v) <= 1e-12,
                "{point:?}: seed {:?}",
                seeds[0].point
            );
            match (seeds[0].seam_side, seam_side) {
                (None, None) => {}
                (Some(got), Some(want)) => {
                    assert!((got - want).length() <= 1e-12, "{point:?}: hint {got:?}");
                }
                (got, want) => panic!("{point:?}: hint {got:?}, want {want:?}"),
            }
            assert!(seeds[0].rolled, "{point:?}");
            assert_eq!(
                seeds[1],
                SectionSeed {
                    point,
                    seam_side: None,
                    rolled: false,
                },
                "{point:?}"
            );
        }
    }

    /// A rolled rail's seam-side hint is the direction to the rolled-over edge's point, and no
    /// hint at all where that point is the filleted edge's own within the tolerance (the zero
    /// vector the hint was before names no side of a seam), or the distance is not a number.
    #[test]
    fn a_seam_side_hint_is_never_a_zero_vector() {
        let tol = 1e-6;
        let point = Point3::new(1.0, 2.0, 3.0);
        assert_eq!(
            seam_side_hint(Point3::new(1.0, 2.5, 3.0), point, tol),
            Some(Vec3::new(0.0, 0.5, 0.0))
        );
        assert_eq!(seam_side_hint(point, point, tol), None);
        assert_eq!(
            seam_side_hint(Point3::new(1.0, 2.0, 3.0 + 0.5 * tol), point, tol),
            None
        );
        assert_eq!(
            seam_side_hint(Point3::new(1.0, 2.0, 3.0 + 2.0 * tol), point, tol),
            Some(Vec3::new(0.0, 0.0, 3.0 + 2.0 * tol - 3.0))
        );
        let nan = Point3::new(f64::NAN, 2.0, 3.0);
        assert_eq!(seam_side_hint(nan, point, tol), None);
    }

    /// The side check of the cylinders' closed form: a face whose arc leaves the edge's point
    /// the other way round its circle from the contact (the shorter arc to the contact is not
    /// the face's, which may run more than half way round) is not judged from that arc. On the
    /// circle of radius 10 about (0, -10) through the origin (its top), the contact at 60 deg
    /// about the axis lies clockwise of the origin (at 90 deg): the profile leads into a face
    /// whose binormal at the origin is +x (clockwise), not into one whose binormal is -x
    /// (counterclockwise, the long way round to the contact). Likewise on a line, and a
    /// contact at the origin or opposite it names no sense.
    #[test]
    fn the_cylinder_closed_form_judges_only_a_face_on_the_contact_s_side() {
        let circle = Profile::Circle {
            c: (0.0, -10.0),
            radius: 10.0,
            side: 1.0,
        };
        let at = |deg: f64| {
            let a = deg.to_radians();
            (10.0 * det::cos(a), -10.0 + 10.0 * det::sin(a))
        };
        let tol = 1e-9;
        assert!(circle.leads_into(at(60.0), (1.0, 0.0), tol));
        assert!(!circle.leads_into(at(60.0), (-1.0, 0.0), tol));
        assert!(circle.leads_into(at(120.0), (-1.0, 0.0), tol));
        assert!(!circle.leads_into(at(120.0), (1.0, 0.0), tol));
        // the shorter arc to the contact, whichever way the face runs
        let travel = circle.travel(at(60.0), at(60.0), tol).unwrap();
        assert!(
            (travel - 10.0 * 30.0_f64.to_radians()).abs() < 1e-12,
            "{travel}"
        );
        // no sense: the contact at the origin or opposite it
        assert!(!circle.leads_into(at(90.0), (1.0, 0.0), tol));
        assert!(!circle.leads_into(at(270.0), (1.0, 0.0), tol));
        assert!(!circle.leads_into((f64::NAN, 0.0), (1.0, 0.0), tol));
        let line = Profile::Line {
            n: (0.0, 1.0),
            h: 0.0,
        };
        assert!(line.leads_into((3.0, 0.0), (1.0, 0.0), tol));
        assert!(!line.leads_into((3.0, 0.0), (-1.0, 0.0), tol));
        assert!(!line.leads_into((0.0, 0.0), (1.0, 0.0), tol));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
