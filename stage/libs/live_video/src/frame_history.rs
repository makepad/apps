//! A short history of decoded frames as immutable GPU endpoints, for a
//! consumer that samples two pictures at once (a frame tween).
//!
//! At most [`FRAME_HISTORY_SLOTS`] slots are admitted. A frame installed
//! here is shared as a [`FrameLease`]: its texture is never written again
//! while any lease besides the history's own exists, and its slot is reused
//! only once the history holds the last one. A consumer MUST keep the lease
//! for as long as it keeps or samples the texture; a bare clone of the
//! texture protects nothing. When every slot is leased, an upload is
//! refused [`FrameRefusal::Retained`]; the history never grows.
//!
//! A result is taken only for exactly the [`ReadTag`] the history wants;
//! any other is refused whole, with its payload. The history keeps no
//! clock, runs no inference and decodes nothing: it answers which frames
//! bracket a time it is given. It does not carry a source's frames through
//! image effects; an effect's output is not a source frame.
//!
//! Memory. The BGRA pixels a frame arrives in belong to its source, from
//! the ring the source's lease already paid for, and they go back to that
//! ring with their exact origin ([`FrameRecycle`]). A texture uploads from
//! the pixels it holds, so a frame keeps them while it is resident: a
//! caller holding leases returns the unleased ones with
//! [`FrameHistory::recycle_oldest`] before it expects more from the worker,
//! or the ring runs dry. The GPU copy of each slot is charged separately,
//! as a [`VideoFrameLease`] on the same hard budget; a slot whose pixels
//! went back keeps its texture and its charge as a spare for the next
//! upload. A frame whose tag is no longer wanted stays until nothing leases
//! it, and its charges go only with its last lease, even after the history
//! itself is gone.
//!
//! Everything here is the drawing thread's: leases are `Rc`, and every
//! texture operation takes that thread's `Cx`.

use crate::source::{VideoSource};
use makepad_stage_asset_stream::{VideoBudget, VideoFrameLease, MAX_VIDEO_LONG_SIDE, MAX_VIDEO_SHORT_SIDE};
use makepad_stage_asset_stream::identity::ReadTag;
use makepad_widgets::{Cx, Texture, TextureFormat, TextureUpdated};
use std::rc::Rc;
use std::sync::Arc;

/// Frames a history holds at most, leased or not.
pub const FRAME_HISTORY_SLOTS: usize = 3;

/// Which frame: the read it answers and its place in that read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameKey {
    pub tag: ReadTag,
    /// Strictly increasing within `tag`, in decode order. It says nothing
    /// of the PTS, which falls while playback runs backwards.
    pub frame_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    pub key: FrameKey,
    /// Presentation time, in 100 ns.
    pub pts_100ns: i64,
    pub width: u32,
    pub height: u32,
}

/// Where the pixels came from on the decode worker: the unit's continuity
/// and the file's sequence, as the worker's `Recycle` names them. Not the
/// frame's identity (that is its [`FrameKey`]); the source keeps its lease
/// alive while the pixels are away from its ring.
#[derive(Clone)]
pub struct FrameOrigin {
    pub continuity: u64,
    pub sequence: u64,
    pub source: Arc<VideoSource>,
}

/// A decoded frame offered to the history.
pub struct FrameUpload {
    pub info: FrameInfo,
    pub origin: FrameOrigin,
    pub pixels: Vec<u32>,
}

/// Pixels going back to the ring they came from, and to no other.
pub struct FrameRecycle {
    pub origin: FrameOrigin,
    pub pixels: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameRefusal {
    /// It answers a read the history no longer wants.
    StaleTag,
    /// It is not newer than the last frame installed for the tag.
    StaleFrame,
    /// A side is zero or larger than a source may be.
    InvalidSize,
    /// The pixel count is not width x height.
    InvalidPixels,
    /// Its source was leased from another budget.
    ForeignBudget,
    /// Every slot holds a frame something still leases.
    Retained,
    /// The budget has no room for the frame's GPU copy.
    MemoryBudget,
}

/// A frame the history did not take, whole, for the caller to return.
pub struct RejectedFrame {
    pub reason: FrameRefusal,
    pub frame: FrameUpload,
}

pub struct InstalledFrame {
    pub lease: FrameLease,
    /// The pixels of the frame this one replaced, for their ring.
    pub recycled: Option<FrameRecycle>,
}

/// One installed frame. Never changed while shared.
struct FrameData {
    info: FrameInfo,
    origin: FrameOrigin,
    texture: Texture,
    memory: VideoFrameLease,
}

/// A frame held for sampling. While any lease lives, the texture shows
/// this frame, and the frame's source and GPU charge stay.
#[derive(Clone)]
pub struct FrameLease(Rc<FrameData>);

impl FrameLease {
    pub fn info(&self) -> FrameInfo {
        self.0.info
    }

    pub fn texture(&self) -> &Texture {
        &self.0.texture
    }
}

/// The frames on either side of a time, in presentation order: `a` is not
/// later than `b` whichever way playback runs, and they are one frame when
/// the time is exactly its own. `fraction` is how far the time is from `a`
/// towards `b`.
#[derive(Clone)]
pub struct FramePair {
    pub a: FrameLease,
    pub b: FrameLease,
    pub fraction: f32,
}

enum Slot {
    Empty,
    /// A texture whose pixels went back to their ring, kept with its GPU
    /// charge for the next upload.
    Spare { texture: Texture, width: u32, height: u32, memory: VideoFrameLease },
    Frame(Rc<FrameData>),
}

/// What a slot chosen for an upload gives it.
enum Reuse {
    New(VideoFrameLease),
    Spare { texture: Texture, width: u32, height: u32, memory: VideoFrameLease },
    Frame(FrameData),
}

impl Reuse {
    /// Put back what an upload that did not happen took from the slot.
    fn into_slot(self) -> Slot {
        match self {
            Self::New(_) => Slot::Empty,
            Self::Spare { texture, width, height, memory } => Slot::Spare { texture, width, height, memory },
            Self::Frame(data) => Slot::Frame(Rc::new(data)),
        }
    }
}

pub struct FrameHistory {
    budget: Arc<VideoBudget>,
    desired: ReadTag,
    /// The last frame installed for `desired`.
    last_frame_id: Option<u64>,
    slots: [Slot; FRAME_HISTORY_SLOTS],
}

impl FrameHistory {
    /// An empty history; GPU memory is charged as frames arrive.
    pub fn new(budget: Arc<VideoBudget>, desired: ReadTag) -> Self {
        Self { budget, desired, last_frame_id: None, slots: std::array::from_fn(|_| Slot::Empty) }
    }

    pub fn desired_tag(&self) -> ReadTag {
        self.desired
    }

    /// Want another read. Frames of the old one stay until nothing leases
    /// them and a slot is needed; they are never answered for the new one.
    pub fn set_desired_tag(&mut self, desired: ReadTag) {
        if self.desired != desired {
            self.desired = desired;
            self.last_frame_id = None;
        }
    }

    /// Install `frame` in a free, spare or unleased slot. What the slot
    /// held is written over only when the history held its last lease; the
    /// pixels it showed come back with their origin.
    pub fn upload(&mut self, cx: &mut Cx, frame: FrameUpload) -> Result<InstalledFrame, RejectedFrame> {
        let info = frame.info;
        let reject = |reason, frame| Err(RejectedFrame { reason, frame });
        if info.key.tag != self.desired {
            return reject(FrameRefusal::StaleTag, frame);
        }
        if self.last_frame_id.is_some_and(|last| info.key.frame_id <= last) {
            return reject(FrameRefusal::StaleFrame, frame);
        }
        let (long, short) = (info.width.max(info.height), info.width.min(info.height));
        if short == 0 || long > MAX_VIDEO_LONG_SIDE || short > MAX_VIDEO_SHORT_SIDE {
            return reject(FrameRefusal::InvalidSize, frame);
        }
        let pixels = (info.width as usize).checked_mul(info.height as usize);
        if pixels != Some(frame.pixels.len()) {
            return reject(FrameRefusal::InvalidPixels, frame);
        }
        if !frame.origin.source.leased_from(&self.budget) {
            return reject(FrameRefusal::ForeignBudget, frame);
        }
        let size = (info.width, info.height);
        let bytes = frame.pixels.len() * 4;
        let Some(index) = self.upload_slot(size) else {
            return reject(FrameRefusal::Retained, frame);
        };
        let reuse = match std::mem::replace(&mut self.slots[index], Slot::Empty) {
            Slot::Empty => match self.budget.reserve_frame_bytes(bytes) {
                Ok(memory) => Reuse::New(memory),
                Err(_) => return reject(FrameRefusal::MemoryBudget, frame),
            },
            Slot::Spare { texture, width, height, memory } => Reuse::Spare { texture, width, height, memory },
            Slot::Frame(data) => match Rc::try_unwrap(data) {
                Ok(data) => Reuse::Frame(data),
                Err(data) => {
                    self.slots[index] = Slot::Frame(data);
                    return reject(FrameRefusal::Retained, frame);
                }
            },
        };
        let resized = match &reuse {
            Reuse::New(_) => false,
            Reuse::Spare { width, height, .. } => (*width, *height) != size,
            Reuse::Frame(data) => (data.info.width, data.info.height) != size,
        };
        // A new size is charged before the old charge goes: the budget
        // never counts less than what exists.
        let fresh = if resized {
            match self.budget.reserve_frame_bytes(bytes) {
                Ok(memory) => Some(memory),
                Err(_) => {
                    self.slots[index] = reuse.into_slot();
                    return reject(FrameRefusal::MemoryBudget, frame);
                }
            }
        } else {
            None
        };
        let FrameUpload { info, origin, mut pixels } = frame;
        let (width, height) = (info.width as usize, info.height as usize);
        let (texture, memory, recycled) = match reuse {
            Reuse::New(memory) => {
                let format = TextureFormat::VecBGRAu8_32 { width, height, data: Some(pixels), updated: TextureUpdated::Full };
                (Texture::new_with_format(cx, format).label(cx, "video/frame-history"), memory, None)
            }
            Reuse::Spare { texture, memory, .. } => {
                if resized {
                    texture.set_data_u32(cx, width, height, pixels);
                } else {
                    texture.put_back_vec_u32(cx, pixels, None);
                }
                (texture, fresh.unwrap_or(memory), None)
            }
            Reuse::Frame(FrameData { origin: shown, texture, memory, .. }) => {
                let returned = if resized {
                    let returned = texture.take_vec_u32(cx);
                    texture.set_data_u32(cx, width, height, pixels);
                    returned
                } else {
                    texture.swap_vec_u32(cx, &mut pixels);
                    pixels
                };
                (texture, fresh.unwrap_or(memory), Some(FrameRecycle { origin: shown, pixels: returned }))
            }
        };
        let data = Rc::new(FrameData { info, origin, texture, memory });
        self.slots[index] = Slot::Frame(data.clone());
        self.last_frame_id = Some(info.key.frame_id);
        Ok(InstalledFrame { lease: FrameLease(data), recycled })
    }

    /// The wanted frames on either side of `target_pts_100ns`. `None` when
    /// the time is outside what the history holds: nothing is extrapolated.
    /// Of frames with equal PTS the latest decoded answers.
    pub fn pair_at(&self, target_pts_100ns: i64) -> Option<FramePair> {
        let mut below: Option<&Rc<FrameData>> = None;
        let mut above: Option<&Rc<FrameData>> = None;
        for data in self.wanted() {
            let (pts, id) = (data.info.pts_100ns, data.info.key.frame_id);
            if pts <= target_pts_100ns && below.is_none_or(|b| (pts, id) > (b.info.pts_100ns, b.info.key.frame_id)) {
                below = Some(data);
            }
            if pts >= target_pts_100ns
                && above.is_none_or(|b| pts < b.info.pts_100ns || (pts == b.info.pts_100ns && id > b.info.key.frame_id))
            {
                above = Some(data);
            }
        }
        let (a, b) = (below?, above?);
        if (a.info.width, a.info.height) != (b.info.width, b.info.height) {
            return None;
        }
        let span = b.info.pts_100ns as i128 - a.info.pts_100ns as i128;
        let fraction = if span > 0 { ((target_pts_100ns as i128 - a.info.pts_100ns as i128) as f64 / span as f64) as f32 } else { 0.0 };
        Some(FramePair { a: FrameLease(a.clone()), b: FrameLease(b.clone()), fraction })
    }

    /// The last decoded frame of the wanted read, whatever its PTS.
    pub fn latest(&self) -> Option<FrameLease> {
        self.wanted().max_by_key(|data| data.info.key.frame_id).map(|data| FrameLease(data.clone()))
    }

    /// Give the pixels of the oldest unleased frame back to their ring,
    /// an old read's first; its texture and charge stay as a spare. This is
    /// how a caller holding leases keeps the worker supplied without
    /// waiting. `None` when every frame is leased or there is none.
    pub fn recycle_oldest(&mut self, cx: &mut Cx) -> Option<FrameRecycle> {
        let index = self.oldest_unleased()?;
        match std::mem::replace(&mut self.slots[index], Slot::Empty) {
            Slot::Frame(data) => match Rc::try_unwrap(data) {
                Ok(FrameData { info, origin, texture, memory }) => {
                    let pixels = texture.take_vec_u32(cx);
                    self.slots[index] = Slot::Spare { texture, width: info.width, height: info.height, memory };
                    Some(FrameRecycle { origin, pixels })
                }
                Err(data) => {
                    self.slots[index] = Slot::Frame(data);
                    None
                }
            },
            other => {
                self.slots[index] = other;
                None
            }
        }
    }

    /// Frames something besides the history leases.
    pub fn retained_slots(&self) -> usize {
        self.slots.iter().filter(|slot| matches!(slot, Slot::Frame(data) if Rc::strong_count(data) > 1)).count()
    }

    /// Slots holding a texture, frame or spare.
    pub fn resident_slots(&self) -> usize {
        self.slots.iter().filter(|slot| !matches!(slot, Slot::Empty)).count()
    }

    /// GPU bytes the resident slots are charged.
    pub fn resident_bytes(&self) -> usize {
        self.slots
            .iter()
            .map(|slot| match slot {
                Slot::Empty => 0,
                Slot::Spare { memory, .. } => memory.bytes(),
                Slot::Frame(data) => data.memory.bytes(),
            })
            .sum()
    }

    fn wanted(&self) -> impl Iterator<Item = &Rc<FrameData>> {
        self.slots.iter().filter_map(move |slot| match slot {
            Slot::Frame(data) if data.info.key.tag == self.desired => Some(data),
            _ => None,
        })
    }

    /// The unleased frame to give up first: an old read's, then the
    /// earliest decoded.
    fn oldest_unleased(&self) -> Option<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| match slot {
                Slot::Frame(data) if Rc::strong_count(data) == 1 => Some((index, data.info.key)),
                _ => None,
            })
            .min_by_key(|(_, key)| (key.tag == self.desired, key.frame_id))
            .map(|(index, _)| index)
    }

    /// Where a frame of `size` goes: a spare of that size, another spare,
    /// an empty slot, then the oldest unleased frame.
    fn upload_slot(&self, size: (u32, u32)) -> Option<usize> {
        let spare = |same: bool| {
            self.slots.iter().position(|slot| matches!(slot, Slot::Spare { width, height, .. } if ((*width, *height) == size) == same))
        };
        spare(true)
            .or_else(|| spare(false))
            .or_else(|| self.slots.iter().position(|slot| matches!(slot, Slot::Empty)))
            .or_else(|| self.oldest_unleased())
    }
}
