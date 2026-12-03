
    use super::*;

    #[test]
    fn hostile_trim_axes_and_grid_directions_are_checked() {
        let controls = vec![[I::point(1.0); 4]; 4];
        assert!(matches!(
            trim_parity(&controls, [I::UNIT; 2], [0.; 2], usize::MAX, 0, &mut 1000),
            Err(SplineError::InvalidSpline)
        ));
        let mut grid = Grid::new([2, 2], controls).unwrap();
        let mut axis = Axis::new(&[0., 0., 1., 1.], 2, &mut 1000).unwrap();
        assert!(matches!(
            axis.spans(&mut grid, usize::MAX, [0., 1.], &mut 1000),
            Err(SplineError::InvalidSpline)
        ));
        assert!(matches!(
            grid.copy_span([usize::MAX, 0], [1, 1], &mut [[I::ZERO; 4]]),
            Err(SplineError::InvalidSpline)
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
