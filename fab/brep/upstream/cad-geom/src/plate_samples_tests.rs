
    use super::*;

    /// A round hole and a slot on a 100 x 100 plate with 10 mm chamfers: each hole's centre, rim
    /// and slot sides, then the 6 x 6 grid less its chamfered corners, and four lines each way.
    #[test]
    fn a_plate_asks_its_holes_then_its_grid() {
        let round = PlateHole {
            centre: [20.0, 20.0],
            ends: [[20.0, 20.0]; 2],
            vertical: false,
        };
        let slot = PlateHole {
            centre: [50.0, 50.0],
            ends: [[50.0, 40.0], [50.0, 60.0]],
            vertical: true,
        };
        let s = plate_samples(
            [0.0, 0.0, 100.0, 100.0],
            10.0,
            &[round, slot],
            5.0,
            0.0,
            4096,
        );
        assert_eq!(s.holes, vec![0..17, 17..34]);
        assert_eq!(s.points.first(), Some(&[20.0, 20.0]));
        assert_eq!(s.points.get(1), Some(&[20.0 + (5.0 - 0.05), 20.0]));
        assert_eq!(s.plate, 34..34 + 36 - 4);
        assert_eq!(s.outline.len(), 8);
        assert_eq!(s.lines.len(), 8);
        assert_eq!(s.lines.first(), Some(&([0.0, 12.5], [100.0, 12.5])));
        let sides = plate_samples([0.0, 0.0, 100.0, 100.0], 0.0, &[slot], 5.0, 20.0, 4096);
        // 20 mm of slot at 5 mm: 3 points between its ends, each side.
        assert_eq!(sides.holes, vec![0..1 + 16 + 6]);
        assert_eq!(sides.points.get(17), Some(&[50.0 + (5.0 - 0.05), 45.0]));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
