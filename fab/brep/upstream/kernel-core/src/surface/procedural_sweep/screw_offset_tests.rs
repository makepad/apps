
    use super::*;
    use crate::surface::procedural_sweep::RadialLaw;

    fn motion() -> ScrewMotion {
        ScrewMotion::new(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), 2.5, None).unwrap()
    }

    #[test]
    fn a_flank_moves_along_the_three_dimensional_normal() {
        let start = Vec3::new(8.6, 0.0, -0.3);
        let end = Vec3::new(10.0, 0.0, 0.5);
        for distance in [-0.1, 0.1] {
            let section = ScrewOffsetSection::new(start, end, &motion(), distance).unwrap();
            for x in [0.0, 0.137, 0.5, 0.831, 1.0] {
                let source = start + (end - start) * x;
                let velocity = Vec3::new(-source.y, source.x, 2.5 / TAU);
                let normal = (end - start).cross(velocity).unitize().unwrap();
                let (point, tangent) = section.evaluate(x).unwrap();
                assert!((point - source - normal * distance).length() < 1e-14);
                assert!(point.y.abs() > 1e-3);
                assert!(tangent.dot(normal).abs() < 1e-13);
            }
        }
    }

    #[test]
    fn the_meridian_phase_recovers_the_original_generator() {
        let section = ScrewOffsetSection::new(
            Vec3::new(8.6, 0.0, -0.3),
            Vec3::new(10.0, 0.0, 0.5),
            &motion(),
            0.1,
        )
        .unwrap();
        for t in [0.0, 0.231, 0.719, 1.0] {
            let m = section.meridian(t, Vec3::new(1.0, 0.0, 0.0)).unwrap();
            let reconstructed = Vec3::new(
                m.point.x * det::cos(m.phase),
                m.point.x * det::sin(m.phase),
                m.point.y + (2.5 / TAU) * m.phase,
            );
            assert!((reconstructed - section.evaluate(t).unwrap().0).length() < 1e-13);
        }
    }

    #[test]
    fn the_certificate_covers_interior_parameters_off_the_interpolation_net() {
        let section = ScrewOffsetSection::new(
            Vec3::new(8.6, 0.0, -0.3),
            Vec3::new(10.0, 0.0, 0.5),
            &motion(),
            -0.1,
        )
        .unwrap();
        let net = section.approximate(1e-7).unwrap();
        assert!(net.bound <= 1e-7);
        assert!(net.parameters.len() > 2);
        for (parameters, points) in net.parameters.windows(2).zip(net.points.windows(2)) {
            let [a, b] = parameters else { unreachable!() };
            let [pa, pb] = points else { unreachable!() };
            for fraction in [0.113, 0.381, 0.719, 0.937] {
                let parameter = a + (b - a) * fraction;
                let interpolated = *pa + (*pb - *pa) * fraction;
                let actual = section.evaluate(parameter).unwrap().0;
                assert!((actual - interpolated).length() <= net.bound);
            }
        }
    }

    #[test]
    fn singular_and_noninvariant_inputs_are_refused() {
        assert!(ScrewOffsetSection::new(Vec3::ZERO, Vec3::ZERO, &motion(), 0.1).is_err());
        let law = RadialLaw::new(Vec3::new(1.0, 0.0, 0.0), vec![0.0, 1.0], vec![0.0, 1.0]).unwrap();
        let varying =
            ScrewMotion::new(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), 2.5, Some(law)).unwrap();
        assert!(ScrewOffsetSection::new(
            Vec3::new(8.6, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.5),
            &varying,
            0.1
        )
        .is_err());
        let axial =
            ScrewOffsetSection::new(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &motion(), 0.1).unwrap();
        assert!(axial.evaluate(0.5).is_err());
        assert!(axial.approximate(1e-6).is_err());
    }

    #[test]
    fn a_cylindrical_section_refuses_an_inward_offset_past_its_radius() {
        let start = Vec3::new(2.0, 0.0, 0.0);
        let end = Vec3::new(2.0, 0.0, 5.0);
        let fitting = ScrewOffsetSection::new(start, end, &motion(), 1.0).unwrap();
        let net = fitting.approximate(1e-7).unwrap();
        assert_eq!(
            net.points,
            [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 5.0)]
        );

        let folded = ScrewOffsetSection::new(start, end, &motion(), 3.0).unwrap();
        let error = folded.approximate(1e-7).unwrap_err();
        assert!(error.to_string().contains("focal fold"), "{error}");
    }
    #[test]
    fn a_continued_profile_keeps_its_source_coordinates() {
        let section = ScrewOffsetSection::new(
            Vec3::new(8.6, 0.0, -0.3),
            Vec3::new(10.0, 0.0, 0.5),
            &motion(),
            0.1,
        )
        .unwrap();
        let (mut profile, bound) = section
            .approximate_profile([2.0, 4.0], [1.0, 5.0], 1e-5)
            .unwrap();
        assert!(bound <= 1e-5);
        for w in [1.0, 1.371, 2.719, 3.237, 4.813, 5.0] {
            let exact = section.evaluate((w - 2.0) / 2.0).unwrap().0;
            let actual = profile.evaluate(w, 0, false, false).unwrap()[0];
            assert!((exact - actual).length() <= bound);
        }
        let mut data = profile.canonical().unwrap();
        data.control_points[0].y += 0.01;
        profile
            .set_canonical(&CanonicalData {
                dim: data.dim,
                degree: data.degree,
                control_points: &data.control_points,
                form: data.form,
                knot_multiplicities: &data.knot_multiplicities,
                knots: &data.knots,
                knot_type: data.knot_type,
                weights: None,
                trim: None,
            })
            .unwrap();
        assert!(section.certify_profile([2.0, 4.0], &profile).unwrap() >= 0.0099);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
