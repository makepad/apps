//! The home's files: only the operator may read them, and each is whole at any time.
use super::{Backend, DeviceKind, HomeDevice};
use makepad_strict_json::{obj, parse_depth, s, Value};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

pub const HOME: &str = "home.json";
/// Far more than any home needs; a file or an answer beyond that is not ours.
pub const MOST_BYTES: u64 = 4 << 20;
pub const DEPTH: u32 = 16;

/// What is kept of the home.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stored {
    pub enabled: Vec<(Backend, bool)>,
    pub devices: Vec<HomeDevice>,
}

const KINDS: [(&str, DeviceKind); 4] = [("switch", DeviceKind::Switch), ("dimmer", DeviceKind::Dimmer), ("white", DeviceKind::White), ("color", DeviceKind::Color)];

impl Stored {
    pub fn to_json(&self) -> String {
        let enabled = self.enabled.iter().map(|(backend, on)| (backend.key(), Value::Bool(*on))).collect();
        let devices = self.devices.iter().map(|device| {
            let kind = KINDS.iter().find(|(_, kind)| *kind == device.kind).map_or("switch", |(name, _)| *name);
            let color = device.color.map_or(Value::Null, |rgb| Value::Arr(rgb.iter().map(|v| Value::Int((*v).into())).collect()));
            obj(vec![
                ("id", s(device.id.as_str())), ("name", s(device.name.as_str())), ("room", s(device.room.as_str())), ("kind", s(kind)), ("on", Value::Bool(device.is_on)),
                ("level", Value::Int((device.level * 1000.).round() as i64)), ("color", color),
            ])
        });
        obj(vec![("enabled", obj(enabled)), ("devices", Value::Arr(devices.collect()))]).to_json()
    }

    /// What cannot be read is left out.
    fn from_json(value: &Value) -> Self {
        let enabled = Backend::ALL.into_iter().filter_map(|backend| Some((backend, value.get("enabled")?.get(backend.key())?.as_bool()?))).collect();
        let device = |value: &Value| {
            let text = |key: &str| value.get(key).and_then(Value::as_str);
            let id = text("id")?;
            let backend = Backend::ALL.into_iter().find(|backend| id.split_once(':').is_some_and(|(of, _)| of == backend.key()))?;
            let color = value.get("color").and_then(Value::as_arr).and_then(|rgb| match rgb {
                [r, g, b] => Some([r, g, b].map(|v| v.as_i64().unwrap_or(0).clamp(0, 255) as u8)),
                _ => None,
            });
            Some(HomeDevice {
                id: id.into(), name: text("name")?.into(), room: text("room").unwrap_or_default().into(), kind: KINDS.iter().find(|(name, _)| Some(*name) == text("kind"))?.1,
                is_on: value.get("on")?.as_bool()?, level: (value.get("level")?.as_i64()? as f32 / 1000.).clamp(0., 1.), color, backend,
            })
        };
        Self { enabled, devices: value.get("devices").and_then(Value::as_arr).unwrap_or_default().iter().filter_map(device).collect() }
    }
}

/// Opens a file of ours: never what a link leads to, and for the operator alone from now on.
fn open(path: &Path) -> std::io::Result<File> {
    let seen = std::fs::symlink_metadata(path)?;
    let strange = || Err(std::io::Error::other("it is no plain file"));
    if !seen.is_file() {
        return strange();
    }
    let file = File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let opened = file.metadata()?;
        // Another one may have taken its place in between.
        if (opened.dev(), opened.ino()) != (seen.dev(), seen.ino()) {
            return strange();
        }
        let mut rights = opened.permissions();
        if rights.mode() & 0o777 != 0o600 {
            rights.set_mode(0o600);
            file.set_permissions(rights)?;
        }
    }
    Ok(file)
}

/// Whether it is a folder itself: what a link leads to is not ours to write to or to empty.
pub fn is_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|seen| seen.is_dir())
}

/// `None` where there is no such file.
pub fn read(dir: &Path, name: &str) -> Result<Option<Value>, String> {
    let file = match open(&dir.join(name)) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(MOST_BYTES).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    parse_depth(&bytes, DEPTH).map(Some).map_err(|e| format!("{name} is broken: {e}"))
}

pub fn load(dir: &Path) -> Result<Stored, String> {
    Ok(read(dir, HOME)?.map(|value| Stored::from_json(&value)).unwrap_or_default())
}

pub fn save(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    save_bytes(dir, name, text.as_bytes())
}

/// Writes the file beside the old one and then takes its place. Not where a link stands for the folder.
pub fn save_bytes(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let write = || {
        let (mut folder, mut options) = (DirBuilder::new(), OpenOptions::new());
        folder.recursive(true);
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            folder.mode(0o700);
            options.mode(0o600);
        }
        // Through a link this makes nothing and touches nothing.
        folder.create(dir)?;
        if !is_folder(dir) {
            return Err(std::io::Error::other("its folder is no plain folder"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut rights = std::fs::metadata(dir)?.permissions();
            if rights.mode() & 0o077 != 0 {
                rights.set_mode(0o700);
                std::fs::set_permissions(dir, rights)?;
            }
        }
        let beside = dir.join(format!(".{name}.new"));
        // One that a crash has left.
        match std::fs::remove_file(&beside) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = options.open(&beside)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&beside, dir.join(name))
    };
    write().map_err(|e| e.to_string())
}
