//! Document storage. Disk access and conversion share one ordered worker so
//! a slow export can never race another save to the same destination.
pub mod html;
pub mod markdown;
pub mod pdf;
pub mod plain;
pub mod rtf;

use crate::doc::{BlockKind, ImageBlock, WriteDoc};
use makepad_widgets::{Cx, SignalToUI, makepad_platform::{clipboard_read::ClipboardImage, thread::ThreadOptions}};
use std::{
    collections::{hash_map::DefaultHasher, VecDeque},
    fs::{self, OpenOptions},
    hash::Hasher,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, mpsc::{self, Receiver, SyncSender, TrySendError}},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format { Html, Markdown, Rtf, Text }

impl Format {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "html" | "htm" => Some(Self::Html),
            "md" | "markdown" => Some(Self::Markdown),
            "rtf" => Some(Self::Rtf),
            "txt" => Some(Self::Text),
            _ => None,
        }
    }

    pub fn decode(self, text: &str) -> WriteDoc {
        match self {
            Self::Html => html::decode(text),
            Self::Markdown => markdown::decode(text),
            Self::Rtf => rtf::decode(text),
            Self::Text => plain::decode(text),
        }
    }

    pub fn encode(self, doc: &WriteDoc) -> String {
        match self {
            Self::Html => html::encode(doc),
            Self::Markdown => markdown::encode(doc),
            Self::Rtf => rtf::encode(doc),
            Self::Text => plain::encode(doc),
        }
    }
}

/// The document as PDF on paper of this size in points, keeping its margins:
/// what Print shows and sends.
pub fn print_pdf(doc: &WriteDoc, title: &str, root: &Path, width_pt: f32, height_pt: f32) -> Vec<u8> {
    let mut doc = doc.snapshot();
    doc.page.width_pt = width_pt;
    doc.page.height_pt = height_pt;
    pdf::encode(&doc, title, root)
}

pub fn documents() -> PathBuf {
    std::env::var_os("MAKEPAD_TEST_HOME").filter(|p| Path::new(p).is_absolute())
        .or_else(|| std::env::var_os("HOME")).or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/home"))
        .join("Documents")
}

pub fn image_path(path: &Path) -> bool {
    matches!(path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "svg")
}

pub enum Picture {
    File(PathBuf),
    Paste(ClipboardImage),
}

pub enum Job {
    List,
    Open(PathBuf),
    Save { path: PathBuf, root: PathBuf, doc: Arc<WriteDoc>, export: bool },
    Insert { root: PathBuf, before: usize, picture: Picture },
}

pub enum Reply {
    Files(Vec<PathBuf>),
    Opened(PathBuf, WriteDoc),
    Saved(PathBuf, u64),
    Exported(PathBuf),
    Inserted(usize, ImageBlock),
}

pub enum Operation { Open, Save, Other }

fn new_file(folder: &Path, stem: &str, ext: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    for n in 1u64.. {
        let path = folder.join(format!("{stem}-{n}.{ext}"));
        let mut file = match OpenOptions::new().create_new(true).write(true).open(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            result => result?,
        };
        if let Err(e) = file.write_all(bytes).and_then(|_| file.flush()) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        return Ok(path);
    }
    unreachable!()
}

fn asset(root: &Path, bytes: &[u8], ext: &str) -> Result<String, String> {
    let dir = root.join(".write_assets");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if !dir.canonicalize().map_err(|e| e.to_string())?.starts_with(root.canonicalize().map_err(|e| e.to_string())?) {
        return Err("The assets folder points outside the document folder".into());
    }
    // Saving into a different folder must preserve the original references
    // for undo. Reuse an identical local copy on subsequent saves.
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    let stem = format!("image-{:016x}", hash.finish());
    let first = dir.join(format!("{stem}-1.{ext}"));
    let path = if makepad_widgets::makepad_draw::image_cache::read_image_file_within(root, &first)
        .is_ok_and(|stored| stored == bytes) {
        first
    } else {
        new_file(&dir, &stem, ext, bytes).map_err(|e| e.to_string())?
    };
    Ok(format!(".write_assets/{}", path.file_name().unwrap().to_string_lossy()))
}

fn import(root: &Path, picture: Picture) -> Result<ImageBlock, String> {
    let (data, ext, alt) = match picture {
        Picture::File(path) if image_path(&path) => {
            let bytes = makepad_widgets::makepad_draw::image_cache::read_image_file(&path).map_err(|e| e.to_string())?;
            (Arc::new(bytes), path.extension().unwrap().to_string_lossy().to_ascii_lowercase(),
                path.file_stem().unwrap_or_default().to_string_lossy().into_owned())
        }
        Picture::File(_) => return Err("Choose a PNG, JPEG, WebP or SVG image".into()),
        Picture::Paste(image) => {
            let bytes = match image {
                ClipboardImage::Png(bytes) => bytes,
                ClipboardImage::Rgba { width, height, rgba } => Arc::new(Cx::encode_rgba_as_png(width, height, &rgba)?),
            };
            (bytes, "png".into(), "Pasted image".into())
        }
    };
    let src = asset(root, &data, &ext)?;
    Ok(ImageBlock { src, alt, width_frac: 0.6, caption: Vec::new() })
}

fn format(path: &Path) -> Result<Format, String> {
    Format::from_path(path).ok_or_else(|| "Choose a .html, .md, .rtf or .txt file".into())
}

impl Job {
    fn run(self) -> Result<Reply, String> {
        match self {
            Self::List => {
                let folder = documents();
                fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                let mut files: Vec<_> = fs::read_dir(folder).map_err(|e| e.to_string())?
                    .flatten().filter_map(|entry| {
                        let path = entry.path();
                        Format::from_path(&path)?;
                        let info = entry.metadata().ok()?;
                        info.is_file().then(|| (info.modified().ok(), path))
                    }).collect();
                files.sort_unstable_by(|a, b| b.0.cmp(&a.0));
                Ok(Reply::Files(files.into_iter().map(|(_, p)| p).collect()))
            }
            Self::Open(path) => {
                let fmt = format(&path)?;
                if fmt == Format::Rtf {
                    let bytes = fs::read(&path).map_err(|e| e.to_string())?;
                    return Ok(Reply::Opened(path, rtf::decode_bytes(&bytes)));
                }
                let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
                Ok(Reply::Opened(path, fmt.decode(text.trim_start_matches('\u{feff}'))))
            }
            Self::Save { path, root, doc, export } => {
                let parent = path.parent().unwrap_or(Path::new("."));
                let bytes = if export {
                    pdf::encode(&doc, &path.file_stem().unwrap_or_default().to_string_lossy(), &root)
                } else {
                    let fmt = format(&path)?;
                    let mut copy;
                    let content = if parent != root && matches!(fmt, Format::Html | Format::Markdown) {
                        copy = doc.snapshot();
                        for block in &mut copy.blocks {
                            if let BlockKind::Image(img) = &mut block.kind {
                                let src = root.join(&img.src);
                                if !image_path(&src) { continue }
                                let Ok(bytes) = makepad_widgets::makepad_draw::image_cache::read_image_file_within(&root, &src) else { continue };
                                img.src = asset(parent, &bytes, src.extension().unwrap().to_str().unwrap())?;
                            }
                        }
                        &copy
                    } else { doc.as_ref() };
                    fmt.encode(content).into_bytes()
                };
                let tmp = new_file(parent, ".write", "tmp", &bytes).map_err(|e| e.to_string())?;
                if let Err(e) = fs::rename(&tmp, &path) {
                    let _ = fs::remove_file(tmp);
                    return Err(e.to_string());
                }
                Ok(if export { Reply::Exported(path) } else { Reply::Saved(path, doc.state_id()) })
            }
            Self::Insert { root, before, picture } => Ok(Reply::Inserted(before, import(&root, picture)?)),
        }
    }
}

pub struct Worker {
    tx: SyncSender<Job>,
    rx: Receiver<Result<Reply, (Operation, String)>>,
    pending: VecDeque<Job>,
}

impl Worker {
    pub fn start(cx: &mut Cx) -> Result<Self, String> {
        let (tx, jobs) = mpsc::sync_channel::<Job>(1);
        let (out, rx) = mpsc::sync_channel(1);
        cx.thread_spawner().spawn_worker(ThreadOptions { name: Some("document-files".into()), ..Default::default() }, move || {
            // Listing and saving report any access errors when the folder is used.
            let _ = fs::create_dir_all(documents());
            for job in jobs {
                let operation = match job {
                    Job::Open(_) => Operation::Open,
                    Job::Save { .. } => Operation::Save,
                    _ => Operation::Other,
                };
                if out.send(job.run().map_err(|e| (operation, e))).is_err() { break }
                SignalToUI::set_ui_signal();
            }
        }).map_err(|e| e.to_string())?.detach();
        Ok(Self { tx, rx, pending: VecDeque::new() })
    }

    fn flush(&mut self) -> Result<(), String> {
        while let Some(job) = self.pending.pop_front() {
            match self.tx.try_send(job) {
                Ok(()) => {}
                Err(TrySendError::Full(job)) => {
                    self.pending.push_front(job);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => return Err("Document worker stopped".into()),
            }
        }
        Ok(())
    }

    pub fn submit(&mut self, job: Job) -> Result<(), String> {
        self.pending.push_back(job);
        self.flush()
    }

    pub fn take(&mut self) -> Option<Result<Reply, (Operation, String)>> {
        let reply = self.rx.try_recv().ok()?;
        Some(self.flush().map_err(|e| (Operation::Other, e)).and(reply))
    }
}
