
    use super::Error;

    #[test]
    fn a_wall_with_no_room_reads_its_sizes() {
        let e = |deepest, unproved| Error::WallLeavesNoRoom {
            wall: 12.5 - 4e-5,
            needs: 12.5 + 1e-5,
            deepest,
            unproved,
        };
        let head = "the room test could not certify a cavity: a wall of 12.49996 needs a point more than 12.50001 in from the faces it is offset from";
        assert_eq!(
            e(Some(12.5), false).to_string(),
            format!("{head}; the deepest point the search found is 12.5 in")
        );
        assert_eq!(
            e(Some(12.50002), true).to_string(),
            format!("{head}; a point 12.50002 in was found, but its distance was not proved")
        );
        assert_eq!(
            e(None, false).to_string(),
            format!("{head}; the search reached no point inside")
        );
        assert_eq!(e(None, false).name(), Error::NoRoom.name());
        assert_eq!(
            Error::WallLeavesNoRoom {
                wall: 2500.0,
                needs: 2500.00005,
                deepest: Some(0.0),
                unproved: false
            }
            .to_string(),
            "the room test could not certify a cavity: a wall of 2500 needs a point more than 2500.00005 in from the faces it is offset from; the deepest point the search found is 0 in"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
