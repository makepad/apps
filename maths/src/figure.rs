//! Pictures made ready to draw, off the UI thread: texels for fields, triangles for scenes in space, columns for sound.

use makepad_maths_core::graphics::{AudioGraphic, AudioView, Axis, Cell, Color, ColorMap, Graphic, Graphic2D, Graphic3D, GraphicGrid, Label, Mesh3D, Node2, Node3, Point2, Point3, Raster, RgbaRaster, Size, Style};
use makepad_maths_core::Expr;
use std::sync::Arc;

/// A number short enough to read at a glance.
pub fn short(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !(1e-4..1e7).contains(&x.abs()) {
        return if x.is_finite() { format!("{x:.3e}") } else { x.to_string() };
    }
    let digits = (4 - x.abs().log10().floor() as i32).max(0) as usize;
    let text = format!("{x:.digits$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text }
}

/// About `count` round places on an axis from `lo` to `hi`, or the places it names itself, each with what to write there.
pub fn axis_ticks(axis: &Axis, [lo, hi]: [f64; 2], count: usize) -> Vec<(f64, Expr)> {
    let number = |x: f64| Expr::string(&short(x));
    let Some(own) = &axis.ticks else { return axis.scale.ticks(lo, hi, count).into_iter().map(|t| (t, number(t))).collect() };
    let text = |e: &Expr| if let Expr::Real(x) = e { number(*x) } else if let Expr::Int(_) = e { Expr::string(&e.to_string()) } else { e.clone() };
    own.iter().filter(|(t, _)| (lo..=hi).contains(t)).map(|(t, e)| (*t, text(e))).collect()
}

/// An image, its rows from the top down.
#[derive(Clone, Debug, PartialEq)]
pub struct Texels {
    pub width: usize,
    pub height: usize,
    /// Blue in the low byte, then green, red, opacity.
    pub bgra: Vec<u32>,
}

fn bgra(c: Color) -> u32 {
    let [r, g, b, a] = c.to_bytes();
    u32::from_be_bytes([a, r, g, b])
}

/// A graphic with what its drawing needs.
#[derive(Clone, Debug)]
pub struct Figure {
    pub graphic: Arc<Graphic>,
    pub panels: Vec<Panel>,
    /// How the panels stand next to each other.
    pub columns: usize,
    pub title: Option<Expr>,
}

#[derive(Clone, Debug)]
pub enum Panel {
    /// The images of the rasters, in drawing order.
    Flat(Arc<Graphic>, Vec<Arc<Texels>>),
    Solid(Arc<Solid>),
    Geo(Arc<Graphic>),
    Score(Arc<Graphic>),
    /// The spectrogram's image; none for a waveform.
    Audio(Arc<Graphic>, Option<Arc<Texels>>),
    Value(Expr),
    Empty,
}

impl Figure {
    pub fn new(graphic: Arc<Graphic>) -> Figure {
        let mut figure = Figure { panels: Vec::new(), columns: 1, title: None, graphic: graphic.clone() };
        match &*graphic {
            Graphic::Grid(grid) => figure.add_grid(grid),
            _ => figure.panels.push(Panel::new(&graphic)),
        }
        figure
    }

    fn add_grid(&mut self, grid: &GraphicGrid) {
        self.columns = grid.columns.max(1);
        self.title.clone_from(&grid.title);
        self.panels.extend(grid.cells.iter().map(|cell| match cell {
            Cell::Graphic(g) => Panel::new(g),
            Cell::Value(e) => Panel::Value(e.clone()),
            Cell::Empty => Panel::Empty,
        }));
    }

    pub fn rows(&self) -> usize {
        self.panels.len().div_ceil(self.columns).max(1)
    }

    /// The height that suits a figure `width` wide.
    pub fn height(&self, width: f64) -> f64 {
        let cell = width / self.columns as f64;
        let tallest = self.panels.iter().map(|p| p.height(cell)).fold(0.0, f64::max);
        let title = if self.title.is_some() { 34.0 } else { 0.0 };
        title + tallest * self.rows() as f64
    }

    pub fn has_locators(&self) -> bool {
        self.panels.iter().any(|p| matches!(p, Panel::Flat(g, _) if matches!(&**g, Graphic::D2(g) if !g.locators().is_empty())))
    }
}

/// What the numbers beside a plot take of its width and height.
const FRAMED: [f64; 2] = [60.0, 38.0];
const BARE: [f64; 2] = [20.0, 22.0];
/// The height of the name of an axis.
pub const LABEL: f64 = 20.0;
/// The height of a line of title.
pub const TITLE: f64 = 30.0;

impl Panel {
    fn new(graphic: &Arc<Graphic>) -> Panel {
        match &**graphic {
            Graphic::D2(g) => Panel::Flat(graphic.clone(), rasters(g)),
            Graphic::D3(g) => Panel::Solid(Arc::new(Solid::new(g))),
            Graphic::Geo(_) => Panel::Geo(graphic.clone()),
            Graphic::Score(_) => Panel::Score(graphic.clone()),
            Graphic::Audio(a) => Panel::Audio(graphic.clone(), (a.view == AudioView::Spectrogram).then(|| spectrogram(a)).flatten().map(Arc::new)),
            // A grid inside a grid shows its first picture.
            Graphic::Grid(inner) => inner.cells.iter().find_map(|c| if let Cell::Graphic(g) = c { Some(Panel::new(g)) } else { None }).unwrap_or(Panel::Empty),
        }
    }

    fn height(&self, width: f64) -> f64 {
        use makepad_maths_core::graphics::Aspect;
        match self {
            Panel::Flat(g, _) => {
                let Graphic::D2(g) = &**g else { return 0.0 };
                let ratio = match g.frame.aspect {
                    Aspect::Ratio(r) => r,
                    Aspect::Equal => {
                        let [x, y] = g.view();
                        ((y[1] - y[0]) / (x[1] - x[0])).clamp(0.2, 3.0)
                    }
                };
                let framed = g.frame.axes || g.frame.frame || g.frame.grid;
                let [side, above] = if framed { FRAMED } else { BARE };
                let title = if g.frame.title.is_some() { TITLE - 12.0 } else { 0.0 };
                let labels = [&g.frame.x, &g.frame.y].iter().filter(|a| framed && a.label.is_some()).count() as f64 * LABEL;
                ((width - side) * ratio).clamp(120.0, 480.0) + above + title + labels
            }
            Panel::Solid(_) => (width * 0.72).clamp(220.0, 520.0),
            Panel::Geo(_) => (width * 0.5).clamp(200.0, 460.0),
            Panel::Score(_) => 170.0,
            Panel::Audio(_, None) => 190.0,
            Panel::Audio(_, Some(_)) => 280.0,
            Panel::Value(_) | Panel::Empty => 90.0,
        }
    }
}

fn rasters(g: &Graphic2D) -> Vec<Arc<Texels>> {
    let mut out = Vec::new();
    g.walk(&mut |node, _| match node {
        Node2::Raster(r) => out.push(Arc::new(texels(r))),
        Node2::RgbaRaster(r) => out.push(Arc::new(pixels(r))),
        _ => {}
    });
    out
}

/// The corners of the image a node is drawn as, in the order of [`rasters`].
pub fn image_corners(node: &Node2) -> Option<[Point2; 2]> {
    match node {
        Node2::Raster(Raster { min, max, .. }) | Node2::RgbaRaster(RgbaRaster { min, max, .. }) => Some([*min, *max]),
        _ => None,
    }
}

fn pixels(r: &RgbaRaster) -> Texels {
    let width = r.columns.max(1);
    let row = |cells: &[u8]| cells.chunks_exact(4).map(|c| u32::from_be_bytes([c[3], c[0], c[1], c[2]])).collect::<Vec<_>>();
    let bgra: Vec<u32> = r.pixels.chunks_exact(4 * width).rev().flat_map(row).collect();
    Texels { width, height: bgra.len() / width, bgra }
}

fn texels(r: &Raster) -> Texels {
    let width = r.columns.max(1);
    let height = r.values.len() / width;
    let [lo, hi] = r.range;
    let span = if hi > lo { hi - lo } else { 1.0 };
    // A long map holds exact colours, looked up by index; a short one is a ramp between its colours.
    const STEPS: usize = 1024;
    let steps = if let ColorMap::Custom(c) = &r.colors { c.len().max(STEPS) } else { STEPS };
    let table: Vec<u32> = (0..steps).map(|i| bgra(r.colors.at(i as f64 / (steps - 1) as f64))).collect();
    let color = |v: f64| if v.is_nan() { 0 } else { table[(((v - lo) / span).clamp(0.0, 1.0) * (steps - 1) as f64).round() as usize] };
    let bgra = (0..height).rev().flat_map(|j| r.values[j * width..(j + 1) * width].iter().map(|v| color(*v))).collect();
    Texels { width, height, bgra }
}

/// The window of the short-time transform, in samples.
pub const WINDOW: usize = 512;

/// The sound's strength over time (across) and frequency (upwards to half the rate), over 80 dB.
fn spectrogram(a: &AudioGraphic) -> Option<Texels> {
    let samples = a.channels.first()?;
    if samples.len() < 16 {
        return None;
    }
    let width = (samples.len() / 32).clamp(1, 640);
    let height = WINDOW / 2;
    let mut power = vec![0.0f64; width * height];
    let mut frame = vec![(0.0, 0.0); WINDOW];
    for column in 0..width {
        let middle = (column as f64 + 0.5) * samples.len() as f64 / width as f64;
        for (i, z) in frame.iter_mut().enumerate() {
            let at = middle as isize + i as isize - WINDOW as isize / 2;
            let hann = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / WINDOW as f64).cos();
            *z = (usize::try_from(at).ok().and_then(|at| samples.get(at)).copied().unwrap_or(0.0) * hann, 0.0);
        }
        fourier(&mut frame);
        for (k, z) in frame[..height].iter().enumerate() {
            power[(height - 1 - k) * width + column] = z.0 * z.0 + z.1 * z.1;
        }
    }
    let most = power.iter().copied().fold(1e-300, f64::max);
    let bgra = power.iter().map(|p| bgra(ColorMap::Inferno.at(1.0 + 10.0 * (p / most).max(1e-12).log10() / 80.0))).collect();
    Some(Texels { width, height, bgra })
}

/// The discrete Fourier transform in place; the length is a power of two.
fn fourier(z: &mut [(f64, f64)]) {
    let n = z.len();
    debug_assert!(n.is_power_of_two());
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            z.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        for k in 0..half {
            let (s, c) = (-std::f64::consts::PI * k as f64 / half as f64).sin_cos();
            for i in (k..n).step_by(2 * half) {
                let (a, b) = (z[i], z[i + half]);
                let t = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                z[i] = (a.0 + t.0, a.1 + t.1);
                z[i + half] = (a.0 - t.0, a.1 - t.1);
            }
        }
        half *= 2;
    }
}

/// How a vertex is shaded.
#[derive(Clone, Copy, PartialEq)]
enum Finish {
    /// Lit by the studio.
    Lit = 0,
    /// Its own colour.
    Flat = 1,
    /// The far walls of the box.
    Wall = 2,
    /// The lines on them.
    WallLine = 3,
    /// The light on the floor under a scene without a box.
    Floor = 4,
    /// Lit, and its colour glows: points, lines and balls.
    Polished = 5,
}

#[derive(Clone, Debug, Default)]
pub struct Triangles {
    /// Position, packed colour, normal, and the finish; for what is seen through, less than 0: its opacity, and 2 more
    /// where it has its own colour.
    pub vertices: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Triangles {
    fn count(&self) -> u32 {
        (self.vertices.len() / 8) as u32
    }

    fn position(&self, i: u32) -> V3 {
        std::array::from_fn(|k| self.vertices[i as usize * 8 + k])
    }

    /// The triangles from the farthest to the nearest, for an eye in direction `eye`.
    pub fn from_behind(&self, eye: V3) -> Vec<u32> {
        let mut order: Vec<(f32, [u32; 3])> = self.indices.chunks_exact(3).map(|t| {
            let t = [t[0], t[1], t[2]];
            (t.iter().map(|i| dot(self.position(*i), eye)).sum(), t)
        }).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        order.into_iter().flat_map(|t| t.1).collect()
    }
}

/// A scene in space as triangles, in a box around the origin whose longest edge is 1.
#[derive(Debug, Default)]
pub struct Solid {
    pub opaque: Triangles,
    /// What is seen through, drawn over all the rest.
    pub glass: Triangles,
    /// Of what is being added.
    opacity: f32,
    pub half: [f32; 3],
    /// Where to write which number along each axis.
    pub ticks: [Vec<(f32, Expr)>; 3],
    pub labels: Vec<([f32; 3], Label<Point3>)>,
    pub axis_labels: [Option<Expr>; 3],
    pub boxed: bool,
    pub view_point: [f32; 3],
    pub title: Option<Expr>,
    center: [f64; 3],
    scale: [f64; 3],
}

type V3 = [f32; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn less(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
/// How opaque a mesh is that has colours of its own: as much as the least of them.
fn least_opacity(m: &Mesh3D) -> f32 {
    m.colors.iter().map(|c| c.a).fold(1.0, f64::min) as f32
}
fn times(a: V3, s: f32) -> V3 {
    a.map(|x| x * s)
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let size = dot(a, a).sqrt();
    if size > 1e-20 && size.is_finite() { times(a, 1.0 / size) } else { [0.0, 0.0, 1.0] }
}
/// Any direction across `d`.
fn across(d: V3) -> V3 {
    unit(cross(d, if d[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }))
}

fn packed(c: Color) -> f32 {
    let [r, g, b, _] = c.to_bytes();
    f32::from(r) + 256.0 * f32::from(g) + 65536.0 * f32::from(b)
}

const PLAIN: Color = Color { r: 0.72, g: 0.79, b: 0.87, a: 1.0 };

/// A length on the screen as one in the box, which is about 450 points wide.
fn length(size: Size) -> f32 {
    match size {
        Size::Scaled(x) => x as f32,
        Size::Points(x) => (x / 450.0) as f32,
    }
}

impl Solid {
    pub fn new(g: &Graphic3D) -> Solid {
        let bounds = g.bounds();
        let range = |i: usize| g.frame.axes[i].range.or(bounds.range(i)).map_or([-1.0, 1.0], |[a, b]| if b > a { [a, b] } else { [a - 0.5, a + 0.5] });
        let ranges: [[f64; 2]; 3] = std::array::from_fn(range);
        let extent = ranges.map(|[a, b]| b - a);
        let edges = g.frame.box_ratios.unwrap_or(extent);
        let longest = edges.iter().copied().fold(1e-300, f64::max);
        let mut s = Solid {
            center: ranges.map(|[a, b]| (a + b) / 2.0),
            scale: std::array::from_fn(|i| edges[i] / longest / extent[i]),
            half: edges.map(|e| (e / longest / 2.0) as f32),
            boxed: g.frame.boxed,
            view_point: g.frame.view_point.map(|x| x as f32),
            title: g.frame.title.clone(),
            axis_labels: std::array::from_fn(|i| g.frame.axes[i].label.clone()),
            opacity: 1.0,
            ..Default::default()
        };
        if g.frame.show_axes {
            for i in 0..3 {
                let count = if s.half[i] > 0.35 { 5 } else { 3 };
                let ticks = axis_ticks(&g.frame.axes[i], ranges[i], count);
                s.ticks[i] = ticks.into_iter().map(|(t, text)| (((t - s.center[i]) * s.scale[i]) as f32, text)).collect();
            }
        }
        let mut round = 0;
        g.walk(&mut |node, _| round += usize::from(matches!(node, Node3::Sphere { .. })));
        g.walk(&mut |node, style| s.node(node, style, round));
        s.opacity = 1.0;
        if s.boxed {
            s.walls();
        } else {
            s.floor();
        }
        s
    }

    fn place(&self, p: Point3) -> V3 {
        std::array::from_fn(|i| ((p[i] - self.center[i]) * self.scale[i]) as f32)
    }

    /// A radius in the box: round things stay round in a stretched one.
    fn radius(&self, r: f64) -> f32 {
        (r.abs() * self.scale.iter().copied().fold(f64::INFINITY, f64::min)) as f32
    }

    fn layer(&mut self) -> &mut Triangles {
        if self.opacity < 1.0 { &mut self.glass } else { &mut self.opaque }
    }

    fn vertex(&mut self, p: V3, color: f32, n: V3, finish: Finish) -> u32 {
        let finish = match self.opacity {
            o if o < 1.0 => -o - if finish == Finish::Flat { 2.0 } else { 0.0 },
            _ => finish as u8 as f32,
        };
        let layer = self.layer();
        let at = layer.count();
        layer.vertices.extend([p[0], p[1], p[2], color, n[0], n[1], n[2], finish]);
        at
    }

    fn faces(&mut self, indices: impl IntoIterator<Item = u32>) {
        self.layer().indices.extend(indices);
    }

    fn quad(&mut self, corners: [V3; 4], color: f32, n: V3, finish: Finish) {
        let [a, b, c, d] = corners.map(|p| self.vertex(p, color, n, finish));
        self.faces([a, b, c, a, c, d]);
    }

    fn node(&mut self, node: &Node3, style: &Style, spheres: usize) {
        let color = style.color.unwrap_or(PLAIN);
        self.opacity = (style.opacity * color.a).clamp(0.0, 1.0) as f32;
        if self.opacity < 1.0 / 255.0 {
            return;
        }
        let ink = packed(color);
        let face = packed(style.face.unwrap_or(color));
        let thin = length(style.thickness).max(0.0016) / 2.0;
        match node {
            Node3::Points(points) => {
                let r = length(style.point_size) / 2.0;
                let fine = if points.len() > 1500 { 1 } else { 2 };
                points.iter().for_each(|p| self.sphere(self.place(*p), r, ink, fine));
            }
            Node3::Line(points) => {
                let path: Vec<V3> = points.iter().filter(|p| p.iter().all(|x| x.is_finite())).map(|p| self.place(*p)).collect();
                self.tube(&path, thin, ink, 6, Finish::Polished);
            }
            Node3::Arrow(points) => {
                let mut path: Vec<V3> = points.iter().map(|p| self.place(*p)).collect();
                let [.., from, tip] = path[..] else { return };
                let d = less(tip, from);
                let head = (dot(d, d).sqrt() * 0.4).min(0.05);
                let neck = less(tip, times(unit(d), head));
                self.cone(neck, tip, head * 0.36, ink);
                *path.last_mut().unwrap() = neck;
                self.tube(&path, thin, ink, 6, Finish::Polished);
            }
            Node3::Polygon(points) => {
                let corners: Vec<V3> = points.iter().map(|p| self.place(*p)).collect();
                let [a, b, .., last] = corners[..] else { return };
                let n = unit(cross(less(b, a), less(last, a)));
                let first = corners.iter().map(|p| self.vertex(*p, face, n, Finish::Lit)).collect::<Vec<_>>()[0];
                self.faces((1..corners.len() as u32 - 1).flat_map(|i| [first, first + i, first + i + 1]));
                if let Some(edge) = style.edge {
                    let closed: Vec<V3> = corners.iter().chain([&corners[0]]).copied().collect();
                    self.tube(&closed, thin, packed(edge), 6, Finish::Polished);
                }
            }
            Node3::Sphere { center, radius } => {
                let fine = if spheres > 1500 { 1 } else if spheres > 100 { 2 } else { 3 };
                self.sphere(self.place(*center), self.radius(*radius), ink, fine);
            }
            Node3::Cuboid { min, max } => {
                let (a, b) = (self.place(*min), self.place(*max));
                for axis in 0..3 {
                    for (side, sign) in [(a, -1.0), (b, 1.0)] {
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        let mut n = [0.0; 3];
                        n[axis] = sign;
                        let corner = |pu: V3, pv: V3| {
                            let mut p = side;
                            (p[u], p[v]) = (pu[u], pv[v]);
                            p
                        };
                        self.quad([corner(a, a), corner(b, a), corner(b, b), corner(a, b)], face, n, Finish::Lit);
                    }
                }
            }
            Node3::Cylinder { from, to, radius } => {
                let (a, b, r) = (self.place(*from), self.place(*to), self.radius(*radius));
                self.tube(&[a, b], r, ink, 14, Finish::Lit);
            }
            Node3::Cone { from, to, radius } => self.cone(self.place(*from), self.place(*to), self.radius(*radius), ink),
            Node3::Tube { path, radius } => {
                let points: Vec<V3> = path.iter().map(|p| self.place(*p)).collect();
                self.tube(&points, self.radius(*radius), ink, 10, Finish::Lit);
            }
            Node3::Text(label) => self.labels.push((self.place(label.at), label.clone())),
            Node3::Mesh(mesh) => {
                self.opacity = style.opacity.clamp(0.0, 1.0) as f32 * if mesh.colors.is_empty() { color.a as f32 } else { least_opacity(mesh) };
                self.mesh(mesh, face);
            }
            _ => {}
        }
    }

    fn mesh(&mut self, m: &Mesh3D, color: f32) {
        let first = self.layer().count();
        let paint = |i: usize| m.colors.get(i).map_or(color, |c| packed(*c));
        let placed: Vec<V3> = m.positions.iter().map(|p| self.place(*p)).collect();
        // Where the box is squeezed, a normal leans the other way.
        let normal = |n: &Point3| unit(std::array::from_fn(|i| (n[i] / self.scale[i] * self.scale[0]) as f32));
        let fits = m.triangles.iter().filter(|t| t.iter().all(|i| placed.get(*i as usize).is_some_and(|p| p.iter().zip(self.half).all(|(x, h)| x.abs() <= h * 1.001))));
        if m.normals.len() == m.positions.len() {
            let normals: Vec<V3> = m.normals.iter().map(normal).collect();
            let faces: Vec<u32> = fits.flatten().map(|i| first + i).collect();
            for (i, p) in placed.iter().enumerate() {
                self.vertex(*p, paint(i), normals[i], Finish::Lit);
            }
            self.faces(faces);
            for line in &m.lines {
                self.ribbon(line, &placed, &normals, &paint);
            }
        } else {
            for t in fits.copied().collect::<Vec<_>>() {
                let [a, b, c] = t.map(|i| placed[i as usize]);
                let n = unit(cross(less(b, a), less(c, a)));
                let corners = t.map(|i| self.vertex(placed[i as usize], paint(i as usize), n, Finish::Lit));
                self.faces(corners);
            }
        }
    }

    /// A line on a surface: a flat strip a little above it, on both sides.
    fn ribbon(&mut self, line: &[u32], placed: &[V3], normals: &[V3], paint: &dyn Fn(usize) -> f32) {
        const WIDTH: f32 = 0.0011;
        const LIFT: f32 = 0.0012;
        let inside = |i: &u32| placed.get(*i as usize).is_some_and(|p| p.iter().zip(self.half).all(|(x, h)| x.abs() <= h * 1.001));
        let runs: Vec<Vec<usize>> = line.split(|i| !inside(i)).filter(|r| r.len() > 1).map(|r| r.iter().map(|i| *i as usize).collect()).collect();
        for run in runs {
            for side in [1.0, -1.0] {
                let mut before: Option<[u32; 2]> = None;
                for (k, &i) in run.iter().enumerate() {
                    let along = less(placed[run[(k + 1).min(run.len() - 1)]], placed[run[k.saturating_sub(1)]]);
                    let n = normals[i];
                    let out = times(unit(cross(n, along)), WIDTH);
                    let p = add(placed[i], times(n, side * LIFT));
                    let now = [self.vertex(add(p, out), paint(i), n, Finish::Flat), self.vertex(less(p, out), paint(i), n, Finish::Flat)];
                    if let Some([a, b]) = before {
                        self.faces([a, b, now[1], a, now[1], now[0]]);
                    }
                    before = Some(now);
                }
            }
        }
    }

    fn sphere(&mut self, center: V3, r: f32, color: f32, fine: u32) {
        let (rings, around) = (4 * fine, 8 * fine);
        let first = self.layer().count();
        for i in 0..=rings {
            let (z, ring) = (std::f32::consts::PI * i as f32 / rings as f32).sin_cos();
            for j in 0..=around {
                let (s, c) = (std::f32::consts::TAU * j as f32 / around as f32).sin_cos();
                let n = [z * c, z * s, ring];
                self.vertex(add(center, times(n, r)), color, n, Finish::Polished);
            }
        }
        for i in 0..rings {
            for j in 0..around {
                let a = first + i * (around + 1) + j;
                let b = a + around + 1;
                self.faces([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
    }

    /// A pipe along `path` with closed ends.
    fn tube(&mut self, path: &[V3], r: f32, color: f32, sides: u32, finish: Finish) {
        let mut points: Vec<V3> = Vec::with_capacity(path.len());
        for p in path {
            if points.last().is_none_or(|q| dot(less(*p, *q), less(*p, *q)) > 1e-12) {
                points.push(*p);
            }
        }
        if points.len() < 2 {
            return;
        }
        let last = points.len() - 1;
        let mut side = across(unit(less(points[1], points[0])));
        let first = self.layer().count();
        for (i, p) in points.iter().enumerate() {
            let d = unit(less(points[(i + 1).min(last)], points[i.saturating_sub(1)]));
            // The ring turns as little as the path lets it.
            side = less(side, times(d, dot(side, d)));
            side = if dot(side, side) > 1e-8 { unit(side) } else { across(d) };
            let up = cross(d, side);
            for j in 0..=sides {
                let (s, c) = (std::f32::consts::TAU * j as f32 / sides as f32).sin_cos();
                let n = add(times(side, c), times(up, s));
                self.vertex(add(*p, times(n, r)), color, n, finish);
            }
        }
        for i in 0..last as u32 {
            for j in 0..sides {
                let a = first + i * (sides + 1) + j;
                let b = a + sides + 1;
                self.faces([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
        for (ring, n) in [(0, unit(less(points[0], points[1]))), (last as u32, unit(less(points[last], points[last - 1])))] {
            let middle = self.vertex(points[ring as usize], color, n, finish);
            for j in 0..sides {
                let a = first + ring * (sides + 1) + j;
                self.faces([middle, a, a + 1]);
            }
        }
    }

    fn cone(&mut self, from: V3, to: V3, r: f32, color: f32) {
        const SIDES: u32 = 20;
        let d = less(to, from);
        let height = dot(d, d).sqrt().max(1e-9);
        let d = unit(d);
        let (side, down) = (across(d), times(d, -1.0));
        let up = cross(d, side);
        let base = self.vertex(from, color, down, Finish::Lit);
        for j in 0..=SIDES {
            let (s, c) = (std::f32::consts::TAU * j as f32 / SIDES as f32).sin_cos();
            let out = add(times(side, c), times(up, s));
            let slope = unit(add(times(out, height), times(d, r)));
            let rim = add(from, times(out, r));
            self.vertex(rim, color, down, Finish::Lit);
            self.vertex(rim, color, slope, Finish::Lit);
            self.vertex(to, color, slope, Finish::Lit);
        }
        for j in 0..SIDES {
            let a = base + 1 + 3 * j;
            self.faces([base, a, a + 3, a + 1, a + 4, a + 5, a + 1, a + 5, a + 2]);
        }
    }

    /// The box: six walls, of which the shader leaves out those that face the reader, with lines at the ticks.
    fn walls(&mut self) {
        let h = self.half;
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for sign in [-1.0, 1.0] {
                let mut n = [0.0; 3];
                n[axis] = sign;
                let at = |a: f32, b: f32, lift: f32| {
                    let mut p = [0.0; 3];
                    (p[axis], p[u], p[v]) = (sign * (h[axis] - lift), a, b);
                    p
                };
                self.quad([at(-h[u], -h[v], 0.0), at(h[u], -h[v], 0.0), at(h[u], h[v], 0.0), at(-h[u], h[v], 0.0)], 0.0, n, Finish::Wall);
                let w = 0.0011;
                for (along, other, flip) in [(u, v, false), (v, u, true)] {
                    let inner: Vec<f32> = self.ticks[along].iter().map(|t| t.0).collect();
                    for x in inner.into_iter().chain([w - h[along], h[along] - w]) {
                        let corner = |x: f32, y: f32| if flip { at(y, x, 0.0008) } else { at(x, y, 0.0008) };
                        self.quad([corner(x - w, -h[other]), corner(x + w, -h[other]), corner(x + w, h[other]), corner(x - w, h[other])], 0.0, n, Finish::WallLine);
                    }
                }
            }
        }
    }

    fn floor(&mut self) {
        let (r, z) = (1.6, -self.half[2] - 0.03);
        self.quad([[-r, -r, z], [r, -r, z], [r, r, z], [-r, r, z]], 0.0, [0.0, 0.0, 1.0], Finish::Floor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        for (x, text) in [(0.0, "0"), (1.0, "1"), (0.333333333, "0.33333"), (-12.5, "-12.5"), (123456.0, "123456"), (1e-9, "1.000e-9"), (100.0, "100")] {
            assert_eq!(short(x), text);
        }
    }
    use makepad_maths_core::Env;

    fn figure(source: &str) -> Figure {
        match Env::with_registry(crate::kernels::registry()).value_of(source) {
            Ok(Expr::Graphic(g)) => Figure::new(g),
            other => panic!("{source}: {other:?}"),
        }
    }

    fn solid(source: &str) -> Arc<Solid> {
        match &figure(source).panels[0] {
            Panel::Solid(s) => s.clone(),
            _ => panic!("{source}"),
        }
    }

    #[test]
    fn a_raster_keeps_its_rows_the_right_way_up() {
        let f = figure("Graphics[Raster[{{0, 1}, {1, 1}}, {{0, 0}, {1, 1}}, {0, 1}, {Red, Blue}]]");
        let Panel::Flat(_, images) = &f.panels[0] else { panic!() };
        // The value 0 is at the bottom left; the image starts at the top.
        assert_eq!((images[0].width, &images[0].bgra[..]), (2, &[0xFF0000FF, 0xFF0000FF, 0xFFFF0000, 0xFF0000FF][..]));
        let f = figure("Graphics[RgbaRaster[{{4278190335, 16711808}, {65535, 4294967040}}, {{0, 0}, {1, 1}}]]");
        let Panel::Flat(_, images) = &f.panels[0] else { panic!() };
        assert_eq!((images[0].width, &images[0].bgra[..]), (2, &[0xFF0000FF, 0x00FFFFFF, 0xFFFF0000, 0x8000FF00][..]));
    }

    #[test]
    fn an_axis_shows_its_own_ticks() {
        let axis = Axis { ticks: Some(vec![(0.0, Expr::int(0)), (2.0, Expr::string("two")), (9.0, Expr::int(9))]), ..Default::default() };
        assert_eq!(axis_ticks(&axis, [0.0, 4.0], 4), [(0.0, Expr::string("0")), (2.0, Expr::string("two"))]);
        assert_eq!(axis_ticks(&Axis::default(), [0.0, 1.0], 2).last(), Some(&(1.0, Expr::string("1"))));
    }

    #[test]
    fn solids_fill_their_box_with_unit_normals() {
        for source in [
            "Graphics3D[{Sphere[{0, 0, 0}, 2], Cuboid[{3, 3, 3}, {4, 5, 6}], Cylinder[{{0, 0, 0}, {0, 0, 5}}, 1], Cone[{{1, 1, 1}, {2, 2, 2}}, 1], Tube[{{0, 0, 0}, {1, 1, 0}, {2, 0, 1}}, 0.1], Arrow[{{0, 0, 0}, {1, 2, 3}}], Point[{1, 2, 3}], Polygon[{{0, 0, 0}, {1, 0, 0}, {1, 1, 0}}]}]",
            "Plot3D[Sin[x] y, {x, -3, 3}, {y, -3, 3}, PlotPoints -> 12]",
            "ParametricPlot3D[{Cos[u] (3 + Cos[v]), Sin[u] (3 + Cos[v]), Sin[v]}, {u, 0, 2 Pi}, {v, 0, 2 Pi}, PlotPoints -> 16]",
        ] {
            let s = solid(source);
            let made = &s.opaque;
            assert!(s.glass.indices.is_empty() && !made.indices.is_empty() && made.indices.iter().all(|i| *i < made.count()), "{source}");
            for v in made.vertices.chunks_exact(8) {
                assert!((dot([v[4], v[5], v[6]], [v[4], v[5], v[6]]) - 1.0).abs() < 1e-4, "{source}: {v:?}");
                let slack = if v[7] == Finish::Floor as u8 as f32 { 2.0 } else { 0.03 };
                assert!((0..3).all(|i| v[i].abs() <= s.half[i] + slack), "{source}: {v:?}");
            }
        }
        // A torus' normals point away from its core.
        let s = solid("ParametricPlot3D[{Cos[u] (3 + Cos[v]), Sin[u] (3 + Cos[v]), Sin[v]}, {u, 0, 2 Pi}, {v, 0, 2 Pi}, PlotPoints -> 16, Mesh -> 0]");
        let outer = s.opaque.vertices.chunks_exact(8).filter(|v| v[7] == 0.0 && v[0].hypot(v[1]) > 0.49);
        assert!(outer.clone().count() > 0 && outer.clone().all(|v| (v[0] * v[4] + v[1] * v[5]).abs() > 0.4));
    }

    #[test]
    fn glass_is_a_layer_of_its_own_drawn_from_behind() {
        let s = solid("Graphics3D[{Sphere[{0, 0, 0}, 1], Opacity[0.25], Polygon[{{0, -1, -1}, {0, 1, -1}, {0, 1, 1}, {0, -1, 1}}], Polygon[{{1, -1, -1}, {1, 1, -1}, {1, 1, 1}, {1, -1, 1}}], Opacity[0], Cuboid[{0, 0, 0}, {1, 1, 1}]}]");
        assert_eq!((s.glass.count(), s.glass.indices.len()), (8, 12));
        assert!(s.glass.vertices.chunks_exact(8).all(|v| v[7] == -0.25) && s.opaque.vertices.chunks_exact(8).all(|v| v[7] > 0.0));
        let nearest = |eye: V3| s.glass.position(*s.glass.from_behind(eye).last().unwrap())[0];
        assert!(nearest([1.0, 0.0, 0.0]) > nearest([-1.0, 0.0, 0.0]));
        // The lines on a surface keep their own colour, also on a glass one.
        let Graphic::D3(mut g) = (*figure("ComplexPlot3D[z, {z, -1 - I, 1 + I}, PlotPoints -> 8, Mesh -> {{0}, {}}]").graphic).clone() else { panic!() };
        g.nodes.insert(0, Node3::Style(makepad_maths_core::graphics::Directive::Opacity(0.5)));
        let s = Solid::new(&g);
        assert!(s.glass.vertices.chunks_exact(8).any(|v| v[7] == -2.5) && s.glass.vertices.chunks_exact(8).any(|v| v[7] == -0.5));
    }

    #[test]
    fn a_spectrogram_peaks_at_the_tone() {
        let f = figure("Audio[{Table[Sin[2 Pi 1000 t], {t, 0, 0.5, 1/8000}]}, SampleRate -> 8000, View -> \"Spectrogram\"]");
        let Panel::Audio(_, Some(image)) = &f.panels[0] else { panic!() };
        let light = |row: usize| {
            let [_, r, g, b] = image.bgra[row * image.width + image.width / 2].to_be_bytes();
            u32::from(r) + u32::from(g) + u32::from(b)
        };
        let brightest = (0..image.height).max_by_key(|r| light(*r)).unwrap();
        // 1000 Hz of 4000, from the bottom.
        assert_eq!(image.height - 1 - brightest, WINDOW * 1000 / 8000);
    }
}
