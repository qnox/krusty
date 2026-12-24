//! Which classpath entries the steps still to finish read.
//!
//! The plan's compiler keeps what it has read of a classpath entry for the next step that lists
//! it. Only the plan knows when there is no such step, so it counts, for every entry, the steps
//! that list it, and tells the compiler to forget an entry when the last of them has finished.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) struct Readers<'plan> {
    /// By step: the classpath entries it lists.
    reads: Vec<&'plan [PathBuf]>,
    /// By entry: how many steps that list it have not finished.
    unfinished: HashMap<&'plan Path, usize>,
}

impl<'plan> Readers<'plan> {
    /// The readers of a plan whose steps list the entries `reads` gives, by step.
    pub(super) fn new(reads: Vec<&'plan [PathBuf]>) -> Self {
        let mut unfinished = HashMap::new();
        for entry in reads.iter().flat_map(|entries| entries.iter()) {
            *unfinished.entry(entry.as_path()).or_default() += 1;
        }
        Readers { reads, unfinished }
    }

    /// Record that `step` has finished. Returns the entries no unfinished step lists any more,
    /// in the step's classpath order.
    pub(super) fn finished(&mut self, step: usize) -> Vec<&'plan Path> {
        let mut unread = Vec::new();
        for entry in std::mem::take(&mut self.reads[step]) {
            let readers = self
                .unfinished
                .get_mut(entry.as_path())
                .expect("every listed entry is counted");
            *readers -= 1;
            if *readers == 0 {
                unread.push(entry.as_path());
            }
        }
        unread
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_unread_once_the_last_step_listing_it_has_finished() {
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let (base, left, app) = (
            paths(&["stdlib.jar"]),
            paths(&["base", "stdlib.jar", "left-only.jar"]),
            paths(&["left", "base", "stdlib.jar", "base"]),
        );
        let mut readers = Readers::new(vec![&base, &left, &[], &app]);
        let unread = |readers: &mut Readers, step| {
            let unread = readers.finished(step);
            unread
                .into_iter()
                .map(Path::to_path_buf)
                .collect::<Vec<_>>()
        };
        assert_eq!(unread(&mut readers, 0), paths(&[]));
        assert_eq!(unread(&mut readers, 2), paths(&[]));
        assert_eq!(unread(&mut readers, 1), paths(&["left-only.jar"]));
        // An entry a step lists twice is read by that one step, and is unread once.
        assert_eq!(
            unread(&mut readers, 3),
            paths(&["left", "stdlib.jar", "base"])
        );
        // A step finishes once.
        assert_eq!(unread(&mut readers, 3), paths(&[]));
    }
}
