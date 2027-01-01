//! The house's rig over Art-Net. Of all that hangs there only the two washes are ever lit: no smoke,
//! strobe, laser or ultraviolet, whatever is said to the duck.
//!
//! The desk is taken with the first light and given back with the last: another one that has it keeps it.
use super::{Backend, DeviceKind, HomeBackend, HomeDevice, HomeEvent, Want};
use makepad_show_control::{RigColors, RoomShow, ARTNET_BROADCAST_ADDR};
use std::path::{Path, PathBuf};

/// A desk that sends until it is dropped, which leaves the rig dark.
pub trait Rig: Send {
    fn light(&self, level: f32, color: [u8; 3]);
}

/// Which faders and knobs of the desk are the washes': their two dimmers, and where they point.
const DIMMERS: [usize; 2] = [1, 2];
const MOVER: usize = 1;
const PAN_TILT: [usize; 2] = [0, 1];

impl Rig for RoomShow {
    fn light(&self, level: f32, color: [u8; 3]) {
        self.set_colors(RigColors { washes: Some(color.map(|v| f32::from(v) / 255.)), laser_strobe: Some([0.; 3]) });
        PAN_TILT.into_iter().for_each(|knob| self.set_device_knob(MOVER, knob, 0.5));
        DIMMERS.into_iter().for_each(|fader| self.set_fader(fader, level));
    }
}

type Open = fn(&Path) -> Result<Box<dyn Rig>, String>;

/// `dir` is the duck's own: a desk goes on from the file in its folder, and that of the house's desk may
/// hold a lit laser.
fn open(dir: &Path) -> Result<Box<dyn Rig>, String> {
    match std::fs::remove_file(dir.join("current.ron")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("the rig cannot start from the dark: {e}")),
        _ => {}
    }
    Ok(Box::new(RoomShow::start(dir.to_path_buf(), ARTNET_BROADCAST_ADDR.into())?))
}

pub struct ArtNetDmxBackend {
    dir: PathBuf,
    open: Open,
    rig: Option<Box<dyn Rig>>,
    device: HomeDevice,
}

impl ArtNetDmxBackend {
    pub fn new(dir: PathBuf) -> Self {
        Self::opened_by(dir, open)
    }

    pub fn opened_by(dir: PathBuf, open: Open) -> Self {
        let device = HomeDevice { id: "artnet:washes".into(), name: "Party rig".into(), room: String::new(), kind: DeviceKind::Color, is_on: false, level: 1., color: Some([255; 3]), backend: Backend::ArtNet };
        Self { dir, open, rig: None, device }
    }

    fn take(&self) -> Result<Box<dyn Rig>, String> {
        (self.open)(&self.dir).map_err(|why| if why.contains("already active") { "Another light desk runs the party rig now, so I leave it alone.".into() } else { format!("The party rig does not start: {why}") })
    }
}

impl HomeBackend for ArtNetDmxBackend {
    fn backend(&self) -> Backend {
        Backend::ArtNet
    }

    /// It begins dark, however it was left, and the operator switches it on.
    fn load(&mut self, known: Vec<HomeDevice>) -> bool {
        if let Some(known) = known.first() {
            (self.device.level, self.device.color) = (known.level, known.color.or(self.device.color));
        }
        false
    }

    fn enable(&mut self, on: bool) {
        if !on {
            (self.rig, self.device.is_on) = (None, false);
        }
    }

    fn apply(&mut self, wants: &[Want], _: &mut Vec<HomeEvent>) -> Result<(), String> {
        for want in wants {
            let mut next = self.device.clone();
            want.put(&mut next);
            // Also one that somebody else has left lit goes dark: taken for a moment, and dropped.
            let rig = match self.rig.take() {
                Some(rig) => rig,
                None => {
                    self.device.is_on = false;
                    self.take()?
                }
            };
            if next.is_on {
                rig.light(next.level, next.color.unwrap_or([255; 3]));
                self.rig = Some(rig);
            }
            self.device = next;
        }
        Ok(())
    }

    fn devices(&self) -> &[HomeDevice] {
        std::slice::from_ref(&self.device)
    }

    fn status(&self) -> String {
        if self.rig.is_some() { "Sending" } else { "Silent" }.into()
    }
}
