//! How many other declarations a CONFLICTING_OVERLOADS diagnostic lists. Every clashing
//! declaration reports the others, so a group of `n` copies holds `n * (n - 1)` displays; the
//! budget keeps generated or malformed input from turning that into unbounded memory.

use super::{
    MAX_CONFLICTING_OVERLOAD_DIAGNOSTIC_BYTES, MAX_OVERLOAD_DIAGNOSTIC_BYTES,
    MAX_OVERLOAD_DIAGNOSTIC_CANDIDATES,
};

/// The message bytes the conflict diagnostics of one report have retained so far.
pub(super) struct ConflictDisplayBudget {
    retained_bytes: usize,
}

impl ConflictDisplayBudget {
    pub(super) fn new(reserved_bytes: usize) -> Self {
        Self {
            retained_bytes: reserved_bytes,
        }
    }

    /// The leading `displays` one diagnostic may list: at most
    /// [`MAX_OVERLOAD_DIAGNOSTIC_CANDIDATES`], within [`MAX_OVERLOAD_DIAGNOSTIC_BYTES`] for the
    /// message and [`MAX_CONFLICTING_OVERLOAD_DIAGNOSTIC_BYTES`] for every message of the report.
    pub(super) fn take<'a>(&mut self, displays: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let mut taken = Vec::new();
        let mut message_bytes = 0usize;
        for display in displays {
            if taken.len() >= MAX_OVERLOAD_DIAGNOSTIC_CANDIDATES {
                break;
            }
            let grown = message_bytes
                .saturating_add(1)
                .saturating_add(display.len());
            if crate::diagnostic_wording::CONFLICTING_OVERLOADS_HEADER
                .len()
                .saturating_add(grown)
                > MAX_OVERLOAD_DIAGNOSTIC_BYTES
                || self.retained_bytes.saturating_add(grown)
                    > MAX_CONFLICTING_OVERLOAD_DIAGNOSTIC_BYTES
            {
                break;
            }
            message_bytes = grown;
            taken.push(display);
        }
        self.retained_bytes += message_bytes;
        taken
    }
}
