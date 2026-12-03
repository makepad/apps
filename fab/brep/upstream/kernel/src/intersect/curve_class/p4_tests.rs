
    use super::*;
    use crate::curve::line::Line;

    /// #18342: on a line 2 469 134 long over [0, 1] (a loop bisector across an infinite
    /// cylinder's ±1234567 axial sentinel range), `distinct_end_type` keeps the `Start` or
    /// `End` type of a genuine end touch (1e-9 in 3D, below the face's intersection
    /// tolerance, or at the end parameter itself) and turns only a touch 3.5e-3 away in 3D
    /// into `Inside`; `Inside` passes through.
    #[test]
    fn distinct_end_type_keeps_genuine_end_touches() {
        use ExtentPointType::{End, Inside, Start};
        let k = Kernel::default();
        let curve = Curve::from(Line::from_points(
            Point3::new(0.0, 0.0, 1_234_567.0),
            Point3::new(0.0, 0.0, -1_234_567.0),
            3,
        ));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let tol = 1e-7;
        let len = 2_469_134.0;
        let ty = |param: f64, ty: ExtentPointType| {
            distinct_end_type(&k, &curve, &ivl, param, ty, tol).expect("type")
        };
        // genuine end touches: close in 3D, or exactly on the end
        assert_eq!(ty(1e-9 / len, Start), Start);
        assert_eq!(ty(1.0 - 1e-9 / len, End), End);
        assert_eq!(ty(0.0, Start), Start);
        assert_eq!(ty(1.0, End), End);
        // just below the tolerance in 3D still an end touch
        assert_eq!(ty(0.9 * tol / len, Start), Start);
        // 3D-distinct from the end: inside
        assert_eq!(ty(3.538e-3 / len, Start), Inside);
        assert_eq!(ty(1.0 - 3.538e-3 / len, End), Inside);
        // other types are never changed
        assert_eq!(ty(0.5, Inside), Inside);
    }

    /// #18647: `Both` (a touch the UV tolerance puts on both ends of the interval) keeps
    /// only the ends its point is not 3D-distinct from. On the same line, a point `d` from
    /// the start lies `len - d` from the end, so each answer follows from the distances.
    #[test]
    fn distinct_end_type_splits_both_per_end() {
        use ExtentPointType::{Both, End, Inside, Start};
        let k = Kernel::default();
        let len = 2_469_134.0;
        let curve = Curve::from(Line::from_points(
            Point3::new(0.0, 0.0, 1_234_567.0),
            Point3::new(0.0, 0.0, -1_234_567.0),
            3,
        ));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let ty = |param: f64, tol: f64| {
            distinct_end_type(&k, &curve, &ivl, param, Both, tol).expect("type")
        };
        // 3.5e-3 from the start, 2.47e6 from the end: distinct from both, inside
        assert_eq!(ty(3.538e-3 / len, 1e-7), Inside);
        // 1e-9 from the start (below the tolerance): on the start only
        assert_eq!(ty(1e-9 / len, 1e-7), Start);
        assert_eq!(ty(1.0 - 1e-9 / len, 1e-7), End);
        // a tolerance longer than the line: on both ends, still degenerate
        assert_eq!(ty(0.5, 3e6), Both);
        // on an end parameter itself: 0 from that end, 2.47e6 from the other
        assert_eq!(ty(0.0, 1e-7), Start);
        assert_eq!(ty(1.0, 1e-7), End);
        // outside the interval: unchanged
        assert_eq!(ty(-0.5, 1e-7), Both);
        assert_eq!(ty(1.5, 1e-7), Both);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
