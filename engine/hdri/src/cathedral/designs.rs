//! The designed windows' stained glass (glass.rs `Palette::Designed`): abstract designs generated from a window's
//! seed and its outline, each a LEAD NETWORK whose cells are the glass pieces, coloured by a field of the design,
//! then glazed, painted and aged piece by piece (stained.rs `glaze`). The designs, in the window's own frame (metres,
//! `x` across from the axis, `y` up from the springing), so a design runs across the mullions and into the tracery as
//! a glazier sets out one picture over a whole window:
//! - `Tree`: a tree of life against a sun, set out on the window's lights as his trees fill their frames (his 9 and
//!   11): a broad trunk (an eighth of the window across) bent in a slow S, flaring at its foot into broad roots, its
//!   bark in strips wound round it, forking a little under half way up the lights into three or four limbs whose
//!   outer ones sweep out nearly level across the lights before they rise; the crown from just under the fork over
//!   the lights' upper half and the whole head, the sun low behind the tree at or under the fork. The limbs grown by
//!   a branching rule (each limb splits in two or three, thinner by Leonardo's rule, shorter, bent by gravity and by
//!   the hand, turned along the crown's rim, a thinner one stopping where the crown is already full or at its rim),
//!   drawn as bands of glass wrapped in lead, each strip long along its limb and cut at its own places, the limbs
//!   under a seventh of the trunk's width a dark network of lead and navy glass painted near opaque over the crown, a
//!   twig now and then a lead running on into the leaves; no iron across its lights (his show none); the
//!   crown many leaves in clusters at the ends of the limbs (his 9 and 11): pointed ovals a twenty-fifth of the window
//!   long (18 to 42 cm), a leaf on along a twig's end and pairs back along it fanned out, each cluster hung from the
//!   limb nearest it on a twig of lead, laid edge over edge but never one deep over another, a third cut down their
//!   midribs into two glasses and the rest with the vein painted; a cluster's leaves of one family of glass, the
//!   clusters gold round the sun, ambers and rubies over most of the crown and cool more often toward its edge; the
//!   sky between the clusters and behind laid in rings of
//!   pieces round the sun, a few warm rings at it and the sky's blues deepening away (his trees burn against a blue
//!   sky, so the window's light is red and blue, not gold); a ground of hills in rows of greens. Its leads are bold,
//!   and only the sun and the sky's rings round it are cut from pale sheets (the leaves there are thinner sheets of
//!   their own warm glass).
//! - `Rose`: a rose or mandala with n-fold symmetry only where the opening is round: over a round window, and in each
//!   round opening of the tracery its own small one; a lancet never takes one (his words: the cropped circles side by
//!   side are rejected), so the lights of every other window take the quarries or the flowing lines, by its seed. A
//!   rose is rings of petals (each cut in two down its middle and across along a curve), roundels with a jewel,
//!   small jewels and plain pieces, each ring its own count (a multiple of the symmetry, doubled outward so no piece
//!   is more than a hand round the ring; past a metre the plain rings' pieces grow longer along the radius with the
//!   rings' width), the outer rings broad and plain.
//! - `Shards`: a shard mosaic radiating from a centre of light, over a round window only (a window's lights take
//!   the quarries or the flowing lines, the aisles' too): a sun of a few white and gold pieces, then cells of a
//!   jittered lattice in log-polar space (so they radiate, long along the radius, and grow outward, 8 to 16 cm
//!   across, their count round doubling at a lead ring each time they would pass 16 cm), the larger ones split again
//!   by a line, a few long leads radiating across them.
//! - `Quarries`: each light cut into panels about twice as tall as it is wide, each framed by a border of small deep
//!   rectangles, two long pointed hexagons across inside it (side by side with small diamonds where four points meet,
//!   or staggered), 1.9 times as tall as wide, most panes pale weathered forest glass, each light leaning to its own
//!   tint, two in five panes the tint's deeper glass, the diamonds jewels, a T-bar only at the panels' joints (his 14).
//! - `Leaves`: flowing lines in each light (his 15): three curves sweeping up it on waves of their own, flames
//!   peeling off them at their own heights and lengths, the strips between cut by short slanting leads at their own
//!   heights; ruby to gold flames, a ground of blues, teals and greens, no pale glass, bold leads, no iron across.
//! - Each round opening of the tracery in a window laid out light by light: a small rose of its own whose leads are
//!   the zero crossings of a field of petalled rings (`ripple_at`), its pieces pale white and pink from a cosine
//!   palette read once a piece.
//!
//! The rose's and the shards' glass comes from one colour field over the design (`field`): warm round its light and
//! cooling outward, flowing across the window in slow tongues and patches, each piece a neighbouring hue of its
//! neighbours', so no ring or band is one glass (his mandalas, measured: a ring's hues spread 60 to 120 degrees).
//! Every piece is one glass: a design's colour field is read at the piece (its site, its ring's middle, its band's),
//! never at the point, so a colour changes only under a lead (within it the sheet itself is streaked with a second
//! glass, stained.rs `glass_texture`); and its sheet paler the nearer it lies to the design's
//! light (the tree's sun, the rose's heart, the shards' centre, the flames' tops), so a window glows from its light
//! out. The designs laid out light by light fill each of the tracery's circles with a small rose of its own.
//!
//! Read near (under `NEAR` of footprint) a point is its piece, glazed and aged, its leads and the iron across its light
//! filtered over the footprint; past `FAR` it is the window's mip, built from near reads (four a 4 cm cell, each
//! filtered over 2 cm) when the window is first read, so a far window is its mosaic's mean and nothing sparkles.
//!
//! Cost: dealing a window is its design's setting out (the tree's growth: 300 to 3,500 limbs, as many as its
//! branching rule and the crown's room give) and a 4 cm grid of four near reads a cell with the mip's halvings: 20 to
//! 100 ms for a clerestory window on one thread, once, on a worker. A near read is 1.2 to 1.9 us (glassmean, one
//! thread): one design's cell tests (the tree's limbs in its 20 cm grid cell, a few to a few tens) and about twenty
//! value-noise reads; a far read two bilinear reads.

use super::glass::armature;
use super::stained::*;
use super::tracery::{apex, Motif, Part, Window};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// A designed window's design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Design {
    Tree,
    Rose,
    Shards,
    Quarries,
    Leaves,
}

impl Design {
    pub const ALL: [Design; 5] = [Design::Tree, Design::Rose, Design::Shards, Design::Quarries, Design::Leaves];

    pub fn name(self) -> &'static str {
        match self {
            Design::Tree => "tree",
            Design::Rose => "rose",
            Design::Shards => "shards",
            Design::Quarries => "quarries",
            Design::Leaves => "leaves",
        }
    }
}

/// What a point of a design lies in: its glass, its piece, the distance to the nearest lead (m), the design's trace
/// paint over it, a factor on its matt and how near the design's light the piece lies (1 at it, 0 far: its sheet
/// paler toward it, stained.rs `glaze`).
#[derive(Clone, Copy)]
struct Piece {
    key: Key,
    id: i64,
    lead: f32,
    /// How much broader than the design's came its nearest lead is drawn, either side (m); `lead` is the distance to
    /// that lead's middle line, so a far read's footprint covers as much of it as the near reads under it do.
    wide: f32,
    trace: f32,
    matt: f32,
    light: f32,
    /// Whether later glaziers' odd pieces (a neighbouring sheet, a wrong colour put back) may turn up in it: not in the
    /// flowing lines, whose long flames are one glass each and whose ground has no pale piece (stained.rs `glaze`).
    odd: bool,
}

/// The light a piece lies in where its design has no light of its own.
const DIM: f32 = 0.3;

fn piece(key: Key, id: i64, lead: f32) -> Piece {
    Piece { key, id, lead, wide: 0.0, trace: 0.0, matt: 1.0, light: DIM, odd: true }
}

/// A key from a list along a field `t` (0 to 1), a piece's hash `h` spreading it `spread` of the list either way.
fn along(keys: &[Key], t: f32, h: f32, spread: f32) -> Key {
    let n = keys.len() as f32;
    keys[((t + spread * (h - 0.5)) * n).floor().clamp(0.0, n - 1.0) as usize]
}

/// The warm glass of the colour field, from the gold round a design's light through the oranges to the deep reds at
/// its edge, and the cool, its families in hue order (the greens through the blues to the violets); deep pot metal all
/// (the pale glass comes in round the light, stained.rs `paler`, and as the jewels' accents), as his are.
const WARM_FIELD: [Key; 8] = [STAIN, GOLD, AMBER, AMBER, RUBYP, RUBY, MURREY, RUBYD];
const COOL_FIELD: [Key; 7] = [GREEN, TEAL, BLUEL, BLUE, BLUED, VIOLET, MURREY];

/// The glass of a piece from the design's colour field, as a glazier of his pictures sets out a window: the colour
/// flows across the whole design, warm round its light and cooling outward, and no ring or band is one glass. `t` is
/// how far the piece lies from the design's light (0 at it, 1 at its edge), (`x`, `y`) its site (m), `group` the shape
/// it is cut from (a petal, a sector of a ring, a shard's cell) and `id` it. Two slow fields over the window (a metre
/// and a half or two across) carry where the warm glass reaches out from the light in tongues and which cool family
/// lies where (teals and greens here, blues and violets there); the shape takes warm or cool glass as one, so a petal
/// or a sector reads as one form, and each of its pieces a neighbouring glass of the shape's. Measured on his mandalas
/// and trees (stage 9, measure.py): the hue of the pieces in one ring round the light spreads 60 to 120 degrees past a
/// warm heart of 10 to 25, and the warm share falls from about nine tenths at the light to a fifth or two at the edge.
fn field(t: f32, x: f32, y: f32, group: i64, id: i64, seed: i64) -> Key {
    let n1 = vnoise(x * 0.65 + 3.1, y * 0.65, seed + 201);
    let n2 = vnoise(x * 0.5, y * 0.5 + 7.7, seed + 202);
    let (g1, g2, g3, h3) = (hash3(group, 41, seed), hash3(group, 42, seed), hash3(group, 44, seed), hash3(id, 43, seed));
    let w = (t + 0.4 * (n1 - 0.5) + 0.16 * (g1 - 0.5)).clamp(0.0, 1.0);
    let warm = 0.2 + 0.78 * (1.0 - sstep(0.15, 0.62, w));
    // the shape's place along its family's list, its pieces a glass either way of it
    if g2 < warm {
        along(&WARM_FIELD, 0.1 + 1.1 * w + 0.25 * (g3 - 0.5), h3, 0.3)
    } else {
        along(&COOL_FIELD, 0.7 * n2 + 0.45 * w - 0.12 + 0.3 * (g3 - 0.5), h3, 0.3)
    }
}

/// A point's distance to a segment (m), how far along the segment its nearest point lies (0 to 1), and the offset
/// from that point to it.
fn seg(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32, [f32; 2]) {
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let (px, py) = (p[0] - a[0], p[1] - a[1]);
    let l2 = ex * ex + ey * ey + 1.0e-12;
    let t = ((px * ex + py * ey) / l2).clamp(0.0, 1.0);
    let q = [px - ex * t, py - ey * t];
    ((q[0] * q[0] + q[1] * q[1]).sqrt(), t, q)
}

// ---------------------------------------------------------------- the tree of life

/// A limb: a tapering band from `a` (radius `ra`) to `b` (`rb`); its branch's id, its length along the branch to `a`,
/// whether it starts a branch (its start is drawn) and whether it ends one (its end is). A lead-only twig has no
/// radius.
#[derive(Clone, Copy, Debug)]
struct Limb {
    a: [f32; 2],
    b: [f32; 2],
    ra: f32,
    rb: f32,
    branch: u32,
    s0: f32,
    root: bool,
    tip: bool,
    /// The trunk's twist (radians a metre along it, 0 elsewhere): its strips of bark run round it as a helix.
    twist: f32,
    /// Whether it is bark glass however thin (the trunk and its roots), not the crown's dark network.
    bark: bool,
    /// How far along it (0 to 1) it lies inside the bough it grows from: its outline is drawn only past that (a shoot
    /// from a bough's middle line drew its outline across the bough's glass as a V of lead).
    from: f32,
}

#[derive(Clone, Debug, Default)]
struct Tree {
    limbs: Vec<Limb>,
    /// The limbs within reach of each 20 cm cell over the window (start offsets into `list`).
    x0: f32,
    y0: f32,
    nx: usize,
    ny: usize,
    start: Vec<u32>,
    list: Vec<u32>,
    sun: [f32; 2],
    sun_r: f32,
    /// The trunk's radius.
    r0: f32,
    /// The crown's leaves (`Leaf`), in the order they are laid (a later one over an earlier), and those within reach
    /// of each `GRID` cell (start offsets into `lleaves`, the same cells as the limbs').
    leaves: Vec<Leaf>,
    lstart: Vec<u32>,
    lleaves: Vec<u32>,
    /// The ground's line at x = 0 and its waves.
    ground: f32,
    wave: [f32; 3],
    bark: [Key; 3],
    warm: [Key; 7],
    cool: [Key; 5],
    reach: f32,
    /// How far the sky's rays turn round the sun (radians an e-fold out), along the tree's sweep.
    swirl: f32,
    /// How far out from the sun's rim the crown's warm glass runs from gold to red (m): a share of the lights' height,
    /// where most of the window's glass is.
    glow: f32,
}

const GRID: f32 = 0.2;
const R_MIN: f32 = 0.018;
/// A leaf's length: a share of the window's width, between a hand and the largest piece a glazier cuts (m); his 11's
/// leaves are about a thirty-fifth of the crown across, his 9's a twentieth.
const LEAF_LEN: (f32, f32, f32) = (0.04, 0.18, 0.42);

/// The narrowest gap of glass the crown's leaves leave between two leads (m); a narrower one is lead.
const SLIVER: f32 = 0.016;

/// A leaf of the crown: a pointed oval (two arcs meeting at its tip and its foot) `b` half long along `u` and `w` half
/// wide, bent a little (`bend`, in half widths at its tip), its glass and id, whether it is cut down its midrib into
/// two glasses, and how near the design's sun it lies (its sheet paler there).
#[derive(Clone, Copy, Debug)]
struct Leaf {
    c: [f32; 2],
    u: [f32; 2],
    b: f32,
    w: f32,
    bend: f32,
    key: Key,
    id: i64,
    split: bool,
    light: f32,
}

impl Leaf {
    /// The distance to its outline (under 0 inside) and the way across its midrib at a point.
    fn at(&self, p: [f32; 2]) -> (f32, f32) {
        let (dx, dy) = (p[0] - self.c[0], p[1] - self.c[1]);
        let x = dx * self.u[0] + dy * self.u[1];
        let t = (x / self.b).clamp(-1.0, 1.0);
        let y = -dx * self.u[1] + dy * self.u[0] - self.bend * self.w * t * t;
        // the two arcs, radius r, their middles d off the midrib on its other side (iq's vesica distance)
        let (b, w) = (self.b, self.w);
        let d = 0.5 * (b * b / w - w);
        let r = w + d;
        let (qx, qy) = (y.abs(), x.abs());
        let dist = if (qy - b) * d > qx * b { (qx * qx + (qy - b) * (qy - b)).sqrt() } else { ((qx + d) * (qx + d) + qy * qy).sqrt() - r };
        (dist, y)
    }
}
/// How much wider than the cames elsewhere the tree's leads are drawn (m either side): its outlines bold, as a tree
/// of life in glass is drawn.
const BOLD: f32 = 0.001;
/// The cells the crown's fullness is counted in (m).
const CROWD: f32 = 0.25;
/// The limbs drawn as the crown's dark network, as his trees of life draw them (a navy to black net over the leaves):
/// under `LIMB_LEAD` of the trunk's radius (and at least 3 cm) a limb is all lead, under `LIMB_PAINT` of it dark glass
/// painted near opaque; the trunk, its roots and the boughs over that are glass of the bark's colours, painted in
/// lines along and dark down their sides (his 11's limbs are bark to their thin branches).
const LIMB_LEAD: f32 = 0.07;
const LIMB_PAINT: f32 = 0.15;

impl Tree {
    fn new(win: &Window, rng: &mut Rng) -> Tree {
        let (l, b, r, t) = win.extent();
        let (w, h) = (r - l, t - b);
        let mut tr = Tree::default();
        // the trunk stands in a light near the axis, not behind a mullion
        let lights: Vec<(f32, f32)> = win.motifs().filter_map(|(m, _)| if let Motif::Light { cx, spring, .. } = m { Some((cx, spring)) } else { None }).collect();
        let xs: Vec<f32> = lights.iter().flat_map(|&(c, _)| [c, -c]).collect();
        // the lights' height to their springing: the tree is set out on them, as his trees fill their frames (a
        // window's head is mostly stone, its lights most of its glass)
        let ls = lights.iter().map(|&(_, s)| s - b).fold(0.0f32, f32::max).max(0.3 * h);
        let want = rng.uniform(-0.15, 0.15) * w;
        let xb = xs.iter().copied().min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs())).unwrap_or(want);
        tr.ground = b + rng.uniform(0.12, 0.16) * ls;
        // the hills' line: a swell of a fifth to a third of a metre on a wave of 2.6 to 4.5 m, so a light a metre wide sees
        // it rise or fall (3 % of the lights' height on a wave of 4 to 8 m read as a ruled line in every light)
        tr.wave = [rng.uniform(0.05, 0.08) * ls.min(4.5), rng.uniform(1.4, 2.4), rng.uniform(0.0, TAU)];
        // his trunks (9, 11): about an eighth of the frame across, flaring to two or three times that at the roots
        let r0 = (0.062 * w).clamp(0.11, 0.6);
        tr.r0 = r0;
        // his 11's bark: browns with rust and dark red strips; his 9's navy
        tr.bark = rng.pick(&[[BROWN, RUBYD, BROWN], [BLUED, VIOLET, BLUED], [BROWN, OLIVE, RUBYD], [BROWN, MURREY, BROWN]]);
        // the crown's warm glass from the gold at the sun through the oranges to the reds at its rim (his 11: a crown
        // of reds and oranges, gold only round the glow behind it), mostly the lighter rubies: a crown of deep ruby and
        // murrey lay three stops under its ambers, so the window's light was the ambers', which burned lemon, and its
        // reds read as dark gaps; the cool its greens, blues and violets, the lighter of them. The rim is ruby, never
        // murrey or the pink white: the field runs out to the list's end over the crown's upper half and the whole head
        // of a great window, so a murrey or pink end was most of the crown seen from the floor (violet 40 % of its
        // upper lights' glass, his 11's 12 %: the head read mauve and the reds pink, stage 13 N2)
        tr.warm = rng.pick(&[
            [GOLD, AMBER, AMBER, RUBYP, RUBYP, RUBY, RUBY],
            [GOLD, AMBER, RUBYP, RUBYP, RUBY, RUBYP, RUBY],
            [GOLD, GOLD, AMBER, RUBYP, RUBYP, RUBY, RUBY],
        ]);
        tr.cool = rng.pick(&[[LEAF, TEAL, BLUEL, AQUA, VIOLET], [GREEN, TEAL, BLUEL, VIOLET, BLUEL], [AQUA, BLUEL, VIOLET, TEAL, LEAF]]);

        // the trunk forks a little under half way up the lights, so its limbs sweep out across them and the crown
        // fills the lights' upper half and the whole head
        let trunk = rng.uniform(0.36, 0.44) * ls;
        let base = [xb, tr.ground - 0.03 * ls];
        let fork = base[1] + trunk;
        let crown_lo = fork - 0.12 * ls;
        let ry = 0.58 * (t - crown_lo);
        let crown = [0.3 * xb, crown_lo + ry, 0.66 * w, ry];
        let mut grow = Grow { limbs: Vec::new(), r0, branches: 0, crown, crowd: std::collections::HashMap::new() };
        // the trunk: bent in a slow S, leaning a little toward the axis, thinning a quarter to the fork and flaring at
        // its foot; its bark in strips wound round it (a twist of a turn every five to eight radii)
        let lean = -0.1 * xb.signum() * rng.random();
        let (amp, bends, phase) = (rng.uniform(0.3, 0.55) * r0, rng.uniform(0.8, 1.3), rng.uniform(0.0, TAU));
        let flare = rng.uniform(0.6, 0.9);
        let twist = rng.pick(&[-1.0, 1.0]) * TAU / (rng.uniform(10.0, 16.0) * r0);
        let at = |s: f32| [xb + lean * s + amp * ((PI * bends * s / trunk + phase).sin() - phase.sin()), base[1] + s];
        let girth = |s: f32| r0 * (1.0 - 0.22 * s / trunk) + flare * r0 * (-s / (0.3 * trunk)).exp();
        let id = grow.branches;
        grow.branches += 1;
        let steps = 14;
        // the length along the trunk to a step's start: its bark's helix and cuts run on across the joints (`drawn`
        // reads a point's way along a limb from its chord, so the steps' heights, shorter where the S leans, made
        // them jump at every joint)
        let mut along = 0.0f32;
        for k in 0..steps {
            // the steps closer at the foot, where the flare changes fast
            let (s0, s1) = (trunk * (k as f32 / steps as f32).powf(1.6), trunk * ((k + 1) as f32 / steps as f32).powf(1.6));
            let (pa, pb) = (at(s0), at(s1));
            grow.limbs.push(Limb { a: pa, b: pb, ra: girth(s0), rb: girth(s1), branch: id, s0: along, root: k == 0, tip: false, twist, bark: true, from: 0.0 });
            along += (pb[0] - pa[0]).hypot(pb[1] - pa[1]);
        }
        let top = at(trunk);
        let r_top = girth(trunk);
        // its crown: three or four limbs from the fork (Leonardo's rule: their areas the trunk's), the outer ones
        // sweeping out nearly level across the lights before they rise, as his trees' do, the middle ones up
        let n = 3 + (rng.random() < 0.5) as usize;
        let spread = rng.uniform(2.1, 2.5);
        for i in 0..n {
            let f = i as f32 / (n - 1) as f32 - 0.5;
            let outer = (2.0 * f).abs();
            let ang = 0.5 * PI - spread * f + rng.uniform(-0.1, 0.1) - lean;
            let rr = r_top / (n as f32).sqrt() * rng.uniform(0.92, 1.05);
            let len = (0.11 * (t - b) * (1.0 - outer) + 0.19 * w * outer) * rng.uniform(0.9, 1.1);
            grow.branch(rng, top, [ang.cos(), ang.sin()], len, rr, 0);
        }
        // the roots: four to six from the flared foot, out and down into the ground, glass of the bark's
        let nr = 4 + rng.below(3);
        for i in 0..nr {
            let f = i as f32 / (nr - 1) as f32 - 0.5;
            let side = if f < 0.0 { -1.0 } else { 1.0 };
            let ang = PI * (0.5 - 0.5 * side) - side * rng.uniform(0.3, 0.8) * (0.5 + f.abs());
            let a = [xb + 1.2 * r0 * f, tr.ground + 0.03 * ls];
            let len = rng.uniform(0.05, 0.09) * w * (0.6 + f.abs());
            let rr = rng.uniform(0.4, 0.55) * r0;
            grow.root(rng, a, [ang.cos(), ang.sin()], len, rr);
        }
        tr.limbs = grow.limbs;
        // the leaves fill the crown's ellipse a little past its limbs; the sun low behind the tree, at or a little
        // under its fork (his 11's glow behind the crown, his 9's sun beside the trunk), so the leaves round it burn
        let beside = rng.random() < 0.6;
        let sy = fork - rng.uniform(0.0, 0.18) * ls;
        tr.sun = if beside { [xb + rng.pick(&[-1.0, 1.0]) * rng.uniform(0.15, 0.24) * w, sy] } else { [top[0], sy] };
        tr.sun_r = rng.uniform(0.09, 0.12) * w.min(0.7 * h);
        tr.reach = (w * w + h * h).sqrt();
        let seed = rng.below(1 << 20) as i64;
        // (from the seed, not the dealer; the growth above, its shoots and taper, draws from the dealer, so the sun's
        // place and size and this seed differ from stage 12's for the same window)
        tr.glow = 0.55 * ls;
        tr.swirl = (0.3 + 0.2 * hash3(seed, 71, 0)) * if hash3(seed, 72, 0) < 0.5 { -1.0 } else { 1.0 };
        let (leaves, twigs) = tr.grow_leaves(rng, [crown[0], crown[1] + 0.02 * h, 1.06 * crown[2], 1.08 * crown[3]], (LEAF_LEN.0 * w).clamp(LEAF_LEN.1, LEAF_LEN.2), seed);
        tr.leaves = leaves;
        tr.limbs.extend(twigs);
        // the grid
        tr.x0 = l;
        tr.y0 = b;
        tr.nx = ((w / GRID).ceil() as usize).max(1);
        tr.ny = ((h / GRID).ceil() as usize).max(1);
        let mut cells = vec![Vec::new(); tr.nx * tr.ny];
        for (k, lm) in tr.limbs.iter().enumerate() {
            let m = lm.ra.max(lm.rb) + 0.03;
            let (i0, i1) = (((lm.a[0].min(lm.b[0]) - m - l) / GRID).floor().max(0.0) as usize, (((lm.a[0].max(lm.b[0]) + m - l) / GRID).floor().max(0.0) as usize).min(tr.nx - 1));
            let (j0, j1) = (((lm.a[1].min(lm.b[1]) - m - b) / GRID).floor().max(0.0) as usize, (((lm.a[1].max(lm.b[1]) + m - b) / GRID).floor().max(0.0) as usize).min(tr.ny - 1));
            for j in j0..=j1.max(j0) {
                for i in i0..=i1.max(i0) {
                    if i < tr.nx && j < tr.ny {
                        cells[j * tr.nx + i].push(k as u32);
                    }
                }
            }
        }
        for c in cells {
            tr.start.push(tr.list.len() as u32);
            tr.list.extend(c);
        }
        tr.start.push(tr.list.len() as u32);
        let mut cells = vec![Vec::new(); tr.nx * tr.ny];
        for (k, lf) in tr.leaves.iter().enumerate() {
            // listed wherever a point may lie within a sliver's width of it (`leaf_at`'s sliver rule reads only the
            // leaves its cell lists: with a centimetre's margin a gap's lead stepped along the cells' edges)
            let m = lf.b + SLIVER;
            let (i0, i1) = (((lf.c[0] - m - l) / GRID).floor().max(0.0) as usize, (((lf.c[0] + m - l) / GRID).floor().max(0.0) as usize).min(tr.nx - 1));
            let (j0, j1) = (((lf.c[1] - m - b) / GRID).floor().max(0.0) as usize, (((lf.c[1] + m - b) / GRID).floor().max(0.0) as usize).min(tr.ny - 1));
            for j in j0..=j1.max(j0) {
                for i in i0..=i1.max(i0) {
                    if i < tr.nx && j < tr.ny {
                        cells[j * tr.nx + i].push(k as u32);
                    }
                }
            }
        }
        for c in cells {
            tr.lstart.push(tr.lleaves.len() as u32);
            tr.lleaves.extend(c);
        }
        tr.lstart.push(tr.lleaves.len() as u32);
        tr
    }

    /// The crown's leaves, as his 9 and 11 lay them: in clusters at the ends of the limbs, over the crown's ellipse
    /// `crown` (middle, radii; its edge wavering), sites a leaf and a quarter apart on a jittered grid. Each cluster
    /// hangs from the limb nearest it, on a twig (a lead line) where it lies off the limb: a leaf on along the twig's
    /// end and pairs back along it, fanned out; its leaves of neighbouring glass (one family, each a step lighter or
    /// deeper), the clusters' glass a field over the crown (gold round the sun, ambers, oranges and rubies over most of
    /// it, now and then a cool cluster of greens and blues, more often far from the sun), the sky showing between the
    /// clusters. `len` is a leaf's length. The leaves, and the twigs to push to the limbs.
    fn grow_leaves(&self, rng: &mut Rng, crown: [f32; 4], len: f32, seed: i64) -> (Vec<Leaf>, Vec<Limb>) {
        let (sun, sun_r) = (self.sun, self.sun_r);
        let (warm, cool_keys) = (self.warm, self.cool);
        let mut out = Vec::new();
        let mut twigs = Vec::new();
        // the leaves laid so far, binned by where they lie in cells as wide as two of the largest half lengths, so a
        // new leaf is tested against every earlier one that can reach it (the last 400 laid were tested: a cluster
        // reaches back nearly three rows of sites, some 500 leaves in a great window, so a deep overlap got through)
        let cell = 1.15 * len;
        let bin = |c: [f32; 2]| ((c[0] / cell).floor() as i32, (c[1] / cell).floor() as i32);
        let mut bins: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let lay = |rng: &mut Rng, out: &mut Vec<Leaf>, bins: &mut HashMap<(i32, i32), Vec<u32>>, root: [f32; 2], ang: f32, scale: f32, cl: i64, base: f32, cool: bool| {
            let l = len * scale * rng.uniform(0.8, 1.15);
            let (b, w) = (0.5 * l, 0.5 * l * rng.uniform(0.36, 0.5));
            let u = [ang.cos(), ang.sin()];
            // the leaf grows from its foot on the twig, a little in from it
            let c = [root[0] + u[0] * 0.9 * b, root[1] + u[1] * 0.9 * b];
            let id = 100_000 + out.len() as i64;
            let sd = (c[0] - sun[0]).hypot(c[1] - sun[1]);
            let h = hash3(id, 24, cl);
            // a cluster's leaves its family's glass a step either way, and now and then a leaf of the cool glass among
            // the warm (his 9 and 11: a green, blue or violet leaf here and there in the reds)
            let key = if cool || hash3(id, 25, cl) < 0.07 { along(&cool_keys, if cool { base } else { h }, h, 0.3) } else { along(&warm, base, h, 0.3) };
            let near = (1.0 - (sd - sun_r) / (2.5 * sun_r)).clamp(0.0, 1.0);
            let leaf = Leaf { c, u, b, w, bend: rng.uniform(-0.6, 0.6), key, id, split: rng.random() < 0.3, light: DIM + (0.44 - DIM) * near };
            // leaves overlap at their tips and edges, never one deep over another: laid over half an earlier one,
            // it cut both into slivers between leads a centimetre apart (more lead than glass, and a far read that
            // let through 15 % more than the near)
            let (bx, by) = bin(c);
            let deep = (-1..=1).any(|j| {
                (-1..=1).any(|i| {
                    bins.get(&(bx + i, by + j)).is_some_and(|ks| {
                        ks.iter().any(|&k| {
                            let o: &Leaf = &out[k as usize];
                            (o.c[0] - c[0]).hypot(o.c[1] - c[1]) < o.b + b && (o.at(c).0 < -0.35 * o.w || leaf.at(o.c).0 < -0.35 * w)
                        })
                    })
                })
            });
            if !deep {
                bins.entry((bx, by)).or_default().push(out.len() as u32);
                out.push(leaf);
            }
        };
        // the clusters hang from the crown's thin network, as leaves grow on twigs: hung from the great limbs, their
        // twigs stood off the boughs as a comb of short stubs
        let crowned: Vec<&Limb> = self.limbs.iter().filter(|lm| !lm.bark && lm.ra < 1.3 * LIMB_PAINT * self.r0).collect();
        let step = 1.05 * len;
        let (nx, ny) = ((2.0 * crown[2] / step).ceil() as i64 + 1, (2.0 * crown[3] / step).ceil() as i64 + 1);
        let mut cluster = 0i64;
        // the twigs' feet, binned: the network's own twigs off its tips first, then one a cluster where no other foot lies
        // within seven tenths of a leaf (feet binned only by a cell each, a network's end with its own twig and the
        // clusters' twigs off the cells round it still fanned out of one point as a star of leads, stage 13's review)
        let fcell = 0.7 * len;
        let fbin = |q: [f32; 2]| ((q[0] / fcell).floor() as i32, (q[1] / fcell).floor() as i32);
        let mut feet: HashMap<(i32, i32), Vec<[f32; 2]>> = HashMap::new();
        for lm in self.limbs.iter().filter(|lm| lm.ra <= 0.0) {
            feet.entry(fbin(lm.a)).or_default().push(lm.a);
        }
        for j in 0..ny {
            for i in 0..nx {
                let site = [
                    crown[0] - crown[2] + (i as f32 + 0.5 * (j & 1) as f32 + 0.8 * (hash3(i, j, seed + 40) - 0.5)) * step,
                    crown[1] - crown[3] + (j as f32 * 0.87 + 0.8 * (hash3(i, j, seed + 41) - 0.5)) * step,
                ];
                let e = ((site[0] - crown[0]) / crown[2]).powi(2) + ((site[1] - crown[1]) / crown[3]).powi(2) + 0.35 * (vnoise(site[0] * 2.0, site[1] * 2.0, seed + 17) - 0.5);
                if e > 1.0 {
                    continue;
                }
                // the limb it hangs from: the nearest point of the crown's limbs
                let (mut best, mut q, mut dir) = (f32::MAX, site, [0.0f32, 1.0]);
                for lm in &crowned {
                    let (d, _, off) = seg(site, lm.a, lm.b);
                    if d < best {
                        let e = [lm.b[0] - lm.a[0], lm.b[1] - lm.a[1]];
                        let el = e[0].hypot(e[1]).max(1.0e-6);
                        (best, q, dir) = (d, [site[0] - off[0], site[1] - off[1]], [e[0] / el, e[1] / el]);
                    }
                }
                cluster += 1;
                // its twig: off the limb toward the site (along the limb's way where the site lies on it)
                let a0 = if best > 0.3 * len { (site[1] - q[1]).atan2(site[0] - q[0]) } else { dir[1].atan2(dir[0]) + rng.uniform(-0.8, 0.8) };
                let tl = best.max(0.6 * len);
                let foot = if best > 0.3 * len { q } else { [site[0] - a0.cos() * tl, site[1] - a0.sin() * tl] };
                let end = [foot[0] + a0.cos() * tl, foot[1] + a0.sin() * tl];
                // (a cluster further than a leaf and a half from the network hangs free: twigs of up to three leaves'
                // length, straight, crossed the crown as a scribble of lines)
                // one twig from a foot: the sites past a limb's end all lay nearest its end, and their twigs fanned out
                // of it as a star of leads (a knot of lead with lines radiating, at 4x)
                let fk = fbin(foot);
                let free = !(-1..=1).any(|j| (-1..=1).any(|i| feet.get(&(fk.0 + i, fk.1 + j)).is_some_and(|v| v.iter().any(|q| (q[0] - foot[0]).hypot(q[1] - foot[1]) < fcell))));
                if best > 0.6 * len && best < 1.6 * len && free {
                    feet.entry(fk).or_default().push(foot);
                    twigs.push(Limb { a: foot, b: end, ra: 0.0, rb: 0.0, branch: 900_000 + cluster as u32, s0: 0.0, root: false, tip: true, twist: 0.0, bark: false, from: 0.0 });
                }
                // how far out the cluster hangs from the sun's glow (0 at it, 1 `glow` out): measured on the lights,
                // where the glass is (on the window's diagonal, or on the crown's height with the head's stone, the
                // crown in the lights lay within a third of it and took the gold: a lemon crown from the floor)
                let f = (((site[0] - sun[0]).hypot(site[1] - sun[1]) - sun_r) / self.glow).clamp(0.0, 1.0);
                // cool clusters toward the crown's sides and foot, few in its upper half: his 11 is warm to its top (a
                // third of the head's clusters cool over the sky's cobalt read from the floor as a blue and violet
                // rose in the window's head, stage 12's review)
                let up = ((site[1] - crown[1]) / crown[3]).clamp(0.0, 1.0);
                let cool = hash3(cluster, 23, seed) < (0.06 + 0.16 * f) * (1.0 - 0.8 * up);
                // the warm clusters gold at the glow, orange round it, red over most of the crown and murrey at its rim,
                // in slow tongues (a field a metre and a half across) and each cluster a step its own
                let tongue = vnoise(site[0] * 0.6, site[1] * 0.6, seed + 18) - 0.5;
                let base = if cool { f } else { (0.04 + 1.05 * f + 0.35 * tongue + 0.2 * (hash3(cluster, 26, seed) - 0.5)).clamp(0.0, 1.0) };
                let a = a0 + rng.uniform(-0.25, 0.25);
                lay(rng, &mut out, &mut bins, end, a, 1.0, cluster, base, cool);
                let pairs = 2 + rng.below(3);
                for k in 1..=pairs {
                    let t = (0.5 * len * k as f32).min(tl);
                    let root = [end[0] - a0.cos() * t, end[1] - a0.sin() * t];
                    for side in [-1.0f32, 1.0] {
                        let a = a0 + side * rng.uniform(0.5, 1.1);
                        lay(rng, &mut out, &mut bins, root, a, 1.0 - 0.07 * k as f32, cluster, base, cool);
                    }
                }
            }
        }
        (out, twigs)
    }

    /// The crown's leaf at a point: the uppermost leaf it lies in, its lead the nearest of its own outline, its midrib
    /// where it is cut there and the outlines of the leaves laid over it; or the distance to the nearest leaf's outline.
    fn leaf_at(&self, p: [f32; 2], fw: f32) -> Result<Piece, f32> {
        let i = (((p[0] - self.x0) / GRID).floor().max(0.0) as usize).min(self.nx - 1);
        let j = (((p[1] - self.y0) / GRID).floor().max(0.0) as usize).min(self.ny - 1);
        let c = j * self.nx + i;
        let (mut over, mut next) = (1.0e3f32, 1.0e3f32);
        for &k in self.lleaves[self.lstart[c] as usize..self.lstart[c + 1] as usize].iter().rev() {
            let lf = &self.leaves[k as usize];
            let (d, across) = lf.at(p);
            if d < 0.0 {
                let side = (lf.split && across > 0.0) as i64;
                // a sliver of a leaf left between a leaf laid over it and its own outline is lead
                let lead = if over - d < SLIVER { 0.0 } else { over.min(-d).min(if lf.split { across.abs() } else { 1.0e3 }) };
                // a whole leaf has its midrib painted
                let vein = if lf.split { 0.0 } else { 0.6 * cover(across, 0.0012, fw) * sstep(0.1, 0.35, -d / lf.w) };
                return Ok(Piece { key: lf.key, id: 2 * lf.id + side, lead, wide: 0.0, trace: vein, matt: 0.9, light: lf.light, odd: true });
            }
            (over, next) = if d < over { (d, over) } else { (over, next.min(d)) };
        }
        // a glazier cuts no sliver of sky between two leaves narrower than `SLIVER`: the gap is lead (left as glass,
        // the far reads, whose footprint covers one lead, let through a tenth more than the near)
        Err(if over + next < SLIVER { 0.0 } else { over })
    }

    /// The sky's glass at a point, laid along the tree's own lines as his 9 lays it: round the sun a few rings of arcs,
    /// then rays, pieces long along the radius and radiating from the sun behind the crown, their count round doubling
    /// at a lead ring wherever they would grow past a quarter metre, turned a little round the sun along the tree's
    /// sweep (`swirl`), a few long leads running out along them; warm at the sun, its blues deepening away. (Rings 11
    /// cm wide cut every 15 cm read, a few metres out where the rings are nearly straight, as a grid of square tiles.)
    fn sky(&self, p: [f32; 2], seed: i64) -> Piece {
        let (dx, dy) = (p[0] - self.sun[0], p[1] - self.sun[1]);
        let r = dx.hypot(dy);
        let ang = dy.atan2(dx);
        if r < self.sun_r {
            // the sun: a disc in a few pieces of pale gold round a white heart
            if r < 0.45 * self.sun_r {
                return Piece { light: 1.0, ..piece(WHITE, 7, 0.45 * self.sun_r - r) };
            }
            let n = 7.0;
            let a = (ang / TAU * n + 0.3).rem_euclid(n);
            let k = a.floor();
            let lead = (r - 0.45 * self.sun_r).min(self.sun_r - r).min((0.5 - (a - k - 0.5).abs()) * TAU * r / n);
            return Piece { light: 1.0, ..piece(if (k as i64).rem_euclid(2) == 0 { YELLOW } else { STAIN }, 8 + k as i64, lead) };
        }
        // the rings round the sun: three bands of arcs, each cut every 20 to 30 cm round
        let ring_out = 2.1 * self.sun_r;
        if r < ring_out {
            let bw = (ring_out - self.sun_r) / 3.0;
            let wobble = 0.1 * bw * (vnoise(p[0] * 2.5, p[1] * 2.5, seed + 5) - 0.5);
            let q = ((r - self.sun_r + wobble) / bw).clamp(0.0, 2.999);
            let ring = q.floor();
            let rm = self.sun_r + (ring + 0.5) * bw;
            let n = (TAU * rm / (0.2 + 0.1 * hash3(ring as i64, 1, seed))).round().max(6.0);
            let a = (ang / TAU * n + hash3(ring as i64, 2, seed)).rem_euclid(n);
            let k = a.floor();
            let id = 1000 + ring as i64 * 4096 + (k as i64).rem_euclid(n as i64);
            let edge = if ring >= 2.0 { (ring_out - r).max(0.0) / bw } else { 1.0 - (q - ring) };
            let lead = ((q - ring).min(edge) * bw).min((0.5 - (a - k - 0.5).abs()) * TAU * r / n);
            // (no white: started at the old white and the pale stain, a large share of the inner ring's arcs clipped
            // white and cream round the sun, where his 11's glow is a warm gold; the disc keeps its white heart)
            let key = along(&[STAIN, GOLD, GOLD, AMBER, AMBER], ring / 3.0 + 0.1, hash3(id, 4, seed), 0.4);
            return Piece { light: 0.9 - 0.15 * ring, ..piece(key, id, lead) };
        }
        // the rays: strips running out from the sun, 12 cm round at the rings and widening outward (a third of a stop
        // wider for each doubling of the distance, so the far sky is laid in larger pieces as his are), their count
        // round doubling at a lead ring each time they would grow too wide, each strip cut across at its own places into
        // pieces one and a half to two and a half times as long as wide (a ray of glass, as his 9's sky: a jittered
        // lattice of cells read as crazy paving), the strips' leads wavering each its own way, and the rays turning
        // round the sun along the tree's sweep (straight, far out at the window's sides they lay as rows of bricks)
        let n0 = (TAU * ring_out / 0.12).round().max(8.0);
        let rr = r / ring_out;
        let lv = (rr.powf(0.65)).log2().floor().max(0.0);
        let n = n0 * lv.exp2();
        let a = TAU / n;
        // the rays snake: past the rings each one swings 18 cm to either side on a wave two metres or so long, the
        // neighbours in step, as his 9's sky curves round the tree in bands (turned only along the sweep, a ray turned
        // under a tenth of a radian across a light a few metres out: straight strips side by side, their cuts a
        // running bond, read as slanted rows of bricks, stage 13's review)
        let (bk, bph) = (TAU / (1.8 + 0.8 * hash3(seed, 73, 0)), TAU * hash3(seed, 74, 0) + 1.2 * ang.sin());
        let bs = sstep(ring_out, 2.5 * ring_out, r) * 0.18;
        let (bsin, bcos) = (r * bk + bph).sin_cos();
        let turn = ang + self.swirl * rr.ln() + bs * bsin / r;
        // how far the strips lean off the radius (r times turn's rate along it): the leads' widths across them
        let g = self.swirl + bs * (bk * bcos - bsin / r);
        let v = (turn / a).rem_euclid(n);
        let bnd = |j: f32| j + 0.35 * (vnoise(r * 2.2, j.rem_euclid(n) + 0.5, seed + 52 + lv as i64) - 0.5);
        let mut k = v.floor();
        if v < bnd(k) {
            k -= 1.0;
        } else if v >= bnd(k + 1.0) {
            k += 1.0;
        }
        let (lo, hi) = (bnd(k), bnd(k + 1.0));
        let across = a * r / (1.0 + g * g).sqrt();
        let edge = (v - lo).min(hi - v) * across;
        // the long leads radiating out are a few of the strips' own edges drawn bolder (the same edges at every level,
        // where a strip splits in two): laid as a lattice of their own, they crossed the strips' wavering edges every
        // half metre, wedges of lead and slivers of glass between them
        let m = 9.0 + (5.0 * hash3(1, 7, seed)).floor();
        let long_edge = |j: f32| {
            let j = j.rem_euclid(n) as i64;
            let s = 1i64 << lv as i64;
            j % s == 0 && hash3(j / s, 7, seed) < m / n0
        };
        let bold = long_edge(if v - lo < hi - v { k } else { k + 1.0 });
        let k = k.rem_euclid(n);
        let ki = k as i64 + lv as i64 * 100_000;
        let long = 1.5 + hash3(ki, 53, seed);
        // each strip's cuts on a slant of its own (cut square across, the far strips lay as rows of bricks)
        let tilt = 1.4 * (hash3(ki, 55, seed) - 0.5);
        let ph = hash3(ki, 54, seed);
        let cuts = |rc: f32| rc.ln() / (a * long) + ph + tilt * (v - 0.5 * (lo + hi)) / long;
        let u = cuts(r);
        // a strip's first piece past its ring and its last before the next, when under half a piece, are one with
        // their neighbour (cut at a phase of its own, a strip's first piece was any length: a stub of a centimetre or
        // two in one strip in seven, a row of them lining each ring)
        let at = ring_out * lv.exp2().powf(1.0 / 0.65);
        let next = ring_out * (lv + 1.0).exp2().powf(1.0 / 0.65);
        let (us, ue) = (cuts(at), cuts(next));
        let (c0, ce) = (us.floor(), ue.floor());
        let mut cu = u.floor();
        let mut below = u - cu;
        let mut above = cu + 1.0 - u;
        if c0 + 1.0 - us < 0.5 && cu <= c0 {
            cu = c0 + 1.0;
            below = 1.0e3;
            above = cu + 1.0 - u;
        } else if c0 + 1.0 - us < 0.5 && cu == c0 + 1.0 {
            below = 1.0e3;
        }
        if ue - ce < 0.5 && ce - 1.0 > c0 + 1.0 && cu >= ce {
            cu = ce - 1.0;
            below = u - cu;
            above = 1.0e3;
        } else if ue - ce < 0.5 && ce - 1.0 > c0 + 1.0 && cu == ce - 1.0 {
            above = 1.0e3;
        }
        // the distance to a cut: u's rate across the plane, its slant and the strip's lean
        let du = ((1.0 + tilt * g).powi(2) + tilt * tilt).sqrt() / (r * a * long);
        let mut lead = edge.min(below.min(above) / du).min(r - ring_out);
        if lv > 0.0 {
            lead = lead.min((r - at).abs());
        }
        let wide = if bold && edge <= lead { 0.0025 } else { 0.0 };
        let (cu, cv) = (cu as i64, k as i64);
        let id = 2_000_000 + lv as i64 * 1_000_000 + cu * 1024 + cv;
        // the colour at the piece's middle, so a piece is one glass: warm just past the rings, then the blues deepening
        // outward, wavering by angle so the warm reaches out further on one side
        let rs = ((cu as f32 + 0.5 - ph) * a * long).exp();
        let k = k as f32;
        let angs = (k + 0.5) * a;
        let f = (((rs - ring_out) / (0.4 * self.reach)).max(0.0).powf(0.8) + 0.06 * (angs + TAU * hash3(3, 7, seed)).sin()).clamp(0.0, 1.0);
        let h = hash3(id, 3, seed);
        // (a white piece only near the sun: in the deep blue far out it read as a hole)
        let key = if h < 0.015 && f < 0.15 { WHITE } else { along(&[GOLD, AMBER, RUBYP, VIOLET, BLUEL, TEAL, BLUE, BLUE, BLUED, BLUED], f, hash3(id, 4, seed), 0.25) };
        Piece { light: 0.8 * (1.0 - f) * (1.0 - f), wide, ..piece(key, id, lead) }
    }

    fn at(&self, p: [f32; 2], fw: f32, seed: i64) -> Piece {
        // (drawn as a broader lead, not as a nearer one: taken off the distance, a far read's 2 cm footprint covered
        // half the bold lead's width and a twig's foot, and the tree's far reads let through 7 to 8 % more than its
        // near)
        let mut out = self.drawn(p, fw, seed);
        out.wide += BOLD;
        out
    }

    /// The tree's piece at a point, its leads at their middle lines.
    fn drawn(&self, p: [f32; 2], fw: f32, seed: i64) -> Piece {
        // the limbs: the one a point lies deepest in, the leads round every limb it lies near
        let i = (((p[0] - self.x0) / GRID).floor().max(0.0) as usize).min(self.nx - 1);
        let j = (((p[1] - self.y0) / GRID).floor().max(0.0) as usize).min(self.ny - 1);
        let c = j * self.nx + i;
        let (mut best, mut second, mut bi, mut bt, mut bq) = (1.0e3f32, 1.0e3f32, usize::MAX, 0.0f32, [0.0f32; 2]);
        let mut lead = 1.0e3f32;
        // the nearest twig or all-lead limb: the distance to its lead's middle line less how much broader than a came
        // it is there, and that
        let mut twig = (1.0e3f32, 0.0f32);
        // the crown's dark network drawn as his are, a line a few centimetres wide whatever the limb's girth: under the
        // painted limbs' radius a limb is drawn at half its radius, the all-lead ones at most 11 mm (drawn at their
        // girth, two hundred limbs in the window's head closed it into a black mass)
        let (rl, rp) = ((LIMB_LEAD * self.r0).max(0.03), LIMB_PAINT * self.r0);
        let drawn = |r: f32, bark: bool| if r < rl && !bark { r.min(0.011) } else if r < rp && !bark { r * (0.5 + 0.5 * sstep(rl, rp, r)) } else { r };
        let near = &self.list[self.start[c] as usize..self.start[c + 1] as usize];
        // inside the trunk (its limbs the twisted ones) its roots are not drawn: they grow from its flared foot, so
        // they start inside it, and their outlines and the line between them and the trunk (the `second` lead,
        // nearly parallel to both there) drew wedges of lead in the foot; a root's glass starts at the trunk's outline
        let in_trunk = near.iter().any(|&k| {
            let lm = &self.limbs[k as usize];
            lm.twist != 0.0 && {
                let (dist, t, _) = seg(p, lm.a, lm.b);
                dist < drawn(lm.ra + (lm.rb - lm.ra) * t, true)
            }
        });
        // the girth of the thickest glass limb a point lies in: a limb crossing a thicker one passes behind it, as a
        // glazier draws a bough over the twigs behind it (every limb's outline drawn wherever it ran, the twigs, the
        // all-lead network and the thinner limbs drew a web of crossing leads over the boughs' bark)
        let mut ro = 0.0f32;
        for &k in near {
            let lm = &self.limbs[k as usize];
            if lm.ra <= 0.0 || (in_trunk && lm.bark && lm.twist == 0.0) {
                continue;
            }
            let (dist, t, _) = seg(p, lm.a, lm.b);
            let r = lm.ra + (lm.rb - lm.ra) * t;
            if t < 0.6 * lm.from || (r < rl && !lm.bark) {
                continue;
            }
            let dr = drawn(r, lm.bark);
            if dist < dr {
                ro = ro.max(dr);
            }
        }
        for &k in near {
            let lm = &self.limbs[k as usize];
            if in_trunk && lm.bark && lm.twist == 0.0 {
                continue;
            }
            let (dist, t, q) = seg(p, lm.a, lm.b);
            // a shoot's or a child's foot, inside the bough it grows from, is that bough's glass (read as a limb of its
            // own there, the line where it and the bough lay equally deep ran through the bough as a V of lead)
            if t < 0.6 * lm.from {
                continue;
            }
            // behind a thicker limb (a limb of about its girth, its neighbour along the branch or a bough it crosses,
            // stays: their seam is drawn)
            if ro > 0.0 && (lm.ra <= 0.0 || drawn(lm.ra + (lm.rb - lm.ra) * t, lm.bark) < 0.8 * ro) {
                continue;
            }
            if lm.ra <= 0.0 {
                // a twig: a lead line, thinning from a bold came's width at its foot to a came's at its tip
                let e = 0.008 * (1.0 - t);
                if dist - e < twig.0 {
                    twig = (dist - e, e);
                }
                continue;
            }
            let r = lm.ra + (lm.rb - lm.ra) * t;
            if r < rl && !lm.bark {
                // the crown's all-lead limbs: a lead its drawn width across, read as one (as an outline round a
                // piece that was all lead, a far read's footprint covered a came's width of it, not its own)
                let e = (drawn(r, false) - CAME).max(0.0);
                if dist - e < twig.0 {
                    twig = (dist - e, e);
                }
                continue;
            }
            let d = dist - drawn(r, lm.bark);
            // a limb's outline is drawn along its sides, round a branch's start and a tip's end; where one limb runs
            // on into the next the join is a cut across
            if (t > 0.0 || lm.root) && (t < 1.0 || lm.tip) && t >= lm.from {
                lead = lead.min(d.abs());
            }
            if d < best {
                if bi != usize::MAX && self.limbs[bi].branch != lm.branch {
                    second = best;
                }
                (best, bi, bt, bq) = (d, k as usize, t, q);
            } else if d < second && lm.branch != self.limbs[bi].branch {
                second = d;
            }
        }
        // the nearest lead's middle line and its breadth over a came's: a twig's where it is the nearest
        let lead = lead.min(twig.0);
        let mid = |l: f32| if l >= twig.0 { (l + twig.1, twig.1) } else { (l, 0.0) };
        if best < 0.0 {
            let lm = &self.limbs[bi];
            let r = lm.ra + (lm.rb - lm.ra) * bt;
            let len = ((lm.b[0] - lm.a[0]).powi(2) + (lm.b[1] - lm.a[1]).powi(2)).sqrt();
            let s = lm.s0 + bt * len;
            let e = [lm.b[0] - lm.a[0], lm.b[1] - lm.a[1]];
            let across = (e[0] * bq[1] - e[1] * bq[0]) / len.max(1.0e-6);
            let wv = across + 0.2 * r * (vnoise(s * 4.0, lm.branch as f32, seed + 11) - 0.5);
            let mut lead = lead;
            let (si, stagger) = if lm.twist != 0.0 {
                // the twisted trunk: strips of bark a hand or two wide wound round it as a helix, each strip's leads
                // where the angle round the trunk (asin of the way across, plus the twist along it) crosses a
                // strip's edge; seen from the front they crowd toward its sides as a wound strip does
                let strips = (self.r0 / 0.07).round().clamp(2.0, 9.0);
                // the hand's wobble dies out toward the trunk's sides: pushed past them, the way across was held at
                // the side, where the angle round the trunk turns fastest, and a band of the flared foot up to a
                // tenth of its girth wide lay within a came of a strip's edge, wedges of lead down its sides
                let wr = (across + (wv - across) * (1.0 - (across / r) * (across / r)).max(0.0)).clamp(-0.999 * r, 0.999 * r);
                let line = ((wr / r).asin() / PI + 0.5 + lm.twist * s / PI) * strips;
                let dl = strips / PI / (r * r - wr * wr).sqrt();
                lead = lead.min((line - line.round()).abs() / dl);
                let k = line.floor().rem_euclid(64.0);
                (k, hash3(k as i64, 10, seed))
            } else {
                let strips = if r > 0.16 { 3.0 } else if r > 0.07 { 2.0 } else { 1.0 };
                if strips > 1.0 {
                    let line = (wv / (2.0 * r) + 0.5) * strips;
                    lead = lead.min((line - line.round()).abs() * 2.0 * r / strips + if line.round() <= 0.0 || line.round() >= strips { 1.0 } else { 0.0 });
                }
                let k = ((wv / (2.0 * r) + 0.5) * strips).floor().clamp(0.0, strips - 1.0);
                (k, if strips > 1.0 { hash3(k as i64, 10, seed) } else { 0.0 })
            };
            // each strip a long piece along its limb, cut at its own places and on a slant (his 11's bark: strips
            // running up the trunk and out along the limbs, a cut every half metre to a metre and a half; cut every
            // two or three hands they read as rows of bricks)
            let pl = if lm.twist != 0.0 { (2.4 * self.r0).clamp(0.8, 1.6) } else { (9.0 * r).clamp(0.35, 1.1) };
            let ph = hash3(lm.branch as i64, 9, seed);
            let slant = 1.2 * (hash3(lm.branch as i64, 12, seed) - 0.5);
            let u = (s + slant * across) / pl + ph + stagger;
            let cut = u.floor();
            lead = lead.min((0.5 - (u - cut - 0.5).abs()) * pl / (1.0 + slant * slant).sqrt());
            if second < 0.0 {
                lead = lead.min(0.5 * (second - best));
            }
            let id = 50_000 + lm.branch as i64 * 4096 + cut as i64 * 64 + si as i64;
            // the thin limbs the crown's dark network: lead (drawn as leads above), then deep navy glass painted
            // near opaque, the paint's body thinning toward the bough so the network darkens smoothly out to its
            // twigs; the trunk and roots bark glass however thin
            if r < rp && !lm.bark {
                let k = sstep(rl, rp, r);
                let (lead, wide) = mid(lead);
                return Piece { key: BLUED, id, lead, wide, trace: 0.95 - 0.25 * k, matt: 1.3, light: 0.0, odd: false };
            }
            let key = self.bark[(hash3(id, 5, seed) * 3.0) as usize % 3];
            // the bark painted in lines along the limb, and dark down its sides as his trunks are drawn
            let g = (across / 0.022 + ph).rem_euclid(1.0);
            let side = sstep(0.45, 0.95, (across / r).abs());
            let trace = (0.55 * cover((g - 0.5).abs() * 0.022, 0.0011, fw) * sstep(0.3, 0.6, vnoise(s * 3.0, across * 20.0, seed + 13))).max(0.8 * side);
            let (lead, wide) = mid(lead);
            // (no odd sheet in a strip of bark: a metre long, a wrong pale one read as a bar across the limb)
            return Piece { key, id, lead, wide, trace, matt: 1.2, light: 0.0, odd: false };
        }
        // the ground: hills in long curved pieces (his 11), bands along its waves that swell and thin across the window,
        // each cut every 60 cm to a metre and a half on a slant (rows 13 cm high cut every 20 cm read as brickwork)
        let gy = self.ground + self.wave[0] * (self.wave[1] * p[0] + self.wave[2]).sin() + 0.35 * self.wave[0] * (1.9 * self.wave[1] * p[0] + 1.3 * self.wave[2]).sin();
        let mut out = if p[1] < gy {
            let dep = gy - p[1];
            // the bands bend on a wave of their own that changes down the slope (fields over the hills' folds), a 15 cm
            // swing over a metre and a half, gentle enough that no band folds over itself
            let v = dep + sstep(0.0, 0.25, dep) * (0.32 * (vnoise(p[0] * 0.7, dep * 0.9, seed + 61) - 0.5) + 0.06 * (vnoise(p[0] * 1.6, dep * 3.0, seed + 62) - 0.5));
            let bw = 0.17;
            let q = (v / bw).max(0.0);
            let row = q.floor();
            let pl = 0.6 + 0.9 * hash3(row as i64, 1, seed);
            let slant = 1.6 * (hash3(row as i64, 3, seed) - 0.5);
            let u = (p[0] + slant * (v - row * bw)) / pl + hash3(row as i64, 2, seed);
            let k = u.floor();
            let id = 20_000 + row as i64 * 1024 + k as i64;
            let f = (row / 5.0).min(1.0);
            // deep green at the hills' line against the sky, lighter and darker greens below (teal at the top and the
            // yellow greens under it laid the sky's blue, teal, green and gold in arcs: a rainbow from the floor)
            let key = along(&[GREEND, GREEN, FOREST, LEAF, GREEN, OLIVE, GREEND], f, hash3(id, 6, seed), 0.35);
            piece(key, id, ((q - row).min(1.0 - (q - row)) * bw).min((0.5 - (u - k - 0.5).abs()) * pl / (1.0 + slant * slant).sqrt()).min(dep))
        } else {
            // the crown's leaves over the sky, the sky's pieces cut at their outlines
            match self.leaf_at(p, fw) {
                Ok(leaf) => leaf,
                Err(d) => {
                    let mut sky = self.sky(p, seed);
                    sky.lead = sky.lead.min(d);
                    sky
                }
            }
        };
        let (l, w) = mid(lead);
        if l - w < out.lead - out.wide {
            (out.lead, out.wide) = (l, w);
        }
        out
    }
}

/// The tree's growth.
struct Grow {
    limbs: Vec<Limb>,
    r0: f32,
    branches: u32,
    crown: [f32; 4],
    /// How many branches have ended in each `CROWD` cell: where the crown is full a thinner branch stops (as a tree's
    /// shaded shoots do), so the crown fills evenly and does not pile up where the branches turn along its rim.
    crowd: std::collections::HashMap<(i32, i32), u8>,
}

impl Grow {
    /// Where a point lies in the crown's ellipse (1 on its rim).
    fn rim(&self, p: [f32; 2]) -> f32 {
        let cr = self.crown;
        ((p[0] - cr[0]) / cr[2]).powi(2) + ((p[1] - cr[1]) / cr[3]).powi(2)
    }

    /// A branch of `steps` limbs from `p` along `dir`, `len` long, thinning from `ra` to `rb`, bent by gravity (the
    /// thinner the more) and by the hand, and turned back where it would leave the window. Its end.
    fn limb(&mut self, rng: &mut Rng, p: [f32; 2], dir: [f32; 2], len: f32, ra: f32, rb: f32, steps: usize, root: bool) -> [f32; 2] {
        let id = self.branches;
        self.branches += 1;
        let (mut p, mut d) = (p, dir);
        let mut s0 = 0.0;
        for k in 0..steps {
            let turn = rng.uniform(-0.2, 0.2);
            let (c, s) = (turn.cos(), turn.sin());
            d = [d[0] * c - d[1] * s, d[0] * s + d[1] * c];
            let thin = (1.0 - ra / self.r0).clamp(0.0, 1.0);
            let step = len / steps as f32;
            if !root {
                // up toward the light while thick, drooping a little as it thins, and turned along the crown's rim
                // (pulled in along its inward normal there) where the next step would leave it
                d[1] += 0.12 * (1.0 - thin) - 0.07 * thin;
                let cr = self.crown;
                let q = [p[0] + d[0] * step, p[1] + d[1] * step];
                let e = self.rim(q);
                if e > 0.8 {
                    let g = [(q[0] - cr[0]) / (cr[2] * cr[2]), (q[1] - cr[1]) / (cr[3] * cr[3])];
                    let gl = g[0].hypot(g[1]).max(1.0e-6);
                    let k = (2.5 * (e - 0.8)).min(1.2);
                    d = [d[0] - k * g[0] / gl, d[1] - k * g[1] / gl];
                }
            }
            let n = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1.0e-6);
            d = [d[0] / n, d[1] / n];
            let q = [p[0] + d[0] * step, p[1] + d[1] * step];
            let (r1, r2) = (ra + (rb - ra) * k as f32 / steps as f32, ra + (rb - ra) * (k + 1) as f32 / steps as f32);
            self.limbs.push(Limb { a: p, b: q, ra: r1, rb: r2, branch: id, s0, root: root && k == 0, tip: false, twist: 0.0, bark: root, from: 0.0 });
            s0 += step;
            p = q;
        }
        p
    }

    /// A branch from `p` and its children, to twigs.
    fn branch(&mut self, rng: &mut Rng, p: [f32; 2], dir: [f32; 2], len: f32, r: f32, depth: u32) {
        // tapering along its length as his limbs do (a tenth to a fifth from fork to fork)
        let rb = r * rng.uniform(0.8, 0.9);
        let end = self.limb(rng, p, dir, len, r, rb, 3, false);
        let last = self.limbs.len() - 1;
        let d = [self.limbs[last].b[0] - self.limbs[last].a[0], self.limbs[last].b[1] - self.limbs[last].a[1]];
        let a0 = d[1].atan2(d[0]);
        // a bough sends out shoots along its length, mostly upward, each a thinner branch forking on to twigs (his 11
        // and 9: the crown laced with branches rising off the limbs all along them; forking only at their ends, the
        // limbs crossed the lights bare and the network lay in the window's head)
        if r > 2.0 * LIMB_PAINT * self.r0 && depth < 4 {
            for j in [last - 1, last] {
                if rng.random() < 0.75 {
                    let lm = self.limbs[j];
                    let e = [lm.b[0] - lm.a[0], lm.b[1] - lm.a[1]];
                    let ae = e[1].atan2(e[0]);
                    let th = rng.uniform(0.5, 0.95);
                    let up = if (ae + th).sin() >= (ae - th).sin() { 1.0 } else { -1.0 };
                    let side = if rng.random() < 0.75 { up } else { -up };
                    let a = ae + side * th;
                    let (ls, rs) = (len * rng.uniform(0.45, 0.6), lm.ra * rng.uniform(0.4, 0.55));
                    let first = self.limbs.len();
                    self.branch(rng, lm.a, [a.cos(), a.sin()], ls, rs, depth + 2);
                    let sh = &mut self.limbs[first];
                    sh.from = (lm.ra / (sh.b[0] - sh.a[0]).hypot(sh.b[1] - sh.a[1]).max(1.0e-6)).min(1.0);
                }
            }
        }
        // a branch ends when it is thin (about a sixteenth of the trunk's radius), or a thinner one when it reaches
        // the crown's rim or a part where another already ended
        let n = self.crowd.entry(((end[0] / CROWD).floor() as i32, (end[1] / CROWD).floor() as i32)).or_insert(0);
        *n = n.saturating_add(1);
        let full = *n > 1;
        if rb < (R_MIN * 1.3).max(0.06 * self.r0) || depth > 10 || ((self.rim(end) > 0.95 || full) && rb < 0.4 * self.r0) {
            self.limbs[last].tip = true;
            // now and then a twig, a lead line running on from the tip into the leaves and cutting them as his trees'
            // twigs cut their crowns (two or three a tip scribbled the window's head with crossing lines)
            let nt = (rng.random() < 0.6) as usize;
            for _ in 0..nt {
                let a = a0 + rng.uniform(-0.4, 0.4);
                // (a third of the branch long: at a half to two thirds, straight, they crossed the crown as scribbles)
                let l = 0.5 * len * rng.uniform(0.4, 0.7);
                let q = [end[0] + a.cos() * l, end[1] + a.sin() * l];
                self.limbs.push(Limb { a: end, b: q, ra: 0.0, rb: 0.0, branch: self.branches, s0: 0.0, root: false, tip: true, twist: 0.0, bark: false, from: 0.0 });
            }
            return;
        }
        let n = if rng.random() < 0.25 { 3 } else { 2 };
        let spread = rng.uniform(0.7, 1.1);
        let leader = rng.below(n);
        for i in 0..n {
            let f = i as f32 / (n - 1) as f32 - 0.5;
            // one child leads on, straighter and thicker; the others thinner (the radii falling about a quarter a
            // fork, so a limb forks five or six times before it ends)
            let lead = i == leader;
            let a = a0 - spread * f * if lead { 0.5 } else { 1.0 } + rng.uniform(-0.15, 0.15);
            let rc = rb * if lead { 0.85 } else { rng.uniform(0.65, 0.78) };
            let lc = len * rng.uniform(0.8, 0.9);
            let first = self.limbs.len();
            self.branch(rng, end, [a.cos(), a.sin()], lc, rc.min(0.95 * rb), depth + 1);
            // its outline drawn from where it leaves its parent's end
            let ch = &mut self.limbs[first];
            ch.from = (rb / (ch.b[0] - ch.a[0]).hypot(ch.b[1] - ch.a[1]).max(1.0e-6)).min(1.0);
        }
    }

    /// A root from `p` along `dir`, forking once or twice into the ground.
    fn root(&mut self, rng: &mut Rng, p: [f32; 2], dir: [f32; 2], len: f32, r: f32) {
        let rb = (0.3 * r).max(R_MIN);
        let first = self.limbs.len();
        let end = self.limb(rng, p, dir, len, r, rb, 3, true);
        // it grows out of the trunk's foot or its parent root: no lead round its start
        self.limbs[first].root = false;
        if rb > 0.25 * self.r0 && len > 0.25 {
            for s in [-1.0f32, 1.0] {
                let a = dir[1].atan2(dir[0]) + s * rng.uniform(0.25, 0.5);
                self.root(rng, end, [a.cos(), a.sin()], len * 0.6, 0.75 * rb);
            }
        } else {
            let last = self.limbs.len() - 1;
            self.limbs[last].tip = true;
        }
    }
}

// ---------------------------------------------------------------- the rose

#[derive(Clone, Copy, Debug, PartialEq)]
enum RingKind {
    Plain,
    Petals,
    Roundels,
    Jewels,
}

/// A ring of the rose: its radii, its count of pieces round, its kind, the bright glass of its jewels' and roundels'
/// hearts, its turn (in pieces) and how far its rose's glass reaches from the heart (its colour field's edge).
#[derive(Clone, Copy, Debug)]
struct Ring {
    r0: f32,
    r1: f32,
    n: f32,
    kind: RingKind,
    bright: Key,
    rot: f32,
    span: f32,
    sym: f32,
}

const BRIGHT: [Key; 5] = [GOLD, WHITE, STAIN, YELLOW, AQUA];

/// A rose's rings round its middle out to `reach`, its symmetry dealt, its rings' widths `sc` times a great rose's,
/// its glass reaching `span` from the heart.
/// The pieces are small, as his mandalas' are (stage 9, measure.py: 18 to 42 pieces across a design where ours had 11
/// to 15): a petal a hand to a hand and a half across and cut again, a plain ring's pieces 5 to 14 cm round.
fn rings(rng: &mut Rng, reach: f32, sc: f32, span: f32) -> Vec<Ring> {
    let n0 = rng.pick(&[6.0f32, 8.0, 8.0, 10.0, 12.0]);
    let mut r = sc * rng.uniform(0.05, 0.075);
    let mut out = Vec::new();
    let mut kind = RingKind::Petals;
    let mut rot = 0.0;
    while r < reach {
        // the rings widen outward, so the outer ones keep the inner ones' proportion and no piece grows small
        let wd = match kind {
            RingKind::Petals => sc * rng.uniform(0.13, 0.21) * (1.0 + 0.6 * r),
            RingKind::Roundels => sc * rng.uniform(0.1, 0.14) * (1.0 + 0.3 * r),
            RingKind::Jewels => sc * rng.uniform(0.06, 0.08) * (1.0 + 0.3 * r),
            RingKind::Plain => sc * rng.uniform(0.06, 0.09) * (1.0 + 0.9 * r),
        };
        let rm = r + 0.5 * wd;
        let (lo, hi) = match kind {
            RingKind::Petals => (0.07 * sc, 0.2 * sc),
            RingKind::Roundels => (wd, 2.0 * wd),
            _ => (0.06 * sc.max(0.8), 0.14 * sc.max(0.8)),
        };
        let mut n = n0;
        while TAU * rm / n > hi {
            n *= 2.0;
        }
        if TAU * rm / n < lo && n > n0 && TAU * rm / (0.5 * n) <= hi * 1.3 {
            n *= 0.5;
        }
        out.push(Ring { r0: r, r1: r + wd, n, kind, bright: rng.pick(&BRIGHT), rot, span, sym: n0 });
        rot = if kind == RingKind::Petals { 0.5 - rot } else { rng.pick(&[0.0, 0.5]) };
        r += wd;
        // past a metre only broad rings of plain pieces, a ring of small jewels between
        kind = match kind {
            _ if r > 1.1 * sc => if kind == RingKind::Plain { RingKind::Jewels } else { RingKind::Plain },
            RingKind::Petals => rng.pick(&[RingKind::Jewels, RingKind::Plain, RingKind::Roundels]),
            RingKind::Jewels | RingKind::Roundels => rng.pick(&[RingKind::Plain, RingKind::Petals, RingKind::Petals]),
            RingKind::Plain => rng.pick(&[RingKind::Petals, RingKind::Roundels, RingKind::Jewels]),
        };
    }
    out
}

/// A petal's half width across its slot (a share of the slot) at `t` of the way out its ring.
fn petal(t: f32) -> f32 {
    0.47 * (PI * t.clamp(0.0, 1.0).powf(0.75)).sin().max(0.0).powf(0.8)
}

/// The rose's piece at (`dx`, `dy`) from its middle.
fn rose_at(rings: &[Ring], dx: f32, dy: f32, fw: f32, seed: i64) -> Piece {
    let r = dx.hypot(dy);
    let first = rings[0].r0;
    if r < first {
        return Piece { light: 1.0, ..piece(GOLD, 1, first - r) };
    }
    let i = rings.iter().position(|g| r < g.r1).unwrap_or(rings.len() - 1);
    // how far the ring lies from the heart (0 at it, 1 at the glass's edge): its glass from the colour field there
    let g = &rings[i];
    let t = (0.5 * (g.r0 + g.r1) / g.span.max(0.1)).clamp(0.0, 1.0);
    ring_at(g, i, rings.len(), r, dx, dy, t, fw, seed)
}

/// The piece of ring `g` (the `i`th of `count`) at (`dx`, `dy`), `r` from the rose's middle, `t` of the way from its
/// heart. Every piece takes its glass from the colour field at its site (`field`), so a ring is never one glass: its
/// petals answer one another in neighbouring hues, warm near the heart and cooler outward, and the ground between them
/// deeper.
#[allow(clippy::too_many_arguments)]
fn ring_at(g: &Ring, i: usize, count: usize, r: f32, dx: f32, dy: f32, t: f32, fw: f32, seed: i64) -> Piece {
    let ang = dx.atan2(dy);
    let a = ang / TAU * g.n + g.rot;
    let k = a.floor();
    let f = a - k - 0.5;
    let arc = TAU * r / g.n;
    let across = f * arc;
    // the outermost ring runs on open past its outer radius to wherever its window's glass ends
    let radial = if i + 1 == count { (r - g.r0).max(0.0) } else { (r - g.r0).min(g.r1 - r).max(0.0) };
    let slot = (0.5 - f.abs()) * arc;
    let id = (i as i64 + 1) * 65_536 + (k as i64).rem_euclid(g.n as i64) * 16;
    // the piece's site: the slot's middle angle at the ring's middle
    let (rm, am) = (0.5 * (g.r0 + g.r1), (k + 0.5 - g.rot) / g.n * TAU);
    let (sx, sy) = (rm * am.sin(), rm * am.cos());
    // the sheets pale toward the heart, cut from pale glass only in its inner rings (stained.rs `paler`)
    let light = (1.0 - t / 0.45).max(0.0);
    // the shapes the field colours as one: a petal, the ground beside it, a roundel, and a plain ring's pieces by the
    // rose's sectors (its symmetry), so a ring reads as sectors of neighbouring glass
    let sector = (i as i64 + 1) * 65_536 + 16 * ((k + 0.5) * g.sym / g.n).floor() as i64 + 8;
    let at = |t: f32, group: i64, id: i64| field(t, sx, sy, group, id, seed);
    match g.kind {
        RingKind::Plain => {
            // a broad ring cut again round its middle
            let wide = g.r1 - g.r0 > 0.12;
            let outer = (wide && r > rm) as i64;
            let radial = if wide { radial.min((r - rm).abs()) } else { radial };
            let pid = id + 4 * outer;
            let key = if hash3(pid, 1, seed) < 0.05 { g.bright } else { at(t + 0.06 * outer as f32, sector + outer, pid) };
            Piece { light, ..piece(key, pid, radial.min(slot)) }
        }
        RingKind::Petals => {
            let dr = g.r1 - g.r0;
            let tt = (r - g.r0) / dr;
            let half = petal(tt) * arc;
            let dh = (petal(tt + 0.02) - petal(tt - 0.02)) / (0.04 * dr) * arc;
            let d = (half - across.abs()) / (1.0 + dh * dh).sqrt();
            if d > 0.0 {
                // a petal cut down its middle in two glasses and across along a curve, as his petals are cut in four
                // or more, a line painted inside its outline; its pieces from the field at the petal, neighbours in hue
                let split = 2.0 * petal(0.5) * TAU * (g.r0 + 0.5 * dr) / g.n > 0.06;
                let side = (split && across > 0.0) as i64;
                let mut lead = if split { d.min(across.abs()) } else { d };
                let cut = 0.5 + 0.18 * (across / half.max(1.0e-4)).powi(2);
                let crossed = dr > 0.1;
                let tip = (crossed && tt > cut) as i64;
                if crossed {
                    lead = lead.min((tt - cut).abs() * dr);
                }
                let pid = id + 1 + side + 2 * tip;
                let trace = 0.5 * cover(d - 0.012, 0.001, fw);
                return Piece { key: at(t - 0.08 + 0.12 * tip as f32, id, pid), id: pid, lead, wide: 0.0, trace, matt: 1.0, light: light * 0.85, odd: true };
            }
            let pid = id + 5 + (across > 0.0) as i64;
            Piece { light, ..piece(at(t + 0.25, sector + 2, pid), pid, (-d).min(slot).min(radial)) }
        }
        RingKind::Roundels | RingKind::Jewels => {
            let rho = if g.kind == RingKind::Roundels { 0.42 } else { 0.32 } * (g.r1 - g.r0).min(TAU * rm / g.n);
            let dd = (r - rm).hypot(across);
            if dd < rho {
                let inner = g.kind == RingKind::Roundels && rho > 0.05 && dd < 0.4 * rho;
                let lead = if g.kind == RingKind::Roundels && rho > 0.05 { (rho - dd).min((dd - 0.4 * rho).abs()) } else { rho - dd };
                let pid = id + 1 + inner as i64;
                let key = if inner || (g.kind == RingKind::Jewels && hash3(pid, 2, seed) < 0.3) { g.bright } else { at(t - 0.15, id, pid) };
                return Piece { light, ..piece(key, pid, lead) };
            }
            let pid = id + 3 + (across > 0.0 && slot > 0.05) as i64;
            let lead = (dd - rho).min(slot).min(radial);
            let lead = if slot > 0.05 { lead.min(across.abs()) } else { lead };
            Piece { light, ..piece(at(t + 0.2, sector + 2, pid), pid, lead) }
        }
    }
}

/// The sheets a tracery circle's small rose is cut from: mostly pale (old whites, pinkish whites, straw, pale aqua), as
/// her render's tracery roses burn white and pink, light-dominated; and a few jewels.
const RIPPLE_PALE: [Key; 6] = [WHITE, WHITE, PINK, PINK, FLESH, WHITEG];
const RIPPLE_JEWEL: [Key; 5] = [RUBY, BLUE, GOLD, GREEN, MURREY];

/// The glass of `keys` nearest in hue to `c` (each colour's channels over their sum).
fn nearest(keys: &[Key], c: [f32; 3]) -> Key {
    let n = |v: [f32; 3]| {
        let s = (v[0] + v[1] + v[2]).max(1.0e-6);
        [v[0] / s, v[1] / s, v[2] / s]
    };
    let cn = n(c);
    let mut best = (keys[0], f32::MAX);
    for &k in keys {
        let p = n(PAL[k as usize]);
        let d = (p[0] - cn[0]).powi(2) + (p[1] - cn[1]).powi(2) + (p[2] - cn[2]).powi(2);
        if d < best.1 {
            best = (k, d);
        }
    }
    best.0
}

/// A tracery circle's small rose at (`dx`, `dy`) from its middle, `rr` its glass's radius: its leads where a field
/// crosses zero (his shader of 2026-11-19, rewritten as glass): rings where sin(u) = 0 for u = K r / rr + A cos(n a),
/// so each ring bulges into n petals round the circle (the bulge three fifths of a ring), a ring about 11 cm across;
/// each ring cut into pieces about 12 cm long along it, staggered ring by ring; the eye one piece, its rim its only
/// lead. Each piece one glass, read once at its own place from a
/// cosine palette (a + b cos(2 pi (t + d)), a = b = 0.5, d = (0.9, 0.416, 0.557)) and cut from the nearest of the pale
/// sheets, one piece in seven from a jewel: the circle burns white and pink with a few coloured pieces.
fn ripple_at(dx: f32, dy: f32, rr: f32, seed: i64) -> Piece {
    let rr = rr.max(0.05);
    let r = dx.hypot(dy);
    let rho = r / rr;
    let n = [6.0f32, 8.0, 12.0][(hash3(seed, 1, 77) * 3.0) as usize % 3];
    let ang = dx.atan2(dy);
    let rings = (rr / 0.11).clamp(2.0, 9.0);
    let k = PI * rings;
    let a = PI * (0.5 + 0.2 * hash3(seed, 2, 77));
    let u = k * rho + a * (n * ang).cos();
    let ri = (u / PI).floor();
    let gu = ((k / rr).powi(2) + (a * n * (n * ang).sin() / r.max(1.0e-3)).powi(2)).sqrt();
    let mut lead = (u - PI * (u / PI).round()).abs() / gu;
    // the palette's place: the ring's middle out from the heart, a little apart for alternate pieces
    let (id, t) = if ri < 1.0 {
        // the eye is one piece: its only lead its rim (the field's own zero inside it would draw lines through it),
        // measured out along the radius to the rim and across the rim's own slant there: the field's slope at the
        // point grows without bound toward the middle, where it drew a false star of lead
        let (ca, sa) = ((n * ang).cos(), (n * ang).sin());
        let rim = (PI - a * ca) / k;
        lead = (rim * rr - r).max(0.0) / (1.0 + (a * n * sa / (k * rim)).powi(2)).sqrt();
        (3, 0.0)
    } else {
        let rm = ((ri + 0.5) * PI / k).min(1.0) * rr;
        let m = (n * (TAU * rm / (n * 0.12)).round().max(1.0)).max(n);
        let s = ang / TAU * m + 0.5 * (ri as i64 & 1) as f32;
        let sj = s.floor();
        lead = lead.min((0.5 - (s - sj - 0.5).abs()) * TAU * r / m);
        let sj = (sj as i64).rem_euclid(m as i64);
        (100 + ri as i64 * 4096 + sj, rm / rr + 0.12 * (sj & 1) as f32)
    };
    let pal = |dd: f32| 0.5 + 0.5 * (TAU * (t + 0.08 * hash3(id, 3, seed) + dd)).cos();
    let c = [pal(0.9), pal(0.416), pal(0.557)];
    let key = if id != 3 && hash3(id, 4, seed) < 0.14 { nearest(&RIPPLE_JEWEL, c) } else { nearest(&RIPPLE_PALE, c) };
    Piece { light: 0.3, ..piece(key, id, lead) }
}

// ---------------------------------------------------------------- shards, quarries, leaves

/// The shard mosaic's piece at (`dx`, `dy`) from its centre of light, `n` cells round, the window's `reach`.
fn shards_at(dx: f32, dy: f32, n: f32, reach: f32, seed: i64) -> Piece {
    let r = dx.hypot(dy);
    let ang = dx.atan2(dy);
    let a0 = TAU / n;
    // the light itself: a white heart in a ring of a few white and gold pieces, out to where the lattice's cells are
    // 4 cm across (nearer in they would be narrower than their leads)
    let sun = 0.04 / a0;
    if r < sun {
        let heart = 0.4 * sun;
        if r < heart {
            return Piece { light: 1.0, ..piece(WHITE, 1, heart - r) };
        }
        let m = 7.0 + (3.0 * hash3(3, 0, seed)).floor();
        let s = (ang / TAU * m + hash3(4, 0, seed)).rem_euclid(m);
        let k = s.floor();
        let key = [YELLOW, WHITE, STAIN, GOLD][(hash3(k as i64, 5, seed) * 4.0) as usize % 4];
        return Piece { light: 1.0, ..piece(key, 2 + k as i64, (r - heart).min(sun - r).min((0.5 - (s - k - 0.5).abs()) * TAU * r / m)) };
    }
    // the cells, long along the radius, grow with it; past 16 cm wide their count round doubles, at a lead ring
    let long = 2.4;
    let lv = (a0 * r / 0.08).log2().floor().max(0.0);
    let n = n * lv.exp2();
    let a = TAU / n;
    let ring = 0.08 * lv.exp2() / a0;
    let (u, v) = (r.ln() / (a * long), ang / a);
    let scale = a * r;
    let (cu, cv, md, off) = cells(u, v, 0.85, seed + 31 + lv as i64 * 7, n as i64, [scale * long, scale]);
    let mut lead = md.min(r - sun);
    if lv > 0.0 {
        lead = lead.min((r - ring).abs()).min((2.0 * ring - r).abs());
    }
    // a few long leads radiating from the light across the cells
    let m = 7.0 + (5.0 * hash3(1, 0, seed)).floor();
    let sp = ang / TAU * m + hash3(2, 0, seed);
    let spoke = (sp - sp.round()).abs() * TAU / m * r;
    lead = lead.min(spoke);
    let cell = 10 + lv as i64 * 1_000_000 + cu * 1024 + cv;
    let mut id = cell + 1_000_000_000 * (sp.round() as i64).rem_euclid(m as i64);
    // a large cell split again by a line through its site (twice past a hand), as shards break
    let size = scale * long;
    for (s, at) in [(1i64, 0.13f32), (2, 0.24)] {
        if size > at {
            let th = hash3(cu, cv, seed + 32 + s) * PI;
            let (ox, oy) = (off[0] * scale * long, off[1] * scale);
            let side = -ox * th.cos() - oy * th.sin() + 0.15 * scale * (hash3(cu, cv, seed + 34 + s) - 0.5);
            lead = lead.min(side.abs());
            id = id * 4 + (side > 0.0) as i64 + 1;
        }
    }
    // its glass from the colour field at the cell's site (`field`), how far out wavering by angle: warm and pale at the
    // light, cooling outward, a shard one glass (its split halves and the spokes' sides differ by their own hash)
    let (rs, angs) = (((u + off[0]) * a * long).exp(), (v + off[1]) * a);
    let t = ((rs / (0.55 * reach)).powf(0.7) + 0.18 * (angs + TAU * hash3(0, 0, seed)).sin() + 0.06 * (3.0 * angs).sin()).clamp(0.0, 1.0);
    let h = hash3(id, 35, seed);
    let key = if h < 0.06 { if h < 0.03 { WHITE } else { AQUA } } else { field(0.75 * t, rs * angs.sin(), rs * angs.cos(), cell, id, seed) };
    Piece { light: 1.0 - t, ..piece(key, id, lead) }
}

/// How a light glazed in quarries is cut into panels between its T-bars (`n` panels of `panel` m from the window's sill,
/// the top one running on into the light's head), its border's width and its panes' width and height (m), for a light
/// whose glass is `hw` either side of its axis and whose straight jambs rise `spring` m over the sill. As his picture 14
/// (stage 11, K3): a panel about 2.2 times as tall as the light is wide, framed by a border of small rectangles 0.13 of
/// the light across, two panes across inside it, each 1.9 times as tall as wide; the iron at the panels' joints only.
fn quarry_layout(hw: f32, spring: f32) -> (f32, f32, f32, f32, f32) {
    let lw = 2.0 * hw;
    let n = (spring / (2.2 * lw)).round().max(1.0);
    let bw = (0.13 * lw).clamp(0.04, 0.12);
    let q = 0.5 * (lw - 2.0 * bw).max(0.1);
    (n, spring / n, bw, q, 1.9 * q)
}

/// The quarries' leads, half their width over the light's half width: his 14's, measured at one light width (stage 11,
/// meas.py), are 0.020 of the light across where ours were 0.012 once the painted rim was gone (the bare 9.4 mm came
/// in a 0.58 m light), so 15 mm in the clerestory with the came's own 4.7 mm in it.
const QUARRY_LEAD: f32 = 0.026;

/// The iron across a light of quarries: a T-bar at each joint of its panels (`quarry_layout`), none across a pane.
const QUARRY_BAR: f32 = 0.025;

/// The quarries of a light at (`x`, `y`) from its axis and from the window's sill (`hw` its glass's half width, `d` in
/// from its edge, `spring` its jambs' height over the sill, `lh` its hash), glazed as his picture 14, measured (stage 11,
/// K3: his panes are large, five or six rows of them in a panel between the transoms counted as they stagger, 1.9 times
/// as tall as wide, a border of small deeper rectangles down each side; ours were a fine honeycomb of some fourteen rows
/// tied to the 0.36 m saddle bars, a narrow border). Each panel (`quarry_layout`) is framed all round by its border
/// (rectangles about twice as tall as wide up the sides, a row of them along the panel's foot and head, deep amber and
/// gold with ruby, cobalt and green among them, each panel its own lean); inside it two long pointed hexagons across,
/// laid from a place of the panel's own so its foot and head cut them where they fall, as his do. A light is laid one
/// of his two ways by its hash: the two columns side by side with a small diamond where four points meet (his middle
/// lights), or staggered, a row of two and a row of one between two halves (his outer lights). Most panes pale seedy
/// glass, each light leaning to one tint (pale greens and greys, straw and grey-gold, or pale teals) with panes of the
/// others among them, two in five of the tint's deeper glass (olive, amber, green, teal), most diamonds and one
/// staggered pane in eight a jewel (ruby, cobalt, amber, green).
fn quarries_at(x: f32, y: f32, hw: f32, d: f32, spring: f32, lh: i64, seed: i64) -> Piece {
    let (n, panel, bw, q, ch) = quarry_layout(hw, spring);
    let pi = (y / panel).floor().clamp(0.0, n - 1.0);
    let (y0, y1) = (pi * panel, if pi < n - 1.0 { (pi + 1.0) * panel } else { 1.0e3 });
    // each light wavers and is dealt its panes its own way (its hash in every pane's id), so no two lights of a window
    // are one light twice (the hashes read an id's low 32 bits, so only that the ids of one window's pieces differ
    // matters: the panes, the border and the diamonds start at their own offsets)
    let ls = seed + 41 + lh * 7;
    let wx = x + 0.006 * (vnoise(x * 3.0, y * 3.0, ls) - 0.5);
    let wy = y + 0.006 * (vnoise(x * 3.0 + 7.0, y * 3.0, ls + 1) - 0.5);
    let lk = lh.rem_euclid(1024) * 64;
    let pk = lk * 64 + pi as i64;
    let hp = |k: i64| hash3(pk, k, seed);
    // the border: up the sides, and along the panel's foot and head (the head of the top panel is the light's arch,
    // which the side border follows)
    let (fy, hy) = (wy - y0, y1 - wy);
    if d < bw || fy < bw || hy < bw {
        // the border's colours in a rhythm (his 14, stage 12 L2: his rectangles run amber, amber, ruby, or amber and
        // gold, the same beat down both sides of a panel), where ours were dealt one by one; each panel its own beat,
        // the light's twin across the window's axis the same
        let warm = hp(1) < 0.7;
        const BEATS: [[Key; 4]; 6] = [
            [AMBER, AMBER, RUBY, AMBER],
            [AMBER, GOLD, AMBER, GOLD],
            [GOLD, AMBER, RUBY, AMBER],
            [GREEN, BLUE, GREEN, BLUE],
            [TEAL, GREEN, AMBER, GREEN],
            [BLUE, TEAL, RUBY, TEAL],
        ];
        let beat = &BEATS[if warm { (hp(3) * 3.0) as usize % 3 } else { 3 + (hp(3) * 3.0) as usize % 3 }];
        let beats = if hp(5) < 0.5 { 3 } else { 4 };
        let (id, lead, c) = if d < bw {
            // up a side: rectangles 1.6 to 2.4 times as tall as the border is wide, the joints of each side its own
            let rh = bw * (1.6 + 0.8 * hp(2 + (x > 0.0) as i64));
            let v = (wy - y0 + rh * hp(4 + (x > 0.0) as i64)) / rh;
            let c = v.floor();
            ((1 << 29) + (pk * 4 + (x > 0.0) as i64) * 4099 + c as i64, (bw - d).min((0.5 - (v - c - 0.5).abs()) * rh).min(fy).min(hy), c as i64)
        } else {
            // along the foot or the head: rectangles about twice as wide as tall, the side borders' at the corners
            let head = fy > hy;
            let rw = bw * (1.7 + 0.6 * hp(6 + head as i64));
            let v = (wx + rw * hp(8 + head as i64)) / rw;
            let c = v.floor();
            let across = if head { (bw - hy).min(hy) } else { (bw - fy).min(fy) };
            ((1 << 29) + (pk * 4 + 2 + head as i64) * 4099 + c as i64, across.min((0.5 - (v - c - 0.5).abs()) * rw).min(d - bw).max(0.0), c as i64)
        };
        // the beat, now and then a rectangle put back in a neighbouring glass by a later hand
        let key = if hash3(id, 7, seed) < 0.06 { beat[(c + 1).rem_euclid(beats) as usize] } else { beat[c.rem_euclid(beats) as usize] };
        return piece(key, id, lead.max(0.0));
    }
    // the panes, laid from a place of the panel's own (each panel's foot and head cut them where they fall)
    let fam = (hash3(lh, 1, seed) * 3.0) as usize % 3;
    let pale: [&[Key]; 3] = [&[FOREST, FOREST, FOGGREY, FOGTEAL], &[STRAW, FOGGREY, STRAW, FOREST], &[FOGTEAL, FOREST, FOGGREY, FOGTEAL]];
    let deep: [&[Key]; 3] = [&[OLIVE, GREEN, LEAF], &[AMBER, GOLD, OLIVE], &[TEAL, BLUEL, GREEN]];
    let accents = [RUBY, BLUE, AMBER, GREEN];
    let yy = wy - y0 - bw - ch * hp(10);
    let inner = (d - bw).min(fy - bw).min(hy - bw);
    // a pane's half width a, its points pt high, its straight sides hs
    let (a, pt) = (0.5 * q, 0.32 * q);
    let hs = ch - 2.0 * pt;
    let inside = |lx: f32, ly: f32| -> f32 {
        let (ax, ay) = (lx.abs(), ly.abs());
        (a - ax).min(((0.5 * hs + pt - ay) * a - ax * pt) / (pt * pt + a * a).sqrt())
    };
    let staggered = hash3(lh, 2, seed) < 0.5;
    let (id, lead, jewel) = if staggered {
        // rows `ch - pt` apart, the odd ones a half pane over: a row of two side by side about the axis, then a row of
        // one on the axis between two halves at the border; the point's pane is the nearer of its row's and the row
        // under's (the one it lies deeper in)
        let r = ch - pt;
        let j = (yy / r).floor();
        let mut best = (-1.0e9f32, 0i64, 0i64);
        for rj in [j - 1.0, j] {
            let odd = (rj as i64).rem_euclid(2) == 1;
            let i = if odd { (wx / q).round() } else { (wx / q - 0.5).round() };
            let cx = if odd { i * q } else { (i + 0.5) * q };
            let e = inside(wx - cx, yy - (rj * r + 0.5 * ch));
            if e > best.0 {
                best = (e, i as i64, rj as i64);
            }
        }
        let id = 1000 + ((pk + 32) * 4099 + best.2) * 64 + best.1 + 32;
        (id, best.0.max(0.0), hash3(id, 13, seed) < 0.125)
    } else {
        let (i, j) = ((wx / q).floor(), (yy / ch).floor());
        let (lx, ly) = (wx - (i + 0.5) * q, yy - (j + 0.5) * ch);
        let e = inside(lx, ly);
        if e >= 0.0 {
            (1000 + ((pk + 32) * 4099 + j as i64) * 64 + i as i64 + 32, e, false)
        } else {
            // the diamond between four points: one id for its four corners, keyed by the column and row boundary
            let (bi, bj) = (i as i64 + (lx > 0.0) as i64, j as i64 + (ly > 0.0) as i64);
            ((1 << 31) + ((pk + 32) * 4099 + bj) * 64 + bi + 32, -e, true)
        }
    };
    let h = hash3(id, 7, seed);
    let tf = if hash3(id, 11, seed) < 0.65 { fam } else { (fam + 1 + (hash3(id, 12, seed) < 0.5) as usize) % 3 };
    let key = if jewel {
        if h < 0.7 {
            accents[(hash3(id, 9, seed) * 4.0) as usize % 4]
        } else {
            along(pale[tf], hash3(id, 10, seed), 0.0, 0.0)
        }
    } else if h < 0.42 {
        along(deep[tf], hash3(id, 10, seed), 0.0, 0.0)
    } else {
        along(pale[tf], hash3(id, 10, seed), 0.0, 0.0)
    };
    piece(key, id, lead.min(inner.max(0.0)))
}

/// The iron across a light of quarries at `y` over the window's sill: a T-bar at each joint of its panels. Its cover.
fn quarry_bars(y: f32, hw: f32, spring: f32, fw: f32) -> f32 {
    let (n, panel, ..) = quarry_layout(hw, spring);
    let k = (y / panel).round();
    if k < 1.0 || k > n - 1.0 {
        return 0.0;
    }
    cover(y - k * panel, 0.5 * QUARRY_BAR, fw)
}

/// The flowing lines' leads, half their width over the half width of a light's module (`MODULE`): his 15's leads,
/// measured at one light width (stage 11, meas.py), are 0.047 of the light across where ours were 0.020 (21 mm in a
/// 0.84 m light), so as his (39 mm in the great east window, 27 mm in the clerestory, 35 mm in a lancet of two
/// modules) with the came's own 4.7 mm in it.
const LEAVES_LEAD: f32 = 0.047;

/// The broadest lead a design lays, half its width (m): a came 40 mm across, so a light much wider than the
/// clerestory's (an aisle lancet 1.45 m across) keeps cames a glazier could bend, not ones 7 cm across.
const LEAD_MAX: f32 = 0.02;

/// One base curve of the flowing lines across a light (`i` of `LINES`): its place across from the light's axis at `y`
/// and its slope, both over the light's half width. It sweeps from side to side on a wave of its own (1.4 to 3 m),
/// two fifths to four fifths of the half width, its swing swelling and shrinking over the height on a longer wave, a slow
/// drift over it, so no two curves keep one rhythm and no stretch of a light repeats another.
fn line_at(i: i64, lines: i64, y: f32, hh: &impl Fn(i64) -> f32) -> (f32, f32) {
    // a light `lines / LINES` modules wide: the curves as close and their swings as wide in metres as in one module
    let m = (lines / LINES) as f32;
    let c = (0.44 * (i as f32 - 0.5 * (lines - 1) as f32) + 0.16 * (hh(20 + i) - 0.5)) / m;
    let amp = (0.4 + 0.4 * hh(30 + i)) / m;
    let k = TAU / (1.4 + 1.6 * hh(40 + i));
    let ph = TAU * hh(50 + i);
    let (ke, pe) = (TAU / (3.5 + 4.0 * hh(60 + i)), TAU * hh(70 + i));
    let (k2, ph2) = (k * (0.45 + 0.25 * hh(80 + i)), TAU * hh(90 + i));
    let env = 0.6 + 0.4 * (ke * y + pe).sin();
    let denv = 0.4 * ke * (ke * y + pe).cos();
    let (s1, c1) = (k * y + ph).sin_cos();
    let (s2, c2) = (k2 * y + ph2).sin_cos();
    (c + amp * env * s1 + 0.3 * amp * s2, amp * (denv * s1 + env * k * c1) + 0.3 * amp * k2 * c2)
}

/// The flowing lines' base curves across a light, and the flames a light peels off them, in a module of a light; a
/// light wider than `MODULE` (its glass's half width, m) takes as many modules side by side as its width holds, so its
/// pieces are as fine as a narrow light's (his words of 2026-11-20 on the middle lancet under the great east window,
/// 1.5 m wide: "te groot/rof", its four curves stretched over twice a clerestory light's width).
const LINES: i64 = 4;
/// The flames a module of a light peels off per metre of the light's height (the aisle lancet's four in its 4.8 m,
/// as judged beside his 15 at stage 11): the count was four a module whatever the light, laid over the whole window's
/// height, so a clerestory light (3.8 m of a 6.6 m window) took 0.6 a metre and the great east window's (5.2 of 10.1)
/// 0.4, and their strips filled the rest (stage 12's review, finding 9).
const FLAMES_PER_M: f32 = 0.83;
const MODULE: f32 = 0.36;

/// The modules side by side in a light of half width `hw`.
fn modules(hw: f32) -> i64 {
    ((hw / MODULE).round() as i64).max(1)
}

/// The flowing lines of a light at (`x`, `y`) from its axis and from the window's sill (`hw` its glass's half width,
/// `height` the window's, `lh` its hash), as his picture 15 (stage 11, K2: ours was a symmetric chain of lozenges
/// repeated down every light at one rhythm, a saddle bar across it every 0.36 m; his curves sweep and wander, vary in
/// width and end at different heights, and no bar is seen across them). Four base curves run the light's height,
/// each sweeping on its own waves (`line_at`), crossing a neighbour about 1.7 times in a square a light wide (his about
/// 2, stage 10; three gentler curves crossed 0.2 times); flames peel off them (`FLAMES_PER_M` of the light's height
/// `span`), each from its own height on the light for 0.9 to
/// 3 m: a curve leaves its parent, swells out to one side (low, as a flame does) and tapers back into it, the lens
/// between them one piece. The strips between the curves are cut across by short arcs every 1.4 to 3 m, each strip at
/// its own heights and slant, so no lead runs straight across a light. Flames ruby to amber and gold; a strip a cool
/// ground (deep teals, cobalt and greens) or, three in five, warm (his 15: red 28 %, blue and teal 18 %; ours was
/// red 12 %, blue and teal 42 %); no pale glass, no odd piece. Leads 0.047 of the
/// light across, as his (`LEAVES_LEAD`, DesignGlass::near). No iron is drawn across them: his show none, the bars
/// follow the leads.
fn leaves_at(x: f32, y: f32, hw: f32, height: f32, span: f32, lh: i64, seed: i64) -> Piece {
    let hh = |k: i64| hash3(lh, k, seed);
    let u = x / hw;
    let modules = modules(hw);
    let (lines, flames_n) = (LINES * modules, ((FLAMES_PER_M * span).round() as i64).max(1) * modules);
    let mut lead = 1.0e3f32;
    let mut mask = 0i64;
    for i in 0..lines {
        let (c, s) = line_at(i, lines, y, &hh);
        // the slope over the half width a metre: in metres a metre it is `s hw`
        lead = lead.min((u - c).abs() * hw / (1.0 + (s * hw) * (s * hw)).sqrt());
        // which side of each curve the point lies (past 63 curves, a light some 11 m wide, the sides fold together:
        // two strips there may share a cut and a glass, nothing worse)
        mask |= ((u > c) as i64) << (i % 63);
    }
    // the flames: a lens between a base curve and a curve that peels off it, t^a (1 - t)^b along its length (b > a:
    // the swell low, the long taper above)
    let mut flame = -1i64;
    let mut fmid = 0.0f32;
    for j in 0..flames_n {
        let g = |k: i64| hh(200 + 16 * j + k);
        let len = 0.9 + 2.1 * g(0);
        let y0 = (span - 0.5 * len) * g(1) - 0.3 * len;
        let t = (y - y0) / len;
        if !(0.0..1.0).contains(&t) {
            continue;
        }
        let parent = ((g(2) * lines as f32) as i64).min(lines - 1);
        let (pc, ps) = line_at(parent, lines, y, &hh);
        let side = if g(3) < 0.5 { -1.0 } else { 1.0 };
        let (a, b) = (1.0, 1.3 + 1.7 * g(4));
        let peak = (a / (a + b)).powf(a) * (b / (a + b)).powf(b);
        let wide = (0.3 + 0.3 * g(5)) / (peak * modules as f32);
        let env = t.powf(a) * (1.0 - t).powf(b);
        let denv = (a * t.powf(a - 1.0) * (1.0 - t).powf(b) - b * t.powf(a) * (1.0 - t).powf(b - 1.0)) / len;
        let (fc, fs) = (pc + side * wide * env, ps + side * wide * denv);
        lead = lead.min((u - fc).abs() * hw / (1.0 + (fs * hw) * (fs * hw)).sqrt());
        if flame < 0 && (u - pc) * side > 0.0 && (u - fc) * side < 0.0 {
            flame = j;
            fmid = ((y0 + len * a / (a + b)) / height).clamp(0.0, 1.0);
        }
    }
    let mix = |parts: [i64; 4]| parts.iter().fold(0x2545_f491_4f6c_dd1du64, |h, &p| (h ^ p as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29));
    let (id, hy, warm) = if flame >= 0 {
        (10 + 2 * (mix([lh, flame, 1, 0]) >> 34) as i64, fmid, true)
    } else {
        // the strip's own cuts: every 1.4 to 3 m, a gentle arc slanting its own way, at its own heights
        let hs = |k: i64| hash3(lh * 8 + mask, k, seed);
        let lc = 1.4 + 1.6 * hs(1);
        let (sl, bow, ph) = ((hs(2) - 0.5) * 0.8, 0.06 + 0.08 * hs(4), TAU * hs(5));
        let qy = (y + sl * x + bow * (PI * u + ph).sin() + lc * hs(3)) / lc;
        let band = qy.floor();
        let dy = sl + bow * PI / hw * (PI * u + ph).cos();
        lead = lead.min((0.5 - (qy - band - 0.5).abs()) * lc / (1.0 + dy * dy).sqrt());
        let id = 11 + 2 * (mix([lh, band as i64, mask, 0]) >> 34) as i64;
        (id, (((band + 0.5) * lc - lc * hs(3)) / height).clamp(0.0, 1.0), hash3(id, 6, seed) < 0.6)
    };
    // his 15's order (stage 12, L2): the hues lie in bands across the whole window, at the same heights in every light,
    // where ours were a mix in every light. Read by eye on his 15, from the foot of a light to its head: amber and
    // orange with teal and blue among them, red and orange through the middle, gold over it, teal and green high with
    // gold among them; a cobalt here and there; in some windows a cool foot. The window's own hash (`seed`, not the
    // light's) sets where the bands lie, so no two windows are one twice. The bands are set on the light's height
    // (`span`, from the sill to its top), the piece's place on it its own (its flame's middle, its strip's band).
    // (No deep ruby or deep cobalt: their sheets are streaked with murrey and violet, which read magenta and purple.)
    let wh = |k: i64| hash3(0x0b4d, k, seed);
    let head = 0.66 + 0.14 * wh(1);
    let heart = 0.38 + 0.16 * wh(2);
    let foot = if wh(3) < 0.5 { 0.04 + 0.1 * wh(4) } else { -1.0 };
    let hk = hash3(id, 5, seed);
    // a piece's height on the light, its band's edge wavering a little piece by piece (the bands follow the leads)
    let f = hy * height / span.max(0.1) + 0.08 * (hash3(id, 8, seed) - 0.5);
    // how near the red heart (1 at it, 0 three tenths of the light away)
    let red = (1.0 - (f - heart).abs() / 0.3).clamp(0.0, 1.0);
    let key = if f > head || f < foot {
        // the cool head (and foot): teal and green, gold flames and a few gold strips among them (no lemon yellow:
        // at her rule its pale sheets read cream, and the flowing lines have no pale piece)
        // (the teals the deep copper teal, a lighter turquoise now and then: his 15's ground lies 3.3 stops under its
        // golds, where ours read a pale cyan from the floor, stage 13 N2)
        let cool: &[Key] = if f < foot { &[BLUE, TEALD, TEALD, BLUE] } else { &[TEALD, TEAL, TEALD, GREEN, TEALD] };
        // (a gold strip in one in eight: the body's warm share, three in five, taken here put gold in a fifth of the
        // cool bands' strips and the heads read lemon beside his 15's teal, stage 13's review)
        if flame >= 0 || (warm && hk < 0.2) {
            along(&[GOLD, AMBER, GOLD], hash3(id, 9, seed), 0.0, 0.0)
        } else {
            along(cool, hash3(id, 9, seed), 0.0, 0.0)
        }
    } else if flame >= 0 || (warm && hk < 0.85) || hk < 0.25 * red {
        // the warm body: red round its heart, orange and amber under it, gold over it
        // (gold only where the red has thinned out over the heart: at her rule the gold sits on the shoulder and read
        // lemon from the floor, where hers read deep)
        let warm_keys: &[Key] = if f > heart { &[GOLD, AMBER, AMBER, RUBY, RUBY, RUBY] } else { &[AMBER, AMBER, RUBY, RUBY, RUBY] };
        along(warm_keys, red, hk, 0.35)
    } else {
        // the cool strips in the body: deep teal, now and then a turquoise, a cobalt or a green
        along(&[TEALD, TEALD, BLUE, TEAL, TEALD, GREEN, TEALD], hash3(id, 9, seed), 0.0, 0.0)
    };
    Piece { light: 0.1 + 0.3 * hy, odd: false, ..piece(key, id, lead) }
}


// ---------------------------------------------------------------- the window

/// A picture kept at a cell of `c0` from (`x0`, `y0`) and at each halving, as RGB and the opaque share, each
/// times the cell's share of glass, and that share (so a cell half off the glass counts only its glass).
#[derive(Clone, Debug, Default)]
struct Mip {
    x0: f32,
    y0: f32,
    c0: f32,
    levels: Vec<(usize, usize, Vec<[f32; 5]>)>,
}

impl Mip {
    fn build(x0: f32, y0: f32, x1: f32, y1: f32, c0: f32, f: impl Fn(f32, f32) -> [f32; 5]) -> Mip {
        let (nx, ny) = (((x1 - x0) / c0).ceil().max(1.0) as usize, ((y1 - y0) / c0).ceil().max(1.0) as usize);
        let mut v = Vec::with_capacity(nx * ny);
        for j in 0..ny {
            for i in 0..nx {
                v.push(f(x0 + (i as f32 + 0.5) * c0, y0 + (j as f32 + 0.5) * c0));
            }
        }
        let mut levels = vec![(nx, ny, v)];
        while levels.last().map(|l| l.0 > 1 || l.1 > 1).unwrap_or(false) {
            let (w, h, src) = levels.last().unwrap();
            let (w2, h2) = (w.div_ceil(2), h.div_ceil(2));
            let mut dst = Vec::with_capacity(w2 * h2);
            for j in 0..h2 {
                for i in 0..w2 {
                    let mut s = [0.0f32; 5];
                    for (di, dj) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let p = src[(2 * j + dj).min(h - 1) * w + (2 * i + di).min(w - 1)];
                        for c in 0..5 {
                            s[c] += 0.25 * p[c];
                        }
                    }
                    dst.push(s);
                }
            }
            levels.push((w2, h2, dst));
        }
        Mip { x0, y0, c0, levels }
    }

    fn bilinear(&self, l: usize, x: f32, y: f32) -> [f32; 5] {
        let (w, h, v) = &self.levels[l];
        let c = self.c0 * (1u32 << l) as f32;
        let (u, t) = ((x - self.x0) / c - 0.5, (y - self.y0) / c - 0.5);
        let (i0, j0) = (u.floor(), t.floor());
        let (fu, ft) = (u - i0, t - j0);
        let at = |i: f32, j: f32| v[(j.max(0.0) as usize).min(h - 1) * w + (i.max(0.0) as usize).min(w - 1)];
        let (a, b, c_, d) = (at(i0, j0), at(i0 + 1.0, j0), at(i0, j0 + 1.0), at(i0 + 1.0, j0 + 1.0));
        let mut o = [0.0f32; 5];
        for k in 0..5 {
            o[k] = (a[k] + (b[k] - a[k]) * fu) * (1.0 - ft) + (c_[k] + (d[k] - c_[k]) * fu) * ft;
        }
        o
    }

    /// The picture over a footprint `foot` round (`x`, `y`): the two levels round its size, blended.
    fn at(&self, x: f32, y: f32, foot: f32) -> [f32; 4] {
        let l = (foot / self.c0).max(1.0).log2().min((self.levels.len() - 1) as f32);
        let l0 = l.floor() as usize;
        let mut a = self.bilinear(l0, x, y);
        if l0 + 1 < self.levels.len() && l > l0 as f32 {
            let b = self.bilinear(l0 + 1, x, y);
            let t = l - l0 as f32;
            for k in 0..5 {
                a[k] += (b[k] - a[k]) * t;
            }
        }
        let w = 1.0 / a[4].max(1.0e-6);
        [a[0] * w, a[1] * w, a[2] * w, a[3] * w]
    }
}

/// The footprints (m) the reads change at: near alone below `NEAR`, the mip alone from `FAR`; the mip's cell.
const NEAR: f32 = 0.02;
const FAR: f32 = 0.045;
const MIP_CELL: f32 = 0.04;

/// Where a point of a part lies: in the window's frame, and for a light its place across from the light's axis, its
/// glass's half width and the light's top, a hash of the light; for a tracery circle its middle and glass radius.
struct Place {
    x: f32,
    y: f32,
    light: Option<(f32, f32, f32, i64, f32)>,
    circle: Option<(f32, f32, f32)>,
    /// Whether the point lies in the right copy of a light off the window's axis: a window of lights is laid out as
    /// his 14 and 15 are, mirrored about its middle (the lights in pairs), each light of the right half the left's
    /// twin read across its axis, cut from sheets of its own.
    mirror: bool,
    /// Whether the light's x runs against the window's (the left copy of a light off the axis, read across it).
    flip: bool,
}

fn place(win: &Window, part: &Part) -> Place {
    let side = if part.left { -1.0 } else { 1.0 };
    if let Some(rose) = win.rose {
        let n = rose.spokes as f32;
        let (x, y) = match part.index {
            0 => (part.lx, part.ly),
            1 => {
                let (u, v) = (part.lx, part.ly + rose.eye);
                let a = u.atan2(v) + part.copy as f32 * TAU / n;
                let l = u.hypot(v);
                (l * a.sin(), l * a.cos())
            }
            _ => {
                let (u, v) = (part.lx, part.ly + rose.ring);
                let a = u.atan2(v) + part.copy as f32 * PI / n;
                let l = u.hypot(v);
                (l * a.sin(), l * a.cos())
            }
        };
        return Place { x, y, light: Some((x, rose.r, rose.r, 0, 0.0)), circle: None, mirror: false, flip: false };
    }
    let t2 = 0.5 * win.sections[part.order].width;
    match win.motif(part.index) {
        Motif::Light { cx, spring, w, k, .. } => {
            // mirrored about the window's middle (his 14 and 15): a light and its twin across the axis share their
            // key and are read from the axis outward (`part.lx` is folded onto the right), so the right half is the
            // left's mirror image. A light on the axis has no twin and keeps its own design across it: folded onto
            // itself it read as a symmetric chain down its axis (stage 12, the middle low lancet), the fault his
            // words of 2026-11-20 were about
            let (x, y) = (side * (cx + part.lx), spring + part.ly);
            let lh = light_key(cx);
            let lx = if cx > 0.0 { part.lx } else { side * part.lx };
            let light = Some((lx, 0.5 * w - t2, spring + apex(w, k) - t2, lh, spring));
            Place { x, y, light, circle: None, mirror: cx > 0.0 && !part.left, flip: cx > 0.0 && part.left }
        }
        Motif::Circle { cx, cy, r, .. } => {
            let (x, y) = (side * (cx + part.lx), cy + part.ly);
            Place { x, y, light: None, circle: Some((side * cx, cy, r - t2)), mirror: false, flip: false }
        }
    }
}

/// A piece of a light's twin across the window's axis (`Place::mirror`): its glass as the left's, its sheet its own
/// (the id's low bits, which the glazing's hashes read, flipped), so a pair reads as his do, one design mirrored in
/// glass of the same colours, never one light printed twice.
fn twin(p: Piece, mirror: bool) -> Piece {
    if mirror {
        Piece { id: p.id ^ 0x2d5f_6b3b, ..p }
    } else {
        p
    }
}

/// A light's key by its axis, a tracery circle's by its middle (cm).
fn light_key(cx: f32) -> i64 {
    (cx * 100.0).round() as i64
}

fn circle_key(cx: f32, cy: f32) -> i64 {
    1_000_000_000 + (cx * 100.0).round() as i64 * 100_000 + (cy * 100.0).round() as i64
}

/// A designed window's glass: its design, its seed, what the seed dealt it and the mip of its near reads.
#[derive(Clone, Debug)]
pub struct DesignGlass {
    pub design: Design,
    seed: i64,
    tree: Tree,
    rings: Vec<Ring>,
    /// The tracery circles of a design laid out light by light, each its own small rose, by `circle_key`.
    sets: Vec<i64>,
    /// The rose's middle (a round window's), or the shards' centre of light.
    centre: [f32; 2],
    shards_n: f32,
    reach: f32,
    /// The weight of the film on this window's glass (stained.rs `FILM`).
    matt: f32,
    /// Whether the design is laid out light by light, a small rose in each tracery circle (quarries, leaves, and a
    /// rose in any window but a round one), the pattern its lights take and the window's glass's half width.
    per_light: bool,
    lights: Design,
    half: f32,
    sill: f32,
    height: f32,
    mip: Mip,
}

impl DesignGlass {
    /// Window `win`'s glass in `design`, dealt from `seed`.
    pub fn new(win: &Window, design: Design, seed: u32) -> DesignGlass {
        let mut rng = Rng::new((seed as u64).wrapping_mul(0x9e37_79b9).wrapping_add(design as u64 * 7 + 1));
        let (l, b, r, t) = win.extent();
        let (w, h) = (r - l, t - b);
        let reach = w.hypot(h);
        let mut g = DesignGlass {
            design,
            seed: (seed as i64) * 31 + design as i64,
            tree: Tree::default(),
            rings: Vec::new(),
            sets: Vec::new(),
            centre: [0.0, 0.5 * (b + t)],
            shards_n: 28.0,
            reach,
            matt: 0.95,
            per_light: matches!(design, Design::Quarries | Design::Leaves),
            lights: design,
            half: 0.5 * w,
            sill: b,
            height: h,
            mip: Mip::default(),
        };
        match design {
            Design::Tree => {
                g.tree = Tree::new(win, &mut rng);
            }
            Design::Rose => {
                // a rose only where the opening is round: a round window whole, and each round tracery opening its own
                // small rose. A lancet takes no mandala, rose or circle (his words of 2026-11-18: "die vier gecropte
                // circels naast elkaar vind ik maar niks", and his pick, "patroons zoals die linksonder of daarnaast":
                // his quarries 14 and flowing lines 15), so the lights of every other window take quarries in each
                // light or flowing lines through them all, by the window's seed
                if win.rose.is_some() {
                    g.centre = [0.0, 0.0];
                    g.rings = rings(&mut rng, reach, 1.0, 0.5 * w);
                } else {
                    g.per_light = true;
                    g.lights = if rng.random() < 0.5 { Design::Quarries } else { Design::Leaves };
                }
            }
            Design::Shards if win.rose.is_none() => {
                // the shards leave the lancets (his rule, stage 10: a window's lights take quarries or flowing lines,
                // the aisles' too); a round window keeps its shard mosaic
                g.per_light = true;
                g.lights = if rng.random() < 0.5 { Design::Quarries } else { Design::Leaves };
            }
            Design::Shards => {
                g.centre = [rng.uniform(-0.25, 0.25) * w, b + rng.uniform(0.55, 0.8) * h];
                g.shards_n = (24.0 + rng.uniform(0.0, 10.0)).round();
            }
            Design::Quarries | Design::Leaves if win.rose.is_some() => {
                // a round window has no lights to lay quarries or flowing lines in (laid across the whole rose they
                // were two columns of flat diamonds, or four curves across six metres): it takes its rose
                g.design = Design::Rose;
                g.per_light = false;
                g.centre = [0.0, 0.0];
                g.rings = rings(&mut rng, reach, 1.0, 0.5 * w);
            }
            Design::Quarries | Design::Leaves => {}
        }
        // the film on its glass by the pattern its lights take (stained.rs `FILM`): the painter's matt is gone from the
        // designed glass (stage 11), so each pattern's film is set to let through on the whole what it did under the
        // matt (glassmean, stage 10's head), the glass's light in the building kept; the tree's again after its
        // crown came down over the lights in the place of deep blue sky (it let through 1.9 times as much, and its
        // sunlit clerestory window burned white at her rule); the flowing lines' and the quarries' again when their
        // leads came to their true width (stage 11's review: the flowing lines' leads had swollen where the curves
        // lean, and the came round each light's edge had taken the design's broad lead), so their windows' light
        // stays what it was; the flowing lines' again when their hues came into his bands (stage 12, L2: more teal and
        // gold, less deep ruby and cobalt, let through a quarter more)
        g.matt = match if g.per_light { g.lights } else { g.design } {
            Design::Tree => 1.13,
            Design::Rose => 0.81,
            Design::Shards => 0.9,
            Design::Quarries => 0.97,
            Design::Leaves => 0.93,
        };
        if g.per_light {
            // no two circles alike: each tracery circle its own small rose (`ripple_at`), seeded by its key and its
            // place among the window's circles
            for (m, _) in win.motifs() {
                for side in [1.0f32, -1.0] {
                    if let Motif::Circle { cx, cy, .. } = m {
                        if side > 0.0 || cx != 0.0 {
                            g.sets.push(circle_key(side * cx, cy));
                        }
                    }
                }
            }
        }
        let c = MIP_CELL;
        let mip = Mip::build(l - c, b - c, r + c, t + c, c, |x, y| {
            let mut s = [0.0f32; 5];
            for (dx, dy) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                let (u, v) = (x + dx * c, y + dy * c);
                let probe = win.probe(u, v, 0.1);
                let wt = 0.25 * edge_in(probe.sd, 0.5 * c);
                if wt > 0.0 {
                    let (t, o) = g.near(win, &place(win, &probe.part), (-probe.sd).max(0.0), 0.5 * c);
                    s = [s[0] + wt * t[0], s[1] + wt * t[1], s[2] + wt * t[2], s[3] + wt * o, s[4] + wt];
                }
            }
            s[4] = s[4].max(1.0e-3);
            s
        });
        g.mip = mip;
        g
    }

    /// The piece at a place.
    fn piece(&self, pl: &Place, d: f32, fw: f32) -> Piece {
        let s = self.seed;
        let (x, y) = (pl.x, pl.y);
        if let (true, Some((cx, cy, rr))) = (self.per_light, pl.circle) {
            // the circle's own small rose, pale and light-dominated as her tracery's (`ripple_at`), seeded by the
            // circle, so no two circles are one rose twice
            let n = self.set(circle_key(cx, cy));
            let sc = s.wrapping_mul(1_000_003).wrapping_add(circle_key(cx, cy));
            let mut p = ripple_at(x - cx, y - cy, rr, sc);
            p.id += (n as i64 + 1) << 23;
            return p;
        }
        match if self.per_light { self.lights } else { self.design } {
            Design::Tree => self.tree.at([x, y], fw, s),
            Design::Rose => rose_at(&self.rings, x - self.centre[0], y - self.centre[1], fw, s),
            Design::Shards => shards_at(x - self.centre[0], y - self.centre[1], self.shards_n, self.reach, s),
            Design::Quarries => {
                let (lx, hw, _, lh, spring) = pl.light.unwrap_or((x, 1.0, self.sill + 1.0, 0, self.sill + 1.0));
                twin(quarries_at(lx, y - self.sill, hw, d, spring - self.sill, lh, s), pl.mirror)
            }
            Design::Leaves => {
                let (lx, hw, top, lh, _) = pl.light.unwrap_or((x, self.half, self.sill + self.height, 0, 0.0));
                twin(leaves_at(lx, y - self.sill, hw, self.height, top - self.sill, lh, s), pl.mirror)
            }
        }
    }

    /// A tracery circle's place among the window's circles (`sets`) by its key.
    fn set(&self, key: i64) -> usize {
        self.sets.iter().position(|&s| s == key).unwrap_or(0)
    }

    /// The point read near: its piece glazed and aged, the came along the glass's edge, the iron across a light. What
    /// it lets through and the share lead and iron cover.
    fn near(&self, win: &Window, pl: &Place, d: f32, fw: f32) -> ([f32; 3], f32) {
        // every cut line wavers a little, as cut by hand
        let s = self.seed;
        let wx = pl.x + 0.004 * (fnoise(pl.x, pl.y, 6.0, s + 1, 0.0) - 0.5);
        let wy = pl.y + 0.004 * (fnoise(pl.x, pl.y, 6.0, s + 2, 0.0) - 0.5);
        // (the wobble in the window's frame, turned into the light's: on the left half its x runs the other way)
        let wl = if pl.flip { pl.x - wx } else { wx - pl.x };
        let at = Place { x: wx, y: wy, light: pl.light.map(|(lx, hw, top, lh, spring)| (lx + wl, hw, top, lh, spring)), circle: pl.circle, mirror: pl.mirror, flip: pl.flip };
        let p = self.piece(&at, d, fw);
        // the leads as broad as the design's (his 14's and 15's, over their light's width), a came elsewhere
        let lights = if self.per_light { self.lights } else { self.design };
        let lead_hw = match (pl.circle, pl.light, lights) {
            // his ratio is to one light of his, which is one of our modules: a light of two modules has its pieces
            // half as wide and its leads too (at the whole light's width they were 40 mm on pieces half as wide, a
            // third of its glass lead)
            (None, Some((_, hw, ..)), Design::Leaves) => (LEAVES_LEAD * hw / modules(hw) as f32).min(LEAD_MAX),
            (None, Some((_, hw, ..)), Design::Quarries) => QUARRY_LEAD * hw,
            _ => CAME,
        };
        // the came round the glass's edge a came's width whatever the design's leads (set in the stone's groove; at a
        // flowing-lines light's 40 mm it made a black rim 2 to 4 cm inside the stone, 5 to 7 % of its glass)
        let (t, lead) = if lead_hw > CAME {
            let (t, lead) = glaze(p.key, p.id, p.lead, lead_hw + p.wide, p.trace, self.matt * p.matt, p.light, p.odd, wx, wy, fw, s);
            let rim = cover(d + 0.001, CAME * (1.0 + 0.3 * (fnoise(wx, wy, 25.0, s + 86, 0.0) - 0.5)), fw.max(0.0016));
            ([t[0] * (1.0 - rim), t[1] * (1.0 - rim), t[2] * (1.0 - rim)], 1.0 - (1.0 - lead) * (1.0 - rim))
        } else {
            // the piece's lead, or the came at the glass's edge where that lies nearer
            let (ld, lhw) = if p.lead - p.wide < d + 0.001 { (p.lead, lead_hw + p.wide) } else { (d + 0.001, lead_hw) };
            glaze(p.key, p.id, ld, lhw, p.trace, self.matt * p.matt, p.light, p.odd, wx, wy, fw, s)
        };
        // the iron across a light: the flowing lines and the tree none (his 15, 9 and 11 show none: the bars follow
        // the leads), the quarries a T-bar at each joint of their panels (`quarry_bars`), the rest the armature's
        let bar = match (win.rose, pl.light, lights) {
            (None, Some(_), Design::Leaves | Design::Tree) => 0.0,
            (None, Some((_, hw, _, _, spring)), Design::Quarries) => quarry_bars(pl.y - self.sill, hw, spring - self.sill, fw),
            (None, Some((_, _, top, _, _)), _) => armature(pl.y, win.sill, top, 0.0, fw),
            _ => 0.0,
        };
        let o = 1.0 - (1.0 - lead) * (1.0 - bar);
        ([t[0] * (1.0 - bar), t[1] * (1.0 - bar), t[2] * (1.0 - bar)], o)
    }

    /// What the window's glass lets through at a point of part `part`, `d` in from its glass's edge, seen over a
    /// footprint `foot` (m), and the share lead and iron cover.
    pub fn at(&self, win: &Window, part: &Part, d: f32, foot: f32) -> ([f32; 3], f32) {
        let pl = place(win, part);
        if foot < NEAR {
            return self.near(win, &pl, d, foot);
        }
        let m = self.mip.at(pl.x, pl.y, foot);
        let far = ([m[0], m[1], m[2]], m[3]);
        if foot >= FAR {
            return far;
        }
        let (n, no) = self.near(win, &pl, d, foot);
        let k = sstep(NEAR, FAR, foot);
        ([n[0] + (far.0[0] - n[0]) * k, n[1] + (far.0[1] - n[1]) * k, n[2] + (far.0[2] - n[2]) * k], no + (far.1 - no) * k)
    }
}
