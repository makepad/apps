
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_cylinder};

    /// How far `p`, a point of the plane, is from `trace`.
    fn distance_off(trace: &Trace, p: Point3) -> f64 {
        match *trace {
            Trace::Line { through, along } => (p - through).cross(along).length(),
            Trace::Circle { centre, radius } => ((p - centre).length() - radius).abs(),
        }
    }

    /// A plain box and a plain cylinder have no wall a picked edge runs tangentially into: no
    /// edge and no pair of their edges gets a plan, and no size that is not a positive number
    /// gets one either.
    #[test]
    fn plain_parts_get_no_plan() -> Result<()> {
        let mut k = Kernel::default();
        let mut block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 30.0, 20.0, 10.0)?;
        let mut post = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 5.0, 20.0)?;
        for b in [&mut block, &mut post] {
            let all: Vec<EdgeId> = b.edges().ids().collect();
            for (i, &e0) in all.iter().enumerate() {
                assert_eq!(plan(&k, b, &[e0], 1.0)?, None);
                for &e1 in &all[i + 1..] {
                    for size in [0.5, 1.0] {
                        assert_eq!(plan(&k, b, &[e0, e1], size)?, None);
                    }
                }
            }
            for size in [0.0, -1.0, f64::NAN, f64::INFINITY] {
                assert_eq!(plan(&k, b, &all, size)?, None, "size {size}");
            }
            // no edge leaves an end of a picked edge alongside it, so the read before the copy
            // already says no
            for &e in &all {
                assert!(!may_apply(&k, b, &[e])?);
            }
            assert!(!may_apply(&k, b, &all)?);
            assert_eq!(plan(&k, b, &[], 1.0)?, None);
            // a box is the prism of its section; so is a cylinder along its axis, and neither
            // along another direction than a face's normal
            let (up, level) = (Vec3::new(0.0, 0.0, 1.0), Point3::new(0.0, 0.0, 0.0));
            let tall = if b.faces().ids().count() == 6 {
                10.0
            } else {
                20.0
            };
            assert!(stands_upright(b, up, level, tall, 1e-9)?);
            assert!(!stands_upright(b, up, level, tall / 2.0, 1e-9)?);
            let lean = Vec3::new(0.6, 0.0, 0.8);
            assert!(!stands_upright(b, lean, level, tall, 1e-9)?);
        }
        Ok(())
    }

    /// A vertex lies off its faces by the body's tolerance (3e-6 off the wall's cylinder at one
    /// end of the part of #29160). A cylinder's trace through such a point is the circle
    /// through the point itself: the stroke between two points of the trace starts on the
    /// first and ends on the second, so the walls of a local model meet in the touch point
    /// with one tangent, not in a crossing a few microns off it, which the executives refuse
    /// as a face that narrows to a point.
    #[test]
    fn a_cylinders_trace_passes_through_a_point_just_off_it() -> Result<()> {
        let mut k = Kernel::default();
        let post = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 5.0, 20.0)?;
        let up = Vec3::new(0.0, 0.0, 1.0);
        let mut side = None;
        for f in post.faces().ids() {
            if matches!(support_of(&post, f)?, Some(Support::Cylinder(..))) {
                side = Some(f);
            }
        }
        assert!(side.is_some());
        let Some(side) = side else {
            return Ok(());
        };
        for off in [-3e-6, 0.0, 3e-6] {
            let at = Point3::new(5.0 + off, 0.0, 20.0);
            let trace = Trace::of(&post, side, at, up, 1e-4)?;
            assert!(trace.is_some(), "off {off}");
            let Some(trace) = trace else {
                return Ok(());
            };
            assert!(distance_off(&trace, at) <= 1e-12, "off {off}");
            let on = trace.walk(at, up, Vec3::new(0.0, 1.0, 0.0), 2.0);
            assert!(distance_off(&trace, on) <= 1e-12, "off {off}");
            let stroke = trace.stroke(at, on, up);
            assert!(
                matches!(stroke, Some(Stroke::Arc { .. })),
                "off {off}: {stroke:?}"
            );
            let Some(Stroke::Arc {
                centre,
                axis,
                reference,
                radius,
                angle,
            }) = stroke
            else {
                return Ok(());
            };
            assert!((centre + reference * radius - at).length() <= 1e-12);
            let turned = axis.cross(reference);
            let end = centre + (reference * det::cos(angle) + turned * det::sin(angle)) * radius;
            assert!((end - on).length() <= 1e-9, "off {off}");
            assert!((angle * radius - 2.0).abs() <= 1e-9, "off {off}");
        }
        // further off than the tolerance, the face has no trace through the point
        let far = Point3::new(5.001, 0.0, 20.0);
        assert!(Trace::of(&post, side, far, up, 1e-4)?.is_none());
        Ok(())
    }

    /// Two directions are one only within [`LEAN`] in the sine of the angle between them, the
    /// bound the plan states: 0.01 rad apart (a dot product 5e-5 short of 1, which a bound of
    /// [`LEAN`] on the dot product's shortfall let through) they are not, nor are opposite
    /// ones; three-point arcs' 1e-5 rad off tangency is one direction.
    #[test]
    fn one_direction_is_within_lean_in_the_sine() {
        let a = Vec3::new(1.0, 0.0, 0.0);
        let turned = |angle: f64| Vec3::new(det::cos(angle), det::sin(angle), 0.0);
        assert!(same_way(a, a));
        assert!(same_way(a, turned(1e-5)));
        assert!(same_way(a, turned(-0.99e-4)));
        assert!(!same_way(a, turned(1.01e-4)));
        assert!(!same_way(a, turned(0.01)));
        assert!(!same_way(a, turned(-0.01)));
        assert!(!same_way(a, -a));
        assert!(!same_way(a, turned(std::f64::consts::PI - 1e-5)));
    }

    /// The width the plan names for a refusal is the distance along a direction to a wall's
    /// trace: to a line, and to a circle from outside it and from inside it; `None` where the
    /// trace is behind or missed.
    #[test]
    fn a_trace_is_met_ahead_at_its_distance() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let wall = Trace::Line {
            through: Point3::new(0.0, 2.0, 0.0),
            along: Vec3::new(1.0, 0.0, 0.0),
        };
        let p = Point3::new(5.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let close = |t: Option<f64>, want: f64| t.is_some_and(|t| (t - want).abs() <= 1e-12);
        assert!(close(wall.across(p, y, up), 2.0));
        assert!(wall.across(p, -y, up).is_none());
        assert!(wall.across(p, Vec3::new(1.0, 0.0, 0.0), up).is_none());
        let slant = Vec3::new(0.6, 0.8, 0.0);
        assert!(close(wall.across(p, slant, up), 2.5));
        let ring = Trace::Circle {
            centre: Point3::new(0.0, 10.0, 0.0),
            radius: 3.0,
        };
        assert!(close(ring.across(Point3::new(0.0, 0.0, 0.0), y, up), 7.0));
        assert!(close(ring.across(Point3::new(0.0, 9.0, 0.0), y, up), 4.0));
        assert!(ring.across(Point3::new(0.0, 0.0, 0.0), -y, up).is_none());
        assert!(ring.across(Point3::new(5.0, 0.0, 0.0), y, up).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
