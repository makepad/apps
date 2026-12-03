
    use super::*;
    use crate::math::Point3;
    use crate::primitive::api_curves;

    fn segment(a: [f64; 3], b: [f64; 3]) -> Curve {
        let [ax, ay, az] = a;
        let [bx, by, bz] = b;
        Curve::from(
            api_curves::create_line_segment(Point3::new(ax, ay, az), Point3::new(bx, by, bz))
                .expect("segment"),
        )
    }

    /// An open profile wire asks for no caps (upstream always asks, and
    /// its cap fails); a closed one still does, and the open profile sweeps to a sheet.
    #[test]
    fn issue_837_open_profile_sweeps_without_caps() {
        let open = [
            segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            segment([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
        ];
        let closed = [
            segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            segment([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
            segment([1.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        let mut k = Kernel::default();
        assert!(!profile_closes(&k, &open, 1e-6).unwrap());
        assert!(profile_closes(&k, &closed, 1e-6).unwrap());

        let path = segment([0.0, 0.0, 0.0], [0.0, 0.0, 5.0]);
        let sheet = crate::sweep::api_brep::create_sweep_along_planar_path(
            &mut k,
            &[&open[0], &open[1]],
            &[&path],
            false,
            3,
        )
        .unwrap();
        assert_eq!(sheet.face_list().len(), 2);
        assert!(!crate::topology::brep::p2::is_manifold_solid(&sheet).unwrap());
    }

    /// Goldens `primitive.primitive_creation_p2` `gen0003`-style elbows (WR-780): a
    /// circle of radius `0.1 s` swept along two perpendicular legs of length `s`, capped,
    /// with tolerance `1e-5 s`. The mitre's reference points must lie farther than the
    /// tolerance from the cutting line. At a fixed 0.1 they did not (0.1 is the tolerance
    /// at `s = 1e4`), so the trims failed and the sweep was refused (main, ignoring the
    /// trims, returned an invalid body of zero volume). Each leg's tube is cut by the
    /// bisector plane through the corner, so the elbow's volume is the tube's along the
    /// centre line: `pi r^2 * 2 s`. Four faces: the two walls and the two caps, one
    /// manifold solid. Level 2 is not asserted: the sweep's tolerance `1e-5 s` is far above
    /// the zone tolerance the new pieces get (`PrimitiveCreationAccess::new_brep` makes
    /// them at the default), and checks #59 and #82 report edge and vertex offsets of
    /// the sweep's tolerance (0.1 at s = 1e4) as too wide for that B-rep tolerance: a
    /// mismatch of the inputs, not of the elbow's geometry.
    #[test]
    fn a_mitred_elbow_builds_at_any_size() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        use crate::primitive::primitive_creation::model::PrimitiveModel;

        for s in [1e4, 1e5, 1e6] {
            let r = 0.1 * s;
            let mut k = Kernel::default();
            let profile = Curve::from(
                api_curves::create_arc(Point3::new(0.0, 0.0, 0.0), r, 0.0, 360.0).unwrap(),
            );
            let paths = [
                segment([0.0, 0.0, 0.0], [s, 0.0, 0.0]),
                segment([s, 0.0, 0.0], [s, s, 0.0]),
            ];
            let (_, mut elbow) = PrimitiveModel::build_new(&mut k, |_, model| {
                let id = PrimitiveCreation::create_sweep_along_planar_path(
                    model,
                    PrimitiveModel::MAIN,
                    std::slice::from_ref(&profile),
                    &paths,
                    1e-5 * s,
                    true,
                    true,
                    true,
                )?;
                model.take_brep(id)
            })
            .unwrap_or_else(|e| panic!("s {s}: {e}"));
            elbow.refresh_cached_topology();
            assert_eq!(elbow.face_list().len(), 4, "s {s}");
            assert!(
                crate::topology::brep::p2::is_manifold_solid(&elbow).unwrap(),
                "s {s}"
            );
            let store = AttributeStore::default();
            let key_of = |_| ObjectKey(0);
            let attributes = PropertyAttributes {
                store: &store,
                key_of: &key_of,
            };
            let volume = brep_volume(&k, &mut elbow, 1e-8, &attributes).unwrap();
            let want = std::f64::consts::PI * r * r * 2.0 * s;
            // 1e-8 relative: the integrator's requested accuracy (a step-control
            // target, not a guaranteed bound; the bisector trims are built within the
            // sweep tolerance). MEASURED: 4.5e-11 at all three sizes.
            assert!(
                (volume - want).abs() <= 1e-8 * want,
                "s {s}: volume {volume}, want {want}"
            );
        }
    }

    /// Where the reach cap sets the mitre step (WR-780), a profile too small for the
    /// tolerance is refused, not built. A circle of radius `r` along two perpendicular
    /// legs with `tol = 1e-3`: the profile's `max_dimension` is `r`, so the step is
    /// `sqrt(2) r` and each reference point lies `sqrt(2) r * sin(45 deg) = r` from the
    /// cutting line. At `r = 0.6 tol` that is inside the tolerance and the side test
    /// refuses the sweep; at `r = 5 tol` (still capped, `sqrt(2) r` is below `100 tol`)
    /// the elbow builds: two walls and two caps.
    #[test]
    fn a_profile_below_the_tolerance_is_refused_at_a_mitre() {
        use crate::primitive::primitive_creation::model::PrimitiveModel;

        let tol = 1e-3;
        let sweep = |r: f64| {
            let mut k = Kernel::default();
            let profile = Curve::from(
                api_curves::create_arc(Point3::new(0.0, 0.0, 0.0), r, 0.0, 360.0).unwrap(),
            );
            let paths = [
                segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                segment([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
            ];
            PrimitiveModel::build_new(&mut k, |_, model| {
                let id = PrimitiveCreation::create_sweep_along_planar_path(
                    model,
                    PrimitiveModel::MAIN,
                    std::slice::from_ref(&profile),
                    &paths,
                    tol,
                    true,
                    true,
                    true,
                )?;
                model.take_brep(id)
            })
            .map(|(_, b)| b)
        };

        let e = sweep(0.6 * tol).unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&crate::error::topology::TopologyFailure::SideUndecided {
                why: crate::error::topology::SideOpen::OnCurve
            }),
            "{e}"
        );

        let mut elbow = sweep(5.0 * tol).unwrap();
        elbow.refresh_cached_topology();
        assert_eq!(elbow.face_list().len(), 4);
        assert!(crate::topology::brep::p2::is_manifold_solid(&elbow).unwrap());
    }

    /// A path that turns straight back at its corner is refused by name (WR-793), as a
    /// configuration the mitre does not take, keeping `SM_ERR`.
    #[test]
    fn a_path_that_turns_back_is_refused_by_name() {
        use crate::primitive::primitive_creation::model::PrimitiveModel;

        let mut k = Kernel::default();
        let profile = Curve::from(
            api_curves::create_arc(Point3::new(0.0, 0.0, 0.0), 0.1, 0.0, 360.0).unwrap(),
        );
        let paths = [
            segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            segment([1.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        let e = PrimitiveModel::build_new(&mut k, |_, model| {
            let id = PrimitiveCreation::create_sweep_along_planar_path(
                model,
                PrimitiveModel::MAIN,
                std::slice::from_ref(&profile),
                &paths,
                1e-5,
                true,
                true,
                true,
            )?;
            model.take_brep(id)
        })
        .map(|(_, b)| b)
        .unwrap_err();
        assert_eq!(
            e.primitive_failure(),
            Some(&PrimitiveFailure::PathTurnsBack),
            "{e}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
