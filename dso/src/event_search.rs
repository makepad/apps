//! Search calibrated samples without retaining one allocation per transition.
use crate::raw_record::{Inspector, Record, Tool};

// The event table shows three rows. This many hits fit an integral number of table pages.
const BLOCK: usize = 192;
pub(crate) const TABLE_ROWS: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Rising,
    Falling,
    Either,
    HighShort,
    HighLong,
    LowShort,
    LowLong,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Rising,
        Self::Falling,
        Self::Either,
        Self::HighShort,
        Self::HighLong,
        Self::LowShort,
        Self::LowLong,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Rising => "rising",
            Self::Falling => "falling",
            Self::Either => "either",
            Self::HighShort => "high_short",
            Self::HighLong => "high_long",
            Self::LowShort => "low_short",
            Self::LowLong => "low_long",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Rising => "Rising edge",
            Self::Falling => "Falling edge",
            Self::Either => "Either edge",
            Self::HighShort => "High pulse <",
            Self::HighLong => "High pulse >",
            Self::LowShort => "Low pulse <",
            Self::LowLong => "Low pulse >",
        }
    }
    pub fn pulse(self) -> bool {
        matches!(self, Self::HighShort | Self::HighLong | Self::LowShort | Self::LowLong)
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Criteria {
    pub kind: Kind,
    pub threshold: f64,
    pub width: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hit {
    pub time: f64,
    pub width: Option<f64>,
}

#[derive(Default)]
pub(crate) struct Search {
    pub criteria: Criteria,
    pub total: usize,
    pub selected: usize,
    pub table: bool,
    pub editing: bool,
    pub overview: [u64; 4],
    valid: bool,
    anchors: Vec<u32>,
    block: usize,
    cached: Vec<Hit>,
}

impl Criteria {
    // A crossing requires a strictly opposite side on each end. A plateau exactly
    // on the threshold is timestamped at first contact, and touching then retreating
    // is ignored. A nonfinite sample also cancels any unfinished pulse.
    pub(super) fn visit(self, r: &Record, start: usize, mut emit: impl FnMut(usize, Hit) -> bool) {
        let v = &r.data.samples;
        let mut side: Option<(usize, bool)> = None;
        let mut open = None;
        let dt = r.data.x_increment;
        for (i, &sample) in v.iter().enumerate().skip(start) {
            let value = f64::from(sample);
            if !value.is_finite() {
                side = None;
                open = None;
                continue;
            }
            if value == self.threshold {
                continue;
            }
            let high = value > self.threshold;
            let previous = side.replace((i, high));
            let Some((j, prior_high)) = previous else {
                continue;
            };
            if high == prior_high {
                continue;
            }
            let pos = if i == j + 1 {
                let prev = f64::from(v[j]);
                j as f64 + (self.threshold - prev) / (value - prev)
            } else {
                (j + 1) as f64
            };
            let (anchor, leading, width) = if self.kind.pulse() {
                let positive = matches!(self.kind, Kind::HighShort | Kind::HighLong);
                if high == positive {
                    open = Some((j, pos));
                    continue;
                }
                let Some((anchor, opening)) = open.take() else {
                    continue;
                };
                let width = (pos - opening) * dt;
                let shorter = matches!(self.kind, Kind::HighShort | Kind::LowShort);
                if (shorter && width >= self.width) || (!shorter && width <= self.width) {
                    continue;
                }
                (anchor, opening, Some(width))
            } else {
                if (self.kind == Kind::Rising && !high) || (self.kind == Kind::Falling && high) {
                    continue;
                }
                (j, pos, None)
            };
            if !emit(anchor, Hit { time: r.data.x_origin + leading * dt, width }) {
                break;
            }
        }
    }
}

impl Search {
    pub fn invalidate(&mut self) {
        self.overview = [0; 4];
        self.total = 0;
        self.selected = 0;
        self.valid = false;
        self.anchors.clear();
        self.cached.clear();
    }

    fn build(&mut self, r: &Record) {
        self.invalidate();
        if self.criteria.width <= 0. {
            self.criteria.width = r.data.x_increment * ((r.data.samples.len() - 1) as f64 / 16.).max(1.);
        }
        self.block = 0;
        self.criteria.visit(r, 0, |anchor, hit| {
            if self.total % BLOCK == 0 {
                self.anchors.push(anchor as u32);
            }
            if self.total < BLOCK {
                self.cached.push(hit);
            }
            let pos = (hit.time - r.data.x_origin) / r.data.x_increment;
            let column = (pos * 256. / r.data.samples.len() as f64).clamp(0., 255.) as usize;
            self.overview[column / 64] |= 1u64 << (column % 64);
            self.total += 1;
            true
        });
        self.valid = true;
    }

    pub fn get(&self, index: usize) -> Option<Hit> {
        if index / BLOCK != self.block {
            return None;
        }
        self.cached.get(index % BLOCK).copied()
    }

    fn select(&mut self, r: &Record, index: usize) -> Option<Hit> {
        if index >= self.total {
            return None;
        }
        let block = index / BLOCK;
        if block != self.block {
            self.block = block;
            self.cached.clear();
            self.criteria.visit(r, self.anchors[block] as usize, |_, hit| {
                self.cached.push(hit);
                self.cached.len() < BLOCK
            });
        }
        self.selected = index;
        self.get(index)
    }

    pub fn rows(&self) -> [Option<(usize, Hit)>; TABLE_ROWS] {
        let first = self.selected / TABLE_ROWS * TABLE_ROWS;
        std::array::from_fn(|i| self.get(first + i).map(|h| (first + i, h)))
    }
}

impl Inspector {
    pub fn refresh_search(&mut self) {
        self.search.invalidate();
        if self.tool == Tool::Search {
            self.open_search();
        }
    }

    pub fn open_search(&mut self) {
        if !self.search.valid {
            if let Some(r) = &self.record {
                self.search.build(r);
            }
        }
    }

    pub fn configure_search(&mut self, criteria: Criteria) -> bool {
        if self.record.is_none()
            || !criteria.threshold.is_finite()
            || !criteria.width.is_finite()
            || criteria.width <= 0.
        {
            return false;
        }
        self.search.criteria = criteria;
        self.search.invalidate();
        self.switch_tool(Tool::Search);
        self.select_event(0);
        true
    }

    pub fn select_event(&mut self, index: usize) -> bool {
        let Some(r) = &self.record else {
            return false;
        };
        let Some(hit) = self.search.select(r, index) else {
            return false;
        };
        self.message = None;
        let n = r.data.samples.len();
        if self.window.span() == n - 1 {
            self.window.zoom(n, 8.);
        }
        self.window.pan(n, (hit.time - r.data.x_origin) / r.data.x_increment / (n - 1) as f64);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capture::PhaseSamples, plot::test_waveform};
    use std::sync::Arc;

    fn record(values: Vec<f32>) -> Record {
        let mut frame = test_waveform(204);
        frame.phase_raw =
            Some(Arc::new(PhaseSamples { samples: values, x_increment: 0.25, x_origin: -143. }));
        Record::capture(&frame).unwrap()
    }

    #[test]
    fn finds_interpolated_crossings_and_only_complete_pulses() {
        let r = record(vec![2., -2., 0., 0., 2., -2., 0., -2., f32::NAN, 2., -2., 2.]);
        let mut s = Search::default();
        s.criteria = Criteria { kind: Kind::Either, threshold: 0., width: 1. };
        s.build(&r);
        assert_eq!(s.total, 5);
        assert_eq!(
            s.cached.iter().map(|h| h.time).collect::<Vec<_>>(),
            [0.5, 2., 4.5, 9.5, 10.5].map(|i| -143. + 0.25 * i)
        );
        s.criteria.kind = Kind::HighShort;
        s.build(&r);
        assert_eq!(s.total, 1);
        assert_eq!(s.cached[0].width, Some(0.625));
        s.criteria.width = 0.625;
        s.build(&r);
        assert_eq!(s.total, 0);
        s.criteria.kind = Kind::HighLong;
        s.build(&r);
        assert_eq!(s.total, 0);
        s.criteria.kind = Kind::LowShort;
        s.build(&r);
        assert_eq!(s.total, 2);
        assert_eq!(s.cached[0].time, -143. + 0.125);
        assert_eq!(s.cached[1].width, Some(0.25));
    }

    #[test]
    fn sparse_index_navigates_every_dense_event_across_pages() {
        let r = record((0..100_003).map(|i| if i % 2 == 0 { -1. } else { 3. }).collect());
        let mut s = Search::default();
        s.criteria = Criteria { kind: Kind::HighShort, threshold: 1., width: 0.5 };
        s.build(&r);
        assert_eq!(s.total, 50_001);
        for i in [49_999, 50_000, BLOCK, BLOCK - 1, 0, 33_333] {
            let hit = s.select(&r, i).unwrap();
            assert_eq!(hit.time, -143. + (2. * i as f64 + 0.5) * 0.25);
            assert_eq!(hit.width, Some(0.25));
            assert!(s.rows().iter().flatten().any(|(index, _)| *index == i));
        }
        assert!(s.select(&r, s.total).is_none());
        assert_eq!(s.anchors.len(), s.total.div_ceil(BLOCK));
        assert!(s.cached.len() <= BLOCK);
    }
}
