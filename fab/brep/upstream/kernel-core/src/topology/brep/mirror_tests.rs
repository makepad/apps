
    use super::*;
    use crate::math::det;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::brep::p1;

    #[test]
    fn mirrors_a_box_in_a_plane_through_its_side() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(1.0, 2.0, 3.0), 2.0, 3.0, 4.0).unwrap();
        let vertices = p1::vertices(&b, None).unwrap();
        let before: Vec<Vec3> = vertices
            .iter()
            .map(|&v| b.vertex(v).unwrap().point)
            .collect();
        // the plane x = 2 (normal +X)
        let plane = Axis2Placement::new(Vec3::new(2.0, 0.0, 0.0), Vec3::Y, Vec3::Z);
        mirror(&mut k, &mut b, &plane).unwrap();
        for (&v, p) in vertices.iter().zip(&before) {
            let q = b.vertex(v).unwrap().point;
            assert!((q.x - (4.0 - p.x)).abs() < 1e-12 && q.y == p.y && q.z == p.z);
        }
        // every edge curve follows its vertices
        for e in p1::edges(&b, None).unwrap() {
            let edge = b.edge(e).unwrap();
            let curve = edge.curve.as_ref().unwrap();
            let start = curve.evaluate_point(&k, edge.interval.min()).unwrap();
            let end = curve.evaluate_point(&k, edge.interval.max()).unwrap();
            let on_vertex = |p: Vec3| {
                p1::vertices(&b, None)
                    .unwrap()
                    .iter()
                    .any(|&v| (b.vertex(v).unwrap().point - p).length() < 1e-9)
            };
            assert!(on_vertex(start) && on_vertex(end));
        }
        // a second mirror restores the box
        mirror(&mut k, &mut b, &plane).unwrap();
        for (&v, p) in vertices.iter().zip(&before) {
            assert!((b.vertex(v).unwrap().point - *p).length() < 1e-12);
        }
    }

    /// A reflection proves its trims once, on the move after its last mirror
    /// (tangency-labs/solidcraft#34228). `SmBrep::Transform` takes the reflection in y = 5
    /// (diag(1, −1, 1), translated by 10 along y) apart into a rigid turn, a mirror and a
    /// rigid move. Each rigid move proves every trim it moves covered again
    /// (`cover_moved_trims`), but the mirror removes and makes again every face's UV trims,
    /// so the turn's proof was of trims about to be dropped: every trim was proved twice, and
    /// on an imported part of many curved faces that took most of the seconds the mirror took.
    /// Now only the last move proves them: at most once per trim the box has, and at least
    /// one (the move after the mirror still proves the trims the mirror made).
    #[test]
    fn a_reflection_proves_each_trim_once_after_its_mirror() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(1.0, 2.0, 3.0), 2.0, 3.0, 4.0).unwrap();
        // a mirror in x = 2 (the box's own middle) gives every edge use a UV trim
        let middle = Axis2Placement::new(Vec3::new(2.0, 0.0, 0.0), Vec3::Y, Vec3::Z);
        mirror(&mut k, &mut b, &middle).unwrap();
        let trims = |b: &Brep| -> u64 {
            let mut n = 0;
            for e in p1::edges(b, None).unwrap() {
                for &eu in &b.edge(e).unwrap().edgeuses {
                    n += u64::from(b.edgeuse(eu).unwrap().uv_trim_curve.is_some());
                }
            }
            n
        };
        assert_eq!(trims(&b), 24, "a box's 12 edges, two uses each");
        let vertices = p1::vertices(&b, None).unwrap();
        let before: Vec<Vec3> = vertices
            .iter()
            .map(|&v| b.vertex(v).unwrap().point)
            .collect();
        let matrix = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 10.0, 0.0, 1.0],
        ];
        let proved = k.work_counters.moved_trims_proved();
        transform_matrix(&mut k, &mut b, &matrix, true).unwrap();
        let proved = k.work_counters.moved_trims_proved() - proved;
        assert!(proved > 0 && proved <= trims(&b), "{proved} trim proofs");
        // and the box is its mirror image, valid
        for (&v, p) in vertices.iter().zip(&before) {
            let q = b.vertex(v).unwrap().point;
            assert!(
                (q - Vec3::new(p.x, 10.0 - p.y, p.z)).length() < 1e-12,
                "{q:?} {p:?}"
            );
        }
        assert!(level2_valid(&mut k, &mut b));
    }

    /// A reflection keeps each face's UV domain, as a rotation does. A box (x 6 to 8, y ±0.25,
    /// z 2 to 4.5) less a whole torus (radii 7 and 1 about z, its centre circle at z = 4)
    /// leaves the torus a face over a sliver of its surface; mirrored in y = 0
    /// (`SmBrep::Transform` of diag(1, −1, 1)), its surface is a torus on the torus's NURB
    /// with its control points reflected, in the same parameters, so the face's rectangle is
    /// the same one. `SetSurface` gave it the new surface's whole natural domain.
    #[test]
    fn a_reflection_keeps_each_faces_uv_domain() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::primitive::api_primitives::create_torus;
        use crate::topology::face::p1::calculate_uv_domain_from_uv_trim_curves;

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let block = create_box(&mut k, Vec3::new(6.0, -0.25, 2.0), 2.0, 0.5, 2.5).unwrap();
        let torus = create_torus(&mut k, Vec3::new(0.0, 0.0, 4.0), 7.0, 1.0).unwrap();
        let mut b = boolean_difference(&mut k, block, torus).unwrap();
        let faces = p1::faces(&b, None).unwrap();
        let before: Vec<_> = faces
            .iter()
            .map(|&f| b.face(f).unwrap().uv_domain)
            .collect();
        // the groove's face covers a sliver of its surface
        let narrow = faces.iter().zip(&before).any(|(&f, d)| {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let n = s.natural_uv_domain_with_nurb(&k).unwrap();
            d.size().x < 0.1 * n.size().x
        });
        assert!(narrow, "no face narrower than its surface: {before:?}");
        let volume = brep_volume_default(&k, &mut b, 1e-8).unwrap();

        let matrix = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        transform_matrix(&mut k, &mut b, &matrix, true).unwrap();
        assert!(level2_valid(&mut k, &mut b));
        let mirrored = brep_volume_default(&k, &mut b, 1e-8).unwrap();
        assert!(
            (mirrored - volume).abs() <= 1e-9 * volume,
            "{mirrored} {volume}"
        );
        for (&f, d) in faces.iter().zip(&before) {
            assert_eq!(b.face(f).unwrap().uv_domain, *d, "face {f:?}");
            // and the rectangle holds the face's UV trims, made again on the new surface
            let trims = calculate_uv_domain_from_uv_trim_curves(&k, &mut b, f, true, false, false)
                .unwrap()
                .domain;
            let tol = 1e-9 * d.size().length();
            assert!(
                d.contains_point(trims.min(), tol) && d.contains_point(trims.max(), tol),
                "face {f:?}: trims {trims:?} outside {d:?}"
            );
        }
    }

    /// A whole torus (radii 40 and 12 about z, centred at (10, 0, 4)) mirrored in x = 0
    /// (`SmBrep::Transform` of diag(−1, 1, 1)) is the mirror image torus: its face is held as a
    /// torus, as a mirrored cylinder or sphere keeps its kind, of radii 40 and 12 centred at
    /// (−10, 0, 4), on the same UV domain. The body stays valid, and its volume is the torus's,
    /// 2π² · 40 · 12².
    #[test]
    fn a_reflected_torus_stays_a_torus() {
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::primitive::api_primitives::create_torus;

        let mut k = Kernel::default();
        let mut b = create_torus(&mut k, Vec3::new(10.0, 0.0, 4.0), 40.0, 12.0).unwrap();
        let faces = p1::faces(&b, None).unwrap();
        let before: Vec<_> = faces
            .iter()
            .map(|&f| b.face(f).unwrap().uv_domain)
            .collect();
        let matrix = [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        transform_matrix(&mut k, &mut b, &matrix, true).unwrap();
        for (&f, d) in faces.iter().zip(&before) {
            let face = b.face(f).unwrap();
            let surface = face.surface.as_ref().unwrap();
            let SurfaceKind::Torus(torus) = surface.kind() else {
                panic!("face {f:?} is held as {}", surface.type_string());
            };
            assert!(
                (torus.major_radius() - 40.0).abs() < 1e-9
                    && (torus.minor_radius() - 12.0).abs() < 1e-9,
                "radii {} and {}",
                torus.major_radius(),
                torus.minor_radius()
            );
            let centre = torus.base().position().origin();
            assert!(
                (centre - Vec3::new(-10.0, 0.0, 4.0)).length() < 1e-9,
                "centre {centre:?}"
            );
            assert_eq!(face.uv_domain, *d, "face {f:?}");
        }
        assert!(level2_valid(&mut k, &mut b));
        let volume = brep_volume_default(&k, &mut b, 1e-8).unwrap();
        let want = 2.0 * crate::math::PI * crate::math::PI * 40.0 * 12.0 * 12.0;
        assert!((volume - want).abs() <= 1e-9 * want, "{volume} {want}");
    }

    /// A sheet of one face: the torus of radii `major` and `minor` about the +x axis through
    /// (10, 2, 4), over the major and tube angles of `domain` (degrees).
    fn torus_patch(
        k: &mut Kernel,
        major: f64,
        minor: f64,
        domain: crate::geom::extent2d::Extent2d,
        inside_out: bool,
    ) -> Brep {
        use crate::geom::attribute::AttributeStore;
        use crate::surface::torus::{Torus, TorusOptions};
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        use crate::topology::edge::NotifyEnv;
        use crate::topology::loopuse;
        use crate::topology::topology::NotifyRecords;
        use crate::topology::topology_traverser::Marks;

        let frame = Axis2Placement::new(Vec3::new(10.0, 2.0, 4.0), Vec3::Y, Vec3::Z);
        let options = TorusOptions {
            swap_uv: false,
            inside_out,
            circle_nurb: None,
        };
        let torus =
            Torus::create_canonical(k, &frame, major, minor, options, Some(&domain)).unwrap();
        assert_eq!(torus.inside_out(), inside_out);
        let surface = Surface::from(torus);
        let uv = surface.natural_uv_domain_with_nurb(k).unwrap();
        let tol = crate::geom::tol::USE_DEFAULT;
        let mut b = crate::topology::brep::p3::new_brep(k, tol, tol).unwrap();
        let mut records = NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &loopuse::notify_ref,
        };
        let mut marks = Marks::default();
        let key = |f| loopuse::notify_ref(EntityRef::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &key,
        };
        create_face_from_surface(k, &mut b, Some(surface), &uv, &mut fenv).unwrap();
        b
    }

    /// Mirrors [`torus_patch`] in x = 0: the face keeps its UV domain and at each of its
    /// parameters is at the mirror image of the source's point, and the body is valid.
    fn mirrored_in_x_is_the_mirror_image(k: &mut Kernel, b: &mut Brep) {
        let face = p1::faces(b, None).unwrap()[0];
        let domain = b.face(face).unwrap().uv_domain;
        let samples: Vec<_> = [0.0, 0.3, 0.5, 0.8, 1.0]
            .iter()
            .flat_map(|&u| [0.0, 0.2, 0.55, 1.0].map(|v| domain.evaluate(u, v)))
            .collect();
        let at = |k: &Kernel, b: &Brep| -> Vec<Vec3> {
            let surface = b.face(face).unwrap().surface.as_ref().unwrap();
            samples
                .iter()
                .map(|&uv| surface.evaluate_point(k, uv).unwrap())
                .collect()
        };
        let before = at(k, b);
        let matrix = [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        transform_matrix(k, b, &matrix, true).unwrap();
        assert_eq!(b.face(face).unwrap().uv_domain, domain);
        for (got, p) in at(k, b).iter().zip(&before) {
            let want = Vec3::new(-p.x, p.y, p.z);
            assert!((*got - want).length() < 1e-9, "{got:?}, expected {want:?}");
        }
        assert!(level2_valid(k, b));
    }

    /// A patch of a ring torus whose tube runs against its frame (inside out), neither angle
    /// a full turn and the sweep not starting on the frame's x axis: the mirrored face is held
    /// as the torus of the same radii at the mirrored centre.
    #[test]
    fn a_reflected_inside_out_torus_patch_stays_a_torus() {
        use crate::geom::extent2d::Extent2d;
        let mut k = Kernel::default();
        let domain = Extent2d::from_bounds(20.0, 30.0, 110.0, 140.0);
        let mut b = torus_patch(&mut k, 40.0, 12.0, domain, true);
        assert!(level2_valid(&mut k, &mut b));
        mirrored_in_x_is_the_mirror_image(&mut k, &mut b);
        let face = p1::faces(&b, None).unwrap()[0];
        let surface = b.face(face).unwrap().surface.as_ref().unwrap();
        let SurfaceKind::Torus(torus) = surface.kind() else {
            panic!("the face is held as {}", surface.type_string());
        };
        assert!(
            (torus.major_radius() - 40.0).abs() < 1e-12
                && (torus.minor_radius() - 12.0).abs() < 1e-12
        );
        let position = torus.base().position();
        assert!((position.origin() - Vec3::new(-10.0, 2.0, 4.0)).length() < 1e-12);
        // the axis is against the image of the source's (+x, whose image is -x)
        assert!((position.z_axis() - Vec3::X).length() < 1e-12);
    }

    /// A spindle torus (major radius 1, minor radius 2) over the part of its tube that lies
    /// past the axis from its centre (150 to 210 degrees): the mirrored body is valid and its
    /// face is the mirror image. (The source patch as made here does not itself pass the
    /// Level 2 check, its polar converter's end angles; no claim is made of the mirrored
    /// face's surface kind.)
    #[test]
    fn a_reflected_spindle_torus_patch_is_a_valid_mirror_image() {
        use crate::geom::extent2d::Extent2d;
        let mut k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 150.0, 90.0, 210.0);
        let mut b = torus_patch(&mut k, 1.0, 2.0, domain, false);
        mirrored_in_x_is_the_mirror_image(&mut k, &mut b);
    }

    /// A cylinder of radius 10 and height 100 at x = 50, mirrored in the plane x = 0: its two
    /// end circles stay circles of radius 10 (not the rational B-splines of their NURBs,
    /// WR-21139), and each edge parameter gives the mirror of the point it gave before, so
    /// the edge intervals stay valid. A second mirror gives the source points back.
    #[test]
    fn mirrors_a_cylinder_s_circles_as_circles() {
        use crate::curve::curve::p2::CurveKind;
        use crate::primitive::api_primitives::create_cylinder;
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::new(50.0, 0.0, 0.0), 10.0, 100.0).unwrap();
        let samples = |k: &Kernel, b: &Brep| -> Vec<Vec<Vec3>> {
            p1::edges(b, None)
                .unwrap()
                .iter()
                .map(|&e| {
                    let edge = b.edge(e).unwrap();
                    let (lo, hi) = (edge.interval.min(), edge.interval.max());
                    let curve = edge.curve.as_ref().unwrap();
                    [0.0, 0.2, 0.5, 0.7, 1.0]
                        .iter()
                        .map(|f| curve.evaluate_point(k, lo + f * (hi - lo)).unwrap())
                        .collect()
                })
                .collect()
        };
        let circles = |b: &Brep| -> usize {
            p1::edges(b, None)
                .unwrap()
                .iter()
                .filter(
                    |&&e| match b.edge(e).unwrap().curve.as_ref().unwrap().kind() {
                        CurveKind::Line(_) => false,
                        CurveKind::Ellipse(c) => {
                            assert!(c.is_circle_class() && (c.radius() - 10.0).abs() < 1e-12);
                            true
                        }
                        other => panic!("a curved edge is not a circle: {other:?}"),
                    },
                )
                .count()
        };
        assert_eq!(circles(&b), 2);
        let before = samples(&k, &b);
        // the plane x = 0 (normal +X)
        let plane = Axis2Placement::new(Vec3::ZERO, Vec3::Y, Vec3::Z);
        mirror(&mut k, &mut b, &plane).unwrap();
        assert_eq!(circles(&b), 2);
        for (got, want) in samples(&k, &b).iter().zip(&before) {
            for (q, p) in got.iter().zip(want) {
                let expected = Vec3::new(-p.x, p.y, p.z);
                assert!(
                    (*q - expected).length() < 1e-9,
                    "{q:?}, expected {expected:?}"
                );
            }
        }
        mirror(&mut k, &mut b, &plane).unwrap();
        assert_eq!(circles(&b), 2);
        for (got, want) in samples(&k, &b).iter().zip(&before) {
            for (q, p) in got.iter().zip(want) {
                assert!((*q - *p).length() < 1e-9, "{q:?}, expected {p:?}");
            }
        }
    }

    fn points(b: &Brep) -> Vec<Vec3> {
        p1::vertices(b, None)
            .unwrap()
            .iter()
            .map(|&v| b.vertex(v).unwrap().point)
            .collect()
    }

    fn counts(b: &Brep) -> [usize; 3] {
        [
            p1::faces(b, None).unwrap().len(),
            p1::edges(b, None).unwrap().len(),
            p1::vertices(b, None).unwrap().len(),
        ]
    }

    fn level2_valid(k: &mut Kernel, b: &mut Brep) -> bool {
        crate::topology::brep::validation::standing(k, b)
            .unwrap()
            .check
            .is_valid()
    }

    /// The rotation rows of the goldens' singular matrices (`mat0046`): rows 0 and 1
    /// perpendicular unit vectors, row 2 zero, so `AngleBetween` fails.
    fn rank_two(t: [f64; 3]) -> [[f64; 4]; 4] {
        let (a, c) = (0.3_f64, 0.8_f64);
        let (ca, sa, cc, sc) = (det::cos(a), det::sin(a), det::cos(c), det::sin(c));
        [
            [ca, sa, 0.0, 0.0],
            [-sa * cc, ca * cc, sc, 0.0],
            [0.0, 0.0, 0.0, 0.0],
            [t[0], t[1], t[2], 1.0],
        ]
    }

    #[test]
    fn a_singular_matrix_refuses_a_solid_and_leaves_it_untouched() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(1.0, 2.0, 3.0), 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        let r = transform_matrix(&mut k, &mut b, &rank_two([1.0, -2.0, 0.5]), true);
        assert!(zero_length(&r), "{r:?}");
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [6, 12, 8]);
        assert!(level2_valid(&mut k, &mut b));
    }

    

    #[test]
    fn a_tiny_uniform_scale_refuses_a_solid_it_would_shrink_below_its_tolerances() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        let s = 5e-7;
        let m = [
            [s, 0.0, 0.0, 0.0],
            [0.0, s, 0.0, 0.0],
            [0.0, 0.0, s, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let r = transform_matrix(&mut k, &mut b, &m, true);
        assert!(zero_length(&r), "{r:?}");
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [6, 12, 8]);
    }

    /// A matrix the decomposition cannot take (a NaN entry) fails as
    /// `MatrixNotDecomposed`, keeps the decomposition's error as its cause and takes its
    /// class from it, with status `SM_ERR`; the box is left as it was (review of #21132).
    #[test]
    fn a_matrix_the_decomposition_refuses_keeps_its_error_as_the_cause() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        let m = [
            [f64::NAN, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let e = transform_matrix(&mut k, &mut b, &m, true).unwrap_err();
        let cause = e.cause().expect("the decomposition's error is the cause");
        assert_eq!(cause.operation(), "geom::matrix::Matrix::sv_decompose");
        assert_eq!(cause.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::MatrixNotDecomposed {
                class: crate::error::ErrorKind::InvalidInput
            })
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [6, 12, 8]);
    }

    fn zero_length(r: &Result<()>) -> bool {
        matches!(r, Err(SolidError::InvalidInput { reason, .. }) if *reason == "zero-length vector")
    }

    #[test]
    fn a_degenerate_matrix_upstreams_branch_would_not_reproduce_is_refused() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        // short rows 0 and 1 at 45 degrees: their dot (8.1e-13) passes the branch's
        // absolute test, their cross product fails AngleBetween, and the unit rows'
        // frame would apply a different (valid) map
        let a = 0.9e-6;
        let sheared = [
            [a, 0.0, 0.0, 0.0],
            [a, a, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // row 2 off the cross product of perpendicular short rows 0 and 1
        let off_axis = [
            [1e-7, 0.0, 0.0, 0.0],
            [0.0, 1e-7, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // a non-finite translation
        let mut nan_t = rank_two([0.0; 3]);
        nan_t[3][0] = f64::NAN;
        for m in [sheared, off_axis, nan_t] {
            let r = transform_matrix(&mut k, &mut b, &m, true);
            assert!(zero_length(&r), "{m:?}: {r:?}");
            assert_eq!(points(&b), before);
            assert_eq!(counts(&b), [6, 12, 8]);
        }
    }

    #[test]
    fn a_singular_matrix_maps_a_planar_sheet_to_its_exact_image() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_plane(
            &mut k,
            Vec3::new(0.5, -1.0, 0.0),
            3.0,
            2.0,
        )
        .unwrap();
        let before = points(&b);
        let t = [1.0, -2.0, 0.5];
        let m = rank_two(t);
        transform_matrix(&mut k, &mut b, &m, true).unwrap();
        assert_eq!(counts(&b), [1, 4, 4]);
        let image = |p: Vec3| {
            Vec3::new(
                p.x * m[0][0] + p.y * m[1][0] + p.z * m[2][0] + t[0],
                p.x * m[0][1] + p.y * m[1][1] + p.z * m[2][1] + t[1],
                p.x * m[0][2] + p.y * m[1][2] + p.z * m[2][2] + t[2],
            )
        };
        for (q, p) in points(&b).into_iter().zip(before) {
            assert!((q - image(p)).length() < 1e-12, "{q:?} {:?}", image(p));
        }
        assert!(level2_valid(&mut k, &mut b));
    }

    #[test]
    fn a_degenerate_matrix_with_a_zero_row_is_refused_before_any_copy() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_plane(&mut k, Vec3::ZERO, 3.0, 2.0).unwrap();
        let before = points(&b);
        let mut m = rank_two([0.0; 3]);
        m[1] = [0.0, 0.0, 0.0, 0.0];
        let r = transform_matrix(&mut k, &mut b, &m, true);
        assert!(zero_length(&r), "{r:?}");
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [1, 4, 4]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
