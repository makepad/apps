//! Software post-capture tests on the calibrated RAW pages the UI observes.
use super::raw_record::Record;
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone, Copy)]
pub(crate) struct Zone {
    pub from: f64, pub to: f64, pub low: f64, pub high: f64,
}

impl Zone {
    pub fn new(a: f64, b: f64, c: f64, d: f64) -> Option<Self> {
        ([a,b,c,d].iter().all(|v| v.is_finite()) && a != b && c != d)
            .then_some(Self { from: a.min(b), to: a.max(b), low: c.min(d), high: c.max(d) })
    }

    fn evaluate(self, record: &Record) -> Verdict {
        let raw = &record.data;
        if self.from < raw.x_origin || self.to > record.time(raw.samples.len()-1) { return Verdict::Unavailable; }
        let at = |t: f64| ((t-raw.x_origin)/raw.x_increment).clamp(0.,(raw.samples.len()-1) as f64);
        // Clip each chronological segment to the test's time range. A fast edge
        // can cross the forbidden band even when neither sampled endpoint is inside.
        let first = at(self.from);
        let last = at(self.to);
        for i in first.floor() as usize..(last.ceil() as usize).min(raw.samples.len()-1) {
            let start = first.max(i as f64);
            let end = last.min(i as f64+1.);
            let a = f64::from(raw.samples[i]);
            let dv = f64::from(raw.samples[i+1])-a;
            let v = a + (start-i as f64)*dv;
            let w = a + (end-i as f64)*dv;
            if v.max(w) < self.low || v.min(w) > self.high { continue; }
            let hit = if (self.low..=self.high).contains(&v) { start }
                else { i as f64 + (v.clamp(self.low,self.high)-a)/dv };
            return Verdict::Fail(raw.x_origin + hit*raw.x_increment);
        }
        Verdict::Pass
    }
}

#[derive(Clone)]
pub(crate) enum Rule {
    Mask { base: Record, x: usize, y: f64, lower: Arc<[f32]>, upper: Arc<[f32]> },
    Exclude { base: Record, zone: Zone },
}

impl Rule {
    pub fn mask(base: Record, x: usize, y: f64) -> Option<Self> {
        if x > 32 || !y.is_finite() || y < 0. || y > f64::from(f32::MAX)/2. { return None; }
        let data = &base.data.samples;
        let mut lower = Vec::with_capacity(data.len());
        let mut upper = Vec::with_capacity(data.len());
        for i in 0..data.len() {
            let slice = &data[i.saturating_sub(x)..=(i+x).min(data.len()-1)];
            let min = slice.iter().copied().fold(f32::INFINITY, f32::min);
            let max = slice.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            lower.push(min-y as f32);
            upper.push(max+y as f32);
        }
        Some(Self::Mask { base, x, y, lower:lower.into(), upper:upper.into() })
    }

    pub fn base(&self) -> &Record {
        match self { Self::Mask { base, .. } | Self::Exclude { base, .. } => base }
    }

    fn evaluate(&self, record: &Record) -> Verdict {
        if self.base().channel != record.channel { return Verdict::Unavailable; }
        match self {
            Self::Exclude { zone, .. } => zone.evaluate(record),
            Self::Mask { base, lower, upper, .. } => {
                let raw = &record.data;
                if raw.x_increment != base.data.x_increment || raw.x_origin != base.data.x_origin ||
                    raw.samples.len() != lower.len() { return Verdict::Unavailable; }
                for (i,&v) in raw.samples.iter().enumerate() {
                    if v < lower[i] || v > upper[i] { return Verdict::Fail(record.time(i)); }
                }
                Verdict::Pass
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Verdict { Unavailable, Pass, Fail(f64) }

#[derive(Default)]
pub(crate) struct TestRun {
    pub rule: Option<Rule>,
    pub running: bool,
    pub passed: u64,
    pub failed: u64,
    pub skipped: u64,
    pub failures: VecDeque<(Record, f64)>,
    pub last_id: Option<u64>,
    pub viewing: Option<usize>,
    session: Option<crate::host::Instant>,
}

impl TestRun {
    pub fn configure(&mut self, rule: Rule) {
        *self = Self { rule: Some(rule), ..Self::default() };
    }

    pub fn reset_counts(&mut self) {
        self.passed = 0;
        self.failed = 0;
        self.skipped = 0;
        self.failures.clear();
        self.viewing = None;
    }

    pub fn observe(&mut self, frame: Option<&crate::capture::Frame>, session: Option<crate::host::Instant>) -> bool {
        if !self.running { return false; }
        if session != self.session {
            self.running = false;
            return true;
        }
        let Some(frame) = frame else { return false; };
        let id = frame.hardware_frames;
        if self.last_id == Some(id) { return false; }
        if self.last_id.is_some_and(|prev| id < prev) { self.running = false; return true; }
        self.last_id = Some(id);
        let mut record = Record::capture(frame);
        if let Some(r)=&mut record { r.session=session; }
        match record.as_ref().zip(self.rule.as_ref()).map_or(Verdict::Unavailable, |(r,rule)| rule.evaluate(r)) {
            Verdict::Unavailable => self.skipped += 1,
            Verdict::Pass => self.passed += 1,
            Verdict::Fail(t) => {
                self.failed += 1;
                if self.failures.len() == 16 {
                    self.failures.pop_front();
                    self.viewing = self.viewing.and_then(|i| i.checked_sub(1));
                }
                self.failures.push_back((record.unwrap(),t));
            }
        }
        true
    }

    pub fn start(&mut self, session: Option<crate::host::Instant>) -> bool {
        if self.rule.is_none() { return false; }
        if self.session != session { self.last_id = None; }
        self.session = session;
        self.running = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capture::PhaseSamples, plot::test_waveform};
    fn waveform(id:u64, samples:&[f32]) -> crate::capture::Frame {
        let mut f=test_waveform(id);
        f.phase_raw=Some(Arc::new(PhaseSamples{samples:samples.to_vec(),x_origin:-1.,x_increment:0.25})); f
    }
    #[test]
    fn exclusion_catches_an_edge_between_samples_and_checks_coverage() {
        let record=Record::capture(&waveform(8,&[-1.,1.,2.])).unwrap();
        let zone=Zone::new(-0.96,-0.78,-0.25,0.25).unwrap();
        assert_eq!(zone.evaluate(&record),Verdict::Fail(-0.90625));
        assert_eq!(Zone::new(-0.90,-0.86,0.9,1.2).unwrap().evaluate(&record),Verdict::Pass);
        assert_eq!(Zone::new(-1.01,-0.5,0.,1.).unwrap().evaluate(&record),Verdict::Unavailable);
    }
    #[test]
    fn mask_tolerances_unique_observations_and_bounded_failure_history() {
        let f=waveform(40,&[0.,0.,1.,0.,0.]);
        let mut run=TestRun::default();
        run.configure(Rule::mask(Record::capture(&f).unwrap(),1,0.125).unwrap()); run.start(None);
        let shifted=waveform(41,&[0.,1.125,0.,0.,0.]);
        assert!(run.observe(Some(&shifted),None));
        assert!(!run.observe(Some(&shifted),None)); assert_eq!(run.passed,1);
        for id in 42..60 { run.observe(Some(&waveform(id,&[0.,0.,0.,0.,-0.25])),None); }
        assert_eq!((run.failed,run.failures.len(),run.failures.front().unwrap().0.id),(18,16,44));
        assert_eq!(run.failures[0].1,0.);
        let mut wrong=waveform(60,&[0.,0.,0.,0.]); run.observe(Some(&wrong),None);
        wrong.hardware_frames=61; wrong.phase_raw=None; run.observe(Some(&wrong),None); assert_eq!(run.skipped,2);
        run.reset_counts(); assert!(run.rule.is_some()); assert!(!run.observe(Some(&wrong),None));
        run.observe(Some(&f),None); assert!(!run.running);
    }
}
