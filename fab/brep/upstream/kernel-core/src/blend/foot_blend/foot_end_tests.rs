
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-12
    }

    /// A web on a base plate (a T): the probe stands in the web's foot and crosses it; past its
    /// far side, under the plate's top, is the plate.
    #[test]
    fn a_web_on_a_plate_is_probed_across_its_foot() {
        let (nf, no) = (Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let foot = foot_probe(nf, no, Point3::new(45.0, 50.0, 10.0), 0.01).unwrap();
        assert!(
            near(foot.inside, Point3::new(45.01, 50.0, 10.01)),
            "{foot:?}"
        );
        assert!(near(foot.away, Vec3::new(1.0, 0.0, 0.0)), "{foot:?}");
        let past = past_far_side(
            foot,
            Point3::new(55.0, 50.0, 10.01),
            Vec3::new(1.0, 0.0, 0.0),
            no,
            0.01,
        );
        assert!(
            near(past.unwrap(), Point3::new(55.01, 50.0, 9.99)),
            "{past:?}"
        );
    }

    #[test]
    fn flat_faces_and_a_far_face_along_the_ray_are_not_probed() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(foot_probe(up, up, Point3::ZERO, 0.01), None);
        let foot = FootProbe {
            inside: Point3::ZERO,
            away: Vec3::new(1.0, 0.0, 0.0),
        };
        assert_eq!(
            past_far_side(foot, Point3::ZERO, Vec3::new(0.0, 1.0, 0.0), up, 0.01),
            None
        );
    }

    #[test]
    fn the_probe_distance_is_ten_tolerances_at_least() {
        assert_eq!(probe_distance([1e-6, 1e-5], 0.01), 0.01);
        assert!((probe_distance([0.01, 0.002], 0.01) - 0.1).abs() < 1e-15);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
