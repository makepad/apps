
    use std::sync::{Arc, Mutex, PoisonError};

    use super::*;
    use crate::session::{self, set_failure_hook, Failure};
    use crate::{make_box, make_cylinder, CheckLevel};
    use solidcore_record::brep::Brep as Record;

    fn all_fixes() {
        session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
    }

    #[test]
    fn trim_and_union_reports_a_tool_consumed_by_successive_cuts() {
        // A bit for each region. Only the second tool disappears, on the second cut.
        let result = trim_and_union(
            vec![0b111u8, 0b110],
            &[0b010u8, 0b100],
            |tool, support| {
                let rest = *tool & !*support;
                Ok((rest != 0).then_some(rest))
            },
            |index, support| (index, *support),
            |_| panic!("a lost tool must be reported before the union"),
        );
        assert_eq!(result, Err((1, 0b100)));
    }

    #[test]
    fn crossing_reports_the_second_operands_original_face_slots() {
        use solidcore::math::Point3;
        use solidcore::topology::FaceId;

        let [first_copy, second_copy, first_source, second_source] =
            [0, 1, 727, 350].map(FaceId::from_index);
        let at = Point3::new(1.0, 2.0, 3.0);
        let mut source = CopyBrepMap::new();
        source.set_at(EntityRef::Face(first_copy), EntityRef::Face(first_source));
        source.set_at(EntityRef::Face(second_copy), EntityRef::Face(second_source));
        let refusal = SolidError::boolean(
            "boolean::api_brep::boolean",
            BooleanFailure::OperandSelfIntersects {
                face_a: first_copy,
                face_b: second_copy,
                in_other: true,
                at,
            },
        );
        let mapped = crossing_in_source_faces(refusal, &CopyBrepMap::new(), &source);
        assert_eq!(
            mapped.boolean_failure(),
            Some(&BooleanFailure::OperandSelfIntersects {
                face_a: second_source,
                face_b: first_source,
                in_other: true,
                at,
            })
        );
    }

    #[test]
    fn sheets_with_no_face_give_no_result() {
        all_fixes();
        let a = Body::new(Brep::new());
        let b = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        assert!(boolean2d(a, b, BooleanOp::Union).unwrap().is_none());
    }

    /// Two disjoint boxes intersect to no result (`Ok(None)`), not an error, with the tolerance
    /// update in place: the empty result has no vertex, so there is no gap to close, and the
    /// empty contract holds through the new call.
    #[test]
    fn disjoint_boxes_intersect_to_no_result_with_the_update_in_place() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let b = make_box([3.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        assert!(boolean(a, b, BooleanOp::Intersect).unwrap().is_none());
    }

    /// Disjoint solids unioned through `union_all` with the tolerance update in place: the body
    /// holds both boxes, its volume is the closed form, and its proof stands.
    #[test]
    fn disjoint_boxes_union_all_measures_the_closed_form_with_the_update_in_place() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let b = make_box([3.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
        let u = union_all(vec![a, b]).unwrap();
        let v = u.volume(1e-8).unwrap();
        assert!((v - 2.0).abs() < 2.0 * 1e-9, "{v}");
    }

    /// Overlapping boxes unioned through `union_all` with the tolerance update in place: the
    /// shared region is not double-counted, so the update did not bend the geometry.
    #[test]
    fn overlapping_boxes_union_all_measures_the_closed_form_with_the_update_in_place() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [2.0, 1.0, 1.0]).unwrap();
        let b = make_box([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]).unwrap();
        let u = union_all(vec![a, b]).unwrap();
        let v = u.volume(1e-8).unwrap();
        assert!((v - 3.0).abs() < 3.0 * 1e-9, "{v}");
    }

    /// Five overlapping boxes through `union_all`: three pairing levels, one operand carried
    /// across a level unpaired. Each pairwise result gets the tolerance update as it is made,
    /// as smlib's boolean does, so the next level unions repaired operands; the staircase keeps
    /// its closed-form volume (five unit boxes, each overlapping the next by half).
    #[test]
    fn a_five_box_chain_union_all_measures_the_closed_form_with_the_update_per_pair() {
        all_fixes();
        let boxes = (0..5)
            .map(|i| make_box([f64::from(i) * 0.5, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap())
            .collect();
        let u = union_all(boxes).unwrap();
        let v = u.volume(1e-8).unwrap();
        assert!((v - 3.0).abs() < 3.0 * 1e-9, "{v}");
    }

    /// One body through `union_all` makes no boolean, so the tolerance update does not touch it:
    /// its volume comes back as it went in.
    #[test]
    fn a_single_body_union_all_is_not_repaired() {
        all_fixes();
        let a = make_box([0.0, 0.0, 0.0], [2.0, 1.0, 1.0]).unwrap();
        let u = union_all(vec![a]).unwrap();
        let v = u.volume(1e-8).unwrap();
        assert!((v - 2.0).abs() < 2.0 * 1e-9, "{v}");
    }

    /// Many overlapping boxes through parallel level-by-level `union_all_with(Contract::Proved)`
    /// produce the exact closed-form volume and counts deterministically for even and odd counts.
    #[test]
    fn parallel_union_all_is_exact_and_deterministic() {
        all_fixes();
        for n in [16_u32, 17_u32] {
            let make = || {
                (0..n)
                    .map(|i| make_box([f64::from(i) * 0.5, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap())
                    .collect::<Vec<_>>()
            };
            let u1 = union_all_with(make(), Contract::Proved).unwrap();
            let u2 = union_all_with(make(), Contract::Proved).unwrap();
            let want = 1.0 + f64::from(n - 1) * 0.5;
            let v1 = u1.volume(1e-8).unwrap();
            let v2 = u2.volume(1e-8).unwrap();
            assert!((v1 - want).abs() < 1e-7, "n={n}: {v1} vs {want}");
            assert_eq!(u1.counts().unwrap(), u2.counts().unwrap());
            assert!((v1 - v2).abs() < 1e-12, "n={n}: {v1} vs {v2}");
        }
    }

    /// Parallel `union_all` stops cleanly and returns `Error::Cancelled` when cancelled.
    #[test]
    fn parallel_union_all_respects_cancellation() {
        all_fixes();
        let boxes: Vec<Body> = (0..12_u32)
            .map(|i| make_box([f64::from(i) * 0.5, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap())
            .collect();
        let token = solidcore::kernel::CancelToken::new();
        token.cancel();
        let res = crate::cancel::within(&token, || union_all(boxes));
        assert!(matches!(res, Err(Error::Cancelled)), "{res:?}");
    }

    /// `bodies` united as `union_all` pairs them, each pair by [`boolean`] (a boolean every
    /// time, as before solids apart were put side by side): level by level, an odd one carried.
    fn paired_unions(mut level: Vec<Body>) -> Body {
        while level.len() > 1 {
            let mut next = Vec::new();
            let mut it = level.into_iter();
            while let Some(a) = it.next() {
                next.push(match it.next() {
                    Some(b) => boolean(a, b, BooleanOp::Union).unwrap().unwrap(),
                    None => a,
                });
            }
            level = next;
        }
        level.pop().unwrap()
    }

    /// `union_all` of `bodies()` runs `booleans` booleans and makes `apart` unions side by side,
    /// and gives what the pairwise booleans give: the same volume (within the integration's
    /// accuracy), faces, edges and vertices, pieces, and a body the full check passes. Returns
    /// its volume.
    fn same_as_paired_unions(bodies: impl Fn() -> Vec<Body>, booleans: u64, apart: u64) -> f64 {
        use solidcore::kernel::WorkCounters;
        let (operands, again) = (bodies(), bodies());
        let (u, ran) = session::counted(WorkCounters::booleans, || union_all(operands).unwrap());
        let (_, beside) =
            session::counted(WorkCounters::apart_unions, || union_all(again).unwrap());
        assert_eq!(
            (ran, beside),
            (booleans, apart),
            "booleans, unions side by side"
        );
        let want = paired_unions(bodies());
        let (v, w) = (u.volume(1e-10).unwrap(), want.volume(1e-10).unwrap());
        assert!((v - w).abs() <= 1e-9 * w, "volume {v}, pairwise {w}");
        assert_eq!(
            u.counts().unwrap(),
            want.counts().unwrap(),
            "faces, edges, vertices"
        );
        assert_eq!(
            u.solid_count().unwrap(),
            want.solid_count().unwrap(),
            "pieces"
        );
        assert_eq!(u.check(CheckLevel::All).unwrap().failures, 0);
        assert_eq!(want.check(CheckLevel::All).unwrap().failures, 0);
        v
    }

    fn cube(at: [f64; 3]) -> Body {
        make_box(at, [1.0, 1.0, 1.0]).unwrap()
    }

    /// #36862: two unit cubes, the second moved by half along x. The middle of the first's end face
    /// lies in the second, that of its start face clear of it. Each right answer passes at both, one
    /// that lost its part is shown wrong, and a point on neither boundary shows nothing.
    #[test]
    fn a_point_on_one_boundary_shows_a_result_that_lost_its_part() {
        all_fixes();
        let (a, b) = (cube([0.0; 3]), cube([0.5, 0.0, 0.0]));
        let (inside, clear) = ([1.0, 0.5, 0.5], [0.0, 0.5, 0.5]);
        let refuted = |op, result: Option<&Body>, points: &[[f64; 3]]| {
            refuting_point(&a, &b, op, result, points).unwrap()
        };
        for op in [BooleanOp::Union, BooleanOp::Subtract, BooleanOp::Intersect] {
            let right = boolean(a.copy().unwrap(), b.copy().unwrap(), op).unwrap();
            assert_eq!(refuted(op, right.as_ref(), &[inside, clear]), None);
        }
        // the first cube uncut; an overlap and a union that are empty; the first cube for a union
        assert_eq!(
            refuted(BooleanOp::Subtract, Some(&a), &[clear, inside]),
            Some(inside)
        );
        assert_eq!(
            refuted(BooleanOp::Intersect, None, &[clear, inside]),
            Some(inside)
        );
        assert_eq!(
            refuted(BooleanOp::Union, None, &[clear, inside]),
            Some(clear)
        );
        assert_eq!(
            refuted(BooleanOp::Union, Some(&a), &[clear, inside]),
            Some(inside)
        );
        assert_eq!(
            refuted(BooleanOp::Intersect, None, &[[0.7, 0.5, 0.5], [3.0; 3]]),
            None
        );
    }

    /// A 50 x 50 x 10 plate and 25 pegs (radius 2, height 12 from z = 8) on a 10 mm grid: each
    /// peg stands in the plate and meets no other. Hub-and-spoke batching combines all 25 apart
    /// pegs side by side first (24 apart unions) and runs a single boolean against the plate,
    /// where blind sequential pairing took 5 booleans and 20 apart unions (#21438). Each peg adds
    /// its 10 mm above the plate: 25000 + 25 pi 2^2 10.
    #[test]
    fn pegs_on_a_plate_take_one_boolean_per_level() {
        all_fixes();
        let bodies = || {
            let mut b = vec![make_box([0.0, 0.0, 0.0], [50.0, 50.0, 10.0]).unwrap()];
            for i in 0..5 {
                for j in 0..5 {
                    let at = [10.0 * f64::from(i) + 5.0, 10.0 * f64::from(j) + 5.0, 8.0];
                    b.push(make_cylinder(at, 2.0, 12.0).unwrap());
                }
            }
            b
        };
        let v = same_as_paired_unions(bodies, 1, 24);
        let want = 25_000.0 + 25.0 * std::f64::consts::PI * 4.0 * 10.0;
        assert!((v - want).abs() <= 1e-9 * want, "{v} {want}");
    }

    /// Ten cylinders that meet nothing are one body of ten pieces with no boolean.
    #[test]
    fn solids_all_apart_join_without_a_boolean() {
        all_fixes();
        let bodies = || {
            (0..10)
                .map(|i| make_cylinder([10.0 * f64::from(i), 0.0, 0.0], 2.0, 5.0).unwrap())
                .collect()
        };
        let v = same_as_paired_unions(bodies, 0, 9);
        let want = 10.0 * std::f64::consts::PI * 4.0 * 5.0;
        assert!((v - want).abs() <= 1e-9 * want, "{v} {want}");
    }

    /// Four fins whose inner ends overlap each other inside a hub (#15913's shape): no pair is
    /// apart, so every union is a boolean, as before. The pairwise booleans are the reference.
    #[test]
    fn fins_meeting_each_other_inside_a_hub_are_all_united_by_booleans() {
        all_fixes();
        let bodies = || {
            vec![
                make_cylinder([0.0, 0.0, 0.0], 10.0, 10.0).unwrap(),
                make_box([-1.0, -0.5, 2.0], [21.0, 1.0, 6.0]).unwrap(),
                make_box([-20.0, -0.5, 2.0], [21.0, 1.0, 6.0]).unwrap(),
                make_box([-0.5, -1.0, 2.0], [1.0, 21.0, 6.0]).unwrap(),
                make_box([-0.5, -20.0, 2.0], [1.0, 21.0, 6.0]).unwrap(),
            ]
        };
        same_as_paired_unions(bodies, 4, 0);
    }

    /// A unit cube touching another at a face, an edge or a vertex is not apart from it, so they
    /// are united by a boolean. A third cube far from both then goes beside them with no boolean,
    /// except after the edge: two cubes along an edge share an edge of four faces, which the
    /// boolean's manifold test refuses (it takes its non-manifold path for them), so the far cube
    /// is united with them by a boolean, as before. Two cubes at a vertex share no edge and pass
    /// that test.
    #[test]
    fn solids_touching_at_a_face_an_edge_or_a_vertex_are_united_by_a_boolean() {
        all_fixes();
        for (touching, booleans) in [
            ([1.0, 0.0, 0.0], 1),
            ([1.0, 1.0, 0.0], 2),
            ([1.0, 1.0, 1.0], 1),
        ] {
            let bodies = || vec![cube([0.0; 3]), cube(touching), cube([5.0, 0.0, 0.0])];
            let v = same_as_paired_unions(bodies, booleans, 2 - booleans);
            assert!((v - 3.0).abs() <= 3e-9, "{touching:?}: {v}");
        }
    }

    /// A cube inside a larger one is not apart from it: they are united by a boolean (the
    /// larger whole), and a cube far from both then goes beside it with none.
    #[test]
    fn a_solid_inside_another_is_united_with_it_by_a_boolean() {
        all_fixes();
        let bodies = || {
            vec![
                make_box([0.0; 3], [4.0, 4.0, 4.0]).unwrap(),
                cube([1.0, 1.0, 1.0]),
                cube([10.0, 0.0, 0.0]),
            ]
        };
        let v = same_as_paired_unions(bodies, 1, 1);
        assert!((v - 65.0).abs() <= 65e-9, "{v}");
    }

    /// The pegs under the proved contract (as an extrude of many profiles unites them): the
    /// two pegs paired with each other go side by side and get the tolerance update as a
    /// boolean's result does; the result is proved a solid.
    #[test]
    fn pegs_on_a_plate_under_the_proved_contract() {
        all_fixes();
        let mut bodies = vec![make_box([0.0, 0.0, 0.0], [30.0, 10.0, 10.0]).unwrap()];
        for i in 0..3 {
            bodies.push(make_cylinder([10.0 * f64::from(i) + 5.0, 5.0, 8.0], 2.0, 12.0).unwrap());
        }
        let (u, ran) = session::counted(solidcore::kernel::WorkCounters::booleans, || {
            union_all_with(bodies, Contract::Proved).unwrap()
        });
        assert_eq!(ran, 2);
        let want = 3000.0 + 3.0 * std::f64::consts::PI * 4.0 * 10.0;
        let v = u.volume(1e-10).unwrap();
        assert!((v - want).abs() <= 1e-9 * want, "{v} {want}");
        assert_eq!(u.check(CheckLevel::All).unwrap().failures, 0);
    }

    /// Copies of `a` and `b`: whether the kernel proves them apart, and, when it does, their
    /// union by each route, side by side ([`union_if_apart`]) and by `SmApiBoolean` on fresh
    /// copies, each with its record.
    fn both_routes(a: &Body, b: &Body) -> Option<[(Body, Record); 2]> {
        let route = |beside: bool| {
            let d = run_on("both_routes", &[("a", a), ("b", b)], |k| {
                let ca = read_locked(a, |a| brep_copy(k, a))?;
                let cb = read_locked(b, |b| brep_copy(k, b))?;
                let united = match union_if_apart(k, ca, cb)? {
                    Apart::United(r) => *r,
                    Apart::NotProved(..) => return Ok(Done::Empty),
                };
                let r = if beside {
                    united
                } else {
                    let ca = read_locked(a, |a| brep_copy(k, a))?;
                    let cb = read_locked(b, |b| brep_copy(k, b))?;
                    sm::boolean(k, ca, cb, BooleanOperation::Union)?.result
                };
                Ok(Done::Body(Box::new(r), None))
            })
            .unwrap();
            result(d, Ok(None)).unwrap().map(|u| {
                let record = u.to_record().unwrap().0;
                (u, record)
            })
        };
        Some([route(true)?, route(false)?])
    }

    

    /// A 10 mm cube with a 6 mm cavity in its middle (two shells, one region of material).
    fn hollow_cube(at: [f64; 3]) -> Body {
        let outer = make_box(at, [10.0; 3]).unwrap();
        let inner = make_box([at[0] + 2.0, at[1] + 2.0, at[2] + 2.0], [6.0; 3]).unwrap();
        boolean(outer, inner, BooleanOp::Subtract).unwrap().unwrap()
    }

    /// A unit cube whose B-rep, edges and vertices all have tolerance `tolerance`.
    fn cube_at_tolerance(at: [f64; 3], tolerance: f64) -> Body {
        let (mut r, _) = cube(at).to_record().unwrap();
        r.tolerance = tolerance;
        r.edges.iter_mut().for_each(|e| e.tolerance = tolerance);
        r.vertices.iter_mut().for_each(|v| v.tolerance = tolerance);
        Body::from_record(&r, true).unwrap().0
    }

    /// A unit cube at body tolerance `body`, the four edges of its bottom bowed 0.03 up off the
    /// bottom's plane, at tolerance `wide` with their corners, as a file whose edges lie off
    /// their faces is read. (A wide tolerance on an edge with no gap says nothing: the boolean
    /// measures it again and gives it a small one.)
    fn cube_with_wide_edges(at: [f64; 3], body: f64, wide: f64) -> Body {
        let (mut r, _) = cube_at_tolerance(at, body).to_record().unwrap();
        let bottom = |p: [f64; 3]| (p[2] - at[2]).abs() < 1e-9;
        let points: Vec<[f64; 3]> = r.vertices.iter().map(|v| v.point).collect();
        for e in &mut r.edges {
            let [p, q] = e.vertices.map(|v| points[v as usize]);
            if bottom(p) && bottom(q) {
                let mid = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0, p[2] + 0.06];
                let [t0, t1] = e.interval;
                e.curve = solidcore_record::brep::Curve::Spline {
                    knots: vec![t0, t0, t0, t1, t1, t1],
                    points: vec![p, mid, q],
                };
                e.nurbs = None;
                e.tolerance = wide;
            }
        }
        r.vertices
            .iter_mut()
            .filter(|v| bottom(v.point))
            .for_each(|v| v.tolerance = wide);
        Body::from_record(&r, true).unwrap().0
    }

    /// A cube read at 0.003 with edges 0.08 wide stands through the top of a 10 x 10 x 10 box at
    /// the default 0.00002, half in it: box less cube 999.5, both 0.5, either 1000.5, whichever
    /// comes first. With the box first the result had the box's tolerance and the cube's edges,
    /// which the check refuses (tangency-labs/solidcraft#32173).
    #[test]
    fn edges_as_wide_as_an_operand_allows_pass_the_check_in_the_result() {
        all_fixes();
        let block = || make_box([0.0; 3], [10.0; 3]).unwrap();
        let part = || cube_with_wide_edges([4.5, 4.5, 9.5], 0.003, 0.08);
        assert_eq!(part().check(CheckLevel::All).unwrap().failures, 0);
        for (name, made, volume) in [
            (
                "box - part",
                boolean(block(), part(), BooleanOp::Subtract),
                999.5,
            ),
            (
                "part - box",
                boolean(part(), block(), BooleanOp::Subtract),
                0.5,
            ),
            (
                "box & part",
                boolean(block(), part(), BooleanOp::Intersect),
                0.5,
            ),
            ("copies &", intersect_copies(&block(), &part()), 0.5),
            (
                "box + part",
                boolean(block(), part(), BooleanOp::Union),
                1000.5,
            ),
            ("copies +", union_copies(&block(), &part()), 1000.5),
            ("all", union_all(vec![block(), part()]).map(Some), 1000.5),
        ] {
            let r = made.unwrap().unwrap();
            let check = r.check(CheckLevel::All).unwrap();
            assert_eq!(check.failures, 0, "{name}: {check}");
            let v = r.volume(1e-6).unwrap();
            assert!((v - volume).abs() < 1e-6, "{name}: {v}");
        }
    }

    /// A tolerance neither operand's allows is not covered: a cube at 0.00002 with edges 0.08 wide
    /// fails the check by itself, and so does a box cut by it.
    #[test]
    fn edges_wider_than_their_own_body_allows_still_fail_the_check() {
        all_fixes();
        let block = make_box([0.0; 3], [10.0; 3]).unwrap();
        let bad = cube_with_wide_edges([4.5, 4.5, 9.5], 2e-5, 0.08);
        assert!(bad.check(CheckLevel::All).unwrap().failures > 0);
        let refused = match boolean(block, bad, BooleanOp::Subtract) {
            Ok(Some(r)) => r.check(CheckLevel::All).unwrap().failures > 0,
            Ok(None) => false,
            Err(_) => true,
        };
        assert!(refused);
    }

    

    

    /// Two unit cubes are proved apart only past the margin, the larger intersection tolerance of
    /// the two (twice the zone tolerance, 2e-5 at the default 1e-5), over boxes already grown by
    /// the zone tolerance of twice each entity's tolerance (2e-5 each side): a gap of 1e-3 is
    /// apart, one of 4e-5 (no more than the grown boxes' 4e-5 overlap) and a face shared are not.
    #[test]
    fn solids_are_proved_apart_only_past_their_tolerances() {
        all_fixes();
        for (gap, apart) in [(1e-3, true), (4e-5, false), (0.0, false)] {
            let a = cube([0.0; 3]);
            let b = cube([1.0 + gap, 0.0, 0.0]);
            assert_eq!(both_routes(&a, &b).is_some(), apart, "gap {gap}");
        }
    }

    /// Cubes 2 mm apart at B-rep tolerances 1e-4 and 1e-5 are not put side by side: the second
    /// cube's faces and edges would sit in a B-rep of the first's tolerance below it, which the
    /// check refuses (`SmBrep` tests #6 and #60), where a boolean reconciles the two. Their union
    /// is a boolean, as before, and passes the check.
    #[test]
    fn solids_at_different_tolerances_are_united_by_a_boolean() {
        all_fixes();
        let a = cube_at_tolerance([0.0; 3], 1e-4);
        let b = cube([3.0, 0.0, 0.0]);
        assert!(both_routes(&a, &b).is_none());
        let (u, ran) = session::counted(solidcore::kernel::WorkCounters::booleans, || {
            union_all(vec![a, b]).unwrap()
        });
        assert_eq!(ran, 1);
        assert_eq!(u.check(CheckLevel::All).unwrap().failures, 0);
    }

    /// A cube in the cavity of a hollow cube lies inside the hollow cube's outer shell box, so
    /// it is not apart from it: a boolean unites them, as before, and the far cube then goes
    /// beside them. 1000 - 216 + 1 + 1.
    #[test]
    fn a_solid_in_the_cavity_of_another_is_united_with_it_by_a_boolean() {
        all_fixes();
        let bodies = || {
            vec![
                hollow_cube([0.0; 3]),
                cube([4.5; 3]),
                cube([30.0, 0.0, 0.0]),
            ]
        };
        let v = same_as_paired_unions(bodies, 1, 1);
        assert!((v - 786.0).abs() <= 786e-9, "{v}");
    }

    /// A 10 mm cube with the three edges at its origin corner rounded r 2: the corner is a ball
    /// patch, a surface with no certified box here, so the cube is proved apart from nothing,
    /// not even a cube 20 mm away, and their union is a boolean, as before; the same cube
    /// unrounded is proved apart from it.
    #[test]
    fn a_solid_with_a_face_without_a_certified_box_is_proved_apart_from_nothing() {
        use solidcore::geom::vector3d::Point3;
        use solidcore::query::api_queries::edge_closest_point;
        all_fixes();
        let block = make_box([0.0; 3], [10.0, 10.0, 10.0]).unwrap();
        let edges: Vec<usize> = {
            let k = Kernel::default();
            let b = block.lock();
            [[5.0, 0.0, 0.0], [0.0, 5.0, 0.0], [0.0, 0.0, 5.0]]
                .iter()
                .map(|p| {
                    let p = Point3::new(p[0], p[1], p[2]);
                    b.edge_list()
                        .iter()
                        .position(|&e| {
                            edge_closest_point(&k, &b, e, p)
                                .is_ok_and(|c| c.closest.distance < 1e-9)
                        })
                        .unwrap()
                })
                .collect()
        };
        crate::blend(
            &block,
            crate::Blend::Round,
            &edges,
            &[2.0; 3],
            &[],
            crate::Corners::Filled,
        )
        .unwrap();
        let record = block.to_record().unwrap().0;
        assert!(
            record.faces.iter().any(|f| matches!(
                f.surface,
                solidcore_record::brep::Surface::BallPatch { .. }
                    | solidcore_record::brep::Surface::Blend { .. }
            )),
            "{:?}",
            record.faces.iter().map(|f| &f.surface).collect::<Vec<_>>()
        );
        assert!(both_routes(&block, &cube([30.0, 0.0, 0.0])).is_none());
        // the same cube unrounded is proved apart from it: the ball patch is the reason
        let plain = make_box([0.0; 3], [10.0, 10.0, 10.0]).unwrap();
        assert!(both_routes(&plain, &cube([30.0, 0.0, 0.0])).is_some());
    }

    /// A boolean that fails hands the failure callback its operands as they came in, not the
    /// empty bodies the kernel leaves once it has taken them.
    #[test]
    fn a_failed_boolean_reports_its_operands_as_they_came() {
        type Seen = Vec<(&'static str, std::result::Result<Vec<u8>, String>)>;
        let _turn = session::tests::HOOKED
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        all_fixes();
        let seen: Arc<Mutex<Seen>> = Arc::default();
        let s = Arc::clone(&seen);
        set_failure_hook(Some(Arc::new(move |f: &Failure<'_>| {
            if f.call == "SmApiBoolean" {
                s.lock().unwrap().extend(f.inputs.iter().cloned());
            }
        })));
        let a = make_box([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]).unwrap();
        // an operand with a face without its surface: the kernel refuses it
        let b = make_box([0.5, 0.5, 0.5], [1.0, 1.0, 1.0]).unwrap();
        {
            let mut k = b.lock();
            let f = *k.face_list().first().unwrap();
            k.face_mut(f).unwrap().surface = None;
        }
        let r = boolean(a, b, BooleanOp::Union);
        set_failure_hook(None);
        assert!(r.is_err(), "{r:?}");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert_eq!(seen[0].0, "a");
        let back = Body::from_smb(seen[0].1.clone().unwrap(), false).unwrap();
        assert_eq!(back.counts().unwrap(), [6, 12, 8]);
    }

    #[test]
    fn intersect_copies_measures_overlap_clears_flush_contact_and_keeps_inputs() {
        all_fixes();
        let a = cube([0.0, 0.0, 0.0]);
        let overlap = cube([0.5, 0.0, 0.0]);
        let flush = cube([1.0, 0.0, 0.0]);
        let apart = cube([5.0, 0.0, 0.0]);

        let hit = intersect_copies(&a, &overlap).unwrap().unwrap();
        assert!((hit.volume(1e-10).unwrap() - 0.5).abs() < 1e-9);
        assert!(intersect_copies(&a, &flush).unwrap().is_none());
        assert!(intersect_copies(&a, &apart).unwrap().is_none());
        // Both input bodies remain intact after every call.
        assert!((a.volume(1e-10).unwrap() - 1.0).abs() < 1e-9);
        assert!((overlap.volume(1e-10).unwrap() - 1.0).abs() < 1e-9);
        assert!((flush.volume(1e-10).unwrap() - 1.0).abs() < 1e-9);
    }

    /// solidcraft#37976: a result that is the first operand whole is refuted by a vertex of the
    /// second strictly inside it, and by none that lies outside it or on its boundary. A result
    /// with a face of its own is not looked at.
    #[test]
    fn a_whole_first_operand_is_refuted_by_a_tool_vertex_inside_it() {
        all_fixes();
        let block = make_box([0.0; 3], [4.0; 3]).unwrap();
        // the tool's lowest z: its lower corners lie this high, inside the block's outline
        let missed = |z: f64, op: BooleanOp, slots: Option<u32>| {
            let tool = make_box([1.0, 1.0, z], [1.0, 1.0, 8.0]).unwrap();
            session::run("tool_missed", |k| {
                let a = block.lock();
                let b = tool.lock();
                let own = a.faces().ids().map(|f| f.index() + 1).max().unwrap();
                let w = Witnesses::of(k, &a, &b, op, Expect::SOLID)?;
                Ok(Some(w.tool_missed(k, &a, slots.unwrap_or(own))))
            })
            .unwrap()
            .unwrap()
        };
        for op in [BooleanOp::Subtract, BooleanOp::Intersect] {
            let at = missed(3.0, op, None).unwrap();
            assert!((at[2] - 3.0).abs() < 1e-12, "{at:?}");
            assert_eq!(missed(4.0, op, None), None, "on the block's top");
            assert_eq!(missed(5.0, op, None), None, "over the block");
            assert_eq!(
                missed(3.0, op, Some(1)),
                None,
                "a result with its own faces"
            );
        }
        assert_eq!(missed(3.0, BooleanOp::Union, None), None);
    }

    /// solidcraft#28340: an empty-result witness vertex carries its own 3D zone tolerance.
    /// A vertex whose position lies inside the other operand only within its vertex tolerance
    /// (e.g. a coarse imported corner against a fine analytic cylinder) sits on the boundary
    /// and does not refute `Done::Empty`; a vertex past its vertex tolerance still refutes.
    #[test]
    fn empty_witness_respects_vertex_tolerance_and_refutes_past_it() {
        all_fixes();
        let make_shifted_box = |x_shift: f64, vertex_tol: f64| {
            let b = make_box([1.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
            {
                let mut g = b.lock();
                let mut shifted = 0usize;
                let ids: Vec<_> = g.vertex_list().to_vec();
                for vid in ids {
                    let v = g.vertex_mut(vid).unwrap();
                    if (v.point.x - 1.0).abs() < 1e-9 {
                        v.point.x -= x_shift;
                        v.tolerance = vertex_tol;
                        shifted += 1;
                    }
                }
                assert_eq!(shifted, 4);
            }
            b
        };
        let tool = make_box([0.0, -0.5, -0.5], [1.0, 2.0, 2.0]).unwrap();

        // Within vertex tolerance (0.001 mm <= 0.002 mm): on boundary, so empty is not refuted.
        let within = make_shifted_box(0.001, 0.002);
        let outcome = session::run("witness_within", |k| {
            let a = within.lock();
            let b = tool.lock();
            let w = Witnesses::of(k, &a, &b, BooleanOp::Intersect, Expect::SOLID)?;
            Ok(Some(matches!(w.refute(k), Done::Empty)))
        })
        .unwrap()
        .unwrap();
        assert!(outcome, "vertex within its tolerance must not refute empty");

        // Past vertex tolerance (0.005 mm > 0.002 mm): strictly inside, so empty IS refuted.
        let past = make_shifted_box(0.005, 0.002);
        let refuted = session::run("witness_past", |k| {
            let a = past.lock();
            let b = tool.lock();
            let w = Witnesses::of(k, &a, &b, BooleanOp::Intersect, Expect::SOLID)?;
            Ok(Some(matches!(
                w.refute(k),
                Done::Refused(Error::EmptyRefuted { .. })
            )))
        })
        .unwrap()
        .unwrap();
        assert!(refuted, "vertex past its tolerance must still refute empty");

        // Same rule for Subtract (void side of the tool): a coarse vertex sticking out of
        // the tool within its own vertex tolerance does not refute empty, while one past
        // its vertex tolerance still refutes.
        let make_outer_shifted = |x_shift: f64, vertex_tol: f64| {
            let b = make_box([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).unwrap();
            {
                let mut g = b.lock();
                let ids: Vec<_> = g.vertex_list().to_vec();
                for vid in ids {
                    let v = g.vertex_mut(vid).unwrap();
                    if (v.point.x - 1.0).abs() < 1e-9 {
                        v.point.x += x_shift;
                        v.tolerance = vertex_tol;
                    }
                }
            }
            b
        };
        let sub_within = make_outer_shifted(0.001, 0.002);
        let sub_ok = session::run("witness_sub_within", |k| {
            let a = sub_within.lock();
            let b = tool.lock();
            let w = Witnesses::of(k, &a, &b, BooleanOp::Subtract, Expect::SOLID)?;
            Ok(Some(matches!(w.refute(k), Done::Empty)))
        })
        .unwrap()
        .unwrap();
        assert!(
            sub_ok,
            "subtract witness within vertex tolerance must not refute empty"
        );
        let sub_past = make_outer_shifted(0.005, 0.002);
        let sub_refuted_at = session::run("witness_sub_past", |k| {
            let a = sub_past.lock();
            let b = tool.lock();
            let w = Witnesses::of(k, &a, &b, BooleanOp::Subtract, Expect::SOLID)?;
            Ok(Some(match w.refute(k) {
                Done::Refused(Error::EmptyRefuted { at }) => Some(at),
                _ => None,
            }))
        })
        .unwrap()
        .unwrap();
        let at = sub_refuted_at.expect("subtract witness past vertex tolerance must refute empty");
        assert_eq!(
            sub_past.classify_point(at).unwrap(),
            crate::PointClass::OnBoundary
        );
        assert_eq!(tool.classify_point(at).unwrap(), crate::PointClass::Outside);
    }

    /// #38320: a round bar beside a block's face, its seam `past` outside it, against a union that
    /// is the block alone. In a whole block only the skin is missing, and the union stands up to
    /// 3e-5; a bar 0.03 out is lost. Across a slot that is not at the bar's middle, the bar's piece
    /// in the slot is lost however thin the skin, though the middle of every edge of the bar lies
    /// in the block.
    #[test]
    fn a_union_that_drops_a_bar_stands_only_where_a_skin_is_all_it_lost() {
        all_fixes();
        let block = || make_box([0.0; 3], [5.0, 12.0, 40.0]).unwrap();
        let slot = make_box([3.0, -1.0, 14.85], [3.0, 14.0, 2.68]).unwrap();
        let narrow = make_box([3.0, -1.0, 9.2], [3.0, 14.0, 0.05]).unwrap();
        let cut = |tool: Body| {
            boolean(block(), tool, BooleanOp::Subtract)
                .unwrap()
                .unwrap()
        };
        let slotted = cut(slot);
        let narrowly = cut(narrow);
        for (name, union, past, stands) in [
            ("whole", &block(), 2e-5, true),
            ("whole", &block(), 2.5e-5, true),
            ("whole", &block(), 3e-2, false),
            ("slotted", &slotted, 2e-5, false),
            ("slotted", &slotted, 2.5e-5, false),
            ("narrowly slotted", &narrowly, 2.5e-5, false),
        ] {
            let bar = make_cylinder([4.0 + past, 6.0, 1.0], 1.0, 38.0).unwrap();
            let kept = session::run("held", |k| {
                let (a, b) = (union.lock(), bar.lock());
                let held = Held::of(k, &[&a, &b], Expect::SOLID)?;
                let result = brep_copy(k, &a)?;
                let done = held.refute(k, Done::Body(Box::new(result), None))?;
                Ok(Some(matches!(done, Done::Body(..))))
            })
            .unwrap()
            .unwrap();
            assert_eq!(kept, stands, "{name}, {past} past");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
