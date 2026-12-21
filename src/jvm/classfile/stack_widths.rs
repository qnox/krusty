//! JVM operand-stack slot widths (`1` for category-1, `2` for `long`/`double`) for `CodeBuilder`.
//!
//! `CodeBuilder` tracks word height for `max_stack`, while `break`/`continue` in value position
//! must emit `pop` vs `pop2` matching the actual category width of each live stack item left
//! below the transfer (matching `kotlinc`'s `FrameMap` / `StackSize` popping order).

use super::CodeBuilder;

/// Snapshot of the live JVM operand-stack height and category widths at an emission point.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StackSnapshot {
    height: i32,
    widths: Vec<u8>,
}

impl StackSnapshot {
    /// Total JVM stack words represented by this snapshot.
    pub fn height(&self) -> i32 {
        self.height
    }
}

/// Tracks the category width (`1` or `2` words) of each operand currently on the JVM stack,
/// plus the saved stack layout at branch targets so dead/revived merge labels restore widths.
#[derive(Clone, Default)]
pub(super) struct StackWidths {
    slots: Vec<u8>,
    label_slots: Vec<Option<Vec<u8>>>,
    saved_inline_prefixes: Vec<Vec<u8>>,
    /// The offsets at which an instruction was dropped as dead, as kotlinc's builder still has it
    /// there until its constant-condition pass deletes it.
    dropped_dead_at: crate::fx_hash::HashSet<usize>,
}

impl StackWidths {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn total_words(&self) -> i32 {
        self.slots.iter().map(|&w| i32::from(w)).sum()
    }

    pub(super) fn push(&mut self, width: u8) {
        if width > 0 {
            self.slots.push(width);
        }
    }

    pub(super) fn pop_words(&mut self, mut words: i32) {
        while words > 0 {
            let Some(width) = self.slots.pop() else {
                break;
            };
            words -= i32::from(width);
        }
        // Defensively re-push if a partial pop ever splits a 2-word slot (only possible on
        // synthetic stack rewrites like `FixStack`).
        if words < 0 {
            self.slots.push(1);
        }
    }

    pub(super) fn apply_delta(&mut self, delta: i32) {
        if delta > 0 {
            if delta == 2 {
                self.slots.push(2);
            } else {
                self.slots.extend(std::iter::repeat_n(1u8, delta as usize));
            }
        } else if delta < 0 {
            self.pop_words(-delta);
        }
    }

    pub(super) fn pop_and_push(&mut self, pop_words: i32, push_width: u8) {
        self.pop_words(pop_words);
        self.push(push_width);
    }

    pub(super) fn new_label(&mut self) {
        self.label_slots.push(None);
    }

    pub(super) fn record_label(&mut self, index: usize) {
        if let Some(entry @ None) = self.label_slots.get_mut(index) {
            *entry = Some(self.slots.clone());
        }
    }

    pub(super) fn bind_label(&mut self, index: usize, was_dead: bool) {
        if was_dead {
            if let Some(Some(saved)) = self.label_slots.get(index) {
                self.slots = saved.clone();
            }
        }
    }

    pub(super) fn set_height(&mut self, height: i32) {
        if height <= 0 {
            self.slots.clear();
            return;
        }
        let cur = self.total_words();
        if height < cur {
            self.pop_words(cur - height);
        } else if height > cur {
            self.slots
                .extend(std::iter::repeat_n(1u8, (height - cur) as usize));
        }
    }

    pub(super) fn save_inline_prefix(&mut self) {
        self.saved_inline_prefixes
            .push(std::mem::take(&mut self.slots));
    }

    pub(super) fn restore_inline_prefix(&mut self, saved_height: i32, result_height: i32) {
        self.set_height(result_height);
        let result = std::mem::take(&mut self.slots);
        if let Some(mut prefix) = self.saved_inline_prefixes.pop() {
            prefix.extend(result);
            self.slots = prefix;
        } else {
            self.set_height(saved_height);
            self.slots.extend(result);
        }
    }

    /// Widths from top of stack down that must be popped to reduce stack depth to `target_height`.
    pub(super) fn widths_above(&self, target_height: i32) -> Vec<u8> {
        let mut remaining = self.total_words();
        let mut popped = Vec::new();
        for &width in self.slots.iter().rev() {
            if remaining <= target_height {
                break;
            }
            popped.push(width);
            remaining -= i32::from(width);
        }
        popped
    }
}

impl CodeBuilder {
    /// The current (linearly tracked) operand-stack height.
    pub fn stack_height(&self) -> i32 {
        self.cur_stack
    }

    /// Declare the operand-stack height at a block this builder cannot infer linearly.
    ///
    /// The tracker follows the instruction stream, so a block entered only by a branch inherits the
    /// height left by whatever was emitted before it — which is not what reaches it. A coroutine
    /// machine's dispatch is built of such blocks: each ends in a `goto` with the resumed value on
    /// the stack, and the one that follows starts empty.
    pub fn set_stack_height(&mut self, height: i32) {
        self.cur_stack = height;
        self.stack_widths.set_height(height);
    }

    /// Force the current operand-stack height (e.g. an exception handler is entered with the caught
    /// exception already on the stack). Keeps `max_stack` correct across non-linear control flow.
    pub fn set_stack(&mut self, n: u16) {
        self.cur_stack = n as i32;
        self.stack_widths.set_height(self.cur_stack);
        if n > self.max_stack {
            self.max_stack = n;
        }
    }

    /// Capture the current operand-stack height and category widths.
    pub fn stack_snapshot(&self) -> StackSnapshot {
        StackSnapshot {
            height: self.cur_stack,
            widths: self.stack_widths.slots.clone(),
        }
    }

    /// Restore both the operand-stack height and exact category widths from `snapshot`.
    pub fn restore_stack(&mut self, snapshot: &StackSnapshot) {
        self.cur_stack = snapshot.height;
        self.stack_widths.slots = snapshot.widths.clone();
        if self.cur_stack > 0 && self.cur_stack as u16 > self.max_stack {
            self.max_stack = self.cur_stack as u16;
        }
    }

    /// Restore `snapshot` below a single result slot of `result_width` words (1 or 2; 0 for void).
    pub fn restore_stack_with_result(&mut self, snapshot: &StackSnapshot, result_width: u8) {
        self.restore_stack(snapshot);
        if result_width > 0 {
            self.stack_widths.push(result_width);
            self.cur_stack += i32::from(result_width);
            if self.cur_stack > 0 && self.cur_stack as u16 > self.max_stack {
                self.max_stack = self.cur_stack as u16;
            }
        }
    }

    /// Replace the tracked stack slots with `widths` (ignoring zero-word entries).
    pub fn set_stack_widths(&mut self, widths: impl IntoIterator<Item = u8>) {
        self.stack_widths.slots.clear();
        for width in widths {
            self.stack_widths.push(width);
        }
        self.cur_stack = self.stack_widths.total_words();
        if self.cur_stack > 0 && self.cur_stack as u16 > self.max_stack {
            self.max_stack = self.cur_stack as u16;
        }
    }

    /// Restore `snapshot` below additional slots of `extra_widths`.
    pub fn restore_stack_with_widths(
        &mut self,
        snapshot: &StackSnapshot,
        extra_widths: impl IntoIterator<Item = u8>,
    ) {
        self.restore_stack(snapshot);
        for width in extra_widths {
            self.stack_widths.push(width);
            self.cur_stack += i32::from(width);
        }
        if self.cur_stack > 0 && self.cur_stack as u16 > self.max_stack {
            self.max_stack = self.cur_stack as u16;
        }
    }

    /// Save the live caller operand widths across an inline-stack bracket and reset height to 0.
    pub fn save_inline_stack_prefix(&mut self) {
        self.stack_widths.save_inline_prefix();
        self.cur_stack = 0;
    }

    /// Restore the saved caller operand widths below the inline expansion's result.
    pub fn restore_inline_stack_prefix(&mut self, saved_height: i32) {
        let result_height = self.cur_stack.max(0);
        self.stack_widths
            .restore_inline_prefix(saved_height, result_height);
        self.cur_stack = (saved_height + result_height).max(0);
        if self.cur_stack as u16 > self.max_stack {
            self.max_stack = self.cur_stack as u16;
        }
    }

    /// Every instruction accounts for its stack effect here, written or dropped as dead.
    fn note_dropped_dead(&mut self) {
        if self.dead {
            let offset = self.bytes.len();
            self.stack_widths.dropped_dead_at.insert(offset);
        }
    }

    /// Whether the builder dropped a dead instruction at `offset`.
    pub(crate) fn dropped_dead_instruction_at(&self, offset: usize) -> bool {
        self.stack_widths.dropped_dead_at.contains(&offset)
    }

    pub(super) fn adjust(&mut self, delta: i32) {
        self.note_dropped_dead();
        self.cur_stack += delta;
        self.stack_widths.apply_delta(delta);
        if self.cur_stack < 0 {
            self.cur_stack = 0; // defensive; a real bug would surface in the verifier
            self.stack_widths.set_height(0);
        }
        if self.cur_stack as u16 > self.max_stack {
            self.max_stack = self.cur_stack as u16;
        }
    }

    pub(super) fn adjust_pop_push(&mut self, pop_words: i32, push_width: u8) {
        self.note_dropped_dead();
        self.cur_stack += i32::from(push_width) - pop_words;
        self.stack_widths.pop_and_push(pop_words, push_width);
        if self.cur_stack < 0 {
            self.cur_stack = 0;
            self.stack_widths.set_height(0);
        }
        if self.cur_stack as u16 > self.max_stack {
            self.max_stack = self.cur_stack as u16;
        }
    }

    /// Emit `pop` / `pop2` for every operand currently above `target_height`, top-down, matching
    /// each slot's category width.
    pub fn pop_stack_to(&mut self, target_height: i32) {
        if self.dead {
            return;
        }
        for width in self.stack_widths.widths_above(target_height) {
            if width == 2 {
                self.pop2();
            } else {
                self.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::CodeBuilder;

    #[test]
    fn pop_stack_to_emits_pop_and_pop2_in_top_down_order() {
        let mut code = CodeBuilder::new(0);
        code.lconst_0(); // bottom: width 2
        code.dconst_0(); // middle: width 2
        code.aconst_null(); // top: width 1
        assert_eq!(code.stack_height(), 5);

        code.pop_stack_to(0);
        assert_eq!(code.stack_height(), 0);
        // Expected: lconst_0 (0x09), dconst_0 (0x0e), aconst_null (0x01), pop (0x57), pop2 (0x58), pop2 (0x58)
        assert_eq!(code.bytes, vec![0x09, 0x0e, 0x01, 0x57, 0x58, 0x58]);
    }

    #[test]
    fn width_changing_conversions_and_calls_preserve_slot_widths() {
        let mut c1 = CodeBuilder::new(1);
        c1.iload(0); // [1]
        c1.i2l(); // [2]
        c1.lconst_0(); // [2, 2]
        c1.lcmp(); // pops [2, 2], pushes [1] -> [1]
        c1.invokestatic(1, 1, 2); // pops [1], pushes [2] -> [2]
        assert_eq!(c1.stack_height(), 2);
        c1.pop_stack_to(0);
        assert_eq!(c1.bytes.last().copied(), Some(0x58)); // pop2
    }

    #[test]
    fn dead_merge_label_restores_saved_widths() {
        let mut code = CodeBuilder::new(0);
        let merge = code.new_label();
        let l = code.new_label();
        code.lconst_0(); // [2]
        code.goto(merge); // dead=true, records [2] at merge
        code.bind(l); // never branched to -> stays dead
        code.bind(merge); // revives from goto -> restores [2]
        assert_eq!(code.stack_height(), 2);
        code.pop_stack_to(0);
        assert_eq!(code.bytes.last().copied(), Some(0x58)); // pop2, not two pops
    }

    #[test]
    fn inline_stack_bracket_preserves_saved_category_2_prefix_below_result() {
        let mut code = CodeBuilder::new(0);
        code.lconst_0(); // [2]
        assert_eq!(code.stack_height(), 2);
        code.save_inline_stack_prefix();
        assert_eq!(code.stack_height(), 0);
        code.aconst_null(); // inline result [1]
        code.restore_inline_stack_prefix(2);
        assert_eq!(code.stack_height(), 3);
        code.pop_stack_to(0);
        assert_eq!(code.stack_height(), 0);
        // Must pop result (`pop` = 0x57) then saved Long (`pop2` = 0x58), never three `pop`s.
        assert_eq!(code.bytes, vec![0x09, 0x01, 0x57, 0x58]);
    }

    #[test]
    fn stack_snapshot_restore_after_diverging_branch_preserves_category_2_prefix() {
        let mut code = CodeBuilder::new(0);
        let merge = code.new_label();
        let next = code.new_label();
        code.lconst_0(); // [2]
        let entry = code.stack_snapshot();
        code.iload(0); // [2, 1]
        code.ifeq(next); // records [2] at next, current slots = [2]
        code.pop2(); // simulate diverging pop_stack_to(0) before break
        code.goto(merge); // dead=true
        code.bind(next); // revives from ifeq
        code.restore_stack(&entry); // [2]
        assert_eq!(code.stack_height(), 2);
        code.pop_stack_to(0);
        assert_eq!(code.stack_height(), 0);
        // Must pop saved Long with `pop2` (0x58), never two `pop`s.
        assert_eq!(code.bytes.last().copied(), Some(0x58));

        let mut joined = CodeBuilder::new(0);
        joined.lconst_0(); // [2]
        let joined_entry = joined.stack_snapshot();
        joined.set_stack(0);
        joined.restore_stack_with_result(&joined_entry, 2); // [2, 2]
        joined.pop_stack_to(0);
        assert_eq!(joined.bytes, vec![0x09, 0x58, 0x58]);
    }

    #[test]
    fn restore_stack_with_widths_preserves_prefix_and_suffix_widths() {
        let mut code = CodeBuilder::new(0);
        code.dconst_0(); // [2]
        let baseline = code.stack_snapshot();
        code.set_stack_widths([1u8, 2u8]);
        assert_eq!(code.stack_height(), 3);
        code.restore_stack_with_widths(&baseline, [2u8, 1u8]); // [2, 2, 1]
        assert_eq!(code.stack_height(), 5);
        code.pop_stack_to(0);
        assert_eq!(code.bytes, vec![0x0e, 0x57, 0x58, 0x58]);
    }
}
