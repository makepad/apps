//! Frozen, calibrated RAW inspection. The acquisition keeps running independently.
use crate::{capture::{Channel, Frame, PhaseSamples}, Instrument};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Record {
    pub data: Arc<PhaseSamples>,
    pub deep: bool,
    pub extrema: Arc<[(u32,u32)]>,
    pub id: u64,
    pub session: Option<crate::host::Instant>,
    pub channel: Channel,
    pub scale: f64,
    pub offset: f64,
}

pub(crate) const PEAK_BLOCK: usize = 256;

/// The exact positions of each block's min and max keep a one-sample event
/// visible when the operator views millions of samples across a small screen.
pub(crate) fn block_extrema(samples: &[f32]) -> Arc<[(u32,u32)]> {
    samples.chunks_exact(PEAK_BLOCK).enumerate().map(|(block,chunk)| {
        let mut min=0;
        let mut max=0;
        for (i,&v) in chunk.iter().enumerate().skip(1) {
            if v<chunk[min] { min=i; }
            if v>chunk[max] { max=i; }
        }
        ((block*PEAK_BLOCK+min) as u32,(block*PEAK_BLOCK+max) as u32)
    }).collect()
}

impl Record {
    pub fn capture(frame: &Frame) -> Option<Self> {
        let data = frame.phase_raw.as_ref()?;
        if data.samples.len() < 2 || !data.x_increment.is_finite() || data.x_increment <= 0.0 ||
            !data.x_origin.is_finite() || !(data.x_origin + (data.samples.len()-1) as f64 * data.x_increment).is_finite() ||
            !(frame.volts_per_div.is_finite() && frame.volts_per_div > 0.) || !frame.offset_volts.is_finite() {
            return None;
        }
        Some(Self { session:None, deep:false, extrema: Arc::default(), data: data.clone(), channel: frame.channel, id: frame.hardware_frames,
            scale: frame.volts_per_div, offset: frame.offset_volts })
    }

    pub fn time(&self, index: usize) -> f64 {
        self.data.x_origin + index as f64 * self.data.x_increment
    }
}

/// Inclusive indices keep both endpoints reachable and avoid subtracting large time origins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Window {
    pub first: usize,
    pub last: usize,
}

impl Window {
    pub fn full(n: usize) -> Self { Self { first: 0, last: n-1 } }

    pub(crate) fn centered(n: usize, span: usize, center: f64) -> Self {
        let span = span.clamp(1, n-1);
        let first = (center - span as f64 / 2.).round().clamp(0., (n-1-span) as f64) as usize;
        Self { first, last: first + span }
    }

    pub fn center(self) -> f64 { (self.first + self.last) as f64 * 0.5 }
    pub fn span(self) -> usize { self.last-self.first }

    pub fn zoom(&mut self, n: usize, factor: f64) {
        *self = Self::centered(n, (self.span() as f64 / factor).round() as usize, self.center());
    }

    pub fn pan(&mut self, n: usize, fraction: f64) {
        *self = Self::centered(n, self.span(), fraction * (n-1) as f64);
    }
}

#[derive(Default)]
pub(crate) struct Inspector {
    pub download: Option<crate::capture::deep_capture::Download>,
    pub message: Option<String>,
    pub tool: Tool,
    pub search: crate::event_search::Search,
    pub event_io: crate::event_exchange::Exchange,
    pub histogram: crate::histogram::Histogram,
    pub test: crate::raw_test::TestRun,
    pub hit: Option<f64>,
    pub drawing_zone: bool,
    pub refs: References,
    pub edit_reference: bool,
    pub delta: Option<Record>,
    pub source: Option<Channel>,
    pub record: Option<Record>,
    pub window: Window,
}

impl Inspector {
    pub fn freeze(&mut self, ch: Channel, frame: Option<&Frame>, session:Option<crate::host::Instant>) {
        if self.test.rule.as_ref().is_some_and(|r| r.base().channel != ch) {
            self.test = Default::default();
        }
        self.delta = None;
        self.histogram=Default::default();
        self.download = None;
        self.message = None;
        self.drawing_zone = false;
        self.test.viewing = None;
        self.hit = None;
        self.source = Some(ch);
        self.record = frame.filter(|f| f.channel == ch).and_then(Record::capture);
        if let Some(r)=&mut self.record { r.session=session; }
        self.window = self.record.as_ref().map_or(Window::default(), |r| Window::full(r.data.samples.len()));
        self.refresh_search();
        if self.tool==Tool::Histogram { self.histogram_view(); }

    }

    pub fn window(&mut self, factor: f64, center: Option<f64>) -> bool {
        let Some(r) = &self.record else { return false; };
        if !factor.is_finite() || factor <= 0. || center.is_some_and(|v| !v.is_finite()) { return false; }
        let n = r.data.samples.len();
        self.window.zoom(n, factor);
        if let Some(x) = center { self.window.pan(n, x); }
        true
    }
}

impl Instrument {
    pub(crate) fn inspect_raw(&mut self, ch: Channel) {
        self.peer_raw = None;
        let frames = self.acquired_record();
        self.raw.freeze(ch, frames[ch.index()].as_deref(),self.capture.as_ref().and_then(crate::capture::Capture::session_started));
        self.set_focus(true);
        self.dirty = true;
    }

    pub(crate) fn freeze_full(&mut self) -> bool {
        let Some(ch) = self.raw.source else { return false; };
        let Some(capture) = &self.capture else { return false; };
        if self.raw.download.is_some() { return false; }
        self.dirty=true;
        match capture.freeze_full(ch) {
            Ok(rx) => {
                self.raw.download=Some(rx);
                self.raw.message=Some("Reading complete RAW aperture…".into());
                true
            }
            Err(e) => { self.raw.message=Some(e); false }
        }
    }

    pub(crate) fn finish_download(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx)=&self.raw.download else { return; };
        let result=match rx.try_recv() {
            Err(TryRecvError::Empty)=>return,
            Err(TryRecvError::Disconnected)=>Err("RAW reader disconnected".to_string()),
            Ok(r)=>r,
        };
        self.raw.download=None;
        self.raw.message=result.as_ref().err().cloned();
        if let Ok(r)=result {
            self.raw.delta=None;
            self.raw.window=Window::full(r.data.samples.len());
            self.raw.record=Some(r);
            self.raw.hit=None;
            self.raw.drawing_zone=false;
            self.raw.test.viewing=None;
            self.raw.histogram=Default::default();
            self.raw.refresh_search();
            if self.raw.tool==Tool::Histogram {self.raw.histogram_view();}
        }
        self.dirty=true;
    }

    pub(crate) fn close_raw(&mut self) {
        self.peer_raw = None;
        self.raw.histogram=Default::default();
        self.raw.test.running = false;
        self.raw.drawing_zone = false;
        self.raw.download=None;
        self.raw.message=None;
        self.raw.delta=None;
        self.raw.search=Default::default();
        self.raw.source = None;
        self.raw.record = None;
        self.dirty = true;
    }

    pub(crate) fn raw_window(&mut self, factor: f64, center: Option<f64>) -> bool {
        let ok = self.raw.window(factor, center);
        self.dirty |= ok;
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::test_waveform;

    #[test]
    fn zoom_preserves_pinned_volts_and_both_raw_time_endpoints() {
        let mut frame = test_waveform(42);
        frame.phase_raw = Some(Arc::new(PhaseSamples {
            samples: (0..32768).map(|i| if i==32766 { -1.75 } else { 0.25 }).collect(),
            x_increment: 2.5e-9, x_origin: -0.023,
        }));
        let mut inspector = Inspector::default();
        inspector.freeze(frame.channel, Some(&frame),None);
        let original = frame.phase_raw.take().unwrap();
        assert!(Arc::ptr_eq(&inspector.record.as_ref().unwrap().data, &original));
        assert!(inspector.window(8192., Some(1.)));
        assert_eq!(inspector.window, Window { first: 32763, last: 32767 });
        let record = inspector.record.as_ref().unwrap();
        assert_eq!(record.time(inspector.window.last), -0.023+32767.*2.5e-9);
        assert_eq!(record.data.samples[32766], -1.75);
        assert!(inspector.window(1., Some(-1.)));
        assert_eq!(inspector.window, Window { first: 0, last: 4 });
        assert!(!inspector.window(f64::NAN, None));
        inspector.freeze(frame.channel, Some(&frame),None);
        assert!(inspector.record.is_none());
    }
}

#[derive(Default,Clone,Copy,PartialEq,Eq)]
pub(crate) enum Tool { #[default] Zoom, Test, Reference, Histogram, Search }

#[derive(Default)]
pub(crate) struct References {
    pub slots: [Option<Record>;10],
    pub appearance: [crate::reference::Appearance;10],
    pub selected: usize,
    pub visible: bool,
}

impl Inspector {
    pub fn switch_tool(&mut self, tool:Tool) {
        if self.tool==Tool::Histogram && tool!=Tool::Histogram {self.fit_histogram(false);}
        self.tool=tool;
        self.drawing_zone=false;
        self.histogram.drawing=false;
        self.message=None;
        if tool==Tool::Search {self.open_search();}
        if matches!(tool,Tool::Test|Tool::Histogram|Tool::Search) { self.delta=None; }
        if tool==Tool::Histogram && self.histogram.gate.is_none() {self.histogram_view();}
        if tool!=Tool::Histogram {self.histogram.accumulating=false;}
    }

    pub fn histogram_view(&mut self) -> bool {
        let Some(r)=&self.record else {return false;};
        let (scale,offset)=self.histogram.display_axis(r);
        let Some(g)=crate::raw_test::Zone::new(r.time(self.window.first),r.time(self.window.last),-offset-4.*scale,-offset+4.*scale) else {return false;};
        self.histogram_gate(g,self.histogram.axis)
    }

    pub fn histogram_gate(&mut self, g:crate::raw_test::Zone, axis:crate::histogram::Axis)->bool {
        let Some(r)=&self.record else {return false;};
        if r.time(0)>g.from || r.time(r.data.samples.len()-1)<g.to {return false;}
        self.histogram.measure(r,g,axis);
        if self.histogram.original_window.is_some() {self.fit_histogram(true);}
        true
    }

    pub fn set_mask(&mut self, x: usize, y: f64) -> bool {
        let Some(r) = self.record.clone() else { return false; };
        if r.data.samples.len()>crate::capture::ANALYSIS_POINTS {
            self.message=Some("Use Freeze latest for a mask matching incoming RAW pages".into());
            return false;
        }
        let Some(rule) = crate::raw_test::Rule::mask(r,x,y) else { return false; };
        self.message=None;
        self.test.configure(rule);
        self.drawing_zone = false;
        self.hit = None;
        true
    }

    pub fn set_zone(&mut self, zone: crate::raw_test::Zone) -> bool {
        let Some(base) = self.record.clone() else { return false; };
        if zone.from < base.time(0) || zone.to > base.time(base.data.samples.len()-1) { return false; }
        self.test.configure(crate::raw_test::Rule::Exclude { base, zone });
        self.drawing_zone = false;
        self.hit = None;
        true
    }

    pub fn failure(&mut self, age: usize) -> bool {
        let Some(index) = age.checked_add(1).and_then(|n| self.test.failures.len().checked_sub(n)) else { return false; };
        let (record,time) = &self.test.failures[index];
        self.delta=None;
        self.test.viewing = Some(index);
        self.source = Some(record.channel);
        self.record = Some(record.clone());
        let n = record.data.samples.len();
        self.window = Window::full(n);
        self.window.zoom(n,8.);
        self.window.pan(n, (*time-record.data.x_origin)/record.data.x_increment/(n-1) as f64);
        self.hit = Some(*time);
        self.histogram=Default::default();
        self.refresh_search();
        if self.tool==Tool::Histogram { self.histogram_view(); }
        true
    }

    pub fn reference(&mut self, slot: usize, action: &str) -> bool {
        if slot>=self.refs.slots.len() {return false;}
        if action=="store" {
            let Some(r)=self.record.as_ref() else {return false;};
            // Multiple slots can share the same frozen allocation.
            let mut unique=Vec::new();
            for record in self.refs.slots.iter().enumerate().filter(|(i,_)|*i!=slot)
                .filter_map(|(_,r)|r.as_ref()).chain(std::iter::once(r)) {
                if !unique.iter().any(|p|Arc::ptr_eq(p,&record.data)) { unique.push(record.data.clone()); }
            }
            if unique.iter().map(|p|p.samples.len()*std::mem::size_of::<f32>()).sum::<usize>()>64<<20 {
                self.message=Some("Reference memory is full. Clear a stored slot.".into());
                return false;
            }
        }
        let entry=&mut self.refs.slots[slot];
        match action {
            "store" => {
                let Some(r) = self.record.clone() else { return false; };
                *entry = Some(r);
                self.refs.appearance[slot]=Default::default();
                self.refs.visible = true;
            }
            "recall" => {
                let Some(record)=entry.clone() else { return false; };
                if self.test.rule.as_ref().is_some_and(|r|r.base().channel!=record.channel) { self.test=Default::default(); }
                self.window=Window::full(record.data.samples.len());
                self.source=Some(record.channel);
                self.record=Some(record);
                self.histogram=Default::default();
                self.hit=None;
                self.download=None;
                self.drawing_zone=false;
            }
            "clear" => { *entry = None; self.refs.visible = false; }
            "show" if entry.is_some() => self.refs.visible = true,
            "hide" => self.refs.visible = false,
            "select" => {}
            _ => return false,
        }
        self.delta=None;
        self.message=None;
        self.refs.selected = slot;
        if action=="recall" {
            self.refresh_search();
            if self.tool==Tool::Histogram {self.histogram_view();}
        }
        true
    }
}

impl Instrument {
    pub fn raw_test_running(&mut self, running: bool) -> bool {
        if running {
            let session = self.capture.as_ref().and_then(crate::capture::Capture::session_started);
            if !self.raw.test.start(session) { return false; }
            let ch = self.raw.test.rule.as_ref().unwrap().base().channel;
            self.raw.test.observe(self.snapshot.as_ref().and_then(|s| s.acquired_frames()[ch.index()].as_deref()),session);
        } else { self.raw.test.running = false; }
        self.dirty = true;
        true
    }
}
