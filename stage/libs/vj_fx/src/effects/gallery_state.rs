//! The effect gallery's settings, kept across runs in a small text file.
//!
//! The effect gallery (`examples/effect_gallery.rs`) remembers the picture
//! in each input slot here: slot A, what input 0 shows (a transition's deck
//! A), and slot B, a transition's deck B. The file is
//! `local/vjfx/gallery.txt` under the makepad workspace root
//! ([`state_path`]; the `/local` folder is git-ignored), made on the first
//! save: the comment lines of [`HEADER`], then one line a setting, its key,
//! white space and its value (`slot_a C:/Pictures/deck a.jpg`). The value
//! runs to the end of the line, so a path with spaces in it reads back
//! whole.
//!
//! The keys: `slot_a` and `slot_b` (a picture's path), `lane` (a lane's
//! name) and `sort_by_rating` (`true` or `false`). A line that does not
//! read (an unknown key, a key with no value, a `sort_by_rating` that is
//! neither) is left out when the file loads, and the rest still load; a
//! missing file is the defaults, nothing remembered.
//!
//! Pure: no `Cx`, so a host that only plays effects never touches it.

use std::io;
use std::path::{Path, PathBuf};

/// The settings file's name, in the workspace's `local/vjfx/` folder.
pub const FILE_NAME: &str = "gallery.txt";

/// The comment lines a saved file starts with.
pub const HEADER: &str = "\
# The effect gallery's settings (libs/vj_fx/examples/effect_gallery.rs):
# one line a setting, its key and its value. slot_a and slot_b are the
# pictures in the input slots (SLOT A, SLOT B; STAND-INS clears them).
# Written by the gallery when a slot is picked or cleared.
";

/// What the gallery remembers between runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GalleryState {
    /// Slot A's picture: input 0 of every shown effect, a transition's
    /// deck A. `None`: the stand-ins.
    pub slot_a: Option<PathBuf>,
    /// Slot B's picture: a transition's deck B. `None`: the stand-in.
    pub slot_b: Option<PathBuf>,
    /// The lit lane's name, `None` when no lane is lit.
    pub lane: Option<String>,
    /// BY RATING on.
    pub sort_by_rating: bool,
}

/// The settings file under the makepad workspace root `workspace_root`:
/// `local/vjfx/gallery.txt`.
pub fn state_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join("local").join("vjfx").join(FILE_NAME)
}

/// A value its line reads back as: not empty, no white space at an end
/// (the line's reader trims it), no line break.
fn reads_back(value: &str) -> bool {
    !value.is_empty() && value.trim() == value && !value.contains(['\r', '\n'])
}

impl GalleryState {
    /// The settings at `path`; a missing (or unreadable) file is the
    /// defaults.
    pub fn load(path: &Path) -> GalleryState {
        match std::fs::read(path) {
            Ok(bytes) => GalleryState::parse(&String::from_utf8_lossy(&bytes)),
            Err(_) => GalleryState::default(),
        }
    }

    /// The settings a file's text holds: every line but the comments and
    /// the blank ones is a key, white space, and a value running to the end
    /// of the line (trimmed); a line that does not read is left out (a
    /// later line for a key wins).
    fn parse(text: &str) -> GalleryState {
        let mut state = GalleryState::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once(char::is_whitespace) else { continue };
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match key {
                "slot_a" => state.slot_a = Some(PathBuf::from(value)),
                "slot_b" => state.slot_b = Some(PathBuf::from(value)),
                "lane" => state.lane = Some(value.to_string()),
                "sort_by_rating" => match value {
                    "true" => state.sort_by_rating = true,
                    "false" => state.sort_by_rating = false,
                    _ => {}
                },
                _ => {}
            }
        }
        state
    }

    /// The file's text: [`HEADER`], then a line a setting that is set
    /// (`sort_by_rating` always), each ending in a bare line feed. A path
    /// or name its line would not read back as (not UTF-8, white space at
    /// an end, a line break) is left out.
    fn to_text(&self) -> String {
        let mut text = String::from(HEADER);
        let mut line = |key: &str, value: Option<&str>| {
            if let Some(value) = value.filter(|v| reads_back(v)) {
                text.push_str(&format!("{key} {value}\n"));
            }
        };
        line("slot_a", self.slot_a.as_deref().and_then(Path::to_str));
        line("slot_b", self.slot_b.as_deref().and_then(Path::to_str));
        line("lane", self.lane.as_deref());
        line("sort_by_rating", Some(if self.sort_by_rating { "true" } else { "false" }));
        text
    }

    /// Write the settings to `path`, making its folder first (the first
    /// save makes `local/vjfx/`).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder of the system's temp directory for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vjfx_gallery_state_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Before the first save there is no file, and it loads as the
    /// defaults: no slot picture, no lane, BY RATING off.
    #[test]
    fn a_missing_file_is_the_defaults() {
        let dir = scratch("missing");
        let path = state_path(&dir);
        assert!(!path.exists());
        let loaded = GalleryState::load(&path);
        assert_eq!(loaded, GalleryState::default());
        assert_eq!(loaded.slot_a, None);
        assert_eq!(loaded.slot_b, None);
        assert_eq!(loaded.lane, None);
        assert!(!loaded.sort_by_rating);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Settings saved and loaded again are the settings saved; the first
    /// save makes the `local/vjfx/` folder; a path with spaces in it comes
    /// back whole; the defaults round trip too.
    #[test]
    fn settings_round_trip_through_the_file() {
        let dir = scratch("round_trip");
        let path = state_path(&dir);
        let state = GalleryState {
            slot_a: Some(PathBuf::from("C:/My Pictures/deck a.jpg")),
            slot_b: Some(PathBuf::from("C:/Windows/Web/Wallpaper/Spotlight/img14.jpg")),
            lane: Some("TRANSITION".to_string()),
            sort_by_rating: true,
        };
        state.save(&path).unwrap();
        assert!(path.exists(), "the first save makes local/vjfx/");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(HEADER), "{text}");
        assert!(text.contains("slot_a C:/My Pictures/deck a.jpg\n"), "{text}");
        let loaded = GalleryState::load(&path);
        assert_eq!(loaded, state);
        assert_eq!(loaded.slot_a.as_deref(), Some(Path::new("C:/My Pictures/deck a.jpg")));
        GalleryState::default().save(&path).unwrap();
        assert_eq!(GalleryState::load(&path), GalleryState::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line that does not read is left out and the others still load:
    /// an unknown key, a key with no value, a `sort_by_rating` that is not
    /// `true` or `false`. Comments, blank lines, leading white space and a
    /// carriage return before the line end read; a path keeps its spaces.
    #[test]
    fn a_line_with_an_unknown_key_is_skipped() {
        let dir = scratch("unknown");
        let path = state_path(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "# a comment\r\n\
             zoom 2.0\r\n\
             slot_a   C:/My Pictures/a b.jpg  \r\n\
             slot_b\r\n\
             sort_by_rating maybe\r\n\
             \r\n\
             \x20 lane GENERATIVE\r\n\
             colour #x3a7bd5\n",
        )
        .unwrap();
        let loaded = GalleryState::load(&path);
        let want = GalleryState {
            slot_a: Some(PathBuf::from("C:/My Pictures/a b.jpg")),
            slot_b: None,
            lane: Some("GENERATIVE".to_string()),
            sort_by_rating: false,
        };
        assert_eq!(loaded, want);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
