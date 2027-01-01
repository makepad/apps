//! The pictures that an agent was given: a few files that only the operator's own programs may read, the oldest gone as
//! soon as there are more, and all of them gone with the agent.
use crate::ai::vision::encode_within;
use crate::home::store::save_bytes;
use crate::scene::Picture;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const SLOTS: u64 = 8;

/// Closed until an agent is let in.
pub struct FrameRing {
    dir: PathBuf,
    last: u64,
    /// Of this opening alone: who writes for an older one sees that it is over.
    is_open: Arc<AtomicBool>,
}

/// Where the next picture goes, for a thread that has the time to write it.
pub struct FrameSlot {
    dir: PathBuf,
    pub seq: u64,
    is_open: Arc<AtomicBool>,
}

fn path(dir: &Path, seq: u64) -> PathBuf {
    dir.join(format!("frame_{seq}.png"))
}

/// Whether the file is one of these pictures, or the beginning of one.
fn is_frame(name: &str) -> bool {
    let name = name.strip_prefix('.').and_then(|name| name.strip_suffix(".new")).unwrap_or(name);
    name.strip_prefix("frame_").and_then(|name| name.strip_suffix(".png")).is_some_and(|seq| !seq.is_empty() && seq.bytes().all(|b| b.is_ascii_digit()))
}

impl FrameRing {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, last: 0, is_open: Arc::default() }
    }

    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn open(&mut self) {
        self.clear();
        self.is_open = Arc::new(AtomicBool::new(true));
    }

    /// Ends it and removes every picture, also those that a crash has left.
    pub fn clear(&mut self) {
        self.is_open.store(false, Ordering::SeqCst);
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(is_frame) {
                // One that is gone already is as well.
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    pub fn slot(&mut self) -> FrameSlot {
        self.last += 1;
        FrameSlot { dir: self.dir.clone(), seq: self.last, is_open: self.is_open.clone() }
    }
}

impl FrameSlot {
    /// Slow: not for the screen's thread.
    pub fn write(self, picture: Picture, longest: usize) -> Result<PathBuf, String> {
        let over = || Err("nobody may see it any more".into());
        if !self.is_open.load(Ordering::SeqCst) {
            return over();
        }
        let png = encode_within(picture, longest)?;
        save_bytes(&self.dir, &format!("frame_{}.png", self.seq), &png)?;
        if let Some(old) = self.seq.checked_sub(SLOTS) {
            let _ = std::fs::remove_file(path(&self.dir, old));
        }
        let path = path(&self.dir, self.seq);
        // Closed meanwhile: whoever closed it may have looked before this file was there.
        if !self.is_open.load(Ordering::SeqCst) {
            let _ = std::fs::remove_file(&path);
            return over();
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_pictures_are_kept_for_the_operator_alone_and_none_when_it_is_over() {
        let dir = std::env::temp_dir().join(format!("duck-frames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let picture = || Picture { width: 8, height: 4, rgba: vec![90; 8 * 4 * 4] };
        let names = || { let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect(); names.sort(); names };
        let mut ring = FrameRing::new(dir.clone());
        assert!(ring.slot().write(picture(), 640).is_err() && !dir.exists(), "nobody was let in");
        ring.open();
        let paths: Vec<_> = (0..SLOTS + 3).map(|_| ring.slot().write(picture(), 640).unwrap()).collect();
        assert_eq!(names().len() as u64, SLOTS);
        assert!(!paths[2].exists() && paths[3..].iter().all(|path| path.exists()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(paths[3..].iter().all(|path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777 == 0o600));
            assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        // A picture is still being written when it ends, and a crash has left half of one. Other files are not ours.
        let late = ring.slot();
        for name in [".frame_900.png.new", "frame_x.png", "note.txt"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        ring.clear();
        assert_eq!(names(), ["frame_x.png", "note.txt"]);
        assert!(late.write(picture(), 640).is_err());
        let late = ring.slot();
        ring.open();
        assert!(late.write(picture(), 640).is_err() && ring.slot().write(picture(), 640).is_ok(), "the next agent does not get the last one's");
        ring.clear();
        assert_eq!(names(), ["frame_x.png", "note.txt"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
