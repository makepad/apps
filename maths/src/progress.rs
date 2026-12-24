//! What the reader has worked through, kept with the app's own data: a file on the desktop, the browser's storage on a page.

use makepad_widgets::makepad_platform::storage::{StorageHandle, StorageRequestId, StorageResult};
use makepad_widgets::*;
use std::collections::{BTreeMap, BTreeSet};

const KEY: &str = "progress";

#[derive(Clone, Debug, Default, PartialEq)]
struct Marks {
    /// The chapters that are complete.
    chapters: BTreeSet<String>,
    /// Of each chapter the steps the reader has got.
    steps: BTreeMap<String, BTreeSet<usize>>,
}

impl Marks {
    /// A line for each chapter: `done key` or `steps key 0 1 4`, a tab in between.
    fn write(&self) -> String {
        let done = self.chapters.iter().map(|c| format!("done\t{c}\n"));
        let steps = self.steps.iter().map(|(c, s)| format!("steps\t{c}\t{}\n", s.iter().map(usize::to_string).collect::<Vec<_>>().join(" ")));
        done.chain(steps).collect()
    }

    fn read(text: &str) -> Marks {
        let mut marks = Marks::default();
        for line in text.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["done", chapter] => {
                    marks.chapters.insert(chapter.into());
                }
                ["steps", chapter, steps] => {
                    marks.steps.insert(chapter.into(), steps.split(' ').filter_map(|s| s.parse().ok()).collect());
                }
                _ => {}
            }
        }
        marks
    }
}

#[derive(Default)]
pub struct Progress {
    marks: Marks,
    storage: Option<StorageHandle>,
    loading: Option<StorageRequestId>,
}

impl Progress {
    pub fn open(cx: &mut Cx) -> Progress {
        let storage = cx.storage("maths");
        let loading = Some(storage.get(cx, KEY));
        Progress { marks: Marks::default(), storage: Some(storage), loading }
    }

    /// Call for every event; answers whether marks came in.
    pub fn handle_event(&mut self, event: &Event) -> bool {
        let Event::Storage(answers) = event else { return false };
        let mut news = false;
        for answer in answers {
            match &answer.result {
                Ok(StorageResult::Value(Some(bytes))) if self.loading == Some(answer.request_id) => {
                    let mut kept = Marks::read(&String::from_utf8_lossy(bytes));
                    // What was marked while they were on their way counts too.
                    kept.chapters.append(&mut self.marks.chapters);
                    for (chapter, mut steps) in std::mem::take(&mut self.marks.steps) {
                        kept.steps.entry(chapter).or_default().append(&mut steps);
                    }
                    self.marks = kept;
                    news = true;
                }
                Err(e) if answer.namespace == "maths" => error!("maths: progress is not kept: {e:?}"),
                _ => {}
            }
        }
        news
    }

    fn save(&self, cx: &mut Cx) {
        if let Some(storage) = &self.storage {
            storage.set(cx, KEY, self.marks.write().into_bytes());
        }
    }

    pub fn got(&mut self, cx: &mut Cx, chapter: &str, step: usize) {
        if self.marks.steps.entry(chapter.into()).or_default().insert(step) {
            self.save(cx);
        }
    }

    pub fn complete(&mut self, cx: &mut Cx, chapter: &str) {
        if self.marks.chapters.insert(chapter.into()) {
            self.save(cx);
        }
    }

    pub fn has(&self, chapter: &str, step: usize) -> bool {
        self.marks.steps.get(chapter).is_some_and(|s| s.contains(&step))
    }

    pub fn is_complete(&self, chapter: &str) -> bool {
        self.marks.chapters.contains(chapter)
    }

    /// How many steps of a chapter are done.
    pub fn count(&self, chapter: &str) -> usize {
        self.marks.steps.get(chapter).map_or(0, BTreeSet::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_come_back_as_they_were_written() {
        let mut marks = Marks::default();
        marks.chapters.insert("frontier/1_algebra/01 rows.maths".into());
        marks.steps.insert("frontier/1_algebra/02.maths".into(), [0, 2, 11].into());
        assert_eq!(Marks::read(&marks.write()), marks);
        assert_eq!(Marks::read("done\nsteps\tx\ty 3\nsomething else\n").steps["x"], [3].into());
    }
}
