
    use super::*;

    fn fit(from: &[Vec3], to: &[Vec3]) -> Option<Fit> {
        between(from.iter().copied().zip(to.iter().copied()))
    }

    #[test]
    fn a_rounding_positive_determinant_does_not_make_a_collapsing_map_regular() {
        let source = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        let x = Vec3::new(100000003.0, 100000004.0, 100000006.0) / 4096.0;
        let y = Vec3::new(100000000.0, 100000001.0, 100000002.0) / 4096.0;
        assert!(fit(&source, &[Vec3::ZERO, x, y, x + y]).is_none());
    }

    #[test]
    fn rigid_and_affine_fits_keep_the_supplied_correspondence() {
        let from = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec3::new(2.0, 3.0, 4.0),
        ];
        let turn = Transform::rotation(Vec3::new(4.0, -3.0, 1.0), Vec3::X + Vec3::Z, 0.7).unwrap();
        let to = from.map(|p| turn.transform_point(p));
        let Some(Fit::Rigid(rigid)) = fit(&from, &to) else {
            panic!("expected a rigid fit")
        };
        assert!(from
            .iter()
            .zip(to)
            .all(|(&p, q)| rigid.transform_point(p).distance(q) < 1e-12));

        let stretch = Transform::from_axes(
            Vec3::new(2.0, 0.1, 0.0),
            Vec3::Y * 3.0,
            Vec3::Z * 4.0,
            Vec3::X,
        );
        let mut to = from.map(|p| stretch.transform_point(p));
        let Some(Fit::Affine(affine)) = fit(&from, &to) else {
            panic!("expected an affine fit")
        };
        assert!(from
            .iter()
            .zip(to)
            .all(|(&p, q)| affine.transform_point(p).distance(q) < 1e-12));
        to[4].x += 0.01;
        assert!(fit(&from, &to).is_none());
        assert!(fit(&from, &from.map(|p| Vec3::new(-p.x, p.y, p.z))).is_none());
    }

    #[test]
    fn a_planar_fit_extends_to_a_proper_normal_and_rejects_a_collapsed_plane() {
        let from = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X + Vec3::Y];
        let to = from.map(|p| Vec3::new(p.x * 2.0, 3.0, -p.y * 8.0));
        let Some(Fit::Affine(map)) = fit(&from, &to) else {
            panic!("expected a planar affine fit")
        };
        assert!(map.transform_vector(Vec3::Z).distance(Vec3::Y * 4.0) < 1e-12);
        assert!(from
            .iter()
            .zip(to)
            .all(|(&p, q)| map.transform_point(p).distance(q) < 1e-12));
        assert!(fit(&from, &from.map(|p| Vec3::new(p.x, 0.0, 0.0))).is_none());
        assert!(fit(&from, &[Vec3::new(f64::NAN, 0.0, 0.0); 4]).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
