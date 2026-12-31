//! The line of kotlinc's implicit not-null check over a block's result.
//!
//! kotlinc writes `ASTORE tmp; LINENUMBER <line>; ALOAD tmp; checkNotNull(tmp)` for the check, with
//! the line of the last statement of the block whose non-`Unit` value was dropped. Nothing is
//! written when the block dropped no such value. A statement before the block, a sibling branch and
//! a lambda body do not count: the line is the one dropped while the temporary's initializer was
//! evaluated.

use std::collections::{HashMap, HashSet};

/// The dropped values seen while a method is emitted.
#[derive(Default)]
pub(super) struct DiscardedValueLines {
    /// The line of the last non-`Unit` statement value dropped in the initializer being evaluated.
    last: Option<u32>,
    /// For each local, the line of the last value dropped while its initializer was evaluated.
    by_local: HashMap<u32, u32>,
    /// The temporaries whose check marked a line: their later read adds no row of its own.
    checked: HashSet<u32>,
    /// A check of a block's result marked a line since the declaration being emitted began.
    check_marked_line: bool,
}

impl DiscardedValueLines {
    /// A non-`Unit` statement value on `line` was popped.
    pub(super) fn dropped(&mut self, line: Option<u32>) {
        if let Some(line) = line.filter(|&line| line != 0) {
            self.last = Some(line);
        }
    }

    /// Start evaluating a local's initializer: what was dropped before is not its own.
    pub(super) fn enter_initializer(&mut self) -> Option<u32> {
        self.last.take()
    }

    /// Forget what a nested body dropped and take back what the enclosing one had.
    pub(super) fn restore(&mut self, before: Option<u32>) {
        self.last = before;
    }

    /// The initializer of `local` is evaluated. Its dropped values stay visible to the initializer
    /// of an enclosing local, as an `if` block's statements stay visible to its block. Only an
    /// unnamed temporary's check can take that line; a source declaration never carries it.
    pub(super) fn leave_initializer(&mut self, local: u32, named: bool, before: Option<u32>) {
        match (!named).then_some(self.last).flatten() {
            Some(line) => {
                self.by_local.insert(local, line);
            }
            None => {
                self.by_local.remove(&local);
                self.checked.remove(&local);
            }
        }
        self.last = self.last.or(before);
    }

    /// Take the line of the last value dropped while `local`'s initializer was evaluated,
    /// consuming it so only the temporary's unnamed check emits that line.
    pub(super) fn take_for_check(&mut self, local: u32) -> Option<u32> {
        self.by_local.remove(&local)
    }
}

impl DiscardedValueLines {
    /// A declaration's initializer starts: no check has marked a line for it yet.
    pub(super) fn begin_declaration(&mut self) {
        self.check_marked_line = false;
    }

    /// Whether the initializer just evaluated ended in a check that marked its own line, and
    /// forget it.
    pub(super) fn take_check_marked_line(&mut self) -> bool {
        std::mem::take(&mut self.check_marked_line)
    }

    /// The check of `local` marked a line.
    pub(super) fn checked_at_a_line(&mut self, local: u32) {
        self.checked.insert(local);
        self.check_marked_line = true;
    }

    /// Whether the read of `local` directly follows a check that marked its own line, consuming
    /// the mark so only that one read skips its line.
    pub(super) fn take_read_under_check(&mut self, local: u32) -> bool {
        self.checked.remove(&local)
    }
}
