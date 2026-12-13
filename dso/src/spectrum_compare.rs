use super::Spectrum;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompareMode { #[default] Live, Average, MaxHold }

impl CompareMode {
    pub fn name(self) -> &'static str {
        match self { Self::Live => "live", Self::Average => "average", Self::MaxHold => "max_hold" }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Live => "Live", Self::Average => "Power average", Self::MaxHold => "Max hold" }
    }
    pub fn parse(name: &str) -> Option<Self> {
        match name { "live" => Some(Self::Live), "average" => Some(Self::Average), "max_hold" => Some(Self::MaxHold), _ => None }
    }
    pub fn next(self) -> Self {
        match self { Self::Live => Self::Average, Self::Average => Self::MaxHold, Self::MaxHold => Self::Live }
    }
}

pub struct Comparison {
    pub epoch: u64,
    pub generation: u64,
    pub result_id: u64,
    pub mode: CompareMode,
    pub count: u64,
    pub bins_dbv: Vec<f32>,
    pub peak: Option<(f64,f64)>,
}

#[derive(Default)]
pub(super) struct Accumulator {
    key: Option<(u64,u64)>,
    last_id: Option<u64>,
    count: u64,
    power_sum: Vec<f64>,
    maxima: Vec<f32>,
}

impl Accumulator {
    pub fn observe(&mut self, s: &Spectrum, mode: CompareMode, epoch: u64,
        cleared: Option<(u64,u64)>) -> Option<Comparison> {
        if !s.source.timed() || mode == CompareMode::Live { return None; }
        let key = (s.generation,epoch);
        if self.key != Some(key) {
            self.key = Some(key);
            self.last_id = None;
            self.count = 0;
            self.power_sum.clear();
            self.maxima.clear();
        }
        if cleared.is_some_and(|(g,hw)| g == s.generation && s.hardware_frames <= hw) { return None; }
        if self.last_id != Some(s.result_id) {
            self.power_sum.resize(s.bins_dbv.len(),0.0);
            self.maxima.resize(s.bins_dbv.len(),f32::NEG_INFINITY);
            for ((sum, hold), &dbv) in self.power_sum.iter_mut().zip(&mut self.maxima).zip(&s.bins_dbv) {
                // dBV is 20 log10(Vrms). Dividing by ten converts to log power;
                // a silent bin contributes zero while still counting the sweep.
                *sum += 10_f64.powf(f64::from(dbv)/10.0);
                *hold = hold.max(dbv);
            }
            self.last_id = Some(s.result_id);
            self.count += 1;
        }
        let bins_dbv = match mode {
            CompareMode::Average => self.power_sum.iter().map(|p| (10.0*(p/self.count as f64).log10()) as f32).collect(),
            CompareMode::MaxHold => self.maxima.clone(),
            CompareMode::Live => unreachable!(),
        };
        let peak = bins_dbv.iter().enumerate().filter(|(_,v)| v.is_finite())
            .max_by(|(_,a),(_,b)| a.total_cmp(b)).map(|(i,&dbv)| (i as f64*s.bin_hz,f64::from(dbv)));
        Some(Comparison { epoch, generation: s.generation, result_id:s.result_id, mode, count:self.count, bins_dbv, peak })
    }
}
