//! One picture for all who look: each is decoded once, away from the screen, and everybody takes the
//! newest whenever they are ready. Whoever is slow misses pictures and never sees old ones; nobody
//! waits for anybody.
//!
//! Cost: one decode a picture, and for each who looks a copy of an [`Arc`]. The pixels' buffers are used
//! again once nobody holds them.
use crate::daemon::tof::{place, HEAD_LINK};
use crate::link::{CameraFrame, CameraPose, FrameStamp, PoseSample, TofFrame, VideoFrame};
use crate::types::{DuckSnapshot, TOF_NO_TARGET};
use fab_microduck::sim::LinkPose;
use makepad_widgets::makepad_zune_jpeg::makepad_zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use makepad_widgets::makepad_zune_jpeg::JpegDecoder;
use makepad_widgets::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};

/// A picture, three bytes a pixel, rows packed, and when and from where it was taken.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StampedFrame {
    /// Counts the pictures of a router, from 1.
    pub seq: u64,
    /// The [`DuckSnapshot::session`] it was taken in.
    pub session: u32,
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub stamp: FrameStamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The bytes do not fit the size it came with.
    WrongSize,
    /// More pixels than any camera here has.
    TooLarge,
    Jpeg(String),
}

/// A few hundred bytes of JPEG can claim gigabytes of pixels. This is a 4K picture.
const MOST_PIXELS: usize = 3840 * 2160;
/// Buffers kept to be used again: the newest picture, and one for each of three who still look at another.
const KEPT: usize = 4;

#[derive(Default)]
struct Newest {
    /// The picture's number, to see without the lock that there is nothing new.
    seq: AtomicU64,
    /// Held only to exchange or to copy the [`Arc`], and only ever tried for while pictures come.
    frame: Mutex<Option<Arc<StampedFrame>>>,
}

/// Where pictures come in. It belongs to the thread that decodes.
#[derive(Default)]
pub struct FrameRouter {
    /// The [`DuckSnapshot::session`] of the pictures that come now.
    pub session: u32,
    newest: Arc<Newest>,
    count: u64,
    /// Oldest first.
    kept: Vec<Arc<StampedFrame>>,
}

impl FrameRouter {
    /// Another one who looks. They may be cloned and sent to any thread, also while pictures come.
    pub fn subscribe(&self) -> FrameSubscription {
        FrameSubscription { newest: self.newest.clone(), seen: 0 }
    }

    /// A buffer that nobody looks at any more.
    fn blank(&mut self) -> Arc<StampedFrame> {
        match self.kept.iter_mut().position(|frame| Arc::get_mut(frame).is_some()) {
            Some(free) => self.kept.remove(free),
            None => Arc::default(),
        }
    }

    /// Fills a buffer and hands it to everybody.
    fn publish(&mut self, stamp: FrameStamp, (width, height): (usize, usize), fill: impl FnOnce(&mut Vec<u8>) -> Result<(), FrameError>) -> Result<(), FrameError> {
        let mut shared = self.blank();
        // Nobody else has it, so nothing is copied.
        let frame = Arc::make_mut(&mut shared);
        let filled = fill(&mut frame.rgb);
        if filled.is_ok() {
            (frame.seq, frame.session, frame.width, frame.height, frame.stamp) = (self.count + 1, self.session, width, height, stamp);
            // If one who looks holds the lock this very moment, they miss this picture; the next one follows.
            if let Ok(mut newest) = self.newest.frame.try_lock() {
                *newest = Some(shared.clone());
                self.count += 1;
                self.newest.seq.store(self.count, Ordering::Release);
            }
        }
        self.kept.push(shared);
        if self.kept.len() > KEPT {
            self.kept.remove(0);
        }
        filled
    }

    pub fn publish_video(&mut self, mut video: VideoFrame) -> Result<(), FrameError> {
        let size = (usize::from(video.width), usize::from(video.height));
        self.publish(video.stamp, size, |rgb| decode(&mut video.jpeg, size, rgb))
    }

    /// A picture that came without compression, from a duck that streams no video.
    pub fn publish_raw(&mut self, frame: &CameraFrame, stamp: FrameStamp) -> Result<(), FrameError> {
        if !frame.is_whole() {
            return Err(FrameError::WrongSize);
        }
        self.publish(stamp, (usize::from(frame.width), usize::from(frame.height)), |rgb| {
            rgb.clear();
            rgb.extend_from_slice(&frame.rgb);
            Ok(())
        })
    }

    /// The duck is gone, and with it what it saw last.
    pub fn forget(&mut self) {
        *self.newest.frame.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Whoever still looks sees no picture of a duck that is gone, however its pictures ended.
impl Drop for FrameRouter {
    fn drop(&mut self) {
        self.forget();
    }
}

/// Puts ones before the end marker. After it the decoder reads zeros without end, which are the codes of a
/// picture's missing rest; but no code is all ones, so with these a picture that lacks some is an error, but
/// for one that lacks only bits of its very last number. Behind a whole one nobody reads them.
fn guard_end(jpeg: &mut Vec<u8>) -> Result<(), FrameError> {
    let end = jpeg.windows(2).rposition(|bytes| bytes == [0xff, 0xd9]).ok_or_else(|| FrameError::Jpeg("no end marker".into()))?;
    jpeg.truncate(end);
    // As many as the longest number and the longest code, 16 bits each, and more than the decoder reads at once.
    (0..8).for_each(|_| jpeg.extend_from_slice(&[0xff, 0]));
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    Ok(())
}

fn decode(jpeg: &mut Vec<u8>, (width, height): (usize, usize), rgb: &mut Vec<u8>) -> Result<(), FrameError> {
    guard_end(jpeg)?;
    // Strict: broken bits and a file that breaks off are an error, not a picture with a grey rest.
    let options = DecoderOptions::default().set_strict_mode(true).jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg.as_slice()), options);
    decoder.decode_headers().map_err(|e| FrameError::Jpeg(format!("{e:?}")))?;
    if decoder.dimensions() != Some((width, height)) {
        return Err(FrameError::WrongSize);
    }
    let pixels = width.checked_mul(height).filter(|pixels| *pixels <= MOST_PIXELS).ok_or(FrameError::TooLarge)?;
    rgb.resize(pixels * 3, 0);
    decoder.decode_into(rgb).map_err(|e| FrameError::Jpeg(format!("{e:?}")))
}

/// One who looks at the pictures of a [`FrameRouter`].
#[derive(Clone)]
pub struct FrameSubscription {
    newest: Arc<Newest>,
    seen: u64,
}

impl FrameSubscription {
    /// The newest picture, if it was not taken from here before. It never waits: in the moment in which
    /// the pictures are exchanged there is none, and it is there at the next call.
    pub fn take(&mut self) -> Option<Arc<StampedFrame>> {
        if self.newest.seq.load(Ordering::Acquire) == self.seen {
            return None;
        }
        let frame = self.newest.frame.try_lock().ok()?.clone()?;
        self.seen = frame.seq;
        Some(frame)
    }
}

/// What the link hands to the thread that decodes: a picture with the [`DuckSnapshot::session`] it came in.
pub enum Arrived {
    Video(VideoFrame, u32),
    Raw(CameraFrame, FrameStamp, u32),
    /// The duck is gone.
    Gone,
}

/// Decodes until the other end is dropped, and calls `published` after each picture. Of what came
/// while it was busy only the last picture counts, and none from before the duck was gone.
pub fn run(mut router: FrameRouter, arrivals: Receiver<Arrived>, published: impl Fn()) {
    let mut fails = false;
    while let Ok(first) = arrivals.recv() {
        let mut newest = None;
        for arrived in std::iter::once(first).chain(arrivals.try_iter()) {
            newest = match arrived {
                Arrived::Gone => {
                    router.forget();
                    None
                }
                picture => Some(picture),
            };
        }
        let result = match newest {
            Some(Arrived::Video(video, session)) => {
                router.session = session;
                router.publish_video(video)
            }
            Some(Arrived::Raw(frame, stamp, session)) => {
                router.session = session;
                router.publish_raw(&frame, stamp)
            }
            Some(Arrived::Gone) | None => Ok(()),
        };
        match &result {
            Ok(()) => published(),
            // Once, not 30 times a second.
            Err(e) if !fails => log!("duck: a picture is left out: {e:?}"),
            Err(_) => {}
        }
        fails = result.is_err();
    }
}

/// Where the stock robot's camera sits in its head, m: ahead, left and up, as the head lies in
/// [`DuckSnapshot::link_poses`]. Measured by the robot, and the one place where this is kept.
pub const STOCK_EYE_M: [f64; 3] = [0.0584, 0., 0.0156];

/// Where the stock robot's camera is when its head is there. It looks straight ahead.
pub fn stock_camera(head: &LinkPose) -> CameraPose {
    let [w, x, y, z] = head.quat;
    // The camera's x is the head's right, its y down and its z ahead: a third of a turn about (-1, 1, -1).
    let quat = [w + x - y + z, x - w - z - y, y + w + x - z, z - w + x + y];
    CameraPose { position_m: place(head, STOCK_EYE_M).map(|v| v as f32), quat_wxyz: quat.map(|v| (v * 0.5) as f32) }
}

/// The stamp for a picture that came without one: how the duck was last known to be.
pub fn stamp_from(duck: &DuckSnapshot, timestamp_ms: u64) -> FrameStamp {
    let has_tof = duck.tof_status.iter().any(|status| *status != TOF_NO_TARGET);
    FrameStamp {
        timestamp_ms,
        // The drawn duck's head has other axes.
        pose: duck.is_stock_body.then(|| PoseSample { camera: stock_camera(&duck.link_poses[HEAD_LINK]), head_rad: std::array::from_fn(|i| duck.servo_health[10 + i].angle_rad) }),
        tof: has_tof.then_some(TofFrame { dist_mm: duck.tof_dist_mm, status: duck.tof_status }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;
    use crate::daemon::tof::turn;
    use crate::types::DuckSource;
    use crate::world::{Pose, Sensed};
    use std::sync::mpsc::sync_channel;

    fn raw(shade: u8) -> CameraFrame {
        CameraFrame { width: 4, height: 2, rgb: vec![shade; 24] }
    }

    fn at(timestamp_ms: u64) -> FrameStamp {
        FrameStamp { timestamp_ms, ..Default::default() }
    }

    #[test]
    fn everybody_gets_the_same_picture_once_and_the_slow_only_the_newest() {
        let mut router = FrameRouter::default();
        let (mut screen, mut slam) = (router.subscribe(), router.subscribe());
        assert!(screen.take().is_none());
        let mut seen = 0;
        for i in 1..=30 {
            router.publish_raw(&raw(i), at(u64::from(i) * 33)).unwrap();
            let frame = screen.take().unwrap();
            assert_eq!((frame.seq, frame.stamp.timestamp_ms, frame.rgb[0]), (u64::from(i), u64::from(i) * 33, i));
            assert!(screen.take().is_none(), "once");
            // It thinks for ten pictures about one.
            if i % 10 == 0 {
                let mine = slam.take().unwrap();
                assert!(Arc::ptr_eq(&mine, &frame) && slam.take().is_none(), "the newest, and no queue behind it");
                seen += 1;
            }
        }
        assert_eq!(seen, 3);
        let mut late = router.subscribe();
        assert_eq!(late.take().unwrap().seq, 30);
        router.forget();
        assert!(router.subscribe().take().is_none() && late.take().is_none());
        router.publish_raw(&raw(9), at(0)).unwrap();
        assert_eq!(late.take().unwrap().seq, 31);
    }

    #[test]
    fn a_stream_allocates_nothing_and_never_writes_into_a_picture_in_use() {
        let mut router = FrameRouter::default();
        let mut screen = router.subscribe();
        router.publish_raw(&raw(1), at(1)).unwrap();
        let held = screen.take().unwrap();
        (2..5).for_each(|i| router.publish_raw(&raw(i), at(0)).unwrap());
        let next = raw(7);
        let allocations = measured(|| {
            for i in 0..100 {
                router.publish_raw(&next, at(i)).unwrap();
                assert_eq!(screen.take().unwrap().rgb[0], 7);
            }
        });
        assert_eq!(allocations, 0);
        assert!(held.rgb.iter().all(|v| *v == 1) && held.stamp.timestamp_ms == 1);
        // One who collects pictures keeps them, and the router does not.
        let album: Vec<_> = (0..20).map(|i| { router.publish_raw(&raw(i), at(0)).unwrap(); screen.take().unwrap() }).collect();
        assert!(album.iter().zip(0..).all(|(frame, i)| frame.rgb[0] == i) && router.kept.len() <= KEPT);
    }

    #[test]
    fn nobody_waits_for_one_who_holds_the_lock() {
        let mut router = FrameRouter::default();
        let mut screen = router.subscribe();
        router.publish_raw(&raw(1), at(1)).unwrap();
        let newest = router.newest.clone();
        let lock = newest.frame.lock().unwrap();
        assert!(screen.take().is_none());
        router.publish_raw(&raw(2), at(2)).unwrap();
        drop(lock);
        assert_eq!(screen.take().unwrap().stamp.timestamp_ms, 1);
        router.publish_raw(&raw(3), at(3)).unwrap();
        assert_eq!(screen.take().unwrap().stamp.timestamp_ms, 3);
    }

    /// 16x16 pixels of one grey, as JPEG: every difference is zero, and zero is the only thing its codes know.
    fn grey() -> Vec<u8> {
        let mut out = vec![0xff, 0xd8, 0xff, 0xdb, 0, 67, 0];
        out.extend([1; 64]);
        out.extend([0xff, 0xc0, 0, 11, 8, 0, 16, 0, 16, 1, 1, 0x11, 0]);
        for class in [0, 0x10] {
            out.extend([0xff, 0xc4, 0, 20, class, 1]);
            out.extend([0; 16]);
        }
        out.extend([0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0, 0, 0xff, 0xd9]);
        out
    }

    #[test]
    fn a_video_picture_is_decoded_and_a_broken_one_leaves_the_last() {
        let (send, arrivals) = sync_channel(2);
        let router = FrameRouter::default();
        let mut screen = router.subscribe();
        let (tell, told) = sync_channel(8);
        let thread = std::thread::spawn(move || run(router, arrivals, move || tell.send(()).unwrap()));
        let video = |width, jpeg: &[u8], ms| Arrived::Video(VideoFrame { width, height: 16, stamp: at(ms), jpeg: jpeg.to_vec() }, 4);
        send.send(video(16, &grey(), 5)).unwrap();
        told.recv().unwrap();
        let frame = screen.take().unwrap();
        assert_eq!((frame.width, frame.height, frame.rgb.len(), frame.stamp.timestamp_ms, frame.session), (16, 16, 768, 5, 4));
        assert!(frame.rgb.iter().all(|v| v.abs_diff(128) <= 1), "{:?}", &frame.rgb[..3]);
        // Another size than announced, and no picture at all.
        send.send(video(17, &grey(), 6)).unwrap();
        send.send(video(16, &[0xff, 0xd8, 0xff, 0xd9], 7)).unwrap();
        send.send(Arrived::Raw(raw(3), at(8), 5)).unwrap();
        told.recv().unwrap();
        let frame = screen.take().unwrap();
        assert_eq!((frame.stamp.timestamp_ms, frame.session), (8, 5));
        send.send(Arrived::Gone).unwrap();
        told.recv().unwrap();
        assert!(screen.take().is_none());
        drop(send);
        thread.join().unwrap();
    }

    #[test]
    fn a_picture_with_broken_bits_is_no_picture() {
        let mut router = FrameRouter::default();
        let mut screen = router.subscribe();
        let video = |jpeg: Vec<u8>| VideoFrame { width: 16, height: 16, stamp: at(1), jpeg };
        router.publish_video(video(grey())).unwrap();
        let good = screen.take().unwrap();
        // The bits of the picture are the one byte before the end marker. Ones are a code that no table has.
        let (whole, bits) = (grey(), grey().len() - 3);
        let mut wrong = whole.clone();
        wrong.splice(bits..=bits, [0x7f, 0xfe, 0x7f, 0xfe]);
        for broken in [wrong, whole[..bits].to_vec(), whole[..=bits].to_vec()] {
            assert!(matches!(router.publish_video(video(broken.clone())), Err(FrameError::Jpeg(_))), "{broken:x?}");
            assert!(screen.take().is_none() && router.subscribe().take().unwrap() == good);
        }
    }

    #[test]
    fn a_picture_cut_short_and_closed_again_is_no_picture() {
        // 64x48 in one plane, which is 48 blocks. For the first number of a block: 0 is none, 10 one of three
        // bits; for the others: 0 ends the block, 10 is one of one bit.
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xdb, 0, 67, 0];
        jpeg.extend([1; 64]);
        jpeg.extend([0xff, 0xc0, 0, 11, 8, 0, 48, 0, 64, 1, 1, 0x11, 0]);
        for (class, one) in [(0, 3), (0x10, 1)] {
            jpeg.extend([0xff, 0xc4, 0, 21, class, 1, 1]);
            jpeg.extend([0; 14]);
            jpeg.extend([0, one]);
        }
        jpeg.extend([0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0]);
        let mut bits = String::new();
        for block in 0..48 {
            bits += &format!("10{:03b}", block * 5 % 8);
            (0..block % 7).for_each(|i| bits += if (block + i) % 3 == 0 { "100" } else { "101" });
            bits += "0";
        }
        let from = jpeg.len();
        for eight in bits.as_bytes().chunks(8) {
            // Ones up to the end of the last byte.
            let byte = (0..8).fold(0u8, |byte, i| byte << 1 | u8::from(eight.get(i) != Some(&b'0')));
            jpeg.push(byte);
            if byte == 0xff {
                jpeg.push(0);
            }
        }
        let video = |bytes: &[u8]| VideoFrame { width: 64, height: 48, stamp: at(1), jpeg: [bytes, &[0xff, 0xd9]].concat() };
        let mut router = FrameRouter::default();
        let mut screen = router.subscribe();
        router.publish_video(video(&jpeg)).unwrap();
        let good = screen.take().unwrap();
        let plain = JpegDecoder::new(ZCursor::new(video(&jpeg).jpeg)).decode().unwrap();
        assert!(good.rgb.iter().step_by(3).eq(&plain) || good.rgb == plain, "the ones change nothing");
        for cut in from..jpeg.len() {
            assert!(matches!(router.publish_video(video(&jpeg[..cut])), Err(FrameError::Jpeg(_))), "{} of {} bytes", cut - from, jpeg.len() - from);
        }
        assert!(screen.take().is_none() && router.subscribe().take().unwrap() == good);
    }

    #[test]
    fn a_duck_that_is_gone_is_not_seen_any_more() {
        let gone_then = |last: Option<Arrived>| {
            let mut router = FrameRouter::default();
            let screen = router.subscribe();
            router.publish_raw(&raw(1), at(1)).unwrap();
            // All of it waits before the first is looked at.
            let (send, arrivals) = sync_channel(3);
            [Some(Arrived::Raw(raw(2), at(2), 1)), Some(Arrived::Gone), last].into_iter().flatten().for_each(|arrived| send.send(arrived).unwrap());
            drop(send);
            let seen = std::cell::RefCell::new(Vec::new());
            run(router, arrivals, || seen.borrow_mut().push(screen.clone().take().map(|frame| frame.stamp.timestamp_ms)));
            assert!(screen.clone().take().is_none(), "nor after the end");
            seen.into_inner()
        };
        assert_eq!(gone_then(None), [None]);
        assert_eq!(gone_then(Some(Arrived::Raw(raw(3), at(3), 1))), [Some(3)]);
        // A broken picture right behind it: nothing is published, and the old one is gone all the same.
        let mut router = FrameRouter::default();
        let mut screen = router.subscribe();
        router.publish_raw(&raw(1), at(1)).unwrap();
        let (send, arrivals) = sync_channel(3);
        send.send(Arrived::Gone).unwrap();
        send.send(Arrived::Raw(CameraFrame { width: 2, height: 2, rgb: Vec::new() }, at(2), 1)).unwrap();
        let thread = std::thread::spawn(move || run(router, arrivals, || {}));
        let since = std::time::Instant::now();
        while screen.newest.frame.lock().unwrap().is_some() {
            assert!(since.elapsed().as_secs() < 5);
            std::thread::yield_now();
        }
        assert!(!thread.is_finished() && screen.take().is_none());
        drop(send);
        thread.join().unwrap();
    }

    #[test]
    fn a_small_file_does_not_become_gigabytes() {
        let mut huge = grey();
        let size = huge.windows(4).position(|bytes| bytes == [0, 16, 0, 16]).unwrap();
        huge[size..size + 4].fill(0x3f);
        let mut router = FrameRouter::default();
        let video = VideoFrame { width: 0x3f3f, height: 0x3f3f, stamp: at(0), jpeg: huge };
        assert_eq!(router.publish_video(video), Err(FrameError::TooLarge));
        assert_eq!(router.kept[0].rgb.capacity(), 0);
        assert_eq!(router.publish_raw(&CameraFrame { width: 2, height: 2, rgb: vec![0; 11] }, at(0)), Err(FrameError::WrongSize));
    }

    #[test]
    fn a_stamp_tells_where_the_camera_is_and_everybody_takes_it_for_the_same_place() {
        let head = LinkPose { pos: [-0.016313, 0.013052, 0.099342], quat: [0.710273, -0.612783, 0.071558, -0.338952] };
        let camera = stock_camera(&head);
        let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
        duck.link_poses[HEAD_LINK] = head;
        // What a picture's stamp says, and what the map takes for the camera without one.
        let (stamped, sensed) = (Pose::of_camera(&camera).unwrap(), Sensed::of(&duck, 0, 0.).odom_from_cam);
        let numbers = |pose: &Pose| pose.rot.into_iter().flatten().chain(pose.pos).collect::<Vec<_>>();
        assert!(numbers(&stamped).iter().zip(numbers(&sensed)).all(|(a, b)| (a - b).abs() < 1e-5), "{stamped:?} {sensed:?}");
        // It looks where the range finder and the companion take the head to look.
        let ahead = turn(head.quat, [1., 0., 0.]);
        assert!((0..3).all(|i| (stamped.rot[i][2] - ahead[i] as f32).abs() < 1e-5), "{stamped:?}");

        duck.servo_health[12].angle_rad = 0.4;
        let stamp = stamp_from(&duck, 9);
        assert_eq!((stamp.timestamp_ms, stamp.tof), (9, None), "it told of no depth sensor");
        assert_eq!(stamp.pose, Some(PoseSample { camera, head_rad: [0., 0., 0.4, 0.] }));
        duck.tof_status[3] = 5;
        assert!(stamp_from(&duck, 9).tof.is_some_and(|tof| tof.status[3] == 5));
        assert_eq!(stamp_from(&DuckSnapshot::new(DuckSource::Sim), 0).pose, None);
    }
}
