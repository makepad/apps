
    use super::*;
    use crate::SolidError;

    #[derive(Default)]
    struct Changes {
        users: Vec<Option<usize>>,
        events: Vec<(bool, usize, usize)>,
        stop: Option<usize>,
        /// every update fails with an ordinary status
        failing: bool,
    }
    impl TopologyChangesAccess<usize> for Changes {
        type User = Option<usize>;
        fn change_users(&self, _: usize) -> Result<Vec<Self::User>> {
            Ok(self.users.clone())
        }
        fn change_face(&self, user: Self::User) -> Result<Option<usize>> {
            Ok(user)
        }
        fn change_geometries(&self, solver: usize) -> Result<Vec<usize>> {
            Ok(vec![solver * 10, solver * 10 + 1])
        }
        fn change_geometry(&mut self, _: &Kernel, g: usize, _: usize, face: usize) -> Result<()> {
            self.events.push((false, g, face));
            if self.stop == Some(g) {
                return Err(SolidError::unported(
                    "actual update dependency",
                    "blend.fillet_geom_p5",
                ));
            }
            if self.failing {
                return Err(SolidError::sm_err("ordinary failed update"));
            }
            Ok(())
        }
        fn change_corner(&mut self, _: &Kernel, c: usize, _: usize, face: usize) -> Result<()> {
            self.events.push((true, c, face));
            Ok(())
        }
    }
    #[test]
    fn ordered_updates_visit_every_geometry_then_the_corners() {
        let mut changes = Changes {
            users: vec![Some(8), None, Some(3), Some(9)],
            ..Changes::default()
        };
        update_topology_changes(&Kernel::default(), &[2, 1], &[7, 6], &mut changes, 0, 3).unwrap();
        assert_eq!(
            changes.events,
            vec![
                (false, 20, 8),
                (false, 20, 9),
                (false, 21, 8),
                (false, 21, 9),
                (false, 10, 8),
                (false, 10, 9),
                (false, 11, 8),
                (false, 11, 9),
                (true, 7, 8),
                (true, 7, 9),
                (true, 6, 8),
                (true, 6, 9)
            ]
        );
    }
    /// Fork 873c7c9 (`UpdateTopologyChanges`: `SER( pFilGeom->UpdateSplitFace(..) )`):
    /// the first failed geometry update is returned, before the other geometries and
    /// the corners (WR-661; upstream runs every update).
    #[test]
    fn returns_the_first_failed_split_face_update() {
        let k = Kernel::default();
        let mut changes = Changes {
            users: vec![Some(3), Some(8)],
            failing: true,
            ..Changes::default()
        };
        let e = update_topology_changes(&k, &[2, 1], &[7], &mut changes, 0, 3).unwrap_err();
        assert_eq!(e, SolidError::sm_err("ordinary failed update"));
        assert_eq!(changes.events, vec![(false, 20, 8)]);
    }
    #[test]
    fn genuine_missing_update_retains_prefix_and_stops_before_corners() {
        let mut changes = Changes {
            users: vec![Some(3), Some(8)],
            stop: Some(21),
            ..Changes::default()
        };
        assert!(
            update_topology_changes(&Kernel::default(), &[2, 1], &[7], &mut changes, 0, 3).is_err()
        );
        assert_eq!(changes.events, vec![(false, 20, 8), (false, 21, 8)]);
    }
    #[test]
    fn single_user_returns_before_any_object_projection() {
        struct Single;
        impl TopologyChangesAccess<usize> for Single {
            type User = usize;
            fn change_users(&self, _: usize) -> Result<Vec<usize>> {
                Ok(vec![0])
            }
            fn change_face(&self, _: usize) -> Result<Option<usize>> {
                panic!("native returns before cast")
            }
            fn change_geometries(&self, _: usize) -> Result<Vec<usize>> {
                panic!("native returns before solvers")
            }
            fn change_geometry(&mut self, _: &Kernel, _: usize, _: usize, _: usize) -> Result<()> {
                panic!("no update")
            }
            fn change_corner(&mut self, _: &Kernel, _: usize, _: usize, _: usize) -> Result<()> {
                panic!("no update")
            }
        }
        update_topology_changes(&Kernel::default(), &[1], &[2], &mut Single, 0, 3).unwrap();
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
