//! Where a slide is shown. The screen on this computer is one place; a small projector in a robot's
//! head would be another, behind the same few calls.
use super::{ProjectorSlide, SlideKind};
use std::sync::Arc;

/// What a place can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SinkCapabilities {
    pub name: &'static str,
    /// By [`SlideKind`]: whether it takes such a slide at all.
    pub shows: [bool; SlideKind::ALL.len()],
    /// Its picture in pixels; `None` where that follows a window.
    pub pixels: Option<(u32, u32)>,
}

impl SinkCapabilities {
    pub fn takes(&self, kind: SlideKind) -> bool {
        self.shows[kind as usize]
    }
}

/// A place for slides. It is given only slides that were built without a fault, and only of the
/// kinds that it takes.
pub trait ProjectorSink {
    fn present(&mut self, slide: &Arc<ProjectorSlide>);
    /// Shows nothing any more.
    fn clear(&mut self);
    fn capabilities(&self) -> SinkCapabilities;
}

/// The projector screen of this app, in its main window and in one of its own: both draw what is
/// presented here, and neither keeps a copy.
#[derive(Default)]
pub struct DesktopWindowSink {
    shown: Option<Arc<ProjectorSlide>>,
}

impl DesktopWindowSink {
    pub fn shown(&self) -> Option<&Arc<ProjectorSlide>> {
        self.shown.as_ref()
    }
}

impl ProjectorSink for DesktopWindowSink {
    fn present(&mut self, slide: &Arc<ProjectorSlide>) {
        self.shown = Some(slide.clone());
    }

    fn clear(&mut self) {
        self.shown = None;
    }

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities { name: "desktop", shows: [true; SlideKind::ALL.len()], pixels: None }
    }
}

/// No projector there.
pub struct NullSink;

impl ProjectorSink for NullSink {
    fn present(&mut self, _slide: &Arc<ProjectorSlide>) {}

    fn clear(&mut self) {}

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities { name: "none", shows: [false; SlideKind::ALL.len()], pixels: Some((0, 0)) }
    }
}

/// Stands for a projector that shows pictures only, and writes down what it was told.
#[cfg(test)]
#[derive(Clone, Default)]
pub struct RecordingSink {
    pub told: std::rc::Rc<std::cell::RefCell<Vec<Option<u64>>>>,
}

#[cfg(test)]
impl ProjectorSink for RecordingSink {
    fn present(&mut self, slide: &Arc<ProjectorSlide>) {
        self.told.borrow_mut().push(Some(slide.id));
    }

    fn clear(&mut self) {
        self.told.borrow_mut().push(None);
    }

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities { name: "recording", shows: [true, true, false, false], pixels: Some((854, 480)) }
    }
}
