//! Copy compatible edge settings and stream all matches from an immutable RAW snapshot.
use crate::{
    capture::{Channel, TriggerSlope, TriggerSource},
    event_search::{Criteria, Kind},
    raw_record::{Record, Tool},
    *,
};
use makepad_widgets::makepad_platform::thread::{Class, FrameJob, TaskPool};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct Exchange {
    export: Option<FrameJob<Result<PathBuf, String>>>,
    pub saved: Option<PathBuf>,
    pending: Option<(Channel, TriggerSlope, f64, Instant, Option<Instant>)>,
}

impl Exchange {
    pub fn saving(&self) -> bool {
        self.export.is_some()
    }
    pub fn applying(&self) -> bool {
        self.pending.is_some()
    }
}

impl Kind {
    fn slope(self) -> Option<TriggerSlope> {
        match self {
            Self::Rising => Some(TriggerSlope::Rising),
            Self::Falling => Some(TriggerSlope::Falling),
            Self::Either => Some(TriggerSlope::Either),
            _ => None,
        }
    }
}

fn trigger_matches(t: TriggerSettings, ch: Channel, slope: TriggerSlope, level: f64) -> bool {
    t.source == TriggerSource::Channel(ch)
        && t.slope == slope
        && (t.level_volts - level).abs() <= 1e-12 + level.abs() * 1e-9
}

impl Instrument {
    pub fn require_edge_family(&self) -> Result<(), String> {
        use crate::trigger_family::Family;
        match self.snapshot.as_ref().and_then(|s| s.setup.trigger_family.family) {
            Some(Family::Edge) => Ok(()),
            Some(other) => {
                Err(format!("{} trigger active   ·   Edge settings copy unavailable", other.name()))
            }
            None => Err("Trigger family unknown   ·   Edge settings copy unavailable".into()),
        }
    }

    pub fn edge_copy_available(&self) -> (bool, bool) {
        let Some(t) = self.trigger() else {
            return (false, false);
        };
        if self.raw.record.is_none() || self.require_edge_family().is_err() {
            return (false, false);
        }
        let read = matches!(t.source, TriggerSource::Channel(_));
        let apply = self.capture.as_ref().is_some_and(Capture::can_control)
            && !self.raw.search.criteria.kind.pulse()
            && !self.raw.event_io.applying();
        (read, apply)
    }

    pub fn import_edge(&mut self) -> Result<(), String> {
        self.require_edge_family()?;
        let t = self.trigger().ok_or("Waiting for an edge trigger readback")?;
        let TriggerSource::Channel(ch) = t.source else {
            return Err("The edge source has no analog voltage record".into());
        };
        let pinned = self.raw.record.as_ref().ok_or("Freeze an analog RAW record first")?;
        if pinned.channel != ch {
            let session = self.capture.as_ref().and_then(Capture::session_started);
            if session.is_none() || pinned.session != session {
                return Err("The trigger source belongs to another acquisition session".into());
            }
            let frames = self.acquired_record();
            let f = frames[ch.index()]
                .as_deref()
                .filter(|f| f.hardware_frames == pinned.id && f.phase_raw.is_some())
                .ok_or_else(|| format!("CH{} RAW is unavailable for this acquisition", ch.number()))?;
            if Record::capture(f).is_none() {
                return Err("Trigger source has no calibrated RAW record".into());
            }
            self.raw.freeze(ch, Some(f), session);
        }
        let kind = match t.slope {
            TriggerSlope::Rising => Kind::Rising,
            TriggerSlope::Falling => Kind::Falling,
            TriggerSlope::Either => Kind::Either,
        };
        let r = self.raw.record.as_ref().unwrap();
        let width = if self.raw.search.criteria.width > 0. {
            self.raw.search.criteria.width
        } else {
            r.data.x_increment * ((r.data.samples.len() - 1) as f64 / 16.).max(1.)
        };
        self.raw.configure_search(Criteria { kind, threshold: t.level_volts, width });
        self.dirty = true;
        Ok(())
    }

    pub fn apply_edge(&mut self) -> Result<(), String> {
        self.require_edge_family()?;
        let trigger = self.trigger().ok_or("Waiting for an edge trigger readback")?;
        let record = self.raw.record.as_ref().ok_or("Freeze an analog RAW record first")?;
        let c = self.raw.search.criteria;
        let ch = record.channel;
        let slope = c.kind.slope().ok_or("Pulse criteria cannot be copied to an edge trigger")?;
        if self.raw.event_io.applying() {
            return Err("Waiting for the previous edge trigger readback".into());
        }
        if !self.capture.as_ref().is_some_and(Capture::can_control) {
            return Err("The instrument connection is read-only".into());
        }
        if trigger_matches(trigger, ch, slope, c.threshold) {
            self.raw.message = Some("Edge trigger already matches this search".into());
        } else {
            self.set(Control::EdgeCriteria(ch, slope, c.threshold))?;
            let session = self.capture.as_ref().and_then(Capture::session_started);
            self.raw.event_io.pending = Some((ch, slope, c.threshold, Instant::now(), session));
            self.raw.message = Some("Waiting for edge trigger readback…".into());
        }
        self.dirty = true;
        Ok(())
    }

    pub fn save_events(&mut self, pool: &TaskPool) -> Result<(), String> {
        if self.raw.event_io.saving() {
            return Err("Saving event CSV…".into());
        }
        let r = self.raw.record.clone().ok_or("Freeze an analog RAW record first")?;
        if self.raw.tool != Tool::Search || self.raw.search.total == 0 {
            return Err("Search for matching events first".into());
        }
        let c = self.raw.search.criteria;
        self.raw.event_io.export = Some(
            pool.submit_frame_job(Class::Background, move || save_csv(&r, c).map_err(|e| e.to_string()))
                .map_err(|e| e.to_string())?,
        );
        self.raw.event_io.saved = None;
        self.raw.message = Some("Saving event CSV…".into());
        self.dirty = true;
        Ok(())
    }

    pub fn finish_event_work(&mut self) {
        let mut notice = None;
        if let Some((ch, slope, level, start, session)) = self.raw.event_io.pending {
            let same_session = self.capture.as_ref().and_then(Capture::session_started) == session;
            let family_error = self.require_edge_family().err();
            let matches = same_session
                && family_error.is_none()
                && self.trigger().is_some_and(|t| trigger_matches(t, ch, slope, level));
            if matches || family_error.is_some() || !same_session || start.elapsed() > Duration::from_secs(6)
            {
                self.raw.event_io.pending = None;
                notice = Some(if matches {
                    format!(
                        "Edge settings confirmed   CH{}   {}   {}",
                        ch.number(),
                        slope.as_str(),
                        volts(level, 4)
                    )
                } else {
                    family_error.unwrap_or_else(|| {
                        "Edge settings readback did not confirm the requested values".into()
                    })
                });
            }
        }
        if let Some(done) = self.raw.event_io.export.as_mut().and_then(|job| job.try_take()) {
            self.raw.event_io.export = None;
            notice = Some(match done.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(path) => {
                    let directory = path.parent().unwrap_or_else(|| Path::new("."));
                    let message = format!("Saved CSV in {}", directory.display());
                    self.raw.event_io.saved = Some(path);
                    message
                }
                Err(e) => format!("Save event CSV failed: {e}"),
            });
        }
        if let Some(message) = notice {
            if self.raw.tool == Tool::Search && self.raw.source.is_some() {
                self.raw.message = Some(message);
            }
            self.dirty = true;
        }
    }
}

fn save_csv(r: &Record, c: Criteria) -> io::Result<PathBuf> {
    let dir = crate::capture_directory("Documents")?;
    fs::create_dir_all(&dir)?;
    let stamp =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let path =
        dir.join(format!("events-CH{}-{}-{}-{stamp}.csv", r.channel.number(), r.id, std::process::id()));
    atomic_csv(&path, |out| write_events(r, c, out))?;
    Ok(path)
}

pub(crate) fn atomic_csv(
    path: &Path,
    write: impl FnOnce(&mut io::BufWriter<fs::File>) -> io::Result<()>,
) -> io::Result<()> {
    let partial = path.with_extension("part");
    let file = fs::OpenOptions::new().create_new(true).write(true).open(&partial)?;
    let mut out = io::BufWriter::new(file);
    let result = write(&mut out).and_then(|()| out.flush());
    drop(out);
    let result = result.and_then(|()| fs::rename(&partial, path));
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

fn write_events(r: &Record, c: Criteria, mut out: impl Write) -> io::Result<()> {
    writeln!(
        out,
        "event,channel,hardware_record,kind,threshold_volts,limit_seconds,start_seconds,width_seconds"
    )?;
    let limit = if c.kind.pulse() { c.width.to_string() } else { String::new() };
    let mut n = 0;
    let mut result = Ok(());
    c.visit(r, 0, |_, hit| {
        n += 1;
        result = (|| {
            write!(
                out,
                "{n},CH{},{},{},{},{},{},",
                r.channel.number(),
                r.id,
                c.kind.name(),
                c.threshold,
                limit,
                hit.time
            )?;
            if let Some(width) = hit.width {
                write!(out, "{width}")?;
            }
            writeln!(out)
        })();
        result.is_ok()
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_csv_write_leaves_no_partial_export() {
        let name = format!(
            "dso-{}-{}.csv",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        );
        let path = std::env::temp_dir().join(name);
        assert!(atomic_csv(&path, |out| {
            writeln!(out, "incomplete")?;
            Err(io::Error::other("fixture full disk"))
        })
        .is_err());
        assert!(!path.exists() && !path.with_extension("part").exists());
    }
}
