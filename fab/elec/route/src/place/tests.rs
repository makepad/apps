use super::*;
use fab_elec_board::Board;
use fab_elec_core::{Angle, BBox, PadIx, Side, P};
use std::sync::Arc;
use std::time::Instant;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn pose(&mut self, b: BBox) -> Pose {
        Pose {
            at: P::new(
                (i64::from(b.min.x) + self.below(b.width() as u64 + 1) as i64) as i32,
                (i64::from(b.min.y) + self.below(b.height() as u64 + 1) as i64) as i32,
            ),
            rot: Angle::from_udeg(self.below(4) as i64 * 90_000_000),
            side: if self.below(2) == 0 { Side::Top } else { Side::Bottom },
        }
    }
}

fn board(name: &str) -> Arc<Board> {
    let design = if name == "ledctl" {
        fab_elec_fixtures::ledctl()
    } else {
        let mut sources = fab_elec_fixtures::docs(name).expect("fixture has stock sources");
        if name == "ledavr" {
            // The stock circuit/firmware bundle omits its checked-in hand-placed board.
            sources.add("ledavr.pcb.splash", include_str!("../../../fixtures/ledavr.pcb.splash"))
                .expect("add ledavr's board");
        }
        fab_elec_lang::evaluate(&sources, &fab_elec_lang::std_libs())
            .unwrap_or_else(|diags| panic!("{name} evaluates: {diags:?}")).design
    };
    design.units.iter().filter_map(|unit| unit.board.as_ref()).find(|b| !b.placed.is_empty())
        .unwrap_or_else(|| panic!("{name} contains a hand-placed board")).clone()
}

/// Two independent LED anode nets give an analytic check on both costs, including same-side
/// semantics. Put their pad centres on a 6 nm horizontal and a 4 nm vertical segment.
fn check_crossing(board: &Board, mut problem: PlaceProblem) {
    let nets = ["lamps[0].d.A", "lamps[1].d.A"].map(|name| board.net(name).expect("an LED anode net"));
    problem.nets.retain(|n| nets.contains(&n.net));
    assert_eq!(problem.nets.len(), 2, "both anode nets are in the problem");
    let mut poses: Vec<_> = problem.movables.iter().map(|m| m.start).collect();
    for side in [Side::Top, Side::Bottom] {
        for (i, n) in problem.nets.iter().enumerate() {
            let targets = if i == 0 { [P::new(-3, 0), P::new(3, 0)] } else { [P::new(0, -2), P::new(0, 2)] };
            assert_eq!(n.pins.len(), 2, "an anode net joins one LED and one resistor");
            for (&pin, target) in n.pins.iter().zip(targets) {
                let PinRef::Mov(m, pad) = pin else { panic!("LED string pads are movable") };
                let pose = Pose { at: P::ZERO, rot: Angle::ZERO, side: if i == 0 { Side::Top } else { side } };
                poses[m] = Pose { at: target.sub(problem.movables[m].pad_at(pad, pose)), ..pose };
            }
        }
        let terms = Cost::new(&problem, &poses).terms();
        assert_eq!(terms.wirelength, 10, "two perpendicular two-pin nets span 6 + 4 nm");
        assert_eq!(terms.crossings, i64::from(side == Side::Top), "only coplanar nets cross");
    }
}

fn check_fixed_parts(mut board: Board) {
    use fab_elec_board::Origin;
    use fab_elec_core::{BlockId, FeatureRef};
    let scope: Vec<_> = board.placed[..4].iter().map(|p| p.comp).collect();
    board.placed[0].locked = true;
    board.placed[1].origin = Origin::Block { block: BlockId(0), detached: false };
    board.placed[2].origin = Origin::Derived { from: FeatureRef::Outline(board.unit) };
    board.placed[3].origin = Origin::Block { block: BlockId(0), detached: true };
    for selected in [scope.as_slice(), &[]] {
        let problem = PlaceProblem::new(&board, selected);
        for part in &board.placed[..3] {
            assert!(problem.obstacles.iter().any(|o| o.item == part.id), "{} stays fixed in scope {selected:?}", part.refdes);
        }
        assert!(problem.movables.iter().any(|m| m.comp == scope[3]), "detached block member can move in scope {selected:?}");
    }
}

#[test]
fn problem_and_cost() {
    for name in ["ledavr", "ledctl", "tonebox", "handheld", "drum16-placed"] {
        let started = Instant::now();
        let board = board(name);
        eprintln!("{name} evaluation {:.3}s", started.elapsed().as_secs_f64());
        let problem = PlaceProblem::new(&board, &[]);
        assert_eq!(problem, PlaceProblem::new(&board, &[]), "{name}: deterministic problem build");
        if name == "ledctl" {
            check_crossing(&board, problem.clone());
            check_fixed_parts((*board).clone());
        }
        let mut poses: Vec<_> = problem.movables.iter().map(|m| m.start).collect();
        let mut cost = Cost::new(&problem, &poses);
        let initial = cost.terms();
        eprintln!("{name}: {} parts, {} nets, weighted HPWL {:.6} mm, {} crossings",
            board.placed.len(), problem.nets.len(), initial.wirelength as f64 / 1e6, initial.crossings);
        for m in &problem.movables {
            let mut p = board.placed_item(m.item).expect("movable has a board item").clone();
            for rot in [m.start.rot, Angle::ZERO, Angle::QUARTER, Angle::HALF, Angle::QUARTER.neg(), Angle::deg(23.5)] {
                for side in [Side::Top, Side::Bottom] {
                    p.rot = rot;
                    p.side = side;
                    for i in 0..p.footprint.pads.len() {
                        let pad = PadIx(i as u16);
                        assert_eq!(Some(m.pad_at(pad, Pose::from(&p))), p.pad_at(pad),
                            "{name}: {} pad {i} at {rot:?} on {side:?}", p.refdes);
                    }
                }
            }
        }

        // Pin identity and side must survive restricting the scope, even on mixed-side boards.
        let one = PlaceProblem::new(&board, &[problem.movables[0].comp]);
        assert_eq!(one.movables.len(), 1, "{name}: only the scoped part may move");
        assert_eq!(one.obstacles.len() + 1, board.placed.len(), "{name}: every other part is an obstacle");
        assert_eq!(Cost::new(&one, &[one.movables[0].start]).terms(), initial,
            "{name}: replacing movable pins by fixed pins preserves both terms");

        let mut rng = Rng(0x6fd9_c317_b051_3ac5);
        let bounds = board.outline_bbox();
        for step in 0..200 {
            let m = rng.below(poses.len() as u64) as usize;
            let pose = rng.pose(bounds);
            let before = cost.terms();
            let delta = cost.delta(m, pose);
            poses[m] = pose;
            let fresh = Cost::new(&problem, &poses).terms();
            assert_eq!(delta, CostTerms {
                wirelength: fresh.wirelength - before.wirelength, crossings: fresh.crossings - before.crossings,
            }, "{name}: delta equals full cost difference at step {step}, movable {m}, {pose:?}");
            cost.apply(m, pose);
            assert_eq!(cost.terms(), fresh, "{name}: applied cost equals fresh cost at step {step}, movable {m}");
        }
    }
}

/// Compare the other item's identity and the intersection witness as well as legality.
/// Copper keepouts have their own DRC checks (a pad, for example, names a pad feature).
fn agrees(
    board: &Board,
    index: &fab_elec_board::placement::PlacementIndex,
    p: &fab_elec_board::Placed,
    violations: &[fab_elec_circuit::Violation],
) {
    use fab_elec_board::placement::Conflict;
    use fab_elec_circuit::CheckKind;
    use fab_elec_core::Sel;
    let mut expected = Vec::new();
    for v in violations {
        let [Sel::Item(_, a), Sel::Item(_, b)] = v.items.as_slice() else { continue };
        let other = if *a == p.id { *b } else if *b == p.id { *a } else { continue };
        let message = match v.kind {
            CheckKind::CourtyardOverlap => None,
            CheckKind::Keepout if board.placed_item(other).is_some() || board.keepouts.iter().any(|k| k.id == other) => {
                Some(v.message.clone())
            }
            _ => continue,
        };
        expected.push((other, v.at.expect("placement finding has a witness"), message));
    }
    let mut actual: Vec<_> = index.pose_conflicts(p.id, p.at, p.rot, p.side).map(|hit| match hit {
        Conflict::Courtyard { other, at } => (other, at, None),
        Conflict::Keepout { owner, at, message } => (owner, at, Some(message)),
    }).collect();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected, "{} at {:?}: placement conflicts match DRC", p.refdes, Pose::from(p));
}

#[test]
fn placement_agrees_with_drc() {
    use fab_elec_board::{drc, resolve_rules, BoardDelta, BoardKeepout, Connectivity, Origin, PieceIndex};
    use fab_elec_board::drc::drc_indexed;
    use fab_elec_board::placement::PlacementIndex;
    use fab_elec_core::{LayerId, LayerSet, PolySet, Shape};
    use fab_elec_parts::{Forbid, Keepout};

    let mut board = (*board("ledctl")).clone();
    let bounds = board.outline_bbox();
    let rules = resolve_rules(&board, None);
    // Placement findings do not depend on copper connectivity or zone fills.
    let conn = Connectivity::default();
    let mut rng = Rng(0x9b1d_314a_9f71_a921);
    for with_keepouts in [false, true] {
        if with_keepouts {
            // Exercise both directions: a body enters a board keepout, or its own keepout
            // sweeps over another body's courtyard. ledctl has no authored board keepouts.
            let id = board.alloc_id();
            board.keepouts.push(BoardKeepout {
                id, area: PolySet::rect(BBox::point(bounds.center()).inflate(5_000_000)),
                layers: LayerSet::one(LayerId::F_CU), forbid: Forbid::FOOTPRINTS,
                reason: String::new(), origin: Origin::Authored, z: Some((500_000, 3_000_000)),
            });
            let owner = &mut board.placed[0];
            owner.body_z = Some((0, 1_000_000));
            Arc::make_mut(&mut owner.footprint).keepouts.push(Keepout {
                area: PolySet::rect(BBox::new(P::new(2_000_000, -2_000_000), P::new(6_000_000, 2_000_000))),
                layers: LayerSet::one(LayerId::F_CU), forbid: Forbid::FOOTPRINTS, reason: String::new(),
            });
            board.reindex();
        }

        let placement = PlacementIndex::new(&board, None);
        let hand = drc(&board, &conn, &rules, &[], None);
        for p in &board.placed {
            agrees(&board, &placement, p, &hand.violations);
        }
        let pieces = PieceIndex::build(&board, &[]);
        let mut posed = board.clone();
        for _ in 0..if with_keepouts { 32 } else { 224 } {
            let i = if with_keepouts { 0 } else { rng.below(board.placed.len() as u64) as usize };
            let pose = rng.pose(bounds);
            let p = &mut posed.placed[i];
            (p.at, p.rot, p.side) = (pose.at, pose.rot, pose.side);
            // All placement findings for this pose have a witness inside its courtyard or an
            // owned keepout. Ask regional DRC for that window, with the actual moved copper.
            let window = p.footprint.keepouts.iter().fold(p.bbox(), |bb, k| {
                bb.union(p.shape_to_board(&Shape::Poly(k.area.clone())).bbox())
            });
            let delta = BoardDelta { changed: vec![p.id], bbox: window, ..BoardDelta::default() };
            let mut current = pieces.clone();
            current.update(&posed, &[], &delta, &[]);
            let findings = drc_indexed(&[], &current, &posed, &conn, &rules, &delta, &[]);
            agrees(&posed, &placement, &posed.placed[i], &findings);
            posed.placed[i].at = board.placed[i].at;
            posed.placed[i].rot = board.placed[i].rot;
            posed.placed[i].side = board.placed[i].side;
        }
    }
}
