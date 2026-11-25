//! An in-memory printer. Its layout supplies the same tray and head report as a linked machine.

use crate::model::{AmsUnit, CloudNozzleId, Colour, Extruder, LoadedSlot, Nozzle, PrinterState, Temperature, Tray, TrayId};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualSetup {
    pub name: String,
    pub model: String,
    /// Numbered tools have one spool each. Otherwise the trays feed one or two nozzles.
    pub numbered_heads: bool,
    pub heads: usize,
    pub trays: Vec<VirtualTray>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualTray {
    pub head: usize,
    pub id: TrayId,
    pub material: Option<String>,
    /// sRGB, 0xRRGGBB.
    pub colour: Option<u32>,
}

impl VirtualTray {
    fn report(&self) -> Tray {
        let colour = self.colour.map(|rgb| {
            let [_, r, g, b] = rgb.to_be_bytes();
            Colour([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0])
        });
        Tray {
            id: Some(self.id), present: Some(self.material.is_some()), material: self.material.clone(),
            colour, ..Default::default()
        }
    }
}

/// The idle machine. A numbered tool reports its own unit, while the two nozzle sides can
/// each have several units and an external spool.
pub fn report(setup: &VirtualSetup) -> PrinterState {
    let mut state = PrinterState {
        numbered_heads: setup.numbered_heads, gcode_state: Some("IDLE".into()), storage: Some(true),
        bed: Temperature { current: Some(20.0), target: Some(0.0) }, details: vec![("Printer".into(), "virtual".into())],
        ..Default::default()
    };
    let mut units = BTreeMap::new();
    for head in 0..setup.heads {
        let id = if setup.numbered_heads {
            let Ok(h) = u8::try_from(head) else { break };
            let tray = Tray { id: Some(TrayId { ams: h, slot: 0 }), present: Some(false), ..Default::default() };
            let id = CloudNozzleId(h);
            state.ams.push(AmsUnit { id: Some(h), extruder: Some(id), trays: vec![tray], ..Default::default() });
            id
        } else {
            match head { 0 => CloudNozzleId(1), 1 => CloudNozzleId(0), _ => break }
        };
        state.extruders.push(Extruder { id: Some(id), ..Default::default() });
        state.nozzles.push(Nozzle { id: Some(id), diameter: Some(0.4), kind: Some("hardened steel".into()) });
    }
    for slot in &setup.trays {
        let Some(extruder) = state.extruders.get_mut(slot.head) else { continue };
        let tray = slot.report();
        if setup.numbered_heads {
            extruder.loaded = slot.material.is_some().then_some(LoadedSlot::Tray(slot.id));
            state.ams[slot.head].trays[0] = tray;
        } else if matches!(slot.id.ams, 254 | 255) {
            state.external.push(tray);
        } else {
            let unit = units.entry(slot.id.ams).or_insert_with(|| AmsUnit {
                id: Some(slot.id.ams), extruder: extruder.id, ..Default::default()
            });
            unit.trays.push(tray);
        }
    }
    state.ams.extend(units.into_values());
    state
}

#[cfg(not(target_arch = "wasm32"))]
use crate::{job, link::{publish, Shared}, Command, CommandState, ConnectionStatus, JobStage, JobStatus, Snapshot};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{atomic::Ordering, Arc};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct VirtualPrinter {
    setup: VirtualSetup,
    snapshot: Snapshot,
    plate_check: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl VirtualPrinter {
    fn new(setup: VirtualSetup) -> Self {
        let snapshot = Snapshot {
            virtual_printer: true, name: setup.name.clone(), model: setup.model.clone(),
            status: ConnectionStatus::Connected, state: Arc::new(report(&setup)), ..Default::default()
        };
        Self { setup, snapshot, plate_check: false }
    }

    fn reconfigure(&mut self, setup: VirtualSetup) -> bool {
        if self.setup == setup { return false; }
        self.snapshot.name = setup.name.clone();
        self.snapshot.model = setup.model.clone();
        self.snapshot.state = Arc::new(report(&setup));
        self.setup = setup;
        true
    }

    fn command(&mut self, command: Command) -> bool {
        let (name, why) = match command {
            Command::Print(print) => {
                self.snapshot.job_sends += 1;
                if matches!(self.snapshot.command, Some(("print", _))) { self.snapshot.command = None; }
                let state = &self.snapshot.state;
                let why = if self.plate_check && !print.options.plate_clear { Some("Confirm the plate is clear first".into()) }
                    else if self.setup.numbered_heads { job::heads_fit(state, print.job.facts(), &print) }
                    else { job::preflight(state, &print) };
                let why = why.unwrap_or_else(|| "A virtual printer can't run jobs yet: that comes in the next update".into());
                self.snapshot.job = Some(JobStatus { name: print.job.name().into(), file: String::new(), stage: JobStage::Failed(why) });
                return true;
            }
            Command::Pause => ("pause", "no job is running"),
            Command::Resume => ("resume", "no job is running"),
            Command::Stop => ("stop", "no job is running"),
            Command::ClearError => ("clean_print_error", "there is no printer error to clear"),
            Command::CheckStorage => {
                let why = "a virtual printer keeps no files";
                self.snapshot.storage_files = Some(Err(why.into()));
                ("check_storage", why)
            }
        };
        let answer = Some((name, CommandState::Failed(why.into())));
        let changed = answer != self.snapshot.command;
        self.snapshot.command = answer;
        changed
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn run(shared: Arc<Shared>, setup: VirtualSetup) {
    let mut printer = VirtualPrinter::new(setup);
    publish(&shared, &printer.snapshot);
    while !shared.stop.load(Ordering::Acquire) {
        let mut changed = false;
        for command in shared.queued() { changed |= printer.command(command); }
        let pending = shared.pending_virtual.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(setup) = pending { changed |= printer.reconfigure(setup); }
        if changed { publish(&shared, &printer.snapshot); }
        std::thread::park();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{NozzleSide, PrintJob, PrinterLink};
    use std::time::{Duration, Instant};

    fn slot(head: usize, ams: u8, slot: u8) -> VirtualTray {
        VirtualTray { head, id: TrayId { ams, slot }, material: Some("PLA".into()), colour: Some(0x123456) }
    }

    fn setup(numbered_heads: bool, heads: usize, trays: Vec<VirtualTray>) -> VirtualSetup {
        VirtualSetup { name: "Virtual printer".into(), model: "Virtual model".into(), numbered_heads, heads, trays }
    }

    #[test]
    fn numbered_tools_report_their_spools() {
        let mut tools = setup(true, 4, (0..4).map(|h| slot(h, h as u8, 0)).collect());
        tools.trays[2].material = Some("PETG".into());
        tools.trays[3].material = None;
        let state = report(&tools);
        assert!(state.numbered_heads && state.ready_for_job() && state.storage == Some(true));
        assert_eq!((state.ams.len(), state.extruders.len()), (4, 4));
        for (h, unit) in state.ams.iter().enumerate() {
            let id = TrayId { ams: h as u8, slot: 0 };
            assert_eq!((unit.id, unit.trays.len(), unit.trays[0].id), (Some(id.ams), 1, Some(id)));
            assert_eq!(state.head_of(unit.extruder.unwrap()), Some(h));
            assert_eq!(state.extruders[h].loaded, (h != 3).then_some(LoadedSlot::Tray(id)));
        }
        let tray = state.tray(TrayId { ams: 2, slot: 0 }).unwrap();
        assert_eq!((tray.material.as_deref(), tray.colour), (Some("PETG"), Colour::parse("123456FF")));
        assert_eq!(state.ams[3].trays[0].present, Some(false));
    }

    #[test]
    fn nozzle_units_and_external_spools_report_their_sides() {
        let mut trays: Vec<_> = (0..4).map(|s| slot(0, 0, s)).collect();
        trays.push(slot(0, 254, 254));
        let mut sides = setup(false, 1, trays);
        let state = report(&sides);
        assert!(!state.numbered_heads);
        assert_eq!(state.nozzles[0].id, Some(CloudNozzleId(1)));
        assert_eq!(state.extruders[0].id, state.nozzles[0].id);
        assert_eq!((state.ams.len(), state.ams[0].trays.len(), state.external.len()), (1, 4, 1));
        assert_eq!(state.head_of(state.ams[0].extruder.unwrap()), Some(0));
        assert_eq!(state.external[0].id, Some(TrayId { ams: 254, slot: 254 }));
        sides.heads = 2;
        sides.trays.extend([slot(1, 1, 0), slot(1, 255, 255)]);
        let state = report(&sides);
        assert_eq!(state.external.len(), 2);
        assert_eq!(state.head_of(state.ams[1].extruder.unwrap()), Some(1));
        for (head, side) in [NozzleSide::Left, NozzleSide::Right].into_iter().enumerate() {
            let id = (254 + head) as u8;
            assert_eq!(state.head_of(state.extruders[head].id.unwrap()), Some(head));
            assert!(state.trays().any(|(feed, t)| feed == Some(side) && t.id == Some(TrayId { ams: id, slot: id })));
        }
    }

    #[test]
    fn commands_use_the_reported_material_and_keep_their_answers() {
        let checked = crate::safety::tests::checked_square("square");
        for numbered in [false, true] {
            let mut s = setup(numbered, 2, vec![slot(0, 0, 0), slot(1, 1, 0)]);
            s.trays[1].material = Some("PETG".into());
            let print = PrintJob { job: checked.clone(), trays: vec![Some(s.trays[1].id)], used: vec![0], options: Default::default() };
            let mut printer = VirtualPrinter::new(s.clone());
            printer.command(Command::Pause);
            assert_eq!(printer.snapshot.command, Some(("pause", CommandState::Failed("no job is running".into()))));
            printer.command(Command::Print(print.clone()));
            let job = printer.snapshot.job.clone().unwrap();
            let reason = if !numbered && !crate::printing_supported() { crate::UNSUPPORTED_PRINTING } else { "holds PETG" };
            assert!(matches!(&job.stage, JobStage::Failed(why) if why.contains(reason)), "{:?}", job.stage);
            assert_eq!(printer.snapshot.job_sends, 1);
            s.trays[1].material = Some("PLA".into());
            s.trays[1].colour = Some(0xff2200);
            printer.reconfigure(s);
            assert_eq!(printer.snapshot.state.tray(print.trays[0].unwrap()).unwrap().colour, Colour::parse("FF2200FF"));
            assert_eq!(printer.snapshot.job.as_ref(), Some(&job));
            assert_eq!(printer.snapshot.command.as_ref().unwrap().0, "pause");
            printer.command(Command::Print(print));
            let reason = if !numbered && !crate::printing_supported() { crate::UNSUPPORTED_PRINTING } else { "can't run jobs yet" };
            assert!(matches!(&printer.snapshot.job.as_ref().unwrap().stage, JobStage::Failed(why) if why.contains(reason)));
            assert_eq!(printer.snapshot.job_sends, 2);
        }
    }

    #[test]
    fn link_publishes_reconfigured_spools() {
        fn until(link: &mut PrinterLink, what: &str, ready: impl Fn(&Snapshot) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if link.poll().is_some_and(|s| ready(&s)) { return; }
                assert!(Instant::now() < deadline, "waiting for {what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let mut s = setup(false, 1, vec![slot(0, 0, 0)]);
        let mut link = PrinterLink::virtual_printer(s.clone());
        until(&mut link, "virtual printer", |s| s.status == ConnectionStatus::Connected && s.virtual_printer);
        s.trays[0].colour = Some(0xabcdef);
        link.set_virtual(s);
        until(&mut link, "edited tray", |s| s.state.tray(TrayId { ams: 0, slot: 0 }).and_then(|t| t.colour) == Colour::parse("ABCDEFFF"));
    }
}
