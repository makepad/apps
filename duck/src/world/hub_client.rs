//! The questions to the AI Hub's vision models, and their answers in metres. Four models, each on a thread of
//! its own: how far things are (`depth`), where the camera really was (`multiview`), what is where
//! (`segment`), and how a person stands (`body`). Pictures go to this machine's hub alone, which does
//! the work itself and does not keep them: what the duck sees never leaves the computer.
//!
//! [`perform`] is a whole question with its answer and only needs a [`VisionHub`], so the tests answer in the
//! models' own formats. [`Perception`] decides what is asked next. It never waits for an answer.
use super::entities::{EntityKind, Label, Sighting};
use super::voxel_map::VOXEL_M;
use super::{add, length, median, scale, DuckWorldMap, Lens, Point, sub, Pose, Sensed, ViewFix, WorldUpdate, TOF_RANGE};
use crate::link::CameraFrame;
use crate::scene::Picture;
use makepad_ai_hub::client::{ContentProvider, LocalService};
use makepad_ai_hub::hub_order::{is_loopback, order, pinned_bases, APP_PORT};
use makepad_ai_hub::makepad_base64::{base64_encode, BASE64_STANDARD};
use makepad_ai_hub::node_conf::NodeConf;
use makepad_ai_hub::protocol::{GenerateRequestJson, NamedInputJson};
use makepad_ai_hub::registry::Domain;
use makepad_ai_hub::testpattern::encode_png_rgb8;
use makepad_strict_json::{obj, parse, Value};
use makepad_widgets::makepad_platform::thread::{SignalToUI, SpawnError, ThreadOptions, ThreadSpawner};
use makepad_widgets::makepad_zune_png::makepad_zune_core::bit_depth::{BitDepth, ByteEndian};
use makepad_widgets::makepad_zune_png::makepad_zune_core::bytestream::ZCursor;
use makepad_widgets::makepad_zune_png::makepad_zune_core::colorspace::ColorSpace;
use makepad_widgets::makepad_zune_png::PngDecoder;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub const DEPTH_MODEL: &str = "da3-metric-large";
pub const VIEWS_MODEL: &str = "mapanything-apache";
pub const SEGMENT_MODEL: &str = "sam3-1-multiplex";
pub const BODY_MODEL: &str = "sam3dbody";

/// The multi-view model's pictures are this many pixels wide and high.
pub const VIEW_SIZE: usize = 518;
/// The depth model takes every picture for one of this horizontal field of view, in degrees, as it is not
/// told better. Its metres grow with the focal length.
const DEPTH_FIELD: f32 = 60.;
/// Fewer range finder zones than this say nothing about the depth's scale.
const ANCHORS: usize = 6;
/// How long a hub may take to let a job in, and how long to answer it: a model that is not loaded yet
/// takes its time. After that the lane is free for a newer picture.
const ADMISSION: Duration = Duration::from_secs(20);
const ANSWER: Duration = Duration::from_secs(120);
/// No answer's picture has more pixels than this: one of 4K.
const MOST_PIXELS: usize = 3840 * 2160;
/// Nobody is farther away than this, m.
const FARTHEST: f32 = 50.;
/// The fewest keyframes worth solving together.
const FEWEST_VIEWS: usize = 4;

/// A picture from the duck's eye with what its other senses said at that moment.
pub struct Shot {
    pub sensed: Sensed,
    pub lens: Lens,
    pub rgb: Vec<u8>,
    png: OnceLock<Result<Vec<u8>, String>>,
}

impl Shot {
    /// `field` is the camera's vertical field of view in degrees. `None` for a broken picture.
    pub fn new(sensed: Sensed, width: usize, height: usize, field: f32, rgb: Vec<u8>) -> Option<Self> {
        let is_whole = width >= 16 && height >= 16 && width.checked_mul(height).and_then(|n| n.checked_mul(3)) == Some(rgb.len());
        is_whole.then(|| Self { sensed, lens: Lens::of_field(width, height, field), rgb, png: OnceLock::new() })
    }

    /// From a robot.
    pub fn of_frame(sensed: Sensed, field: f32, frame: CameraFrame) -> Option<Self> {
        Self::new(sensed, frame.width.into(), frame.height.into(), field, frame.rgb)
    }

    /// From the simulator's eye.
    pub fn of_picture(sensed: Sensed, field: f32, picture: &Picture) -> Option<Self> {
        let rgb = picture.rgba.as_chunks::<4>().0.iter().flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect();
        Self::new(sensed, picture.width, picture.height, field, rgb)
    }

    /// Made once, on the first thread that sends it.
    fn png(&self) -> Result<&[u8], String> {
        let png = self.png.get_or_init(|| encode_png_rgb8(&self.rgb, self.lens.width, self.lens.height).map_err(|why| why.to_string()));
        png.as_deref().map_err(Clone::clone)
    }

    fn pixel(&self, at: [f32; 2]) -> [u8; 3] {
        let i = self.lens.index(at) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

/// How far everything in a picture is, made small.
pub struct DepthFrame {
    pub sensed: Sensed,
    pub lens: Lens,
    /// Along the camera's axis, m; 0 where it is not known.
    pub z: Vec<f32>,
    pub rgb: Vec<[u8; 3]>,
    /// What the model's own metres were multiplied with, beside the lens's share.
    pub scale: f32,
    /// The range finder gave that scale.
    pub is_anchored: bool,
    /// The [`DuckWorldMap::scale_epoch`] when the depth was asked for: what its metres count for.
    pub scale_epoch: u64,
}

impl DepthFrame {
    /// The depth at a pixel of another picture through the same lens.
    fn at(&self, lens: &Lens, x: f32, y: f32) -> f32 {
        let ray = lens.ray(x, y);
        self.lens.project(ray).map_or(0., |at| self.z[self.lens.index(at)])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Lane {
    Depth,
    Views,
    Segment,
    Body,
}
const LANES: usize = 4;

impl Lane {
    /// Each with the name that the hub has for what it does.
    pub const ALL: [(Self, &str); LANES] = [(Self::Depth, "depth"), (Self::Views, "multiview"), (Self::Segment, "segment"), (Self::Body, "body")];
}

/// A keyframe's picture, and where the map has its camera now.
#[derive(Clone)]
pub struct KeyShot {
    pub id: u32,
    pub world_from_cam: Pose,
    pub shot: Arc<Shot>,
    pub view: Arc<DepthFrame>,
}

/// What was known when a question was asked. An answer counts for that alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// Counts the rooms: another duck, or the same after it was away.
    pub session_gen: u64,
    /// [`DuckWorldMap::scale_epoch`].
    pub scale_epoch: u64,
}

pub struct Job {
    pub asked: Asked,
    pub question: Question,
}

pub enum Question {
    /// How wide the answer is wanted, whether the picture's ranges may tell the scale, and the one to use
    /// where they do not.
    Depth { shot: Arc<Shot>, width: usize, has_ranges: bool, scale: f32 },
    Views(Vec<KeyShot>),
    Segment { shot: Arc<Shot>, view: Arc<DepthFrame>, label: Label },
    Body { shot: Arc<Shot>, view: Arc<DepthFrame> },
}

impl Question {
    pub fn lane(&self) -> Lane {
        match self {
            Self::Depth { .. } => Lane::Depth,
            Self::Views(_) => Lane::Views,
            Self::Segment { .. } => Lane::Segment,
            Self::Body { .. } => Lane::Body,
        }
    }
}

pub struct Answer {
    pub lane: Lane,
    pub asked: Asked,
    /// The picture whose depth it is: the other models look at the same one.
    pub shot: Option<Arc<Shot>>,
    pub result: Result<WorldUpdate, String>,
}

/// Whoever answers: the AI Hub, or a test in its place.
pub trait VisionHub: Send + Sync {
    /// Runs one job and returns its artifacts in their order. It may take long, and gives up when `quit` is set.
    fn run(&self, domain: Domain, request: GenerateRequestJson, quit: &AtomicBool) -> Result<Vec<Vec<u8>>, String>;
}

/// The hub on this machine. One that is pinned elsewhere is not asked.
#[derive(Default)]
pub struct AiHub {
    /// The one that answered last.
    service: Mutex<Option<Arc<LocalService>>>,
}

/// Those hubs that a picture may go to: at an address that cannot be another machine's.
fn at_home(bases: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut bases: Vec<_> = bases.into_iter().filter(|base| is_loopback(base)).collect();
    order(&mut bases);
    bases
}

impl AiHub {
    fn service(&self) -> Result<Arc<LocalService>, String> {
        let mut known = self.service.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(service) = &*known {
            return Ok(service.clone());
        }
        let own = NodeConf::load_from(&NodeConf::path()).base_url();
        let bases = at_home(pinned_bases().into_iter().chain(own).chain([format!("https://127.0.0.1:{APP_PORT}")]));
        let found = bases.iter().map(|base| LocalService::new(base)).find(|service| service.health().is_ok());
        let service = Arc::new(found.ok_or("no AI Hub answers on this computer")?);
        *known = Some(service.clone());
        Ok(service)
    }

    fn finish(service: &LocalService, job: &str, until: Instant, quit: &AtomicBool) -> Result<Vec<Vec<u8>>, String> {
        let status = loop {
            let ends = quit.load(Ordering::Acquire);
            if ends || Instant::now() >= until {
                let _ = service.cancel(job);
                return Err(if ends { "the app ends" } else { "the hub took too long" }.into());
            }
            let status = service.poll(job).map_err(|why| why.to_string())?;
            match status.state.as_str() {
                "done" => break status,
                "error" | "cancelled" => return Err(status.error.unwrap_or(status.state)),
                // The hub's jobs can only be polled.
                _ => std::thread::sleep(Duration::from_millis(15)),
            }
        };
        status.artifacts.iter().map(|artifact| service.fetch_artifact(&artifact.id).map(|artifact| artifact.bytes).map_err(|why| why.to_string())).collect()
    }
}

impl VisionHub for AiHub {
    fn run(&self, domain: Domain, request: GenerateRequestJson, quit: &AtomicBool) -> Result<Vec<Vec<u8>>, String> {
        let service = self.service()?;
        let request = kept_here(request);
        let began = Instant::now();
        let job = service.request_pending(domain, &request, &|| quit.load(Ordering::Acquire) || began.elapsed() >= ADMISSION, &mut |_| {});
        let result = job.map_err(|why| why.to_string()).and_then(|job| {
            let result = Self::finish(&service, &job, began + ANSWER, quit);
            let _ = service.discard(&job);
            result
        });
        if result.is_err() && service.health().is_err() {
            // Another one may answer the next time.
            *self.service.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        result
    }
}

/// It may be a child's room: nothing of it stays on a disk, and the hub hands it to no other machine.
fn kept_here(request: GenerateRequestJson) -> GenerateRequestJson {
    GenerateRequestJson { memory_only: Some(true), queue_class: Some("interactive".into()), route: None, route_domain: None, ..request }
}

fn base64(bytes: &[u8]) -> String {
    base64_encode(bytes, &BASE64_STANDARD).into_iter().map(char::from).collect()
}

fn ask(model: &str, png: &[u8], prompt: Option<String>) -> GenerateRequestJson {
    GenerateRequestJson { model: model.into(), prompt, input_b64: Some(base64(png)), input_content_type: Some("image/png".into()), ..Default::default() }
}

/// Asks one question and works out what the answer says about the room.
pub fn perform(job: Job, hub: &dyn VisionHub, quit: &AtomicBool) -> Answer {
    let Job { asked, question } = job;
    let lane = question.lane();
    let (shot, result) = match question {
        Question::Depth { shot, width, has_ranges, scale } => {
            let depth = shot.png().and_then(|png| hub.run(Domain::Depth, ask(DEPTH_MODEL, png, None), quit)).and_then(|answer| read_depth(&shot, &answer, width, has_ranges, scale, asked.scale_epoch));
            (Some(shot), depth.map(|depth| WorldUpdate::Depth(Arc::new(depth))))
        }
        Question::Views(views) => {
            let request = ask_views(&views);
            (None, request.and_then(|request| hub.run(Domain::Multiview, request, quit)).and_then(|answer| read_views(&views, &answer)).map(WorldUpdate::Views))
        }
        Question::Segment { shot, view, label } => {
            let request = shot.png().map(|png| ask(SEGMENT_MODEL, png, Some(format!("{}:4", label.as_str()))));
            let found = request.and_then(|request| hub.run(Domain::Segment, request, quit)).and_then(|answer| read_masks(&shot, &view, label, &answer));
            (None, found.map(|sightings| WorldUpdate::Seen { query: label, sightings, view }))
        }
        Question::Body { shot, view } => {
            let request = shot.png().map(|png| ask(BODY_MODEL, png, Some("detect persons=2".into())));
            let found = request.and_then(|request| hub.run(Domain::Body, request, quit)).and_then(|answer| read_bodies(&shot, &view, &answer));
            // The segmenter says when nobody is there: this model may miss who stands too near.
            (None, found.map(|sightings| WorldUpdate::Seen { query: Label::default(), sightings, view }))
        }
    };
    Answer { lane, asked, shot, result }
}

/// Whether a PNG says that it is grey alone, 8 or 16 bits deep and of the size of the picture that was asked
/// about, and is no longer than such a one can be. The decoder copies all of a file before it tells the
/// first thing about it, so this reads the bytes themselves. Returns whether it has 16 bits.
fn check_grey(png: &[u8], lens: &Lens) -> Result<bool, String> {
    const BEGINS: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let head = png.strip_prefix(BEGINS).and_then(|rest| rest.first_chunk::<10>()).ok_or("the answer is no PNG")?;
    let [w0, w1, w2, w3, h0, h1, h2, h3, depth, colour] = *head;
    let (width, height) = (u32::from_be_bytes([w0, w1, w2, w3]), u32::from_be_bytes([h0, h1, h2, h3]));
    if (width as usize).checked_mul(height as usize).is_none_or(|pixels| pixels > MOST_PIXELS) {
        return Err(format!("the answer is {width}×{height}, more than {MOST_PIXELS} pixels"));
    }
    if (width as usize, height as usize) != (lens.width, lens.height) {
        return Err(format!("the answer is {width}×{height}, not the picture's {}×{}", lens.width, lens.height));
    }
    if colour != 0 || !matches!(depth, 8 | 16) {
        return Err("the answer's PNG is not grey alone".into());
    }
    // Each row has a byte before it. What cannot be packed grows a little, and there is room for a few notes.
    let whole = (lens.width * usize::from(depth / 8) + 1) * lens.height;
    let most = whole + whole / 8 + (1 << 16);
    if png.len() > most {
        return Err(format!("the answer's PNG has {} bytes, and its size needs {most} at most", png.len()));
    }
    Ok(depth == 16)
}

/// A PNG of one channel, of the size of the picture that was asked about: its samples, and the most that one
/// can be.
fn read_grey(png: &[u8], lens: &Lens) -> Result<(Vec<u16>, u16), String> {
    let is_deep = check_grey(png, lens)?;
    let mut decoder = PngDecoder::new(ZCursor::new(png));
    let broken = |why| format!("the answer is no PNG: {why:?}");
    decoder.decode_headers().map_err(broken)?;
    // A second header, or notes on transparency, would make something else of it.
    if decoder.dimensions() != Some((lens.width, lens.height)) || decoder.colorspace() != Some(ColorSpace::Luma) || decoder.depth() != Some(if is_deep { BitDepth::Sixteen } else { BitDepth::Eight }) || decoder.is_animated() {
        return Err("the answer's PNG is not what it begins with".into());
    }
    let bytes = decoder.decode_raw().map_err(broken)?;
    if bytes.len() != lens.width * lens.height * if is_deep { 2 } else { 1 } {
        return Err("the answer's PNG has another shape than it says".into());
    }
    // The order that the decoder has put 16 bits in.
    let word = if decoder.byte_endian() == ByteEndian::BE { u16::from_be_bytes } else { u16::from_le_bytes };
    Ok(if is_deep {
        (bytes.as_chunks::<2>().0.iter().map(|pair| word(*pair)).collect(), u16::MAX)
    } else {
        (bytes.into_iter().map(u16::from).collect(), u8::MAX.into())
    })
}

fn read_json(bytes: &[u8]) -> Result<Value, String> {
    parse(bytes).map_err(|why| format!("the answer is no JSON: {why}"))
}

fn float(value: &Value) -> Option<f32> {
    match value {
        Value::Int(value) => Some(*value as f32),
        Value::F64(value) => Some(*value as f32),
        _ => None,
    }
    .filter(|value| value.is_finite())
}

fn floats<const N: usize>(value: Option<&Value>) -> Option<[f32; N]> {
    let values = value?.as_arr().filter(|values| values.len() == N)?;
    let mut out = [0.; N];
    for (out, value) in out.iter_mut().zip(values) {
        *out = float(value)?;
    }
    Some(out)
}

/// The depth picture: millimetres in 16 bits, 0 for unknown, and a sidecar that says so.
fn read_depth(shot: &Shot, answer: &[Vec<u8>], width: usize, has_ranges: bool, fallback: f32, scale_epoch: u64) -> Result<DepthFrame, String> {
    let [png, sidecar, ..] = answer else { return Err("the depth model sent no picture and sidecar".into()) };
    let sidecar = read_json(sidecar)?;
    if sidecar.get("metric").and_then(Value::as_bool) != Some(true) || sidecar.get("unit").and_then(Value::as_str) != Some("mm") {
        return Err("the depth is not in millimetres".into());
    }
    let (mm, most) = read_grey(png, &shot.lens)?;
    if most != u16::MAX {
        return Err("the depth has 8 bits and not 16".into());
    }
    // `focal_px` is of the size that the model worked at, whose width it does not tell. What both have in
    // common is the field of view, and so the share by which our lens is longer.
    let assumed = 0.5 / (DEPTH_FIELD.to_radians() * 0.5).tan();
    let stretch = shot.lens.f[0] / shot.lens.width as f32 / assumed;
    let width = width.clamp(16, shot.lens.width);
    let lens = shot.lens.resized(width, (shot.lens.height * width / shot.lens.width).max(8));
    let (mut z, mut rgb) = (Vec::with_capacity(lens.width * lens.height), Vec::with_capacity(lens.width * lens.height));
    for (y, x) in (0..lens.height).flat_map(|y| (0..lens.width).map(move |x| (y, x))) {
        let from = shot.lens.project(lens.ray(x as f32, y as f32)).unwrap_or_default();
        z.push(f32::from(mm[shot.lens.index(from)]) * 1e-3 * stretch);
        rgb.push(shot.pixel(from));
    }
    let measured = if has_ranges { depth_scale(&shot.sensed, &lens, &z) } else { None };
    let scale = measured.unwrap_or(fallback);
    z.iter_mut().for_each(|z| *z *= scale);
    Ok(DepthFrame { sensed: shot.sensed, lens, z, rgb, scale, is_anchored: measured.is_some(), scale_epoch })
}

/// By how much the range finder says that everything is farther than the picture says.
fn depth_scale(sensed: &Sensed, lens: &Lens, z: &[f32]) -> Option<f32> {
    let mut ratios = [0f32; crate::link::TOF_ZONES];
    let mut count = 0;
    // The ranges are a little older than the picture, and the head may have turned since.
    let cam_from_ranges = sensed.odom_from_cam.inverse().after(&sensed.ranged_from);
    for beam in sensed.beams.iter().filter(|beam| (TOF_RANGE[0]..=TOF_RANGE[1]).contains(&beam.far)) {
        let p = cam_from_ranges.apply(add(beam.from, scale(beam.along, beam.far)));
        let Some(at) = lens.project(p) else { continue };
        let i = lens.index(at);
        let (x, y) = (i % lens.width, i / lens.width);
        if x < 2 || y < 2 || x + 2 >= lens.width || y + 2 >= lens.height {
            continue;
        }
        // A zone is wide: where the depth changes within it, nobody knows which part it measured.
        let around = [z[i], z[i - 2], z[i + 2], z[i - 2 * lens.width], z[i + 2 * lens.width]];
        let (low, high) = around.iter().fold((f32::INFINITY, 0f32), |(low, high), z| (low.min(*z), high.max(*z)));
        if low > 0. && high < 1.4 * low {
            ratios[count] = p[2] / z[i];
            count += 1;
        }
    }
    let ratios = &mut ratios[..count];
    let middle = median(ratios).filter(|_| count >= ANCHORS)?;
    ratios.iter_mut().for_each(|ratio| *ratio = (*ratio / middle - 1.).abs());
    // They must agree among themselves, and the model is never this far off.
    (median(ratios)? < 0.15 && (0.3..3.).contains(&middle)).then_some(middle)
}

/// The square in the middle of a picture: its left, its top and its side.
fn square(lens: &Lens) -> (usize, usize, usize) {
    let side = lens.width.min(lens.height);
    ((lens.width - side) / 2, (lens.height - side) / 2, side)
}

/// The lens of that square at the multi-view model's size.
fn square_lens(lens: &Lens) -> Lens {
    let (left, top, side) = square(lens);
    Lens { f: lens.f, c: [lens.c[0] - left as f32, lens.c[1] - top as f32], width: side, height: side }.resized(VIEW_SIZE, VIEW_SIZE)
}

fn square_png(shot: &Shot) -> Result<Vec<u8>, String> {
    let (left, top, side) = square(&shot.lens);
    let mut rgb = Vec::with_capacity(VIEW_SIZE * VIEW_SIZE * 3);
    let place = |i: usize, first: usize| {
        let at = ((i as f32 + 0.5) * side as f32 / VIEW_SIZE as f32 - 0.5).clamp(0., side as f32 - 1.);
        (first + at as usize, first + (at as usize + 1).min(side - 1), at.fract())
    };
    for y in 0..VIEW_SIZE {
        let (above, below, down) = place(y, top);
        for x in 0..VIEW_SIZE {
            let (before, after, right) = place(x, left);
            for channel in 0..3 {
                let at = |row: usize, column: usize| f32::from(shot.rgb[(row * shot.lens.width + column) * 3 + channel]);
                let row = |row: usize| at(row, before) + (at(row, after) - at(row, before)) * right;
                rgb.push((row(above) + (row(below) - row(above)) * down).round() as u8);
            }
        }
    }
    encode_png_rgb8(&rgb, VIEW_SIZE, VIEW_SIZE).map_err(|why| why.to_string())
}

fn ask_views(views: &[KeyShot]) -> Result<GenerateRequestJson, String> {
    let numbers = |values: &[f32]| Value::Arr(values.iter().map(|value| Value::F64((*value).into())).collect());
    let mut request = ask(VIEWS_MODEL, &square_png(&views.first().ok_or("no views")?.shot)?, None);
    let mut inputs = Vec::with_capacity(views.len());
    for (i, view) in views.iter().enumerate().skip(1) {
        inputs.push(NamedInputJson { name: format!("view_{i}"), content_type: "image/png".into(), data_b64: base64(&square_png(&view.shot)?) });
    }
    let known = views.iter().map(|view| {
        let lens = square_lens(&view.shot.lens);
        let pose = obj(vec![("quat", numbers(&view.world_from_cam.quat_xyzw())), ("trans", numbers(&view.world_from_cam.pos))]);
        obj(vec![("k", numbers(&[lens.f[0], lens.f[1], lens.c[0], lens.c[1]])), ("pose", pose)])
    });
    let known = obj(vec![("metric", Value::Bool(true)), ("views", Value::Arr(known.collect()))]);
    inputs.push(NamedInputJson { name: "views".into(), content_type: "application/json".into(), data_b64: base64(known.to_json().as_bytes()) });
    request.inputs = Some(inputs);
    Ok(request)
}

/// The views' poses in the frame that they were asked in, and how their depth compares with ours.
fn read_views(views: &[KeyShot], answer: &[Vec<u8>]) -> Result<Vec<ViewFix>, String> {
    let [json, maps, ..] = answer else { return Err("the multi-view model sent no poses and maps".into()) };
    let json = read_json(json)?;
    let is_square = ["width", "height"].iter().all(|side| json.get(side).and_then(Value::as_u64) == Some(VIEW_SIZE as u64));
    if json.get("frame").and_then(Value::as_str) != Some("input") || !is_square {
        return Err("the views are in another frame or size than asked for".into());
    }
    let found = json.get("views").and_then(Value::as_arr).filter(|found| found.len() == views.len()).ok_or("not every view was answered")?;
    let mut fixes = Vec::with_capacity(views.len());
    for (view, found) in views.iter().zip(found) {
        let pose = found.get("pose").and_then(|pose| Pose::from_xyzw(floats(pose.get("quat"))?, floats(pose.get("trans"))?));
        let world_from_cam = pose.ok_or("a view has no pose")?;
        let map = |key: &str, size: usize| {
            let start = usize::try_from(found.get(key)?.as_u64()?).ok()?;
            maps.get(start..start.checked_add(VIEW_SIZE * VIEW_SIZE * size)?)
        };
        let (Some(depth), Some(mask)) = (map("depth_offset", 4), map("mask_offset", 1)) else { return Err("a view's maps are cut short".into()) };
        let lens = square_lens(&view.shot.lens);
        const STEP: usize = 16;
        let mut ratios = Vec::with_capacity((VIEW_SIZE / STEP + 1).pow(2));
        for (y, x) in (STEP / 2..VIEW_SIZE).step_by(STEP).flat_map(|y| (STEP / 2..VIEW_SIZE).step_by(STEP).map(move |x| (y, x))) {
            let i = y * VIEW_SIZE + x;
            let theirs = f32::from_le_bytes([depth[i * 4], depth[i * 4 + 1], depth[i * 4 + 2], depth[i * 4 + 3]]);
            let ours = view.view.at(&lens, x as f32, y as f32);
            if mask[i] == 1 && theirs.is_finite() && theirs > 0.05 && ours > 0.05 && ours < 6. {
                ratios.push(theirs / ours);
            }
        }
        // Too little of the picture was understood to say anything about its size.
        let scale = if ratios.len() < 60 { 1. } else { median(&mut ratios).unwrap_or(1.) };
        fixes.push(ViewFix { id: view.id, world_from_cam, scale: scale.clamp(0.5, 2.), scale_epoch: view.view.scale_epoch });
    }
    Ok(fixes)
}

/// The mask of all instances together: each patch that hangs together is one thing.
fn read_masks(shot: &Shot, view: &DepthFrame, label: Label, answer: &[Vec<u8>]) -> Result<Vec<Sighting>, String> {
    let (mask, most) = read_grey(answer.first().ok_or("the segmenter sent no mask")?, &shot.lens)?;
    let (width, height) = (shot.lens.width, shot.lens.height);
    // Newer hubs also say how sure they are of each box.
    let told = answer.get(2).and_then(|json| parse(json).ok());
    let boxes: Vec<([f32; 4], f32)> = told.as_ref().and_then(|told| told.get("detections")?.as_arr()).unwrap_or_default().iter()
        .filter_map(|found| Some((floats(found.get("bbox"))?, float(found.get("score")?)?))).collect();
    let is_on = |i: usize| mask[i] > most / 2;
    let kind = EntityKind::of(label.as_str());
    let (mut done, mut open, mut patch) = (vec![false; mask.len()], Vec::new(), Vec::new());
    let mut out = Vec::new();
    for first in 0..mask.len() {
        if done[first] || !is_on(first) {
            continue;
        }
        patch.clear();
        done[first] = true;
        open.push(first);
        while let Some(i) = open.pop() {
            patch.push(i);
            let (x, y) = (i % width, i / width);
            for (there, next) in [(x > 0, i.wrapping_sub(1)), (x + 1 < width, i + 1), (y > 0, i.wrapping_sub(width)), (y + 1 < height, i + width)] {
                if there && !done[next] && is_on(next) {
                    done[next] = true;
                    open.push(next);
                }
            }
        }
        // Crumbs of a mask are no things.
        if patch.len() >= (width * height / 20_000).max(8) {
            let middle = patch.iter().fold([0f32; 2], |sum, i| [sum[0] + (i % width) as f32, sum[1] + (i / width) as f32]).map(|sum| sum / patch.len() as f32);
            let sure = patch.iter().map(|i| f32::from(mask[*i])).sum::<f32>() / patch.len() as f32 / f32::from(most);
            let told = boxes.iter().filter(|([x0, y0, x1, y1], _)| (*x0..=*x1).contains(&middle[0]) && (*y0..=*y1).contains(&middle[1])).map(|(_, score)| *score).max_by(f32::total_cmp);
            out.extend(lift(shot, view, label, kind, &patch, middle, told.unwrap_or(sure).clamp(0., 1.)));
        }
    }
    Ok(out)
}

/// A patch of a picture as a thing in the room.
fn lift(shot: &Shot, view: &DepthFrame, label: Label, kind: EntityKind, patch: &[usize], middle: [f32; 2], score: f32) -> Option<Sighting> {
    const MOST: usize = 600;
    let width = shot.lens.width;
    let mut depths = Vec::with_capacity(MOST);
    let picked = || patch.iter().step_by(patch.len().div_ceil(MOST)).map(|i| [(i % width) as f32, (i / width) as f32]);
    depths.extend(picked().map(|[x, y]| view.at(&shot.lens, x, y)).filter(|z| *z > 0.));
    let front = median(&mut depths)?;
    // At its edges a mask also covers what is behind the thing.
    let deep = if kind == EntityKind::Ball { (0.12 * front).max(0.05) } else { 0.4 };
    let odom_from_cam = &view.sensed.odom_from_cam;
    let (mut points, mut rgb) = (Vec::with_capacity(MOST), [0u32; 3]);
    for [x, y] in picked() {
        let z = view.at(&shot.lens, x, y);
        if z > 0. && (z - front).abs() < deep {
            points.push(odom_from_cam.apply(scale(shot.lens.ray(x, y), z)));
            shot.pixel([x, y]).iter().zip(&mut rgb).for_each(|(c, sum)| *sum += u32::from(*c));
        }
    }
    let count = points.len();
    if count < 3 {
        return None;
    }
    let (center, radius) = if kind == EntityKind::Ball {
        // Only its near side was measured, and a round patch tells how big it is.
        let radius = (patch.len() as f32 / std::f32::consts::PI).sqrt() / shot.lens.f[0] * front;
        let radius = radius.clamp(VOXEL_M * 0.5, 0.2);
        // Half of the round patch is nearer than 0.7 radii before the middle, and half is not.
        (odom_from_cam.apply(scale(shot.lens.ray(middle[0], middle[1]), front + 0.7 * radius)), radius)
    } else {
        let mut center = scale(points.iter().fold([0.; 3], |sum, p| add(sum, *p)), 1. / count as f32);
        if kind == EntityKind::Person {
            // Only their front was measured.
            let away = [center[0] - odom_from_cam.pos[0], center[1] - odom_from_cam.pos[1], 0.];
            center = add(center, scale(away, TRUNK_M / away[0].hypot(away[1]).max(TRUNK_M)));
        }
        (center, 0.)
    };
    Some(Sighting { label, kind, score, points, center, radius, rgb: rgb.map(|sum| (sum / count as u32) as u8), head: None, torso: None })
}

/// Which of the body model's 70 points are the face, and which the trunk: shoulders and hips.
const FACE: [usize; 5] = [0, 1, 2, 3, 4];
const TRUNK: [usize; 4] = [5, 6, 9, 10];
/// How far the middle of a trunk is behind its front, m.
const TRUNK_M: f32 = 0.1;

/// The persons of a pose packet. Their size is known better than their distance.
fn read_bodies(shot: &Shot, view: &DepthFrame, answer: &[Vec<u8>]) -> Result<Vec<Sighting>, String> {
    let packet = read_json(answer.first().ok_or("the body model sent nothing")?)?;
    let people = packet.get("people").and_then(Value::as_arr).ok_or("the body model's answer names no people")?;
    let mut out = Vec::new();
    for person in people {
        let parts = (floats::<3>(person.get("cam_t")), person.get("focal").and_then(float).filter(|focal| *focal > 1.), person.get("kp3d").and_then(Value::as_arr));
        let (Some(at), Some(focal), Some(numbers)) = parts else { continue };
        let numbers: Option<Vec<f32>> = numbers.iter().map(float).collect();
        let Some(numbers) = numbers.filter(|numbers| numbers.len() >= 11 * 3) else { continue };
        // The model guesses a focal length, and the distance goes with it.
        let at = [at[0], at[1], at[2] * shot.lens.f[0] / focal];
        let points = numbers.as_chunks::<3>().0;
        let mean = |which: &[usize]| scale(which.iter().fold([0.; 3], |sum, i| add(sum, add(points[*i], at))), 1. / which.len() as f32);
        // Where the depth picture shows the trunk, it says how far that is.
        let trunk = mean(&TRUNK);
        let seen = shot.lens.project(trunk).map_or(0., |[x, y]| view.at(&shot.lens, x, y));
        let by = if seen > 0. && trunk[2] > 0.1 { (seen + TRUNK_M) / trunk[2] } else { 1. };
        let shift = scale(trunk, if (0.6..1.7).contains(&by) { by - 1. } else { 0. });
        let place = |p: Point| view.sensed.odom_from_cam.apply(add(p, shift));
        let points: Vec<_> = points.iter().map(|p| place(add(*p, at))).collect();
        let [head, trunk_at] = [mean(&FACE), trunk].map(place);
        let is_near = |p: &Point| length(sub(*p, view.sensed.odom_from_cam.pos)) < FARTHEST;
        if at[2] <= 0.1 || !points.iter().chain([&head, &trunk_at]).all(is_near) {
            continue;
        }
        let rgb = shot.lens.project(trunk).map_or([128; 3], |at| shot.pixel(at));
        out.push(Sighting { label: Label::of("person"), kind: EntityKind::Person, score: 0.9, points, center: trunk_at, radius: 0., rgb, head: Some(head), torso: Some(trunk_at) });
    }
    Ok(out)
}

/// What the duck looks for by itself, two of them with every new keyframe.
const STANDING: [&str; 8] = ["person", "ball", "chair", "table", "person", "box", "cup", "shoe"];
/// How much slower the depth comes while nothing happens.
const CALM: f64 = 4.;

#[derive(Clone, Copy, Default)]
struct LaneState {
    is_busy: bool,
    has_answered: bool,
    asked: Option<f64>,
    failures: u32,
}

/// What is asked next, and of which picture.
#[derive(Default)]
pub struct Perception {
    lanes: [LaneState; LANES],
    /// The newest picture that nobody has looked at.
    shot: Option<Arc<Shot>>,
    /// The newest picture whose depth is known.
    ready: Option<(Arc<Shot>, Arc<DepthFrame>)>,
    window: VecDeque<KeyShot>,
    has_new_view: bool,
    /// Standing questions that are due, and the next one.
    due: usize,
    next: usize,
    /// See [`Asked`].
    session_gen: u64,
    /// The newest ranges that a depth was asked for with. Each tell the scale of one picture: from the next
    /// one the same would be said again, as if it had been measured twice.
    anchored: Option<Instant>,
    now: f64,
}

impl Perception {
    pub fn offer(&mut self, shot: Arc<Shot>) {
        self.shot = Some(shot);
    }

    /// Another duck, another room.
    pub fn start_over(&mut self) {
        // Their threads are still busy with the old one's questions. How those went says nothing about this one.
        let lanes = self.lanes.map(|LaneState { is_busy, .. }| LaneState { is_busy, ..LaneState::default() });
        *self = Self { lanes, session_gen: self.session_gen + 1, anchored: self.anchored, now: self.now, ..Self::default() };
    }

    /// The lanes whose last question was answered, a bit for each.
    pub fn answered(&self) -> u8 {
        self.lanes.iter().enumerate().map(|(i, lane)| u8::from(lane.has_answered) << i).sum()
    }

    fn is_free(&self, lane: Lane, every: f64) -> bool {
        let state = &self.lanes[lane as usize];
        // A model that is not there is asked more and more seldom.
        let every = every.max(if state.failures == 0 { 0. } else { f64::from(1u32 << state.failures.min(6)) });
        !state.is_busy && state.asked.is_none_or(|asked| self.now - asked >= every)
    }

    fn ask(&mut self, question: Question, map: &DuckWorldMap, jobs: &mut Vec<Job>) {
        let state = &mut self.lanes[question.lane() as usize];
        (state.is_busy, state.asked) = (true, Some(self.now));
        jobs.push(Job { asked: Asked { session_gen: self.session_gen, scale_epoch: map.scale_epoch }, question });
    }

    /// `query` is what the duck looks for just now.
    pub fn plan(&mut self, now: f64, map: &DuckWorldMap, query: Option<Label>, jobs: &mut Vec<Job>) {
        self.now = now;
        let config = map.config;
        if let Some(shot) = &self.shot {
            let is_calm = query.is_none() && !map.wants_keyframe(&shot.sensed.odom_from_cam);
            if self.is_free(Lane::Depth, config.depth_every * if is_calm { CALM } else { 1. }) {
                if let Some(shot) = self.shot.take() {
                    let has_ranges = shot.sensed.ranged > self.anchored;
                    self.anchored = self.anchored.max(shot.sensed.ranged);
                    self.ask(Question::Depth { shot, width: config.depth_width, has_ranges, scale: map.depth_scale }, map, jobs);
                }
            }
        }
        if self.has_new_view && self.window.len() >= FEWEST_VIEWS.min(config.window) && self.is_free(Lane::Views, 0.) {
            for view in &mut self.window {
                if let Some(keyframe) = map.keyframes.iter().find(|keyframe| keyframe.id == view.id) {
                    view.world_from_cam = keyframe.world_from_cam;
                }
            }
            self.has_new_view = false;
            self.ask(Question::Views(self.window.iter().cloned().collect()), map, jobs);
        }
        let Some((shot, view)) = self.ready.clone() else { return };
        let is_new = |state: &LaneState| state.asked.is_none_or(|asked| view.sensed.at > asked - 2. * config.depth_every);
        if self.is_free(Lane::Segment, config.segment_every) && (query.is_some() || self.due > 0) && is_new(&self.lanes[Lane::Segment as usize]) {
            // What is looked for comes first, and every third time one of the others.
            let label = match query {
                Some(label) if self.due == 0 || self.next % 3 != 2 => {
                    self.next += usize::from(self.due > 0);
                    label
                }
                _ => {
                    (self.due, self.next) = (self.due.saturating_sub(1), self.next + 1);
                    Label::of(STANDING[self.next % STANDING.len()])
                }
            };
            self.ask(Question::Segment { shot: shot.clone(), view: view.clone(), label }, map, jobs);
        }
        let is_for_person = query.is_some_and(|label| EntityKind::of(label.as_str()) == EntityKind::Person);
        if is_for_person && self.is_free(Lane::Body, config.body_every) && is_new(&self.lanes[Lane::Body as usize]) {
            self.ask(Question::Body { shot, view }, map, jobs);
        }
    }

    pub fn learn(&mut self, answer: Answer, map: &mut DuckWorldMap) {
        let state = &mut self.lanes[answer.lane as usize];
        state.is_busy = false;
        if answer.asked.session_gen != self.session_gen {
            // It is about another room, and says nothing of how the model does in this one.
            return;
        }
        state.has_answered = answer.result.is_ok();
        state.failures = if answer.result.is_ok() { 0 } else { state.failures + 1 };
        let update = match answer.result {
            Ok(update) => update,
            Err(why) => {
                // Once for a row of failures.
                if state.failures == 1 {
                    makepad_widgets::log!("The duck's {:?} model gave no answer: {why}", answer.lane);
                }
                return;
            }
        };
        if let (WorldUpdate::Depth(view), Some(shot)) = (&update, answer.shot) {
            if map.is_outdated(view) {
                // The next picture has the new scale.
                return;
            }
            // First the keyframe: what is new in this picture belongs to it.
            if map.wants_keyframe(&view.sensed.odom_from_cam) {
                let keyframe = map.add_keyframe(&view.sensed.odom_from_cam, view.is_anchored);
                if self.window.len() >= map.config.window.max(1) {
                    self.window.pop_front();
                }
                self.window.push_back(KeyShot { id: keyframe.id, world_from_cam: keyframe.world_from_cam, shot: shot.clone(), view: view.clone() });
                (self.has_new_view, self.due) = (true, (self.due + 2).min(STANDING.len()));
            }
            self.ready = Some((shot, view.clone()));
        }
        map.apply(&update);
    }
}

/// The threads that ask, one for each model, so that a slow one holds up no other.
pub struct HubWorkers {
    lanes: [SyncSender<Job>; LANES],
    answers: Receiver<Answer>,
}

impl HubWorkers {
    pub fn spawn(spawner: &ThreadSpawner, hub: Arc<dyn VisionHub>, quit: Arc<AtomicBool>) -> Result<Self, SpawnError> {
        let (tell, answers) = channel();
        let start = |name: &str| {
            let (send, jobs) = sync_channel(1);
            let (hub, tell, quit) = (hub.clone(), tell.clone(), quit.clone());
            let options = ThreadOptions { name: Some(name.into()), ..Default::default() };
            spawner.spawn_worker(options, move || serve(&*hub, jobs, tell, &quit))?.detach();
            Ok(send)
        };
        let lanes = [start("duck-depth")?, start("duck-views")?, start("duck-segment")?, start("duck-body")?];
        Ok(Self { lanes, answers })
    }

    /// Hands a job to its thread. One that is not free gives the answer that there is none.
    pub fn send(&self, job: Job) -> Result<(), Answer> {
        let (lane, asked) = (job.question.lane(), job.asked);
        self.lanes[lane as usize].try_send(job).map_err(|_| Answer { lane, asked, shot: None, result: Err("its thread is not free".into()) })
    }

    pub fn take(&mut self) -> Option<Answer> {
        self.answers.try_recv().ok()
    }
}

/// Ends when the world's thread has dropped its side.
fn serve(hub: &dyn VisionHub, jobs: Receiver<Job>, tell: Sender<Answer>, quit: &AtomicBool) {
    while let Ok(job) = jobs.recv() {
        if quit.load(Ordering::Acquire) || tell.send(perform(job, hub, quit)).is_err() {
            return;
        }
        SignalToUI::set_ui_signal();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_picture_goes_to_another_machine() {
        let bases = ["https://192.0.2.7:8123", "https://127.0.0.1:8124", "http://localhost:8123", "http://[::1]:8123", "https://127.0.0.1.example.org:8123"].map(String::from);
        let mut asked = at_home(bases);
        asked.sort();
        assert_eq!(asked, ["http://[::1]:8123", "https://127.0.0.1:8124"]);
        let sent = kept_here(GenerateRequestJson { route: Some("fleet".into()), route_domain: Some("depth".into()), ..ask(DEPTH_MODEL, &[1], None) });
        assert!(sent.route.is_none() && sent.route_domain.is_none() && sent.memory_only == Some(true));
    }

    #[test]
    fn no_picture_beyond_4k_is_decoded() {
        let check = |width: u32, height: u32| {
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            [width, height].iter().for_each(|side| png.extend(side.to_be_bytes()));
            png.extend([8, 0]);
            check_grey(&png, &Lens::of_field(width as usize, height as usize, 52.))
        };
        assert_eq!((check(3840, 2160), check(2160, 3840)), (Ok(false), Ok(false)));
        for (width, height) in [(3840, 2161), (3841, 2160), (u32::MAX, 1), (u32::MAX, u32::MAX)] {
            assert!(check(width, height).unwrap_err().contains("pixels"), "{width}×{height}");
        }
    }

    #[test]
    fn another_room_starts_without_the_failures_of_the_last() {
        let mut perception = Perception { now: 50., ..Perception::default() };
        perception.lanes = [LaneState { is_busy: false, has_answered: true, asked: Some(49.), failures: 6 }; LANES];
        perception.lanes[Lane::Views as usize].is_busy = true;
        assert!(!perception.is_free(Lane::Depth, 0.) && perception.answered() == 0b1111);
        perception.start_over();
        assert_eq!(perception.answered(), 0);
        for (lane, _) in Lane::ALL {
            let state = perception.lanes[lane as usize];
            assert_eq!((state.failures, state.asked), (0, None));
            // Its thread still has the old question.
            assert_eq!(perception.is_free(lane, 9.), lane != Lane::Views);
        }
    }
}
