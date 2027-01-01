//! Finds faces in a picture with UltraFace RFB-320, read from its ONNX file. Of ONNX it knows the few
//! operators this network has; all shapes are worked out and checked once, when the file is read, so that
//! a broken or hostile file is an error then and nothing can fail later.
use std::collections::HashMap;

/// What a file may ask for at most: floats in one value and in all, steps, and multiplications in a run. Many times
/// what this network needs.
const MOST_FLOATS: usize = 1 << 22;
const MOST_HELD: usize = 1 << 26;
const MOST_STEPS: usize = 1000;
const MOST_WORK: usize = 4_000_000_000;

const WIDTH: usize = 320;
const HEIGHT: usize = 240;
/// The side of a cell of each output grid, and of the faces it looks for there, in pixels.
const GRIDS: [(usize, &[f32]); 4] = [(8, &[10., 16., 24.]), (16, &[32., 48.]), (32, &[64., 96.]), (64, &[128., 192., 256.])];
/// How far a face may be from its cell's middle, and in size, in the network's units.
const CENTER_VARIANCE: f32 = 0.1;
const SIZE_VARIANCE: f32 = 0.2;
/// How sure it must be, and how much of two faces may be the same place.
const LEAST_SCORE: f32 = 0.7;
const MOST_OVERLAP: f32 = 0.3;

/// A field of a protobuf message.
enum Wire<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    /// Four or eight bytes of a number.
    Fixed(&'a [u8]),
}

struct Fields<'a>(&'a [u8]);

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(first & 127) << shift;
        if first & 128 == 0 {
            return Some(value);
        }
    }
    None
}

impl<'a> Fields<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn read(&mut self) -> Option<(u64, Wire<'a>)> {
        let key = varint(&mut self.0)?;
        let wire = match key & 7 {
            0 => Wire::Int(varint(&mut self.0)?),
            1 => Wire::Fixed(self.take(8)?),
            2 => {
                let len = usize::try_from(varint(&mut self.0)?).ok()?;
                Wire::Bytes(self.take(len)?)
            }
            5 => Wire::Fixed(self.take(4)?),
            _ => return None,
        };
        Some((key >> 3, wire))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<(u64, Wire<'a>), String>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        Some(self.read().ok_or_else(|| {
            self.0 = &[];
            "the file is broken".to_string()
        }))
    }
}

fn text(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|_| "a name in the file is no text".into())
}

/// A repeated number, packed or one by one.
fn numbers(wire: Wire, out: &mut Vec<i64>) -> Result<(), String> {
    match wire {
        Wire::Int(value) => out.push(value as i64),
        Wire::Bytes(mut bytes) => while !bytes.is_empty() {
            out.push(varint(&mut bytes).ok_or("a list of numbers is broken")? as i64);
        }
        Wire::Fixed(_) => return Err("a list of numbers has another type".into()),
    }
    Ok(())
}

/// A constant of the file.
#[derive(Default)]
struct Tensor {
    dims: Vec<usize>,
    floats: Vec<f32>,
    ints: Vec<i64>,
}

fn size_of(dims: &[usize]) -> Result<usize, String> {
    let size = dims.iter().try_fold(1usize, |all, dim| all.checked_mul(*dim));
    size.filter(|size| (1..=MOST_FLOATS).contains(size)).ok_or_else(|| format!("a value of the shape {dims:?}"))
}

fn sizes(numbers: &[i64]) -> Result<Vec<usize>, String> {
    numbers.iter().map(|value| usize::try_from(*value).map_err(|_| format!("a size of {value}"))).collect()
}

fn tensor(bytes: &[u8]) -> Result<(&str, Tensor), String> {
    let (mut name, mut dims, mut kind, mut raw, mut out) = ("", vec![], 0, None, Tensor::default());
    for field in Fields(bytes) {
        match field? {
            (1, wire) => numbers(wire, &mut dims)?,
            (2, Wire::Int(value)) => kind = value,
            (4, Wire::Bytes(bytes) | Wire::Fixed(bytes)) => out.floats.extend(bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b))),
            (7, wire) => numbers(wire, &mut out.ints)?,
            (8, Wire::Bytes(bytes)) => name = text(bytes)?,
            (9, Wire::Bytes(bytes)) => raw = Some(bytes),
            _ => {}
        }
    }
    out.dims = sizes(&dims)?;
    let size = size_of(&out.dims)?;
    if let Some(raw) = raw {
        match kind {
            1 => out.floats = raw.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
            7 => out.ints = raw.as_chunks::<8>().0.iter().map(|b| i64::from_le_bytes(*b)).collect(),
            _ => {}
        }
    }
    let has = match kind {
        1 => out.floats.len(),
        7 => out.ints.len(),
        _ => return Err(format!("{name:?} has numbers of the type {kind}")),
    };
    if has != size || out.floats.iter().any(|v| !v.is_finite()) {
        return Err(format!("{name:?} does not hold what it says"));
    }
    Ok((name, out))
}

/// The shape of a graph's input: its name and sizes.
fn input(bytes: &[u8]) -> Result<(&str, Vec<usize>), String> {
    let (mut name, mut dims) = ("", vec![]);
    for field in Fields(bytes) {
        match field? {
            (1, Wire::Bytes(bytes)) => name = text(bytes)?,
            // A type, of a tensor, with a shape, of dimensions, with a value.
            (2, Wire::Bytes(of)) => for tensor in within(of, 1)? {
                for shape in within(tensor, 2)? {
                    for dim in within(shape, 1)? {
                        let value = Fields(dim).find_map(|field| if let Ok((1, Wire::Int(value))) = field { Some(value) } else { None });
                        dims.push(value.and_then(|value| usize::try_from(value).ok()).ok_or("an input without a fixed size")?);
                    }
                }
            },
            _ => {}
        }
    }
    Ok((name, dims))
}

/// The messages in the field `of`.
fn within(bytes: &[u8], of: u64) -> Result<Vec<&[u8]>, String> {
    Fields(bytes).filter_map(|field| match field {
        Ok((number, Wire::Bytes(bytes))) if number == of => Some(Ok(bytes)),
        Ok(_) => None,
        Err(e) => Some(Err(e)),
    }).collect()
}

#[derive(Default)]
struct Node<'a> {
    op: &'a str,
    from: Vec<&'a str>,
    to: Vec<&'a str>,
    ints: HashMap<&'a str, Vec<i64>>,
    value: Option<Tensor>,
}

impl<'a> Node<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self, String> {
        let mut out = Self::default();
        for field in Fields(bytes) {
            match field? {
                (1, Wire::Bytes(name)) => out.from.push(text(name)?),
                (2, Wire::Bytes(name)) => out.to.push(text(name)?),
                (4, Wire::Bytes(name)) => out.op = text(name)?,
                (5, Wire::Bytes(attribute)) => {
                    let (mut name, mut ints) = ("", vec![]);
                    for field in Fields(attribute) {
                        match field? {
                            (1, Wire::Bytes(bytes)) => name = text(bytes)?,
                            (3 | 8, wire) => numbers(wire, &mut ints)?,
                            // Padding by a rule's name.
                            (4, Wire::Bytes(rule)) if rule != b"NOTSET" => return Err(format!("{:?} works by a rule", out.op)),
                            (5, Wire::Bytes(bytes)) => out.value = Some(tensor(bytes)?.1),
                            _ => {}
                        }
                    }
                    out.ints.insert(name, ints);
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// An attribute of `N` numbers, or its default.
    fn sizes<const N: usize>(&self, name: &str, default: [usize; N]) -> Result<[usize; N], String> {
        let Some(ints) = self.ints.get(name) else { return Ok(default) };
        let ints = sizes(ints)?;
        ints.iter().all(|v| *v <= 4096).then_some(ints).and_then(|ints| ints.try_into().ok()).ok_or_else(|| format!("{:?} has a strange {name}", self.op))
    }
}

/// How the kernel lies along one side of the picture.
#[derive(Clone, Copy)]
struct Along {
    from: usize,
    to: usize,
    kernel: usize,
    stride: usize,
    dilation: usize,
    before: usize,
}

impl Along {
    fn new(from: usize, [kernel, stride, dilation, before, after]: [usize; 5]) -> Option<Self> {
        let covered = dilation.checked_mul(kernel.checked_sub(1)?)?;
        let room = (from + before + after).checked_sub(covered + 1)?;
        (stride > 0 && dilation > 0).then(|| Self { from, to: room / stride + 1, kernel, stride, dilation, before })
    }

    /// The outputs that kernel value `k` has an input for, and the input of the first of them.
    fn reach(&self, k: usize) -> (std::ops::Range<usize>, usize) {
        let ahead = k * self.dilation;
        let first = self.before.saturating_sub(ahead).div_ceil(self.stride);
        let end = (self.from + self.before).saturating_sub(ahead).div_ceil(self.stride).min(self.to);
        (first..end.max(first), first * self.stride + ahead - self.before.min(first * self.stride + ahead))
    }
}

/// A convolution, channels first.
struct Conv {
    weights: Vec<f32>,
    bias: Vec<f32>,
    /// Input channels that an output channel looks at, and output channels that look at the same.
    looks_at: usize,
    of_group: usize,
    down: Along,
    across: Along,
}

/// Numbers worked on at a time, so that they stay near the processor.
const TILE: usize = 2048;

impl Conv {
    fn is_pointwise(&self) -> bool {
        [self.down, self.across].iter().all(|along| (along.kernel, along.stride, along.from) == (1, 1, along.to))
    }

    fn run(&self, input: &[f32], out: &mut [f32]) {
        let (seen, made) = (self.down.from * self.across.from, self.down.to * self.across.to);
        if self.is_pointwise() {
            return self.mix(input, out, made);
        }
        for (i, (plane, bias)) in out.chunks_exact_mut(made).zip(&self.bias).enumerate() {
            plane.fill(*bias);
            let first = i / self.of_group * self.looks_at;
            let kernels = self.weights[i * self.looks_at * self.down.kernel * self.across.kernel..].chunks_exact(self.down.kernel * self.across.kernel);
            for (from, kernel) in input[first * seen..].chunks_exact(seen).zip(kernels).take(self.looks_at) {
                for (at, weight) in kernel.iter().enumerate() {
                    let ((rows, top), (columns, left)) = (self.down.reach(at / self.across.kernel), self.across.reach(at % self.across.kernel));
                    if columns.is_empty() {
                        continue;
                    }
                    for (n, row) in rows.enumerate() {
                        let from = &from[(top + n * self.down.stride) * self.across.from + left..][..self.across.from - left];
                        let to = &mut plane[row * self.across.to..][columns.clone()];
                        if self.across.stride == 1 {
                            to.iter_mut().zip(from).for_each(|(to, from)| *to += weight * from);
                        } else {
                            to.iter_mut().zip(from.iter().step_by(self.across.stride)).for_each(|(to, from)| *to += weight * from);
                        }
                    }
                }
            }
        }
    }

    /// The common case of a kernel of one: each output mixes the inputs, four at a time.
    fn mix(&self, input: &[f32], out: &mut [f32], size: usize) {
        for start in (0..size).step_by(TILE) {
            let end = (start + TILE).min(size);
            for (i, bias) in self.bias.iter().enumerate() {
                let out = &mut out[i * size + start..i * size + end];
                out.fill(*bias);
                let first = i / self.of_group * self.looks_at;
                let plane = |channel: usize| &input[(first + channel) * size + start..(first + channel) * size + end];
                let (fours, rest) = self.weights[i * self.looks_at..][..self.looks_at].as_chunks::<4>();
                for (n, w) in fours.iter().enumerate() {
                    let [a, b, c, d] = std::array::from_fn(|i| plane(n * 4 + i));
                    for ((((out, a), b), c), d) in out.iter_mut().zip(a).zip(b).zip(c).zip(d) {
                        *out += w[0] * a + w[1] * b + w[2] * c + w[3] * d;
                    }
                }
                for (n, w) in rest.iter().enumerate() {
                    out.iter_mut().zip(plane(fours.len() * 4 + n)).for_each(|(out, v)| *out += w * v);
                }
            }
        }
    }
}

/// What makes a value out of earlier ones, which it names by their place.
enum Step {
    Conv(usize, Conv),
    Relu(usize),
    Scale(usize, f32),
    Add(usize, usize),
    /// Channels first to channels last; how many.
    Turn(usize, usize),
    Copy(usize),
    Join(Vec<usize>),
}

/// The network. Value 0 is the picture, value `n` is made by step `n - 1`.
struct Net {
    steps: Vec<Step>,
    values: Vec<Vec<f32>>,
    shapes: Vec<Vec<usize>>,
    outputs: Vec<usize>,
}

impl Net {
    fn read(file: &[u8]) -> Result<Self, String> {
        let [graph] = within(file, 7)?[..] else { return Err("there is no network in the file".into()) };
        let mut constants = HashMap::new();
        for bytes in within(graph, 5)? {
            let (name, tensor) = tensor(bytes)?;
            constants.insert(name, tensor);
        }
        let inputs = within(graph, 11)?.into_iter().map(input).collect::<Result<Vec<_>, _>>()?;
        let mut open = inputs.into_iter().filter(|(name, _)| !constants.contains_key(name));
        let (Some((name, shape)), None) = (open.next(), open.next()) else { return Err("the network does not take one picture".into()) };
        let mut net = Self { steps: vec![], values: vec![vec![0.; size_of(&shape)?]], shapes: vec![shape], outputs: vec![] };
        let (mut places, mut work) = (HashMap::from([(name, 0)]), 0usize);
        let mut held = net.values[0].len();
        let nodes = within(graph, 1)?;
        if nodes.len() > MOST_STEPS {
            return Err(format!("{} steps", nodes.len()));
        }
        for bytes in nodes {
            let mut node = Node::read(bytes)?;
            let [to] = node.to[..] else { return Err(format!("{:?} has {} results", node.op, node.to.len())) };
            if node.op == "Constant" {
                constants.insert(to, node.value.take().ok_or("a constant without a value")?);
                continue;
            }
            let (step, shape) = net.step(&node, &places, &mut constants).map_err(|why| format!("{to}: {why}"))?;
            let size = size_of(&shape).map_err(|why| format!("{to}: {why}"))?;
            work = work.saturating_add(if let Step::Conv(_, conv) = &step { size.saturating_mul(conv.weights.len() / conv.bias.len()) } else { size });
            held += size;
            if work > MOST_WORK || held > MOST_HELD {
                return Err("it asks for too much work".into());
            }
            net.steps.push(step);
            net.values.push(vec![0.; size]);
            net.shapes.push(shape);
            places.insert(to, net.steps.len());
        }
        for bytes in within(graph, 12)? {
            let name = name_of(bytes)?;
            net.outputs.push(*places.get(name).ok_or_else(|| format!("nothing makes {name:?}"))?);
        }
        Ok(net)
    }

    fn step<'a>(&self, node: &Node<'a>, places: &HashMap<&'a str, usize>, constants: &mut HashMap<&'a str, Tensor>) -> Result<(Step, Vec<usize>), String> {
        let from = |i: usize| -> Result<usize, String> {
            let name = node.from.get(i).ok_or("an input is missing")?;
            places.get(name).copied().ok_or_else(|| format!("{name:?} does not exist yet"))
        };
        Ok(match node.op {
            "Conv" => {
                let from = from(0)?;
                let [1, channels, height, width] = self.shapes[from][..] else { return Err("no picture to look at".into()) };
                let weights = node.from.get(1).and_then(|name| constants.remove(name)).ok_or("no weights")?;
                let [made, looks_at, down, across] = weights.dims[..] else { return Err("weights of a strange shape".into()) };
                let bias = match node.from.get(2) {
                    Some(name) => constants.remove(name).ok_or("no bias")?.floats,
                    None => vec![0.; made],
                };
                let [groups] = node.sizes("group", [1])?;
                if groups == 0 || groups.checked_mul(looks_at) != Some(channels) || made % groups != 0 || bias.len() != made || weights.floats.len() != size_of(&weights.dims)? {
                    return Err("weights that do not fit the picture".into());
                }
                let ([sy, sx], [dy, dx], [top, left, bottom, right]) = (node.sizes("strides", [1; 2])?, node.sizes("dilations", [1; 2])?, node.sizes("pads", [0; 4])?);
                let (Some(down), Some(across)) = (Along::new(height, [down, sy, dy, top, bottom]), Along::new(width, [across, sx, dx, left, right])) else {
                    return Err("a kernel larger than the picture".into());
                };
                let shape = vec![1, made, down.to, across.to];
                (Step::Conv(from, Conv { weights: weights.floats, bias, looks_at, of_group: made / groups, down, across }), shape)
            }
            "Relu" => (Step::Relu(from(0)?), self.shapes[from(0)?].clone()),
            "Mul" => {
                let (from, by) = from(0).map(|from| (from, 1)).or_else(|_| from(1).map(|from| (from, 0)))?;
                let Some([by]) = node.from.get(by).and_then(|name| constants.get(name)).map(|by| &by.floats[..]) else { return Err("a factor that is not one number".into()) };
                (Step::Scale(from, *by), self.shapes[from].clone())
            }
            "Add" => {
                let (a, b) = (from(0)?, from(1)?);
                if self.shapes[a] != self.shapes[b] {
                    return Err("a sum of different shapes".into());
                }
                (Step::Add(a, b), self.shapes[a].clone())
            }
            "Transpose" => {
                let from = from(0)?;
                let ([1, channels, height, width], [0, 2, 3, 1]) = (&self.shapes[from][..], node.sizes("perm", [3, 2, 1, 0])?) else { return Err("an order this does not know".into()) };
                (Step::Turn(from, *channels), vec![1, *height, *width, *channels])
            }
            "Reshape" => {
                let from = from(0)?;
                let wanted = &node.from.get(1).and_then(|name| constants.get(name)).ok_or("no shape")?.ints;
                let has = self.values[from].len();
                let mut shape = wanted.iter().enumerate().map(|(i, dim)| match dim {
                    0 => self.shapes[from].get(i).copied().ok_or("a size that is not there"),
                    -1 => Ok(1),
                    _ => usize::try_from(*dim).map_err(|_| "a size below nothing"),
                }).collect::<Result<Vec<_>, _>>()?;
                let known = size_of(&shape)?;
                match wanted.iter().filter(|dim| **dim == -1).count() {
                    0 => {}
                    1 => shape.iter_mut().zip(wanted).filter(|(_, dim)| **dim == -1).for_each(|(size, _)| *size = has / known),
                    _ => return Err("a shape with two unknowns".into()),
                }
                if size_of(&shape)? != has {
                    return Err("a shape of another size".into());
                }
                (Step::Copy(from), shape)
            }
            "Concat" => {
                let parts = (0..node.from.len()).map(from).collect::<Result<Vec<_>, _>>()?;
                let mut shape = parts.first().map(|part| self.shapes[*part].clone()).ok_or("nothing to join")?;
                // With one picture only, joining along the second axis is putting one behind the other.
                let fits = |of: &Vec<usize>| of.len() == shape.len() && of.len() > 1 && of[0] == 1 && of[2..] == shape[2..];
                if node.sizes("axis", [0])? != [1] || !parts.iter().all(|part| fits(&self.shapes[*part])) {
                    return Err("parts that do not fit".into());
                }
                shape[1] = parts.iter().map(|part| self.shapes[*part][1]).sum();
                (Step::Join(parts), shape)
            }
            op => return Err(format!("{op:?} is an operator this does not know")),
        })
    }

    /// Works out all values. Ends early, with `false`, as soon as `must_end` says so.
    fn run(&mut self, must_end: impl Fn() -> bool) -> bool {
        for (i, step) in self.steps.iter().enumerate() {
            if must_end() {
                return false;
            }
            // Each step was read when only the values before it existed.
            let (before, after) = self.values.split_at_mut(i + 1);
            let out = &mut after[0][..];
            match step {
                Step::Conv(from, conv) => conv.run(&before[*from], out),
                Step::Relu(from) => out.iter_mut().zip(&before[*from]).for_each(|(out, v)| *out = v.max(0.)),
                Step::Scale(from, by) => out.iter_mut().zip(&before[*from]).for_each(|(out, v)| *out = v * by),
                Step::Add(a, b) => out.iter_mut().zip(&before[*a]).zip(&before[*b]).for_each(|((out, a), b)| *out = a + b),
                Step::Turn(from, channels) => for (c, plane) in before[*from].chunks_exact(out.len() / channels).enumerate() {
                    out[c..].iter_mut().step_by(*channels).zip(plane).for_each(|(out, v)| *out = *v);
                },
                Step::Copy(from) => out.copy_from_slice(&before[*from]),
                Step::Join(parts) => {
                    let mut at = 0;
                    for part in parts {
                        let part = &before[*part];
                        out[at..at + part.len()].copy_from_slice(part);
                        at += part.len();
                    }
                }
            }
        }
        true
    }
}

fn name_of(bytes: &[u8]) -> Result<&str, String> {
    text(within(bytes, 1)?.first().ok_or("an output without a name")?)
}

/// A face and how sure the network is. Its corners are shares of the picture, within it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub place: [f32; 4],
    pub score: f32,
}

impl Face {
    pub fn size(&self) -> f32 {
        let [x0, y0, x1, y1] = self.place;
        (x1 - x0).max(0.) * (y1 - y0).max(0.)
    }

    /// The share of both together that is common to them.
    fn overlap(&self, other: &Self) -> f32 {
        let ([ax0, ay0, ax1, ay1], [bx0, by0, bx1, by1]) = (self.place, other.place);
        let common = Self { place: [ax0.max(bx0), ay0.max(by0), ax1.min(bx1), ay1.min(by1)], score: 0. }.size();
        common / (self.size() + other.size() - common).max(f32::EPSILON)
    }
}

/// Where the network looks for faces: middle and size, in shares of the picture, in the order of its output.
fn cells() -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for (step, faces) in GRIDS {
        for y in 0..HEIGHT.div_ceil(step) {
            for x in 0..WIDTH.div_ceil(step) {
                let middle = |at: usize, side: usize| ((at as f32 + 0.5) * step as f32 / side as f32).min(1.);
                out.extend(faces.iter().map(|face| [middle(x, WIDTH), middle(y, HEIGHT), (face / WIDTH as f32).min(1.), (face / HEIGHT as f32).min(1.)]));
            }
        }
    }
    out
}

/// The face that the network's numbers for one cell mean, if it is sure of one.
fn face_at([x, y, w, h]: [f32; 4], [none, some]: [f32; 2], [dx, dy, dw, dh]: [f32; 4]) -> Option<Face> {
    let score = 1. / (1. + (none - some).exp());
    if !(score >= LEAST_SCORE) {
        return None;
    }
    let (x, y) = (x + dx * CENTER_VARIANCE * w, y + dy * CENTER_VARIANCE * h);
    let (w, h) = (w * (dw * SIZE_VARIANCE).exp() / 2., h * (dh * SIZE_VARIANCE).exp() / 2.);
    let place = [x - w, y - h, x + w, y + h];
    let face = Face { place: place.map(|v| v.clamp(0., 1.)), score };
    (place.iter().all(|v| v.is_finite()) && face.size() > 0.).then_some(face)
}

/// Keeps the surest of those that show the same face, the surest first.
fn thin_out(faces: &mut Vec<Face>) {
    faces.sort_unstable_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept = 0;
    for i in 0..faces.len() {
        if faces[..kept].iter().all(|face| face.overlap(&faces[i]) <= MOST_OVERLAP) {
            faces.swap(kept, i);
            kept += 1;
        }
    }
    faces.truncate(kept);
}

/// The picture at the network's size, stretched as in its training, channels first.
fn shrink(rgb: &[u8], width: usize, height: usize, out: &mut [f32]) {
    // For a pixel of the output: the two of the input that it lies between, and how far it is to the second.
    let between = |at: usize, from: usize, to: usize| {
        let at = ((at as f32 + 0.5) * from as f32 / to as f32 - 0.5).clamp(0., (from - 1) as f32);
        (at as usize, (at as usize + 1).min(from - 1), at.fract())
    };
    let (red, rest) = out.split_at_mut(WIDTH * HEIGHT);
    let (green, blue) = rest.split_at_mut(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        let (above, below, down) = between(y, height, HEIGHT);
        for x in 0..WIDTH {
            let (left, right, across) = between(x, width, WIDTH);
            let pixel = |row: usize, column: usize, c: usize| f32::from(rgb[(row * width + column) * 3 + c]);
            let color = |c: usize| {
                let mix = |row: usize| pixel(row, left, c) + (pixel(row, right, c) - pixel(row, left, c)) * across;
                ((mix(above) + (mix(below) - mix(above)) * down) - 127.) / 128.
            };
            let at = y * WIDTH + x;
            (red[at], green[at], blue[at]) = (color(0), color(1), color(2));
        }
    }
}

pub struct FaceFinder {
    net: Net,
    cells: Vec<[f32; 4]>,
}

impl FaceFinder {
    pub fn read(file: &[u8]) -> Result<Self, String> {
        let (net, cells) = (Net::read(file)?, cells());
        let shape = |i: usize| net.outputs.get(i).map(|at| &net.shapes[*at][..]);
        if net.shapes[0] != [1, 3, HEIGHT, WIDTH] || net.outputs.len() != 2 || shape(0) != Some(&[1, cells.len(), 2]) || shape(1) != Some(&[1, cells.len(), 4]) {
            return Err("another network than the one that finds faces".into());
        }
        Ok(Self { net, cells })
    }

    /// The faces in an RGB picture with packed rows, the surest first; `None` when `must_end` ended the search.
    pub fn find(&mut self, rgb: &[u8], width: usize, height: usize, must_end: impl Fn() -> bool) -> Option<Vec<Face>> {
        if width == 0 || height == 0 || width.checked_mul(height).and_then(|n| n.checked_mul(3)) != Some(rgb.len()) {
            return Some(vec![]);
        }
        shrink(rgb, width, height, &mut self.net.values[0]);
        if !self.net.run(must_end) {
            return None;
        }
        let [scores, places] = [0, 1].map(|i| &self.net.values[self.net.outputs[i]]);
        let numbers = scores.as_chunks::<2>().0.iter().zip(places.as_chunks::<4>().0);
        let mut faces: Vec<_> = self.cells.iter().zip(numbers).filter_map(|(cell, (score, place))| face_at(*cell, *score, *place)).collect();
        thin_out(&mut faces);
        Some(faces)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn key(out: &mut Vec<u8>, mut value: u64) {
        while value > 127 {
            out.push(value as u8 | 128);
            value >>= 7;
        }
        out.push(value as u8);
    }

    fn int(field: u64, value: i64) -> Vec<u8> {
        let mut out = vec![];
        key(&mut out, field << 3);
        key(&mut out, value as u64);
        out
    }

    fn bytes(field: u64, of: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        key(&mut out, field << 3 | 2);
        key(&mut out, of.len() as u64);
        out.extend(of);
        out
    }

    fn floats(name: &str, dims: &[i64], values: &[f32]) -> Vec<u8> {
        let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        [dims.iter().flat_map(|dim| int(1, *dim)).collect(), int(2, 1), bytes(8, name.as_bytes()), bytes(9, &raw)].concat()
    }

    fn ints(name: &str, values: &[i64]) -> Vec<u8> {
        let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        [int(1, values.len() as i64), int(2, 7), bytes(8, name.as_bytes()), bytes(9, &raw)].concat()
    }

    fn node(op: &str, from: &[&str], to: &str, attributes: &[(&str, &[i64])]) -> Vec<u8> {
        let mut out: Vec<u8> = from.iter().flat_map(|name| bytes(1, name.as_bytes())).collect();
        out.extend([bytes(2, to.as_bytes()), bytes(4, op.as_bytes())].concat());
        for (name, values) in attributes {
            out.extend(bytes(5, &[bytes(1, name.as_bytes()), values.iter().flat_map(|v| int(8, *v)).collect()].concat()));
        }
        out
    }

    fn value(name: &str, dims: &[i64]) -> Vec<u8> {
        let shape: Vec<u8> = dims.iter().flat_map(|dim| bytes(1, &int(1, *dim))).collect();
        [bytes(1, name.as_bytes()), bytes(2, &bytes(1, &bytes(2, &shape)))].concat()
    }

    fn file(shape: &[i64], constants: &[Vec<u8>], nodes: &[Vec<u8>], outputs: &[&str]) -> Vec<u8> {
        let nodes = nodes.iter().map(|node| bytes(1, node));
        let rest = constants.iter().map(|tensor| bytes(5, tensor)).chain([bytes(11, &value("in", shape))]).chain(outputs.iter().map(|name| bytes(12, &value(name, &[]))));
        bytes(7, &nodes.chain(rest).collect::<Vec<_>>().concat())
    }

    fn result(file: &[u8], input: &[f32]) -> Vec<f32> {
        let mut net = Net::read(file).unwrap();
        net.values[0].copy_from_slice(input);
        assert!(net.run(|| false));
        net.values[net.outputs[0]].clone()
    }

    /// Straight from the definition.
    fn slow(input: &[f32], [channels, h, w]: [usize; 3], weights: &[f32], [made, looks_at, kh, kw]: [usize; 4], [stride, dilation, pad]: [usize; 3]) -> Vec<f32> {
        let groups = channels / looks_at;
        let side = |from: usize, k: usize| (from + 2 * pad - dilation * (k - 1) - 1) / stride + 1;
        let mut out = vec![];
        for i in 0..made {
            for y in 0..side(h, kh) {
                for x in 0..side(w, kw) {
                    let mut sum = i as f32;
                    for (c, ky, kx) in (0..looks_at).flat_map(|c| (0..kh).flat_map(move |ky| (0..kw).map(move |kx| (c, ky, kx)))) {
                        let (Some(at_y), Some(at_x)) = ((y * stride + ky * dilation).checked_sub(pad), (x * stride + kx * dilation).checked_sub(pad)) else { continue };
                        if at_y < h && at_x < w {
                            sum += weights[((i * looks_at + c) * kh + ky) * kw + kx] * input[((i / (made / groups) * looks_at + c) * h + at_y) * w + at_x];
                        }
                    }
                    out.push(sum);
                }
            }
        }
        out
    }

    #[test]
    fn every_kind_of_convolution_is_worked_out_as_defined() {
        for (looks_at, kernel, form) in [(4, 3, [1, 1, 1]), (4, 3, [2, 1, 1]), (1, 3, [2, 1, 1]), (2, 3, [1, 3, 3]), (4, 3, [1, 5, 5]), (4, 1, [1, 1, 0]), (2, 1, [1, 1, 0]), (4, 1, [2, 1, 0]), (4, 2, [3, 2, 2]), (4, 1, [1, 1, 2])] {
            let ([channels, h, w], made) = ([4, 7, 9], 8);
            let noise = |n: usize, by: usize| (0..n).map(|i| (i * by % 23) as f32 / 8. - 1.).collect::<Vec<_>>();
            let (input, weights) = (noise(channels * h * w, 7), noise(made * looks_at * kernel * kernel, 11));
            let dims = [made, looks_at, kernel, kernel];
            let bias: Vec<_> = (0..made).map(|i| i as f32).collect();
            let [stride, dilation, pad] = form.map(|v| v as i64);
            let conv = node("Conv", &["in", "w", "b"], "out", &[("group", &[(channels / looks_at) as i64]), ("strides", &[stride; 2]), ("dilations", &[dilation; 2]), ("pads", &[pad; 4])]);
            let net = file(&[1, 4, 7, 9], &[floats("w", &dims.map(|v| v as i64), &weights), floats("b", &[made as i64], &bias)], &[conv], &["out"]);
            let (fast, right) = (result(&net, &input), slow(&input, [channels, h, w], &weights, dims, form));
            assert_eq!(fast.len(), right.len(), "{form:?}");
            assert!(fast.iter().zip(&right).all(|(a, b)| (a - b).abs() < 1e-3), "{looks_at} {kernel} {form:?}");
        }
    }

    #[test]
    fn the_other_steps_make_boxes_out_of_channels() {
        let nodes = [
            node("Relu", &["in"], "r", &[]), node("Mul", &["in", "half"], "m", &[]), node("Add", &["r", "m"], "a", &[]),
            node("Transpose", &["a"], "t", &[("perm", &[0, 2, 3, 1])]), node("Reshape", &["t", "shape"], "s", &[]), node("Concat", &["s", "s"], "out", &[("axis", &[1])]),
        ];
        let net = file(&[1, 2, 1, 2], &[floats("half", &[1], &[0.5]), ints("shape", &[1, -1, 2])], &nodes, &["out"]);
        let once = [1.5, 4.5, -1., 6.];
        assert_eq!(result(&net, &[1., -2., 3., 4.]), [once, once].concat());
        assert_eq!(Net::read(&net).unwrap().shapes.last().unwrap(), &[1, 4, 2]);
    }

    #[test]
    fn a_broken_or_hostile_file_is_an_error_and_never_a_panic() {
        let conv = |attributes: &[(&str, &[i64])]| node("Conv", &["in", "w"], "out", attributes);
        let weights = || floats("w", &[1, 1, 3, 3], &[1.; 9]);
        let good = file(&[1, 1, 5, 5], &[weights()], &[conv(&[("pads", &[1; 4])])], &["out"]);
        assert!(Net::read(&good).is_ok() && FaceFinder::read(&good).is_err());
        for len in 0..good.len() {
            let _ = Net::read(&good[..len]);
            for flip in [1, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[len] ^= flip;
                if let Ok(mut net) = Net::read(&bad) {
                    net.run(|| false);
                }
            }
        }
        for attributes in [&[("strides", &[0i64, 1][..])][..], &[("dilations", &[9, 9])], &[("pads", &[-1; 4])], &[("pads", &[i64::MAX; 4])], &[("group", &[0])], &[("group", &[2])]] {
            assert!(Net::read(&file(&[1, 1, 5, 5], &[weights()], &[conv(attributes)], &["out"])).is_err(), "{attributes:?}");
        }
        for shape in [&[1i64, 1, 1 << 40, 1 << 40][..], &[1, 1, -1, 5], &[1, 1, 0, 5], &[]] {
            assert!(Net::read(&file(shape, &[weights()], &[conv(&[])], &["out"])).is_err(), "{shape:?}");
        }
        for nodes in [vec![node("Loop", &["in"], "out", &[])], vec![node("Relu", &["out"], "out", &[])], vec![node("Reshape", &["in", "w"], "out", &[])], vec![]] {
            assert!(Net::read(&file(&[1, 1, 5, 5], &[weights()], &nodes, &["out"])).is_err());
        }
        assert!(tensor(&floats("w", &[3], &[1., 2.])).is_err() && tensor(&floats("w", &[1], &[f32::NAN])).is_err());
    }

    #[test]
    fn cells_and_numbers_make_the_right_boxes() {
        let cells = cells();
        assert_eq!(cells.len(), 4420);
        assert_eq!(cells[0], [4. / 320., 4. / 240., 10. / 320., 10. / 240.]);
        assert_eq!(cells[4419], [288. / 320., 224. / 240., 0.8, 1.]);
        // Right on its cell, but for a quarter of its width.
        let face = face_at([0.5, 0.5, 0.2, 0.4], [0., 5.], [2.5, 0., 0., 0.]).unwrap();
        assert!(face.score > 0.99 && face.place.iter().zip([0.45, 0.3, 0.65, 0.7]).all(|(a, b)| (a - b).abs() < 1e-6), "{face:?}");
        assert_eq!(face_at([0.5; 4], [1., 0.], [0.; 4]), None);
        assert_eq!(face_at([0.5; 4], [f32::NAN, 0.], [0.; 4]), None);
        assert_eq!(face_at([0.5; 4], [0., 9.], [0., 0., 1e9, 0.]), None);
        let at = |x: f32, score| Face { place: [x, 0.2, x + 0.2, 0.4], score };
        let mut faces = vec![at(0.1, 0.8), at(0.6, 0.75), at(0.12, 0.9), at(0.61, 0.71)];
        thin_out(&mut faces);
        assert_eq!(faces, [at(0.12, 0.9), at(0.6, 0.75)]);
    }

    /// A simple drawn face, no real one: skin, eyes, brows, nose and mouth.
    pub fn drawn(width: usize, height: usize, [cx, cy, size]: [f32; 3]) -> Vec<u8> {
        let mut out = Vec::with_capacity(width * height * 3);
        for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y as f32, x as f32))) {
            let (u, v) = ((x - cx) / size, (y - cy) / size);
            let round = |x: f32, y: f32, w: f32, h: f32| ((u - x) / w).powi(2) + ((v - y) / h).powi(2);
            let light = 1. - 0.35 * u.abs() - 0.1 * v;
            let mut color = [150., 160., 165.];
            if round(0., -0.12, 0.46, 0.56) < 1. { color = [55., 38., 28.] }
            if round(0., 0.05, 0.38, 0.52) < 1. { color = [222., 176., 150.].map(|c| c * light) }
            for side in [-0.16, 0.16] {
                if round(side, -0.05, 0.085, 0.04) < 1. { color = [240., 238., 235.] }
                if round(side, -0.05, 0.035, 0.04) < 1. { color = [40., 28., 22.] }
                if round(side, -0.14, 0.1, 0.018) < 1. { color = [70., 48., 36.] }
                if round(side * 0.25, 0.17, 0.022, 0.015) < 1. { color = [120., 80., 66.] }
            }
            if round(0., 0.1, 0.03, 0.09) < 1. { color = [238., 196., 172.] }
            if round(0., 0.31, 0.13, 0.035) < 1. { color = [176., 82., 80.] }
            if round(0., 0.75, 0.6, 0.22) < 1. && round(0., 0.05, 0.38, 0.52) >= 1. { color = [60., 80., 130.] }
            out.extend(color.map(|c| c.clamp(0., 255.) as u8));
        }
        out
    }

    /// The network, where it is installed.
    pub fn installed() -> Option<FaceFinder> {
        let file = std::fs::read(super::super::weights().join(super::super::FINDER)).ok()?;
        Some(FaceFinder::read(&file).unwrap())
    }

    #[test]
    fn the_installed_network_finds_a_drawn_face_where_it_is() {
        let Some(mut finder) = installed() else { return };
        let (width, height) = (640, 480);
        assert_eq!(finder.find(&vec![127; width * height * 3], width, height, || false), Some(vec![]));
        let faces = finder.find(&drawn(width, height, [400., 200., 200.]), width, height, || false).unwrap();
        assert_eq!(faces.len(), 1, "{faces:?}");
        let [x0, y0, x1, y1] = faces[0].place;
        assert!(((x0 + x1) / 2. - 400. / 640.).abs() < 0.05 && ((y0 + y1) / 2. - 210. / 480.).abs() < 0.08, "{faces:?}");
        assert_eq!(finder.find(&[], 640, 480, || false), Some(vec![]));
        assert_eq!(finder.find(&drawn(width, height, [400., 200., 200.]), width, height, || true), None);
    }
}
