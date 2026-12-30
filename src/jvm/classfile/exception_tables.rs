//! Recording and final ordering of a method's `Code` exception table.

use super::{CodeBuilder, Label};

impl CodeBuilder {
    /// Register a `try` range of an inline body's own `try`: [`Self::resolved_exceptions`] sorts
    /// those entries the way kotlinc's inliner does, among the slots they take.
    pub fn add_inlined_exception(
        &mut self,
        start: Label,
        end: Label,
        handler: Label,
        catch_type: u16,
    ) {
        self.inlined_exceptions.insert(self.exceptions.len());
        self.add_exception(start, end, handler, catch_type);
    }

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

    /// Resolve the exception table to byte offsets after all labels are bound. Degenerate ranges
    /// protect nothing and are illegal in a class file, so they are omitted.
    pub fn resolved_exceptions(&self) -> Vec<(u16, u16, u16, u16)> {
        let mut resolved = self
            .exceptions
            .iter()
            .enumerate()
            // An unbound label belongs to a dead region dropped by `bind_at`; fabricating offset
            // 65535 from its sentinel would create a range over bytes that do not exist.
            .filter(|&(_, &(start, end, handler, _))| {
                [start, end, handler]
                    .iter()
                    .all(|&label| self.labels[self.label_index(label)] != usize::MAX)
            })
            .map(|(index, &(start, end, handler, catch_type))| {
                (
                    index,
                    (
                        self.labels[self.label_index(start)] as u16,
                        self.labels[self.label_index(end)] as u16,
                        self.labels[self.label_index(handler)] as u16,
                        catch_type,
                    ),
                )
            })
            .filter(|&(_, (start, end, _, _))| start < end)
            .collect::<Vec<_>>();
        // `(start, end, handler, type)`. kotlinc's inliner sorts an inline body's entries by
        // handler index, then start, and they stay where the body's first entry stood.
        let slots = resolved
            .iter()
            .enumerate()
            .filter(|(_, (index, _))| self.inlined_exceptions.contains(index))
            .map(|(slot, _)| slot)
            .collect::<Vec<_>>();
        let mut inlined = slots
            .iter()
            .map(|&slot| resolved[slot].1)
            .collect::<Vec<_>>();
        inlined.sort_by(|left, right| left.2.cmp(&right.2).then(left.0.cmp(&right.0)));
        for (&slot, entry) in slots.iter().zip(inlined) {
            resolved[slot].1 = entry;
        }
        resolved.into_iter().map(|(_, entry)| entry).collect()
    }
}
