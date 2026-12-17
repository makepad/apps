//! Script values read back as plain values ([`V`]) that remember where they were made: the
//! model language reads its parts with it, character and humanoid specs their options.

use makepad_script::*;
use std::collections::HashMap;
use std::sync::Arc;

/// The model program's file: [`loc_of_ip`] places only what was made in it.
pub const DOC_FILE: &str = "model.splash";
pub(crate) const MAX_DEPTH: usize = 64;

/// A value read back from the VM.
#[derive(Clone, Debug)]
pub enum V {
    Nil,
    Bool(bool),
    Num(f64),
    Str(String),
    /// `@name`.
    Id(String),
    /// A colour (`#rrggbb`), 0xRRGGBBAA.
    Color(u32),
    Arr(Vec<V>),
    Obj(Arc<Obj>),
    /// A function (kept alive by the evaluation).
    Fn(ScriptValue),
    Other(String),
}

/// An object as written: its prototype, own fields, keyless entries and where
/// it was made (1-based line and column).
#[derive(Debug)]
pub struct Obj {
    /// Heap identity: the same object read twice is one `Obj`.
    pub ident: usize,
    /// The part (index into the builders' record) this is, when it is one.
    pub part: Option<usize>,
    pub proto: Option<String>,
    pub fields: Vec<(String, V)>,
    pub items: Vec<V>,
    /// Own named and unnamed children in written order, as needed by a Path.
    pub children: Vec<(Option<String>, V)>,
    pub loc: Option<(u32, u32)>,
}

impl Obj {
    pub fn get(&self, key: &str) -> Option<&V> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

impl V {
    pub fn num(&self) -> Option<f64> {
        match self {
            V::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn obj(&self) -> Option<&Arc<Obj>> {
        match self {
            V::Obj(o) => Some(o),
            _ => None,
        }
    }
    pub fn describe(&self) -> String {
        match self {
            V::Nil => "nothing".into(),
            V::Bool(b) => format!("{b}"),
            V::Num(n) => format!("{n}"),
            V::Str(s) => format!("\"{s}\""),
            V::Id(s) => format!("@{s}"),
            V::Color(c) => format!("#{c:08x}"),
            V::Arr(a) => format!("a list of {}", a.len()),
            V::Obj(o) => match &o.proto {
                Some(p) => format!("a {p}"),
                None => "an object".into(),
            },
            V::Fn(_) => "a fn".into(),
            V::Other(s) => s.clone(),
        }
    }
}

pub(crate) fn id_string(id: LiveId) -> String {
    id.as_string(|s| s.map(str::to_string)).unwrap_or_else(|| format!("{id}"))
}

/// The document's location of an ip (1-based line, 1-based column).
pub fn loc_of_ip(vm: &ScriptVm, ip: ScriptIp) -> Option<(u32, u32)> {
    let loc = vm.bx.code_ref().ip_to_loc(ip)?;
    loc.file().ends_with(DOC_FILE).then_some((loc.line(), loc.col() + 1))
}

pub(crate) fn text_of(vm: &ScriptVm, value: ScriptValue) -> Option<String> {
    if let Some(id) = value.as_id() {
        return Some(id_string(id));
    }
    if let Some(s) = value.as_string() {
        return Some(vm.bx.heap_ref().string(s).to_string());
    }
    value.as_inline_string(|s| s.to_string())
}

/// Reads VM values into [`V`]s.
pub struct Reader<'a, 'b> {
    pub vm: &'a mut ScriptVm<'b>,
    seen: HashMap<ScriptObject, Arc<Obj>>,
    next: usize,
    /// The builders' part objects, by part index.
    parts: Vec<ScriptObject>,
}

impl<'a, 'b> Reader<'a, 'b> {
    pub fn new(vm: &'a mut ScriptVm<'b>, parts: Vec<ScriptObject>) -> Self {
        Reader { vm, seen: HashMap::new(), next: 0, parts }
    }

    /// Part `index` as an object.
    pub fn part(&mut self, index: usize) -> V {
        let o = self.parts[index];
        self.read_part(o, index)
    }

    fn read_part(&mut self, o: ScriptObject, index: usize) -> V {
        match self.read_object(o, 0) {
            V::Obj(obj) if obj.part.is_none() => {
                let obj = Arc::new(Obj { ident: obj.ident, part: Some(index), proto: obj.proto.clone(), fields: obj.fields.clone(), items: obj.items.clone(), children: obj.children.clone(), loc: obj.loc });
                self.seen.insert(o, obj.clone());
                V::Obj(obj)
            }
            v => v,
        }
    }

    fn loc_of(&self, obj: ScriptObject) -> Option<(u32, u32)> {
        loc_of_ip(self.vm, self.vm.bx.heap_ref().made_at(obj))
    }

    pub fn read(&mut self, value: ScriptValue) -> V {
        self.read_depth(value, 0)
    }

    fn read_depth(&mut self, value: ScriptValue, depth: usize) -> V {
        if value.is_nil() {
            return V::Nil;
        }
        if let Some(b) = value.as_bool() {
            return V::Bool(b);
        }
        if let Some(c) = value.as_color() {
            return V::Color(c);
        }
        if let Some(n) = value.as_number() {
            return V::Num(n);
        }
        if let Some(id) = value.as_id() {
            return V::Id(id_string(id));
        }
        // vec2 / vec3 / vec4 values read as lists of numbers.
        if value.as_pod().is_some() {
            use makepad_script::numeric::{NumericValue as N};
            let ip = self.vm.trap_ip();
            let nums = |v: &[f32]| V::Arr(v.iter().map(|x| V::Num(*x as f64)).collect());
            match N::from_script_value_heap(self.vm.heap(), value, ip) {
                N::Vec2(v) => return nums(&[v.x, v.y]),
                N::Vec3(v) => return nums(&[v.x, v.y, v.z]),
                N::Vec4(v) => return nums(&[v.x, v.y, v.z, v.w]),
                _ => {}
            }
        }
        if value.is_string_like() {
            if let Some(s) = text_of(&*self.vm, value) {
                return V::Str(s);
            }
        }
        if depth >= MAX_DEPTH {
            return V::Other("nesting too deep".into());
        }
        if let Some(array) = value.as_array() {
            let len = self.vm.bx.heap_ref().array_len(array);
            return V::Arr((0..len).map(|i| {
                let item = self.vm.bx.heap_ref().array_index(array, i, NoTrap);
                self.read_depth(item, depth + 1)
            }).collect());
        }
        if let Some(object) = value.as_object() {
            if self.vm.bx.heap_ref().is_fn(object) {
                return V::Fn(value);
            }
            // A part's handle reads as its part.
            let heap = self.vm.bx.heap_ref();
            if heap.value(object, id_lut!(__proto).into(), NoTrap).as_id() == Some(id_lut!(Part)) {
                let index = heap.value(object, id_lut!(part).into(), NoTrap).as_number().map(|n| n as usize);
                if let Some(i) = index.filter(|i| *i < self.parts.len()) {
                    return self.part(i);
                }
            }
            return self.read_object(object, depth);
        }
        V::Other(format!("{:?}", value.value_type()))
    }

    fn read_object(&mut self, object: ScriptObject, depth: usize) -> V {
        if let Some(o) = self.seen.get(&object) {
            return V::Obj(o.clone());
        }
        let mut chain = Vec::new();
        let mut at = Some(object);
        while let Some(obj) = at {
            if chain.len() > MAX_DEPTH {
                break;
            }
            chain.push(obj);
            at = self.vm.bx.heap_ref().proto(obj).as_object();
        }
        let mut proto = None;
        let mut raw = Vec::new();
        let mut field_names = std::collections::HashSet::new();
        let mut children = Vec::new();
        for (level, obj) in chain.iter().enumerate() {
            let heap = self.vm.heap();
            let mut fields: Vec<_> = heap.map_entries(*obj).iter().map(|e| (key_string(e.key), e.value, None)).collect();
            for index in 0..heap.vec_len(*obj) {
                let entry = heap.vec_key_value(*obj, index, NoTrap);
                let name = (!entry.key.is_nil()).then(|| key_string(entry.key));
                if level == 0 {
                    children.push((name.clone(), entry.value));
                }
                if let Some(name) = name {
                    fields.push((name, entry.value, (level == 0).then_some(index)));
                }
            }
            for (key, value, child) in fields {
                if key == "__proto" {
                    if proto.is_none() {
                        proto = value.as_id().map(id_string);
                    }
                    continue;
                }
                // A prototype's own fields (the module's) are not the object's settings.
                if level > 0 && proto.is_some() {
                    continue;
                }
                if field_names.insert(key.clone()) {
                    raw.push((key, value, child));
                }
            }
        }
        if raw.is_empty() && proto.is_none() && children.iter().any(|(k, _)| k.is_none()) {
            return V::Arr(children.into_iter().filter(|(k, _)| k.is_none()).map(|(_, v)| self.read_depth(v, depth + 1)).collect());
        }
        let loc = self.loc_of(object);
        let ident = self.next;
        self.next += 1;
        let children: Vec<_> = children.into_iter().map(|(key, value)| (key, self.read_depth(value, depth + 1))).collect();
        let fields = raw.into_iter().map(|(key, value, child)| {
            let value = match child {
                Some(i) => children[i].1.clone(),
                None => self.read_depth(value, depth + 1),
            };
            (key, value)
        }).collect();
        let items = children.iter().filter(|(key, _)| key.is_none()).map(|(_, value)| value.clone()).collect();
        let obj = Arc::new(Obj { ident, part: None, proto, fields, items, children, loc });
        self.seen.insert(object, obj.clone());
        V::Obj(obj)
    }
}

pub(crate) fn key_string(key: ScriptValue) -> String {
    if let Some(id) = key.as_id() {
        return id_string(id);
    }
    if let Some(n) = key.as_number() {
        return format!("{n}");
    }
    if let Some(s) = key.as_inline_string(|s| s.to_string()) {
        return s;
    }
    format!("{key:?}")
}
