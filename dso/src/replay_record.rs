//! An immutable, chronological voltage record. The preview and file never use
//! reduced DAC codes or display-envelope extrema as a substitute for samples.
use crate::capture::{Channel, Coupling, Frame, PhaseSamples};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const MAX_POINTS: usize = 131_072;
pub const SLOTS: usize = 4;
const MAGIC: &[u8; 8] = b"DSOWAVE1";
// Little endian: magic, four one-byte channel/source/clipping/coupling fields,
// record u64, count u32, origin/interval/scale/offset f64, volts f32[], FNV-1a u32.
const HEADER: usize = 56;

pub struct Record {
    pub channel: Channel,
    pub id: u64,
    pub raw: bool,
    pub clipped: bool,
    pub coupling: Coupling,
    pub scale: f64,
    pub offset: f64,
    pub data: Arc<PhaseSamples>,
    pub min: f64,
    pub max: f64,
}

impl Record {
    pub fn capture(f: &Frame) -> Result<Self, String> {
        let raw = f.phase_raw.is_some();
        let data = if let Some(r) = &f.phase_raw {
            r.clone()
        } else {
            match f.timed_samples {
                Some(true) if f.samples.len() <= MAX_POINTS => (),
                Some(true) => return Err(format!("Record exceeds {MAX_POINTS} samples")),
                Some(false) => {
                    return Err(
                        "Display is a min/max envelope. A timed RAW page is required.".into(),
                    );
                }
                None => return Err("Source has not confirmed sample timing.".into()),
            }
            Arc::new(PhaseSamples {
                samples: f.samples.clone(),
                x_origin: f.x_origin,
                x_increment: f.x_increment,
            })
        };
        Self {
            channel: f.channel,
            id: f.hardware_frames,
            raw,
            clipped: f.clipped,
            coupling: f.coupling,
            scale: f.volts_per_div,
            offset: f.offset_volts,
            data,
            min: 0.,
            max: 0.,
        }
        .validate()
    }
    fn validate(mut self) -> Result<Self, String> {
        let d = &self.data;
        if !(2..=MAX_POINTS).contains(&d.samples.len())
            || !d.x_increment.is_finite()
            || d.x_increment <= 0.
            || !d.x_origin.is_finite()
            || !(d.x_origin + d.x_increment * d.samples.len() as f64).is_finite()
            || !(self.scale.is_finite() && self.scale > 0.)
            || !self.offset.is_finite()
        {
            return Err("Invalid record length or calibration".into());
        }
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for &v in &d.samples {
            if !v.is_finite() {
                return Err("Non-finite voltage in the record".into());
            }
            lo = lo.min(v);
            hi = hi.max(v);
        }
        (self.min, self.max) = (lo as f64, hi as f64);
        Ok(self)
    }
    pub fn repeat_hz(&self) -> f64 {
        1. / (self.data.x_increment * self.data.samples.len() as f64)
    }
    pub fn time(&self, index: usize) -> f64 {
        self.data.x_origin + self.data.x_increment * index as f64
    }
    pub fn source(&self) -> &'static str {
        if self.raw { "RAW" } else { "Timed display" }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(HEADER + self.data.samples.len() * 4 + 4);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&[
            self.channel.number(),
            u8::from(self.raw),
            u8::from(self.clipped),
            match self.coupling {
                Coupling::DC => 0,
                Coupling::AC => 1,
                Coupling::Ground => 2,
                Coupling::DC50 => 3,
            },
        ]);
        b.extend_from_slice(&self.id.to_le_bytes());
        b.extend_from_slice(&(self.data.samples.len() as u32).to_le_bytes());
        for v in [
            self.data.x_origin,
            self.data.x_increment,
            self.scale,
            self.offset,
        ] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for &v in &self.data.samples {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&checksum(&b).to_le_bytes());
        b
    }
    fn decode(b: &[u8]) -> Result<Self, String> {
        let bad = || "Invalid or damaged .dsowave file".to_string();
        if b.len() < HEADER + 12 || &b[..8] != MAGIC || b[9] > 1 || b[10] > 1 {
            return Err(bad());
        }
        let n = u32::from_le_bytes(b[20..24].try_into().unwrap()) as usize;
        if !(2..=MAX_POINTS).contains(&n)
            || b.len() != HEADER + 4 * n + 4
            || checksum(&b[..b.len() - 4])
                != u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap())
        {
            return Err(bad());
        }
        let channel = *Channel::ALL
            .get(usize::from(b[8]).wrapping_sub(1))
            .ok_or_else(bad)?;
        let coupling = match b[11] {
            0 => Coupling::DC,
            1 => Coupling::AC,
            2 => Coupling::Ground,
            3 => Coupling::DC50,
            _ => return Err(bad()),
        };
        let number = |i| f64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        let samples = b[HEADER..b.len() - 4]
            .chunks_exact(4)
            .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
            .collect();
        let data = Arc::new(PhaseSamples {
            samples,
            x_origin: number(24),
            x_increment: number(32),
        });
        Self {
            channel,
            id: u64::from_le_bytes(b[12..20].try_into().unwrap()),
            raw: b[9] == 1,
            clipped: b[10] == 1,
            coupling,
            scale: number(40),
            offset: number(48),
            data,
            min: 0.,
            max: 0.,
        }
        .validate()
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c9dc5, |v, &b| {
        (v ^ u32::from(b)).wrapping_mul(0x01000193)
    })
}

pub fn directory() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("MAKEPAD_DSO_REPLAY_DIR") {
        return Ok(PathBuf::from(path));
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("MAKEPAD_DSO_PANEL").is_some() {
        let path = Path::new("/tmp/dso-home/preferences");
        if !fs::read_to_string("/proc/self/mountinfo")
            .unwrap_or_default()
            .lines()
            .any(|line| line.split_whitespace().nth(4) == path.to_str())
        {
            return Err("Persistent instrument storage is unavailable".into());
        }
        return Ok(path.join("Waveforms"));
    }
    Ok(crate::capture_directory("Documents").map_err(|e| e.to_string())?.join("Waveforms"))
}

pub fn slot_path(dir: &Path, slot: usize) -> PathBuf {
    dir.join(format!("slot-{}.dsowave", slot + 1))
}
pub fn load(path: &Path) -> Result<Record, String> {
    let mut b = Vec::new();
    fs::File::open(path)
        .and_then(|f| {
            f.take((HEADER + MAX_POINTS * 4 + 5) as u64)
                .read_to_end(&mut b)
        })
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                "The selected slot is empty".into()
            } else {
                e.to_string()
            }
        })?;
    Record::decode(&b)
}

pub fn save(path: &Path, r: &Record, overwrite: bool) -> Result<bool, String> {
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let partial = path.with_extension(format!("{}-{unique}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&partial)
        .map_err(|e| e.to_string())?;
    let result = (|| -> io::Result<bool> {
        f.write_all(&r.bytes())?;
        f.sync_all()?;
        drop(f);
        if overwrite {
            fs::rename(&partial, path)?;
        } else {
            match fs::hard_link(&partial, path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
                r => r?,
            }
        }
        Ok(true)
    })();
    let _ = fs::remove_file(partial);
    result.map_err(|e| e.to_string())
}
pub fn export(dir: &Path, r: &Record) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = dir.join(format!("CH{}-{}-{stamp}.csv", r.channel.number(), r.id));
    crate::event_exchange::atomic_csv(&path, |out| {
        writeln!(
            out,
            "channel,hardware_record,source,coupling,clipped,sample_index,time_seconds,volts"
        )?;
        for (i, &v) in r.data.samples.iter().enumerate() {
            writeln!(
                out,
                "{},{},{},{},{},{},{},{}",
                r.channel.number(),
                r.id,
                r.source(),
                r.coupling.token(),
                r.clipped,
                i,
                r.time(i),
                v
            )?;
        }
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn store_preserves_every_timed_sample_and_rejects_damage_and_envelopes() {
        let mut f = crate::plot::test_waveform(91);
        f.timed_samples = Some(false);
        assert!(Record::capture(&f).err().unwrap().contains("envelope"));
        f.phase_raw = Some(Arc::new(PhaseSamples {
            samples: vec![-0.8, 1.1, 0.55],
            x_origin: -0.2,
            x_increment: 0.125,
        }));
        f.clipped = true;
        let r = Record::capture(&f).unwrap();
        let mut b = r.bytes();
        let copy = Record::decode(&b).unwrap();
        assert_eq!(copy.data.samples, r.data.samples);
        assert!((copy.time(2) - 0.05).abs() < 1e-12);
        assert_eq!(copy.repeat_hz(), 1. / 0.375);
        assert!(copy.clipped && copy.raw);
        b[25] ^= 1;
        assert!(Record::decode(&b).is_err());
        assert!(Record::decode(&b[..55]).is_err());
    }

    #[test]
    fn saving_over_an_existing_slot_requires_confirmation() {
        let dir = std::env::temp_dir().join(format!(
            "dso-wave-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = slot_path(&dir, 0);
        let mut f = crate::plot::test_waveform(8);
        f.timed_samples = Some(true);
        let first = Record::capture(&f).unwrap();
        assert!(save(&path, &first, false).unwrap());
        f.hardware_frames += 1;
        let second = Record::capture(&f).unwrap();
        assert!(!save(&path, &second, false).unwrap());
        assert_eq!(load(&path).unwrap().id, first.id);
        assert!(save(&path, &second, true).unwrap());
        assert_eq!(load(&path).unwrap().id, second.id);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
