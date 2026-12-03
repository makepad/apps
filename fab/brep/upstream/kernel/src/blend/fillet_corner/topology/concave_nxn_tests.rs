
    use super::*;
    use crate::blend::fillet_geom::p1::FilletBrep;
    use crate::blend::fillet_solver::p1::FilletSolver;
    use crate::kernel::Kernel;
    use crate::topology::Brep;

    fn run(kind: FilletCornerKind, set_back: f64) -> Result<()> {
        let k = Kernel::default();
        let mut target = Brep::new();
        let mut pseudo = FilletBrep::new();
        let solver = FilletSolver::new(1e-5, 1e-3, 0.01);
        let mut corner = FilletCorner::new(kind, None, None, None, 1e-3, 0.1);
        corner.set_back_dist = set_back;
        corner.make_concave_nxn_corner_topology(NxNTopologyEnv {
            k: &k,
            target: &mut target,
            pseudo: &mut pseudo,
            corner: FilletCornerId(0),
            solvers: vec![&solver; 3],
        })
    }

    #[test]
    fn concave_nxn_topology_rejects_other_kinds_setbacks_and_missing_input() {
        for (kind, set_back) in [
            (FilletCornerKind::ConvexNByN, 0.0),
            (FilletCornerKind::ConcaveNByN, 1.0),
            (FilletCornerKind::ConcaveNByN, 0.0),
        ] {
            assert!(matches!(
                run(kind, set_back),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
