//! The trainer: finds the numbers of a behavior script by trying them on the duck's own physics.
//!
//! An episode is one run of the script at 50 Hz over [`Simulator`] at 500 Hz, paid by the script's own
//! rewards. Each generation tries a cloud of numbers around the best known ones (evolution with a
//! diagonal covariance, "sep-CMA-ES") and the best set with a few single numbers turned (polish). All
//! candidates meet the same [`Trial`]s, so that scores compare and the best one never gets worse.
//!
//! Nothing here depends on time or on the number of threads: a seed gives the same result everywhere.
//!
//! DOD budget: a [`Rig`] is made once for each thread; an episode allocates nothing. Threads share a
//! round read-only and take its episodes with one atomic counter.
use super::motion::{Goals, Obs, MOST_TURN};
use super::script::{Program, Progress, Term, Vm, MOST_PARAMS, TERMS};
use fab_microduck::dynamixel::xl330;
use fab_microduck::imu::{roll_pitch_yaw, tilt};
use fab_microduck::sim::{drive_per_rad, Drive, FootContact, LinkPose, Physics, Simulator, LINK_POSES, STEP, SUBSTEPS};
use fab_microduck::{alpha, JOINTS};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;

/// Ticks that the duck stands before the script begins, and that it must go on standing after it.
const SETTLE: usize = 12;
const REST: usize = 40;
/// A try ends after this many ticks, 16 s, also where its script goes on.
pub const MOST_TICKS: usize = 800;
/// The randomized tries that say whether a behavior would do on the robot, and how many must pass.
pub const GATE: usize = 10;
pub const GATE_NEEDS: usize = 9;
/// Randomized trials that training itself meets beside the nominal one.
const TRAINED_ON: usize = 9;
/// Elvis's battery, V: full, nearly empty, and what the gains are set for.
const SUPPLY_V: [f64; 2] = [6.8, 8.2];
const NOMINAL_V: f64 = 7.4;
/// The voltage that the simulated servos' torque is given for.
const SERVO_V: f64 = 5.;
/// A foot bears a load above this, N.
const LOAD_N: f64 = 0.2;
/// A foot is lifted above this, m.
const LIFT_M: f64 = 0.003;
/// Single numbers of the best set that are turned in every generation.
const POLISH: usize = 4;

/// Small, and the same on every machine.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Near one end or the other: in the outer sixths.
    fn edge(&mut self, low: f64, high: f64) -> f64 {
        let share = self.between(0., 1. / 6.);
        low + (high - low) * if self.next() & 1 == 1 { 1. - share } else { share }
    }

    fn normal(&mut self) -> f32 {
        let (radius, turn) = ((-2. * self.between(1e-12, 1.).ln()).sqrt(), self.between(0., std::f64::consts::TAU));
        (radius * turn.cos()) as f32
    }
}

/// The world that a try happens in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trial {
    physics: Physics,
    /// How the duck leans at the start, rad: roll, pitch.
    lean: [f64; 2],
    /// What it feels reaches the script one tick late.
    is_late: bool,
}
const _: () = assert!(!std::mem::needs_drop::<Trial>());

impl Trial {
    /// As the simulator is by itself, on a charged battery.
    pub fn nominal() -> Self {
        Self { physics: Physics { supply_v: NOMINAL_V, ..Physics::default() }, lean: [0.; 2], is_late: false }
    }

    /// Another floor, other gears, another battery, and a duck that does not stand quite straight.
    pub fn random(rng: &mut Rng) -> Self {
        Self::draw(rng, Rng::between)
    }

    /// The same, near the ends of every range: what stands these stands what lies between them.
    fn hard(rng: &mut Rng) -> Self {
        Self::draw(rng, Rng::edge)
    }

    fn draw(rng: &mut Rng, one: fn(&mut Rng, f64, f64) -> f64) -> Self {
        let physics = Physics {
            friction: one(rng, 0.5, 1.1), stiffness: one(rng, 2200., 3800.), gear_damping: one(rng, 0.003, 0.009),
            supply_v: one(rng, SUPPLY_V[0], SUPPLY_V[1]), ..Physics::default()
        };
        Self { physics, lean: [one(rng, -0.03, 0.03), one(rng, -0.04, 0.04)], is_late: rng.next() & 1 == 1 }
    }

    /// What the servos do for these goals. The simulated servos turn as on 5 V whatever the supply, so
    /// the battery is put into their gain and into the torque they have left.
    fn drives(&self, goals: &Goals) -> [Drive; JOINTS] {
        let Some(joints) = goals.joints else { return [Drive { goal: None, gain: 0., max_torque_nm: 0. }; JOINTS] };
        let volts = self.physics.supply_v;
        let gain = drive_per_rad(xl330::DEFAULT_POSITION_P_GAIN) * f64::from(goals.kp) * volts / SERVO_V;
        joints.map(|goal| Drive { goal: Some(goal.into()), gain, max_torque_nm: xl330::STALL_TORQUE_NM * volts / SUPPLY_V[1] })
    }
}

/// How a try went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub score: f32,
    /// What was measured, in [`Term`]'s units: cm, tenths of a second, degrees, seconds and shares.
    pub terms: [f32; TERMS],
    pub fell: bool,
    /// The script came to its end, and the duck stood after it.
    pub finished: bool,
}
const _: () = assert!(size_of::<Outcome>() <= 48 && !std::mem::needs_drop::<Outcome>());

impl Outcome {
    /// What the trick itself was paid, without the marks for how well the duck stood.
    fn gain(&self, program: &Program) -> f32 {
        (Term::Height as usize..Term::Stability as usize).map(|i| (program.weights[i] * self.terms[i]).max(0.)).sum()
    }
}

/// One tick of the best try, as the twin shows it.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub poses: [LinkPose; LINK_POSES],
    pub feet: [FootContact; 8],
    pub com: [f64; 3],
    /// The parameters in use.
    pub used: u128,
    /// The line that runs, or 0 outside of the script.
    pub line: u16,
    /// What a robot that balances by itself would be asked for.
    pub head: [f32; 4],
    pub body: [f32; 3],
}

/// A longest stretch of time.
#[derive(Clone, Copy, Default)]
struct Stretch {
    now: u32,
    most: u32,
}

impl Stretch {
    fn count(&mut self, is: bool) {
        self.now = if is { self.now + 1 } else { 0 };
        self.most = self.most.max(self.now);
    }

    fn seconds(self) -> f32 {
        self.most as f32 * STEP as f32
    }
}

/// A duck to try things on.
pub struct Rig {
    pristine: Simulator,
    sim: Simulator,
}

impl Rig {
    pub fn new() -> Self {
        let pristine = alpha::init_sim(Physics::default());
        Self { sim: pristine.clone(), pristine }
    }

    /// Stands the duck up as the trial wants it.
    fn place(&mut self, trial: &Trial) {
        self.sim.clone_from(&self.pristine);
        let sim = &mut self.sim;
        sim.physics = trial.physics;
        let [(sr, cr), (sp, cp)] = trial.lean.map(|lean| (lean / 2.).sin_cos());
        sim.quat_wxyz = [cr * cp, sr * cp, cr * sp, -sr * sp];
        let lowest = sim.foot_contacts().iter().fold(f64::MAX, |low, foot| low.min(foot.point[2]));
        sim.position[2] -= lowest;
    }

    /// One try, and its frames if `tape` is there. Without that, nothing is allocated.
    pub fn run(&mut self, program: &Program, packed: &[i16], trial: &Trial, mut tape: Option<&mut Vec<Frame>>) -> Outcome {
        self.place(trial);
        let mut values = [0.; MOST_PARAMS];
        program.values_into(packed, &mut values);
        let sim = &mut self.sim;
        let mut vm = Vm::default();
        let (mut stood, mut yaw, mut heading) = (0., 0f32, 0f32);
        let (mut air, mut edge, mut single, mut high) = (Stretch::default(), Stretch::default(), Stretch::default(), 0f64);
        let (mut leant, mut moved, mut firm, mut rough) = (0f32, 0f32, 0f32, 0f32);
        let (mut ticks, mut rested, mut fell) = (0, 0, false);
        let (mut felt, mut before, mut sent) = (Obs::default(), 0f32, None::<[f32; JOINTS]>);
        for tick in 0..SETTLE + MOST_TICKS + REST {
            let imu = sim.imu();
            let [roll, pitch, looks] = roll_pitch_yaw(imu.quat_wxyz);
            let turned = looks - heading;
            (heading, yaw) = (looks, yaw + turned.sin().atan2(turned.cos()));
            if tick <= SETTLE {
                (stood, yaw) = (sim.position[2], 0.);
            }
            let lean = tilt(imu.quat_wxyz);
            let now = Obs {
                tilt: lean, pitch, roll, yaw, pitch_rate: imu.gyro_rad_s[1], roll_rate: imu.gyro_rad_s[0],
                height: (sim.position[2] - stood) as f32, speed: sim.velocity[0].hypot(sim.velocity[1]) as f32,
                feet: sim.foot_loads().map(|load| load > LOAD_N), fallen: lean > 0.8 || lean > 0.3 && sim.position[2] < 0.06,
            };
            let obs = if trial.is_late && tick > 0 { felt } else { now };
            felt = now;
            let goals = if tick < SETTLE {
                vm.mover.rest();
                vm.mover.step(&obs)
            } else {
                vm.step(program, &values, &obs)
            };
            if let Some(tape) = tape.as_deref_mut().filter(|_| tick >= SETTLE) {
                tape.push(Frame {
                    poses: sim.link_poses(), feet: sim.foot_contacts(), com: sim.com_world(), used: vm.used, line: vm.line,
                    head: goals.head, body: goals.body,
                });
            }
            if now.fallen || vm.progress == Progress::Aborted {
                fell = true;
                break;
            }
            match vm.progress {
                _ if tick < SETTLE => {}
                Progress::Done => {
                    // Straight, still and on both feet.
                    firm += (1. - lean / 0.35).max(0.) * (1. - now.speed / 0.15).max(0.) * f32::from(now.feet == [true; 2]);
                    rested += 1;
                    if rested >= REST {
                        break;
                    }
                }
                Progress::Runs if ticks < MOST_TICKS => {
                    ticks += 1;
                    leant = leant.max(lean);
                    moved += (now.height - before).abs();
                }
                // It goes on for ever, or hangs.
                _ => break,
            }
            before = now.height;
            if let (Some(last), Some(goals)) = (sent, goals.joints) {
                rough += last.iter().zip(goals).map(|(last, goal)| (last - goal).abs()).sum::<f32>() / (JOINTS as f32 * MOST_TURN);
            }
            sent = goals.joints;
            let drives = trial.drives(&goals);
            for _ in 0..SUBSTEPS {
                sim.step(&drives);
                if tick < SETTLE {
                    continue;
                }
                let feet = sim.foot_contacts();
                let lowest = |feet: &[FootContact]| feet.iter().fold(f64::MAX, |low, foot| low.min(foot.point[2]));
                let low = [lowest(&feet[..4]), lowest(&feet[4..])];
                let bear = |corners: [usize; 4]| corners.iter().any(|corner| feet[*corner].force[2] > 0.);
                let bears = sim.foot_loads().map(|load| load > LOAD_N);
                high = high.max(low[0].min(low[1]));
                air.count(low[0] > 0. && low[1] > 0.);
                edge.count(bears == [true; 2] && bear([0, 1, 4, 5]) != bear([2, 3, 6, 7]));
                single.count(bears[0] != bears[1] && low[0].max(low[1]) > LIFT_M);
            }
        }
        let finished = !fell && rested >= REST;
        let mut terms = [0.; TERMS];
        for (term, value) in [
            (Term::Height, high as f32 * 100.), (Term::AirTime, air.seconds() * 10.), (Term::YawDeg, yaw.to_degrees()), (Term::ManualHold, edge.seconds()),
            (Term::OneFootHold, single.seconds()), (Term::LeanDeg, leant.to_degrees()), (Term::Bounce, moved * 100.), (Term::Fall, f32::from(fell)),
            (Term::Stability, if finished { firm / REST as f32 } else { 0. }), (Term::Smoothness, if finished { (1. - 4. * rough / ticks.max(1) as f32).max(0.) } else { 0. }),
        ] {
            terms[term as usize] = value;
        }
        let score = terms.iter().zip(program.weights).map(|(term, weight)| term * weight).sum();
        Outcome { score, terms, fell, finished }
    }
}

/// The candidates of one generation, and the trials that each of them meets.
struct Round {
    program: Arc<Program>,
    trials: Vec<Trial>,
    /// The candidates' numbers, one set after the other.
    packed: Vec<i16>,
    candidates: usize,
    /// The next episode that nobody has taken.
    next: AtomicUsize,
}

impl Round {
    fn candidate(&self, i: usize) -> &[i16] {
        let count = self.program.params.len();
        &self.packed[i * count..(i + 1) * count]
    }
}

/// A thread's answers: which episode, and how it went. The list goes back and forth.
type Answers = Vec<(u32, Outcome)>;

struct Hand {
    rounds: SyncSender<(Arc<Round>, Answers)>,
    answers: Receiver<Answers>,
    spare: Answers,
}

/// Starts a thread of that name; where none can start, it says why.
pub type Spawn<'a> = dyn FnMut(&str, Box<dyn FnOnce() + Send>) -> Result<(), String> + 'a;

/// Threads that try candidates. They wait between rounds and end with the pool.
pub struct Pool {
    hands: Vec<Hand>,
    rig: Rig,
    outcomes: Vec<Outcome>,
}

impl Pool {
    /// `helpers` threads beside the one that calls; it works too.
    pub fn new(helpers: usize, spawn: &mut Spawn) -> Self {
        let mut hands = Vec::with_capacity(helpers);
        for i in 0..helpers {
            let (rounds, taken) = sync_channel::<(Arc<Round>, Answers)>(1);
            let (given, answers) = sync_channel(1);
            let run = Box::new(move || {
                let mut rig = Rig::new();
                while let Ok((round, mut out)) = taken.recv() {
                    work(&mut rig, &round, &mut out);
                    // The round goes before its answers: whoever made it takes it back.
                    drop(round);
                    if given.send(out).is_err() {
                        return;
                    }
                }
            });
            // With fewer threads it only takes longer.
            if spawn(&format!("duck-trainer-{i}"), run).is_err() {
                break;
            }
            hands.push(Hand { rounds, answers, spare: Answers::new() });
        }
        Self { hands, rig: Rig::new(), outcomes: Vec::new() }
    }

    /// Tries every candidate of the round in every one of its trials. The outcomes are in that order.
    fn run(&mut self, round: &mut Arc<Round>) -> &[Outcome] {
        let episodes = round.candidates * round.trials.len();
        round.next.store(0, Ordering::Relaxed);
        self.outcomes.clear();
        self.outcomes.resize(episodes, Outcome::default());
        for hand in &mut self.hands {
            let mut out = std::mem::take(&mut hand.spare);
            out.clear();
            // A thread that is gone leaves its share to the others.
            _ = hand.rounds.send((round.clone(), out));
        }
        let mut own = Answers::new();
        work(&mut self.rig, round, &mut own);
        for (i, outcome) in own {
            self.outcomes[i as usize] = outcome;
        }
        for hand in &mut self.hands {
            if let Ok(out) = hand.answers.recv() {
                for (i, outcome) in &out {
                    self.outcomes[*i as usize] = *outcome;
                }
                hand.spare = out;
            }
        }
        &self.outcomes
    }
}

fn work(rig: &mut Rig, round: &Round, out: &mut Answers) {
    let trials = round.trials.len();
    loop {
        let i = round.next.fetch_add(1, Ordering::Relaxed);
        if i >= round.candidates * trials {
            return;
        }
        out.push((i as u32, rig.run(&round.program, round.candidate(i / trials), &round.trials[i % trials], None)));
    }
}

/// What a candidate is worth over its trials: half the mean and half the worst, so that one lucky
/// floor does not carry it.
fn worth(outcomes: &[Outcome]) -> f32 {
    let (sum, worst) = outcomes.iter().fold((0., f32::MAX), |(sum, worst): (f32, f32), outcome| (sum + outcome.score, worst.min(outcome.score)));
    0.5 * (sum / outcomes.len() as f32) + 0.5 * worst
}

/// The search for one script's numbers.
pub struct Learner {
    round: Arc<Round>,
    rng: Rng,
    /// The cloud: its middle, how wide it is in each number, and its overall width. Numbers are places
    /// between a parameter's lowest and highest, from 0 to 1.
    mean: Vec<f32>,
    wide: Vec<f32>,
    sigma: f32,
    path_wide: Vec<f32>,
    path_sigma: Vec<f32>,
    cloud: usize,
    places: Vec<f32>,
    order: Vec<(f32, usize)>,
    pub best: Vec<i16>,
    /// The best set in the nominal trial, and its worth over all trials.
    pub outcome: Outcome,
    pub score: f32,
    /// The worth of the script as it was written.
    pub first: f32,
    /// How far each number of the best set is turned to polish it, and which one is next.
    turns: Vec<f32>,
    turn: usize,
    pub generation: u32,
    pub episodes: u64,
    /// Generations since the last better set.
    pub stale: u32,
}

impl Learner {
    /// Begins with the numbers in `from`. `varies`: it also meets other floors, gears and batteries.
    pub fn new(program: Arc<Program>, from: &[i16], seed: u64, varies: bool, pool: &mut Pool) -> Self {
        let mut rng = Rng::new(seed);
        let trials: Vec<_> = std::iter::once(Trial::nominal()).chain((0..if varies { TRAINED_ON } else { 0 }).map(|_| Trial::hard(&mut rng))).collect();
        let count = program.params.len();
        let mut round = Arc::new(Round { trials, packed: from.to_vec(), candidates: 1, next: AtomicUsize::new(0), program });
        let outcomes = pool.run(&mut round);
        let (outcome, score, episodes) = (outcomes[0], worth(outcomes), outcomes.len() as u64);
        let mean = round.program.params.iter().zip(from).map(|(param, packed)| param.share(*packed)).collect();
        Self {
            round, rng, mean, wide: vec![1.; count], sigma: 0.25, path_wide: vec![0.; count], path_sigma: vec![0.; count],
            // The usual size, doubled: the scores have cliffs, where the duck falls.
            cloud: 2 * (4 + (3. * (count.max(1) as f32).ln()) as usize), places: Vec::new(), order: Vec::new(), best: from.to_vec(), outcome, score, first: score,
            turns: vec![0.1; count], turn: 0, generation: 0, episodes, stale: 0,
        }
    }

    pub fn program(&self) -> &Arc<Program> {
        &self.round.program
    }

    /// Nothing was found for so long that nothing will be.
    pub fn is_settled(&self) -> bool {
        self.best.is_empty() || self.stale >= 120
    }

    /// Tries one generation. Returns whether it found a better set.
    pub fn generation(&mut self, pool: &mut Pool) -> bool {
        let count = self.best.len();
        if count == 0 {
            return false;
        }
        if self.stale > 0 && self.stale % 30 == 0 {
            // Around the best set again, with a cloud as wide as at first and then ever smaller.
            for (mean, (param, packed)) in self.mean.iter_mut().zip(self.round.program.params.iter().zip(&self.best)) {
                *mean = param.share(*packed);
            }
            self.sigma = 0.25 / (self.stale / 30) as f32;
            self.wide.fill(1.);
            self.path_wide.fill(0.);
            self.path_sigma.fill(0.);
        }
        let polish = POLISH.min(count);
        let turned: [(usize, f32); POLISH] = std::array::from_fn(|i| {
            // Each number is turned up and down, one after the other.
            let at = (self.turn + i) / 2 % count;
            (at, if (self.turn + i) % 2 == 0 { self.turns[at] } else { -self.turns[at] })
        });
        let round = Arc::get_mut(&mut self.round).expect("the threads have given the last round back");
        self.places.clear();
        round.packed.clear();
        for _ in 0..self.cloud {
            for i in 0..count {
                let mut place = self.mean[i] + self.sigma * self.wide[i] * self.rng.normal();
                // Back from the edge, as from a mirror.
                place = if place < 0. { -place } else if place > 1. { 2. - place } else { place }.clamp(0., 1.);
                self.places.push(place);
                round.packed.push(round.program.params[i].pack_share(place));
            }
        }
        for (at, by) in &turned[..polish] {
            for (i, packed) in self.best.iter().enumerate() {
                let param = &round.program.params[i];
                round.packed.push(if i == *at { param.pack_share(param.share(*packed) + by) } else { *packed });
            }
        }
        round.candidates = self.cloud + polish;
        let trials = round.trials.len();
        let outcomes = pool.run(&mut self.round);
        self.episodes += outcomes.len() as u64;
        self.generation += 1;
        self.order.clear();
        self.order.extend(outcomes.chunks(trials).enumerate().map(|(i, tries)| (worth(tries), i)));
        // The first of equals, whatever the order of the threads.
        let (score, winner) = self.order.iter().fold((f32::MIN, 0), |best, next| if next.0 > best.0 { *next } else { best });
        let outcome = outcomes[winner * trials];
        for (i, (at, _)) in turned[..polish].iter().enumerate() {
            let (is_better, is_second) = (self.order[self.cloud + i].0 > self.score, (self.turn + i) % 2 == 1);
            if is_better {
                self.turns[*at] = (self.turns[*at] * 1.6).min(0.3);
            } else if is_second {
                self.turns[*at] = (self.turns[*at] * 0.6).max(0.002);
            }
        }
        self.turn = (self.turn + polish) % (2 * count);
        self.order.truncate(self.cloud);
        self.order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        self.move_cloud(count);
        let is_better = score > self.score;
        if is_better {
            self.best.clear();
            self.best.extend_from_slice(self.round.candidate(winner));
            (self.score, self.outcome, self.stale) = (score, outcome, 0);
        } else {
            self.stale += 1;
        }
        is_better
    }

    /// Moves the cloud to its better half, and fits its width to where that lies.
    fn move_cloud(&mut self, count: usize) {
        let parents = self.cloud / 2;
        let weight = |rank: usize| ((parents as f32 + 0.5).ln() - (rank as f32 + 1.).ln()).max(0.);
        let (sum, squares) = (0..parents).fold((0., 0.), |(sum, squares), rank| (sum + weight(rank), squares + weight(rank).powi(2)));
        let (n, mass) = (count as f32, sum * sum / squares);
        let learns_sigma = (mass + 2.) / (n + mass + 5.);
        let learns_path = (4. + mass / n) / (n + 4. + 2. * mass / n);
        let one = 2. / ((n + 1.3).powi(2) + mass);
        // A diagonal alone is learned faster than a whole matrix.
        let faster = (n + 2.) / 3.;
        let (one, all) = ((one * faster).min(0.5), (2. * (mass - 2. + 1. / mass) / ((n + 2.).powi(2) + mass) * faster).min(0.5));
        let damps = 1. + learns_sigma + 2. * (((mass - 1.) / (n + 1.)).sqrt() - 1.).max(0.);
        let expected = n.sqrt() * (1. - 1. / (4. * n) + 1. / (21. * n * n));
        let mut length = 0.;
        for i in 0..count {
            let (old, wide) = (self.mean[i], self.wide[i]);
            let place = |rank: usize| self.places[self.order[rank].1 * count + i];
            let new = (0..parents).map(|rank| weight(rank) / sum * place(rank)).sum::<f32>();
            let spread = (0..parents).map(|rank| weight(rank) / sum * ((place(rank) - old) / self.sigma).powi(2)).sum::<f32>();
            let step = (new - old) / self.sigma;
            self.path_sigma[i] = (1. - learns_sigma) * self.path_sigma[i] + (learns_sigma * (2. - learns_sigma) * mass).sqrt() * step / wide;
            self.path_wide[i] = (1. - learns_path) * self.path_wide[i] + (learns_path * (2. - learns_path) * mass).sqrt() * step;
            let square = (1. - one - all).max(0.) * wide * wide + one * self.path_wide[i].powi(2) + all * spread;
            self.wide[i] = square.sqrt().clamp(0.02, 4.);
            self.mean[i] = new;
            length += self.path_sigma[i].powi(2);
        }
        self.sigma = (self.sigma * (learns_sigma / damps * (length.sqrt() / expected - 1.)).exp()).clamp(0.004, 0.4);
    }
}

/// What a behavior was seen to do: once as it is shown, and in trials that training never met.
#[derive(Clone, Debug)]
pub struct Proof {
    pub outcome: Outcome,
    pub tape: Vec<Frame>,
    /// Of [`GATE`] randomized tries, how many it came through with its trick done.
    pub passed: usize,
}

impl Proof {
    /// It passes where the duck stands after the whole script, and gets half of what the trick is paid
    /// for nominally.
    pub fn of(program: &Arc<Program>, packed: &[i16], pool: &mut Pool) -> Self {
        let mut tape = Vec::with_capacity(256);
        let outcome = pool.rig.run(program, packed, &Trial::nominal(), Some(&mut tape));
        // Far from any seed of a search.
        let mut rng = Rng::new(0x6174_6520_6f66_2045);
        let trials = (0..GATE).map(|_| Trial::random(&mut rng)).collect();
        let mut round = Arc::new(Round { program: program.clone(), trials, packed: packed.to_vec(), candidates: 1, next: AtomicUsize::new(0) });
        let needs = 0.5 * outcome.gain(program);
        let passed = pool.run(&mut round).iter().filter(|outcome| outcome.finished && outcome.gain(program) >= needs).count();
        Self { outcome, tape, passed: if outcome.finished { passed } else { 0 } }
    }

    pub fn is_ready(&self) -> bool {
        self.passed >= GATE_NEEDS
    }
}
