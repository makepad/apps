
    use super::*;
    use crate::geom::attribute::ObjectKey;
    use crate::geom::object::ObjectRef;
    use crate::intersect::point_class::ClassObjectKind;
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

    /// The outer use of every face of a block with a closed cavity and a smaller block joined
    /// to the cavity's floor is the one on empty space (#32517): the block's own sides, the
    /// cavity's walls (their mate) and the joined block's faces (their upward use, though it
    /// bounds no infinite region; the mate, the material's side, used to be taken). An open
    /// sheet keeps its upward use. Where the cavity is not known empty with material round it,
    /// its faces keep the mate.
    #[test]
    fn outer_faceuse_is_on_empty_space_in_a_closed_cavity() {
        use crate::boolean::api_brep::{boolean_difference, boolean_union};
        use crate::primitive::api_primitives::{create_box, create_plane};
        let mut k = Kernel::default();
        let at = |c: f64| Point3::new(c, c, c);
        let outside = create_box(&mut k, at(0.0), 40.0, 40.0, 20.0).unwrap();
        let inside = create_box(&mut k, at(5.0), 30.0, 30.0, 10.0).unwrap();
        let hollow = boolean_difference(&mut k, outside, inside).unwrap();
        let island = create_box(&mut k, Point3::new(16.0, 16.0, 4.0), 8.0, 8.0, 6.0).unwrap();
        let mut b = boolean_union(&mut k, hollow, island).unwrap();

        let infinite = b.infinite_region().unwrap();
        let void = |b: &Brep, r: RegionId| b.region(r).unwrap().is_void();
        // (on the outside, in the cavity with its upward use, in the cavity with its mate)
        let (mut sides, mut islands, mut walls) = (0, Vec::new(), Vec::new());
        for f in b.face_list().to_vec() {
            let outer = outer_faceuse(&b, f).unwrap().unwrap();
            let (up, mate) = faceuses(&b, f).unwrap();
            let [above, below] = face_side_regions(&b, f).unwrap().map(Option::unwrap);
            let (on, behind) = if Some(outer) == up {
                (above, below)
            } else {
                assert_eq!(Some(outer), mate);
                (below, above)
            };
            assert_eq!((void(&b, on), void(&b, behind)), (1, 0), "{f:?}");
            match on == infinite {
                true => sides += 1,
                false if Some(outer) == up => islands.push(f),
                false => walls.push(f),
            }
        }
        // the cavity's six walls and the island's top and four sides
        assert_eq!((sides, islands.len(), walls.len()), (6, 5, 6));

        let f = islands[0];
        let (up, mate) = faceuses(&b, f).unwrap();
        let [cavity, solid] = face_side_regions(&b, f).unwrap().map(Option::unwrap);
        // material on both sides, a cavity the kernel is unsure of, empty on both sides
        for flags in [(0, 0), (2, 0), (1, 1), (1, 2), (0, 1)] {
            b.region_mut(cavity).unwrap().set_is_void(flags.0);
            b.region_mut(solid).unwrap().set_is_void(flags.1);
            assert_eq!(outer_faceuse(&b, f).unwrap(), mate, "{flags:?}");
        }
        b.region_mut(cavity).unwrap().set_is_void(1);
        b.region_mut(solid).unwrap().set_is_void(0);
        assert_eq!(outer_faceuse(&b, f).unwrap(), up);

        let sheet = create_plane(&mut k, at(0.0), 1.0, 1.0).unwrap();
        let f = sheet.face_list()[0];
        let up = upward_faceuse(&sheet, f).unwrap();
        assert!(up.is_some());
        assert_eq!(outer_faceuse(&sheet, f).unwrap(), up);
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

    /// The row v = 0 of the patch, z = u (u - 1/3) (u - 2/3) (u - 1), is within 1e-6 of its start
    /// at the four points [`uv_line_collapses`] samples and 1/144 off it at u = 1/2; the row v = 1
    /// is one point (solidcraft#31827). Only the second is proved one.
    #[test]
    fn a_uv_line_is_at_a_pole_by_its_control_points_not_by_samples() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        let at = |x: f64, y: f64, z: f64| CPoint { x, y, z, w: NOW };
        let wave = [0.0, -1.0 / 18.0, 5.0 / 54.0, -1.0 / 18.0, 0.0];
        let net: Vec<Vec<CPoint>> = (0..5_u8)
            .zip(wave)
            .map(|(i, z)| vec![at(2.5e-7 * f64::from(i), 0.0, z), at(0.0, 1.0, 0.0)])
            .collect();
        let u = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let v = [0.0, 0.0, 1.0, 1.0];
        let patch = BSplineSurface::from_data(4, 1, 4, 1, 9, 3, &net, &u, &v).unwrap();
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        b.face_mut(f).unwrap().surface = Some(Surface::from(patch));
        let k = Kernel::default();
        let row = |v: f64| (Point2::new(0.0, v), Point2::new(1.0, v));
        let (from, to) = row(0.0);
        assert!(uv_line_collapses(&k, &b, f, from, to, 1e-5));
        assert!(!uv_line_at_pole(&k, &b, f, from, to, 1e-5));
        let (from, to) = row(1.0);
        assert!(uv_line_at_pole(&k, &b, f, from, to, 1e-5));
        // a line across the rows is not read
        assert!(!uv_line_at_pole(&k, &b, f, Point2::new(0.0, 0.0), to, 1e-5));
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

    /// What [`keep_trim_covered`] did to a box's first self-holding UV trim ([`kept_covered`]).
    struct Kept {
        /// The edge's tolerance before and after.
        tolerance: [f64; 2],
        /// The pieces its bounds bisected.
        pieces: u64,
        /// How many trims it bounded.
        bounds: u64,
        /// `trim_deviation_bound` of the edited trim on its own, as the check bounds it (budget
        /// and all), and the pieces it bisected.
        edited: (Option<f64>, u64),
        /// `trim_deviation_bound` of the trim before the edit on its own, at its tolerance then,
        /// and the pieces it bisected.
        was: (Option<f64>, u64),
    }

    /// A box and its first self-holding edge use, with a maker of UV trims for it: its own trim
    /// as a quadratic bowed off the edge by `bow` at its middle, its start then moved by `miss`
    /// along it.
    fn box_trims(k: &mut Kernel) -> (Brep, EdgeuseId, impl Fn(f64, f64) -> Curve) {
        use crate::nurbs::math::CPoint;
        let b = crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 10.0, 10.0)
            .unwrap();
        let eu = b
            .edgeuses()
            .ids()
            .find(|&e| matches!(eu1::uv_trim_curve(&b, e), Ok((Some(_), Some(h))) if h == e))
            .unwrap();
        let ivl = held_curve(&b, eu).unwrap().natural_interval();
        let (t0, t1) = (ivl.min(), ivl.max());
        let start = held_curve(&b, eu).unwrap().evaluate_point(k, t0).unwrap();
        let end = held_curve(&b, eu).unwrap().evaluate_point(k, t1).unwrap();
        let along = (end - start) * (1.0 / end.distance(start));
        let aside = Point3::new(-along.y, along.x, 0.0);
        let trim = move |bow: f64, miss: f64| {
            let ends = [start + along * miss, end];
            let middle = (start + end) * 0.5 + aside * (2.0 * bow);
            let pw: Vec<CPoint> = [ends[0], middle, ends[1]]
                .iter()
                .map(|p| CPoint::new(p.x, p.y, 0.0, 1.0))
                .collect();
            let u = [t0, t0, t0, t1, t1, t1];
            Curve::from(BSplineCurve::from_data(2, 2, 5, 2, &pw, &u).unwrap())
        };
        (b, eu, trim)
    }

    /// A box's first self-holding UV trim, bowed off its edge by `bow` at its middle, its end at
    /// its vertex then moved by `miss`: what [`keep_trim_covered`] does, and the two bounds it
    /// may take, each taken on its own on a kernel of its own.
    fn kept_covered(bow: f64, miss: f64) -> Kept {
        let k = &mut Kernel::default();
        let (mut b, eu, trim) = box_trims(k);
        *held_curve_mut(&mut b, eu).unwrap() = trim(bow, 0.0);
        let before = trim_before(k, &mut b, eu, eu).unwrap();
        *held_curve_mut(&mut b, eu).unwrap() = trim(bow, miss);
        let e = eu1::edge(&b, eu).unwrap().unwrap();
        let tolerance = b.edge(e).unwrap().tolerance;
        let fit = crate::topology::edgeuse::p3::fit_tolerance(k, &mut b, e).unwrap();
        let alone = |trim: &Curve, fit: f64, tols: [f64; 2], budget: Option<usize>| {
            let k = Kernel::default();
            let bound = crate::topology::edgeuse::p3::trim_deviation_bound(
                &k, &b, eu, trim, fit, tols, budget,
            )
            .unwrap();
            (bound, k.work_counters.trim_bisection_pieces())
        };
        let edited = alone(
            held_curve(&b, eu).unwrap(),
            fit,
            [tolerance, f64::INFINITY],
            Some(KEEP_COVERED_PIECES),
        );
        let was = before
            .as_ref()
            .map(|w| alone(&w.trim, w.fit, [w.tolerance; 2], None))
            .unwrap();
        let (pieces, bounds) = (
            k.work_counters.trim_bisection_pieces(),
            k.work_counters.trim_deviation_bounds(),
        );
        keep_trim_covered(k, &mut b, eu, eu, before).unwrap();
        Kept {
            tolerance: [tolerance, b.edge(e).unwrap().tolerance],
            pieces: k.work_counters.trim_bisection_pieces() - pieces,
            bounds: k.work_counters.trim_deviation_bounds() - bounds,
            edited,
            was,
        }
    }

    /// With "Certify geometry" off, a trim edited to bow `1e-3` off its edge (far past the box's
    /// tolerance) from one on it is seen past half the tolerance: the edge is raised to twice the
    /// gap seen, with no interval bound taken. The raise covers the trim (at least the bow, the
    /// quadratic's largest distance, which the samples see at its middle) and is at most twice
    /// it; certified, the edge is raised to the proved bound, about the bow itself.
    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn an_uncertified_raise_covers_a_bowed_trim_from_its_samples() {
        let bow = 1e-3;
        for certify in [true, false] {
            let k = &mut Kernel::default();
            k.certify_geometry = certify;
            let (mut b, eu, trim) = box_trims(k);
            *held_curve_mut(&mut b, eu).unwrap() = trim(0.0, 0.0);
            let before = trim_before(k, &mut b, eu, eu).unwrap();
            *held_curve_mut(&mut b, eu).unwrap() = trim(bow, 0.0);
            let e = eu1::edge(&b, eu).unwrap().unwrap();
            let tolerance = b.edge(e).unwrap().tolerance;
            assert!(2.0 * tolerance < bow, "{tolerance:e}");
            let bounds = k.work_counters.trim_deviation_bounds();
            keep_trim_covered(k, &mut b, eu, eu, before).unwrap();
            let raised = b.edge(e).unwrap().tolerance;
            let proofs = k.work_counters.trim_deviation_bounds() - bounds;
            assert!(
                raised >= bow * (1.0 - 1e-9),
                "certify {certify}: {raised:e} covers {bow:e}"
            );
            assert!(
                raised <= 2.0 * bow * (1.0 + 1e-9),
                "certify {certify}: {raised:e}"
            );
            if !certify {
                assert_eq!(proofs, 0, "the raise from the samples alone");
            }
        }
    }

    /// A trim seen past its edge's tolerance before its end is moved is asked about first, and
    /// as it was not covered the moved trim is not bounded at all: the tolerance stays, as it
    /// does when both bounds are taken (the edited trim's past the tolerance, the one before not
    /// within it), in fewer pieces than those two. A trim covered before is bounded as ever,
    /// the edge raised to the edited trim's own bound or left.
    #[test]
    fn a_trim_not_covered_before_its_end_moves_is_not_bounded_after() {
        let within = |b: Option<f64>, tol: f64| b.is_some_and(|b| b <= tol);
        let past = |b: Option<f64>, tol: f64| b.is_some_and(|b| b > tol);
        for (bow, miss) in [(2e-3, 1e-3), (1e-3, 1e-7), (2e-3, 0.5)] {
            let kept = kept_covered(bow, miss);
            let [tol, after] = kept.tolerance;
            let at = format!("{bow:e} {miss:e}");
            assert!(!within(kept.was.0, tol), "{at}: {:?} {tol:e}", kept.was);
            assert!(past(kept.edited.0, tol), "{at}: {:?} {tol:e}", kept.edited);
            assert_eq!(after.to_bits(), tol.to_bits(), "{at}");
            assert_eq!(kept.bounds, 1, "{at}");
            assert!(
                kept.pieces < kept.edited.1 + kept.was.1,
                "{at}: {} {:?} {:?}",
                kept.pieces,
                kept.edited,
                kept.was
            );
        }
        for (bow, miss, raised) in [(0.0, 1e-3, true), (1e-7, 1e-3, true), (1e-7, 1e-7, false)] {
            let kept = kept_covered(bow, miss);
            let [tol, after] = kept.tolerance;
            let at = format!("{bow:e} {miss:e}");
            assert!(within(kept.was.0, tol), "{at}: {:?} {tol:e}", kept.was);
            assert_eq!(past(kept.edited.0, tol), raised, "{at}: {:?}", kept.edited);
            let raised_to = kept.edited.0.filter(|_| raised).unwrap_or(tol);
            assert_eq!(after.to_bits(), raised_to.to_bits(), "{at}");
            assert_eq!(kept.bounds, if raised { 2 } else { 1 }, "{at}");
        }
    }

    /// The sampling that picks which proof [`keep_trim_covered`] runs first polls the kernel's
    /// cancel token before each sample, and a cancellation there is the kernel's cancelled
    /// status, not a trim seen within its tolerance: on a box's trim lying on its edge, sampled
    /// end to end at its 33 even samples, a token cancelled from any of the polls cancels it. A
    /// trim bowed off its edge is seen past its tolerance at a sample before the last.
    #[test]
    fn a_cancel_during_the_trim_sampling_cancels_it() {
        use crate::kernel::CancelToken;
        let mut k = Kernel::default();
        let (b, eu, trim) = box_trims(&mut k);
        let e = eu1::edge(&b, eu).unwrap().unwrap();
        let tol = b.edge(e).unwrap().tolerance;
        let seen = |k: &mut Kernel, token: CancelToken, trim: &Curve| {
            k.set_cancel_token(token);
            let r = crate::topology::edgeuse::p3::trim_seen_past(k, &b, eu, trim, tol);
            k.clear_cancel_token();
            r
        };
        let (on, bowed) = (trim(0.0, 0.0), trim(1e-3, 0.0));
        let counting = CancelToken::after_polls(u64::MAX);
        assert!(!seen(&mut k, counting.clone(), &on).unwrap());
        let polls = counting.polls().unwrap();
        assert_eq!(polls, 33);
        for n in 1..=polls {
            let r = seen(&mut k, CancelToken::after_polls(n), &on);
            assert!(
                matches!(&r, Err(e) if e.is_cancelled()),
                "cancelled from poll {n} of {polls}: {r:?}"
            );
        }
        let counting = CancelToken::after_polls(u64::MAX);
        assert!(seen(&mut k, counting.clone(), &bowed).unwrap());
        let bowed_polls = counting.polls().unwrap();
        assert!(bowed_polls < polls, "{bowed_polls} of {polls} polls");
    }

    /// The sampling that picks which proof [`keep_trim_covered`] runs first takes only the even
    /// samples, not the per-span ones the sampled trim gap adds: a box's trim lying on its edge
    /// as 13 linear spans is still looked at in 33 polls, where the sampled gap polls more.
    #[test]
    fn the_trim_sampling_skips_the_per_span_samples() {
        use crate::kernel::CancelToken;
        use crate::nurbs::math::CPoint;
        let mut k = Kernel::default();
        let (b, eu, _) = box_trims(&mut k);
        let e = eu1::edge(&b, eu).unwrap().unwrap();
        let tol = b.edge(e).unwrap().tolerance;
        let held = held_curve(&b, eu).unwrap();
        let ivl = held.natural_interval();
        let (t0, t1) = (ivl.min(), ivl.max());
        let start = held.evaluate_point(&k, t0).unwrap();
        let end = held.evaluate_point(&k, t1).unwrap();
        let spans = 13_u32;
        let at = |i: u32| f64::from(i) / f64::from(spans);
        let pw: Vec<CPoint> = (0..=spans)
            .map(|i| start + (end - start) * at(i))
            .map(|p| CPoint::new(p.x, p.y, 0.0, 1.0))
            .collect();
        let mut u = vec![t0];
        u.extend((0..=spans).map(|i| t0 + (t1 - t0) * at(i)));
        u.push(t1);
        let n = pw.len() - 1;
        let trim = Curve::from(BSplineCurve::from_data(2, n, n + 2, 1, &pw, &u).unwrap());
        let counting = CancelToken::after_polls(u64::MAX);
        k.set_cancel_token(counting.clone());
        let seen = crate::topology::edgeuse::p3::trim_seen_past(&k, &b, eu, &trim, tol).unwrap();
        assert!(!seen);
        assert_eq!(counting.polls(), Some(33));
        let counting = CancelToken::after_polls(u64::MAX);
        k.set_cancel_token(counting.clone());
        let gap = crate::topology::edgeuse::p3::sampled_trim_gap(&k, &b, eu, &trim).unwrap();
        assert!(gap.is_some_and(|g| g <= tol), "{gap:?} {tol:e}");
        let polls = counting.polls().unwrap();
        assert!(polls > 33, "{polls} polls");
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

    /// #27976: near a sphere pole, a small 3D endpoint gap along `u` is a much larger UV
    /// step because `|∂S/∂u|` shrinks toward the pole. Spreading that UV step onto interior
    /// control points at larger `|∂S/∂u|` amplifies the 3D move well past the endpoint gap;
    /// `spread_end_move` takes the closer 3D stop when spreading would amplify in 3D.
    #[test]
    fn end_move_near_sphere_pole_does_not_amplify_interior_in_3d() {
        use crate::nurbs::math::{CPoint, NOW};
        use crate::primitive::api_primitives::create_sphere;
        let mut k = Kernel::default();
        let sphere_brep = create_sphere(&mut k, Point3::ZERO, 6.0).unwrap();
        let f = sphere_brep.face_list()[0];
        let sphere = sphere_brep.face(f).unwrap().surface.as_ref().unwrap();
        let domain = sphere.natural_uv_domain_with_nurb(&k).unwrap();
        let at = |p: Point3| {
            sphere
                .evaluate_point(&k, domain.clamp_point(Point2::new(p.x, p.y)))
                .unwrap()
        };
        // A cubic UV trim starting just off the south pole (v = 6e-5, u = 1.77e-4) and
        // running up to v = 5.8e-3 along u = 0, matching the near-pole seam geometry.
        let pts = [
            Point3::new(1.77e-4, 6e-5, 0.0),
            Point3::new(1.2e-4, 1.9e-3, 0.0),
            Point3::new(6e-5, 3.8e-3, 0.0),
            Point3::new(0.0, 5.8e-3, 0.0),
        ];
        let pw: Vec<CPoint> = pts
            .iter()
            .map(|p| CPoint::new(p.x, p.y, 0.0, NOW))
            .collect();
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let before = Curve::from(BSplineCurve::from_data(2, 3, 7, 3, &pw, &u).unwrap());
        let target = Point3::new(0.0, 6e-5, 0.0);
        let end_gap_3d = at(target).distance(at(pts[0]));

        // Without the surface, UV spreading moves interior control points so far in 3D that
        // their 3D displacement exceeds the 3D endpoint gap by more than an order of magnitude.
        let mut uv_only = before.clone();
        edit_end_point(&mut uv_only, target, true, None, None).unwrap();
        let uv_max_interior_3d = polygon(&uv_only)
            .iter()
            .zip(&pts)
            .skip(1)
            .map(|(&after, &before)| at(after).distance(at(before)))
            .fold(0.0_f64, f64::max);
        assert!(
            uv_max_interior_3d > 5.0 * end_gap_3d,
            "UV spread should amplify near pole: {uv_max_interior_3d:e} vs {end_gap_3d:e}"
        );

        // With the surface, the closer 3D stop prevents interior amplification.
        let mut on_sphere = before.clone();
        edit_end_point(&mut on_sphere, target, true, None, Some((&k, sphere))).unwrap();
        let moved = polygon(&on_sphere);
        assert_eq!(moved[1..], pts[1..]);
        assert!(at(moved[0]).distance(at(target)) < 1e-12);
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

    /// A face whose edges carry a larger tolerance than their vertices, as a shell's
    /// working body leaves a face it offset (solidcore#3505): the internal point's first
    /// constant-V line runs along the face's `v_min` edge and meets the two edges across it
    /// at their ends, where `sm_InsertSolutions` raises each end vertex to its edge's
    /// tolerance (`SmVertex::SetTolerance`). The raise is made on the face's B-rep, through
    /// the boundary pass of the line's classification, rather than refused there as an
    /// edit the pass could not make. Here the face's trimmed cache is up to date, so the
    /// pass takes its cached branch.
    #[test]
    fn an_internal_point_raises_a_vertex_below_its_edges_tolerance() {
        internal_point_raises_the_vertices_below_their_edges_tolerance(false);
    }

    /// As [`an_internal_point_raises_a_vertex_below_its_edges_tolerance`], with the face's
    /// kept trimmed cache marked modified while its B-rep is edited: the cache is reused
    /// as it is, and the boundary pass takes its branch over every vertex use and edge use.
    #[test]
    fn an_internal_point_raises_a_vertex_below_its_edges_tolerance_without_the_cache() {
        internal_point_raises_the_vertices_below_their_edges_tolerance(true);
    }

    fn internal_point_raises_the_vertices_below_their_edges_tolerance(face_modified: bool) {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 50.0, 50.0, 50.0).unwrap();
        // the top face, z = 50
        let f = *b
            .face_list()
            .iter()
            .find(|&&f| {
                crate::topology::face::p4::vertices(&b, f, None, false, None)
                    .unwrap()
                    .iter()
                    .all(|&v| (b.vertex(v).unwrap().point.z - 50.0).abs() < 1e-9)
            })
            .unwrap();
        let face_vertices = crate::topology::face::p4::vertices(&b, f, None, false, None).unwrap();
        let vertex_tol = b.vertex(face_vertices[0]).unwrap().tolerance;
        assert!(face_vertices
            .iter()
            .all(|&v| b.vertex(v).unwrap().tolerance == vertex_tol));
        // four times the vertices' tolerance on every edge of the face, its vertices
        // left as they are
        let edge_tol = 4.0 * vertex_tol;
        let edges = crate::topology::face::p4::edges(&b, f, None, false, None).unwrap();
        assert_eq!(edges.len(), 4);
        for &e in &edges {
            b.edge_mut(e).unwrap().tolerance = edge_tol;
        }
        if face_modified {
            // keep the face's trimmed cache, mark it modified, and edit the B-rep, so
            // the lookup reuses it as it is
            crate::query::face::p2::face_surface_cache(&k, &mut b, f)
                .unwrap()
                .release();
            b.face(f)
                .unwrap()
                .surface
                .as_ref()
                .unwrap()
                .mark_trim_cache_face_modified();
            b.set_editing_enabled(true);
        }
        let p = calculate_an_internal_point(&k, &mut b, f).unwrap();
        b.set_editing_enabled(false);
        assert!(
            (p.z - 50.0).abs() < 1e-9 && p.x > 0.0 && p.x < 50.0 && p.y > 0.0 && p.y < 50.0,
            "{p:?}"
        );
        // the two vertices on the first line are raised to their edges' tolerance, the
        // other two are not met at an edge's end
        let mut tols: Vec<f64> = face_vertices
            .iter()
            .map(|&v| b.vertex(v).unwrap().tolerance)
            .collect();
        tols.sort_by(f64::total_cmp);
        assert_eq!(tols, [vertex_tol, vertex_tol, edge_tol, edge_tol]);
        // the raised two are the ends of one edge, the one the line runs along
        let raised: Vec<_> = face_vertices
            .iter()
            .copied()
            .filter(|&v| b.vertex(v).unwrap().tolerance == edge_tol)
            .collect();
        assert!(edges.iter().any(|&e| {
            let ends = crate::topology::edge::vertices(&b, e, None).unwrap();
            ends.len() == 2 && raised.iter().all(|&v| ends.contains(&Some(v)))
        }));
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

    /// A face that keeps the UV domain of a larger one it was cut from (solidcraft#36950): the
    /// 50 square top of a block, its domain 42 times as wide and as high, so that the lines
    /// spread over the domain are 100 apart and the square lies between two of them each way.
    /// The point and samples come from lines spread over its own trim curves, in place and on
    /// the snapshot.
    #[test]
    fn an_internal_point_of_a_face_between_the_lines_over_its_domain() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 50.0, 50.0, 50.0).unwrap();
        let f = *b
            .face_list()
            .iter()
            .find(|&&f| {
                crate::topology::face::p4::vertices(&b, f, None, false, None)
                    .unwrap()
                    .iter()
                    .all(|&v| (b.vertex(v).unwrap().point.z - 50.0).abs() < 1e-9)
            })
            .unwrap();
        let own = calculate_uv_domain_from_uv_trim_curves(&k, &mut b, f).unwrap();
        let wide = |lo: f64, hi: f64| {
            let w = hi - lo;
            (lo - 20.5 * w, lo + 21.5 * w)
        };
        let (u0, u1) = wide(own.u_min(), own.u_max());
        let (v0, v1) = wide(own.v_min(), own.v_max());
        b.face_mut(f).unwrap().uv_domain = Extent2d::from_bounds(u0, v0, u1, v1);

        let inside = |p: Point3| {
            (p.z - 50.0).abs() < 1e-9 && p.x > 0.0 && p.x < 50.0 && p.y > 0.0 && p.y < 50.0
        };
        let snap = calculate_an_internal_point_snapshot(&k, &b, f).unwrap();
        assert!(inside(snap), "{snap:?}");
        let p = calculate_an_internal_point(&k, &mut b, f).unwrap();
        assert!(inside(p), "{p:?}");
        let samples = interior_line_samples(&k, &mut b, f, 0.5).unwrap();
        assert!(
            !samples.is_empty() && samples.iter().all(|&q| inside(q)),
            "{samples:?}"
        );
    }

    #[test]
    fn fix_uv_trim_curves_clamps_out_of_domain_vertex_drop_to_uv_domain() {
        use crate::nurbs::math::CPoint;
        let k = &mut Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 10.0, 10.0)
            .unwrap();
        let (eu, f, dom, tv) = b
            .edgeuses()
            .ids()
            .find_map(|eu| {
                let (Some(_), Some(h)) = eu1::uv_trim_curve(&b, eu).ok()? else {
                    return None;
                };
                if h != eu {
                    return None;
                }
                let f = eu1::face(&b, eu).ok()??;
                let dom = uv_domain(&b, f).ok()?;
                let ivl = held_curve(&b, eu).ok()?.natural_interval();
                let tv = if eu1::orientation(&b, eu).ok()? == OrientType::Same {
                    ivl.min()
                } else {
                    ivl.max()
                };
                let p = held_curve(&b, eu).ok()?.evaluate_point(k, tv).ok()?;
                ((p.x - dom.max().x).abs() < 1e-6).then_some((eu, f, dom, tv))
            })
            .expect("box trim starting or ending on u_max");

        let prev = eu1::cw_edgeuse(&b, eu).unwrap().unwrap();
        let vu = eu1::vertexuse(&b, eu).unwrap().unwrap();
        let v = b.vertexuse(vu).unwrap().vertex.unwrap();

        // Replace `eu`'s trim with a straight span that leaves a small corner gap, so
        // `fix_uv_trim_curves` moves both ends to the vertex drop point.
        let ivl = held_curve(&b, eu).unwrap().natural_interval();
        let (t0, t1) = (ivl.min(), ivl.max());
        let same = tv == t0;
        let tf = if same { t1 } else { t0 };
        let at_vertex = held_curve(&b, eu).unwrap().evaluate_point(k, tv).unwrap();
        let far = held_curve(&b, eu).unwrap().evaluate_point(k, tf).unwrap();
        let dir = (far - at_vertex) * (1.0 / far.distance(at_vertex));
        let pulled_back = at_vertex + dir * 1e-3;
        let (start, end) = if same {
            (pulled_back, far)
        } else {
            (far, pulled_back)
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

        // Populate `vertex_face_gap` and perturb `face_uv` past `dom.max().x` (simulating
        // a seam-wrapped global drop landing slightly outside a periodic surface bound).
        vu1::vertex_face_gap(k, &mut b, vu, true).unwrap();
        b.vertexuse_mut(vu).unwrap().vertex_face_gap.face_uv =
            Point2::new(dom.max().x + 5e-4, at_vertex.y);
        assert_eq!(eu1::face(&b, prev).unwrap(), Some(f));

        assert!(fix_uv_trim_curves(k, &mut b, eu, prev, v, 1e-5, 1e-3, &dom).unwrap());
        let after_eu = held_curve(&b, eu).unwrap().evaluate_point(k, tv).unwrap();
        assert!(
            dom.contains_point(Point2::new(after_eu.x, after_eu.y), 1e-12),
            "edited trim endpoint escaped domain: {after_eu:?} vs {dom:?}"
        );
    }

    /// The iso lines `points_in_face_drawing` classifies, told whether the face has a seam
    /// (and so, on a face without one, passing over the vertices and trim curves whose UV
    /// hulls the line's does not reach), classify exactly as without the hint: the same
    /// intervals (to the bit, in their `Debug` form) and the same B-rep after (the UV trims
    /// and gaps the classification makes). On a holed plate and on a cylinder's side (a face
    /// with a seam, where the hint is `Some(true)` and nothing is passed over); and
    /// `points_in_face` gives the same points on fresh copies of each.
    #[test]
    fn seam_hinted_iso_line_classification_matches_the_unhinted_one() {
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;
        let line = |a: (f64, f64), b: (f64, f64)| {
            Curve::from(
                create_line_segment(Point3::new(a.0, a.1, 0.0), Point3::new(b.0, b.1, 0.0))
                    .unwrap(),
            )
        };
        let square = |x: f64, y: f64, w: f64| {
            let c = [(x, y), (x + w, y), (x + w, y + w), (x, y + w), (x, y)];
            c.windows(2).map(|s| line(s[0], s[1])).collect::<Vec<_>>()
        };
        let mut curves = square(0.0, 0.0, 100.0);
        for i in 0..6 {
            for j in 0..6 {
                curves.extend(square(
                    8.0 + 15.0 * f64::from(i),
                    8.0 + 15.0 * f64::from(j),
                    6.0,
                ));
            }
        }
        let mut k = Kernel::default();
        let plate = create_planar_faces(&mut k, &curves).unwrap();
        let plate_face = plate.faces().ids().next().unwrap();
        let cylinder =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let side = cylinder
            .faces()
            .ids()
            .find(|&f| {
                matches!(
                    cylinder
                        .face(f)
                        .unwrap()
                        .surface
                        .as_ref()
                        .map(Surface::kind),
                    Some(SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        let cone =
            crate::primitive::api_primitives::create_cone(&mut k, Point3::ZERO, 5.0, 0.0, 15.0)
                .unwrap();
        let cone_side = cone
            .faces()
            .ids()
            .find(|&f| {
                matches!(
                    cone.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        // cylinder & cone sides have seams (cone also has an apex pole); the plate has none
        assert_eq!(
            crate::query::face::p2::face_has_seam(&k, &plate, plate_face),
            Some(false)
        );
        assert_eq!(
            crate::query::face::p2::face_has_seam(&k, &cylinder, side),
            Some(true)
        );
        assert_eq!(
            crate::query::face::p2::face_has_seam(&k, &cone, cone_side),
            Some(true)
        );

        for (brep, f) in [(&plate, plate_face), (&cylinder, side), (&cone, cone_side)] {
            let dom = brep.face(f).unwrap().uv_domain;
            let hint = crate::query::face::p2::face_has_seam(&k, brep, f);
            let (mut plain, mut hinted) = (
                brep.clone_standing_for_self().unwrap(),
                brep.clone_standing_for_self().unwrap(),
            );
            let tol = brep.face(f).unwrap().tolerance;
            for i in 0..13 {
                let u = dom.u_interval().evaluate((f64::from(i) + 0.5) / 13.0);
                let uv_line = Curve::from(
                    BSplineCurve::create_line_segment(
                        2,
                        Point3::new(u, dom.min().y, 0.0),
                        Point3::new(u, dom.max().y, 0.0),
                    )
                    .unwrap(),
                );
                let want =
                    classify_curve_on_face_in_place(&k, &mut plain, f, &uv_line, true, tol, 0)
                        .unwrap();
                let got = classify_curve_on_face_in_place_with_seams(
                    &k,
                    &mut hinted,
                    f,
                    &uv_line,
                    tol,
                    hint,
                )
                .unwrap();
                assert_eq!(format!("{got:?}"), format!("{want:?}"), "u = {u}");
            }
            // the trims, gaps and tolerances the classifications made
            assert_eq!(
                format!("{:?}", hinted.edgeuses()),
                format!("{:?}", plain.edgeuses())
            );
            assert_eq!(
                format!("{:?}", hinted.vertexuses()),
                format!("{:?}", plain.vertexuses())
            );
            assert_eq!(
                format!("{:?}", hinted.edges()),
                format!("{:?}", plain.edges())
            );
            assert_eq!(
                format!("{:?}", hinted.vertices()),
                format!("{:?}", plain.vertices())
            );

            // `points_in_face` is deterministic and succeeds across planar/seam/pole faces.
            let (mut a, mut c) = (
                brep.clone_standing_for_self().unwrap(),
                brep.clone_standing_for_self().unwrap(),
            );
            let mut ka = Kernel::default();
            let mut kc = Kernel::default();
            let pa = points_in_face(&mut ka, &mut a, f, 3).unwrap();
            let pc = points_in_face(&mut kc, &mut c, f, 3).unwrap();
            assert_eq!(pa, pc);
            assert_eq!(pa.uv.len(), 3);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
