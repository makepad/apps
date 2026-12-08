
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::math::Point2;
    use crate::surface::plane::Plane;
    use crate::surface::surface::Surface;
    use crate::topology::brep::p3::new_brep;
    use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
    use crate::topology::brep_cache::{arena_identity, CacheObject};

    /// The six faces of the cube -5..5, each a separate face with edges and vertices of
    /// its own (nothing stitched), as `tests/cut_stitch_under_kernel_callbacks.rs` builds.
    fn loose_cube(k: &mut Kernel) -> Brep {
        let mut b = new_brep(k, tol::USE_DEFAULT, tol::USE_DEFAULT).unwrap();
        let h = 5.0;
        for a in [Vec3::X, Vec3::Y, Vec3::Z] {
            for s in [1.0, -1.0] {
                let n = a * s;
                let surface = Surface::from(Plane::from_normal(n * h, n));
                let mut state = ArenaNotifyState::new(&b);
                let mut env = state.env(None);
                let mut marks = Marks::default();
                let this_face = |face| arena_identity(CacheObject::Face(face));
                let mut fenv = FaceBuildEnv {
                    env: &mut env,
                    marks: &mut marks,
                    this_face: &this_face,
                };
                let domain = Extent2d::from_points(Point2::new(-h, -h), Point2::new(h, h));
                create_face_from_surface(k, &mut b, Some(surface), &domain, &mut fenv).unwrap();
            }
        }
        b
    }

    /// A failed closing stitch is the cut's failure (review of #16956): the port's
    /// `StitchAndOrient` returns at a failed first pass, before its second pass and the
    /// orientation, so a cut that dropped the status (as upstream does) handed back an
    /// unstitched, unoriented body as success. The flags the cut sets are restored.
    #[test]
    fn a_failed_stitch_fails_the_cut() {
        let mut k = Kernel::default();
        let mut b = loose_cube(&mut k);
        let editing = b.editing_enabled();
        let mut state = ArenaNotifyState::new(&b);
        let mut env = state.env(None);
        let curve_ref =
            |e: EdgeId, _type_code: i64| crate::topology::loopuse::notify_ref(EntityRef::Edge(e));
        let mut cutter = PlaneCutter::new(Point3::new(0.0, 0.0, 1.0), Vec3::Z);
        let tolerance = b.tolerance();
        let mut stitched = false;
        let r = do_cut_with(
            &mut k,
            &mut b,
            &mut env,
            &curve_ref,
            &mut cutter,
            tolerance,
            true,
            None,
            |_, _, _, _| {
                stitched = true;
                Err(SolidError::sm_err("test::stitch"))
            },
        );
        assert!(stitched, "the cut reached its stitch");
        assert!(
            matches!(&r, Err(e) if e.to_string().contains("test::stitch")),
            "{r:?}"
        );
        assert!(!k.context.doing_boolean());
        assert_eq!(b.editing_enabled(), editing);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
