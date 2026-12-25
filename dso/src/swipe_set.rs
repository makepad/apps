//! The views a horizontal swipe visits in a channel's pane, in the order the user gave them.
use super::*;

/// One to ten different views in swipe order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SwipeSet {
    // Views after `len` repeat the first, so equal sets compare equal.
    views: [Preset; Preset::ALL.len()],
    len: usize,
}

impl Default for SwipeSet {
    /// The view the scope starts in, then its phosphor, spectra and meter.
    fn default() -> Self {
        Self::new(&[Preset::Wave(RenderMode::Surface), Preset::Wave(RenderMode::Phosphor), Preset::Wave(RenderMode::Spectrum),
            Preset::Wave(RenderMode::SpectrumScroll), Preset::Wave(RenderMode::Multimeter)]).unwrap()
    }
}

impl SwipeSet {
    /// None for an empty list or one that repeats a view.
    pub fn new(list: &[Preset]) -> Option<Self> {
        let first = *list.first()?;
        if list.iter().enumerate().any(|(i, view)| list[..i].contains(view)) { return None; }
        let mut views = [first; Preset::ALL.len()];
        views[..list.len()].copy_from_slice(list);
        Some(Self { views, len: list.len() })
    }

    pub fn views(&self) -> &[Preset] { &self.views[..self.len] }

    pub fn position(&self, view: Preset) -> Option<usize> { self.views().iter().position(|v| *v == view) }

    /// Adds the view at the end, or takes it out. The last view stays.
    pub fn toggle(&mut self, view: Preset) -> bool {
        let mut list = self.views().to_vec();
        match self.position(view) {
            Some(_) if list.len() == 1 => return false,
            Some(at) => _ = list.remove(at),
            None => list.push(view),
        }
        *self = Self::new(&list).unwrap();
        true
    }

    /// Moves the view one place earlier or later; whether it could.
    pub fn shift(&mut self, view: Preset, later: bool) -> bool {
        let Some(at) = self.position(view) else { return false; };
        let to = if later { Some(at + 1).filter(|&i| i < self.len) } else { at.checked_sub(1) };
        let Some(to) = to else { return false; };
        let mut list = self.views().to_vec();
        list.swap(at, to);
        *self = Self::new(&list).unwrap();
        true
    }

    /// The view a swipe brings in, around the set. A view outside the set leads into it.
    pub fn neighbor(&self, view: Preset, next: bool) -> Preset {
        let at = match (self.position(view), next) {
            (Some(at), true) => (at + 1) % self.len,
            (Some(at), false) => (at + self.len - 1) % self.len,
            (None, true) => 0,
            (None, false) => self.len - 1,
        };
        self.views[at]
    }

    pub fn parse(line: &str) -> Option<Self> {
        let list: Option<Vec<_>> = line.split_whitespace().map(Preset::from_name).collect();
        Self::new(&list?)
    }
}

impl Display for SwipeSet {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (i, view) in self.views().iter().enumerate() {
            if i > 0 { f.write_str(" ")?; }
            f.write_str(view.name())?;
        }
        Ok(())
    }
}

/// One line for each channel, as the preference file holds them. A line that names no set
/// leaves its channel the usual one.
pub(crate) fn parse_all(text: &str) -> [SwipeSet; 4] {
    let mut lines = text.lines();
    std::array::from_fn(|_| lines.next().and_then(SwipeSet::parse).unwrap_or_default())
}

pub(crate) fn print_all(sets: &[SwipeSet; 4]) -> String {
    sets.each_ref().map(SwipeSet::to_string).join("\n")
}

impl Instrument {
    /// The view beside the channel's own, as a swipe shows it.
    pub(super) fn swipe_neighbor(&self, ch: Channel, next: bool) -> Preset {
        self.swipe_sets[ch.index()].neighbor(self.preset(ch), next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TRACE: Preset = Preset::Wave(RenderMode::Trace);
    const FFT: Preset = Preset::Wave(RenderMode::Spectrum);
    const XY: Preset = Preset::Wave(RenderMode::Phase);

    #[test]
    fn a_set_adds_removes_and_reorders_but_never_empties() {
        let mut set = SwipeSet::new(&[TRACE]).unwrap();
        assert!(!set.toggle(TRACE), "the last view stays");
        assert!(set.toggle(FFT) && set.toggle(Preset::Meter));
        assert_eq!(set.views(), [TRACE, FFT, Preset::Meter]);
        assert!(!set.shift(TRACE, false) && !set.shift(Preset::Meter, true) && !set.shift(XY, true));
        assert!(set.shift(Preset::Meter, false) && set.shift(TRACE, true));
        assert_eq!(set.views(), [Preset::Meter, TRACE, FFT]);
        assert!(set.toggle(TRACE));
        assert_eq!(set, SwipeSet::new(&[Preset::Meter, FFT]).unwrap());
        for view in Preset::ALL { if set.position(view).is_none() { assert!(set.toggle(view)); } }
        assert_eq!(set.views().len(), Preset::ALL.len());
        assert!(SwipeSet::new(&[]).is_none() && SwipeSet::new(&[FFT, FFT]).is_none());
    }

    #[test]
    fn swipes_go_around_the_set_and_enter_it_from_outside() {
        let set = SwipeSet::new(&[FFT, TRACE, Preset::Meter]).unwrap();
        assert_eq!([FFT, TRACE, Preset::Meter].map(|v| set.neighbor(v, true)), [TRACE, Preset::Meter, FFT]);
        assert_eq!([FFT, TRACE, Preset::Meter].map(|v| set.neighbor(v, false)), [Preset::Meter, FFT, TRACE]);
        assert_eq!((set.neighbor(XY, true), set.neighbor(XY, false)), (FFT, Preset::Meter));
        let alone = SwipeSet::new(&[XY]).unwrap();
        assert_eq!((alone.neighbor(XY, true), alone.neighbor(XY, false)), (XY, XY));
    }

    #[test]
    fn saved_sets_read_back_and_a_damaged_line_keeps_the_others() {
        let mut sets = [SwipeSet::default(); 4];
        sets[1] = SwipeSet::new(&[Preset::Meter, XY]).unwrap();
        sets[3] = SwipeSet::new(&Preset::ALL).unwrap();
        assert_eq!(parse_all(&print_all(&sets)), sets);
        assert_eq!(print_all(&sets).lines().nth(1), Some("meter xy"));
        let read = parse_all("trace trace\nmeter xy\nnothing");
        assert_eq!(read, [SwipeSet::default(), sets[1], SwipeSet::default(), SwipeSet::default()]);
    }
}
