
    use super::*;
    use crate::primitive::api_primitives::create_box;

    /// The wedge of `b`'s edge from (0, 0, 10) to (18, 0, 10), and its top face (z = 10) with
    /// the direction into it.
    fn top_front(k: &Kernel, b: &mut Brep) -> Result<(StraightWedge, FaceId, Vec3)> {
        let near = |p: Point3, q: Point3| (p - q).length() < 1e-9;
        let (a, z) = (Point3::new(0.0, 0.0, 10.0), Point3::new(18.0, 0.0, 10.0));
        let mut found = None;
        for e in b.edges().ids().collect::<Vec<_>>() {
            let (Some(s), Some(t)) = (edge::start_vertex(b, e)?, edge::end_vertex(b, e)?) else {
                continue;
            };
            let (p, q) = (vertex::point(b, s)?, vertex::point(b, t)?);
            if (near(p, a) && near(q, z)) || (near(p, z) && near(q, a)) {
                found = Some(e);
            }
        }
        let e = found.ok_or_else(|| SolidError::invalid_input("test", "no top front edge"))?;
        let w = straight_wedge(k, b, e, 1e-9)?
            .ok_or_else(|| SolidError::invalid_input("test", "no wedge"))?;
        let i = usize::from(w.normals[0].z < 0.5);
        Ok((w, w.faces[i], w.into[i]))
    }

    /// The contact line 1 mm in from an 18 mm box's top front edge, from x = 1 to x = 17, is
    /// held by the top face whole; with a 0.2 mm pocket across it at x 8.4 to 8.6, between the
    /// whole millimetres the line was once tried at, it is not. A band as wide as the face (its
    /// contact line on the face's far edge, 10 mm in) still fits, as on the face; one 0.1 mm
    /// wider does not.
    #[test]
    fn an_opening_across_the_contact_line_between_whole_millimetres_is_found() -> Result<()> {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 18.0, 10.0, 10.0)?;
        let (w, face, into) = top_front(&k, &mut b)?;
        assert!(holds_contact_line(
            &k,
            &mut b,
            &w,
            face,
            into,
            [1.0, 17.0],
            1.0,
            1e-9
        )?);
        let line = |b: &mut Brep, reach: f64| {
            holds_contact_line(&k, b, &w, face, into, [1.0, 17.0], reach, 1e-9)
        };
        assert!(line(&mut b, 10.0)?);
        assert!(!line(&mut b, 10.1)?);

        let pocket = create_box(&mut k, Point3::new(8.4, 0.5, 9.0), 0.2, 1.0, 2.0)?;
        let mut cut = crate::boolean::api_brep::boolean(
            &mut k,
            b,
            pocket,
            crate::geom::a_object::BooleanOperation::Difference,
        )?
        .result;
        let (w, face, into) = top_front(&k, &mut cut)?;
        // the top face still holds the line at every whole millimetre: only the whole line
        // meets the pocket
        for x in 1..=17 {
            let p = Point3::new(f64::from(x), 1.0, 10.0);
            assert!(point_on_face(&k, &mut cut, face, p, 1e-9)?.is_some(), "{x}");
        }
        assert!(!holds_contact_line(
            &k,
            &mut cut,
            &w,
            face,
            into,
            [1.0, 17.0],
            1.0,
            1e-9
        )?);
        Ok(())
    }

    /// A slab through `origin` along the normal `x × y`, between levels -10 and 0.
    fn slab(origin: Point3, x: Vec3, y: Vec3) -> BackingSlab {
        BackingSlab {
            origin,
            x,
            y,
            rect: [[-50.0, -50.0], [50.0, -50.0], [50.0, 50.0], [-50.0, 50.0]],
            levels: [-10.0, 0.0],
            shift: x.cross(y) * 10.0,
        }
    }

    #[test]
    fn a_box_is_a_prism_along_its_edges_and_not_askew() -> Result<()> {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0)?;
        // along z: four walls straight, the top and bottom at the slab's two levels
        let along_z = slab(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        assert!(slab_is_prism(&k, &b, &along_z)?);
        // tilted between x and z: the walls stray across it, the caps are not square to it
        let h = 0.5_f64.sqrt();
        let askew = slab(
            Point3::new(10.0, 0.0, 10.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-h, 0.0, h),
        );
        assert!(!slab_is_prism(&k, &b, &askew)?);
        // along z, but levels that miss the box's top and bottom: not this slab's prism
        let shifted = slab(
            Point3::new(0.0, 0.0, 12.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        assert!(!slab_is_prism(&k, &b, &shifted)?);
        Ok(())
    }

    /// A box turned about x so that its top edge leans `lean` across z.
    fn leaning_box(k: &mut Kernel, lean: f64) -> Result<Brep> {
        use crate::topology::proto_topology::p1::api_transform::{api_rotate, TransformObject};
        let mut b = create_box(k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0)?;
        let degrees = det::asin(lean / 10.0).to_degrees();
        let (o, x) = (Point3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        api_rotate(k, Some(TransformObject::Brep(&mut b)), o, x, degrees)?;
        Ok(b)
    }

    #[test]
    fn a_leaning_box_is_a_prism_only_within_its_own_tolerance() -> Result<()> {
        let mut k = Kernel::default();
        let along_z = slab(
            Point3::new(0.0, 0.0, 10.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let upright = leaning_box(&mut k, 0.0)?;
        let zone = brep_zone_tol_3d(&k, &upright, SmallTopoType::default());
        assert!(zone > 0.0 && zone < 1e-3, "{zone}");
        // leaning a thousandth of its tolerance: its walls moved along z still meet within it
        let slight = leaning_box(&mut k, zone * 1e-3)?;
        assert!(slab_is_prism(&k, &slight, &along_z)?);
        // leaning fifty times its tolerance: its walls moved past the face by the slab's
        // depth would open a gap wider than the tolerance the part keeps
        let leaning = leaning_box(&mut k, zone * 50.0)?;
        assert!(!slab_is_prism(&k, &leaning, &along_z)?);
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
