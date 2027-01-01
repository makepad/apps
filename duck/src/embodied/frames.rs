//! The pictures that an agent was given: a few files that only the operator's own programs may read, the oldest gone as
//! soon as there are more, and all of them gone with the agent.
use crate::ai::vision::encode_within;
use crate::home::store::{is_folder, save_bytes};
use crate::scene::Picture;
use std::io::ErrorKind;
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

/// The number of one of these pictures, or of the beginning of one.
fn number_of(name: &str) -> Option<u64> {
    let name = name.strip_prefix('.').and_then(|name| name.strip_suffix(".new")).unwrap_or(name);
    name.strip_prefix("frame_")?.strip_suffix(".png").filter(|seq| seq.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
}

/// Removes those of the pictures in the folder that are such. Nothing behind a link, and no link.
fn remove(dir: &Path, is_such: impl Fn(u64) -> bool) -> Result<(), String> {
    if !is_folder(dir) {
        return Ok(());
    }
    let mut out = Ok(());
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let is_ours = entry.file_name().to_str().and_then(number_of).is_some_and(&is_such) && entry.file_type().is_ok_and(|of| of.is_file());
        if let Some(e) = is_ours.then(|| std::fs::remove_file(entry.path()).err()).flatten().filter(|e| e.kind() != ErrorKind::NotFound) {
            out = Err(e.to_string());
        }
    }
    out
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
        // What cannot be removed now is tried again with the next one.
        let _ = remove(&self.dir, |_| true);
    }

    pub fn slot(&mut self) -> FrameSlot {
        self.last += 1;
        FrameSlot { dir: self.dir.clone(), seq: self.last, is_open: self.is_open.clone() }
    }
}

impl Drop for FrameRing {
    fn drop(&mut self) {
        // A closed one has no pictures; those in the folder may be another one's.
        if self.is_open.load(Ordering::SeqCst) {
            self.clear();
        }
    }
}

impl FrameSlot {
    /// Slow: not for the screen's thread.
    pub fn write(self, picture: Picture, longest: usize) -> Result<PathBuf, String> {
        self.write_made(|| encode_within(picture, longest))
    }

    fn write_made(self, make: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<PathBuf, String> {
        let over = || Err("nobody may see it any more".into());
        if !self.is_open.load(Ordering::SeqCst) {
            return over();
        }
        let png = make()?;
        // That took its time.
        if !self.is_open.load(Ordering::SeqCst) {
            return over();
        }
        // By their numbers, as some were never written. Without room for it there is no new one.
        remove(&self.dir, |seq| seq.saturating_add(SLOTS) <= self.seq)?;
        save_bytes(&self.dir, &format!("frame_{}.png", self.seq), &png)?;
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
        drop(ring);
        assert_eq!(names(), ["frame_x.png", "note.txt"], "they go with the ring");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_picture_that_is_not_written_leaves_no_file_and_takes_no_place() {
        let dir = std::env::temp_dir().join(format!("duck-frames-lost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ring = FrameRing::new(dir.clone());
        ring.open();
        // The agent goes while the picture is made.
        let slot = ring.slot();
        assert!(slot.write_made(|| { ring.clear(); Ok(vec![1]) }).is_err() && !dir.exists(), "not even the folder");
        ring.open();
        for i in 0..4 * SLOTS {
            let made = ring.slot().write_made(|| if i % 3 == 1 { Err("lost".into()) } else { Ok(vec![1]) });
            assert_eq!(made.is_err(), i % 3 == 1);
            assert!(std::fs::read_dir(&dir).unwrap().count() as u64 <= SLOTS, "{i}");
        }
        drop(ring);
        std::fs::remove_dir(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_written_or_removed_behind_a_link() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let base = std::env::temp_dir().join(format!("duck-frames-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (real, linked) = (base.join("real"), base.join("linked"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(real.join("frame_1.png"), "theirs").unwrap();
        symlink(&real, &linked).unwrap();
        let mut ring = FrameRing::new(linked);
        ring.open();
        assert!((0..SLOTS + 2).all(|_| ring.slot().write_made(|| Ok(vec![1])).is_err()));
        drop(ring);
        assert_eq!((std::fs::read_dir(&real).unwrap().count(), std::fs::read(real.join("frame_1.png")).unwrap()), (1, b"theirs".to_vec()));
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o755);
        // A link among the pictures is not one of them.
        symlink(base.join("note"), real.join("frame_2.png")).unwrap();
        FrameRing::new(real.clone()).clear();
        assert!(!real.join("frame_1.png").exists() && std::fs::symlink_metadata(real.join("frame_2.png")).is_ok());
        std::fs::remove_dir_all(base).unwrap();
    }
}
