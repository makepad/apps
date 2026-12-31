//! Walking policies: an ONNX multilayer perceptron, read from untrusted bytes, compiled to a flat
//! layer list and evaluated without allocating.
//!
//! The reader follows the published ONNX protobuf schema (`onnx.proto`, field numbers only) and
//! takes the graphs RL exporters write: one chain of dense, elementwise and activation nodes from
//! the one input to the one output. Anything else is a typed [`PolicyError`], never a panic.

use std::collections::HashMap;
use std::fmt;

/// Why a policy did not load or evaluate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyError {
    /// The protobuf bytes end early or break the wire format, at this byte of the message read.
    Wire { what: &'static str, at: usize },
    /// The model has no graph.
    NoGraph,
    /// The graph needs exactly one input and one output.
    Interface { inputs: usize, outputs: usize },
    /// An operator (or a variant of one) outside the supported set.
    UnsupportedOp(String),
    /// A tensor whose type, storage or value count this reader does not take.
    BadTensor { name: String, why: &'static str },
    /// A node reads a value nobody produced.
    MissingValue(String),
    /// The graph is not one chain from input to output.
    NotAChain(String),
    /// Two sizes that must agree do not.
    Shape { node: String, expected: usize, got: usize },
    /// No matrix or vector in the graph says how wide the input is.
    UnknownWidth,
    /// A weight or a bound is NaN or infinite.
    NonFinite(String),
    /// The compiled weights are larger than the file: one tensor used over and over.
    Amplified,
    /// This field of the metadata is there, but does not read as what it should be.
    Metadata(&'static str),
    /// `eval` was given a slice or scratch of the wrong size.
    BufferSize { expected: usize, got: usize },
    /// An observation or an output is NaN or infinite; the action must not be used.
    NonFiniteValue { output: bool, index: usize },
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wire { what, at } => write!(f, "malformed ONNX file: {what} at byte {at}"),
            Self::NoGraph => write!(f, "the ONNX file holds no graph"),
            Self::Interface { inputs, outputs } => write!(f, "a policy has one input and one output, this graph has {inputs} and {outputs}"),
            Self::UnsupportedOp(op) => write!(f, "unsupported operator {op}"),
            Self::BadTensor { name, why } => write!(f, "tensor {name}: {why}"),
            Self::MissingValue(name) => write!(f, "value {name} is never produced"),
            Self::NotAChain(node) => write!(f, "node {node} is not on the one chain from input to output"),
            Self::Shape { node, expected, got } => write!(f, "node {node}: expected size {expected}, got {got}"),
            Self::UnknownWidth => write!(f, "nothing in the graph says how wide its input is"),
            Self::NonFinite(name) => write!(f, "{name} holds a NaN or infinite value"),
            Self::Amplified => write!(f, "the graph reuses its tensors into more weights than the file holds"),
            Self::Metadata(field) => write!(f, "the ONNX file's {field} cannot be read"),
            Self::BufferSize { expected, got } => write!(f, "buffer of {got} values where {expected} are needed"),
            Self::NonFiniteValue { output, index } => write!(f, "{} {index} is not finite", if *output { "output" } else { "observation" }),
        }
    }
}

impl std::error::Error for PolicyError {}

/// A protobuf message being read.
struct Wire<'a> {
    bytes: &'a [u8],
    at: usize,
}

#[derive(Clone, Copy)]
enum Field<'a> {
    Varint(u64),
    /// Eight bytes, a double: nothing a policy needs.
    Fixed64,
    Bytes(&'a [u8]),
    Fixed32(u32),
}

impl<'a> Wire<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn error<T>(&self, what: &'static str) -> Result<T, PolicyError> {
        Err(PolicyError::Wire { what, at: self.at })
    }

    fn varint(&mut self) -> Result<u64, PolicyError> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let Some(&byte) = self.bytes.get(self.at) else { return self.error("a varint is cut short") };
            self.at += 1;
            let bits = u64::from(byte & 0x7f);
            if shift == 63 && bits > 1 {
                return self.error("a varint overflows 64 bits");
            }
            value |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        self.error("a varint is longer than ten bytes")
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], PolicyError> {
        let Some(bytes) = self.at.checked_add(len).and_then(|end| self.bytes.get(self.at..end)) else {
            return self.error("a field runs past the end");
        };
        self.at += len;
        Ok(bytes)
    }

    /// The next field with its number, or `None` at the end of the message.
    fn next(&mut self) -> Result<Option<(u64, Field<'a>)>, PolicyError> {
        if self.at == self.bytes.len() {
            return Ok(None);
        }
        let key = self.varint()?;
        let number = key >> 3;
        if number == 0 {
            return self.error("field number zero");
        }
        let field = match key & 7 {
            0 => Field::Varint(self.varint()?),
            1 => self.take(8).map(|_| Field::Fixed64)?,
            2 => {
                let len = self.varint()?;
                let Ok(len) = usize::try_from(len) else { return self.error("a length overflows") };
                Field::Bytes(self.take(len)?)
            }
            5 => Field::Fixed32(self.take(4)?.iter().rev().fold(0, |value, &byte| value << 8 | u32::from(byte))),
            _ => return self.error("an unknown wire type"),
        };
        Ok(Some((number, field)))
    }
}

fn text(bytes: &[u8]) -> Result<String, PolicyError> {
    std::str::from_utf8(bytes).map(str::to_owned).map_err(|e| PolicyError::Wire { what: "a name is not UTF-8", at: e.valid_up_to() })
}

/// Repeated int64s, packed or one by one.
fn push_ints(field: Field, out: &mut Vec<i64>) -> Result<(), PolicyError> {
    match field {
        Field::Varint(v) => out.push(v as i64),
        Field::Bytes(bytes) => {
            let mut wire = Wire::new(bytes);
            while wire.at < bytes.len() {
                out.push(wire.varint()? as i64);
            }
        }
        _ => return Err(PolicyError::Wire { what: "an integer field has another wire type", at: 0 }),
    }
    Ok(())
}

/// A tensor of finite `f32`s; no dims is a scalar.
#[derive(Clone, Debug, Default)]
struct Tensor {
    dims: Vec<usize>,
    values: Vec<f32>,
}

const ONNX_FLOAT: u64 = 1;

fn read_tensor(bytes: &[u8]) -> Result<(String, Tensor), PolicyError> {
    let (mut name, mut dims, mut values) = (String::new(), Vec::new(), Vec::new());
    let (mut data_type, mut raw, mut external) = (0, None, false);
    let mut wire = Wire::new(bytes);
    while let Some((number, field)) = wire.next()? {
        match (number, field) {
            (1, field) => push_ints(field, &mut dims)?,
            (2, Field::Varint(v)) => data_type = v,
            (4, Field::Fixed32(v)) => values.push(f32::from_bits(v)),
            (4, Field::Bytes(packed)) => {
                if packed.len() % 4 != 0 {
                    return wire.error("packed floats are cut short");
                }
                values.extend(packed.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
            }
            (8, Field::Bytes(b)) => name = text(b)?,
            (9, Field::Bytes(b)) => raw = Some(b),
            (13, _) => external = true,
            (14, Field::Varint(v)) => external |= v != 0,
            _ => {}
        }
    }
    let bad = |why| Err(PolicyError::BadTensor { name: name.clone(), why });
    if external {
        return bad("its data is in another file");
    }
    if data_type != ONNX_FLOAT {
        return bad("it is not float32");
    }
    if let Some(raw) = raw {
        if !values.is_empty() {
            return bad("it has both raw_data and float_data");
        }
        if raw.len() % 4 != 0 {
            return bad("its raw_data is not whole floats");
        }
        values = raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    }
    let mut count = 1usize;
    let mut sizes = Vec::with_capacity(dims.len());
    for dim in dims {
        let Some(size) = usize::try_from(dim).ok().filter(|&d| d > 0) else { return bad("a dimension is not positive") };
        let Some(product) = count.checked_mul(size) else { return bad("its dimensions overflow") };
        count = product;
        sizes.push(size);
    }
    if count != values.len() {
        return bad("its value count does not match its dimensions");
    }
    if values.iter().any(|v| !v.is_finite()) {
        return Err(PolicyError::NonFinite(name));
    }
    Ok((name, Tensor { dims: sizes, values }))
}

#[derive(Default)]
struct Attribute {
    float: Option<f32>,
    int: Option<i64>,
    tensor: Option<Tensor>,
}

#[derive(Default)]
struct Node {
    inputs: Vec<String>,
    outputs: Vec<String>,
    name: String,
    op: String,
    attributes: HashMap<String, Attribute>,
}

impl Node {
    fn read(bytes: &[u8]) -> Result<Self, PolicyError> {
        let mut node = Node::default();
        let mut domain = String::new();
        let mut wire = Wire::new(bytes);
        while let Some((number, field)) = wire.next()? {
            let Field::Bytes(bytes) = field else { continue };
            match number {
                1 => node.inputs.push(text(bytes)?),
                2 => node.outputs.push(text(bytes)?),
                3 => node.name = text(bytes)?,
                4 => node.op = text(bytes)?,
                5 => {
                    let (name, attribute) = read_attribute(bytes)?;
                    node.attributes.insert(name, attribute);
                }
                7 => domain = text(bytes)?,
                _ => {}
            }
        }
        if !domain.is_empty() && domain != "ai.onnx" {
            return Err(PolicyError::UnsupportedOp(format!("{domain}.{}", node.op)));
        }
        if node.name.is_empty() {
            node.name = node.outputs.first().cloned().unwrap_or_default();
        }
        // Trailing optional inputs may be written as empty names.
        while node.inputs.last().is_some_and(String::is_empty) {
            node.inputs.pop();
        }
        Ok(node)
    }

    fn float(&self, name: &str, default: f32) -> Result<f32, PolicyError> {
        let value = self.attributes.get(name).and_then(|a| a.float).unwrap_or(default);
        if value.is_finite() { Ok(value) } else { Err(PolicyError::NonFinite(format!("{}.{name}", self.name))) }
    }

    fn int(&self, name: &str) -> i64 {
        self.attributes.get(name).and_then(|a| a.int).unwrap_or(0)
    }

    fn unsupported<T>(&self, why: &str) -> Result<T, PolicyError> {
        Err(PolicyError::UnsupportedOp(format!("{} ({why})", self.op)))
    }

    fn arity(&self, least: usize, most: usize) -> Result<(), PolicyError> {
        if self.outputs.len() == 1 && (least..=most).contains(&self.inputs.len()) { Ok(()) } else { self.unsupported("wrong number of inputs or outputs") }
    }
}

fn read_attribute(bytes: &[u8]) -> Result<(String, Attribute), PolicyError> {
    let (mut name, mut attribute) = (String::new(), Attribute::default());
    let mut wire = Wire::new(bytes);
    while let Some((number, field)) = wire.next()? {
        match (number, field) {
            (1, Field::Bytes(b)) => name = text(b)?,
            (2, Field::Fixed32(v)) => attribute.float = Some(f32::from_bits(v)),
            (3, Field::Varint(v)) => attribute.int = Some(v as i64),
            (5, Field::Bytes(b)) => attribute.tensor = Some(read_tensor(b)?.1),
            _ => {}
        }
    }
    Ok((name, attribute))
}

/// A graph input or output: its name and, where the file says it, the size of its last dimension.
struct ValueInfo {
    name: String,
    width: Option<usize>,
}

impl ValueInfo {
    fn read(bytes: &[u8]) -> Result<Self, PolicyError> {
        let mut info = ValueInfo { name: String::new(), width: None };
        let mut wire = Wire::new(bytes);
        while let Some((number, field)) = wire.next()? {
            match (number, field) {
                (1, Field::Bytes(b)) => info.name = text(b)?,
                (2, Field::Bytes(b)) => {
                    // TypeProto.tensor_type (1) . shape (2) . dim (1), the last one, . dim_value (1).
                    let shape = last_message(b, 1)?.map_or(Ok(None), |tensor| last_message(tensor, 2))?;
                    let dim = shape.map_or(Ok(None), |shape| last_message(shape, 1))?;
                    let mut dim = Wire::new(dim.unwrap_or_default());
                    while let Some((number, field)) = dim.next()? {
                        if let (1, Field::Varint(v)) = (number, field) {
                            info.width = usize::try_from(v as i64).ok().filter(|&w| w > 0);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(info)
    }
}

/// The last length-delimited field `wanted` of a message.
fn last_message(bytes: &[u8], wanted: u64) -> Result<Option<&[u8]>, PolicyError> {
    let (mut wire, mut last) = (Wire::new(bytes), None);
    while let Some((number, field)) = wire.next()? {
        if let (true, Field::Bytes(b)) = (number == wanted, field) {
            last = Some(b);
        }
    }
    Ok(last)
}

#[derive(Default)]
struct Graph {
    nodes: Vec<Node>,
    constants: HashMap<String, Tensor>,
    inputs: Vec<ValueInfo>,
    outputs: Vec<ValueInfo>,
}

impl Graph {
    fn read(model: &[u8]) -> Result<Self, PolicyError> {
        let bytes = last_message(model, 7)?.ok_or(PolicyError::NoGraph)?;
        let mut graph = Graph::default();
        let mut wire = Wire::new(bytes);
        while let Some((number, field)) = wire.next()? {
            let Field::Bytes(bytes) = field else { continue };
            match number {
                1 => {
                    let mut node = Node::read(bytes)?;
                    if node.op != "Constant" {
                        graph.nodes.push(node);
                        continue;
                    }
                    node.arity(0, 0)?;
                    let tensor = match node.attributes.remove("value").and_then(|a| a.tensor) {
                        Some(tensor) => tensor,
                        None => match node.attributes.get("value_float").and_then(|a| a.float) {
                            Some(_) => Tensor { dims: Vec::new(), values: vec![node.float("value_float", 0.)?] },
                            None => return node.unsupported("a value that is not float32"),
                        },
                    };
                    graph.constants.insert(node.outputs.remove(0), tensor);
                }
                5 => {
                    let (name, tensor) = read_tensor(bytes)?;
                    graph.constants.insert(name, tensor);
                }
                11 => graph.inputs.push(ValueInfo::read(bytes)?),
                12 => graph.outputs.push(ValueInfo::read(bytes)?),
                _ => {}
            }
        }
        // Older exporters list the weights among the inputs too.
        graph.inputs.retain(|input| !graph.constants.contains_key(&input.name));
        Ok(graph)
    }

    fn constant(&self, name: &str) -> Result<&Tensor, PolicyError> {
        self.constants.get(name).ok_or_else(|| PolicyError::MissingValue(name.to_owned()))
    }
}

/// One step of a compiled policy. Offsets index the policy's one weight array.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Layer {
    /// `out[r] = dot(weights[r], in) + bias[r]`; `outputs` rows of `inputs` weights, then the biases.
    Dense { at: usize, inputs: usize, outputs: usize },
    /// `x * mul + add`, one pair for every element.
    Scale { mul: f32, add: f32 },
    /// Element by element by a vector.
    AddVector { at: usize },
    MulVector { at: usize },
    Relu,
    Elu { alpha: f32 },
    Tanh,
    Clip { low: f32, high: f32 },
}

/// What the exporter wrote about the policy beside its graph. A field the file does not have, or has
/// nothing in, is empty: whoever needs it checks it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PolicyMetadata {
    /// The joints in the order of the policy's actions and joint observations.
    pub joint_names: Vec<String>,
    /// The pose its actions and joint positions are relative to, in the same order, in rad.
    pub default_joint_pos: Vec<f32>,
    pub observation_names: Vec<String>,
    pub command_names: Vec<String>,
    pub action_scale: Option<f32>,
}

/// The most entries one metadata list may have: many times what a duck has joints. A name of one byte
/// takes over twenty in memory.
const MOST_LISTED: usize = 64;

impl PolicyMetadata {
    /// Reads `ModelProto.metadata_props` (14): messages of a key (1) and a value (2).
    fn read(model: &[u8]) -> Result<Self, PolicyError> {
        let mut out = Self::default();
        let mut wire = Wire::new(model);
        while let Some((number, field)) = wire.next()? {
            let (14, Field::Bytes(entry)) = (number, field) else { continue };
            const FIELDS: [&str; 5] = ["joint_names", "default_joint_pos", "observation_names", "command_names", "action_scale"];
            let key = last_message(entry, 1)?.unwrap_or_default();
            // Exporters write much else, which is none of a policy's business.
            let Some(field) = FIELDS.into_iter().find(|field| field.as_bytes() == key) else { continue };
            let malformed = || PolicyError::Metadata(field);
            let value = std::str::from_utf8(last_message(entry, 2)?.unwrap_or_default()).map_err(|_| malformed())?.trim();
            let list = || value.split(',').filter(|_| !value.is_empty());
            if value.bytes().filter(|&byte| byte == b',').count() >= MOST_LISTED {
                return Err(malformed());
            }
            let names = || list().map(|name| Some(name.trim()).filter(|name| !name.is_empty()).map(str::to_owned)).collect::<Option<Vec<_>>>().ok_or_else(malformed);
            let number = |text: &str| text.trim().parse().ok().filter(|v: &f32| v.is_finite());
            match field {
                "joint_names" => out.joint_names = names()?,
                "observation_names" => out.observation_names = names()?,
                "command_names" => out.command_names = names()?,
                "default_joint_pos" => out.default_joint_pos = list().map(number).collect::<Option<_>>().ok_or_else(malformed)?,
                "action_scale" => out.action_scale = Some(number(value).ok_or_else(malformed)?),
                _ => {}
            }
        }
        Ok(out)
    }
}

/// The two vectors `eval` alternates between, sized by [`MlpPolicy::scratch`]. One made for a wider
/// policy serves a narrower one too.
#[derive(Clone, Debug)]
pub struct PolicyScratch {
    current: Vec<f32>,
    next: Vec<f32>,
}

impl PolicyScratch {
    /// Makes room for this policy as well.
    pub fn fit(&mut self, policy: &MlpPolicy) {
        for buffer in [&mut self.current, &mut self.next] {
            buffer.resize(buffer.len().max(policy.widest), 0.);
        }
    }
}

/// A compiled policy: a layer list over one contiguous weight array.
#[derive(Clone, Debug)]
pub struct MlpPolicy {
    layers: Vec<Layer>,
    weights: Vec<f32>,
    input_size: usize,
    output_size: usize,
    widest: usize,
    metadata: PolicyMetadata,
}

/// A layer list being built; `width` is the chain's current vector size, unknown until the input
/// shape or the first sized operand tells it.
struct Compiler {
    layers: Vec<Layer>,
    weights: Vec<f32>,
    input_size: Option<usize>,
    width: Option<usize>,
    widest: usize,
    /// A tensor of the graph has shown the width: a declared shape alone never sizes a buffer.
    proven: bool,
    most_weights: usize,
}

impl Compiler {
    fn set_width(&mut self, node: &Node, size: usize) -> Result<(), PolicyError> {
        match self.width {
            Some(width) if width != size => return Err(PolicyError::Shape { node: node.name.clone(), expected: width, got: size }),
            Some(_) => {}
            None => {
                self.width = Some(size);
                self.input_size = Some(size);
            }
        }
        self.proven = true;
        self.widest = self.widest.max(size);
        Ok(())
    }

    fn push_weights(&mut self, values: impl ExactSizeIterator<Item = f32>, node: &Node) -> Result<usize, PolicyError> {
        let at = self.weights.len();
        if values.len() > self.most_weights - at {
            return Err(PolicyError::Amplified);
        }
        self.weights.extend(values);
        if self.weights[at..].iter().any(|w| !w.is_finite()) {
            return Err(PolicyError::NonFinite(node.name.clone()));
        }
        Ok(at)
    }

    /// A dense layer from a weight matrix; `rows_are_outputs` is ONNX's transposed-B layout.
    fn dense(&mut self, node: &Node, matrix: &Tensor, rows_are_outputs: bool, scale: f32) -> Result<(), PolicyError> {
        let &[rows, columns] = matrix.dims.as_slice() else { return node.unsupported("weights that are not a matrix") };
        let (inputs, outputs) = if rows_are_outputs { (columns, rows) } else { (rows, columns) };
        self.set_width(node, inputs)?;
        let at = if rows_are_outputs {
            self.push_weights(matrix.values.iter().map(|w| w * scale), node)?
        } else {
            let values = &matrix.values;
            self.push_weights((0..values.len()).map(|i| values[(i % inputs) * outputs + i / inputs] * scale), node)?
        };
        self.push_weights((0..outputs).map(|_| 0.), node)?;
        self.layers.push(Layer::Dense { at, inputs, outputs });
        self.width = Some(outputs);
        self.widest = self.widest.max(outputs);
        Ok(())
    }

    /// Adds `scale * operand`: into the dense layer right before it, or as a layer of its own.
    fn add(&mut self, node: &Node, operand: &Tensor, scale: f32) -> Result<(), PolicyError> {
        let uniform = self.operand(node, operand)?;
        if let Some(&Layer::Dense { at, inputs, outputs }) = self.layers.last() {
            let bias = &mut self.weights[at + inputs * outputs..][..outputs];
            for (i, b) in bias.iter_mut().enumerate() {
                *b += scale * uniform.unwrap_or_else(|| operand.values[i]);
            }
            if bias.iter().any(|b| !b.is_finite()) {
                return Err(PolicyError::NonFinite(node.name.clone()));
            }
            return Ok(());
        }
        let layer = match uniform {
            Some(value) => self.scale(node, 1., value * scale)?,
            None => Layer::AddVector { at: self.push_weights(operand.values.iter().map(|v| v * scale), node)? },
        };
        self.layers.push(layer);
        Ok(())
    }

    fn scale(&self, node: &Node, mul: f32, add: f32) -> Result<Layer, PolicyError> {
        if mul.is_finite() && add.is_finite() { Ok(Layer::Scale { mul, add }) } else { Err(PolicyError::NonFinite(node.name.clone())) }
    }

    fn multiply(&mut self, node: &Node, operand: &Tensor, invert: bool) -> Result<(), PolicyError> {
        let factor = |v: f32| if invert { 1. / v } else { v };
        let layer = match self.operand(node, operand)? {
            Some(value) => self.scale(node, factor(value), 0.)?,
            None => Layer::MulVector { at: self.push_weights(operand.values.iter().map(|&v| factor(v)), node)? },
        };
        self.layers.push(layer);
        Ok(())
    }

    /// Checks an elementwise operand (one value, or a vector as wide as the chain) and returns the
    /// one value.
    fn operand(&mut self, node: &Node, operand: &Tensor) -> Result<Option<f32>, PolicyError> {
        if operand.dims.len() > 2 || operand.dims.len() == 2 && operand.dims[0] != 1 {
            return node.unsupported("an operand that is not a vector");
        }
        match operand.values.as_slice() {
            // A lone value broadcasts over any width.
            [value] => Ok(Some(*value)),
            values => self.set_width(node, values.len()).map(|()| None),
        }
    }

    fn node(&mut self, node: &Node, graph: &Graph, chain: &str) -> Result<(), PolicyError> {
        // The constant operand of a two-input node, and whether the chain is its first input.
        let operand = || -> Result<(&Tensor, bool), PolicyError> {
            node.arity(2, 2)?;
            let first = node.inputs[0] == chain;
            Ok((graph.constant(&node.inputs[usize::from(first)])?, first))
        };
        match node.op.as_str() {
            "Gemm" => {
                node.arity(2, 3)?;
                if node.inputs[0] != chain || node.int("transA") != 0 {
                    return node.unsupported("the observation is not its A input");
                }
                self.dense(node, graph.constant(&node.inputs[1])?, node.int("transB") != 0, node.float("alpha", 1.)?)?;
                if let Some(bias) = node.inputs.get(2) {
                    self.add(node, graph.constant(bias)?, node.float("beta", 1.)?)?;
                }
            }
            "MatMul" => {
                let (matrix, chain_first) = operand()?;
                if !chain_first {
                    return node.unsupported("weights on the left");
                }
                self.dense(node, matrix, false, 1.)?;
            }
            "Add" => self.add(node, operand()?.0, 1.)?,
            "Sub" => {
                let (tensor, chain_first) = operand()?;
                if chain_first {
                    self.add(node, tensor, -1.)?;
                } else {
                    // c - x: negate the chain, then add.
                    self.layers.push(Layer::Scale { mul: -1., add: 0. });
                    self.add(node, tensor, 1.)?;
                }
            }
            "Mul" => self.multiply(node, operand()?.0, false)?,
            "Div" => {
                let (tensor, chain_first) = operand()?;
                if !chain_first {
                    return node.unsupported("a constant numerator");
                }
                self.multiply(node, tensor, true)?;
            }
            "Relu" => {
                node.arity(1, 1)?;
                self.layers.push(Layer::Relu);
            }
            "Elu" => {
                node.arity(1, 1)?;
                self.layers.push(Layer::Elu { alpha: node.float("alpha", 1.)? });
            }
            "Tanh" => {
                node.arity(1, 1)?;
                self.layers.push(Layer::Tanh);
            }
            "Identity" => node.arity(1, 1)?,
            "Clip" => {
                node.arity(1, 3)?;
                if node.inputs[0] != chain {
                    return node.unsupported("the value to clip is not its first input");
                }
                // Opset 6 has the bounds as attributes, opset 11 as optional inputs.
                let bound = |index: usize, name: &str, default: f32| match node.inputs.get(index).filter(|n| !n.is_empty()) {
                    Some(input) => match graph.constant(input)?.values.as_slice() {
                        [value] => Ok(*value),
                        _ => node.unsupported("a bound that is not one value"),
                    },
                    None => node.float(name, default),
                };
                let (low, high) = (bound(1, "min", f32::MIN)?, bound(2, "max", f32::MAX)?);
                if low > high {
                    return node.unsupported("its low bound is above its high bound");
                }
                self.layers.push(Layer::Clip { low, high });
            }
            _ => return Err(PolicyError::UnsupportedOp(node.op.clone())),
        }
        Ok(())
    }
}

/// `dot(a, b)` in sixteen lanes, so the adds do not wait for each other. The fixed-size blocks let
/// the compiler make four-wide (NEON, SSE) or eight-wide (AVX) vectors of them.
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    const LANES: usize = 16;
    let (a_blocks, a_tail) = a.as_chunks::<LANES>();
    let (b_blocks, b_tail) = b.as_chunks::<LANES>();
    let mut sums = [0f32; LANES];
    for (a, b) in a_blocks.iter().zip(b_blocks) {
        for lane in 0..LANES {
            sums[lane] += a[lane] * b[lane];
        }
    }
    let tail: f32 = a_tail.iter().zip(b_tail).map(|(x, y)| x * y).sum();
    // Pairwise, so the rounding stays small.
    let quarter = |at: usize| (sums[at] + sums[at + 1]) + (sums[at + 2] + sums[at + 3]);
    (quarter(0) + quarter(4)) + (quarter(8) + quarter(12)) + tail
}

impl MlpPolicy {
    /// Reads and compiles an ONNX file. The bytes are untrusted: every size is checked against the
    /// data it describes, and the policy takes no more than four times the file's memory, and a few KB for
    /// its metadata's lists.
    pub fn from_onnx(bytes: &[u8]) -> Result<Self, PolicyError> {
        let graph = Graph::read(bytes)?;
        let ([input], [output]) = (graph.inputs.as_slice(), graph.outputs.as_slice()) else {
            return Err(PolicyError::Interface { inputs: graph.inputs.len(), outputs: graph.outputs.len() });
        };
        let mut compiler = Compiler {
            layers: Vec::new(),
            weights: Vec::new(),
            input_size: input.width,
            width: input.width,
            widest: 0,
            proven: false,
            most_weights: bytes.len(),
        };
        let mut chain = input.name.as_str();
        for node in &graph.nodes {
            // ONNX lists nodes in order, so a chain's next node reads the value the last one wrote.
            if node.inputs.iter().filter(|name| name.as_str() == chain).count() != 1 {
                return Err(PolicyError::NotAChain(node.name.clone()));
            }
            compiler.node(node, &graph, chain)?;
            chain = &node.outputs[0];
        }
        if chain != output.name {
            return Err(PolicyError::MissingValue(output.name.clone()));
        }
        let (Some(input_size), Some(output_size), true) = (compiler.input_size, compiler.width, compiler.proven) else {
            return Err(PolicyError::UnknownWidth);
        };
        if let Some(declared) = output.width.filter(|&width| width != output_size) {
            return Err(PolicyError::Shape { node: output.name.clone(), expected: declared, got: output_size });
        }
        Ok(Self { layers: compiler.layers, weights: compiler.weights, input_size, output_size, widest: compiler.widest, metadata: PolicyMetadata::read(bytes)? })
    }

    pub fn input_size(&self) -> usize {
        self.input_size
    }

    pub fn output_size(&self) -> usize {
        self.output_size
    }

    pub fn metadata(&self) -> &PolicyMetadata {
        &self.metadata
    }

    /// The buffers [`Self::eval`] works in, for this policy.
    pub fn scratch(&self) -> PolicyScratch {
        PolicyScratch { current: vec![0.; self.widest], next: vec![0.; self.widest] }
    }

    /// Evaluates the policy without allocating. On an error `out` holds no usable action.
    pub fn eval(&self, obs: &[f32], out: &mut [f32], scratch: &mut PolicyScratch) -> Result<(), PolicyError> {
        for (expected, got) in [(self.input_size, obs.len()), (self.output_size, out.len())] {
            if expected != got {
                return Err(PolicyError::BufferSize { expected, got });
            }
        }
        let room = scratch.current.len().min(scratch.next.len());
        if room < self.widest {
            return Err(PolicyError::BufferSize { expected: self.widest, got: room });
        }
        if let Some(index) = obs.iter().position(|v| !v.is_finite()) {
            return Err(PolicyError::NonFiniteValue { output: false, index });
        }
        let PolicyScratch { current, next } = scratch;
        let mut width = self.input_size;
        current[..width].copy_from_slice(obs);
        for layer in &self.layers {
            let values = &mut current[..width];
            match *layer {
                Layer::Dense { at, inputs, outputs } => {
                    let (rows, rest) = self.weights[at..].split_at(inputs * outputs);
                    for ((out, row), bias) in next[..outputs].iter_mut().zip(rows.chunks_exact(inputs)).zip(rest) {
                        *out = dot(row, values) + bias;
                    }
                    std::mem::swap(current, next);
                    width = outputs;
                }
                Layer::Scale { mul, add } => values.iter_mut().for_each(|v| *v = *v * mul + add),
                Layer::AddVector { at } => values.iter_mut().zip(&self.weights[at..]).for_each(|(v, w)| *v += w),
                Layer::MulVector { at } => values.iter_mut().zip(&self.weights[at..]).for_each(|(v, w)| *v *= w),
                Layer::Relu => values.iter_mut().for_each(|v| {
                    if *v < 0. {
                        *v = 0.;
                    }
                }),
                Layer::Elu { alpha } => values.iter_mut().for_each(|v| {
                    if *v < 0. {
                        *v = alpha * v.exp_m1();
                    }
                }),
                Layer::Tanh => values.iter_mut().for_each(|v| *v = v.tanh()),
                Layer::Clip { low, high } => values.iter_mut().for_each(|v| {
                    if *v < low {
                        *v = low;
                    } else if *v > high {
                        *v = high;
                    }
                }),
            }
        }
        let result = &current[..width];
        if let Some(index) = result.iter().position(|v| !v.is_finite()) {
            return Err(PolicyError::NonFiniteValue { output: true, index });
        }
        out.copy_from_slice(result);
        Ok(())
    }
}

/// Writes ONNX files for tests here and in the simulator.
#[cfg(test)]
pub(crate) mod onnx_writer {
    pub fn varint(mut value: u64, out: &mut Vec<u8>) {
        while value >= 0x80 {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    pub fn bytes(number: u64, content: &[u8], out: &mut Vec<u8>) {
        varint(number << 3 | 2, out);
        varint(content.len() as u64, out);
        out.extend_from_slice(content);
    }

    pub fn int(number: u64, value: i64, out: &mut Vec<u8>) {
        varint(number << 3, out);
        varint(value as u64, out);
    }

    /// How a tensor stores its floats.
    #[derive(Clone, Copy)]
    pub enum Store {
        Raw,
        Packed,
        OneByOne,
    }

    pub fn tensor(name: &str, dims: &[i64], values: &[f32], store: Store) -> Vec<u8> {
        let mut out = Vec::new();
        dims.iter().for_each(|&d| int(1, d, &mut out));
        int(2, 1, &mut out);
        let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        match store {
            Store::Raw => bytes(9, &raw, &mut out),
            Store::Packed => bytes(4, &raw, &mut out),
            Store::OneByOne => raw.chunks(4).for_each(|v| {
                varint(4 << 3 | 5, &mut out);
                out.extend_from_slice(v);
            }),
        }
        bytes(8, name.as_bytes(), &mut out);
        out
    }

    pub enum Attr {
        F(f32),
        I(i64),
    }

    pub fn node(op: &str, inputs: &[&str], output: &str, attrs: &[(&str, Attr)]) -> Vec<u8> {
        let mut out = Vec::new();
        inputs.iter().for_each(|name| bytes(1, name.as_bytes(), &mut out));
        bytes(2, output.as_bytes(), &mut out);
        bytes(4, op.as_bytes(), &mut out);
        for (name, attr) in attrs {
            let mut a = Vec::new();
            bytes(1, name.as_bytes(), &mut a);
            match attr {
                Attr::F(v) => {
                    varint(2 << 3 | 5, &mut a);
                    a.extend_from_slice(&v.to_le_bytes());
                }
                Attr::I(v) => int(3, *v, &mut a),
            }
            bytes(5, &a, &mut out);
        }
        out
    }

    pub fn value_info(name: &str, width: Option<i64>) -> Vec<u8> {
        let mut shape = Vec::new();
        for dim in [Some(1), width] {
            let mut d = Vec::new();
            if let Some(v) = dim {
                int(1, v, &mut d);
            }
            bytes(1, &d, &mut shape);
        }
        let (mut tensor, mut ty, mut out) = (Vec::new(), Vec::new(), Vec::new());
        int(1, 1, &mut tensor);
        bytes(2, &shape, &mut tensor);
        bytes(1, &tensor, &mut ty);
        bytes(1, name.as_bytes(), &mut out);
        bytes(2, &ty, &mut out);
        out
    }

    /// A model from its nodes and initializers, input `obs` and output `act`.
    pub fn model(nodes: &[Vec<u8>], tensors: &[Vec<u8>], inputs: Option<i64>) -> Vec<u8> {
        let mut graph = Vec::new();
        nodes.iter().for_each(|n| bytes(1, n, &mut graph));
        bytes(2, b"policy", &mut graph);
        tensors.iter().for_each(|t| bytes(5, t, &mut graph));
        bytes(11, &value_info("obs", inputs), &mut graph);
        bytes(12, &value_info("act", None), &mut graph);
        let mut out = Vec::new();
        int(1, 8, &mut out);
        bytes(2, b"fab-microduck test", &mut out);
        bytes(7, &graph, &mut out);
        out
    }

    /// The model with entries of `metadata_props` behind it.
    pub fn with_metadata(mut model: Vec<u8>, entries: &[(&str, &str)]) -> Vec<u8> {
        for (key, value) in entries {
            let mut entry = Vec::new();
            bytes(1, key.as_bytes(), &mut entry);
            bytes(2, value.as_bytes(), &mut entry);
            bytes(14, &entry, &mut model);
        }
        model
    }

    /// Repeatable weights in `-scale..scale`.
    pub fn weights(count: usize, seed: u32, scale: f32) -> Vec<f32> {
        let mut state = seed | 1;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32 * 2. - 1.) * scale
            })
            .collect()
    }

    /// An ELU network as RL exporters write it: `Gemm` with transposed weights, `Elu` between.
    pub fn elu_network(sizes: &[usize], scale: f32) -> Vec<u8> {
        let (mut nodes, mut tensors) = (Vec::new(), Vec::new());
        let mut input = "obs".to_owned();
        for (i, pair) in sizes.windows(2).enumerate() {
            let (w, b, last) = (format!("w{i}"), format!("b{i}"), i + 2 == sizes.len());
            tensors.push(tensor(&w, &[pair[1] as i64, pair[0] as i64], &weights(pair[0] * pair[1], i as u32 * 77 + 5, scale / (pair[0] as f32).sqrt()), Store::Raw));
            tensors.push(tensor(&b, &[pair[1] as i64], &weights(pair[1], i as u32 * 31 + 9, 0.1 * scale), Store::Packed));
            let output = if last { "act".to_owned() } else { format!("h{i}") };
            nodes.push(node("Gemm", &[&input, &w, &b], &output, &[("transB", Attr::I(1)), ("alpha", Attr::F(1.)), ("beta", Attr::F(1.))]));
            input = output;
            if !last {
                let activated = format!("e{i}");
                nodes.push(node("Elu", &[&input], &activated, &[("alpha", Attr::F(1.))]));
                input = activated;
            }
        }
        model(&nodes, &tensors, Some(sizes[0] as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::onnx_writer::*;
    use super::*;

    /// Every operator, both weight layouts and every float storage, against the same maths in f64.
    #[test]
    fn matches_reference_maths_on_every_operator() {
        let (w1, b1) = (weights(5 * 7, 3, 0.4), weights(7, 4, 0.3));
        let (w2, b2) = (weights(7 * 3, 5, 0.4), weights(3, 6, 0.3));
        let (mean, scale) = (weights(5, 7, 0.5), [0.5, 2., 1.5, 4., 0.8]);
        let model = model(
            &[
                node("Sub", &["obs", "mean"], "centred", &[]),
                node("Div", &["centred", "scale"], "normal", &[]),
                node("Gemm", &["normal", "w1", "b1"], "g", &[("alpha", Attr::F(0.5)), ("beta", Attr::F(2.)), ("transB", Attr::I(1))]),
                node("Elu", &["g"], "e", &[("alpha", Attr::F(0.7))]),
                node("Identity", &["e"], "i", &[]),
                node("MatMul", &["i", "w2"], "m", &[]),
                node("Add", &["b2", "m"], "a", &[]),
                node("Tanh", &["a"], "t", &[]),
                node("Mul", &["t", "gain"], "s", &[]),
                node("Clip", &["s", "low", "high"], "act", &[]),
            ],
            &[
                tensor("mean", &[1, 5], &mean, Store::OneByOne),
                tensor("scale", &[5], &scale, Store::Raw),
                tensor("w1", &[7, 5], &w1, Store::Raw),
                tensor("b1", &[7], &b1, Store::Packed),
                tensor("w2", &[7, 3], &w2, Store::Packed),
                tensor("b2", &[3], &b2, Store::Raw),
                tensor("gain", &[], &[1.3], Store::Raw),
                tensor("low", &[], &[-0.3], Store::Raw),
                tensor("high", &[], &[0.4], Store::OneByOne),
            ],
            None,
        );
        let policy = MlpPolicy::from_onnx(&model).unwrap();
        assert_eq!((policy.input_size(), policy.output_size()), (5, 3));
        let mut scratch = policy.scratch();
        let mut clipped = 0;
        for seed in 1..40 {
            let obs = weights(5, seed * 991, 3.);
            let mut out = [0.; 3];
            policy.eval(&obs, &mut out, &mut scratch).unwrap();
            let x: Vec<f64> = (0..5).map(|i| (f64::from(obs[i]) - f64::from(mean[i])) / f64::from(scale[i])).collect();
            let h: Vec<f64> = (0..7)
                .map(|r| {
                    let y = 0.5 * (0..5).map(|c| f64::from(w1[r * 5 + c]) * x[c]).sum::<f64>() + 2. * f64::from(b1[r]);
                    if y < 0. { f64::from(0.7f32) * (y.exp() - 1.) } else { y }
                })
                .collect();
            for c in 0..3 {
                let y = (0..7).map(|r| h[r] * f64::from(w2[r * 3 + c])).sum::<f64>() + f64::from(b2[c]);
                let y = (y.tanh() * f64::from(1.3f32)).clamp(f64::from(-0.3f32), f64::from(0.4f32));
                clipped += usize::from(y == f64::from(-0.3f32) || y == f64::from(0.4f32));
                assert!((f64::from(out[c]) - y).abs() < 1e-6, "{} is not {y}", out[c]);
            }
        }
        assert!((1..117).contains(&clipped), "the clip is exercised and is not all there is: {clipped}");
    }

    #[test]
    fn relu_attribute_clip_and_reversed_sub() {
        let nodes = [node("Sub", &["one", "obs"], "s", &[]), node("Relu", &["s"], "r", &[]), node("Clip", &["r"], "act", &[("max", Attr::F(1.5))])];
        let policy = MlpPolicy::from_onnx(&model(&nodes, &[tensor("one", &[3], &[1.; 3], Store::Raw)], Some(3))).unwrap();
        let mut out = [0.; 3];
        policy.eval(&[0.25, 3., -4.], &mut out, &mut policy.scratch()).unwrap();
        assert_eq!(out, [0.75, 0., 1.5]);
    }

    #[test]
    fn refuses_malformed_and_unsupported_models() {
        let load = |nodes: &[Vec<u8>], tensors: &[Vec<u8>], width| MlpPolicy::from_onnx(&model(nodes, tensors, width)).map(|p| p.input_size());
        let gemm = || node("Gemm", &["obs", "w"], "act", &[]);
        let w = |dims: &[i64], values: &[f32]| tensor("w", dims, values, Store::Raw);
        assert_eq!(load(&[gemm()], &[w(&[2, 1], &[1., 2.])], Some(2)), Ok(2));
        assert_eq!(MlpPolicy::from_onnx(&[]).map(|_| ()), Err(PolicyError::NoGraph));
        assert!(matches!(load(&[gemm()], &[w(&[2, 1], &[1., f32::NAN])], None), Err(PolicyError::NonFinite(_))));
        assert!(matches!(load(&[gemm()], &[w(&[2, 3], &[1., 2.])], None), Err(PolicyError::BadTensor { .. })));
        assert!(matches!(load(&[gemm()], &[w(&[i64::MAX, 4], &[1., 2.])], None), Err(PolicyError::BadTensor { .. })));
        assert!(matches!(load(&[gemm()], &[w(&[-2, -1], &[1., 2.])], None), Err(PolicyError::BadTensor { .. })));
        assert!(matches!(load(&[gemm()], &[w(&[2, 1], &[1., 2.])], Some(3)), Err(PolicyError::Shape { expected: 3, got: 2, .. })));
        assert!(matches!(load(&[gemm()], &[], None), Err(PolicyError::MissingValue(_))));
        assert!(matches!(load(&[node("Softmax", &["obs"], "act", &[])], &[], Some(4)), Err(PolicyError::UnsupportedOp(_))));
        // A declared width alone must not size a buffer.
        assert_eq!(load(&[node("Relu", &["obs"], "act", &[])], &[], Some(1 << 50)), Err(PolicyError::UnknownWidth));
        // A residual branch reads an older value.
        let residual = [node("Relu", &["obs"], "r", &[]), node("Tanh", &["obs"], "act", &[])];
        assert!(matches!(load(&residual, &[], Some(4)), Err(PolicyError::NotAChain(_))));
        // One matrix used many times must not multiply into unbounded memory.
        let mut names: Vec<String> = (0..400).map(|i| format!("v{i}")).collect();
        names[0] = "obs".into();
        names[399] = "act".into();
        let nodes: Vec<_> = names.windows(2).map(|n| node("MatMul", &[&n[0], "w"], &n[1], &[])).collect();
        assert_eq!(load(&nodes, &[w(&[40, 40], &weights(1600, 1, 0.1))], None), Err(PolicyError::Amplified));
    }

    #[test]
    fn metadata_is_read_or_refused() {
        let plain = elu_network(&[4, 6, 2], 1.);
        assert_eq!(MlpPolicy::from_onnx(&plain).unwrap().metadata(), &PolicyMetadata::default());
        let entries = [("joint_names", "left_knee, neck_pitch"), ("default_joint_pos", "-0.087,0.349"), ("observation_names", "base_ang_vel,actions"), ("command_names", "twist"), ("action_scale", "0.9"), ("run_path", "None")];
        let policy = MlpPolicy::from_onnx(&with_metadata(plain.clone(), &entries)).unwrap();
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let expected = PolicyMetadata {
            joint_names: names(&["left_knee", "neck_pitch"]),
            default_joint_pos: vec![-0.087, 0.349],
            observation_names: names(&["base_ang_vel", "actions"]),
            command_names: names(&["twist"]),
            action_scale: Some(0.9),
        };
        assert_eq!(policy.metadata(), &expected);
        let load = |entries: &[(&str, &str)]| MlpPolicy::from_onnx(&with_metadata(plain.clone(), entries)).map(|policy| policy.metadata().clone());
        // What is not there is empty, as are fields with nothing in them; others' fields may say anything.
        assert_eq!(load(&[("joint_names", ""), ("default_joint_pos", " "), ("notes", "a,,NaN")]), Ok(PolicyMetadata::default()));
        // What is there and makes no sense is not taken for what is not there.
        let long = "a,".repeat(5000);
        for (field, value) in [("default_joint_pos", "0.1,NaN"), ("default_joint_pos", "0.1,"), ("action_scale", "big"), ("action_scale", ""), ("joint_names", "a,,b"), ("command_names", &long)] {
            assert_eq!(load(&[(field, value)]), Err(PolicyError::Metadata(field)), "{field}: {value:.9}");
        }
        let full = vec!["a"; MOST_LISTED].join(",");
        assert_eq!(load(&[("observation_names", &full)]).unwrap().observation_names.len(), MOST_LISTED);
        assert_eq!(load(&[("observation_names", &(full + ",a"))]), Err(PolicyError::Metadata("observation_names")));
        let broken = |entry: &[u8]| {
            let mut model = plain.clone();
            bytes(14, entry, &mut model);
            MlpPolicy::from_onnx(&model).map(|_| ())
        };
        assert_eq!(broken(&[0x0a, 0x01, 0xff, 0x12, 0x00]), Ok(()), "another's key, in no known letters");
        assert!(matches!(broken(&[0x0a, 0x7f]), Err(PolicyError::Wire { .. })));
        assert_eq!(broken(&[&[0x0a, 12][..], b"action_scale", &[0x12, 1, 0xff]].concat()), Err(PolicyError::Metadata("action_scale")));
    }

    #[test]
    fn one_scratch_serves_policies_of_different_widths() {
        let [wide, narrow] = [[4, 9, 2], [4, 5, 2]].map(|sizes| MlpPolicy::from_onnx(&elu_network(&sizes, 1.)).unwrap());
        let (mut own, mut alone, mut out) = (narrow.scratch(), [0.; 2], [0.; 2]);
        narrow.eval(&[0.5; 4], &mut alone, &mut own).unwrap();
        assert_eq!(wide.eval(&[0.5; 4], &mut out, &mut own), Err(PolicyError::BufferSize { expected: 9, got: 5 }));
        own.fit(&wide);
        wide.eval(&[0.5; 4], &mut out, &mut own).unwrap();
        narrow.eval(&[0.5; 4], &mut out, &mut own).unwrap();
        assert_eq!(out, alone);
    }

    /// Every cut and many byte flips of a real file: an answer or an error, never a panic.
    #[test]
    fn survives_damaged_files() {
        let good = elu_network(&[4, 6, 2], 1.);
        for end in 0..good.len() {
            assert!(MlpPolicy::from_onnx(&good[..end]).is_err(), "a file cut at {end} loaded");
        }
        for at in 0..good.len() {
            for flip in [0x01, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[at] ^= flip;
                if let Ok(policy) = MlpPolicy::from_onnx(&bad) {
                    let (obs, mut out) = (vec![0.5; policy.input_size()], vec![0.; policy.output_size()]);
                    let _ = policy.eval(&obs, &mut out, &mut policy.scratch());
                }
            }
        }
    }

    #[test]
    fn eval_checks_sizes_and_finiteness() {
        let policy = MlpPolicy::from_onnx(&elu_network(&[4, 6, 2], 1.)).unwrap();
        let (mut scratch, mut out) = (policy.scratch(), [0.; 2]);
        assert_eq!(policy.eval(&[0.; 3], &mut out, &mut scratch), Err(PolicyError::BufferSize { expected: 4, got: 3 }));
        assert_eq!(policy.eval(&[0., f32::NAN, 0., 0.], &mut out, &mut scratch), Err(PolicyError::NonFiniteValue { output: false, index: 1 }));
        assert_eq!(policy.eval(&[1.; 4], &mut out, &mut scratch), Ok(()));
        let policy = MlpPolicy::from_onnx(&elu_network(&[4, 6, 2], 1e3)).unwrap();
        assert!(matches!(policy.eval(&[f32::MAX; 4], &mut out, &mut scratch), Err(PolicyError::NonFiniteValue { output: true, .. })));
    }

    /// The size a walking policy has; prints its time (`--nocapture`).
    #[test]
    fn a_walking_policy_runs_well_under_a_millisecond() {
        let policy = MlpPolicy::from_onnx(&elu_network(&[48, 256, 256, 128, 14], 1.)).unwrap();
        let (mut scratch, mut out, obs) = (policy.scratch(), [0.; 14], weights(48, 11, 1.));
        let mut best = f64::MAX;
        for _ in 0..20 {
            let start = std::time::Instant::now();
            for _ in 0..10 {
                policy.eval(std::hint::black_box(&obs), &mut out, &mut scratch).unwrap();
            }
            best = best.min(start.elapsed().as_secs_f64() / 10.);
        }
        println!("MlpPolicy::eval 48-256-256-128-14: {:.2} us", best * 1e6);
        assert!(best < 1e-3, "{best} s");
    }
}
