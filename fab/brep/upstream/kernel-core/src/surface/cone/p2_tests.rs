
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;

    fn kernel() -> Kernel {
        Kernel::default()
    }

    /// The r 40 corner of the battery case's plan outline (#13536): a 0.156 rad arc about
    /// (-133.12369073537272, -163.5) extruded along z from -1 to 93, its NURBS form as the
    /// record holds it, which SolidCraft's import recognises. The cylinder recogniser finds the
    /// cylinder on the form at bound 0, with the extrusion's axis. (Their end circles were
    /// fitted through samples: its axis tilted 1.44e-13 rad, 1.35e-11 mm
    /// off the form at the top, so the case wall had no exact class and its shell was
    /// refused.)
    #[test]
    fn an_extruded_short_arc_is_recognised_on_its_form() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::surface::implicit::{lies_on, AnalyticSupport};
        let k = kernel();
        let w = 0.996_964_674_751_439_2;
        // (x w, y w, w) of each column, at z = -1 and 93
        let columns = [
            (-133.123_690_735_372_72, -203.5, 1.0),
            (-129.605_407_717_687_06, -202.882_311_311_917_87, w),
            (-126.914_177_375_687_37, -203.015_085_016_179_46, 1.0),
        ];
        let net = columns
            .into_iter()
            .map(|(x, y, w)| vec![CPoint::new(x, y, -w, w), CPoint::new(x, y, 93.0 * w, w)])
            .collect();
        let knot = 6.234_728_055_932_869;
        let nurb = Nurb::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, knot, knot, knot],
            vec![0.0, 0.0, 94.0, 94.0],
        )
        .unwrap();
        let form = BSplineSurface::from_nurb(nurb, false);
        let found = [Cone::is_nurb_surface_cylinder(&k, &form, 1.0).unwrap()];
        for cone in found {
            let surface = crate::surface::surface::Surface::from(cone.expect("a cylinder"));
            let support = AnalyticSupport::of(&surface).expect("an analytic surface");
            assert!(lies_on(&form, &support.implicit()).unwrap(), "{support:?}");
            let (AnalyticSupport::Cylinder { placement, .. }
            | AnalyticSupport::Cone { placement, .. }) = support
            else {
                panic!("{support:?}");
            };
            let axis = placement.z_axis();
            assert!(axis.x.abs() < 1e-15 && axis.y.abs() < 1e-15, "{axis:?}");
        }
    }

    /// #16488: a wall of radius 201 mm over a 0.046 degree arc, extruded 100 mm along x from
    /// x = -95 (a body moved 95 mm along its cylinder's axis), its NURBS form exact to
    /// rounding. The recogniser's frame is made from the form's ruling, so the generator it
    /// starts lies on the form at its start corner: the kernel's check compares the two to
    /// 2.8e-8 mm, and a normal found from the legs of so short an arc is tilted by about
    /// 1.6e-10 rad, 3.3e-8 mm at that radius. The second form has a very short first
    /// segment followed by a wide one: its frame does not depend on the first segment's leg.
    #[test]
    fn an_extruded_very_short_arc_has_its_generator_on_the_form() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::surface::implicit::{lies_on, AnalyticSupport};
        let k = kernel();
        let (radius, start) = (201.0_f64, 1.234_f64);
        let (cy, cz) = (-107.916_728_995_484_4, 248.198_661_548_332_04);
        let on = |a: f64, r: f64| (cy + r * det::cos(a), cz + r * det::sin(a));
        let short = 0.046_f64.to_radians();
        for sweeps in [vec![short], vec![short, 0.7]] {
            // the arc's points (y, z) and weights: each segment's ends then its middle
            let mut arc = vec![(on(start, radius), 1.0)];
            let mut knots = vec![0.0; 3];
            let mut at = start;
            for sweep in &sweeps {
                let w = det::cos(0.5 * sweep);
                arc.push((on(at + 0.5 * sweep, radius / w), w));
                at += sweep;
                arc.push((on(at, radius), 1.0));
                knots.extend([(at - start) * radius; 2]);
            }
            knots.truncate(knots.len() - 2);
            knots.extend([(at - start) * radius; 3]);
            let net = arc
                .into_iter()
                .map(|((y, z), w)| {
                    vec![
                        CPoint::new(-95.0 * w, y * w, z * w, w),
                        CPoint::new(5.0 * w, y * w, z * w, w),
                    ]
                })
                .collect();
            let nurb = Nurb::new(net, 2, 1, knots, vec![0.0, 0.0, 100.0, 100.0]).unwrap();
            let form = BSplineSurface::from_nurb(nurb, false);
            let cone = Cone::is_nurb_surface_cylinder(&k, &form, 1.0)
                .unwrap()
                .expect("a cylinder");
            let surface = crate::surface::surface::Surface::from(cone);
            let support = AnalyticSupport::of(&surface).expect("an analytic surface");
            assert!(lies_on(&form, &support.implicit()).unwrap(), "{support:?}");
            let (AnalyticSupport::Cylinder {
                placement,
                radius: r,
            }
            | AnalyticSupport::Cone {
                placement,
                base_radius: r,
                ..
            }) = support
            else {
                panic!("{support:?}");
            };
            let axis = placement.z_axis();
            assert!(axis.y.abs() < 1e-15 && axis.z.abs() < 1e-15, "{axis:?}");
            // the start corner at x = -95 is on the generator the cylinder starts
            let (y, z) = on(start, radius);
            let from_axis = placement.origin() + r * placement.x_axis() - Vec3::new(-95.0, y, z);
            assert!(from_axis.cross(axis).length() < 1e-11, "{from_axis:?}");
        }
    }

    /// The #17462 wall's NURBS form (see the test below), its middle control points moved
    /// by `nudge` (in both rows, so the rows stay translates).
    fn short_arc_wall(nudge: Vec3) -> BSplineSurface {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        let w = 0.999_999_998_985_303_8;
        // (x w, y w, z w, w), as the record holds them
        let row = |p: [[f64; 3]; 3]| -> Vec<CPoint> {
            p.iter()
                .zip([(1.0, Vec3::ZERO), (w, nudge * w), (1.0, Vec3::ZERO)])
                .map(|(&[x, y, z], (w, d))| CPoint::new(x + d.x, y + d.y, z + d.z, w))
                .collect()
        };
        let net = vec![
            row([
                [4.770_516_121_717_348, -29.0, 58.638_980_067_614_24],
                [
                    4.774_450_686_714_966,
                    -28.999_999_970_573_803,
                    58.639_563_676_146_95,
                ],
                [4.778_385_209_010_169, -29.0, 58.640_147_758_206_49],
            ]),
            row([
                [4.770_516_121_717_353, -82.0, 58.638_980_067_614_24],
                [
                    4.774_450_686_714_971,
                    -81.999_999_916_794_9,
                    58.639_563_676_146_95,
                ],
                [4.778_385_209_010_175, -82.0, 58.640_147_758_206_49],
            ]),
        ];
        let knot = 0.007_955_252_114_514_06;
        let nurb = Nurb::new(
            net,
            1,
            2,
            vec![0.0, 0.0, 53.0, 53.0],
            vec![0.0, 0.0, 0.0, knot, knot, knot],
        )
        .unwrap();
        BSplineSurface::from_nurb(nurb, false)
    }

    /// #17462: the wall a linear sweep made from 0.008 mm of a spline, a 0.005 degree arc of
    /// radius 88 mm swept 53 mm along -y, its NURBS form as the app's flat arrays carry it
    /// (rows exact translates). The legs' normal of so short an arc is 2e-8 rad off the
    /// ruling, past the angular zero both recoveries held it to, so the form, which is the
    /// cylinder's own, was refused. It is a cylinder on the form with the ruling's axis.
    #[test]
    fn a_very_short_extruded_arc_is_a_cylinder_whatever_its_legs_normal() {
        use crate::surface::implicit::{lies_on, AnalyticSupport};
        let k = kernel();
        let form = short_arc_wall(Vec3::ZERO);
        let cone = Cone::is_nurb_surface_cylinder(&k, &form, 1.0)
            .unwrap()
            .expect("a cylinder");
        let surface = crate::surface::surface::Surface::from(cone);
        let support = AnalyticSupport::of(&surface).expect("an analytic surface");
        assert!(lies_on(&form, &support.implicit()).unwrap(), "{support:?}");
        let (AnalyticSupport::Cylinder { placement, .. } | AnalyticSupport::Cone { placement, .. }) =
            support
        else {
            panic!("{support:?}");
        };
        let axis = placement.z_axis();
        assert!(axis.x.abs() < 1e-15 && axis.z.abs() < 1e-15, "{axis:?}");
    }

    /// #18415 review: the chord recovery holds the arc's control points to the circle only
    /// within `pt_tol` (1.4e-8 here). The #17462 wall with its middle control points moved
    /// 5e-9 mm off the circle, square to the chord in the arc's plane, passes every one of
    /// those checks, but its net is not the cylinder's: the copy is refused rather than
    /// labelled as that cylinder, and the surface stays a B-spline.
    #[test]
    fn a_short_arc_wall_off_its_circle_by_less_than_the_zero_is_no_cylinder() {
        let k = kernel();
        let chord = Vec3::new(
            4.778_385_209_010_169 - 4.770_516_121_717_348,
            0.0,
            58.640_147_758_206_49 - 58.638_980_067_614_24,
        );
        let across = Vec3::new(-chord.z, 0.0, chord.x).unitize().unwrap();
        let wall = short_arc_wall(across * 5e-9);
        assert!(Cone::is_nurb_surface_cylinder(&k, &wall, 1.0)
            .unwrap()
            .is_none());
    }

    /// An imported DXF's arc of radius 914 mm over 0.042 degrees, its middle point 2e-10 mm off
    /// the chord's bisector (legs 4.1e-10 apart), extruded: a cylinder that lies on its form.
    #[test]
    fn a_nearly_straight_extruded_arc_is_a_cylinder_on_its_form() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::surface::implicit::{lies_on, AnalyticSupport};
        let k = kernel();
        let w = 0.999_999_932_288_002_3;
        let arc = [
            (-0.726_592_329_545_042, -0.663_054_545_454_542_7, 1.0),
            (-0.957_803_291_296_617_6, -0.418_702_097_341_421_05, w),
            (-1.189_194_034_090_625_5, -0.174_519_886_363_658_4, 1.0),
        ];
        let net = arc
            .into_iter()
            .map(|(x, y, w)| {
                vec![
                    CPoint::new(x * w, y * w, 0.6 * w, w),
                    CPoint::new(x * w, y * w, w, w),
                ]
            })
            .collect();
        let length = 2.0 * 3.68e-4 * 914.0;
        let nurb = Nurb::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, length, length, length],
            vec![0.0, 0.0, 0.4, 0.4],
        )
        .unwrap();
        let form = BSplineSurface::from_nurb(nurb, false);
        let cone = Cone::is_nurb_surface_cylinder(&k, &form, 1.0)
            .unwrap()
            .expect("a cylinder");
        let surface = crate::surface::surface::Surface::from(cone);
        let support = AnalyticSupport::of(&surface).expect("an analytic surface");
        assert!(lies_on(&form, &support.implicit()).unwrap(), "{support:?}");
        let (AnalyticSupport::Cylinder { placement, radius }
        | AnalyticSupport::Cone {
            placement,
            base_radius: radius,
            ..
        }) = support
        else {
            panic!("{support:?}");
        };
        assert!((radius - 914.0).abs() < 1.0, "{radius}");
        let axis = placement.z_axis();
        assert!(axis.x.abs() < 1e-15 && axis.y.abs() < 1e-15, "{axis:?}");
    }

    /// A rational quadratic of half sweep 78 degrees whose middle point is moved along the chord
    /// by twice the point zero: within the chord test's bound, so the arc is recovered.
    #[test]
    fn a_wide_arc_with_its_middle_point_off_the_bisector_is_a_chord_arc() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;
        let k = kernel();
        let (r, half) = (10.0_f64, 78.0_f64.to_radians());
        let (sin, cos) = det::sin_cos(half);
        let w = cos;
        let (x, y) = (r * cos, r * sin);
        let zero = EFF_ZERO * 100.0 * (1.0 + 2.0 * y);
        let arc = [(x, -y, 1.0), (r / w, 2.0 * zero, w), (x, y, 1.0)];
        let points = arc
            .into_iter()
            .map(|(x, y, w)| CPoint::new(x * w, y * w, 0.0, w))
            .collect();
        let nurb = NurbCurve::new(points, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        let curve = BSplineCurve::from_nurb(nurb, 3, false);
        let arc = iso_arc_from_chord(&k, &curve, zero, Some(Vec3::new(0.0, 0.0, 1.0)))
            .unwrap()
            .expect("an arc");
        assert!((arc.radius - r).abs() < 1e-9, "{}", arc.radius);
    }

    /// #16488: a form whose rows are not exact translates. A unit-radius arc of 1 rad about
    /// the x axis, extruded 1 mm along x, whose top row is turned about the axis by `turn`.
    /// The recogniser holds the arcs' X axes to `EFF_ZERO_SQRT` radians, so a turn of half
    /// that is a cylinder whose axis is the ruling's direction (tilted from x by about the
    /// turn), and a turn of four times it is not a cylinder.
    #[test]
    fn a_top_row_turned_about_the_axis_is_a_cylinder_within_the_angle_tolerance_only() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::surface::implicit::AnalyticSupport;
        let k = kernel();
        let sweep = 1.0_f64;
        let w = det::cos(0.5 * sweep);
        let row = |turn: f64, x: f64| -> Vec<CPoint> {
            [
                (0.0, 1.0, 1.0),
                (0.5 * sweep, 1.0 / w, w),
                (sweep, 1.0, 1.0),
            ]
            .iter()
            .map(|&(a, r, weight): &(f64, f64, f64)| {
                let (y, z) = (r * det::cos(a + turn), r * det::sin(a + turn));
                CPoint::new(x * weight, y * weight, z * weight, weight)
            })
            .collect()
        };
        let form = |turn: f64| {
            let (bot, top) = (row(0.0, 0.0), row(turn, 1.0));
            let net = (0..3).map(|i| vec![bot[i], top[i]]).collect();
            let nurb = Nurb::new(
                net,
                2,
                1,
                vec![0.0, 0.0, 0.0, sweep, sweep, sweep],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap();
            BSplineSurface::from_nurb(nurb, false)
        };
        let near = Cone::is_nurb_surface_cylinder(&k, &form(0.5 * EFF_ZERO_SQRT), 1.0)
            .unwrap()
            .expect("a cylinder within the angle tolerance");
        let surface = crate::surface::surface::Surface::from(near);
        let support = AnalyticSupport::of(&surface).expect("an analytic surface");
        let (AnalyticSupport::Cylinder { placement, .. } | AnalyticSupport::Cone { placement, .. }) =
            support
        else {
            panic!("{support:?}");
        };
        let tilt = (placement.z_axis() - Vec3::new(1.0, 0.0, 0.0)).length();
        assert!(tilt > 0.0 && tilt < 2.0 * EFF_ZERO_SQRT, "{tilt:e}");
        assert!(
            Cone::is_nurb_surface_cylinder(&k, &form(4.0 * EFF_ZERO_SQRT), 1.0)
                .unwrap()
                .is_none()
        );
    }

    /// A canonical cylinder of radius 2.94 (the goldens' gen0196), its net reaching ±1.2e6
    /// along its axis, recognised at a thousandth of the default tolerance. Its control points
    /// are known to the rounding of coordinates that large (about 2.3e-10), which turns its
    /// middle circle's plane by about 2.5e-11 rad, more than that scaled tolerance (1.75e-11
    /// rad): the circle checks take at least the angle that rounding allows, so the cylinder is
    /// still found (#13536).
    fn canonical(k: &Kernel, bot: f64, top: f64, h: f64, swap: bool, inside: bool) -> Cone {
        Cone::create_canonical(k, &Axis2Placement::IDENTITY, bot, top, h, swap, inside).unwrap()
    }

    /// fork dfc7cb6 (`sm_GetEllipseTrimIntervals` / `sm_IsConePointInTrimDomain`,
    /// `if(!SmSurface::STEPInversionAnswered(eInv)) { SER(eInv) ; }`): a point off the
    /// generator is an answer, read as exterior, and a point on the cone inverts.
    /// Coverage only: the failure passed on (a failed start-plane transform,
    /// `CCWAngleBetween` on a zero projection) is screened out by the transform's own
    /// axis and projection checks for every finite input.
    #[test]
    fn cone_inversion_answers_read_as_locations() {
        let k = kernel();
        let cone = canonical(&k, 2.0, 2.0, 3.0, false, false);
        let off = Point3::new(3.0, 0.0, 1.0);
        assert_eq!(
            cone_inversion(&k, &cone, off, 1e-9).unwrap().0,
            LocationType::Exterior
        );
        let on = Point3::new(0.0, 2.0, 1.0);
        assert_ne!(
            cone_inversion(&k, &cone, on, 1e-9).unwrap().0,
            LocationType::Exterior
        );
    }

    #[test]
    fn recognises_its_own_nurb() {
        let k = kernel();
        for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
            let cone = canonical(&k, 2.0, 1.0, 3.0, swap, inside);
            let found = Cone::is_nurb_surface_cone(&k, cone.rev().base(), 1.0)
                .unwrap()
                .unwrap();
            assert!((found.bot_radius() - cone.bot_radius()).abs() < 1e-9);
            assert!((found.top_radius() - cone.top_radius()).abs() < 1e-9);
            assert_eq!(found.rev().swap_uv(), swap);
        }
    }

    /// A cone whose narrow end is 3.8e-6 from its apex (radius 3.76e-6, then 3.175 at 1.9077
    /// up: a half-angle of 59 degrees), recognised from its own NURB at the origin, 100 mm and
    /// 1,000 mm from it, with its axis along y and its x-axis along z. Its frame and the
    /// angles of its parameters are taken where they keep their digits (the larger end
    /// circle's x-axis; the larger end circle's sweep angles), so the recognised cone's
    /// formula agrees with its own NURB at the converted parameters (test 8 of the surface
    /// check) and with the input net, within that test's tolerance, wherever it sits. Taken
    /// from the narrow end circle, whose x-axis and angles carry the coordinates' rounding
    /// over 3.76e-6, the formula was 7.2e-9 from its own NURB at 100 mm (gate 1.05e-9).
    #[test]
    fn a_cone_ending_near_its_apex_is_recognised_wherever_it_sits() {
        use crate::surface::surface::{Surface, SurfaceKind};
        let k = kernel();
        let (bot, top, height) = (3.760_021e-6, 3.175, 1.907_730_211);
        // each orientation of the net, its parameters as made and stretched to [0, 1e9]
        let forms = [false, true].into_iter().flat_map(|swap| {
            [false, true]
                .into_iter()
                .flat_map(move |inside| [false, true].map(|stretched| (swap, inside, stretched)))
        });
        for (at, (swap, inside, stretched)) in [0.0, 100.0, 1000.0]
            .into_iter()
            .flat_map(|at| forms.clone().map(move |form| (at, form)))
        {
            let place = Axis2Placement::new(
                Point3::new(-at, -1.05 * at, 0.76 * at),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(1.0, 0.0, 0.0),
            );
            let mut cone =
                Cone::create_canonical(&k, &place, bot, top, height, swap, inside).unwrap();
            if stretched {
                cone.reparameterize(&k, &Extent2d::from_bounds(0.0, 0.0, 1.0e9, 1.0e9))
                    .unwrap();
            }
            let net = cone.rev().base();
            let found = Cone::is_nurb_surface_cone(&k, net, 1.0).unwrap().unwrap();
            let s = Surface::new(SurfaceKind::Cone(Box::new(found)));
            let SurfaceKind::Cone(c) = s.kind() else {
                unreachable!()
            };
            let anal = c.rev().step_uv_domain();
            for (fu, fv) in [(0.4567, 0.7654), (0.1, 0.05), (0.9, 0.95), (0.5, 0.5)] {
                let step_uv = anal.evaluate(fu, fv);
                let nurb_uv = s.convert_uv_from_step_to_nurbs(&k, step_uv).unwrap();
                let p = s.evaluate_step_point(&k, step_uv).unwrap();
                let gate = EFF_ZERO * 10.0 * (1.0 + p.max_dimension());
                let own = p.distance(s.evaluate_point(&k, nurb_uv).unwrap());
                let form = p.distance(net.evaluate_point(nurb_uv).unwrap());
                let case = format!("{at} mm {swap} {inside} {stretched} ({fu}, {fv})");
                assert!(own <= gate, "{case}: {own:e} from its NURB, gate {gate:e}");
                assert!(
                    form <= gate,
                    "{case}: {form:e} from the input, gate {gate:e}"
                );
            }
        }
    }

    /// A line through the axis sweeps a double cone: its end circles start half a turn apart,
    /// which `twisted` refuses before either one's x-axis is taken, however narrow the near one.
    #[test]
    fn a_double_cone_through_its_apex_is_not_recognised_as_a_cone() {
        use crate::curve::line::Line;
        use crate::surface::surf_of_revolution::SurfOfRevolution;
        let k = kernel();
        let origin = Vec3::new(128.0, 0.0, 0.0);
        for near in [1.0 / 262_144.0, 1.0] {
            let mut l = Line::from_points(
                origin + Vec3::new(near, 0.0, 0.0),
                origin + Vec3::new(-4.0, 0.0, 2.0),
                3,
            );
            l.make_nurb().unwrap();
            let domain = Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0);
            let mut s =
                SurfOfRevolution::new(&k, Curve::from(l), origin, Vec3::X, Vec3::Y, domain, false)
                    .unwrap();
            s.make_nurb(&k).unwrap();
            let found = Cone::is_nurb_surface_cone(&k, s.base(), 1.0).unwrap();
            assert!(found.is_none(), "near radius {near}");
        }
    }

    #[test]
    fn nearly_flat_cone_keeps_its_analytic_parametrisation() {
        use crate::surface::implicit::AnalyticSupport;
        use crate::surface::surface::Surface;

        let k = kernel();
        for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
            for top in [1.95, 2.05] {
                let cone = canonical(&k, 2.0, top, 5.0e-7, swap, inside);
                let form = cone.rev().base();
                let found = Cone::is_nurb_surface_cone(&k, form, 1.0)
                    .unwrap()
                    .expect("a shallow cone is still a cone");
                assert!((found.bot_radius() - cone.bot_radius()).abs() < 1e-12);
                assert!((found.top_radius() - cone.top_radius()).abs() < 1e-12);
                assert_eq!(found.rev().swap_uv(), swap);
                let support = AnalyticSupport::of(&Surface::from(cone.clone())).unwrap();
                support.build(&k, form.copy()).unwrap();
            }
        }
        let tiny = canonical(&k, 2.0e-6, 2.5e-6, 8.0e-7, false, false);
        assert!(Cone::is_nurb_surface_cone(&k, tiny.rev().base(), 1.0)
            .unwrap()
            .is_none());
    }

    #[test]
    fn trim_with_domain_keeps_the_shape() {
        let k = kernel();
        for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut cone = canonical(&k, 2.0, 1.0, 3.0, swap, inside);
            let d = cone.rev().base().natural_uv_domain();
            let (lo, hi) = (d.min(), d.max());
            let trim = Extent2d::from_bounds(
                lo.x + 0.25 * (hi.x - lo.x),
                lo.y + 0.125 * (hi.y - lo.y),
                lo.x + 0.75 * (hi.x - lo.x),
                lo.y + 0.5 * (hi.y - lo.y),
            );
            cone.trim_with_domain(&k, &trim).unwrap();
            let nd = cone.rev().base().natural_uv_domain();
            assert!(nd.is_contained_by(&trim, 1e-12) && trim.is_contained_by(&nd, 1e-12));
            let p = cone.rev().base().evaluate_point(trim.max()).unwrap();
            let back = cone.convert_uv_from_nurbs_to_step(&k, trim.max()).unwrap();
            let q = cone.evaluate_step_point(back).unwrap();
            assert!((p - q).length() < 1e-9);
            // the cone through the trimmed corner keeps its radius at that height
            let r = (p.x * p.x + p.y * p.y).sqrt();
            assert!((r - cone.radius(p.z)).abs() < 1e-9);
            // a domain outside the current one is rejected
            assert!(cone.trim_with_domain(&k, &d).is_err());
        }
    }

    /// An end iso curve that cannot be made is told apart from ends that are not circular:
    /// its construction's error comes back for the rebuild to chain as its cause.
    #[test]
    fn end_circles_keep_an_iso_construction_error() {
        let k = kernel();
        let cone = canonical(&k, 2.0, 1.0, 3.0, false, false);
        let base = cone.rev().base();
        let d = base.natural_uv_domain();
        let (lo, hi) = (d.min().y, d.max().y);
        let tol = 1e-9;
        assert!(matches!(
            end_circles(&k, base, SurfParamType::V, hi, lo, tol).unwrap(),
            EndCircles::Found(..)
        ));
        // a knot far outside the domain: the iso curve's construction fails
        let far = hi + 1.0e6 * (hi - lo);
        let EndCircles::IsoFailed(e) =
            end_circles(&k, base, SurfParamType::V, far, lo, tol).unwrap()
        else {
            panic!("an iso curve outside the domain is not made");
        };
        assert!(!e.is_unported_or_cancelled(), "{e}");
        // a flat net's ends are lines: not circular, and no error
        let flat = BSplineSurface::create_bilinear_surface(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        assert!(matches!(
            end_circles(&k, &flat, SurfParamType::V, 1.0, 0.0, tol).unwrap(),
            EndCircles::NotCircular
        ));
    }

    #[test]
    fn rejects_non_cones() {
        let k = kernel();
        let bs = BSplineSurface::create_bilinear_surface(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        assert!(Cone::is_nurb_surface_cone(&k, &bs, 1.0).unwrap().is_none());
    }

    #[test]
    fn rebuild_keeps_the_cone() {
        let k = kernel();
        let mut cone = canonical(&k, 2.0, 1.0, 3.0, false, false);
        let before = cone.clone();
        cone.rebuild_step_from_nurb_parameters(&k).unwrap();
        assert!((cone.base_radius() - before.base_radius()).abs() < 1e-9);
        assert!((cone.semi_angle_deg() - before.semi_angle_deg()).abs() < 1e-7);
    }

    // Edit the actual homogeneous NURB net, as SwapUV/canonicalisation can do,
    // while retaining the object's SmCylinder class and its old analytic state.
    fn edit_last_radius(cone: &mut Cone, factor: f64) {
        let swap = cone.rev().swap_uv();
        let s = cone.base_mut().get_or_create_gw_nurb().unwrap();
        let (n, m) = (s.n(), s.m());
        for i in 0..=n {
            for j in 0..=m {
                if if swap { i == n } else { j == m } {
                    let p = s.cpt_mut(i, j).unwrap();
                    p.x *= factor;
                    p.y *= factor;
                }
            }
        }
    }

    fn edited_cylinder(k: &Kernel, radius: f64, top: f64, swap: bool, inside: bool) -> Cone {
        edited_cylinder_at(k, Vec3::ZERO, radius, top, swap, inside)
    }

    fn edited_cylinder_at(
        k: &Kernel,
        origin: Point3,
        radius: f64,
        top: f64,
        swap: bool,
        inside: bool,
    ) -> Cone {
        let mut c = Cone::new_cylinder_bounded(
            origin,
            Vec3::X,
            Vec3::Y,
            radius,
            0.0,
            360.0,
            3.0,
            swap,
            inside,
            false,
        );
        c.make_nurb(k).unwrap();
        edit_last_radius(&mut c, top / radius);
        c
    }

    #[test]
    fn rebuild_cylinder_roundoff_preserves_zero_semi_angle() {
        let k = kernel();
        // The radii recovered in issue #713, plus both sides of the rounding
        // allowance at different model scales and in both parameter directions.
        for (radius, top) in [(9.0000000000985, 9.0000000000757)].into_iter().chain(
            [0.009, 9.0, 90_000.0]
                .into_iter()
                .flat_map(|r| [-0.5, 0.5].map(|sign| (r, r + sign * EFF_ZERO_SQRT * (1.0 + r)))),
        ) {
            for swap in [false, true] {
                for inside in [false, true] {
                    let mut c = edited_cylinder(&k, radius, top, swap, inside);
                    c.rebuild_step_from_nurb_parameters(&k).unwrap();
                    assert!(c.is_cylinder_class());
                    assert_eq!(c.semi_angle_deg(), 0.0, "{radius} {top} {swap} {inside}");
                    let mean = (radius + top) / 2.0;
                    assert!((c.base_radius() - mean).abs() < 1e-12 * (1.0 + mean));
                    assert_eq!(c.bot_radius(), c.top_radius());
                }
            }
        }
    }

    /// WR-385 (#16982 review): a cylinder rebuilt from near-equal end radii keeps its
    /// NURB on the analytic cylinder. Every control point (weight divided out) lies the
    /// cylinder's radius from its axis, or `sqrt 2` times it for a corner of weight
    /// `sqrt(2)/2`, up to rounding. Before, the net kept the unequal end radii, half the
    /// difference off the analytic surface (2.5e-6 for r 9, about 2.5e-7 (1 + r)).
    ///
    /// The guard is MEASURED, not a bound: the move maps a point at radius `rho` to
    /// `rho * mean / here`, so any gap between the input net and the fitted end
    /// circles (`here`) reaches the output, and neither the net's construction and
    /// edit rounding nor the circle fit's is counted. It is sized like a rounding count
    /// of the move and the measure alone, in the object's frame
    /// (`S = |o| + 1.5 r + h`): per coordinate the read (divide by `w`) 1, `h` 5 (`p - c`
    /// and the dot product), `z h` 1, `d - z h` 1, the scale 4, applying it 1, the
    /// recompose 2, store and read back 2, the non-unit frame axis 4, the measure 10,
    /// `want` and the difference 3: `sqrt 3 gamma(34) S`, rounded outward. The worst
    /// case seen is under a tenth of it. The rebuilt surface is also certified on the
    /// analytic cylinder with `surface::implicit::lies_on`.
    #[test]
    fn rebuild_cylinder_moves_its_net_onto_the_mean_radius() {
        use crate::nurbs::b_spline_curve::ControlPointForm::EuclideanRational;
        use crate::nurbs::math::gamma;
        let k = kernel();
        let height = 3.0;
        let mut worst: f64 = 0.0;
        // (the offset is along the axis: `edit_last_radius` scales x and y about the
        // world origin, so a sideways offset would tilt the edited cylinder)
        for origin in [Vec3::ZERO, Vec3::new(0.0, 0.0, 1000.0)] {
            for (radius, top) in [(9.0000000000985, 9.0000000000757)].into_iter().chain(
                [0.009, 9.0, 90_000.0].into_iter().flat_map(|r| {
                    [-0.5, 0.5].map(|sign| (r, r + sign * EFF_ZERO_SQRT * (1.0 + r)))
                }),
            ) {
                for swap in [false, true] {
                    for inside in [false, true] {
                        let mut c = edited_cylinder_at(&k, origin, radius, top, swap, inside);
                        c.rebuild_step_from_nurb_parameters(&k).unwrap();
                        let r = c.base_radius();
                        let pos = c.rev().position();
                        let (o, z) = (pos.origin(), pos.z_axis());
                        let scale = o.length() + 1.5 * r + height;
                        let bound = 3f64.sqrt() * gamma(34) * scale * (1.0 + 8.0 * f64::EPSILON);
                        let s = c.rev().base();
                        let cylinder = implicit::Implicit::Cone {
                            origin: o,
                            axis: z,
                            radius: r,
                            tan_angle: 0.0,
                        };
                        assert!(
                            implicit::lies_on(s, &cylinder).unwrap(),
                            "{origin:?} {radius} {top} {swap} {inside}: not on the cylinder"
                        );
                        let (nu, nv) = (
                            s.number_control_points(SurfParamType::U),
                            s.number_control_points(SurfParamType::V),
                        );
                        for i in 0..nu {
                            for j in 0..nv {
                                let (p, w) = s.control_point(EuclideanRational, i, j).unwrap();
                                let d = p - o;
                                let dist = (d - z * d.dot(z)).length();
                                let want = if w == 1.0 { r } else { r * 2f64.sqrt() };
                                let off = (dist - want).abs();
                                worst = worst.max(off / bound);
                                assert!(
                                    off <= bound,
                                    "{origin:?} {radius} {top} {swap} {inside} ({i}, {j}): \
                                     {dist} vs {want}, bound {bound}"
                                );
                            }
                        }
                    }
                }
            }
        }
        println!("worst {worst} of the bound");
    }

    /// #16982 review (CodeRabbit): `twisted` lets the end rows turn against each other
    /// about the axis by up to `ang_tol` (1e-3 rad for the x axes), and radial scaling
    /// keeps that turn, so the middle section of a net twisted by `phi` lies at
    /// `r cos(phi / 2)`, inside the cylinder. A cylinder with near-equal radii whose top
    /// row is turned by 1e-4 rad (middle section 1.1e-8 inside at r 9) is now refused,
    /// unchanged, because the moved net fails `lies_on`; before, it rebuilt as the
    /// cylinder. Untwisted, the same radii rebuild.
    /// A cylinder of radius 9 whose top row is scaled to near-equal radius (the
    /// mean-radius branch) and turned by `turn` rad about the axis.
    fn twisted_cylinder(k: &Kernel, turn: f64, swap: bool, inside: bool) -> Cone {
        let (radius, top) = (9.0, 9.0 + 0.5 * EFF_ZERO_SQRT * 10.0);
        let (sin, cos) = det::sin_cos(turn);
        let mut c = edited_cylinder(k, radius, top, swap, inside);
        // turn the top row about the axis (z), in homogeneous coordinates
        let s = c.base_mut().get_or_create_gw_nurb().unwrap();
        let (n, m) = (s.n(), s.m());
        for i in 0..=n {
            for j in 0..=m {
                if if swap { i == n } else { j == m } {
                    let p = s.cpt_mut(i, j).unwrap();
                    let (x, y) = (p.x, p.y);
                    p.x = x * cos - y * sin;
                    p.y = x * sin + y * cos;
                }
            }
        }
        c
    }

    /// The NURB's control points (weights divided out) and weights, row by row.
    fn net_of(c: &Cone) -> Vec<(Point3, f64)> {
        use crate::nurbs::b_spline_curve::ControlPointForm::EuclideanRational;
        let s = c.rev().base();
        let (nu, nv) = (
            s.number_control_points(SurfParamType::U),
            s.number_control_points(SurfParamType::V),
        );
        (0..nu)
            .flat_map(|i| (0..nv).map(move |j| (i, j)))
            .map(|(i, j)| s.control_point(EuclideanRational, i, j).unwrap())
            .collect()
    }

    #[test]
    fn rebuild_cylinder_refuses_a_twisted_net() {
        let k = kernel();
        for (turn, refused) in [(1e-4_f64, true), (0.0, false)] {
            for swap in [false, true] {
                for inside in [false, true] {
                    let mut c = twisted_cylinder(&k, turn, swap, inside);
                    let before = c.clone();
                    let result = c.rebuild_step_from_nurb_parameters(&k);
                    assert_eq!(result.is_err(), refused, "{turn} {swap} {inside}");
                    if refused {
                        assert_eq!(c.base_radius(), before.base_radius());
                        assert_eq!(c.semi_angle_deg(), before.semi_angle_deg());
                        assert_eq!(c.rev().position(), before.rev().position());
                    }
                }
            }
        }
    }

    /// #16982 review (CodeRabbit): `Surface::reverse` of a cone reverses the NURB and
    /// rebuilds; upstream ignores the rebuild's status, so a refused rebuild left the
    /// reversed NURB under the old analytic data and reported success. Reversing a
    /// twisted cylinder (a net the rebuild refuses) now fails and leaves the surface as
    /// it was, NURB and analytic data alike, in either direction; the untwisted
    /// cylinder still reverses.
    #[test]
    fn reverse_of_an_uncertifiable_cylinder_fails_unchanged() {
        use crate::surface::surface::{Surface, SurfaceKind};
        let k = kernel();
        for (turn, refused) in [(1e-4_f64, true), (0.0, false)] {
            for swap in [false, true] {
                for inside in [false, true] {
                    for param in [SurfParamType::U, SurfParamType::V] {
                        let c = twisted_cylinder(&k, turn, swap, inside);
                        let (net, radius, angle, position) = (
                            net_of(&c),
                            c.base_radius(),
                            c.semi_angle_deg(),
                            *c.rev().position(),
                        );
                        let mut s = Surface::from(c);
                        let result = s.reverse(&k, param);
                        let case = format!("{turn} {swap} {inside} {param:?}");
                        assert_eq!(result.is_err(), refused, "{case}");
                        let SurfaceKind::Cone(after) = s.kind() else {
                            panic!("{case}: not a cone");
                        };
                        if refused {
                            assert_eq!(net_of(after), net, "{case}");
                            assert_eq!(after.base_radius(), radius, "{case}");
                            assert_eq!(after.semi_angle_deg(), angle, "{case}");
                            assert_eq!(*after.rev().position(), position, "{case}");
                        } else {
                            assert_ne!(net_of(after), net, "{case}");
                        }
                    }
                }
            }
        }
    }

    /// #17228: radii within `EFF_ZERO (1 + r)` took the branch that copies the bottom
    /// radius and recorded the cylinder whatever the net. A net of exactly equal radii
    /// whose top row is turned 1e-4 rad (middle section 9 (1 - cos 5e-5) = 1.1e-8
    /// inside), or moved 0.01 sideways on a 1000 long cylinder (5.7e-4 degrees off
    /// the axis, under the 1e-3 degree angle checks), is now refused with the cone,
    /// its net and its analytic data unchanged; before, both rebuilt as the right
    /// cylinder. Neither is on the cylinder about the centre line either (the turn is
    /// about it; the moved top leaves both circles tilted 1e-5 rad from it, `9 t^2 / 2`
    /// = 4.5e-10 off it, far beyond rounding at this size; `surface.cone_p2` `gen0152`,
    /// tilted 1.4e-7 rad at r 2.8 with coordinates near 1e6, is within rounding of its
    /// centre line and rebuilds there). The untouched cylinder still rebuilds, its net kept
    /// bit for bit (certified on the cylinder as it is).
    #[test]
    fn rebuild_cylinder_within_eff_zero_certifies_the_net() {
        let k = kernel();
        // (turn in rad, sideways shift of the top row, refused)
        for (turn, shift, refused) in [(1e-4_f64, 0.0, true), (0.0, 0.01, true), (0.0, 0.0, false)]
        {
            for swap in [false, true] {
                for inside in [false, true] {
                    let mut c = Cone::new_cylinder_bounded(
                        Vec3::ZERO,
                        Vec3::X,
                        Vec3::Y,
                        9.0,
                        0.0,
                        360.0,
                        1000.0,
                        swap,
                        inside,
                        false,
                    );
                    c.make_nurb(&k).unwrap();
                    let (sin, cos) = det::sin_cos(turn);
                    let s = c.base_mut().get_or_create_gw_nurb().unwrap();
                    let (n, m) = (s.n(), s.m());
                    for i in 0..=n {
                        for j in 0..=m {
                            if if swap { i == n } else { j == m } {
                                // turn about z and shift along x, in homogeneous form
                                let p = s.cpt_mut(i, j).unwrap();
                                let (x, y) = (p.x, p.y);
                                p.x = x * cos - y * sin + shift * p.w;
                                p.y = x * sin + y * cos;
                            }
                        }
                    }
                    let (net, radius, angle, position) = (
                        net_of(&c),
                        c.base_radius(),
                        c.semi_angle_deg(),
                        *c.rev().position(),
                    );
                    let result = c.rebuild_step_from_nurb_parameters(&k);
                    let case = format!("{turn} {shift} {swap} {inside}");
                    assert_eq!(result.is_err(), refused, "{case}: {result:?}");
                    assert_eq!(net_of(&c), net, "{case}");
                    if let Err(e) = &result {
                        assert_eq!(
                            e.surface_failure(),
                            Some(&SurfaceFailure::NurbNotAnalytic {
                                check: AnalyticCheck::NetOffCylinder
                            }),
                            "{case}"
                        );
                        assert_eq!(c.base_radius(), radius, "{case}");
                        assert_eq!(c.semi_angle_deg(), angle, "{case}");
                        assert_eq!(*c.rev().position(), position, "{case}");
                    } else {
                        assert!(c.is_cylinder_class() && c.semi_angle_deg() == 0.0, "{case}");
                    }
                }
            }
        }
    }

    /// #17228 (`surface.cone_p2` `gen0291`): a top row moved rigidly sideways by a
    /// little, 1e-8 on a 1000 long cylinder of radius 9, leaves the net on no cylinder
    /// about the bottom circle's normal (the top circle is 1e-8 off it, far beyond
    /// rounding), but on the cylinder about the centre line through both circles'
    /// centres: tilted `t` = 1e-11 rad from it, each circle is within `9 t^2 / 2` =
    /// 4.5e-22 of it, below rounding. The rebuild records that cylinder, the net kept bit
    /// for bit and certified on it, rather than refusing a cylinder.
    #[test]
    fn rebuild_cylinder_records_the_centre_line_of_a_slightly_moved_top() {
        let k = kernel();
        let shift = 1e-8;
        for swap in [false, true] {
            for inside in [false, true] {
                let mut c = Cone::new_cylinder_bounded(
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    9.0,
                    0.0,
                    360.0,
                    1000.0,
                    swap,
                    inside,
                    false,
                );
                c.make_nurb(&k).unwrap();
                let s = c.base_mut().get_or_create_gw_nurb().unwrap();
                let (n, m) = (s.n(), s.m());
                let mut moved_z = 0.0;
                for i in 0..=n {
                    for j in 0..=m {
                        if if swap { i == n } else { j == m } {
                            let p = s.cpt_mut(i, j).unwrap();
                            p.x += shift * p.w;
                            moved_z = p.z / p.w;
                        }
                    }
                }
                let net = net_of(&c);
                let case = format!("{swap} {inside}");
                // not on the cylinder about the bottom circle's normal
                let on_normal = implicit::lies_on(
                    &c.rev().base,
                    &implicit::Implicit::Cone {
                        origin: Vec3::ZERO,
                        axis: Vec3::Z,
                        radius: 9.0,
                        tan_angle: 0.0,
                    },
                )
                .unwrap();
                assert!(!on_normal, "{case}");
                c.rebuild_step_from_nurb_parameters(&k).unwrap();
                assert_eq!(net_of(&c), net, "{case}");
                assert!(c.is_cylinder_class() && c.semi_angle_deg() == 0.0, "{case}");
                assert_eq!(c.base_radius(), 9.0, "{case}");
                let pos = *c.rev().position();
                let z = pos.z_axis();
                // along the centre line, from the unmoved circle's centre to the moved
                // one's (an inside-out net may run down, its last row at z = 0): (1e-8, 0,
                // 1000) or (1e-8, 0, -1000), up to its sign
                let tilt = z.x / z.z;
                let want = if moved_z > 500.0 { shift } else { -shift } / 1000.0;
                assert!((tilt - want).abs() < 1e-6 * shift / 1000.0, "{case}: {z:?}");
                assert!(z.y.abs() < 1e-20, "{case}: {z:?}");
                assert!(
                    implicit::lies_on(
                        &c.rev().base,
                        &implicit::Implicit::Cone {
                            origin: pos.origin(),
                            axis: z,
                            radius: 9.0,
                            tan_angle: 0.0,
                        },
                    )
                    .unwrap(),
                    "{case}"
                );
            }
        }
    }

    #[test]
    fn rebuild_cylinder_rejects_a_taper_before_changing_analytic_state() {
        let k = kernel();
        for radius in [0.009, 9.0, 90_000.0] {
            for sign in [-2.0, 2.0] {
                for swap in [false, true] {
                    for inside in [false, true] {
                        let top = radius + sign * EFF_ZERO_SQRT * (1.0 + radius);
                        let mut c = edited_cylinder(&k, radius, top, swap, inside);
                        let before = c.clone();
                        let e = c.rebuild_step_from_nurb_parameters(&k).unwrap_err();
                        assert_eq!(
                            e.surface_failure(),
                            Some(&SurfaceFailure::NurbNotAnalytic {
                                check: AnalyticCheck::RadiiDiffer
                            })
                        );
                        assert_eq!(c.base_radius(), before.base_radius());
                        assert_eq!(c.semi_angle_deg(), before.semi_angle_deg());
                        assert_eq!(c.rev().position(), before.rev().position());
                        assert_eq!(c.rev().step_uv_domain(), before.rev().step_uv_domain());
                    }
                }
            }
        }
    }

    /// #16982 review: a top circle tilted about its own x axis keeps the x axes, the
    /// angles and the centre line of an untilted one, which were all the rebuild
    /// checked, so it rebuilt as a cylinder the NURB is not. The top normal is now
    /// checked against the axis with the rule the bottom one meets (1e-3 degrees): a
    /// tilt of 0.01 degrees is refused with the cone unchanged, 1e-4 degrees passes
    /// those checks.
    ///
    /// #17228: the 1e-4 degree net is then refused by the cylinder certificate, cone
    /// unchanged. Its radii are equal (the `EFF_ZERO` branch, which recorded the
    /// cylinder unchecked), but the tilted top circle is no section of a right
    /// cylinder: tilted by `t` = 1.745e-6 rad about x, its point at 90 degrees is
    /// `(0, 9 cos t, 3 + 9 sin t)`, `9 sin^2 t / 2 = 1.37e-11` inside radius 9. That
    /// point is an interpolated control point (weight 1) of the end row, and radial
    /// scaling leaves it (the fitted top circle has radius 9, so the scale is 1), so
    /// the implicit `x^2 + y^2 - 81` has the Bernstein coefficient
    /// `-81 sin^2 t = -2.47e-10` there, against the certificate's rounding allowance
    /// (`implicit`: `gamma_64` for these degree (2, 1) patches, 7.1e-15, times the
    /// squared size of the patch, a few hundred here: about 1e-12): outside it, so
    /// `lies_on` refuses, as the mean-radius branch already did since #16982.
    #[test]
    fn rebuild_refuses_a_tilted_top_circle() {
        let k = kernel();
        for (tilt_deg, refused) in [(0.01, true), (1e-4, false)] {
            let (sin, cos) = det::sin_cos(f64::to_radians(tilt_deg));
            for swap in [false, true] {
                for inside in [false, true] {
                    let mut c = edited_cylinder(&k, 9.0, 9.0, swap, inside);
                    // turn the top row (z = 3) about the line through (0, 0, 3)
                    // along x, in homogeneous coordinates
                    let s = c.base_mut().get_or_create_gw_nurb().unwrap();
                    let (n, m) = (s.n(), s.m());
                    for i in 0..=n {
                        for j in 0..=m {
                            if if swap { i == n } else { j == m } {
                                let p = s.cpt_mut(i, j).unwrap();
                                let (y, z) = (p.y, p.z - 3.0 * p.w);
                                p.y = y * cos - z * sin;
                                p.z = 3.0 * p.w + y * sin + z * cos;
                            }
                        }
                    }
                    let before = c.clone();
                    let result = c.rebuild_step_from_nurb_parameters(&k);
                    // the tilted row is the NURB's last; with swap and inside the rebuild
                    // reads it as its bottom or its top arc, so one of the two
                    // square-to-axis checks refuses it; the 1e-4 degree tilt passes
                    // them and is refused by the cylinder certificate (#17228)
                    let e = result.expect_err(&format!("{tilt_deg} {swap} {inside}"));
                    let check = if refused {
                        matches!(
                            e.surface_failure(),
                            Some(&SurfaceFailure::NurbNotAnalytic {
                                check: AnalyticCheck::BottomNotSquareToAxis
                                    | AnalyticCheck::TopNotSquareToAxis
                            })
                        )
                    } else {
                        e.surface_failure()
                            == Some(&SurfaceFailure::NurbNotAnalytic {
                                check: AnalyticCheck::NetOffCylinder,
                            })
                    };
                    assert!(check, "{tilt_deg} {swap} {inside}: {e}");
                    assert_eq!(c.base_radius(), before.base_radius());
                    assert_eq!(c.semi_angle_deg(), before.semi_angle_deg());
                    assert_eq!(c.rev().position(), before.rev().position());
                }
            }
        }
    }

    #[test]
    fn rebuild_shallow_cone_keeps_its_nonzero_angle() {
        let k = kernel();
        for sign in [-0.5, 0.5] {
            let radius = 9.0;
            let top = radius + sign * EFF_ZERO_SQRT * (1.0 + radius);
            let mut c = Cone::new_bounded(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                radius,
                top,
                0.0,
                360.0,
                3.0,
                false,
                false,
                false,
            );
            c.make_nurb(&k).unwrap();
            assert!(!c.is_cylinder_class());
            c.rebuild_step_from_nurb_parameters(&k).unwrap();
            let expected = det::atan2(top - radius, 3.0) * 180.0 / PI;
            assert!((c.semi_angle_deg() - expected).abs() < 1e-12);
            assert_ne!(c.semi_angle_deg(), 0.0);
        }
    }

    #[test]
    fn rebuild_cylinder_small_arc_clears_a_stale_semi_angle() {
        let k = kernel();
        for swap in [false, true] {
            for inside in [false, true] {
                let mut c = Cone::new_cylinder_bounded(
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    9.0,
                    0.0,
                    360.0 / 256.0,
                    3.0,
                    swap,
                    inside,
                    false,
                );
                c.make_nurb(&k).unwrap();
                // An earlier buggy rebuild can leave this angle even after the
                // NURB is restored to an exact cylinder. Equal radii must reset it.
                c.semi_angle_deg = -4.3550699142343645e-10;
                c.rebuild_step_from_nurb_parameters(&k).unwrap();
                assert_eq!(c.semi_angle_deg(), 0.0);
                assert!((c.base_radius() - 9.0).abs() < 1e-8);
                assert_eq!(c.bot_radius(), c.top_radius());
            }
        }
    }

    /// tangency-labs/solidcore#713 (WR-385): a cylinder whose NURB radii differ by
    /// 2.25e-11 (rounding, as after `SwapUV`) gets a semi-angle upstream, which its own
    /// check forbids; here the radii are its one radius.
    #[test]
    fn issue_713_cylinder_rebuild_keeps_zero_semi_angle() {
        let k = kernel();
        let make = |k: &Kernel| {
            let mut c = Cone::create_canonical_cylinder(k, &Axis2Placement::IDENTITY, 9.0).unwrap();
            let linear_u = c.rev.base.degree(SurfParamType::U) == 1;
            let nurb = c.rev.base.nurb.as_mut().unwrap();
            let (n, m) = (nurb.n(), nurb.m());
            for i in 0..=n {
                for j in 0..=m {
                    if (linear_u && i == n) || (!linear_u && j == m) {
                        let p = nurb.cpt_mut(i, j).unwrap();
                        p.x *= 1.0 + 2.5e-12;
                        p.y *= 1.0 + 2.5e-12;
                    }
                }
            }
            c
        };
        let mut fixed = make(&k);
        fixed.rebuild_step_from_nurb_parameters(&k).unwrap();
        assert_eq!(fixed.semi_angle_deg(), 0.0);
        assert!((fixed.base_radius() - 9.0).abs() < 1e-9);
    }

    /// The fork's 5df5b27 order (WR-385): radii within `SM_EFF_ZERO` * (1 + r) are made
    /// equal by upstream's own copy of the bottom radius before the mean is considered,
    /// so the radius is bit-for-bit the bottom (first-row) circle's: the one the
    /// unedited cylinder rebuilds to, since only the last row is edited.
    #[test]
    fn rebuild_cylinder_within_eff_zero_copies_the_bottom_radius() {
        let k = kernel();
        for radius in [0.009, 5.123456789, 9.0, 90_000.0] {
            for factor in [1.0 - 1e-13, 1.0 + 1e-13] {
                for swap in [false, true] {
                    for inside in [false, true] {
                        let mut bottom = edited_cylinder(&k, radius, radius, swap, inside);
                        bottom.rebuild_step_from_nurb_parameters(&k).unwrap();
                        let mut fixed = edited_cylinder(&k, radius, radius * factor, swap, inside);
                        fixed.rebuild_step_from_nurb_parameters(&k).unwrap();
                        let at = format!("{radius} {factor} {swap} {inside}");
                        assert_eq!(fixed.base_radius(), bottom.base_radius(), "{at}");
                        assert_eq!(fixed.bot_radius(), bottom.bot_radius(), "{at}");
                        assert_eq!(fixed.top_radius(), bottom.top_radius(), "{at}");
                        assert_eq!(fixed.bot_radius(), fixed.top_radius(), "{at}");
                        assert_eq!(fixed.semi_angle_deg(), 0.0, "{at}");
                    }
                }
            }
        }
    }

    #[test]
    fn offset_moves_radii() {
        let k = kernel();
        let cone = canonical(&k, 2.0, 1.0, 3.0, false, false);
        let off = cone.create_offset_surface(&k, 0.5, 1e-6).unwrap().unwrap();
        let semi = cone.semi_angle_deg() * PI / 180.0;
        assert!((off.base_radius() - (2.0 + det::cos(semi) * 0.5)).abs() < 1e-12);
        // both radii below the tolerance: no surface
        assert!(cone
            .create_offset_surface(&k, -10.0, 1e-6)
            .unwrap()
            .is_none());
        // one radius below the tolerance: truncated at the new apex
        let trunc = cone.create_offset_surface(&k, -1.2, 1e-6).unwrap().unwrap();
        assert!(trunc.top_radius().abs() < 1e-12);
    }

    /// tangency-labs/solidcraft#34135: the inner cone of a hollowed r 20000 cylinder, its rim
    /// chamfered 3000 by 4000, 100 m from the origin and seamed at 0.6131 rad. The cone r
    /// 20000 at height 26000 and 17000 at 30000 (0.75 in per unit up, its unit normal 0.8 out
    /// and 0.6 up), offset 5999.99 inwards and trimmed to a band 0.004 high, is the cone of
    /// radius `20000 - 0.8 * 5999.99 - 0.75 (h - (26000 - 0.6 * 5999.99))` at height `h`. The
    /// move of its generator rounded the line's direction in far coordinates, and the band's
    /// form, rebuilt from that line, was 1.9e-8 off.
    #[test]
    fn issue_34135_far_offset_cone_trimmed_to_a_band_stays_on_its_cone() {
        let k = kernel();
        let z = Vec3::new(0.0, 0.0, 1.0);
        for base in [Vec3::ZERO, Vec3::new(100_000.0, -200_000.0, 50_000.0)] {
            for seam in [0.0, 0.6131] {
                let x = Vec3::new(det::cos(seam), det::sin(seam), 0.0);
                let frame = Axis2Placement::new(base + 26_000.0 * z, x, z.cross(x));
                let cone =
                    Cone::create_canonical(&k, &frame, 20_000.0, 17_000.0, 4_000.0, false, false)
                        .unwrap();
                let mut offset = cone
                    .create_offset_surface(&k, -5_999.99, 1e-6)
                    .unwrap()
                    .unwrap();
                let whole = offset.rev().base().natural_uv_domain();
                let (lo, span) = (whole.min(), whole.v_interval().length());
                let band = Extent2d::from_bounds(
                    lo.x,
                    lo.y + 0.4 * span,
                    whole.max().x,
                    lo.y + 0.400_001 * span,
                );
                offset.trim_with_domain(&k, &band).unwrap();
                // the net's points on the surface: those of weight 1 (the arcs' ends)
                let mut on = 0;
                for p in offset.rev().base().gw_nurb().unwrap().rows().flatten() {
                    if p.w == 1.0 {
                        let d = Vec3::new(p.x, p.y, p.z) - base;
                        let want =
                            20_000.0 - 0.8 * 5_999.99 - 0.75 * (d.z - (26_000.0 - 0.6 * 5_999.99));
                        let off = Vec3::new(d.x, d.y, 0.0).length() - want;
                        assert!(off.abs() < 1e-9, "base {base:?} seam {seam}: {off:e} off");
                        on += 1;
                    }
                }
                assert!(on >= 4, "base {base:?} seam {seam}: {on} points");
            }
        }
    }

    /// The offset of a cone truncated at its new apex is reparameterised to the matching
    /// part of this NURB domain, anchored at the end that survives (an inside-out cone's
    /// NURB runs the generator backwards), so a point of the kept cone keeps its
    /// parameter and the face's UV trims lift onto the offset unchanged
    /// (tangency-labs/solidcraft#11774: the part sat at the domain's other end, the
    /// rim's UV moved, and a shell's edge-use mapping could not pair the rim, so the
    /// shell refused a cone with an apex).
    #[test]
    fn offset_truncation_keeps_the_surviving_ends_parameters() {
        let k = kernel();
        for inside in [false, true] {
            // negated inside out: the shrinking offset is -1.2 there and 1.2 here
            let d = if inside { 1.2 } else { -1.2 };
            // full apex cones: (bot, top) = (0, 2) collapses at the bot end under the
            // offset, (2, 0) at the top; truncated cones (1, 2) and (2, 1) likewise,
            // where the kept height follows the radius's span top - bot, not the
            // surviving radius alone
            for (bot, top) in [(0.0, 2.0), (2.0, 0.0), (1.0, 2.0), (2.0, 1.0)] {
                let cone = canonical(&k, bot, top, 3.0, false, inside);
                let off = cone.create_offset_surface(&k, d, 1e-6).unwrap().unwrap();
                // the radii move by cos(semi) * d along the NURB normal (negated
                // inside out); the kept cone runs from where that radius reaches zero
                // to the surviving end, at the slope (top - bot) / 3
                let semi = cone.semi_angle_deg() * PI / 180.0;
                let moved = (if inside { -1.0 } else { 1.0 }) * d * det::cos(semi);
                let (new_bot, new_top) = (bot + moved, top + moved);
                let collapsed_bot = new_bot < new_top;
                let (want_bot, want_top, want_height) = if collapsed_bot {
                    (0.0, new_top, 3.0 * new_top / (top - bot))
                } else {
                    (new_bot, 0.0, 3.0 * new_bot / (bot - top))
                };
                assert!(
                    (off.bot_radius() - want_bot).abs() < 1e-9
                        && (off.top_radius() - want_top).abs() < 1e-9,
                    "bot {bot} top {top} inside {inside}: radii {:?} {:?}",
                    off.bot_radius(),
                    off.top_radius()
                );
                assert!(
                    (off.height(&k).unwrap() - want_height).abs() < 1e-9,
                    "bot {bot} top {top} inside {inside}: height {:?}, the radius's span gives {want_height}",
                    off.height(&k)
                );

                // The matching part of this NURB domain, anchored at the surviving end:
                // the bot sits at the domain's minimum and the top at its maximum, and an
                // inside-out cone's NURB runs that generator backwards, so the surviving
                // end is the maximum one when the collapsed end is the bot's, and the
                // minimum one when the collapsed end is the top's, and the other way
                // round inside out.
                let at_max_end = collapsed_bot != inside;
                let dom0 = cone.rev().base().natural_uv_domain();
                let dom = off.rev().base().natural_uv_domain();
                let (lo, hi) = (dom0.min().y, dom0.max().y);
                let span = hi - lo;
                let kept = want_height / 3.0 * span;
                let (want_min, want_max) = if at_max_end {
                    (hi - kept, hi)
                } else {
                    (lo, lo + kept)
                };
                assert!(
                    (dom.min().y - want_min).abs() < 1e-9 && (dom.max().y - want_max).abs() < 1e-9,
                    "bot {bot} top {top} inside {inside}: domain {dom:?}, matching part [{want_min}, {want_max}]"
                );

                // the offset of S is S + d n at the same parameters: sampled points of
                // the kept cone keep their distance from the original
                for t in [0.3, 0.7] {
                    let uv = Point2::new(0.37, want_min + t * (want_max - want_min));
                    let s = cone.evaluate_point(&k, uv).unwrap();
                    let o = off.evaluate_point(&k, uv).unwrap();
                    assert!(
                        (s.distance(o) - d.abs()).abs() < 1e-9,
                        "bot {bot} top {top} inside {inside} at {uv:?}: {}",
                        s.distance(o)
                    );
                }
            }
        }
    }

    /// A cone moved along its axis and run on to its apex (#21188) keeps each point's
    /// parameter and radius: its point at a parameter of this cone is this cone's point there
    /// moved by the shift, one of its radii is 0 (its apex, on the axis; the radius read back
    /// from its placement to its rounding), and its domain holds this cone's and runs on to
    /// the apex, its span grown by the larger radius over the radii's difference (the rulings'
    /// parameter speed kept). A cylinder has no apex.
    #[test]
    fn a_cone_moved_along_its_axis_to_its_apex_keeps_its_parameters() {
        let k = kernel();
        for (swap, inside) in [(false, false), (false, true), (true, false), (true, true)] {
            for (bot, top) in [(4.0, 2.0), (2.0, 4.0), (1.0, 2.0)] {
                let cone = canonical(&k, bot, top, 2.0, swap, inside);
                let dom0 = cone.rev().base().natural_uv_domain();
                for shift in [-4.2, 1.5] {
                    let at =
                        format!("bot {bot} top {top} swap {swap} inside {inside} shift {shift}");
                    let moved = cone.moved_along_axis_to_apex(&k, shift).unwrap().unwrap();
                    assert!(
                        moved.bot_radius().abs() < 1e-12 || moved.top_radius().abs() < 1e-12,
                        "{at}: radii {} {}",
                        moved.bot_radius(),
                        moved.top_radius()
                    );
                    let dom = moved.rev().base().natural_uv_domain();
                    assert!(
                        dom0.is_contained_by(&dom, 1e-12),
                        "{at}: {dom0:?} in {dom:?}"
                    );
                    // the generator runs along u where the parameters are swapped
                    let generator =
                        |d: &Extent2d| if swap { d.u_interval() } else { d.v_interval() };
                    let want = generator(&dom0).length() * f64::max(bot, top) / (bot - top).abs();
                    assert!(
                        (generator(&dom).length() - want).abs() < 1e-9,
                        "{at}: span {:?}, to the apex {want}",
                        generator(&dom)
                    );
                    for (s, t) in [(0.37, 0.0), (0.37, 0.5), (0.9, 1.0)] {
                        let uv = dom0.evaluate(s, t);
                        let p = moved.evaluate_point(&k, uv).unwrap();
                        let q = cone.evaluate_point(&k, uv).unwrap() + Point3::new(0.0, 0.0, shift);
                        assert!(p.distance(q) < 1e-9, "{at} at {uv:?}: {p:?} vs {q:?}");
                    }
                }
            }
        }
        let cylinder = canonical(&k, 2.0, 2.0, 3.0, false, false);
        assert!(cylinder
            .moved_along_axis_to_apex(&k, 1.0)
            .unwrap()
            .is_none());
    }

    /// solidcore#3472: [`Cone::moved_parameter_gap`] bounds how far the cone moved along its
    /// axis to its apex lies from this one moved, at the same parameters. On a full turn from
    /// 0° (as built, swapped, inside out, or reversed and rebuilt), and (#31521) on a quarter
    /// turn and a turn that starts at another angle, the moved cone is this one's points
    /// moved, to the rounding; so it is where an arc's weight is a few last bits off the one
    /// built for its angle. On a quarter turn whose arc has other weights (the same arc,
    /// its parameters at other angles) there is no bound.
    #[test]
    fn the_moved_cone_keeps_its_parameters_on_the_sweep_it_is_built_as() {
        use crate::surface::surface::{Surface, SurfaceKind};
        let k = kernel();
        let bounded = |start: f64, end: f64, swap: bool, inside: bool| {
            let mut c = Cone::new_bounded(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                4.0,
                2.0,
                start,
                end,
                2.0,
                swap,
                inside,
                false,
            );
            c.make_nurb(&k).unwrap();
            c
        };
        let mut kept = vec![
            canonical(&k, 4.0, 2.0, 2.0, false, false),
            canonical(&k, 2.0, 4.0, 2.0, true, true),
            bounded(0.0, 360.0, false, true),
            bounded(0.0, 90.0, false, false),
            bounded(0.0, 90.0, true, false),
            bounded(30.0, 200.0, false, true),
            bounded(-180.0, 180.0, false, false),
        ];
        for p in [SurfParamType::U, SurfParamType::V] {
            let mut s = Surface::from(canonical(&k, 4.0, 2.0, 2.0, false, false));
            s.reverse(&k, p).unwrap();
            let SurfaceKind::Cone(c) = s.kind() else {
                panic!("not a cone");
            };
            kept.push((**c).clone());
        }
        // the quarter's three sweep rows scaled
        let scaled = |scales: [f64; 3]| {
            let mut c = bounded(0.0, 90.0, false, false);
            let nurb = c.rev.base.nurb.as_mut().unwrap();
            assert_eq!((nurb.n(), nurb.m()), (2, 1));
            for (i, scale) in scales.into_iter().enumerate() {
                for j in 0..=1 {
                    let p = nurb.cpt_mut(i, j).unwrap();
                    p.x *= scale;
                    p.y *= scale;
                    p.z *= scale;
                    p.w *= scale;
                }
            }
            c
        };
        kept.push(scaled([1.0, 1.0 + 16.0 * f64::EPSILON, 1.0]));
        // by 1, 2 and 4: the same arc, run otherwise
        let lost = scaled([1.0, 2.0, 4.0]);
        for shift in [-4.2, 1.5] {
            for (n, cone) in kept.iter().enumerate() {
                let moved = cone.moved_along_axis_to_apex(&k, shift).unwrap().unwrap();
                let gap = cone.moved_parameter_gap(&moved, shift);
                assert!(
                    gap.is_some_and(|g| g < 1e-12),
                    "cone {n}, shift {shift}: {gap:?}"
                );
            }
            let moved = lost.moved_along_axis_to_apex(&k, shift).unwrap().unwrap();
            let gap = lost.moved_parameter_gap(&moved, shift);
            assert!(gap.is_none(), "other weights, shift {shift}: {gap:?}");
        }
    }

    /// tangency-labs/solidcraft#15165: a truncated cone (bot 1, top 2, height 3) offset
    /// inward by 1.2 collapses at its bot end. Its radii move by `cos(semi) d` with
    /// `tan(semi) = 1 / 3`, so the offset top radius is `2 - 1.2 * 3 / sqrt(10)` =
    /// 0.86158 and, at the original's slope (the radius grows 1 over 3 of height), the
    /// kept cone is `3 * 0.86158 / 1` = 2.58474 high (2.5848 in the issue, from 0.8616).
    /// The old height `0.86158 * 3 / 2` = 1.29237 took the slope from the top radius
    /// alone, as for a full apex cone. The
    /// offset is `S + d n` at the same parameters, with the closed-form unit normal
    /// `(cos(semi) cos(t), cos(semi) sin(t), -sin(semi))` of the identity-placed cone.
    /// The mirror cone (bot 2, top 1) collapses at its top by the same amount. #31521: so it
    /// is on a cone that sweeps less than a full turn or starts at another angle.
    #[test]
    fn offset_truncation_of_a_truncated_cone_keeps_its_slope() {
        let k = kernel();
        let (cos_semi, sin_semi) = (3.0 / 10f64.sqrt(), 1.0 / 10f64.sqrt());
        let d = -1.2;
        let kept_radius = 2.0 + d * cos_semi;
        let want_height = 3.0 * kept_radius / 1.0;
        // the issue's figures: 0.8616 to four places, and 3 * 0.8616 = 2.5848 (the
        // unrounded height is 2.58474)
        assert!((kept_radius - 0.8616).abs() < 5e-5, "{kept_radius}");
        assert!((want_height - 2.5848).abs() < 3.0 * 5e-5, "{want_height}");
        let sweeps = [(0.0, 360.0), (0.0, 90.0), (30.0, 200.0)];
        for ((bot, top), (start, end)) in [(1.0, 2.0), (2.0, 1.0)]
            .into_iter()
            .flat_map(|radii| sweeps.map(|sweep| (radii, sweep)))
        {
            let mut cone = Cone::new_bounded(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                bot,
                top,
                start,
                end,
                3.0,
                false,
                false,
                false,
            );
            cone.make_nurb(&k).unwrap();
            let off = cone.create_offset_surface(&k, d, 1e-6).unwrap().unwrap();
            let height = off.height(&k).unwrap();
            assert!(
                (height - want_height).abs() < 1e-12,
                "bot {bot} top {top}: height {height}, the radius's span gives {want_height}"
            );
            let (want_bot, want_top) = if bot < top {
                (0.0, kept_radius)
            } else {
                (kept_radius, 0.0)
            };
            assert!(
                (off.bot_radius() - want_bot).abs() < 1e-12
                    && (off.top_radius() - want_top).abs() < 1e-12,
                "bot {bot} top {top}: radii {} {}",
                off.bot_radius(),
                off.top_radius()
            );

            // S + d n at the same parameters, n the outward unit normal of the cone
            // whose radius grows with z (bot < top) or shrinks (bot > top)
            let tilt = if bot < top { sin_semi } else { -sin_semi };
            let dom = off.rev().base().natural_uv_domain();
            for (su, sv) in [(0.1, 0.2), (0.37, 0.5), (0.8, 0.9), (0.5, 1.0)] {
                let uv = Point2::new(
                    dom.min().x + su * (dom.max().x - dom.min().x),
                    dom.min().y + sv * (dom.max().y - dom.min().y),
                );
                let s = cone.evaluate_point(&k, uv).unwrap();
                let o = off.evaluate_point(&k, uv).unwrap();
                let t = det::atan2(s.y, s.x);
                let n = Vec3::new(cos_semi * det::cos(t), cos_semi * det::sin(t), -tilt);
                let want = s + d * n;
                assert!(
                    o.distance(want) < 1e-12,
                    "bot {bot} top {top} over {start}..{end} at {uv:?}: offset {o:?}, S + d n {want:?}"
                );
            }
        }
    }

    #[test]
    fn offset_with_non_finite_truncation_height_returns() {
        // bottom radius 0 and a negative top radius: the truncation height is h / 0
        let k = kernel();
        let mut cone = Cone::new_bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            0.0,
            -1.0,
            0.0,
            360.0,
            2.0,
            false,
            false,
            false,
        );
        cone.make_nurb(&k).unwrap();
        for d in [0.5, 1e-3, 3.0, -0.5] {
            let _ = cone.create_offset_surface(&k, d, 1e-6);
        }
    }

    #[test]
    fn trim_of_a_cross_section() {
        let k = kernel();
        let cone = canonical(&k, 2.0, 1.0, 3.0, false, false);
        // the circle at half height, a little tilted plane through the axis point
        let r = cone.radius(1.5);
        let ivls = ellipse_trim_intervals(
            &k,
            Vec3::new(0.0, 0.0, 1.5),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            r,
            r,
            0.0,
            360.0,
            &cone,
            &cone.rev().base().natural_uv_domain(),
            1e-6,
        );
        // the circle lies in no seam-line plane crossing: the result is whatever the
        // classification gives, but it must not fail
        assert!(ivls.is_ok());
    }

    /// WR-490: the trim intervals of an ellipse on a cylinder r 10, h 100 trimmed to
    /// v >= 30, and the total length (deg) of the same ellipse's on the natural domain.
    fn ellipse_on_a_trimmed_cylinder() -> (Vec<Extent1d>, f64) {
        // A face already joined to another body: the ellipse of a plane through the axis
        // point (0, 0, 50) that meets the seam (x = 10, y = 0) only at its lowest point,
        // z = 20, in the trimmed-off part. Upstream takes the seam lines from the trimmed
        // domain: at c9c5979 no crossing at all, and the ellipse came back as outside the
        // cylinder; v1.0.1 adds the trim circle at v = 30 (see the test below).
        let k = kernel();
        let cyl = canonical(&k, 10.0, 10.0, 100.0, false, false);
        let d = cyl.rev().base().natural_uv_domain();
        let (lo, hi) = (d.min(), d.max());
        let trim = Extent2d::from_bounds(lo.x, lo.y + 0.3 * (hi.y - lo.y), hi.x, hi.y);
        let step_min = cyl.convert_uv_from_nurbs_to_step(&k, trim.min()).unwrap();
        assert!(step_min.y > 20.0 + 1e-6 && step_min.y < 50.0);
        let x = Vec3::new(1.0, 0.0, -3.0) * (1.0 / 10.0_f64.sqrt());
        let rx = 1000.0_f64.sqrt();
        let lowest = Vec3::new(0.0, 0.0, 50.0) + rx * x;
        assert!((lowest - Vec3::new(10.0, 0.0, 20.0)).length() < 1e-12);
        let ivls = ellipse_trim_intervals(
            &k,
            Vec3::new(0.0, 0.0, 50.0),
            x,
            Vec3::new(0.0, 1.0, 0.0),
            rx,
            10.0,
            0.0,
            360.0,
            &cyl,
            &trim,
            1e-6,
        )
        .unwrap();
        let natural = ellipse_trim_intervals(
            &k,
            Vec3::new(0.0, 0.0, 50.0),
            x,
            Vec3::new(0.0, 1.0, 0.0),
            rx,
            10.0,
            0.0,
            360.0,
            &cyl,
            &d,
            1e-6,
        )
        .unwrap();
        let total = natural.iter().map(Extent1d::length).sum::<f64>();
        (ivls, total)
    }

    /// The part of the ellipse of [`ellipse_on_a_trimmed_cylinder`] inside the trimmed
    /// domain: `z = 50 - 30 cos t >= 30`, so `cos t <= 2/3`.
    fn ellipse_part_above_v30() -> f64 {
        360.0 - 2.0 * det::acos(2.0_f64 / 3.0).to_degrees()
    }

    #[test]
    fn seam_crossing_below_a_trimmed_domain_keeps_the_ellipse() {
        // WR-490: the trim circles sit at the trim domain's v limits, so the part of the
        // ellipse inside the trimmed domain, one interval with no zero-length piece at the
        // seam crossing z = 20 below it (the C++ 1.0.1 gives the same: surface.cone_p2
        // case wr490_ellipse_on_cylinder_trimmed_v30)
        let (trimmed, natural) = ellipse_on_a_trimmed_cylinder();
        assert!((natural - 360.0).abs() < 1e-9);
        let total = trimmed.iter().map(Extent1d::length).sum::<f64>();
        assert!(
            (total - ellipse_part_above_v30()).abs() < 1e-9,
            "{trimmed:?}"
        );
        // z = 50 - 30 cos t = 30 at t = acos(2/3): the one interval between those angles
        let edge = det::acos(2.0_f64 / 3.0).to_degrees();
        let [only] = trimmed.as_slice() else {
            panic!("one interval expected: {trimmed:?}");
        };
        assert!((only.min() - edge).abs() < 1e-9, "{trimmed:?}");
        assert!((only.max() - (360.0 - edge)).abs() < 1e-9, "{trimmed:?}");
    }

    /// The control points and knots of two NURBs agree bit for bit.
    fn same_nurb(a: &BSplineSurface, b: &BSplineSurface) -> bool {
        match (a.gw_nurb(), b.gw_nurb()) {
            (Some(a), Some(b)) => {
                let rows = |s: &crate::nurbs::srf_basic::Surface| {
                    s.rows()
                        .flat_map(|r| r.iter().map(|p| [p.x, p.y, p.z, p.w]))
                        .collect::<Vec<_>>()
                };
                rows(a) == rows(b) && a.u_knots() == b.u_knots() && a.v_knots() == b.v_knots()
            }
            _ => false,
        }
    }

    /// tangency-labs/solidcore#1433: the cylinder test finds the radius 5 cylinder
    /// about +Z from its NURB form and keeps exactly that NURB.
    #[test]
    fn issue_1433_cylinder_found_in_its_nurb_keeps_it() {
        let k = kernel();
        let cyl = Cone::create_canonical_cylinder(&k, &Axis2Placement::default(), 5.0).unwrap();
        let nurbs = cyl.rev().base().clone();
        let found = Cone::is_nurb_surface_cylinder(&k, &nurbs, 1.0)
            .unwrap()
            .expect("a cylinder");
        assert!(found.is_cylinder());
        assert_eq!(found.semi_angle_deg(), 0.0);
        assert!(
            (found.base_radius() - 5.0).abs() < 1e-12,
            "{}",
            found.base_radius()
        );
        let z = found
            .rev()
            .position()
            .x_axis()
            .cross(found.rev().position().y_axis());
        assert!(z.is_parallel_to(Vec3::new(0.0, 0.0, 1.0), 1e-9), "{z:?}");
        assert!(found.rev().position().origin().x.abs() < 1e-12);
        assert!(found.rev().position().origin().y.abs() < 1e-12);
        assert!(same_nurb(found.rev().base(), &nurbs));
    }

    /// A bounded partial cylinder (either UV order, inside out) is found with its
    /// radius, angles and height; a cone and a tapered cylinder NURB are not cylinders.
    #[test]
    fn cylinder_recognition_partial_and_non_matching() {
        let k = kernel();
        for (swap, inside) in [(false, false), (true, false), (false, true), (true, true)] {
            let frame = Axis2Placement::new(
                Vec3::new(1.0, -2.0, 3.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            );
            let mut cyl = Cone::new_cylinder_bounded(
                frame.origin(),
                frame.x_axis(),
                frame.y_axis(),
                2.5,
                30.0,
                200.0,
                4.0,
                swap,
                inside,
                false,
            );
            cyl.make_nurb(&k).unwrap();
            let nurbs = cyl.rev().base().clone();
            let found = Cone::is_nurb_surface_cylinder(&k, &nurbs, 1.0)
                .unwrap()
                .expect("a cylinder");
            assert!((found.base_radius() - 2.5).abs() < 1e-12);
            assert!(same_nurb(found.rev().base(), &nurbs));
            let d = found.rev().step_uv_domain();
            assert!((d.max().x - d.min().x - 170.0).abs() < 1e-9, "{d:?}");
            assert!((d.max().y - d.min().y - 4.0).abs() < 1e-9, "{d:?}");
        }
        let cone = canonical(&k, 2.0, 30.0, 3.0, false, false);
        assert!(Cone::is_nurb_surface_cylinder(&k, cone.rev().base(), 1.0)
            .unwrap()
            .is_none());
    }

    /// `lean_cylinder`: a cylinder of radius 5 (frame at (1, 2, 3), heights 0 to 10) leaning at
    /// 0.1 per unit of height, radius 5 at height 4. Same parameters point for point, the radius
    /// the straight law of the height, the cone's own data (base radius, semi-angle) rebuilt.
    #[test]
    fn lean_cylinder_keeps_the_parameters_and_changes_the_radius() {
        let k = kernel();
        let frame = Axis2Placement::new(Point3::new(1.0, 2.0, 3.0), Vec3::X, Vec3::Y);
        let mut cylinder = Cone::create_canonical_cylinder(&k, &frame, 5.0).unwrap();
        let mut domain = Extent2d::default();
        domain.set_min_max_coords(0.0, 0.0, 360.0, 10.0).unwrap();
        cylinder.adjust_step_uv_domain(&k, &domain).unwrap();
        let slope = 0.1;
        let cone = cylinder.lean_cylinder(&k, slope, 4.0).unwrap();
        assert!(!cone.is_cylinder() && !cone.is_cylinder_class());
        assert_eq!(
            cone.rev().base().natural_uv_domain(),
            cylinder.rev().base().natural_uv_domain()
        );
        assert!((cone.canonical().radius - (5.0 - 0.4)).abs() < 1e-9);
        assert!((cone.canonical().semi_angle_deg - det::atan(slope).to_degrees()).abs() < 1e-9);
        let nurb = cylinder.rev().base().natural_uv_domain();
        for i in 0..=6 {
            for j in 0..=3 {
                let uv = Point2::new(
                    nurb.min().x + (nurb.max().x - nurb.min().x) * f64::from(i) / 6.0,
                    nurb.min().y + (nurb.max().y - nurb.min().y) * f64::from(j) / 3.0,
                );
                let (old, new) = (
                    cylinder.rev().base().evaluate_point(uv).unwrap(),
                    cone.rev().base().evaluate_point(uv).unwrap(),
                );
                let (d_old, d_new) = (
                    old - Point3::new(1.0, 2.0, old.z),
                    new - Point3::new(1.0, 2.0, new.z),
                );
                let height = old.z - 3.0;
                assert!((new.z - old.z).abs() < 1e-9, "{uv:?}");
                assert!(
                    (d_new.length() - (5.0 + slope * (height - 4.0))).abs() < 1e-9,
                    "{uv:?}"
                );
                assert!(d_old.cross(d_new).length() < 1e-9 * 25.0, "{uv:?}");
            }
        }
        // a radius that would go through the axis is refused, and so is a surface that is
        // not a cylinder
        let e = cylinder.lean_cylinder(&k, 2.0, 4.0).unwrap_err();
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::ConeClosesWithinSpan)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::Degenerate);
        // a NaN or infinite slope or neutral height, or a finite pair whose radius law
        // overflows, is the caller's: invalid input, not a cone through the axis
        for (s, h) in [
            (f64::NAN, 4.0),
            (slope, f64::NAN),
            (f64::INFINITY, 4.0),
            (slope, f64::NEG_INFINITY),
            (1e308, -1e308),
        ] {
            let e = cylinder.lean_cylinder(&k, s, h).unwrap_err();
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR), "{s} {h}");
            assert_eq!(
                e.surface_failure(),
                Some(&SurfaceFailure::LeanNotFinite),
                "{s} {h}"
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{s} {h}");
        }
        let e = cone.lean_cylinder(&k, slope, 4.0).unwrap_err();
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NotACylinder));
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported);
    }

    /// Two end arcs of a short cylinder differ by two ulps at one control point. Their
    /// weights still describe the same circle; recovering each radius from point angles
    /// amplifies that rounding enough to refuse the cylinder.
    #[test]
    fn short_cylinder_with_rounded_end_arcs_keeps_its_exact_class() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::surface::implicit::{lies_on, AnalyticSupport};

        let k = kernel();
        let (radius, half, start) = (300.0, 0.0009_f64, -0.4);
        let weight = det::cos(half);
        let mut net = Vec::new();
        for y in [0.0, -80.0] {
            let mut row = Vec::new();
            for (i, (angle, w)) in [
                (start, 1.0),
                (start + half, weight),
                (start + 2.0 * half, 1.0),
            ]
            .into_iter()
            .enumerate()
            {
                let mut x = 10.0 + radius * det::cos(angle) / w;
                let z = 30.0 + radius * det::sin(angle) / w;
                if y < 0.0 && i == 1 {
                    x = x.next_up().next_up();
                }
                row.push(CPoint::new(x * w, y * w, z * w, w));
            }
            net.push(row);
        }
        let form = BSplineSurface::from_nurb(
            Nurb::new(
                net,
                1,
                2,
                vec![0.0, 0.0, 80.0, 80.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            false,
        );
        let cylinder = Cone::is_nurb_surface_cylinder(&k, &form, 1.0)
            .unwrap()
            .expect("a short cylinder");
        assert!((cylinder.base_radius() - radius).abs() < 1e-6);
        assert_eq!(cylinder.rev().base().gw_nurb(), form.gw_nurb());
        let support =
            AnalyticSupport::of(&crate::surface::surface::Surface::from(cylinder)).unwrap();
        assert!(lies_on(&form, &support.implicit()).unwrap(), "{support:?}");
    }

    /// A full or partial cylinder far from the origin whose summed Bézier half-sweeps
    /// round slightly below 360 degrees still recognises cleanly and passes
    /// `Surface::assert_valid` (including `SmSurfOfRevolution::Test #7`).
    #[test]
    fn far_from_origin_cylinder_keeps_matching_polar_curve_domain() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        use crate::surface::surface::Surface;

        let k = kernel();
        let seam = 0.6131_f64;
        let x = Vec3::new(det::cos(seam), det::sin(seam), 0.0);
        let y = Vec3::new(-det::sin(seam), det::cos(seam), 0.0);
        for (origin, radius, height, end_ang) in [
            (Point3::new(0.0, -1.0e6, 2.0e5), 6.0, 25.0, 360.0),
            (Point3::new(0.0, -1.0e6, 2.0e5), 6.0, 25.0, 200.0),
            (Point3::new(40.0, 25.0, 10.0), 0.1, 20.0, 360.0),
            (Point3::new(40.0, 25.0, 10.0), 2500.0, 20.0, 360.0),
        ] {
            let mut cyl = Cone::new_cylinder_bounded(
                origin, x, y, radius, 0.0, end_ang, height, false, false, false,
            );
            cyl.make_nurb(&k).unwrap();
            let nurbs = cyl.rev().base().clone();
            let found = Cone::is_nurb_surface_cylinder(&k, &nurbs, 1.0)
                .unwrap()
                .expect("a cylinder");
            let u_ivl = found.rev().step_uv_domain().u_interval();
            let polar_ivl = found
                .rev()
                .polar_curve()
                .expect("polar curve")
                .step_interval();
            assert_eq!(u_ivl, polar_ivl, "{origin:?} r={radius} end={end_ang}");
            if end_ang == 360.0 {
                assert_eq!(
                    u_ivl,
                    Extent1d::from_min_max(0.0, 360.0),
                    "{origin:?} r={radius}"
                );
            }

            let surface = Surface::from(found);
            let mut reports = AssertArray::new();
            let valid = surface
                .assert_valid(&k, Some(&mut reports), 2, ObjectKey(1))
                .unwrap();
            let failed: Vec<_> = reports.reports().iter().filter(|r| !r.ok).collect();
            assert!(
                valid && failed.is_empty(),
                "{origin:?} r={radius} end={end_ang}: {failed:?}"
            );
        }
    }

    /// #31451: a quarter cylinder turned and moved far from the origin, its net's coordinates
    /// rounded there, is recognised with one radius at both ends. Its two end circles read radii
    /// that differ by the coordinates' rounding (1e-10 at 2e5), which the test by radius alone
    /// took for a taper: a cone with its apex 1e12 away. A real taper of 1e-7, some 300 times
    /// that rounding at 2e5, stays a cone.
    #[test]
    fn a_turned_cylinder_far_from_the_origin_has_one_radius() {
        let k = kernel();
        let mut read_apart = 0;
        for (n, at) in [1e4, 5e4, 2e5]
            .into_iter()
            .flat_map(|far| (0..8_u8).map(move |n| (n, far)))
        {
            let angle = 0.3 + 0.7 * f64::from(n);
            let z = Vec3::new(det::cos(angle), 0.6, det::sin(angle))
                .unitize()
                .unwrap();
            let x = z.cross(Vec3::new(0.2, -0.5, 0.8)).unitize().unwrap();
            let origin = Point3::new(0.7 * at, -at, 0.4 * at);
            let quarter = |top: f64| {
                let mut cone = Cone::new_bounded(
                    origin,
                    x,
                    z.cross(x),
                    5.0,
                    top,
                    0.0,
                    90.0,
                    25.0,
                    false,
                    false,
                    false,
                );
                cone.make_nurb(&k).unwrap();
                cone.rev().base().clone()
            };
            let straight = quarter(5.0);
            let found = Cone::is_nurb_surface_cone(&k, &straight, 1.0)
                .unwrap()
                .unwrap();
            assert_eq!(found.bot_radius(), found.top_radius(), "{at} {n}");
            assert!(found.is_cylinder(), "{at} {n}");
            assert!((found.bot_radius() - 5.0).abs() < 1e-9, "{at} {n}");

            // the net does read two radii apart by more than the test by radius allows
            let uv = straight.natural_uv_domain();
            let end = |v: f64| {
                let p = straight.evaluate_point(Point2::new(uv.min().x, v)).unwrap();
                let (radius, _) = line_point_distance(origin, z, p);
                radius
            };
            if (end(uv.min().y) - end(uv.max().y)).abs() > EFF_ZERO * 6.0 {
                read_apart += 1;
            }

            let tapered = Cone::is_nurb_surface_cone(&k, &quarter(5.0 - 1e-7), 1.0)
                .unwrap()
                .unwrap();
            assert!(!tapered.is_cylinder(), "{at} {n}");
        }
        assert!(read_apart > 0);
    }

    /// #31451: a cone's distance along its own axis doesn't round its radii, so it doesn't make a
    /// real taper look like rounding. 1e8 along the axis, where a coordinate's rounding step is
    /// 1.5e-8, radii of 1000 and 1000 - 1e-7 stay apart, along each coordinate axis.
    #[test]
    fn a_taper_far_out_along_the_axis_stays_a_cone() {
        let k = kernel();
        for (z, x) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
            let mut cone = Cone::new_bounded(
                Vec3::ZERO + z * 1e8,
                x,
                z.cross(x),
                1000.0,
                1000.0 - 1e-7,
                0.0,
                90.0,
                1000.0,
                false,
                false,
                false,
            );
            cone.make_nurb(&k).unwrap();
            let found = Cone::is_nurb_surface_cone(&k, cone.rev().base(), 1.0)
                .unwrap()
                .unwrap();
            assert!(!found.is_cylinder(), "{z:?}");
            let taper = found.bot_radius() - found.top_radius();
            assert!((taper - 1e-7).abs() < 1e-11, "{z:?}: {taper:e}");
        }
    }

    /// A tall small-radius cylinder or cone far from the origin (#29848): rational-weight
    /// rounding on the arc's middle control point (`~1-2 ULP` of the world coordinate) is
    /// divided by the small radius when forming `top.frame.x_axis()`, leaving a small
    /// component along the axis. Keeping the canonical Z axis aligned with the ruling (and
    /// the cone axis) prevents `new_cylinder_bounded` / `new_bounded` from tilting the
    /// generator off the NURBS form over the tall height (`SmSurfOfRevolution::Test #10`).
    #[test]
    fn tall_thin_cylinder_and_cone_far_from_origin_keep_axis_and_pass_assert_valid() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        use crate::surface::surface::Surface;

        let k = kernel();
        // Axis-aligned (from offsetting a r=3000.01 fillet inward by 3000.0 at 60 m scale)
        // and oblique-axis tall thin cylinders.
        let oblique_z = Vec3::new(0.6, 0.8, 0.0);
        let oblique_x = Vec3::new(-0.8, 0.6, 0.0);
        let oblique_y = oblique_z.cross(oblique_x);
        let cases = [
            (
                "axis-aligned offset",
                Point3::new(56999.99, 36999.99, 3000.0),
                Vec3::X,
                Vec3::Y,
                Vec3::Z,
            ),
            (
                "oblique offset",
                Point3::new(56999.99, 36999.99, 3000.0),
                oblique_x,
                oblique_y,
                oblique_z,
            ),
        ];
        for (label, origin, x, y, expected_z) in cases {
            let mut outer = Cone::new_cylinder_bounded(
                origin, x, y, 3000.01, 0.0, 90.0, 22000.0, false, false, false,
            );
            outer.make_nurb(&k).unwrap();
            let inner = outer
                .create_offset_surface(&k, -3000.0, 0.0)
                .unwrap()
                .expect("offset cylinder");
            let nurbs = inner.rev().base().clone();
            let found = Cone::is_nurb_surface_cylinder(&k, &nurbs, 1.0)
                .unwrap()
                .expect("recognised cylinder");
            let found_z = found.rev().position().z_axis();
            assert!(
                (found_z - expected_z).length() < 1e-12,
                "{label}: axis tilted: {found_z:?} vs {expected_z:?}"
            );
            let surface = Surface::from(found);
            let mut reports = AssertArray::new();
            let valid = surface
                .assert_valid(&k, Some(&mut reports), 3, ObjectKey(1))
                .unwrap();
            let failed: Vec<_> = reports.reports().iter().filter(|r| !r.ok).collect();
            assert!(
                valid && failed.is_empty(),
                "{label}: assert_valid failed: {failed:?}"
            );
        }

        // Tall narrow cone far from the origin recognised by `is_nurb_surface_cone`.
        let mut outer_cone = Cone::new_bounded(
            Point3::new(56999.99, 36999.99, 3000.0),
            Vec3::X,
            Vec3::Y,
            3000.01,
            3000.02,
            0.0,
            90.0,
            22000.0,
            false,
            false,
            false,
        );
        outer_cone.make_nurb(&k).unwrap();
        let inner_cone = outer_cone
            .create_offset_surface(&k, -3000.0, 0.0)
            .unwrap()
            .expect("offset cone");
        let found_cone = Cone::is_nurb_surface_cone(&k, inner_cone.rev().base(), 1.0)
            .unwrap()
            .expect("recognised cone");
        let found_cone_z = found_cone.rev().position().z_axis();
        assert!(
            (found_cone_z - Vec3::Z).length() < 1e-10,
            "cone axis tilted: {found_cone_z:?}"
        );
        let cone_surface = Surface::from(found_cone);
        let mut reports = AssertArray::new();
        let valid = cone_surface
            .assert_valid(&k, Some(&mut reports), 3, ObjectKey(1))
            .unwrap();
        let failed: Vec<_> = reports.reports().iter().filter(|r| !r.ok).collect();
        assert!(
            valid && failed.is_empty(),
            "cone assert_valid failed: {failed:?}"
        );
    }

    /// A near-apex cone whose end radius sits in the window between `scaled_zero / 100`
    /// and `scaled_zero` (too small to fit as an arc, yet longer than the tighter
    /// degeneracy tolerance) must still be recognised as an apex cone, while a real tiny
    /// end circle far from the origin keeps its nonzero radius.
    #[test]
    fn near_apex_cone_within_scaled_zero_stays_recognised() {
        let k = Kernel::default();
        let pos = Axis2Placement::IDENTITY;
        for t in [0.0, 3e-13, 3e-12, 3e-11] {
            let top_tiny = Cone::create_canonical(&k, &pos, 2.0, t, 3.0, false, false).unwrap();
            let got = Cone::is_nurb_surface_cone(&k, top_tiny.rev().base(), 1.0)
                .unwrap()
                .unwrap_or_else(|| panic!("cone with top radius {t:e} must be recognised"));
            assert!(
                (got.bot_radius() - 2.0).abs() < 1e-6 && got.top_radius() <= 1e-9,
                "top t={t:e}: bot={} top={}",
                got.bot_radius(),
                got.top_radius()
            );

            let bot_tiny = Cone::create_canonical(&k, &pos, t, 2.0, 3.0, false, false).unwrap();
            let got_bot = Cone::is_nurb_surface_cone(&k, bot_tiny.rev().base(), 1.0)
                .unwrap()
                .unwrap_or_else(|| panic!("cone with bot radius {t:e} must be recognised"));
            assert!(
                (got_bot.top_radius() - 2.0).abs() < 1e-6 && got_bot.bot_radius() <= 1e-9,
                "bot t={t:e}: bot={} top={}",
                got_bot.bot_radius(),
                got_bot.top_radius()
            );
        }

        // A real tiny-tip cone far from the origin whose tip radius sits below `scaled_zero`
        // (|y| = 400_000 -> scaled_zero ~ 8e-5, r_top = 2e-5) must never be collapsed into a
        // zero-radius apex cone.
        let far_pos = Axis2Placement::new(Point3::new(0.0, 400_000.0, 0.0), Vec3::X, Vec3::Y);
        let far = Cone::create_canonical(&k, &far_pos, 15.0, 2e-5, 20.0, false, false).unwrap();
        if let Some(got_far) = Cone::is_nurb_surface_cone(&k, far.rev().base(), 1.0).unwrap() {
            assert!(
                (got_far.bot_radius() - 15.0).abs() < 1e-6
                    && (got_far.top_radius() - 2e-5).abs() < 1e-9,
                "far cone must keep its tip radius, not collapse to an apex: bot={} top={}",
                got_far.bot_radius(),
                got_far.top_radius()
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
