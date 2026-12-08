
    use super::*;
    use crate::geom::attribute::ObjectKey;
    use crate::geom::object::ObjectRef;
    use crate::kernel::KernelOptions;
    use crate::math::det;
    use crate::surface::plane::Plane;
    use crate::topology::{Face, Faceuse, Loopuse, ShellId};

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z))
    }

    #[test]
    fn type_strings_and_kind() {
        assert_eq!(TYPE, 16002);
        assert_eq!(class_type(), TYPE);
        assert_eq!(TYPE_STRING, "SmFace_TYPE");
        assert_eq!(CLASS_STRING, "SmFace");
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(topo::TYPE));
        assert!(!is_kind_of(16005));
    }

    #[test]
    fn accessors_on_a_bare_face() {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        assert!(surface(&b, f).unwrap().is_none());
        assert_eq!(rectangular_trim(&b, f).unwrap(), UNSURE);
        assert_eq!(tolerance(&b, f).unwrap(), 0.0);
        assert_eq!(faceuses(&b, f).unwrap(), (None, None));
        assert!(loops(&b, f, false, None).unwrap().is_empty());
        let d = Extent2d::from_bounds(0.0, 1.0, 2.0, 3.0);
        set_uv_domain(&mut b, f, &d).unwrap();
        assert_eq!(uv_domain(&b, f).unwrap(), d);
        assert!(uv_domain(&b, FaceId::from_index(9)).is_err());
    }

    #[test]
    fn faceuses_and_loops() {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        let l0 = b
            .add_loop_record(crate::topology::Loop {
                face: f,
                edges: Vec::new(),
                loopuse: Some(LoopuseId::from_index(0)),
            })
            .unwrap();
        let l1 = b
            .add_loop_record(crate::topology::Loop {
                face: f,
                edges: Vec::new(),
                loopuse: Some(LoopuseId::from_index(1)),
            })
            .unwrap();
        let fu0 = b
            .add_faceuse_record(Faceuse {
                face: Some(f),
                mate: Some(FaceuseId::from_index(1)),
                orientation: OrientType::Same,
                loopuses: vec![LoopuseId::from_index(0), LoopuseId::from_index(1)],
                ..Faceuse::default()
            })
            .unwrap();
        let fu1 = b
            .add_faceuse_record(Faceuse {
                face: Some(f),
                mate: Some(fu0),
                orientation: OrientType::Opposite,
                ..Faceuse::default()
            })
            .unwrap();
        for l in [l0, l1] {
            b.add_loopuse_record(Loopuse {
                faceuse: Some(fu0),
                loop_: Some(l),
                ..Loopuse::default()
            })
            .unwrap();
        }
        set_faceuse(&mut b, f, Some(fu0)).unwrap();
        assert_eq!(faceuses(&b, f).unwrap(), (Some(fu0), Some(fu1)));
        assert_eq!(upward_faceuse(&b, f).unwrap(), Some(fu0));
        assert_eq!(loops(&b, f, false, None).unwrap(), vec![l0, l1]);
        assert_eq!(outer_loops(&b, f).unwrap(), vec![l0]);
        assert_eq!(
            loops(&b, f, true, Some(&[l1, l0, l1])).unwrap(),
            vec![l1, l0, l1]
        );
    }

    #[test]
    fn seam_crossing() {
        let dom = Extent2d::from_bounds(0.0, 0.0, 2.0, 4.0);
        let mut uv1 = Point2::new(1.95, 1.0);
        let mut shift = Vec2::new(0.0, 0.0);
        assert!(check_seam_crossing(
            &mut uv1,
            Point2::new(0.05, 1.0),
            &dom,
            true,
            false,
            &mut shift
        ));
        assert_eq!(shift, Vec2::new(2.0, 0.0));
        assert!((uv1.x - -0.05).abs() < 1e-15);
        let mut uv1 = Point2::new(1.0, 0.1);
        assert!(check_seam_crossing(
            &mut uv1,
            Point2::new(1.0, 3.9),
            &dom,
            true,
            true,
            &mut shift
        ));
        assert_eq!(shift, Vec2::new(2.0, -4.0));
        assert!(!check_seam_crossing(
            &mut uv1,
            Point2::new(1.0, 4.0),
            &dom,
            true,
            true,
            &mut shift
        ));
        // closed in neither direction: no seam is crossed (upstream's SM_SUCCESS reads
        // as true, WR-87)
        assert!(!check_seam_crossing(
            &mut uv1,
            Point2::new(9.0, 9.0),
            &dom,
            false,
            false,
            &mut shift
        ));
    }

    #[test]
    fn seam_crossing_unclosed_returns_false() {
        let dom = Extent2d::from_bounds(0.0, 0.0, 2.0, 4.0);
        let mut uv1 = Point2::new(1.0, 1.0);
        let mut shift = Vec2::new(0.0, 0.0);

        // When closed in neither direction, returns false and applies no shift
        assert!(!check_seam_crossing(
            &mut uv1,
            Point2::new(9.0, 9.0),
            &dom,
            false,
            false,
            &mut shift
        ));
        assert_eq!(shift, Vec2::new(0.0, 0.0));
        assert_eq!(uv1, Point2::new(1.0, 1.0));

        // When closed in U, a seam crossing is still found
        let mut uv1_u = Point2::new(1.95, 1.0);
        let mut shift_u = Vec2::new(0.0, 0.0);
        assert!(check_seam_crossing(
            &mut uv1_u,
            Point2::new(0.05, 1.0),
            &dom,
            true,
            false,
            &mut shift_u
        ));
        assert_eq!(shift_u, Vec2::new(2.0, 0.0));
        assert!((uv1_u.x - -0.05).abs() < 1e-15);
    }

    #[test]
    fn precise_property_layout() {
        let l = PrecisePropertyLayout::new(PPF_ALL);
        assert_eq!(l.area, 2);
        assert_eq!(l.volume, 3);
        assert_eq!(l.moments, [4, 7, 10, 13, 16, 19, 22, 25]);
        assert_eq!(l.num_components, 27);
        let l = PrecisePropertyLayout::new(PPF_VOLUME | PPF_AREA_FIRST_MOMENTS);
        assert_eq!((l.area, l.volume, l.num_components), (0, 2, 5));
        assert_eq!(l.moments, [3, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn iso_curve_integrand_on_a_plane() {
        let p = Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let lay = PrecisePropertyLayout::new(PPF_ALL);
        let k = Kernel::default();
        let e = OdeIsoCurveLength::new(&k, &p, 0.5, Vec3::ZERO, 0.0, &lay);
        let mut d = vec![9.0; lay.num_components + 1];
        e.evaluate(0.25, &mut d).unwrap();
        assert_eq!(d[0], 0.0);
        assert_eq!(d[1], 1.0);
        assert_eq!(d[lay.area], 1.0);
        assert_eq!(d[lay.volume], 2.0);
        // too short an array
        let mut short = vec![0.0; 3];
        assert!(e.evaluate(0.25, &mut short).is_err());
        // a thick face integrates its two offsets at +-thickness/2: twice the area
        let thick = OdeIsoCurveLength::new(&k, &p, 0.5, Vec3::ZERO, 0.1, &lay);
        thick.evaluate(0.25, &mut d).unwrap();
        assert_eq!(d[lay.area], 2.0);
    }

    #[test]
    fn rescue_surface_owner_restores() {
        let mut s = plane();
        let owner = ObjectRef {
            type_code: TYPE,
            key: ObjectKey(7),
        };
        s.set_owner(Some(owner));
        let rescue = RescueSurfaceOwner::new(&s);
        s.set_owner(None);
        rescue.restore(&mut s);
        assert_eq!(s.owner(), Some(owner));
    }

    #[test]
    fn points_in_a_rectangular_face() {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b
            .add_face_record(Face {
                surface: Some(plane()),
                uv_domain: Extent2d::from_bounds(0.0, 0.0, 1.0, 2.0),
                rectangular_trim: 1,
                ..Face::new(ShellId::from_index(0))
            })
            .unwrap();
        let _ = s;
        let mut k = Kernel::default();
        let r = points_in_face(&mut k, &mut b, f, 1).unwrap();
        // one point: the centre of [0, 1] x [0, 2] (WR-86; upstream's 1/3 in u comes from
        // the search count's column increment)
        assert_eq!(r.uv, vec![Point2::new(0.5, 1.0)]);
        assert_eq!(r.pv.len(), 2);
        assert_eq!(r.pv[1], Vec3::Z);
        let r = points_in_face(&mut k, &mut b, f, 7).unwrap();
        assert_eq!(r.uv.len(), 7);
        assert!(points_in_face(&mut k, &mut b, f, MAX_POINTS_IN_FACE + 1).is_err());
        assert!(points_in_face(&mut k, &mut b, f, 0).unwrap().uv.is_empty());
        set_uv_domain(&mut b, f, &Extent2d::from_bounds(0.0, 0.0, 0.0, 1.0)).unwrap();
        assert!(points_in_face(&mut k, &mut b, f, 1).is_err());
    }

    fn rectangular_face(bounds: (f64, f64, f64, f64)) -> (Brep, FaceId) {
        let mut b = Brep::new();
        let _ = b.add_shell().unwrap();
        let f = b
            .add_face_record(Face {
                surface: Some(plane()),
                uv_domain: Extent2d::from_bounds(bounds.0, bounds.1, bounds.2, bounds.3),
                rectangular_trim: 1,
                ..Face::new(ShellId::from_index(0))
            })
            .unwrap();
        (b, f)
    }

    fn assert_inside(bounds: (f64, f64, f64, f64), uv: Point2) {
        assert!(
            uv.x >= bounds.0 && uv.x <= bounds.2 && uv.y >= bounds.1 && uv.y <= bounds.3,
            "{uv:?} outside {bounds:?}"
        );
    }

    #[test]
    fn points_in_face_samples_from_the_domain() {
        let bounds = (3.0, -7.0, 4.0, -6.5);
        let (mut b, f) = rectangular_face(bounds);

        // count 1 is the centre of the domain, in u and v (upstream's fractions from
        // zero gave (1/3, 0.25), outside it; WR-86)
        let mut k = Kernel::default();
        let r = points_in_face(&mut k, &mut b, f, 1).unwrap();
        assert_eq!(r.uv, vec![Point2::new(3.5, -6.75)]);
        // The plane's frame gives the world point (-v, u, 0).
        assert_eq!(r.pv, vec![Point3::new(6.75, 3.5, 0.0), Vec3::Z]);

        // a negative-u, positive-v domain samples its centre too
        let (mut b, f) = rectangular_face((-4.0, 3.0, -3.0, 4.0));
        let mut k = Kernel::default();
        let r = points_in_face(&mut k, &mut b, f, 1).unwrap();
        assert_eq!(r.uv, vec![Point2::new(-3.5, 3.5)]);
        assert_eq!(r.pv, vec![Point3::new(-3.5, -3.5, 0.0), Vec3::Z]);

        // zero origin: the centre of [0, 1] x [0, 2]
        let (mut b, f) = rectangular_face((0.0, 0.0, 1.0, 2.0));
        let mut k = Kernel::default();
        let r = points_in_face(&mut k, &mut b, f, 1).unwrap();
        assert_eq!(r.uv, vec![Point2::new(0.5, 1.0)]);
        assert_eq!(r.pv, vec![Point3::new(-1.0, 0.5, 0.0), Vec3::Z]);

        // seven points: seven columns at min u + (i + 1) * u length / 8, each
        // row at min v + v length / 2 plus its dither
        let (mut b, f) = rectangular_face(bounds);
        let mut k = Kernel::default();
        let r = points_in_face(&mut k, &mut b, f, 7).unwrap();
        assert_eq!(r.uv.len(), 7);
        for (i, uv) in r.uv.iter().enumerate() {
            assert_eq!(uv.x, 3.0 + (i + 1) as f64 / 8.0);
            assert_inside(bounds, *uv);
            assert_eq!(r.pv[2 * i], Point3::new(-uv.y, uv.x, 0.0));
            assert_eq!(r.pv[2 * i + 1], Vec3::Z);
        }

        // one draw per point, as upstream's rand() per point, from the start of the seed's
        // sequence: point i is its grid point moved by dither i of that sequence, one row
        // of height v length / 2
        let opts = KernelOptions {
            seed: 12_345,
            ..KernelOptions::default()
        };
        let mut sampled = Kernel::new(&opts);
        let r = points_in_face(&mut sampled, &mut b, f, 7).unwrap();
        let dithers = dithers_of(12_345, 7);
        assert_eq!(r.uv.len(), 7);
        for (uv, d) in r.uv.iter().zip(&dithers) {
            assert_eq!(uv.y, (-7.0 + 0.25) + d * 0.25);
        }
        // each dither lies within 1/2.4 of a row either way, and they are not all one value
        // (the samples leave the row's centre line by different amounts)
        assert!(dithers.iter().all(|d| d.abs() <= 1.0 / 2.4));
        assert!(dithers.windows(2).all(|w| w[0] != w[1]));
        assert_eq!(
            sampled.seed, 12_345,
            "sampling leaves the seed as configured"
        );
    }

    /// The first `n` dithers of `seed`'s sequence, by `GetPointsInFace`'s formula:
    /// `(rand() - RAND_MAX/2) / (1.2*RAND_MAX)` with `rand()` a uniform integer in
    /// `[0, RAND_MAX]` made from one draw.
    fn dithers_of(seed: u64, n: usize) -> Vec<f64> {
        let mut rng = Rng::new(seed);
        (0..n)
            .map(|_| {
                let r = (rng.next_f64() * 2_147_483_648.0).floor();
                (r - 1_073_741_823.0) / (1.2 * 2_147_483_647.0)
            })
            .collect()
    }

    /// The points are a function of the face, the count and the seed: a second identical
    /// call gives the same points bit for bit, on the same kernel and on a kernel that
    /// sampled another face first; another seed gives other dithers. (Seven points on a
    /// rectangular face of a plane, one per column, each dithered in v.)
    #[test]
    fn points_in_face_repeats_its_points_whatever_was_sampled_before() {
        let bounds = (3.0, -7.0, 4.0, -6.5);
        let (mut b, f) = rectangular_face(bounds);
        let mut k = Kernel::default();
        let first = points_in_face(&mut k, &mut b, f, 7).unwrap();
        let second = points_in_face(&mut k, &mut b, f, 7).unwrap();
        assert_eq!(first.uv, second.uv);
        assert_eq!(first.pv, second.pv);

        // a kernel with a history: other counts on another face first
        let mut used = Kernel::default();
        let (mut other, of) = rectangular_face((0.0, 0.0, 1.0, 2.0));
        for count in [3, 7, 31] {
            points_in_face(&mut used, &mut other, of, count).unwrap();
        }
        let later = points_in_face(&mut used, &mut b, f, 7).unwrap();
        assert_eq!(first.uv, later.uv);
        assert_eq!(first.pv, later.pv);

        // the default seed's dithers, by the definition
        let dithers = dithers_of(Rng::DEFAULT_SEED, 7);
        for (uv, d) in first.uv.iter().zip(&dithers) {
            assert_eq!(uv.y, (-7.0 + 0.25) + d * 0.25);
        }

        // the seed still decides the dithers
        let mut seeded = Kernel::new(&KernelOptions {
            seed: 7,
            ..KernelOptions::default()
        });
        let other_seed = points_in_face(&mut seeded, &mut b, f, 7).unwrap();
        assert!(first
            .uv
            .iter()
            .zip(&other_seed.uv)
            .all(|(a, b)| a.x == b.x && a.y != b.y));
    }

    /// Face uses that share one call's generator, as the inner-shell tests' do, take
    /// successive draws: a second face of the same shape and domain is not sampled at the
    /// first one's relative places, but at the next draws of the seed's sequence, and the
    /// whole sequence of samples repeats bit for bit from a fresh generator.
    #[test]
    fn face_uses_sharing_a_generator_take_successive_draws() {
        let bounds = (3.0, -7.0, 4.0, -6.5);
        let (mut b, f) = rectangular_face(bounds);
        let (mut b2, f2) = rectangular_face(bounds);
        let mut k = Kernel::default();

        let mut rng = k.seeded_rng();
        let first = points_in_face_drawing(&mut k, &mut b, f, 3, &mut rng).unwrap();
        let second = points_in_face_drawing(&mut k, &mut b2, f2, 3, &mut rng).unwrap();

        // three columns at min u + (i + 1) / 4, one row at min v + v length / 2, the first
        // face dithered by draws 0..3 and the second by draws 3..6
        let dithers = dithers_of(Rng::DEFAULT_SEED, 6);
        for (i, (uv, d)) in first.uv.iter().zip(&dithers[..3]).enumerate() {
            assert_eq!(uv.x, 3.0 + (i + 1) as f64 / 4.0);
            assert_eq!(uv.y, (-7.0 + 0.25) + d * 0.25);
        }
        for (i, (uv, d)) in second.uv.iter().zip(&dithers[3..]).enumerate() {
            assert_eq!(uv.x, 3.0 + (i + 1) as f64 / 4.0);
            assert_eq!(uv.y, (-7.0 + 0.25) + d * 0.25);
        }
        // the same face sampled at other relative places in each column
        assert!(first
            .uv
            .iter()
            .zip(&second.uv)
            .all(|(a, c)| a.x == c.x && a.y != c.y));
        // the first face's points are those of a call of its own
        assert_eq!(first.uv, points_in_face(&mut k, &mut b, f, 3).unwrap().uv);

        // the whole sequence again, from a fresh generator, after other sampling
        points_in_face(&mut k, &mut b2, f2, 31).unwrap();
        let mut again = k.seeded_rng();
        let first_again = points_in_face_drawing(&mut k, &mut b, f, 3, &mut again).unwrap();
        let second_again = points_in_face_drawing(&mut k, &mut b2, f2, 3, &mut again).unwrap();
        assert_eq!(first.pv, first_again.pv);
        assert_eq!(second.pv, second_again.pv);
    }

    #[test]
    fn points_in_face_boundary_counts() {
        let bounds = (3.0, -7.0, 4.0, -6.5);
        let (mut b, f) = rectangular_face(bounds);
        let opts = KernelOptions {
            seed: 7,
            ..KernelOptions::default()
        };
        // (count, rows per column): 30 points are one row of 30 columns, 31 points two
        // rows of which the last column is cut short
        for (count, rows) in [(30u64, 1usize), (31, 2)] {
            let mut sampled = Kernel::new(&opts);
            let r = points_in_face(&mut sampled, &mut b, f, count).unwrap();
            assert_eq!(r.uv.len(), count as usize);
            for uv in &r.uv {
                assert_inside(bounds, *uv);
            }
            // one draw per point, in order, from the start of the seed's sequence: point n
            // (row n % rows of its column) is its grid point moved by dither n
            let v_inc = 0.5 / (rows + 1) as f64;
            let dithers = dithers_of(7, count as usize);
            for (n, (uv, d)) in r.uv.iter().zip(&dithers).enumerate() {
                let v = -7.0 + (n % rows + 1) as f64 * v_inc;
                assert_eq!(uv.y, v + d * v_inc, "point {n} of {count}");
            }
        }

        // a domain far from the origin: each column is one product and one sum from the
        // minimum, so none is carried past the maximum (a running sum from 2^53 in steps
        // of 32/31 rounds to multiples of 2 and leaves the domain from column 15)
        let far = (9_007_199_254_740_992.0, 0.0, 9_007_199_254_741_024.0, 1.0);
        let (mut b_far, f_far) = rectangular_face(far);
        let mut k = Kernel::new(&opts);
        let r = points_in_face(&mut k, &mut b_far, f_far, 30).unwrap();
        assert_eq!(r.uv.len(), 30);
        for uv in &r.uv {
            assert_inside(far, *uv);
            assert!(uv.x < far.2, "{uv:?} on the domain's maximum");
        }

        // 31 points still fill only 16 of the 30 columns: the row planner is unchanged
        let mut k = Kernel::default();
        let r = points_in_face(&mut k, &mut b, f, 31).unwrap();
        let xs: Vec<f64> = r.uv.iter().map(|p| p.x).collect();
        let columns = 1 + xs.windows(2).filter(|w| w[0] != w[1]).count();
        assert_eq!(columns, 16);
    }

    #[test]
    fn internal_point_needs_surface_and_owner() {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        let k = Kernel::default();
        assert_eq!(
            calculate_an_internal_point(&k, &mut b, f)
                .err()
                .and_then(|e| e.upstream_status()),
            Some(SM_ERR)
        );
        b.face_mut(f).unwrap().surface = Some(plane());
        assert_eq!(
            calculate_an_internal_point(&k, &mut b, f)
                .err()
                .and_then(|e| e.upstream_status()),
            Some(SM_ERR)
        );
        b.face_mut(f)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .set_owner(Some(ObjectRef {
                type_code: TYPE,
                key: ObjectKey(1),
            }));
        // the surface carries the face tolerance, as every owner rebind of a B-rep
        // face gives it
        b.sync_face_surface_tolerance(f).unwrap();
        // no loops: no line interval classifies into the face (the line statuses are
        // ignored; the trimmed cache of a face domain no edge use grew cannot be built,
        // and the classification falls back to the plain cache, as upstream's
        // smsurf_GetSurfaceCache does), so the final SM_ERR
        assert_eq!(
            calculate_an_internal_point(&k, &mut b, f)
                .err()
                .and_then(|e| e.upstream_status()),
            Some(SM_ERR)
        );
    }

    #[test]
    fn curves_from_face_need_a_kind() {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        let k = Kernel::default();
        assert!(create_curves_from_face(&k, &mut b, f, OrientType::Same, false, false).is_err());
        assert!(matches!(
            create_curves_from_face(&k, &mut b, f, OrientType::Same, true, false),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn trimming_skips_missing_and_degenerate_curves() {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        b.face_mut(f).unwrap().surface = Some(plane());
        b.face_mut(f).unwrap().uv_domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let k = Kernel::default();
        let uv = [None];
        let r =
            create_curves_by_trimming(&k, &mut b, f, None, None, Some(&uv), true, true).unwrap();
        assert_eq!(r.curves_3d.map(|v| v.len()), Some(0));
        assert_eq!(r.uv_curves.map(|v| v.len()), Some(0));
        let line = Curve::from(
            BSplineCurve::create_line_segment(2, Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0)).unwrap(),
        );
        let uv = [Some(line)];
        // a face without loops: CurveOnClassify's status
        let r = create_curves_by_trimming(&k, &mut b, f, Some(1.0), None, Some(&uv), false, true);
        assert!(
            matches!(&r, Err(e) if e.upstream_status().is_some()),
            "{r:?}"
        );
        assert!(create_curves_by_trimming(&k, &mut b, f, None, None, None, true, false).is_err());
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct H(u32);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Vertex
        }
    }

    struct NoGeometry;

    impl ClassGeometry<H> for NoGeometry {
        fn curve(&self, _o: H) -> Option<&Curve> {
            None
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            None
        }
    }

    /// A box whose first self-holding UV trim is replaced by a three-span line that
    /// overshoots its vertex by 1e-3, after `fix_uv_trim_curves`: the trim before and
    /// after, whether its edge use runs `Same`, and the vertex's UV point.
    fn fix_overshooting_trim() -> (Curve, Curve, bool, Point3) {
        use crate::nurbs::math::CPoint;
        let k = &mut Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 10.0, 10.0)
            .unwrap();
        // the first edge use holding its own UV trim curve, with its loop neighbour
        let eu = b
            .edgeuses()
            .ids()
            .find(|&e| matches!(eu1::uv_trim_curve(&b, e), Ok((Some(_), Some(h))) if h == e))
            .unwrap();
        let prev = eu1::cw_edgeuse(&b, eu).unwrap().unwrap();
        let vu = eu1::vertexuse(&b, eu).unwrap().unwrap();
        let v = b.vertexuse(vu).unwrap().vertex.unwrap();
        let f = eu1::face(&b, eu).unwrap().unwrap();
        let dom = uv_domain(&b, f).unwrap();

        // replace the trim by a three-span line that overshoots the vertex by `gap`
        let ivl = held_curve(&b, eu).unwrap().natural_interval();
        let (t0, t1) = (ivl.min(), ivl.max());
        let same = eu1::orientation(&b, eu).unwrap() == OrientType::Same;
        let (tv, tf) = if same { (t0, t1) } else { (t1, t0) };
        let at_vertex = held_curve(&b, eu).unwrap().evaluate_point(k, tv).unwrap();
        let far = held_curve(&b, eu).unwrap().evaluate_point(k, tf).unwrap();
        let gap = 1e-3;
        let dir = (at_vertex - far) * (1.0 / at_vertex.distance(far));
        let overshoot = at_vertex + dir * gap;
        let (start, end) = if same {
            (overshoot, far)
        } else {
            (far, overshoot)
        };
        let lerp = |s: f64| start + (end - start) * s;
        let pw: Vec<CPoint> = [0.0, 0.25, 0.75, 1.0]
            .iter()
            .map(|&s| {
                let p = lerp(s);
                CPoint::new(p.x, p.y, 0.0, 1.0)
            })
            .collect();
        let dt = t1 - t0;
        let u = [t0, t0, t0 + dt / 3.0, t0 + 2.0 * dt / 3.0, t1, t1];
        *held_curve_mut(&mut b, eu).unwrap() =
            Curve::from(BSplineCurve::from_data(2, 3, 5, 1, &pw, &u).unwrap());

        let before = held_curve(&b, eu).unwrap().clone();
        let fixed = fix_uv_trim_curves(k, &mut b, eu, prev, v, 1e-5, gap, &dom).unwrap();
        assert!(fixed);
        let after = held_curve(&b, eu).unwrap().clone();
        (before, after, same, at_vertex)
    }

    /// With "Certify geometry" off, a trim's sampled distance from its edge is what the trim
    /// shows: none for a box's own trims, which lie on their edges.
    #[test]
    fn a_sampled_trim_gap_sees_what_the_trim_shows() {
        let k = &Kernel::default();
        let b = crate::primitive::api_primitives::create_box(
            &mut Kernel::default(),
            Point3::ZERO,
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let mut seen_any = false;
        for eu in b.edgeuses().ids() {
            let Ok((Some(trim), _)) = eu1::uv_trim_curve(&b, eu) else {
                continue;
            };
            let seen = crate::topology::edgeuse::p3::sampled_trim_gap(k, &b, eu, trim)
                .unwrap()
                .unwrap();
            assert!(seen < 1e-9, "a box's own trim is on its edge: {seen:e}");
            seen_any = true;
        }
        assert!(seen_any);
    }

    /// With "Certify geometry" off, `fix_uv_trim_curves` closing a trim's overshoot past its
    /// vertex (1e-3, far past the 1e-5 tolerance, and 1e-6, within it) leaves the edge tolerance
    /// the certified fix leaves, bit for bit.
    #[test]
    fn an_uncertified_trim_fix_keeps_the_tolerance_the_proof_keeps() {
        use crate::nurbs::math::CPoint;
        let fix = |certify: bool, gap: f64| {
            let k = &mut Kernel::default();
            k.certify_geometry = certify;
            let mut b =
                crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 10.0, 10.0)
                    .unwrap();
            let eu = b
                .edgeuses()
                .ids()
                .find(|&e| matches!(eu1::uv_trim_curve(&b, e), Ok((Some(_), Some(h))) if h == e))
                .unwrap();
            let prev = eu1::cw_edgeuse(&b, eu).unwrap().unwrap();
            let vu = eu1::vertexuse(&b, eu).unwrap().unwrap();
            let v = b.vertexuse(vu).unwrap().vertex.unwrap();
            let f = eu1::face(&b, eu).unwrap().unwrap();
            let dom = uv_domain(&b, f).unwrap();
            let ivl = held_curve(&b, eu).unwrap().natural_interval();
            let (t0, t1) = (ivl.min(), ivl.max());
            let same = eu1::orientation(&b, eu).unwrap() == OrientType::Same;
            let (tv, tf) = if same { (t0, t1) } else { (t1, t0) };
            let at_vertex = held_curve(&b, eu).unwrap().evaluate_point(k, tv).unwrap();
            let far = held_curve(&b, eu).unwrap().evaluate_point(k, tf).unwrap();
            let dir = (at_vertex - far) * (1.0 / at_vertex.distance(far));
            let overshoot = at_vertex + dir * gap;
            let (start, end) = if same {
                (overshoot, far)
            } else {
                (far, overshoot)
            };
            let pw: Vec<CPoint> = [0.0, 0.25, 0.75, 1.0]
                .iter()
                .map(|&s| {
                    let p = start + (end - start) * s;
                    CPoint::new(p.x, p.y, 0.0, 1.0)
                })
                .collect();
            let dt = t1 - t0;
            let u = [t0, t0, t0 + dt / 3.0, t0 + 2.0 * dt / 3.0, t1, t1];
            *held_curve_mut(&mut b, eu).unwrap() =
                Curve::from(BSplineCurve::from_data(2, 3, 5, 1, &pw, &u).unwrap());
            assert!(fix_uv_trim_curves(k, &mut b, eu, prev, v, 1e-5, gap, &dom).unwrap());
            let e = eu1::edge(&b, eu).unwrap().unwrap();
            b.edge(e).unwrap().tolerance.to_bits()
        };
        for gap in [1e-3, 1e-6] {
            assert_eq!(fix(false, gap), fix(true, gap), "gap {gap:e}");
        }
    }

    /// #959/#570 (WR-255): closing a corner's UV gap moves only the trim's end control
    /// point: same knots, interior control points untouched. Upstream cut the trim at the
    /// vertex's drop point and stretched it back over its interval, so its interior knots
    /// slid; on default flags since the flag's retirement (#18924).
    #[test]
    fn issue_959_fix_uv_trim_curves_keeps_interior_parameters() {
        let (before, after, same, at_vertex) = fix_overshooting_trim();
        let (CurveKind::BSpline(c0), CurveKind::BSpline(c1)) = (before.kind(), after.kind()) else {
            panic!("UV trim curve is no longer a B-spline");
        };
        // same knots: no parameter moved
        assert_eq!(c0.knots(None).unwrap(), c1.knots(None).unwrap());
        // interior control points untouched, the vertex end moved onto the vertex
        let (p0, p1) = (c0.control_points().unwrap(), c1.control_points().unwrap());
        assert_eq!(p0.get(1..3), p1.get(1..3));
        let moved = if same { p1.first() } else { p1.last() }.unwrap();
        let moved = Point3::new(moved.x, moved.y, 0.0);
        assert!(
            moved.distance(at_vertex) < 1e-12,
            "{moved:?} vs {at_vertex:?}"
        );
    }

    /// A straight cubic UV trim along u from the origin in two Bezier pieces (knot
    /// multiplicities 4, 3, 4), the layout of the imported trim of #14257: three control
    /// legs `short`, then three legs `long`. With `weights` it is rational; `reversed`
    /// lists the control points from the far end, so the short piece is at the end.
    fn two_piece_trim(short: f64, long: f64, weights: Option<[f64; 7]>, reversed: bool) -> Curve {
        use crate::nurbs::math::{CPoint, NOW};
        let mut x = vec![0.0];
        for leg in [short, short, short, long, long, long] {
            x.push(x.last().unwrap() + leg);
        }
        let mut pw: Vec<CPoint> = x
            .iter()
            .enumerate()
            .map(|(i, &x)| match weights {
                Some(w) => CPoint::new(x * w[i], 0.0, 0.0, w[i]),
                None => CPoint::new(x, 0.0, 0.0, NOW),
            })
            .collect();
        let mut u = [0.0, 0.0, 0.0, 0.0, 0.01, 0.01, 0.01, 1.0, 1.0, 1.0, 1.0];
        if reversed {
            pw.reverse();
            u = [0.0, 0.0, 0.0, 0.0, 0.99, 0.99, 0.99, 1.0, 1.0, 1.0, 1.0];
        }
        Curve::from(BSplineCurve::from_data(2, 6, 10, 3, &pw, &u).unwrap())
    }

    /// The Euclidean control points of a B-spline UV trim.
    fn polygon(c: &Curve) -> Vec<Point3> {
        let CurveKind::BSpline(c) = c.kind() else {
            panic!("UV trim curve is not a B-spline");
        };
        c.control_polygon().unwrap().0
    }

    /// The curvature of a B-spline UV trim at `t`.
    fn curvature(c: &Curve, t: f64, from_left: bool) -> f64 {
        let CurveKind::BSpline(c) = c.kind() else {
            panic!("UV trim curve is not a B-spline");
        };
        let d = c.evaluate(t, 2, from_left, false).unwrap();
        (d[1].x * d[2].y - d[1].y * d[2].x).abs() / det::powi(d[1].length(), 3)
    }

    /// The angle from `a` to `b`, both in the UV plane.
    fn turn(a: Vec3, b: Vec3) -> f64 {
        det::atan2(a.x * b.y - a.y * b.x, a.dot(b)).abs()
    }

    /// #14257: an end 1e-4 beside its vertex, at end control legs of 4e-5. Upstream's move
    /// of the end control point alone turns the end leg by 68 degrees. Spread, the move
    /// stops at the first control point past the short piece (0.01572 along the polygon,
    /// over 20 gaps): the four control points before it take the closed-form shares, every
    /// leg before it turns by `atan(g / d_j)`, the trim stays tangent-continuous at its
    /// triple knot and within the gap of the old trim, and its radius of curvature is
    /// nowhere below `1.5 L d_j / g` (the second piece is `y = a (1 - s)^3` over
    /// `x' = 3 L` with `a = g L / d_j`).
    #[test]
    fn issue_14257_an_end_move_longer_than_the_end_leg_is_spread() {
        let (s, l, g) = (4e-5, 0.0156, 1e-4);
        let before = two_piece_trim(s, l, None, false);
        let mut after = before.clone();
        edit_end_point(&mut after, Point3::new(0.0, g, 0.0), true, None, None).unwrap();
        let (p0, p1) = (polygon(&before), polygon(&after));

        // the shares, and the control points from the stop on untouched
        let d = [0.0, s, 2.0 * s, 3.0 * s];
        let d_j = 3.0 * s + l;
        assert_eq!(p1[0], Point3::new(0.0, g, 0.0));
        for i in 0..4 {
            let want = Point3::new(p0[i].x, g * (1.0 - d[i] / d_j), 0.0);
            assert!(p1[i].distance(want) < 1e-15, "{i}: {:?} vs {want:?}", p1[i]);
        }
        assert_eq!(p0[4..], p1[4..]);

        // every leg before the stop turns by atan(g / d_j): 0.36 degrees
        for i in 0..4 {
            let angle = turn(p0[i + 1] - p0[i], p1[i + 1] - p1[i]);
            assert!(
                (angle - det::atan(g / d_j)).abs() < 1e-9,
                "leg {i}: {angle}"
            );
        }
        // tangent-continuous at the triple knot
        let (into, out) = (p1[3] - p1[2], p1[4] - p1[3]);
        assert!(turn(into, out) < 1e-12, "{}", turn(into, out));

        // within the gap of the old trim, and no small radius of curvature
        let radius_bound = 1.5 * l * d_j / g;
        let mut largest = curvature(&after, 0.01, false).max(curvature(&after, 0.01, true));
        for i in 0..=1000 {
            let t = f64::from(i) / 1000.0;
            let (CurveKind::BSpline(c0), CurveKind::BSpline(c1)) = (before.kind(), after.kind())
            else {
                panic!("UV trim curve is not a B-spline");
            };
            let moved = c0
                .evaluate_point(t)
                .unwrap()
                .distance(c1.evaluate_point(t).unwrap());
            assert!(moved <= g, "t {t}: moved {moved}");
            largest = largest.max(curvature(&after, t, i == 1000));
        }
        assert!(
            1.0 / largest >= radius_bound * (1.0 - 1e-9) && 1.0 / largest <= radius_bound * 1.001,
            "radius {} vs {radius_bound}",
            1.0 / largest
        );
    }

    /// #14257: an end move of a 20th of the end leg or less, or of nothing, is upstream's:
    /// the end control point alone, the others bit for bit as they were.
    #[test]
    fn issue_14257_an_end_move_small_against_the_end_leg_is_upstream_s() {
        let s = 4e-5;
        for g in [s / 32.0, 0.0] {
            let before = two_piece_trim(s, 0.0156, None, false);
            let mut after = before.clone();
            edit_end_point(&mut after, Point3::new(0.0, g, 0.0), true, None, None).unwrap();
            let (p0, p1) = (polygon(&before), polygon(&after));
            assert_eq!(p1[0], Point3::new(0.0, g, 0.0));
            assert_eq!(p0[1..], p1[1..], "gap {g}");
        }
    }

    /// #14257: a move whose reach (20 gaps: 2.5 short legs) ends at the triple knot's
    /// control point does not stop there, where the knots allow a tangent break, but at
    /// the next control point: the legs either side of the knot stay parallel.
    #[test]
    fn issue_14257_an_end_move_does_not_stop_at_a_knot_of_full_multiplicity() {
        let (s, l) = (4e-5, 0.0156);
        let g = s / 8.0;
        let before = two_piece_trim(s, l, None, false);
        let mut after = before.clone();
        edit_end_point(&mut after, Point3::new(0.0, g, 0.0), true, None, None).unwrap();
        let (p0, p1) = (polygon(&before), polygon(&after));
        let want = g * (1.0 - 3.0 * s / (3.0 * s + l));
        assert!((p1[3].y - want).abs() < 1e-15, "{} vs {want}", p1[3].y);
        assert!(turn(p1[3] - p1[2], p1[4] - p1[3]) < 1e-12);
        assert_eq!(p0[4..], p1[4..]);
    }

    /// #14257: the end of a trim (not its start) takes the same shares, a rational trim
    /// the same Euclidean control points with its weights kept, and closing the gap at
    /// one end leaves the other end where an earlier move put it.
    #[test]
    fn issue_14257_an_end_move_is_the_same_at_either_end_and_for_a_rational_trim() {
        use crate::nurbs::math::CPoint;
        let (s, l, g) = (4e-5, 0.0156, 1e-4);
        let mut plain = two_piece_trim(s, l, None, false);
        edit_end_point(&mut plain, Point3::new(0.0, g, 0.0), true, None, None).unwrap();
        let plain = polygon(&plain);

        // the end: the control points of the mirrored trim, in the opposite order
        let mut at_end = two_piece_trim(s, l, None, true);
        let end = *polygon(&at_end).last().unwrap();
        edit_end_point(&mut at_end, end + Vec3::new(0.0, g, 0.0), false, None, None).unwrap();
        let mirrored: Vec<Point3> = polygon(&at_end).into_iter().rev().collect();
        for (a, b) in plain.iter().zip(&mirrored) {
            assert!(a.distance(*b) < 1e-15, "{a:?} vs {b:?}");
        }
        // then the start, 1e-3 off at a leg of 0.0156: the second control point takes half
        // (0.0312 along the polygon is the first 20 gaps away), the end stays
        let first = polygon(&at_end);
        edit_end_point(
            &mut at_end,
            first[0] + Vec3::new(0.0, 1e-3, 0.0),
            true,
            None,
            None,
        )
        .unwrap();
        let both = polygon(&at_end);
        assert!((both[1].y - 5e-4).abs() < 1e-15, "{}", both[1].y);
        assert_eq!(both[2..], first[2..]);

        // rational: the same Euclidean control points, the weights as they were
        let w = [2.0, 0.5, 1.5, 1.0, 3.0, 0.25, 1.0];
        let mut rational = two_piece_trim(s, l, Some(w), false);
        edit_end_point(
            &mut rational,
            Point3::new(0.0, g, 0.0),
            true,
            Some(w[0]),
            None,
        )
        .unwrap();
        for (a, b) in plain.iter().zip(&polygon(&rational)) {
            assert!(a.distance(*b) < 1e-15, "{a:?} vs {b:?}");
        }
        let CurveKind::BSpline(c) = rational.kind() else {
            panic!("UV trim curve is not a B-spline");
        };
        let weights: Vec<f64> = c
            .control_points()
            .unwrap()
            .iter()
            .map(|p: &CPoint| p.w)
            .collect();
        assert_eq!(weights, w);
    }

    /// #14257 through `fix_uv_trim_curves`: a box face's trim replaced by a straight
    /// two-piece cubic (as `two_piece_trim`: legs 0.1, then about 3.23) that ends 0.3
    /// beside its vertex. Upstream's move turns the end leg by 72 degrees. Spread, it stops
    /// at the sixth control point (`d_j` about 6.77, the first over 20 gaps where the knots
    /// keep the trim tangent-continuous): the end is on the vertex, no point of the trim
    /// moves by more than the gap, and the radius of curvature is `1.5 L d_j / g` at its
    /// smallest (within 1%: the gap is square to the trim within 0.03 rad).
    #[test]
    fn issue_14257_closing_a_gap_longer_than_the_end_leg_leaves_no_hook() {
        use crate::nurbs::math::{CPoint, NOW};
        let k = &mut Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 10.0, 10.0)
            .unwrap();
        let eu = b
            .edgeuses()
            .ids()
            .find(|&e| matches!(eu1::uv_trim_curve(&b, e), Ok((Some(_), Some(h))) if h == e))
            .unwrap();
        let prev = eu1::cw_edgeuse(&b, eu).unwrap().unwrap();
        let vu = eu1::vertexuse(&b, eu).unwrap().unwrap();
        let v = b.vertexuse(vu).unwrap().vertex.unwrap();
        let f = eu1::face(&b, eu).unwrap().unwrap();
        let dom = uv_domain(&b, f).unwrap();

        let ivl = held_curve(&b, eu).unwrap().natural_interval();
        let (t0, t1) = (ivl.min(), ivl.max());
        let same = eu1::orientation(&b, eu).unwrap() == OrientType::Same;
        let (tv, tf) = if same { (t0, t1) } else { (t1, t0) };
        let at_vertex = held_curve(&b, eu).unwrap().evaluate_point(k, tv).unwrap();
        let far = held_curve(&b, eu).unwrap().evaluate_point(k, tf).unwrap();
        let (g, s) = (0.3, 0.1);
        let dir = (far - at_vertex) * (1.0 / at_vertex.distance(far));
        let beside = at_vertex + Vec3::new(-dir.y, dir.x, 0.0) * g;
        let len = beside.distance(far);
        let l = (len - 3.0 * s) / 3.0;
        let along = (far - beside) * (1.0 / len);
        let mut pw: Vec<CPoint> = [
            0.0,
            s,
            2.0 * s,
            3.0 * s,
            3.0 * s + l,
            3.0 * s + 2.0 * l,
            len,
        ]
        .iter()
        .map(|&d| {
            let p = beside + along * d;
            CPoint::new(p.x, p.y, 0.0, NOW)
        })
        .collect();
        let dt = t1 - t0;
        let mut tk = t0 + 0.01 * dt;
        if !same {
            pw.reverse();
            tk = t1 - 0.01 * dt;
        }
        let u = [t0, t0, t0, t0, tk, tk, tk, t1, t1, t1, t1];
        *held_curve_mut(&mut b, eu).unwrap() =
            Curve::from(BSplineCurve::from_data(2, 6, 10, 3, &pw, &u).unwrap());

        let before = held_curve(&b, eu).unwrap().clone();
        assert!(fix_uv_trim_curves(k, &mut b, eu, prev, v, 1e-5, g, &dom).unwrap());
        let after = held_curve(&b, eu).unwrap().clone();

        let end = after.evaluate_point(k, tv).unwrap();
        assert!(end.distance(at_vertex) < 1e-12, "{end:?} vs {at_vertex:?}");
        let radius_bound = 1.5 * l * (3.0 * s + 2.0 * l) / g;
        let mut largest: f64 = 0.0;
        for i in 0..=1000 {
            let t = t0 + dt * f64::from(i) / 1000.0;
            largest = largest
                .max(curvature(&after, t, false))
                .max(curvature(&after, t, true));
            let moved = before
                .evaluate_point(k, t)
                .unwrap()
                .distance(after.evaluate_point(k, t).unwrap());
            assert!(moved <= g, "t {t}: moved {moved}");
        }
        assert!(
            (1.0 / largest - radius_bound).abs() < 0.01 * radius_bound,
            "radius {} vs {radius_bound}",
            1.0 / largest
        );
    }

    /// A plane whose points are `(su u, sv v, 0)`, over a domain that holds the trims below.
    fn stretched_plane(su: f64, sv: f64) -> Surface {
        Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(su, sv),
            &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
        ))
    }

    /// The curvature at `t` of the image of the UV trim `c` on [`stretched_plane`] `(1, a)`:
    /// the plane curve `(x, a y)`.
    fn image_curvature(c: &Curve, t: f64, from_left: bool, a: f64) -> f64 {
        let CurveKind::BSpline(c) = c.kind() else {
            panic!("UV trim curve is not a B-spline");
        };
        let d = c.evaluate(t, 2, from_left, false).unwrap();
        let (dx, dy, ddx, ddy) = (d[1].x, a * d[1].y, d[2].x, a * d[2].y);
        (dx * ddy - dy * ddx).abs() / det::powi(det::hypot(dx, dy), 3)
    }

    /// #21226: a gap small in (u, v) against the end leg (a 32nd of the leg, under the
    /// twentieth `spread_end_move` moves an end alone for) on a plane whose v is stretched
    /// 100 times: on the surface the gap is 100 g = 3.125 legs. Judged in (u, v) alone the end
    /// control point moves alone, and the image's end leg turns by atan(100 g / s) = 72.26
    /// degrees, its end radius (s² + (100 g)²)^1.5 / ((2/3) 100 g s) = 6.78e-4 (a cubic's
    /// end curvature, (2/3) |leg × next leg| / |leg|³). Judged on the surface too, the move
    /// reaches 20 surface gaps (2.5e-3) and stops where it does for a gap that large in
    /// (u, v): at the first control point past the short piece, the shares those of
    /// [`issue_14257_an_end_move_longer_than_the_end_leg_is_spread`] for this gap. The
    /// image's legs before the stop turn by `atan(100 g / d_j)` = 0.456 degrees, and its
    /// radius is nowhere below `1.5 L d_j / (100 g)` = 2.94, the UV bound's image.
    #[test]
    fn issue_21226_an_end_move_small_in_uv_and_not_on_the_surface_is_spread() {
        let k = &Kernel::default();
        let (s, l, a) = (4e-5, 0.0156, 100.0);
        let g = s / 32.0;
        let surface = stretched_plane(1.0, a);
        let before = two_piece_trim(s, l, None, false);
        let p0 = polygon(&before);
        let image_leg =
            |p: &[Point3], i: usize| Vec3::new(p[i + 1].x - p[i].x, a * (p[i + 1].y - p[i].y), 0.0);

        // judged in (u, v) alone: the end control point moves alone
        let mut alone = before.clone();
        edit_end_point(&mut alone, Point3::new(0.0, g, 0.0), true, None, None).unwrap();
        let pa = polygon(&alone);
        assert_eq!(pa[1..], p0[1..]);
        let hook = turn(image_leg(&p0, 0), image_leg(&pa, 0));
        assert!(
            (hook - det::atan(a * g / s)).abs() < 1e-12,
            "{} degrees",
            hook.to_degrees()
        );
        assert!(
            (hook.to_degrees() - 72.26).abs() < 0.01,
            "{}",
            hook.to_degrees()
        );
        let end_radius = 1.0 / image_curvature(&alone, 0.0, false, a);
        let want = det::powi(det::hypot(s, a * g), 3) / (2.0 / 3.0 * a * g * s);
        assert!(
            (end_radius - want).abs() < 1e-9 * want,
            "{end_radius} vs {want}"
        );
        assert!((end_radius - 6.78e-4).abs() < 1e-6, "{end_radius}");

        // judged on the surface too: spread to the first control point past the short piece
        let mut spread = before.clone();
        edit_end_point(
            &mut spread,
            Point3::new(0.0, g, 0.0),
            true,
            None,
            Some((k, &surface)),
        )
        .unwrap();
        let p1 = polygon(&spread);
        let d = [0.0, s, 2.0 * s, 3.0 * s];
        let d_j = 3.0 * s + l;
        for i in 0..4 {
            let want = Point3::new(p0[i].x, g * (1.0 - d[i] / d_j), 0.0);
            assert!(p1[i].distance(want) < 1e-18, "{i}: {:?} vs {want:?}", p1[i]);
        }
        assert_eq!(p0[4..], p1[4..]);
        for i in 0..4 {
            let angle = turn(image_leg(&p0, i), image_leg(&p1, i));
            assert!(
                (angle - det::atan(a * g / d_j)).abs() < 1e-9,
                "leg {i}: {}",
                angle.to_degrees()
            );
        }
        let bound = 1.5 * l * d_j / (a * g);
        let mut largest: f64 = 0.0;
        for i in 0..=1000 {
            let t = f64::from(i) / 1000.0;
            largest = largest
                .max(image_curvature(&spread, t, false, a))
                .max(image_curvature(&spread, t, true, a));
        }
        assert!(
            1.0 / largest >= 0.99 * bound,
            "radius {} vs {bound}",
            1.0 / largest
        );
    }

    /// #21226: where the surface asks for no farther reach than (u, v) does, the edit is the
    /// one without the surface, bit for bit: an unstretched plane, a plane stretched along
    /// the legs (the surface asks for less), and a gap (u, v) already spreads.
    #[test]
    fn issue_21226_an_end_move_the_surface_does_not_stretch_is_as_in_uv() {
        let k = &Kernel::default();
        let s = 4e-5;
        for (su, sv, g) in [
            (1.0, 1.0, s / 32.0),
            (100.0, 1.0, s / 32.0),
            (1.0, 1.0, 1e-4),
            (100.0, 1.0, 1e-4),
        ] {
            let surface = stretched_plane(su, sv);
            let before = two_piece_trim(s, 0.0156, None, false);
            let mut plain = before.clone();
            edit_end_point(&mut plain, Point3::new(0.0, g, 0.0), true, None, None).unwrap();
            let mut on = before.clone();
            edit_end_point(
                &mut on,
                Point3::new(0.0, g, 0.0),
                true,
                None,
                Some((k, &surface)),
            )
            .unwrap();
            assert_eq!(polygon(&plain), polygon(&on), "({su}, {sv}) gap {g}");
        }
    }

    /// #21226 review: the surface's farther stop is not taken where it would move a control
    /// point off the surface's domain. Two cubic pieces at the domain's right edge, u = 0.01
    /// of `[0, 0.01] x [0, 6]` on `(10000 u, v, 0)`, the start moved 0.001 to the right: in
    /// (u, v) the gap is a thousandth of the end leg and the end moves alone; on the surface
    /// it is 10 against a polygon about 106 long, so the reach of 200 would spread the move to
    /// the far end and push control points 2 to 5 past u = 0.01. The stop in (u, v) stands:
    /// the edit is the one without the surface, and every control point stays on the domain.
    #[test]
    fn issue_21226_a_farther_stop_that_leaves_the_surface_domain_is_not_taken() {
        use crate::nurbs::math::{CPoint, NOW};
        let k = &Kernel::default();
        let surface = Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(10000.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 0.01, 6.0),
        ));
        let pw: Vec<CPoint> = [
            (0.0, 0.0),
            (0.0, 1.0),
            (0.01, 2.0),
            (0.01, 3.0),
            (0.01, 4.0),
            (0.01, 5.0),
            (0.01, 6.0),
        ]
        .iter()
        .map(|&(u, v)| CPoint::new(u, v, 0.0, NOW))
        .collect();
        let knots = [0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0];
        let before = Curve::from(BSplineCurve::from_data(2, 6, 10, 3, &pw, &knots).unwrap());
        let target = Point3::new(0.001, 0.0, 0.0);
        let mut plain = before.clone();
        edit_end_point(&mut plain, target, true, None, None).unwrap();
        let mut on = before.clone();
        edit_end_point(&mut on, target, true, None, Some((k, &surface))).unwrap();
        let p = polygon(&on);
        assert!(
            p.iter()
                .all(|q| (0.0..=0.01).contains(&q.x) && (0.0..=6.0).contains(&q.y)),
            "{p:?}"
        );
        assert_eq!(p, polygon(&plain));
        assert_eq!(p[1..], polygon(&before)[1..]);
    }

    /// #21226 review: a control point already off the surface's domain does not stop the
    /// farther reach when the move takes it no farther off. On
    /// `issue_21226_an_end_move_small_in_uv_and_not_on_the_surface_is_spread`'s plane
    /// `(u, 100 v, 0)` and trim, with the domain ending at u = 1e-4: control point 3 (u =
    /// 1.2e-4) and those past it are off it, and the move across the trim, along v, leaves
    /// their u as it is. The move is still spread (judged in (u, v) alone the start control
    /// point would move alone), and no control point's u changes.
    #[test]
    fn issue_21226_a_control_point_already_off_the_domain_moved_no_farther_off_keeps_the_reach() {
        let k = &Kernel::default();
        let (s, l, a) = (4e-5, 0.0156, 100.0);
        let g = s / 32.0;
        let narrow = Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, a),
            &Extent2d::from_bounds(-1.0, -1.0, 1e-4, 1.0),
        ));
        let before = two_piece_trim(s, l, None, false);
        let p0 = polygon(&before);
        assert!(p0[3].x > 1e-4);
        let mut on_narrow = before.clone();
        edit_end_point(
            &mut on_narrow,
            Point3::new(0.0, g, 0.0),
            true,
            None,
            Some((k, &narrow)),
        )
        .unwrap();
        let pn = polygon(&on_narrow);
        assert!(
            pn[1].y > 0.0 && pn[2].y > 0.0 && pn[3].y > 0.0,
            "spread past control point 3: {pn:?}"
        );
        for (a, b) in p0.iter().zip(&pn) {
            assert_eq!(a.x, b.x);
        }
    }

    /// #21226 review: a failure to evaluate the surface the move is judged on is passed on,
    /// not read as a surface that asks for no farther reach; a control point off a bounded
    /// spline surface's domain is measured at the domain's nearest point and is no failure.
    #[test]
    fn issue_21226_a_surface_that_does_not_evaluate_fails_the_end_move() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let k = &Kernel::default();
        let before = two_piece_trim(4e-5, 0.0156, None, false);
        let broken = Surface::from(BSplineSurface::new());
        let mut on = before.clone();
        assert!(edit_end_point(
            &mut on,
            Point3::new(0.0, 1e-6, 0.0),
            true,
            None,
            Some((k, &broken))
        )
        .is_err());
        // a trim whose control points run from u = 0 to 1.5, past the patch's [0, 1] in u
        let before = two_piece_trim(4e-5, 0.5, None, false);
        let patch = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.01, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(0.01, 1.0, 0.0),
            )
            .unwrap(),
        );
        let mut on = before.clone();
        edit_end_point(
            &mut on,
            Point3::new(0.0, 1e-6, 0.0),
            true,
            None,
            Some((k, &patch)),
        )
        .unwrap();
    }

    /// #14257: a trim of degree 1 has a corner at every control point. An end move within
    /// a 20th of its end leg moves the end alone, as upstream (the end leg turns at its
    /// corner); a larger one is spread to
    /// the far end, the only control point where stopping adds no corner.
    #[test]
    fn issue_14257_an_end_move_of_a_polyline_trim() {
        use crate::nurbs::math::{CPoint, NOW};
        let pw: Vec<CPoint> = [0.0, 1.0, 2.0, 4.0]
            .iter()
            .map(|&x| CPoint::new(x, 0.0, 0.0, NOW))
            .collect();
        let u = [0.0, 0.0, 1.0, 2.0, 3.0, 3.0];
        let before = Curve::from(BSplineCurve::from_data(2, 3, 5, 1, &pw, &u).unwrap());

        let mut small = before.clone();
        edit_end_point(&mut small, Point3::new(0.0, 0.04, 0.0), true, None, None).unwrap();
        assert_eq!(polygon(&before)[1..], polygon(&small)[1..]);

        let mut large = before.clone();
        edit_end_point(&mut large, Point3::new(0.0, 0.1, 0.0), true, None, None).unwrap();
        let p = polygon(&large);
        for (i, want) in [0.1, 0.075, 0.05, 0.0].into_iter().enumerate() {
            assert!((p[i].y - want).abs() < 1e-15, "{i}: {}", p[i].y);
        }
    }

    #[test]
    fn review_of_an_empty_classification_is_rejected() {
        let k = Kernel::default();
        let mut cc: CurveClassification<H> = CurveClassification::new(&k);
        assert!(review_start_and_stop_on_seam_crv_classifies(&k, &NoGeometry, &mut cc).is_err());
    }

    /// The ball face of a block joined to a ball (#19189): its internal point and samples
    /// lie on the ball outside the block, in place and on the snapshot.
    #[test]
    fn an_internal_point_of_a_ball_face_with_a_vertex_lies_on_the_ball() {
        use crate::boolean::api_brep::boolean_union;
        use crate::primitive::api_primitives::{create_box, create_sphere};
        use crate::surface::surface::SurfaceKind;
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 50.0, 50.0, 50.0).unwrap();
        let centre = Point3::new(64.0, 25.0, 25.0);
        let ball = create_sphere(&mut k, centre, 15.0).unwrap();
        let mut b = boolean_union(&mut k, block, ball).unwrap();
        let f = *b
            .face_list()
            .iter()
            .find(|&&f| {
                b.face(f)
                    .unwrap()
                    .surface
                    .as_ref()
                    .is_some_and(|s| matches!(s.kind(), SurfaceKind::Sphere(_)))
            })
            .unwrap();
        let on_ball = |p: Point3| (p.distance(centre) - 15.0).abs() < 1e-6 && p.x > 50.0;
        let snap = calculate_an_internal_point_snapshot(&k, &b, f).unwrap();
        assert!(on_ball(snap), "{snap:?}");
        let p = calculate_an_internal_point(&k, &mut b, f).unwrap();
        assert!(on_ball(p), "{p:?}");
        let samples = interior_line_samples(&k, &mut b, f, 0.5).unwrap();
        assert!(
            !samples.is_empty() && samples.iter().all(|&q| on_ball(q)),
            "{samples:?}"
        );
    }

    /// A whole ball's first constant-V line is its pole row, one point, on which the
    /// classification cannot drop the ball's vertex (#19189). Its internal point and samples
    /// come from the later lines, in place and on the snapshot.
    #[test]
    fn an_internal_point_of_a_whole_ball_passes_over_the_pole_row() {
        use crate::primitive::api_primitives::create_sphere;
        let mut k = Kernel::default();
        let centre = Point3::new(64.0, 25.0, 25.0);
        let mut b = create_sphere(&mut k, centre, 15.0).unwrap();
        let f = b.face_list()[0];
        let on_ball = |p: Point3| (p.distance(centre) - 15.0).abs() < 1e-6;
        let snap = calculate_an_internal_point_snapshot(&k, &b, f).unwrap();
        assert!(on_ball(snap), "{snap:?}");
        let p = calculate_an_internal_point(&k, &mut b, f).unwrap();
        assert!(on_ball(p), "{p:?}");
        let samples = interior_line_samples(&k, &mut b, f, 0.5).unwrap();
        assert!(
            !samples.is_empty() && samples.iter().all(|&q| on_ball(q)),
            "{samples:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
