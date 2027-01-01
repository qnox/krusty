//! Recording and final ordering of a method's `Code` exception table.

use super::{CodeBuilder, Label};

impl CodeBuilder {
    /// Register a `try` range `[start, end)` guarded by a handler at `handler`, catching
    /// `catch_type` (a constant-pool class index, or 0 for catch-all).
    pub fn add_exception(&mut self, start: Label, end: Label, handler: Label, catch_type: u16) {
        self.exceptions.push((start, end, handler, catch_type));
    }

    /// The `(start, end, handler)` offsets of each range whose `start` label was bound after the
    /// line number marked at its offset: a `try` that marked its keyword's line before opening its
    /// region, as kotlinc's code generator does (`visitTry` marks the line, then `markNewLabel`).
    pub(super) fn ranges_opened_after_line(&self) -> Vec<(usize, usize, usize)> {
        self.exceptions
            .iter()
            .filter_map(|&(start, end, handler, _)| {
                let [start_at, end_at, handler_at] =
                    [start, end, handler].map(|label| self.labels[self.label_index(label)]);
                let opened_after_line = u16::try_from(start_at)
                    .is_ok_and(|pc| self.bound_after_line(self.label_index(start), pc));
                let bound = [start_at, end_at, handler_at]
                    .iter()
                    .all(|&at| at != usize::MAX);
                (bound && start_at < end_at && opened_after_line)
                    .then_some((start_at, end_at, handler_at))
            })
            .collect()
    }

    /// Number of exception-table entries recorded so far.
    pub fn exception_count(&self) -> usize {
        self.exceptions.len()
    }

    /// Sort the exception-table slice added since `from` by `(handler, start, end)` byte offset,
    /// matching kotlinc's `InternalFinallyBlockInliner.processInlineFunFinallyBlocks` for an
    /// inlined call whose body has a `finally` handler.
    pub fn sort_exceptions_from(&mut self, from: usize) {
        let end = self.exceptions.len();
        if from < end {
            let id = self.id;
            let labels = &self.labels;
            let label_pc = |label: Label| {
                assert_eq!(
                    label.builder, id,
                    "a label can only be bound by its owning bytecode builder"
                );
                labels[label.index as usize]
            };
            self.exceptions[from..end].sort_by_key(|&(start, end, handler, _)| {
                (label_pc(handler), label_pc(start), label_pc(end))
            });
        }
    }

    /// Resolve the exception table to byte offsets after all labels are bound. Degenerate ranges
    /// protect nothing and are illegal in a class file, so they are omitted.
    pub fn resolved_exceptions(&self) -> Vec<(u16, u16, u16, u16)> {
        let resolved = self
            .exceptions
            .iter()
            // An unbound label belongs to a dead region dropped by `bind_at`; fabricating offset
            // 65535 from its sentinel would create a range over bytes that do not exist.
            .filter(|&&(start, end, handler, _)| {
                [start, end, handler]
                    .iter()
                    .all(|&label| self.labels[self.label_index(label)] != usize::MAX)
            })
            .map(|&(start, end, handler, catch_type)| {
                (
                    self.labels[self.label_index(start)] as u16,
                    self.labels[self.label_index(end)] as u16,
                    self.labels[self.label_index(handler)] as u16,
                    catch_type,
                )
            })
            .filter(|&(start, end, _, _)| start < end)
            .collect::<Vec<_>>();
        resolved
    }
}
