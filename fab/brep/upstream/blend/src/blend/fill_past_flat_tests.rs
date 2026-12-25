
    use super::*;

    #[test]
    fn three_flats_meet_in_the_mitre_s_point() {
        // z = y - 3, x + z = 48 and x - y = 23: 2 y + 20 = 48, so (37, 14, 11)
        let flats = [
            Flat {
                at: Vec3::new(0.0, 13.0, 10.0),
                normal: Vec3::new(0.0, -1.0, 1.0),
            },
            Flat {
                at: Vec3::new(38.0, 0.0, 10.0),
                normal: Vec3::new(1.0, 0.0, 1.0),
            },
            Flat {
                at: Vec3::new(38.0, 15.0, 10.0),
                normal: Vec3::new(1.0, -1.0, 0.0),
            },
        ];
        let near = Vec3::new(38.0, 15.0, 10.0);
        let at = meet(flats, near).map_or(f64::INFINITY, |p| {
            (p - Vec3::new(37.0, 14.0, 11.0)).length()
        });
        assert!(at < 1e-12, "{at}");
        let [a, b, _] = flats;
        assert!(meet([a, b, a], near).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
