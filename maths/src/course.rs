//! Courses: chapters in stages, each chapter a `.maths` file. One comes with the app, any folder of files is another.

use crate::steps;
use std::borrow::Cow;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    /// Its file below the course's folder, with `/` between the parts.
    pub file: String,
    pub title: String,
    pub source: Arc<str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    /// Its folder, empty for files at the top.
    pub folder: String,
    pub title: String,
    pub chapters: Vec<Chapter>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    /// What its progress is kept under.
    pub key: String,
    pub title: String,
    pub stages: Vec<Stage>,
    /// Where it lies, if new lessons can be added.
    #[cfg(not(target_arch = "wasm32"))]
    pub folder: Option<PathBuf>,
}

macro_rules! chapters {
    ($($file:literal)*) => { &[$(($file, include_str!(concat!("../resources/course/", $file)))),*] };
}

/// The files of the course that comes with the app.
const FRONTIER: &[(&str, &str)] = chapters! {
    "0_high_school_bridge/01_numbers_that_turn.maths"
    "0_high_school_bridge/02_sums_and_their_walls.maths"
    "0_high_school_bridge/03_primes_and_logarithms.maths"
    "1_linear_algebra/01_matrices_as_warps.maths"
    "1_linear_algebra/02_rank_and_nullspace.maths"
    "1_linear_algebra/03_eigenvalues_and_dynamics.maths"
    "1_linear_algebra/04_least_squares.maths"
    "1_linear_algebra/05_singular_values.maths"
    "1_linear_algebra/06_hermitian_and_unitary.maths"
    "2_multivariable_and_ODEs/01_gradients_and_hessians.maths"
    "2_multivariable_and_ODEs/02_divergence_and_curl.maths"
    "2_multivariable_and_ODEs/03_equations_that_move.maths"
    "3_complex_analysis/01_zeros_poles_and_winding.maths"
    "3_complex_analysis/02_beyond_the_wall.maths"
    "4_fourier_and_mellin/01_signals_as_waves.maths"
    "4_fourier_and_mellin/02_waves_for_products.maths"
    "5_probability_and_graphs/01_chance_and_the_bell.maths"
    "5_probability_and_graphs/02_downhill.maths"
    "5_probability_and_graphs/03_networks_that_ring.maths"
    "6_geometry_and_quantum_chaos/01_groups_that_flow.maths"
    "6_geometry_and_quantum_chaos/02_curvature.maths"
    "6_geometry_and_quantum_chaos/03_energies_that_repel.maths"
    "7_the_frontier/01_the_riemann_hypothesis.maths"
    "7_the_frontier/02_space_from_rules.maths"
};

impl Course {
    pub fn built_in() -> Course {
        let files = FRONTIER.iter().map(|(file, source)| (file.to_string(), Cow::Borrowed(*source))).collect();
        Course::from_files("frontier".into(), "From High School to the Frontier".into(), files)
    }

    fn from_files(key: String, title: String, files: Vec<(String, Cow<str>)>) -> Course {
        let mut files: Vec<_> = files.into_iter().map(|f| (order(&f.0), f)).collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut stages: Vec<Stage> = Vec::new();
        for (_, (file, source)) in files {
            let (folder, name) = file.rsplit_once('/').unwrap_or(("", &file));
            let title = source.lines().find_map(|l| l.strip_prefix("# ")).map(steps::heading).filter(|t| !t.is_empty());
            let title = title.unwrap_or_else(|| words(name.trim_end_matches(".maths")).1);
            if stages.last().is_none_or(|s| s.folder != folder) {
                stages.push(Stage { folder: folder.into(), title: stage_title(folder), chapters: Vec::new() });
            }
            let chapters = &mut stages.last_mut().unwrap().chapters;
            chapters.push(Chapter { title, source: source.into(), file });
        }
        Course {
            key,
            title,
            stages,
            #[cfg(not(target_arch = "wasm32"))]
            folder: None,
        }
    }

    pub fn chapter(&self, at: (usize, usize)) -> Option<&Chapter> {
        self.stages.get(at.0)?.chapters.get(at.1)
    }

    /// The places of all chapters, in order.
    pub fn places(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.stages.iter().enumerate().flat_map(|(i, s)| (0..s.chapters.len()).map(move |k| (i, k)))
    }

    pub fn after(&self, at: (usize, usize)) -> Option<(usize, usize)> {
        self.places().find(|p| *p > at)
    }

    pub fn find(&self, file: &str) -> Option<(usize, usize)> {
        self.places().find(|p| self.chapter(*p).is_some_and(|c| c.file == file))
    }

    /// What the progress of a chapter is kept under.
    pub fn mark(&self, chapter: &Chapter) -> String {
        format!("{}/{}", self.key, chapter.file)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Course {
    /// Every `.maths` file in a folder and the folders in it.
    pub fn read(folder: &Path) -> Result<Course, String> {
        fn collect(root: &Path, below: &str, files: &mut Vec<(String, Cow<'static, str>)>) -> Result<(), String> {
            let dir = root.join(below);
            let trouble = |e: std::io::Error| format!("{}: {e}", dir.display());
            for entry in std::fs::read_dir(&dir).map_err(trouble)? {
                let entry = entry.map_err(trouble)?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let path = if below.is_empty() { name } else { format!("{below}/{name}") };
                // A link to a folder is not followed: it may lead round in a circle.
                if entry.file_type().map_err(trouble)?.is_dir() {
                    collect(root, &path, files)?;
                } else if path.ends_with(".maths") {
                    let source = std::fs::read(entry.path()).map_err(|e| format!("{path}: {e}"))?;
                    files.push((path, String::from_utf8_lossy(&source).into_owned().into()));
                }
            }
            Ok(())
        }
        let mut files = Vec::new();
        collect(folder, "", &mut files)?;
        if files.is_empty() {
            return Err(format!("there is no .maths file in {}", folder.display()));
        }
        let name = folder.canonicalize().unwrap_or_else(|_| folder.into()).file_name().map_or_else(|| "course".into(), |n| n.to_string_lossy().into_owned());
        let mut course = Course::from_files(format!("folder/{name}"), words(&name).1, files);
        course.folder = Some(folder.into());
        Ok(course)
    }

    /// Adds a lesson at the end of a stage, or of a new one, as a file of its own. Answers that file.
    pub fn save_lesson(&self, stage: &str, title: &str, source: &str) -> Result<String, String> {
        let folder = self.folder.as_ref().ok_or("the course that comes with the app cannot take new files; open a course folder first")?;
        let known = self.stages.iter().find(|s| s.folder == stage || s.title == stage);
        let below = known.map_or_else(|| slug(stage), |s| s.folder.clone());
        let last = known.and_then(|s| s.chapters.last()).and_then(|c| words(c.file.rsplit('/').next()?).0);
        let number = last.unwrap_or(known.map_or(0, |s| s.chapters.len() as u64)) + 1;
        let title = slug(title);
        let name = format!("{number:02}_{}.maths", if title.is_empty() { "lesson" } else { &title });
        let dir = folder.join(&below);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let file = if below.is_empty() { name } else { format!("{below}/{name}") };
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(folder.join(&file)).map_err(|e| format!("{file}: {e}"))?;
        std::io::Write::write_all(&mut out, source.as_bytes()).map_err(|e| format!("{file}: {e}"))?;
        Ok(file)
    }
}

/// Small letters, digits and `_`: a name for a file.
#[cfg(not(target_arch = "wasm32"))]
fn slug(text: &str) -> String {
    let text: String = steps::plain(text).to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    text.split_whitespace().collect::<Vec<_>>().join("_")
}

/// Sorts names as a reader does: `2` before `10`.
fn order(name: &str) -> Vec<(String, u64)> {
    let mut parts = vec![(String::new(), 0u64)];
    let mut digits = false;
    for c in name.chars() {
        let last = parts.last_mut().unwrap();
        match c.to_digit(10) {
            Some(d) => {
                last.1 = last.1.saturating_mul(10).saturating_add(d.into());
                digits = true;
            }
            None if digits => {
                parts.push((c.into(), 0));
                digits = false;
            }
            None => last.0.push(c),
        }
    }
    parts
}

/// The number in front of a name, as in `vol3_complex_analysis`, and the rest as words.
fn words(name: &str) -> (Option<u64>, String) {
    let front = name.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(name.len());
    let kind = ["", "vol", "volume", "stage", "part", "ch", "chapter", "lesson"].contains(&name[..front].to_lowercase().as_str());
    let end = front + name[front..].bytes().take_while(u8::is_ascii_digit).count();
    let number = if kind { name[front..end].parse().ok() } else { None };
    let rest = if number.is_some() { &name[end..] } else { name };
    let small = ["to", "and", "of", "the", "a", "in", "for", "or"];
    let rest: Vec<String> = rest.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).enumerate().map(|(i, w)| {
        let mut letters = w.chars();
        match letters.next() {
            Some(c) if i == 0 || !small.contains(&w) => c.to_uppercase().chain(letters).collect(),
            _ => w.to_string(),
        }
    }).collect();
    (number, rest.join(" "))
}

fn stage_title(folder: &str) -> String {
    match words(folder) {
        _ if folder.is_empty() => "Before you start".into(),
        (Some(n), rest) => format!("Stage {n} · {rest}"),
        (None, rest) => rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_maths_core::doc::{Book, Document, Outcome};

    #[test]
    fn the_app_has_all_files_of_its_course() {
        let mut read = Course::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/course")).unwrap();
        let own = Course::built_in();
        (read.key, read.title, read.folder) = (own.key.clone(), own.title.clone(), None);
        assert_eq!(read, own);
        assert_eq!(own.stages.iter().map(|s| s.title.split(' ').nth(1).unwrap().parse().unwrap()).collect::<Vec<usize>>(), (0..8).collect::<Vec<_>>());
        assert!(own.places().all(|p| own.after(p).is_none_or(|q| q > p)));
    }

    #[test]
    fn every_chapter_has_its_values_in_small_steps() {
        let course = Course::built_in();
        let mut wrong = String::new();
        for chapter in course.stages.iter().flat_map(|s| &s.chapters) {
            let mut book = Book::with_registry(Document::parse(&chapter.source), crate::kernels::registry());
            if steps::partition(book.document()).len() < 3 {
                wrong += &format!("\n{}: fewer than three steps", chapter.file);
            }
            let blocks: Vec<_> = book.document().blocks().map(|b| b.1.clone()).collect();
            for b in &blocks {
                let bad = match book.outcome(b.id).unwrap() {
                    Outcome::Nothing => None,
                    Outcome::Value(v) => v.diagnostics.first().cloned(),
                    Outcome::Values(v) => v.iter().find_map(|v| v.as_ref().err()).map(ToString::to_string),
                    Outcome::Claims(c) => c.iter().find_map(|c| match c {
                        Err(e) => Some(e.to_string()),
                        Ok(Some(v)) if v.evidence == makepad_maths_core::expr::Evidence::Refuted => Some("refuted".into()),
                        _ => None,
                    }),
                    other => Some(format!("{other:?}")),
                };
                let bad = bad.or_else(|| crate::engine::shown(&mut book, b).trouble);
                if let Some(bad) = bad {
                    wrong += &format!("\n{}: {}\n    {}", chapter.file, b.text.trim().chars().take(90).collect::<String>(), bad.chars().take(260).collect::<String>());
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong}");
    }

    #[test]
    fn a_folder_is_a_course() {
        let dir = std::env::temp_dir().join(format!("maths-course-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("vol2_curves_and_loops")).unwrap();
        std::fs::create_dir_all(dir.join("vol10_far")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        for (file, text) in [("00_start.maths", "Words\n"), ("vol2_curves_and_loops/2_b.maths", "# Vol 2 · Ch 2: Loops\n"), ("vol2_curves_and_loops/10_c.maths", "# Knots\n"), ("vol10_far/1.maths", "# Far\n"), (".hidden/x.maths", ""), ("notes.md", "")] {
            std::fs::write(dir.join(file), text).unwrap();
        }
        let course = Course::read(&dir).unwrap();
        let shape: Vec<_> = course.stages.iter().map(|s| (s.title.as_str(), s.chapters.iter().map(|c| c.title.as_str()).collect::<Vec<_>>())).collect();
        assert_eq!(shape, [("Before you start", vec!["Start"]), ("Stage 2 · Curves and Loops", vec!["Loops", "Knots"]), ("Stage 10 · Far", vec!["Far"])]);
        // A lesson is a new file, never one that is there, and never outside.
        assert_eq!(course.save_lesson("Stage 2 · Curves and Loops", "Why $\\pi$ turns?", "# Turns\n").unwrap(), "vol2_curves_and_loops/11_why_π_turns.maths");
        assert!(course.save_lesson("vol2_curves_and_loops", "Why π turns", "").is_err());
        assert_eq!(course.save_lesson("../../out", "../x", "# X\n").unwrap(), "out/01_x.maths");
        assert_eq!(Course::read(&dir).unwrap().places().count(), 6);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(Course::read(&dir).is_err() && Course::built_in().save_lesson("", "x", "").is_err());
    }
}
