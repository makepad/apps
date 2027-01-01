//! The behaviors that were kept: one JSON file each, with the script and the numbers it has learned.
//! Whether one is fit for the robot is not kept: that is tried anew when it is opened.
use crate::home::store;
use makepad_strict_json::{obj, s, Value};
use std::io::ErrorKind;
use std::path::Path;

const FORMAT: i64 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Behavior {
    pub name: String,
    pub script: String,
    /// The learned numbers in the script's order, or none where it did not compile.
    pub packed: Vec<i16>,
}

impl Behavior {
    fn to_json(&self) -> String {
        let packed = self.packed.iter().map(|number| Value::Int((*number).into())).collect();
        obj(vec![("format", Value::Int(FORMAT)), ("name", s(self.name.as_str())), ("script", s(self.script.as_str())), ("numbers", Value::Arr(packed))]).to_json()
    }

    fn from_json(value: &Value) -> Option<Self> {
        if value.get("format")?.as_i64()? != FORMAT {
            return None;
        }
        let packed = value.get("numbers")?.as_arr()?.iter().map(|number| number.as_i64().and_then(|number| i16::try_from(number).ok())).collect::<Option<_>>()?;
        Some(Self { name: value.get("name")?.as_str()?.into(), script: value.get("script")?.as_str()?.into(), packed })
    }
}

/// The file of a name: readable, and another one for every other name.
fn file_of(name: &str) -> String {
    let readable: String = name.chars().take(40).map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let hash = name.bytes().fold(0x811c_9dc5u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    format!("{readable}-{hash:08x}.json")
}

/// All that can be read, by name, and why something could not.
pub fn load(dir: &Path) -> (Vec<Behavior>, Option<String>) {
    let (mut out, mut trouble) = (Vec::new(), None);
    let files = match std::fs::read_dir(dir) {
        Ok(files) => files,
        Err(e) if e.kind() == ErrorKind::NotFound => return (out, None),
        Err(e) => return (out, Some(e.to_string())),
    };
    for file in files.flatten() {
        let name = file.file_name();
        let Some(name) = name.to_str().filter(|name| name.ends_with(".json") && !name.starts_with('.')) else { continue };
        match store::read(dir, name) {
            Ok(Some(value)) => match Behavior::from_json(&value) {
                Some(behavior) => out.push(behavior),
                None => trouble = Some(format!("{name} is no behavior")),
            },
            Ok(None) => {}
            Err(why) => trouble = Some(why),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    (out, trouble)
}

pub fn save(dir: &Path, behavior: &Behavior) -> Result<(), String> {
    store::save(dir, &file_of(&behavior.name), &behavior.to_json())
}

pub fn forget(dir: &Path, name: &str) -> Result<(), String> {
    match std::fs::remove_file(dir.join(file_of(name))) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}
