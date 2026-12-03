
    use super::*;
    use solidcore_record::shaft_spline::{
        OutlinePiece, PlanRefusal, SplineForm, SplineMake, SplineMaster, SplineQuantity, ToothRole,
        ToothWhy,
    };
    use solidcore_record::Seg2;

    /// A straight-sided spline of six teeth, 28 over 23 mm, 6 mm wide: a shaft and its hub.
    fn straight() -> SplineNumbers {
        SplineNumbers {
            form: SplineForm::Straight,
            make: SplineMake::Both,
            teeth: 6,
            length: 20.0,
            major_diameter: Some(28.0),
            minor_diameter: Some(23.0),
            tooth_width: Some(6.0),
            side_clearance: Some(0.05),
            major_clearance: Some(0.3),
            minor_clearance: Some(0.2),
            hub_diameter: Some(40.0),
            with_hub: true,
            with_shaft: true,
            ..SplineNumbers::default()
        }
    }

    #[test]
    fn a_straight_sided_spline_is_planned_in_record_types() {
        let made = plan(&straight()).unwrap();
        assert_eq!((made.shaft.teeth, made.hub.teeth), (6, 6));
        // The shaft's outline lies between its two circles, and the hub's opening clears it by
        // the clearances asked for.
        assert_eq!(
            (made.shaft.least_radius, made.shaft.most_radius),
            (11.5, 14.0)
        );
        assert!((made.made.hub_major_diameter - 28.6).abs() < 1e-12);
        assert!((made.made.hub_minor_diameter - 23.4).abs() < 1e-12);
        assert_eq!(made.made.positions, 6);
        assert!(made.master.is_none());
        assert!(made
            .shaft
            .tooth
            .iter()
            .any(|piece| piece.role() == ToothRole::Flank));
    }

    #[test]
    fn a_refused_number_names_itself_as_data() {
        let refused = plan(&SplineNumbers {
            tooth_width: Some(f64::NAN),
            ..straight()
        })
        .unwrap_err();
        assert_eq!(refused.quantity(), Some(SplineQuantity::ToothWidth));
        assert_eq!(
            refused,
            SplineRefusal::Refused {
                refusal: PlanRefusal::NotANumber {
                    quantity: SplineQuantity::ToothWidth
                }
            }
        );
    }

    /// The refusals of the outline functions are the kernel's failures as data, never words.
    #[test]
    fn the_kernel_refusals_come_as_data() {
        let made = plan(&straight()).unwrap();
        assert_eq!(
            outline_points(&made.shaft, f64::NAN).map(|_| ()),
            Err(SplineRefusal::Invalid {
                why: ToothWhy::OutlineNotFinite
            })
        );
        assert_eq!(
            space_section(&made.shaft, f64::NAN, 14.5).map(|_| ()),
            Err(SplineRefusal::Invalid {
                why: ToothWhy::ToothAngleNotANumber
            })
        );
        assert_eq!(
            space_section(&made.shaft, 0.0, 13.0).map(|_| ()),
            Err(SplineRefusal::OutOfRange {
                what: "radius".to_string(),
                value: 13.0,
                above: 14.0,
                up_to: 100_000.0,
            })
        );
        assert_eq!(
            bezier_pieces(3, &[], &[]).map(|_| ()),
            Err(SplineRefusal::Invalid {
                why: ToothWhy::NotASpline
            })
        );
        assert_eq!(
            cutter_radius(f64::NAN, 11.5, 14.0, 0.1),
            Err(SplineRefusal::Refused {
                refusal: PlanRefusal::CutterNotANumber { most: 100_000.0 }
            })
        );
        let small = cutter_radius(1.0, 11.5, 14.0, 0.1).unwrap_err();
        assert!(
            matches!(
                small,
                SplineRefusal::Refused {
                    refusal: PlanRefusal::CutterTooSmall { at_least }
                } if (at_least - 5.2).abs() < 1e-12
            ),
            "{small:?}"
        );
        assert_eq!(small.quantity(), Some(SplineQuantity::CutterDiameter));
    }

    #[test]
    fn an_outline_gives_its_points_and_the_section_of_a_space() {
        let made = plan(&straight()).unwrap();
        let points = outline_points(&made.shaft, 0.0).unwrap();
        assert!(outline_points(&made.shaft, f64::NAN).is_err());
        // Every point lies between the outline's two circles, of radius 11.5 and 14: the squares
        // of its distances from the axis lie between theirs.
        assert!(points.len() >= 24);
        assert!(points
            .iter()
            .all(|p| (132.25 - 1e-6..=196.0 + 1e-6).contains(&(p[0] * p[0] + p[1] * p[1]))));
        let section = space_section(&made.shaft, 0.0, 14.5).unwrap();
        assert!(section.apart);
        assert_eq!(section.tolerance.to_bits(), made.shaft.tolerance.to_bits());
        assert!(section
            .floor
            .iter()
            .any(|piece| matches!(piece, OutlinePiece::Arc { .. } | OutlinePiece::Line { .. })));
        assert!(space_section(&made.shaft, f64::NAN, 14.5).is_err());
        assert!(space_section(&made.shaft, 0.0, 13.0).is_err());
    }

    #[test]
    fn the_plan_carries_the_pitch_the_seams_and_the_spaced_teeth() {
        let tau = std::f64::consts::TAU;
        // Without a master spline: tooth 0, on angle 0; every tooth has its space.
        let plain = plan(&straight()).unwrap();
        let pitch = tau / 6.0;
        assert_eq!(plain.tooth_pitch.to_bits(), pitch.to_bits());
        assert_eq!(plain.tooth_at.to_bits(), 0.0_f64.to_bits());
        assert_eq!(plain.shaft_seam.to_bits(), (pitch * 0.5).to_bits());
        assert_eq!(plain.hub_seam.to_bits(), 0.0_f64.to_bits());
        assert_eq!(plain.spaced_teeth.len(), 6);
        for (k, tooth) in plain.spaced_teeth.iter().enumerate() {
            let k = u32::try_from(k).unwrap();
            assert_eq!(tooth.tooth, k);
            assert_eq!(tooth.angle.to_bits(), (pitch * f64::from(k)).to_bits());
        }
        for (form, angle) in [
            (SplineMaster::ToothOut, 0.0),
            (SplineMaster::ToothOut, 47.0),
            (SplineMaster::WideTooth, -100.0),
        ] {
            let made = plan(&SplineNumbers {
                master: form,
                master_angle: Some(angle),
                ..straight()
            })
            .unwrap();
            // The outline is one period of the whole ring, a full turn; the teeth as counted are
            // a sixth of one.
            assert_eq!(made.shaft.pitch_angle.to_bits(), tau.to_bits());
            assert_eq!(made.tooth_pitch.to_bits(), pitch.to_bits());
            let m = made.master.unwrap();
            // The tooth opposite the master spline.
            let opposite = (m.tooth + 3) % 6;
            let at = m.turn + made.tooth_pitch * f64::from(opposite);
            assert_eq!(made.tooth_at.to_bits(), at.to_bits(), "{form:?} {angle}");
            // Every tooth but the master spline's has its space, at its own angle.
            assert_eq!(made.spaced_teeth.len(), 5);
            for tooth in &made.spaced_teeth {
                assert_ne!(tooth.tooth, m.tooth);
                let at = m.turn + pitch * f64::from(tooth.tooth);
                assert_eq!(tooth.angle.to_bits(), at.to_bits());
            }
            // The seams: half a pitch on from the first tooth that stands, and over it.
            let first = u32::from(m.tooth == 0);
            let seam = m.turn + pitch * (f64::from(first) + 0.5);
            assert_eq!(made.shaft_seam.to_bits(), seam.to_bits(), "{form:?}");
            let seam = m.turn + pitch * f64::from(first);
            assert_eq!(made.hub_seam.to_bits(), seam.to_bits(), "{form:?}");
            // The hub's arc laid over the shaft: turned by the hub's start.
            assert_eq!(
                m.hub_arc_on_shaft.radius.to_bits(),
                m.hub_arc.radius.to_bits()
            );
            let start = m.hub_arc.start + made.hub_start;
            let end = m.hub_arc.end + made.hub_start;
            assert_eq!(m.hub_arc_on_shaft.start.to_bits(), start.to_bits());
            assert_eq!(m.hub_arc_on_shaft.end.to_bits(), end.to_bits());
        }
    }

    #[test]
    fn the_module_for_a_radius_puts_the_tips_on_it() {
        // 20 teeth, addendum 0.5: the tips lie at the module times 10.5.
        let module = module_for_major_radius(20.0, 0.5, 0.0, 15.0).unwrap();
        assert_eq!(module.to_bits(), (2.0 * 15.0 / 21.0_f64).to_bits());
        // With a profile shift of 0.25 the tips lie at the module times 10.75.
        let shifted = module_for_major_radius(20.0, 0.5, 0.25, 15.0).unwrap();
        assert_eq!(shifted.to_bits(), (2.0 * 15.0 / 21.5_f64).to_bits());
        for (teeth, addendum, shift, radius) in [
            (20.0, 0.5, 0.0, 0.0),
            (20.0, 0.5, 0.0, -15.0),
            (20.0, 0.5, 0.0, f64::NAN),
            (20.0, 0.5, 0.0, f64::INFINITY),
            (20.0, -10.5, 0.0, 15.0),
            (20.0, -20.0, 0.0, 15.0),
            (f64::NAN, 0.5, 0.0, 15.0),
            (20.0, 0.5, f64::INFINITY, 15.0),
            (1e-300, 0.0, 0.0, f64::MAX),
        ] {
            assert_eq!(
                module_for_major_radius(teeth, addendum, shift, radius),
                None,
                "{teeth} {addendum} {shift} {radius}"
            );
        }
        // A spline fitted to a shaft takes the same module.
        let numbers = SplineNumbers {
            form: SplineForm::Involute,
            teeth: 20,
            module: None,
            ..straight()
        };
        let fitted = fit_to_shaft_within(&numbers, 15.0);
        assert_eq!(fitted.module.map(f64::to_bits), Some(module.to_bits()));
        // The numbers given are left as they were.
        assert_eq!(numbers.module, None);
    }

    /// A round face along +Z: radius 10, from z = 0 to z = 30.
    fn face_along_z() -> RoundFace {
        RoundFace {
            axis_point: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 10.0,
            start: 0.0,
            end: 30.0,
        }
    }

    #[test]
    fn a_round_face_gives_its_seat_and_its_measures() {
        let face = face_along_z();
        assert_eq!(off_cylinder(&face, Vec3::new(12.0, 0.0, 5.0)), 2.0);
        assert!(nearer_start(&face, Vec3::new(10.0, 0.0, 3.0)));
        assert!(!nearer_start(&face, Vec3::new(10.0, 0.0, 27.0)));
        // Picked near the top: the free end is the top, the face runs on against +Z.
        let seat = seat_frame(&face, Vec3::new(0.0, 11.0, 28.0), None).unwrap();
        assert_eq!(seat.plane.origin, Vec3::new(0.0, 0.0, 30.0));
        assert_eq!(seat.plane.x, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(seat.inward, -1.0);
        assert_eq!(seat.room, 30.0);
        let close = |a: Vec3, b: Vec3| {
            (a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12 && (a.z - b.z).abs() < 1e-12
        };
        assert!(close(seat.at, Vec3::new(0.0, 10.0, 28.0)), "{:?}", seat.at);
        // A start given decides the free end.
        let from_start = seat_frame(&face, Vec3::new(0.0, 11.0, 28.0), Some(Vec3::ZERO)).unwrap();
        assert_eq!(from_start.inward, 1.0);
        let flat = RoundFace { end: 0.0, ..face };
        assert_eq!(
            seat_frame(&flat, Vec3::ZERO, None),
            Err(SeatRefusal::NoSize)
        );
        let lost = RoundFace {
            axis: Vec3::new(f64::NAN, 0.0, 1.0),
            ..face
        };
        assert_eq!(
            seat_frame(&lost, Vec3::ZERO, None),
            Err(SeatRefusal::NoDirection)
        );
        let none = RoundFace {
            axis: Vec3::ZERO,
            ..face
        };
        assert_eq!(
            seat_frame(&none, Vec3::ZERO, None),
            Err(SeatRefusal::NoPlane)
        );
        let starts = start_candidates(&face, Vec3::new(10.0, 0.0, 2.0), false).unwrap();
        assert_eq!(starts[0], Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(starts[3], Vec3::ZERO);
        let bore = start_candidates(&face, Vec3::new(10.0, 0.0, 2.0), true).unwrap();
        assert_eq!(bore[0], Vec3::new(15.0, 0.0, 0.0));
        assert!(close(
            moved_out(&seat.plane, Vec3::new(0.0, 10.0, 28.0), 2.0),
            Vec3::new(0.0, 12.0, 28.0)
        ));
        let m = into_frame(&seat.plane).unwrap();
        assert_eq!(m[3], [0.0, 0.0, -30.0, 1.0]);
    }

    #[test]
    fn lines_chords_boxes_and_angles_are_measured() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let gap = axis_gap(Vec3::ZERO, z, Vec3::new(3.0, 4.0, 7.0), z);
        assert_eq!((gap.lean, gap.off), (0.0, 5.0));
        let chord = chord_gap(z, Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0));
        assert_eq!((chord.length, chord.lean), (2.0, 0.0));
        let angle = centre_angle(
            &Plane::XY,
            Vec3::new(-1.0, 1.0, 0.0),
            Vec3::new(1.0, 3.0, 0.0),
        );
        assert!((angle - std::f64::consts::FRAC_PI_2).abs() < 1e-15);
        assert_eq!(points_apart([0.0, 0.0], [3.0, 4.0]), 5.0);
    }

    /// Which way a turned tool lies, as the kernel decides it: the app compares no angles.
    #[test]
    fn a_turned_tool_shows_which_way_it_went() {
        let quarter = std::f64::consts::FRAC_PI_2;
        assert_eq!(copy_turn(0.5, 1.5, false), 1.0);
        assert_eq!(copy_turn(0.5, 1.5, true), -1.0);
        assert!(turn_tells_sense(0.0, quarter));
        assert!(!turn_tells_sense(0.0, std::f64::consts::PI));
        // A box about +Y lies where a quarter turn from angle 0 puts it; one about -Y lies turned
        // back.
        let up = (Vec3::new(-1.0, 9.0, 0.0), Vec3::new(1.0, 11.0, 1.0));
        let down = (Vec3::new(-1.0, -11.0, 0.0), Vec3::new(1.0, -9.0, 1.0));
        assert!(!lies_turned_back(&Plane::XY, up.0, up.1, 0.0, quarter));
        assert!(lies_turned_back(&Plane::XY, down.0, down.1, 0.0, quarter));
        assert_eq!(quarter_turn_in(-1.0, false), -quarter);
        assert_eq!(quarter_turn_in(-1.0, true), quarter);
        // A box reaching 5 along +Z and 2 back lies inward along +Z only.
        let (min, max) = (Vec3::new(-1.0, -1.0, -2.0), Vec3::new(1.0, 1.0, 5.0));
        assert!(lies_inward(&Plane::XY, 1.0, min, max));
        assert!(!lies_inward(&Plane::XY, -1.0, min, max));
    }

    #[test]
    fn an_outline_is_one_loop_and_a_space_a_cutter_section_or_a_region() {
        let made = plan(&straight()).unwrap();
        let whole = outline_loop(&made.shaft, 0.0).unwrap();
        // Six teeth, each its pieces; the pieces cover the loop's segments in order.
        assert_eq!(whole.pieces.len() % 6, 0);
        let covered: usize = whole.pieces.iter().map(|p| p.segs).sum();
        assert_eq!(covered, whole.segs.len());
        let tops = whole.pieces.iter().filter(|p| p.top).count();
        assert!(tops >= 6 && tops % 6 == 0, "{tops}");
        // Every tooth has a top, and a top is numbered by its own tooth: the tops' numbers are
        // the six teeth.
        let mut numbers: Vec<u32> = whole
            .pieces
            .iter()
            .filter(|p| p.top)
            .map(|p| tooth_at(6, 0.0, p.middle))
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers, [0, 1, 2, 3, 4, 5]);
        let space = space_section(&made.shaft, 0.0, 14.5).unwrap();
        let cut = cutter_section(&space, 11.5, 5.0, 14.5).unwrap().unwrap();
        assert_eq!(cut.spans.len(), space.floor.len());
        let floor: usize = cut.spans.iter().sum();
        assert_eq!(floor + 3, cut.segs.len());
        // An arc of the floor stays an arc.
        assert!(cut.segs.iter().any(|s| matches!(s, Seg2::Arc { .. })));
        // The cutter's axis lies on the space's middle line, 16.5 from the shaft's axis.
        let squared = cut.axis_at.x * cut.axis_at.x + cut.axis_at.y * cut.axis_at.y;
        assert!((squared - 272.25).abs() < 1e-9, "{squared}");
        // The whole cross-section of the space, ended square.
        let region = space_region(&space, 14.5).unwrap();
        assert_eq!(region.spans, cut.spans);
        assert_eq!(region.segs.len(), cut.segs.len());
        assert!(matches!(
            region.segs.get(floor + 1),
            Some(Seg2::Arc { radius, .. }) if *radius == 14.5
        ));
        assert!(space_region(&space, 1.0).is_err());
    }

    #[test]
    fn a_chamfer_section_and_its_plane() {
        let chamfer = EndChamfer {
            radius: 10.0,
            radial: 1.0,
            axial: 1.0,
            past: 0.0,
            flush: None,
        };
        let section = chamfer_section(&chamfer, 0.1, true).unwrap();
        assert_eq!((section.points.len(), section.slope), (3, 2));
        let none = EndChamfer {
            radial: f64::NAN,
            ..chamfer
        };
        assert_eq!(
            chamfer_section(&none, 0.1, true),
            Err(ChamferRefusal::NotFinite)
        );
        let deep = EndChamfer {
            radial: 12.0,
            ..chamfer
        };
        assert_eq!(
            chamfer_section(&deep, 0.1, true),
            Err(ChamferRefusal::ReachesAxis)
        );
        let through = chamfer_plane(&Plane::XY, -1.0, 0.0);
        assert_eq!(through.x, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(through.y, Vec3::new(0.0, 0.0, -1.0));
    }

    #[test]
    fn the_plan_carries_the_chamfers_as_made() {
        let plain = plan(&SplineNumbers {
            end_chamfer: Some(0.5),
            ..straight()
        })
        .unwrap();
        let end = plain.end_chamfer.unwrap();
        assert_eq!((end.axial, end.radial), (0.5, 0.5));
        assert!(plain.entry_chamfer.is_none());
        let two = plan(&SplineNumbers {
            entry_chamfer: Some(0.5),
            entry_chamfer_distance2: Some(0.25),
            ..straight()
        })
        .unwrap();
        let entry = two.entry_chamfer.unwrap();
        assert_eq!((entry.axial, entry.radial), (0.5, 0.25));
        let refused = plan(&SplineNumbers {
            end_chamfer_angle: Some(30.0),
            ..straight()
        })
        .unwrap_err();
        assert_eq!(refused.quantity(), Some(SplineQuantity::EndChamferAngle));
        assert_eq!(
            refused,
            SplineRefusal::Refused {
                refusal: PlanRefusal::ChamferShapeWithout {
                    quantity: SplineQuantity::EndChamferAngle,
                    chamfer: SplineQuantity::EndChamfer,
                }
            }
        );
    }

    #[test]
    fn a_size_left_out_is_the_shaft_own() {
        let numbers = SplineNumbers {
            major_diameter: None,
            ..straight()
        };
        assert_eq!(
            fit_to_shaft_within(&numbers, 15.0).major_diameter,
            Some(30.0)
        );
        // A size given within a thousandth of the shaft's own is the shaft's own.
        let close = SplineNumbers {
            major_diameter: Some(30.01),
            ..straight()
        };
        let fitted = fit_to_shaft_within(&close, 15.0);
        assert_eq!(fitted.major_diameter, Some(30.0));
        assert_eq!(close.major_diameter, Some(30.01));
        assert!((same_size(15.0) - 0.015).abs() < 1e-15);
        // Nothing but the size changes: which parts take the spline is the caller's own.
        assert_eq!(
            fitted,
            SplineNumbers {
                major_diameter: Some(30.0),
                ..straight()
            }
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
