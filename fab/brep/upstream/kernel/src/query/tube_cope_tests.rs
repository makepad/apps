
    use super::*;

    const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
    const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    /// The start of a straight 200 mm tube along +X from the origin, section x = +Y.
    fn start() -> Terminal {
        terminal_at(Vec3::new(0.0, 0.0, 0.0), Y, Z, 200.0, false).unwrap()
    }

    /// A mate along +Y through the origin, 300 long, from y = -150.
    fn mate(radius: f64) -> Mate {
        Mate {
            origin: Vec3::new(0.0, -150.0, 0.0),
            axis: Y,
            radius,
            length: 300.0,
            coped_start: 0.0,
            coped_end: 0.0,
        }
    }

    #[test]
    fn a_path_end_turns_its_section_round_into_the_stock() {
        let t = terminal_at(Vec3::new(5.0, 0.0, 0.0), Y, Z, 10.0, true).unwrap();
        assert_eq!((t.axis, t.x, t.y), (-X, Y, -Z));
        assert!(terminal_at(Vec3::new(0.0, 0.0, 0.0), Y, Y, 10.0, false).is_err());
    }

    #[test]
    fn a_square_mate_reaches_its_radius_in_and_spans_the_tube_along_itself() {
        // c = 0, sine = 1: depth = R; along = 150, so the joint spans 150 -/+ r on the mate.
        let fit = fit(&start(), 20.0, &mate(30.0), &[]).unwrap().unwrap();
        assert_eq!(
            fit,
            Fit {
                origin: Vec3::new(0.0, -150.0, 0.0),
                depth: 30.0
            }
        );
        let mut coped = mate(30.0);
        coped.coped_start = 130.0;
        assert_eq!(
            super::fit(&start(), 20.0, &coped, &[]).unwrap(),
            Err(Refusal::MateCope)
        );
        coped.coped_start = 129.0;
        assert!(super::fit(&start(), 20.0, &coped, &[]).unwrap().is_ok());
    }

    #[test]
    fn refusals_carry_what_failed() {
        let mut off = mate(30.0);
        off.origin = Vec3::new(20.0, -150.0, 0.0);
        assert_eq!(
            fit(&start(), 20.0, &off, &[]).unwrap(),
            Err(Refusal::OffAxis { distance: 20.0 })
        );
        assert_eq!(
            fit(&start(), 20.0, &mate(15.0), &[]).unwrap(),
            Err(Refusal::Smaller {
                mate_diameter: 30.0,
                tube_diameter: 40.0
            })
        );
        let mut along = mate(30.0);
        along.axis = X;
        along.origin = Vec3::new(-150.0, 0.0, 0.0);
        assert!(matches!(
            fit(&start(), 20.0, &along, &[]).unwrap(),
            Err(Refusal::Parallel { .. })
        ));
        let others = [line_box(
            Vec3::new(0.0, 100.0, 0.0),
            Vec3::new(10.0, 100.0, 0.0),
            20.0,
        )];
        assert_eq!(
            fit(&start(), 20.0, &mate(30.0), &others).unwrap(),
            Err(Refusal::MeetsOther)
        );
    }

    fn equal_square(depth: f64) -> (Terminal, [(Vec3, f64); 1], f64) {
        (start(), [(Y, 20.0)], depth)
    }

    #[test]
    fn equal_square_tubes_unwrap_to_r_times_abs_cos() {
        // R = r, c = 0: the exit station is |w| = r*|cos(theta)|. L = r, so with tolerance 0.05
        // the step is 0.05/20 and n = ceil(2*pi/0.0025) = 2514.
        let (end, mates, depth) = equal_square(20.0);
        let cope = Cope {
            end: &end,
            radius: 20.0,
            mates: &mates,
            depth,
        };
        let t = template(&cope, 0.0, 0.05, 65_536, &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(t.points.len(), 2515);
        for (i, p) in t.points.iter().enumerate() {
            let theta = core::f64::consts::TAU * (i % 2514) as f64 / 2514.0;
            assert!(
                (p[1] - 20.0 * det::cos(theta).abs()).abs() < 1e-9,
                "{i}: {p:?}"
            );
        }
        assert!((t.circumference - 40.0 * core::f64::consts::PI).abs() < 1e-12);
        assert_eq!(t.seam_direction, Y);
    }

    #[test]
    fn a_tight_tolerance_or_a_cancel_refuses_the_template() {
        let (end, mates, depth) = equal_square(20.0);
        let cope = Cope {
            end: &end,
            radius: 20.0,
            mates: &mates,
            depth,
        };
        assert_eq!(
            template(&cope, 0.0, 1e-6, 65_536, &|| false).unwrap(),
            Err(TemplateRefusal::TooManySegments)
        );
        assert_eq!(
            template(&cope, 0.0, 0.05, 65_536, &|| true).unwrap(),
            Err(TemplateRefusal::Cancelled)
        );
        let shallow = Cope {
            depth: 10.0,
            ..cope
        };
        assert_eq!(
            template(&shallow, 0.0, 0.05, 65_536, &|| false).unwrap(),
            Err(TemplateRefusal::OutsideDepth)
        );
    }

    /// A mate axis 1e-8 short of unit length, nearly along the tube (sine 0.0014), from `-axis`
    /// so its axis passes through the endpoint. Unnormalised, the cut's depth comes out as
    /// 7.1067 and its station at radial +Y as 7.0707; with the axis rescaled both are
    /// `(R + c*r)/sine = 7.1428536` for equal radii 0.005.
    fn near_unit_mate() -> Mate {
        let axis = Vec3::new(0.999_999_01, 0.0014, 0.0);
        Mate {
            origin: -axis,
            axis,
            radius: 0.005,
            length: 20.0,
            coped_start: 0.0,
            coped_end: 0.0,
        }
    }

    #[test]
    fn a_mate_axis_a_hair_off_unit_length_is_rescaled_before_the_cut() {
        let m = near_unit_mate();
        assert!(unit(m.axis) && (m.axis.length() - 1.0).abs() > 9e-9);
        let n = m.axis / m.axis.length();
        let sine = sqrt(1.0 - n.x * n.x);
        let exact = (0.005 + n.x * 0.005) / sine;
        assert!((exact - 7.142_853_57).abs() < 1e-8, "{exact}");
        // The terminal is 7.12 long: the true cut reaches past it.
        let t = terminal_at(Vec3::new(0.0, 0.0, 0.0), Y, Z, 7.12, false).unwrap();
        assert_eq!(fit(&t, 0.005, &m, &[]).unwrap(), Err(Refusal::PastTerminal));
        // Long enough, the fit's depth is the normalised one.
        let t = terminal_at(Vec3::new(0.0, 0.0, 0.0), Y, Z, 7.2, false).unwrap();
        let f = fit(&t, 0.005, &m, &[]).unwrap().unwrap();
        assert!((f.depth - exact).abs() < 1e-9, "{}", f.depth);
        // The template's first point is the seam at radial +Y (the end's x): the same station.
        let mates = [(m.axis, 0.005)];
        let cope = Cope {
            end: &t,
            radius: 0.005,
            mates: &mates,
            depth: f.depth,
        };
        let tpl = template(&cope, 0.0, 0.01, 65_536, &|| false)
            .unwrap()
            .unwrap();
        assert!(
            (tpl.points[0][1] - exact).abs() < 1e-9,
            "{}",
            tpl.points[0][1]
        );
        assert!((tpl.outer_diameter - 0.01).abs() < 1e-15);
    }

    #[test]
    fn end_cuts_cross_when_they_meet_within_the_clearance() {
        // Separated, touching and overlapping cuts on a 100 mm straight.
        assert!(!ends_cross(30.0, 40.0, 100.0));
        assert!(ends_cross(50.0, 50.0, 100.0));
        assert!(ends_cross(50.0, 50.0 - CLEAR / 2.0, 100.0));
        assert!(ends_cross(60.0, 50.0, 100.0));
        assert!(ends_cross(f64::NAN, 0.0, 100.0));
        assert!(ends_cross(0.0, 0.0, f64::INFINITY));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
