
    use super::{ray_crossings, ray_surface, Hom};
    use crate::eval::{Frame, Surface};
    use crate::math::{Vec2, Vec3};

    /// A ball patch lies on its sphere, so a ray meets it where it meets the sphere: from
    /// (−5, 2, 3) along x, the sphere of radius 2 about (1, 2, 3) is met 6 ∓ 2 along, at 4 and 8
    /// (s² − 12 s + 32 = 0). A torus is not met exactly yet: no answer, rather than none met.
    #[test]
    fn a_ray_meets_a_ball_patch_on_its_sphere_and_refuses_a_torus() {
        let ball = Surface::BallPatch {
            center: [1., 2., 3.],
            radius: 2.,
        };
        let mut met = ray_surface(&ball, Vec3::new(-5., 2., 3.), Vec3::X).unwrap_or_default();
        met.sort_by(f64::total_cmp);
        assert_eq!(met, vec![4., 8.]);
        let frame = Frame {
            origin: [0.; 3],
            x_axis: [1., 0., 0.],
            y_axis: [0., 1., 0.],
        };
        let torus = Surface::Torus {
            frame,
            major_radius: 5.,
            minor_radius: 1.,
            tube_start: 0.,
        };
        assert_eq!(ray_surface(&torus, Vec3::new(-10., 0., 0.), Vec3::X), None);
    }

    /// A trim piece of a degree no profile segment holds (a line elevated to degree 14, as a fold's
    /// pcurves come) is read on the piece itself: the line from (0, 0) to (2, 2) crosses y = 1 at
    /// x = 1, so the ray along +x from (0.5, 1) crosses it once and the one from (1.5, 1) not at all;
    /// from (1, 1), on the piece, the halvings never settle. The same line with weights 1, 2, 1 ... (a
    /// rational piece) is the same line, read the same way.
    #[test]
    fn a_trim_piece_past_degree_nine_is_read_on_itself() {
        let line = |w: &dyn Fn(usize) -> f64| -> Vec<Hom> {
            (0..=14)
                .map(|i| {
                    let (s, w) = (i as f64 / 14.0, w(i));
                    [2.0 * s * w, 2.0 * s * w, 0.0, w]
                })
                .collect()
        };
        for ctrl in [
            line(&|_| 1.0),
            line(&|i| if i % 2 == 0 { 1.0 } else { 2.0 }),
        ] {
            assert_eq!(ray_crossings(&ctrl, Vec2::new(0.5, 1.0)), Some(1));
            assert_eq!(ray_crossings(&ctrl, Vec2::new(1.5, 1.0)), Some(0));
            assert_eq!(ray_crossings(&ctrl, Vec2::new(0.5, 3.0)), Some(0));
            assert_eq!(ray_crossings(&ctrl, Vec2::new(1.0, 1.0)), None);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
