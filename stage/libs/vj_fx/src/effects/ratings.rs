//! How each effect document is rated, one to five, kept in a table beside
//! the documents.
//!
//! The effect gallery (`examples/effect_gallery.rs`) rates the shown
//! document from the keyboard and writes the table on every change, so a
//! rating outlives the run and travels with the library. The table is the
//! documents' folder's `ratings.txt` ([`ratings_path`]; the workspace's
//! `resources/effects/ratings.txt` for the bundled library): the comment
//! lines of [`HEADER`], then one line a rated document, its file stem and
//! its rating (`189_vortex 4`), sorted by stem. An unrated document has no
//! line.
//!
//! A line that does not read (no rating, a rating outside one to five, a
//! word where the number goes or after it) is left out when the table
//! loads, and the rest still load.
//!
//! Pure: no `Cx`, so a host that only plays effects never touches it.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The table's file name, in the documents' folder.
pub const FILE_NAME: &str = "ratings.txt";

/// The comment lines a saved table starts with; a table with no rating is
/// exactly these.
pub const HEADER: &str = "\
# How each effect document is rated, one to five, in the effect gallery
# (libs/vj_fx/examples/effect_gallery.rs: keys 1 to 5 rate the shown
# document, 0 clears its rating): one line a rated document, its file stem
# and its rating, sorted by stem; an unrated document has no line. Written
# by the gallery on every change.
";

/// The ratings a table holds, by document stem.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ratings {
    by_stem: BTreeMap<String, u8>,
}

/// The ratings a table can hold.
const RANGE: std::ops::RangeInclusive<u8> = 1..=5;

/// The ratings table of the documents in `docs_dir`.
pub fn ratings_path(docs_dir: &Path) -> PathBuf {
    docs_dir.join(FILE_NAME)
}

impl Ratings {
    /// The table at `path`; a missing (or unreadable) file is no ratings.
    pub fn load(path: &Path) -> Ratings {
        match std::fs::read(path) {
            Ok(bytes) => Ratings::parse(&String::from_utf8_lossy(&bytes)),
            Err(_) => Ratings::default(),
        }
    }

    /// The ratings a table's text holds: every line but the comments and
    /// the blank ones is a stem, white space, and a rating one to five; a
    /// line that is not is left out (a later line for a stem wins).
    fn parse(text: &str) -> Ratings {
        let mut by_stem = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((stem, rating)) = line.rsplit_once(char::is_whitespace) else { continue };
            let stem = stem.trim_end();
            let Ok(rating) = rating.parse::<u8>() else { continue };
            if stem.is_empty() || !RANGE.contains(&rating) {
                continue;
            }
            by_stem.insert(stem.to_string(), rating);
        }
        Ratings { by_stem }
    }

    /// The table's text: [`HEADER`], then `stem rating` a rated document,
    /// sorted by stem, each line ending in a bare line feed.
    fn to_text(&self) -> String {
        let mut text = String::from(HEADER);
        for (stem, rating) in &self.by_stem {
            text.push_str(&format!("{stem} {rating}\n"));
        }
        text
    }

    /// Write the table to `path`: [`HEADER`], then a line a rated
    /// document, sorted by stem.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        std::fs::write(path, self.to_text())
    }

    /// The rating of the document `stem`, one to five, `None` unrated.
    pub fn get(&self, stem: &str) -> Option<u8> {
        self.by_stem.get(stem).copied()
    }

    /// Rate the document `stem`, `None` to clear its rating. A rating the
    /// table cannot hold (outside one to five) clears it too, and a stem
    /// its line would not read back as (empty, white space at an end, a
    /// line break, a leading `#`) is never rated.
    pub fn set(&mut self, stem: &str, rating: Option<u8>) {
        let reads_back =
            !stem.is_empty() && stem.trim() == stem && !stem.starts_with('#') && !stem.contains(['\r', '\n']);
        match rating.filter(|r| RANGE.contains(r)) {
            Some(rating) if reads_back => {
                self.by_stem.insert(stem.to_string(), rating);
            }
            _ => {
                self.by_stem.remove(stem);
            }
        }
    }
}

/// Five stars, as many filled as the rating: `★★★☆☆` for three, all
/// hollow unrated.
pub fn stars(rating: Option<u8>) -> String {
    let filled = rating.filter(|r| RANGE.contains(r)).unwrap_or(0) as usize;
    let mut text = "★".repeat(filled);
    text.push_str(&"☆".repeat(*RANGE.end() as usize - filled));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder of the system's temp directory for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vjfx_ratings_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Ratings set, saved beside the documents and loaded again are the
    /// ratings set; before the first save the table is not there and
    /// loads empty.
    #[test]
    fn ratings_round_trip_through_the_table() {
        let dir = scratch("round_trip");
        let path = ratings_path(&dir);
        assert_eq!(path, dir.join("ratings.txt"));
        assert_eq!(Ratings::load(&path), Ratings::default(), "no table yet: no ratings");
        let mut ratings = Ratings::default();
        ratings.set("189_vortex", Some(4));
        ratings.set("01_fireworks", Some(1));
        ratings.set("402_badge_units", Some(5));
        ratings.save(&path).unwrap();
        let loaded = Ratings::load(&path);
        assert_eq!(loaded, ratings);
        assert_eq!(loaded.get("189_vortex"), Some(4));
        assert_eq!(loaded.get("01_fireworks"), Some(1));
        assert_eq!(loaded.get("402_badge_units"), Some(5));
        assert_eq!(loaded.get("12_wormhole"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On disk: the header, then a line a rated document, sorted by stem
    /// whatever order they were rated in; no rating is the header alone.
    #[test]
    fn save_writes_the_header_then_lines_sorted_by_stem() {
        let dir = scratch("sorted");
        let path = ratings_path(&dir);
        let mut ratings = Ratings::default();
        ratings.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), HEADER);
        ratings.set("402_badge_units", Some(5));
        ratings.set("01_fireworks", Some(1));
        ratings.set("189_vortex", Some(4));
        ratings.save(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{HEADER}01_fireworks 1\n189_vortex 4\n402_badge_units 5\n")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line that does not read is left out and the others still load:
    /// no rating, a rating outside one to five, a word where the number
    /// goes, a word after it. Comments, blank lines and a carriage return
    /// before the line end read.
    #[test]
    fn a_malformed_line_is_skipped() {
        let dir = scratch("malformed");
        let path = ratings_path(&dir);
        std::fs::write(
            &path,
            "# a comment\n189_vortex 4\nno_rating\n01_fireworks 0\n02_particle_tunnel 6\n\
             04_galaxy four\n09_synthwave 3 extra\n\n12_wormhole 2\r\n",
        )
        .unwrap();
        let loaded = Ratings::load(&path);
        let mut want = Ratings::default();
        want.set("189_vortex", Some(4));
        want.set("12_wormhole", Some(2));
        assert_eq!(loaded, want);
        for stem in ["no_rating", "01_fireworks", "02_particle_tunnel", "04_galaxy", "09_synthwave"] {
            assert_eq!(loaded.get(stem), None, "{stem}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `None` takes a document's line out of the table and leaves the
    /// others; a rating the table cannot hold (outside one to five) clears
    /// it too.
    #[test]
    fn set_none_removes_the_rating() {
        let dir = scratch("remove");
        let path = ratings_path(&dir);
        let mut ratings = Ratings::default();
        ratings.set("189_vortex", Some(4));
        ratings.set("01_fireworks", Some(2));
        ratings.set("189_vortex", None);
        assert_eq!(ratings.get("189_vortex"), None);
        assert_eq!(ratings.get("01_fireworks"), Some(2));
        ratings.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{HEADER}01_fireworks 2\n"));
        assert_eq!(Ratings::load(&path), ratings);
        ratings.set("01_fireworks", Some(0));
        assert_eq!(ratings.get("01_fireworks"), None);
        ratings.set("01_fireworks", Some(6));
        assert_eq!(ratings, Ratings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The header's stars: the rating filled, the rest hollow.
    #[test]
    fn stars_fill_the_rating() {
        assert_eq!(stars(None), "☆☆☆☆☆");
        assert_eq!(stars(Some(1)), "★☆☆☆☆");
        assert_eq!(stars(Some(4)), "★★★★☆");
        assert_eq!(stars(Some(5)), "★★★★★");
    }
}
