//! Gothic window tracery as 2D signed distances, in a window's own frame: metres, `x` across (the axis at 0), `y` up
//! from the springing line, negative inside an opening (where the glass is) and positive in the stone.
//!
//! Every shape is built from circles, as a mason sets it out with compasses:
//! - the pointed arch: two arcs of radius `k w`, each centred on the springing line across the axis (`pointed`);
//! - foils: n lobe circles inside a circle, touching it and each other, the cusps the stone left where the lobes
//!   overlap (`foil`);
//! - a light (one opening under its own arch), plain or with a trefoil head: two side lobes and a pointed top lobe
//!   inside the arch (`Motif::Light`);
//! - a circle in the head, solved to touch the outer arch and to clear the lights by bisection (`Window::two_light`,
//!   `three_light`), and the spandrels left over filled with the largest circles that fit, foiled when big enough
//!   (`Window::fill`: Takayama's motif fill, done once when the window is built);
//! - the rose: a polar fold into spokes, each a light whose head points outward, a ring of foiled circles round them
//!   and a foiled eye (`Rose`);
//! - sub-arches: a pair of lights under its own arch with a circle in its head, the arch a band of stone of its own
//!   that the circles round it keep clear of (`Window::four_light`: four lights in two pairs under a rose).
//!
//! The stone between the openings is a bar of a width: every opening is shrunk by half the width of its bar
//! (`Section`), so the bars come out of the min() of the openings for free. A bar's section has a chamfer and a depth
//! in front of the glass (`Section::face`), so it has thickness when it is seen at an angle.
//!
//! Cost: a window is a short list of motifs, each with a box; a lookup tests the boxes and evaluates only the motifs
//! the point lies near (one to three, each a handful of circle tests and at most one atan2). Every distance past
//! `reach` comes back as `reach`, which is what lets the boxes skip the far motifs.

use std::f32::consts::PI;

/// A stone bar's section seen across it: its width between two openings (each opening gives up half of it), the
/// 45-degree chamfer from the glass edge in, and the depth of its front in front of the glass. Past the chamfer the
/// front rounds over to the bar's middle as a roll, so a bar catches the light along one side and not the other.
#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub width: f32,
    pub chamfer: f32,
    pub depth: f32,
}

impl Section {
    /// The stone's face at `e` metres in from the glass edge: its height in front of the glass and its slope (the
    /// rise per metre in from the edge: 1 on the chamfer, falling to 0 over the roll to the bar's middle, 0 on a
    /// plate wider than a bar).
    pub fn face(&self, e: f32) -> (f32, f32) {
        let mid = 0.5 * self.width;
        // the chamfer rises to where the roll starts, so the face has no step there
        let top = self.depth - 0.35 * (mid - self.chamfer).max(0.0);
        if e < self.chamfer {
            (top - self.chamfer + e.max(0.0), 1.0)
        } else if e < mid {
            // a quarter round from the chamfer's top to the middle, its slope 0.7 at the chamfer
            let t = (mid - e) / (mid - self.chamfer).max(1.0e-4);
            (self.depth - 0.35 * (mid - self.chamfer) * t * t, 0.7 * t)
        } else {
            (self.depth, 0.0)
        }
    }

    /// On a plate wider than a bar, `e` metres past the bar's middle (`face` is flat there): the moulding a mason
    /// runs round every opening cut in a plate, a roll as wide as the bar and a hollow behind it, so the stone between
    /// a window head's openings reads as moulded rings round each, lit on the side toward the glass and shaded on the
    /// other, and not as a flat sheet. Its slope toward the opening, read as `face`'s is; 0 on the plate past it.
    pub fn ring(&self, e: f32) -> f32 {
        let w = self.width;
        if e <= 0.0 || e >= 1.6 * w {
            0.0
        } else if e < w {
            -1.3 * (2.0 * e / w - 1.0)
        } else {
            -0.6 * (2.0 * PI * (e - w) / (0.6 * w)).sin()
        }
    }
}

/// The arcs of a pointed arch of span `w` and radius `k w` (folded: `x` >= 0) above its springing, as a vesica: the
/// arc centred across the axis, or the apex where that is nearer. Exact (iq's vesica distance).
fn arcs(x: f32, y: f32, w: f32, k: f32) -> f32 {
    let r = k * w;
    let a = r - 0.5 * w;
    let h = (r * r - a * a).max(0.0).sqrt();
    if (y - h) * a > x * h {
        (x * x + (y - h) * (y - h)).sqrt()
    } else {
        ((x + a) * (x + a) + y * y).sqrt() - r
    }
}

/// A pointed arch's opening of span `w`: the arcs of radius `k w` above the springing (k 0.5 a round arch, 1 an
/// equilateral one, 1.5 a lancet), its jambs straight down below it.
pub fn pointed(x: f32, y: f32, w: f32, k: f32) -> f32 {
    let x = x.abs();
    if y <= 0.0 {
        x - 0.5 * w
    } else {
        arcs(x, y, w, k)
    }
}

/// The apex of a pointed arch of span `w` and radius `k w` over its springing.
pub fn apex(w: f32, k: f32) -> f32 {
    w * (k - 0.25).max(0.0).sqrt()
}

/// A pointed oval of width `w` (the same arcs mirrored below the centre): a cusped head's top lobe.
fn vesica(x: f32, y: f32, w: f32, k: f32) -> f32 {
    arcs(x.abs(), y.abs(), w, k)
}

/// An `n`-foil inside a circle of radius `rr` round the origin, one lobe on top: `n` lobe circles touching the circle,
/// of radius `cusp` times the radius at which they would just touch each other, so above 1 they overlap and leave a
/// pointed cusp of stone between each pair. The lobe index (0 on top, counting the way the angle runs) comes with it.
pub fn foil(x: f32, y: f32, n: u32, rr: f32, cusp: f32) -> (f32, u32) {
    let nf = n as f32;
    let s = (PI / nf).sin();
    let f = cusp * rr * s / (1.0 + s);
    let rho = rr - f;
    let sector = 2.0 * PI / nf;
    let ang = x.atan2(y);
    let k = (ang / sector).round();
    let a = ang - k * sector;
    let len = (x * x + y * y).sqrt();
    let (qx, qy) = (len * a.cos() - rho, len * a.sin().abs());
    let lobe = (qx * qx + qy * qy).sqrt() - f;
    let core = len - rho * (PI / nf).cos();
    (lobe.min(core), (k as i32).rem_euclid(n as i32) as u32)
}

/// The head of a light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Head {
    /// The arch itself.
    Plain,
    /// Three lobes inside the arch: two round ones at the springing and a pointed one at the top, with a cusp of
    /// stone between each side lobe and the top one.
    Trefoil,
}

/// One opening of a window.
#[derive(Clone, Copy, Debug)]
pub enum Motif {
    /// A light under its own pointed arch: its axis at `cx`, its span `w` (to the middle of the bars round it), the
    /// arch's radius `k w`, springing at `spring`.
    Light { cx: f32, spring: f32, w: f32, k: f32, head: Head },
    /// A circle of radius `r` (to the middle of its bar) round (`cx`, `cy`), holding an `foil`-foil (0: plain); a
    /// `wheel` has spokes on its cusps' lines from a ringed eye, each lobe the head of a light.
    Circle { cx: f32, cy: f32, r: f32, foil: u32, wheel: bool },
}

/// A motif placed in a window: which bar it gives up half of (`order` into `Window::sections`), and its box (folded
/// x, y), out to the middle of its bar.
#[derive(Clone, Copy, Debug)]
struct Placed {
    motif: Motif,
    order: usize,
    lo: (f32, f32),
    hi: (f32, f32),
}

/// A rose: `spokes` lights between radial bars from the eye out to a ring of foiled circles (two a spoke), inside a
/// circle of radius `r` round the origin.
#[derive(Clone, Copy, Debug)]
pub struct Rose {
    pub r: f32,
    pub spokes: u32,
    /// The eye's radius (to the middle of its bar) and its foil.
    pub eye: f32,
    /// The ring circles' centres' radius and their radius.
    pub ring: f32,
    pub ring_r: f32,
    /// Where the spoke lights spring, their span there and their arch.
    pub spring: f32,
    pub light_w: f32,
    pub light_k: f32,
}

/// Which opening a point is in (or nearest to): what the glass is drawn in.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// The motif's index (`Window::motif`), or for a rose: 0 the eye, 1 a spoke light, 2 a ring circle.
    pub index: usize,
    /// Which copy: the side of the axis for a mirrored motif (0 right, 1 left), the spoke for a rose's part.
    pub copy: u32,
    /// The point in the motif's own frame: from a light's axis and springing, or from a circle's centre.
    pub lx: f32,
    pub ly: f32,
    /// The bar order round it (`Window::sections`).
    pub order: usize,
    /// Whether the point lies left of the window's axis (`lx` is folded onto the right; a rose's parts never are).
    pub left: bool,
}

/// What a lookup finds: the signed distance to the nearest glass edge (negative in the glass, at most `reach`), the
/// distance out from the window's outer edge (negative inside it), and the part.
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    pub sd: f32,
    pub outer: f32,
    pub part: Part,
}

/// A window: its outer arch (span `w`, radius `k w`, springing at 0) or a rose's circle, its sill, the bars of its
/// three orders (0 the main mullions, 1 the secondary bars, 2 the foils and cusps) and its motifs.
#[derive(Clone, Debug)]
pub struct Window {
    pub w: f32,
    pub k: f32,
    pub sill: f32,
    pub sections: [Section; 3],
    motifs: Vec<Placed>,
    /// The sub-arches: each an arch (a `Motif::Light`'s outline) over lights and a circle of the motifs, with no
    /// glass of its own, and the half width of its band of stone, which the head's circles keep clear of.
    frames: Vec<(Motif, f32)>,
    pub rose: Option<Rose>,
}

/// The three orders of bar a window of span `w` gets: the main mullions, the secondary bars, the foils' cusps.
fn sections_for(w: f32) -> [Section; 3] {
    let main = (0.075 * w).clamp(0.10, 0.22);
    [
        Section { width: main, chamfer: 0.35 * main, depth: 0.9 * main + 0.06 },
        Section { width: 0.7 * main, chamfer: 0.3 * main, depth: 0.7 * main + 0.05 },
        Section { width: 0.45 * main, chamfer: 0.2 * main, depth: 0.5 * main + 0.04 },
    ]
}

impl Motif {
    /// Its outline to the middle of its bar (the cell it fills before its bar is taken off), at the folded point.
    fn cell(&self, x: f32, y: f32) -> f32 {
        match *self {
            Motif::Light { cx, spring, w, k, .. } => pointed(x - cx, y - spring, w, k),
            Motif::Circle { cx, cy, r, .. } => ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt() - r,
        }
    }

    /// Its opening, given half its bar `t2` (and the foils' half bar `c2`), at the folded point in its own frame. A
    /// trefoil head's lobes overlap, so its cusps come to a point.
    fn open(&self, lx: f32, ly: f32, t2: f32, c2: f32) -> f32 {
        match *self {
            Motif::Light { w, k, head, .. } => {
                let arch = pointed(lx, ly, w, k) + t2;
                match head {
                    Head::Plain => arch,
                    Head::Trefoil => {
                        // the lobes are set out on the glass's own span, so the cusps keep their shape on any bar: a
                        // side lobe springs from each jamb (tangent to it), higher in a sharper arch, and a blunter
                        // pointed lobe sits under the apex, overlapping them
                        let wi = w - 2.0 * t2;
                        let x = lx.abs();
                        let fs = 0.26 * wi;
                        let ys = (0.12 + 0.16 * (k - 1.0)).max(0.06) * wi;
                        let side = ((x - (0.5 * wi - fs)).powi(2) + (ly - ys).powi(2)).sqrt() - fs;
                        let body = (x - 0.5 * wi).max(ly - ys);
                        let (wt, kt) = (0.58 * wi, (0.75 + 0.25 * (k - 1.0)).max(0.6));
                        let yt = apex(w, k) - t2 - apex(wt, kt);
                        let top = vesica(x, ly - yt, wt, kt);
                        arch.max(body.min(side).min(top))
                    }
                }
            }
            Motif::Circle { r, foil: n, wheel, .. } => {
                let len = (lx * lx + ly * ly).sqrt();
                let ring = len - (r - t2);
                if n == 0 {
                    return ring;
                }
                let open = ring.max(foil(lx, ly, n, r - t2, 1.12).0 + c2);
                if !wheel {
                    return open;
                }
                // a wheel: spokes on the cusps' lines from a ringed eye cut the core, so each lobe is the head of a
                // light running in from the eye
                let nf = n as f32;
                let rr = r - t2;
                let s = (PI / nf).sin();
                let eye = 0.32 * (rr - 1.12 * rr * s / (1.0 + s)) * (PI / nf).cos();
                let hw = 0.35 * t2;
                let sector = 2.0 * PI / nf;
                let ang = lx.atan2(ly);
                let a = ang - ((ang / sector - 0.5).round() + 0.5) * sector;
                let spoke = if len > eye { hw - len * a.sin().abs() } else { f32::NEG_INFINITY };
                open.max(spoke).max(hw - (len - eye).abs())
            }
        }
    }

    /// Its glass's signed distance at a point of its own frame (`Part::lx`, `ly`), given half its bar `t2` and the
    /// foils' half bar `c2`: what the glass is drawn inside.
    pub fn opening(&self, lx: f32, ly: f32, t2: f32, c2: f32) -> f32 {
        self.open(lx, ly, t2, c2)
    }

    /// The point in its own frame and which side of the axis it lies (folded x, the sign of the true x).
    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        match *self {
            Motif::Light { cx, spring, .. } => (x - cx, y - spring),
            Motif::Circle { cx, cy, .. } => (x - cx, y - cy),
        }
    }

    fn bounds(&self) -> ((f32, f32), (f32, f32)) {
        match *self {
            Motif::Light { cx, spring, w, k, .. } => ((cx - 0.5 * w, f32::NEG_INFINITY), (cx + 0.5 * w, spring + apex(w, k))),
            Motif::Circle { cx, cy, r, .. } => ((cx - r, cy - r), (cx + r, cy + r)),
        }
    }
}

impl Window {
    fn empty(w: f32, k: f32, sill: f32) -> Window {
        Window { w, k, sill, sections: sections_for(w), motifs: Vec::new(), frames: Vec::new(), rose: None }
    }

    fn push(&mut self, motif: Motif, order: usize) {
        let (lo, hi) = motif.bounds();
        self.motifs.push(Placed { motif, order, lo: (lo.0.max(0.0), lo.1.max(self.sill)), hi });
    }

    /// The motif `i` (`Part::index`).
    pub fn motif(&self, i: usize) -> Motif {
        self.motifs[i].motif
    }

    /// Its motifs in order (`Part::index`), each with the order of the bar round it.
    pub fn motifs(&self) -> impl Iterator<Item = (Motif, usize)> + '_ {
        self.motifs.iter().map(|p| (p.motif, p.order))
    }

    /// One light of span `w` and arch `k`, `tall` metres of jamb below the springing.
    pub fn lancet(w: f32, k: f32, tall: f32, head: Head) -> Window {
        let mut win = Window::empty(w, k, -tall);
        win.push(Motif::Light { cx: 0.0, spring: 0.0, w, k, head }, 0);
        win
    }

    /// Two lights under an outer arch of span `w`, each half of it with the same arch, a circle with an `n`-foil in
    /// the head and the spandrels filled.
    pub fn two_light(w: f32, k: f32, tall: f32, head: Head, n: u32) -> Window {
        let mut win = Window::empty(w, k, -tall);
        win.push(Motif::Light { cx: 0.25 * w, spring: 0.0, w: 0.5 * w, k, head }, 0);
        win.head_circle(n);
        win.fill(0.055 * w);
        win
    }

    /// Three lights under an outer arch of span `w`, a circle with an `n`-foil over them and the spandrels filled.
    pub fn three_light(w: f32, k: f32, tall: f32, head: Head, n: u32) -> Window {
        let mut win = Window::empty(w, k, -tall);
        let lw = w / 3.0;
        win.push(Motif::Light { cx: 0.0, spring: 0.0, w: lw, k, head }, 0);
        win.push(Motif::Light { cx: lw, spring: 0.0, w: lw, k, head }, 0);
        win.head_circle(n);
        win.fill(0.05 * w);
        win
    }

    /// Four lights under an outer arch of span `w` and radius `k w`, in two pairs, each pair under a sub-arch of its
    /// own (a blunter arch, 0.8 k) with an `m`-foiled circle in its head, the lights' heads blunter still (0.6 k); a
    /// rose (an `n`-foiled wheel as large as clears the sub-arches) in the head of the outer arch, and the spandrels
    /// left over filled. The bars are heavy, as moulded mullions are (a main bar of 7.5 % of the span): the middle
    /// mullion a main bar, each pair's own 0.85 of one (half a main bar from the inner light, half a secondary from
    /// the outer), the sub-arches' bands a little wider than their circles'.
    pub fn four_light(w: f32, k: f32, tall: f32, head: Head, n: u32, m: u32) -> Window {
        let mut win = Window::empty(w, k, -tall);
        // the foils' cusps come to a point between the lobes: their bar is thin
        let main = 0.075 * w;
        win.sections = [
            Section { width: main, chamfer: 0.3 * main, depth: 0.9 * main + 0.06 },
            Section { width: 0.7 * main, chamfer: 0.25 * main, depth: 0.7 * main + 0.05 },
            Section { width: 0.22 * main, chamfer: 0.08 * main, depth: 0.5 * main + 0.04 },
        ];
        let lw = 0.25 * w;
        let (kl, ks) = (0.6 * k, 0.8 * k);
        win.push(Motif::Light { cx: 0.5 * lw, spring: 0.0, w: lw, k: kl, head }, 0);
        win.push(Motif::Light { cx: 1.5 * lw, spring: 0.0, w: lw, k: kl, head }, 1);
        win.frames.push((Motif::Light { cx: 0.25 * w, spring: 0.0, w: 0.5 * w, k: ks, head: Head::Plain }, 0.15 * main));
        win.circle_under(0, m);
        win.head_circle_at(n, 0, true);
        win.fill(0.05 * w);
        win
    }

    /// A great window of `2 per` lights (`per` 3 or 4) under an outer arch of span `w` and radius `k w`, set out as
    /// the great windows of the Geometric style are (Lincoln's Angel Choir, Exeter's choir): each half of the lights
    /// under a sub-arch of its own with an `m`-foiled circle in its head, inside it (four lights a half) each pair under
    /// a smaller sub-arch with a quatrefoil, the lights' heads blunter still; an `n`-foiled wheel in the outer arch's
    /// head as large as clears the sub-arches, and the spandrels left over filled. A great window's bars are those of a
    /// large window, not grown with its span: a main mullion `main` wide, the lesser bars 0.7 of it, the cusps thin.
    pub fn great(w: f32, k: f32, tall: f32, head: Head, per: usize, n: u32, m: u32, main: f32) -> Window {
        let mut win = Window::empty(w, k, -tall);
        win.sections = [
            Section { width: main, chamfer: 0.3 * main, depth: 0.9 * main + 0.06 },
            Section { width: 0.7 * main, chamfer: 0.25 * main, depth: 0.7 * main + 0.05 },
            Section { width: 0.22 * main, chamfer: 0.08 * main, depth: 0.5 * main + 0.04 },
        ];
        let per = per.clamp(3, 4);
        let lw = 0.5 * w / per as f32;
        // the lights by the axis on the main bar, the pairs' outer ones on a lesser
        for i in 0..per {
            win.push(Motif::Light { cx: (i as f32 + 0.5) * lw, spring: 0.0, w: lw, k: 0.75, head }, if i == 0 || (per == 4 && i == 2) { 0 } else { 1 });
        }
        // the half's sub-arch first, then its pairs': `circle_over` reads them by index
        let half = 0.5 * w;
        win.frames.push((Motif::Light { cx: 0.5 * half, spring: 0.0, w: half, k: 0.68, head: Head::Plain }, 0.2 * main));
        if per == 4 {
            win.frames.push((Motif::Light { cx: lw, spring: 0.0, w: 2.0 * lw, k: 0.8, head: Head::Plain }, 0.12 * main));
            win.frames.push((Motif::Light { cx: 3.0 * lw, spring: 0.0, w: 2.0 * lw, k: 0.8, head: Head::Plain }, 0.12 * main));
            win.circle_under(1, 4);
            win.circle_under(2, 4);
            win.circle_over(0, m);
        } else {
            win.circle_under(0, m);
        }
        win.head_circle_at(n, 0, true);
        win.fill(0.03 * w);
        win
    }

    /// The circle in the head of sub-arch `i` as `circle_under` sets it, clear of the other sub-arches' bands too:
    /// for a sub-arch over sub-arches of its own.
    fn circle_over(&mut self, i: usize, n: u32) {
        let (frame, band) = self.frames[i];
        let Motif::Light { cx, w, k, .. } = frame else { return };
        let ro = k * w;
        let ao = ro - 0.5 * w;
        let centre = |r: f32| ((ro - band - r).powi(2) - ao * ao).max(0.0).sqrt();
        let clear = |win: &Window, r: f32| {
            let y = centre(r);
            let cells = win.motifs.iter().map(|p| p.motif.cell(cx, y)).fold(f32::INFINITY, f32::min);
            let bands = win.frames.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, (f, b))| f.cell(cx, y).abs() - b);
            bands.fold(cells, f32::min) - r
        };
        let (mut lo, mut hi) = (0.0f32, (ro - ao - band).max(0.0));
        for _ in 0..32 {
            let mid = 0.5 * (lo + hi);
            if clear(self, mid) >= 0.0 { lo = mid } else { hi = mid }
        }
        self.push(Motif::Circle { cx, cy: centre(lo), r: lo, foil: n, wheel: false }, 1);
    }

    /// A gallery's pair of openings under a containing arch of span `w`: two lights with `head` on a shaft and a
    /// quatrefoil pierced in the tympanum. Lower and blunter than a window, its bars heavier.
    pub fn gallery_pair(w: f32, tall: f32, head: Head) -> Window {
        let mut win = Window::empty(w, 1.0, -tall);
        let s = win.sections[0];
        win.sections = [
            Section { width: 1.4 * s.width, chamfer: 0.4 * s.width, depth: 1.5 * s.depth },
            Section { width: 1.1 * s.width, chamfer: 0.35 * s.width, depth: 1.2 * s.depth },
            win.sections[1],
        ];
        win.push(Motif::Light { cx: 0.25 * w, spring: 0.0, w: 0.5 * w, k: 1.0, head }, 0);
        win.head_circle(4);
        win
    }

    /// A rose of radius `r` with `spokes` lights.
    pub fn rose(r: f32, spokes: u32) -> Window {
        let mut win = Window::empty(2.0 * r, 0.5, -r);
        let n = spokes as f32;
        // two ring circles a spoke, touching each other and the rose's circle; the spokes run from the eye to just
        // under them
        let s = (PI / (2.0 * n)).sin();
        let ring_r = r * s / (1.0 + s);
        let ring = r - ring_r;
        let eye = 0.2 * r;
        let top = ring - ring_r;
        let spring = 0.72 * top;
        let light_w = 2.0 * spring * (PI / n).tan();
        let light_k = ((top - spring) / light_w).powi(2) + 0.25;
        win.sections = sections_for(0.5 * r);
        win.rose = Some(Rose { r, spokes, eye, ring, ring_r, spring, light_w, light_k: light_k.max(0.5) });
        win
    }

    /// The circle in the head: on the axis, touching the outer arch, as large as clears every light (bisection on
    /// its radius: a larger circle sits lower and comes nearer the lights, so the clearance falls as it grows).
    fn head_circle(&mut self, n: u32) {
        self.head_circle_at(n, 1, false);
    }

    /// The circle in the head as `head_circle` sets it, clear of the sub-arches' bands too, its bar of `order`, a
    /// wheel or not.
    fn head_circle_at(&mut self, n: u32, order: usize, wheel: bool) {
        let (w, k) = (self.w, self.k);
        let ro = k * w;
        let ao = ro - 0.5 * w;
        let centre = |r: f32| ((ro - r).powi(2) - ao * ao).max(0.0).sqrt();
        let clear = |win: &Window, r: f32| win.taken(0.0, centre(r)) - r;
        let (mut lo, mut hi) = (0.0f32, ro - ao);
        for _ in 0..32 {
            let mid = 0.5 * (lo + hi);
            if clear(self, mid) >= 0.0 { lo = mid } else { hi = mid }
        }
        self.push(Motif::Circle { cx: 0.0, cy: centre(lo), r: lo, foil: n, wheel }, order);
    }

    /// The circle in the head of sub-arch `i`: on its axis, touching its band from inside, as large as clears the
    /// lights under it (as `head_circle`), an `n`-foil on a secondary bar.
    fn circle_under(&mut self, i: usize, n: u32) {
        let (frame, band) = self.frames[i];
        let Motif::Light { cx, w, k, .. } = frame else { return };
        let ro = k * w;
        let ao = ro - 0.5 * w;
        let centre = |r: f32| ((ro - band - r).powi(2) - ao * ao).max(0.0).sqrt();
        let clear = |win: &Window, r: f32| {
            let y = centre(r);
            win.motifs.iter().map(|p| p.motif.cell(cx, y)).fold(f32::INFINITY, f32::min) - r
        };
        let (mut lo, mut hi) = (0.0f32, (ro - ao - band).max(0.0));
        for _ in 0..32 {
            let mid = 0.5 * (lo + hi);
            if clear(self, mid) >= 0.0 { lo = mid } else { hi = mid }
        }
        self.push(Motif::Circle { cx, cy: centre(lo), r: lo, foil: n, wheel: false }, 1);
    }

    /// The nearest sub-arch's arc at (`x`, `y`) (signed: negative inside it; past `reach`, `reach`), the half width
    /// of its band and how far the band's moulding has come in (0 at the arch's springing, 1 a quarter metre up): the
    /// line its moulding runs along. Below its springing an arch's outline is the jamb lines of the lights under it,
    /// which are mullions, not the band.
    pub fn frame_line(&self, x: f32, y: f32, reach: f32) -> (f32, f32, f32) {
        let fx = x.abs();
        let mut best = (reach, 0.0, 0.0);
        for (f, band) in &self.frames {
            let Motif::Light { spring, .. } = *f else { continue };
            if y <= spring {
                continue;
            }
            let c = f.cell(fx, y);
            if c.abs() < best.0.abs() {
                let t = ((y - spring) / 0.25).min(1.0);
                best = (c, *band, t * t * (3.0 - 2.0 * t));
            }
        }
        best
    }

    /// How far a point (folded x) lies from everything already set out in the window: the motifs' cells and the
    /// sub-arches' bands, from either side.
    fn taken(&self, x: f32, y: f32) -> f32 {
        let cells = self.motifs.iter().map(|p| p.motif.cell(x, y)).fold(f32::INFINITY, f32::min);
        self.frames.iter().map(|(f, band)| f.cell(x, y).abs() - band).fold(cells, f32::min)
    }

    /// Takayama's motif fill: the largest circle that fits in what is left of the head (inside the outer arch, above
    /// the springing, clear of every cell), placed and repeated while it is wider than `min_r`; foiled as a trefoil
    /// when large. A circle nearer the axis than its radius goes on the axis. Done once, on a grid then refined.
    fn fill(&mut self, min_r: f32) {
        let (w, k) = (self.w, self.k);
        let top = apex(w, k);
        let clearance = |win: &Window, x: f32, y: f32| (-pointed(x, y, w, k)).min(y).min(win.taken(x, y));
        // a window holds as many spandrels as its tracery leaves; each placed circle closes one, so this ends
        loop {
            let mut best = (0.0f32, 0.0f32, 0.0f32);
            let steps = 96;
            for j in 0..=steps {
                for i in 0..=steps / 2 {
                    let (x, y) = (w * i as f32 / steps as f32, top * j as f32 / steps as f32);
                    let c = clearance(self, x, y);
                    if c > best.2 {
                        best = (x, y, c);
                    }
                }
            }
            // refine: a finer grid round the best point
            let cell = w / steps as f32;
            let (bx, by, _) = best;
            for j in -8..=8 {
                for i in -8..=8 {
                    let (x, y) = ((bx + cell * i as f32 / 8.0).max(0.0), by + cell * j as f32 / 8.0);
                    let c = clearance(self, x, y);
                    if c > best.2 {
                        best = (x, y, c);
                    }
                }
            }
            let (mut x, mut y, mut r) = best;
            if x < r {
                // it would cross its mirror: the best circle on the axis instead
                let mut on = (0.0f32, 0.0f32);
                for j in 0..=8 * steps {
                    let yy = top * j as f32 / (8 * steps) as f32;
                    let c = clearance(self, 0.0, yy);
                    if c > on.1 {
                        on = (yy, c);
                    }
                }
                (x, y, r) = (0.0, on.0, on.1);
            }
            if r < min_r || self.motifs.len() >= 16 {
                break;
            }
            let foil = if r > 0.09 * w { 3 } else { 0 };
            self.push(Motif::Circle { cx: x, cy: y, r, foil, wheel: false }, 2);
        }
    }

    /// The outer edge's signed distance (negative inside the window).
    pub fn outer(&self, x: f32, y: f32) -> f32 {
        match self.rose {
            Some(rose) => (x * x + y * y).sqrt() - rose.r,
            None => pointed(x, y, self.w, self.k).max(self.sill - y),
        }
    }

    /// The glass edge's signed distance at (`x`, `y`), capped at `reach`, and the part it lies in or nearest to.
    pub fn probe(&self, x: f32, y: f32, reach: f32) -> Probe {
        let outer = self.outer(x, y);
        if let Some(rose) = self.rose {
            return self.probe_rose(&rose, x, y, outer, reach);
        }
        let fx = x.abs();
        let copy = (x < 0.0) as u32;
        let mut best = Probe { sd: reach, outer, part: Part { index: 0, copy, lx: 0.0, ly: 0.0, order: 0, left: x < 0.0 } };
        for (i, p) in self.motifs.iter().enumerate() {
            if fx < p.lo.0 - reach || fx > p.hi.0 + reach || y < p.lo.1 - reach || y > p.hi.1 + reach {
                continue;
            }
            let (lx, ly) = p.motif.local(fx, y);
            let t2 = 0.5 * self.sections[p.order].width;
            let c2 = 0.5 * self.sections[2].width;
            let sd = p.motif.open(lx, ly, t2, c2);
            if sd < best.sd {
                best.sd = sd;
                // a motif on the axis is one opening, its two halves one glass
                let on_axis = match p.motif {
                    Motif::Light { cx, .. } | Motif::Circle { cx, .. } => cx == 0.0,
                };
                let copy = if on_axis { 0 } else { copy };
                best.part = Part { index: i, copy, lx, ly, order: p.order, left: x < 0.0 };
            }
        }
        best.sd = best.sd.max(self.sill + 0.5 * self.sections[0].width - y).min(reach);
        best
    }

    fn probe_rose(&self, rose: &Rose, x: f32, y: f32, outer: f32, reach: f32) -> Probe {
        let n = rose.spokes as f32;
        let sector = 2.0 * PI / n;
        let len = (x * x + y * y).sqrt();
        let ang = x.atan2(y);
        let k = (ang / sector).round();
        let a = ang - k * sector;
        let copy = (k as i32).rem_euclid(rose.spokes as i32) as u32;
        // the spoke's frame: u across, v out from the centre
        let (u, v) = (len * a.sin(), len * a.cos());
        let [main, sec, tert] = self.sections;
        let c2 = 0.5 * tert.width;
        // the eye: a sexfoil
        let eye = Motif::Circle { cx: 0.0, cy: 0.0, r: rose.eye, foil: 6, wheel: false }.open(x, y, 0.5 * sec.width, c2);
        // a spoke's light: between the radial bars, so it widens outward, from the eye to its pointed head
        let radial = 0.5 * main.width - len * (0.5 * sector - a.abs()).max(0.0).sin();
        let head = if v > rose.spring { pointed(u, v - rose.spring, rose.light_w, rose.light_k) + 0.5 * main.width } else { f32::NEG_INFINITY };
        let light = head.max(radial).max(rose.eye + 0.5 * main.width - len);
        // the ring: a quatrefoiled circle on each spoke's axis and one on each radial bar's
        let half = 0.5 * sector;
        let k2 = (ang / half).round();
        let a2 = ang - k2 * half;
        let (u2, v2) = (len * a2.sin(), len * a2.cos());
        let ring = Motif::Circle { cx: 0.0, cy: rose.ring, r: rose.ring_r, foil: 4, wheel: false }.open(u2, v2 - rose.ring, 0.5 * sec.width, c2);
        let (mut sd, mut part) = (eye, Part { index: 0, copy: 0, lx: x, ly: y, order: 1, left: false });
        if light < sd {
            sd = light;
            part = Part { index: 1, copy, lx: u, ly: v - rose.eye, order: 0, left: false };
        }
        if ring < sd {
            sd = ring;
            part = Part { index: 2, copy: (k2 as i32).rem_euclid(2 * rose.spokes as i32) as u32, lx: u2, ly: v2 - rose.ring, order: 1, left: false };
        }
        Probe { sd: sd.max(outer + 0.5 * main.width).min(reach), outer, part }
    }

    /// The window's box: (left, bottom, right, top).
    pub fn extent(&self) -> (f32, f32, f32, f32) {
        match self.rose {
            Some(r) => (-r.r, -r.r, r.r, r.r),
            None => (-0.5 * self.w, self.sill, 0.5 * self.w, apex(self.w, self.k)),
        }
    }
}
