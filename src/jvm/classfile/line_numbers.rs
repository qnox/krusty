//! `LineNumberTable` marking.
//!
//! One method's source positions are recorded as (pc, line) pairs while its bytecode is built. The
//! rules about which mark wins at a given offset live here, beside the table they produce, rather
//! than at the emission sites that call them.

mod mapper;

pub use mapper::LineNumberMapper;

use super::{ClassWriter, CodeBuilder, LvtEntry};

impl ClassWriter {
    /// Position of the implicit void return recorded by declared-function emission. `None` for an
    /// abstract, diverging, value-returning, or otherwise non-fallthrough method.
    pub fn method_implicit_void_return_pc(&self, name: &str, desc: &str) -> Option<u16> {
        let (n, d) = (self.cp.lookup_utf8(name)?, self.cp.lookup_utf8(desc)?);
        self.methods
            .iter()
            .find(|method| method.name == n && method.desc == d)?
            .implicit_void_return_pc
    }

    /// Attach kotlinc-style debug tables to a previously-added method (matched by name+descriptor):
    /// a `LineNumberTable` plus a whole-method `LocalVariableTable`. Interns each local's name and
    /// descriptor here so per-method visitation fixes constant-pool order.
    pub fn set_method_debug(
        &mut self,
        name: &str,
        desc: &str,
        lnt: Option<(u16, u32)>,
        locals: &[(String, String, u16)],
    ) {
        let (Some(n), Some(d)) = (self.cp.lookup_utf8(name), self.cp.lookup_utf8(desc)) else {
            return;
        };
        if !self
            .methods
            .iter()
            .any(|method| method.name == n && method.desc == d && method.code.is_some())
        {
            return;
        }
        // A body that marked lines keeps exactly those: kotlinc numbers a method only where its
        // codegen marks a node, never with the declaration's line in front of the first mark.
        let (needs_lnt, needs_lvt) = match self
            .methods
            .iter()
            .find(|method| method.name == n && method.desc == d)
        {
            Some(method) => (method.lnt.is_empty(), method.lvt.is_empty()),
            None => return,
        };
        if !needs_lnt && !needs_lvt {
            return;
        }
        let lvt: Vec<LvtEntry> = if needs_lvt {
            locals
                .iter()
                .map(|(name, descriptor, slot)| {
                    (
                        self.cp.utf8(name),
                        self.cp.utf8(descriptor),
                        *slot,
                        None,
                        None,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let latest = self
            .methods
            .last()
            .is_some_and(|method| method.name == n && method.desc == d);
        if needs_lvt && latest {
            // The local names belong to the method just added, as kotlinc's writer interns them
            // with its body. A later method's rewrite must not lay its own entries out ahead of
            // them: a top-level setter's `<set-?>` stays between the setter and the next method.
            self.include_latest_method_pool();
        }
        if let Some(method) = self
            .methods
            .iter_mut()
            .find(|method| method.name == n && method.desc == d)
        {
            if needs_lnt {
                method.lnt = lnt
                    .map(|(pc, line)| (pc, line as u16))
                    .into_iter()
                    .collect();
            }
            if needs_lvt {
                method.lvt = lvt;
            }
        }
    }

    /// Intern a method's `LocalVariableTable` strings before it is added. kotlinc visits the table
    /// after the body and before the frames' classes, so a method whose table is attached after its
    /// frames were written reserves the strings here, once its body has interned its constants.
    pub fn reserve_local_table_names(&mut self, locals: &[(String, String, u16)]) {
        for (name, descriptor, _) in locals {
            self.cp.utf8(name);
            self.cp.utf8(descriptor);
        }
    }

    /// Intern an `init` block's local names before the constructor's parameter rows, so a kept
    /// local's strings precede `this` the way kotlinc visits them.
    pub fn reserve_ranged_local_names(&mut self, locals: &[(u16, u16, u16, String, String)]) {
        for (_, _, _, name, descriptor) in locals {
            self.cp.utf8(name);
            self.cp.utf8(descriptor);
        }
    }

    /// Insert constructor-body locals ahead of the parameter rows [`Self::set_method_debug`] wrote.
    ///
    /// kotlinc visits an `init` block's locals before `this` and the constructor parameters. A
    /// zero-length range stays until the method is written: the store in front of it belongs to
    /// that local, and an unused local then disappears from the table.
    pub fn prepend_ranged_locals(
        &mut self,
        name: &str,
        desc: &str,
        locals: &[(u16, u16, u16, String, String)],
    ) {
        if locals.is_empty() {
            return;
        }
        let (Some(n), Some(d)) = (self.cp.lookup_utf8(name), self.cp.lookup_utf8(desc)) else {
            return;
        };
        let ranged = locals
            .iter()
            .map(|(start, length, slot, local_name, local_desc)| {
                (
                    self.cp.utf8(local_name),
                    self.cp.utf8(local_desc),
                    *slot,
                    Some(*start),
                    Some(*length),
                )
            })
            .collect::<Vec<_>>();
        if let Some(method) = self
            .methods
            .iter_mut()
            .find(|method| method.name == n && method.desc == d && method.code.is_some())
        {
            let mut combined = ranged;
            combined.append(&mut method.lvt);
            method.lvt = combined;
        }
    }

    /// Replace a method's `LineNumberTable` with exact `(start_pc, line)` entries. Lookup-only:
    /// describing a missing method does not perturb the constant pool. An offset beyond the final
    /// instructions may mark code dropped as unreachable and has no line-table entry.
    pub fn set_method_lines(&mut self, name: &str, desc: &str, entries: &[(u16, u32)]) {
        let (Some(n), Some(d)) = (self.cp.lookup_utf8(name), self.cp.lookup_utf8(desc)) else {
            return;
        };
        let lineless = |(name_, desc_): &(String, String)| name_ == name && desc_ == desc;
        if self.lineless_methods.iter().any(lineless) {
            return;
        }
        if let Some(method) = self
            .methods
            .iter_mut()
            .find(|method| method.name == n && method.desc == d && method.code.is_some())
        {
            let code_length = method.code.as_ref().map_or(0, Vec::len);
            method.lnt = entries
                .iter()
                .filter(|&&(pc, _)| usize::from(pc) < code_length)
                .map(|&(pc, line)| (pc, line as u16))
                .collect();
        }
    }

    /// Write no `LineNumberTable` for `name desc`, whatever lines its emission collects: kotlinc
    /// writes none for a `<clinit>` that fills `$$delegatedProperties`.
    pub fn omit_method_lines(&mut self, name: &str, desc: &str) {
        self.lineless_methods
            .push((name.to_string(), desc.to_string()));
    }
}

impl CodeBuilder {
    /// kotlinc's `markLineNumber` at the current offset: an entry when the line differs from the
    /// one the method's [`LineNumberMapper`] last marked.
    ///
    /// Code dropped as dead still advances the mapper, as kotlinc's codegen marks it before its
    /// dead-code pass removes the entry.
    pub fn mark_line(&mut self, line: u32) {
        let line = line.min(u32::from(u16::MAX)) as u16;
        if self.lines.take_skipped_mark(line) {
            return;
        }
        let forgotten = self.lines.last_line().is_none();
        let previous = self.line_marks.last().map(|&(_, previous)| previous);
        if !self.lines.mark(line) {
            return;
        }
        if self.dead {
            self.dead_line.marked(line);
        } else if self.push_line_entry(line) && forgotten && previous == Some(line) {
            // The caller's line written again after an inlined body is that body's restoration,
            // which a constructor's debug-table curation keeps beside an equal entry.
            let pc = self.bytes.len() as u16;
            self.inlined_line_marks.push((pc, line));
        }
    }

    /// Mark `line` on the jump the code ends on, which an inlined frame's return leaves behind
    /// its body (it targets the next instruction; its operand is written when the method
    /// finishes): kotlinc writes the frame's closing line before that return. Returns whether
    /// the code ended on such a jump; otherwise nothing is marked.
    pub fn mark_line_on_trailing_jump(&mut self, line: u32) -> bool {
        const GOTO: u8 = 0xa7;
        const NOP: u8 = 0x00;
        let mut end = self.bytes.len();
        // The `nop` the inliner writes behind the jump belongs to the closing line too.
        if self.bytes.last() == Some(&NOP) && end > 3 && self.bytes[end - 4] == GOTO {
            end -= 1;
        }
        if end < 3 || self.bytes[end - 3] != GOTO {
            return false;
        }
        let jump = (end - 3) as u16;
        if self.line_marks.last().is_some_and(|&(pc, _)| pc > jump) {
            return false;
        }
        let line = line.min(u32::from(u16::MAX)) as u16;
        if self.lines.mark(line) {
            self.line_marks.push((jump, line));
            self.line_binds.insert(jump, self.next_bind);
        }
        true
    }

    /// Skip the next mark when it asks for `line`: kotlinc's check block carries one line, so the
    /// cast of its checked value repeats the line in effect and writes nothing, while the mapper
    /// keeps the line it last marked. Any other mark first clears the request.
    pub fn skip_next_mark_of(&mut self, line: u32) {
        self.lines
            .skip_next_mark_of(line.min(u32::from(u16::MAX)) as u16);
    }

    /// An entry for `line` at the current offset without consulting the mapper: a line the
    /// inliner copies with an inline body, or the caller's line kotlinc registers again after an
    /// inlined call inside a condition (`markLineNumberAfterInlineIfNeeded`). The line the mapper
    /// last marked is unchanged.
    ///
    /// A line of dead code is not written, but kotlinc's source-map copier reads the inlined body
    /// before its dead code is removed, so the line is kept for [`Self::copier_lines`].
    pub fn inlined_line(&mut self, line: u16) {
        self.record_inlined_line(line, None);
    }

    /// Resume the surrounding expression's line after a copied inline body. The caller's
    /// next ordinary mark now sees that line in effect, while the copied table keeps the
    /// explicit return-to-caller entry even when the previous line already matched.
    pub fn restore_inlined_caller_line(&mut self, line: u16) {
        self.lines.mark(line);
        self.inlined_line(line);
    }

    /// Keep a copied line's earlier start while visiting it at the current instruction boundary.
    pub fn copy_inlined_line(&mut self, line: u16, start: super::Label) {
        let start = self
            .labels
            .get(start.index as usize)
            .copied()
            .filter(|&offset| start.builder == self.id && offset < self.bytes.len())
            .and_then(|offset| u16::try_from(offset).ok());
        self.record_inlined_line(line, start);
    }

    fn record_inlined_line(&mut self, line: u16, start: Option<u16>) {
        if self.push_line_entry(line) {
            let pc = self.bytes.len() as u16;
            self.inlined_line_marks.push((pc, line));
            if let Some(start) = start {
                self.copied_line_starts
                    .push((self.line_marks.len() - 1, start));
            }
        } else if self.dead {
            self.dropped_inlined_lines
                .push((self.line_marks.len(), line));
            self.dead_line.marked(line);
        }
    }

    /// The method's lines in the order kotlinc's source-map copier reads them: the table's marks,
    /// with the inlined lines of dead code in their places.
    pub(crate) fn copier_lines(&self) -> Vec<u16> {
        interleave_dropped_lines(&self.line_marks, &self.dropped_inlined_lines)
    }

    /// kotlinc's mark of a call whose body may emit nothing: the line goes on a `nop`, which its
    /// redundant-`nop` cleanup removes when an instruction follows before another line does.
    pub fn mark_line_keeping_nop(&mut self, line: u32) {
        let entries = self.line_marks.len();
        self.mark_line(line);
        if self.line_marks.len() > entries {
            self.line_kept_nop = Some(self.bytes.len());
        }
    }

    fn push_line_entry(&mut self, line: u16) -> bool {
        if self.dead || self.bytes.len() > u16::MAX as usize {
            return false;
        }
        if self.line_kept_nop.take() == Some(self.bytes.len()) {
            self.nop();
        }
        let pc = self.bytes.len() as u16;
        self.settle_dead_line(pc);
        self.line_marks.push((pc, line));
        self.line_binds.insert(pc, self.next_bind);
        true
    }

    fn settle_dead_line(&mut self, pc: u16) {
        for removed in self.dead_line.settle(&mut self.line_marks, pc) {
            self.remove_copied_line(removed);
        }
    }

    fn remove_copied_line(&mut self, removed: usize) {
        self.copied_line_starts.retain_mut(|(index, _)| {
            if *index > removed {
                *index -= 1;
                true
            } else {
                *index != removed
            }
        });
    }

    /// Reachable code resumes here after dead code: the line that code last marked becomes an
    /// entry of its own (see [`DeadLine`]).
    pub(super) fn revive_dead_line(&mut self) {
        if self.bytes.len() <= u16::MAX as usize {
            let pc = self.bytes.len() as u16;
            self.dead_line.revive(&mut self.line_marks, pc);
            self.dead_line.joined_at = Some(self.bytes.len());
            self.dead_line.joined_after_never_returning =
                std::mem::take(&mut self.dead_line.never_returning_run);
        }
    }

    /// Code that ends dead states `line` once more: kotlinc's dead-code pass leaves that entry in
    /// the table at offset 0 though no reachable code follows it.
    pub fn mark_line_ending_dead_code(&mut self, line: u32) {
        if !self.dead {
            return;
        }
        let kept = std::mem::replace(&mut self.dead_line.kept, true);
        self.mark_line(line);
        self.dead_line.kept = kept;
        let pc = self.bytes.len().min(usize::from(u16::MAX)) as u16;
        self.dead_line.revive(&mut self.line_marks, pc);
    }

    /// The code being written ends on a call that never returns: the dead run that follows it
    /// started right after that call.
    pub fn note_never_returning_call(&mut self) {
        self.dead_line.never_returning_run = true;
    }

    /// Whether reachable code resumes right here, nothing was emitted since, and the dead run it
    /// resumes after started right after a call that never returns.
    pub fn just_joined_after_never_returning_call(&self) -> bool {
        self.dead_line.joined_at == Some(self.bytes.len())
            && self.dead_line.joined_after_never_returning
    }

    /// Whether label `index`, bound at `pc`, was bound after that offset's first line entry, so
    /// that it stands after the line number rather than in the run of labels ahead of it.
    pub(crate) fn bound_after_its_line(&self, index: usize) -> Option<u16> {
        let pc = u16::try_from(*self.labels.get(index)?).ok()?;
        self.bound_after_line(index, pc).then_some(pc)
    }

    /// [`Self::bound_after_its_line`] for a label known to stand at `pc`.
    pub(crate) fn bound_after_line(&self, index: usize, pc: u16) -> bool {
        self.line_binds
            .get(&pc)
            .is_some_and(|&binds| self.bind_sequence(index) > binds)
    }

    /// Each jump or switch case the builder linked to a label bound after its offset's line
    /// entry, as `(an offset inside the jump instruction, the target offset)`, in ascending order.
    pub(crate) fn jumps_after_line(&self) -> Vec<(u16, u16)> {
        let linked = self.fixups.iter().map(|&(pos, label)| (pos, label)).chain(
            self.switch_fixups
                .iter()
                .map(|&(pos, _, label)| (pos, label)),
        );
        let mut jumps: Vec<(u16, u16)> = linked
            .filter(|(_, label)| label.builder == self.id)
            .filter_map(|(pos, label)| {
                let target = self.bound_after_its_line(label.index as usize)?;
                Some((u16::try_from(pos).ok()?, target))
            })
            .collect();
        jumps.sort_unstable();
        jumps.dedup();
        jumps
    }

    /// The method's line mapper, for the node-kind line rule the JVM backend states.
    pub fn line_mapper(&mut self) -> &mut LineNumberMapper {
        &mut self.lines
    }

    /// How many line entries are recorded so far: where an in-place call's own entry goes (see
    /// [`Self::mark_in_place_call_line`]).
    pub fn line_entry_count(&self) -> usize {
        self.line_marks.len()
    }

    /// kotlinc's mark of an `@InlineOnly` call whose arguments are evaluated in place, made once
    /// its arguments have marked theirs: the entry, when due, goes ahead of those arguments' own
    /// entries at `pc`, where `InplaceArgumentsMethodTransformer` leaves the call's line label.
    pub fn mark_in_place_call_line(&mut self, index: usize, pc: u16, line: u32) {
        let line = line.min(u32::from(u16::MAX)) as u16;
        // A body that never returns (`error(..)`) leaves the code dead by the time its arguments
        // are done, yet `pc` is where it began, in live code: the entry still belongs there.
        let begins_dead = self.dead && usize::from(pc) >= self.bytes.len();
        if !self.lines.mark(line) || begins_dead || self.bytes.len() > u16::MAX as usize {
            return;
        }
        self.settle_dead_line(pc);
        let index = index.min(self.line_marks.len());
        self.line_marks.insert(index, (pc, line));
        self.dead_line.shifted_after_insert(index);
        for (start, _) in &mut self.copied_line_starts {
            if *start >= index {
                *start += 1;
            }
        }
    }

    /// kotlinc's `markLineNumberAfterInlineIfNeeded` once an inlined body ends: inside a
    /// condition the caller's line is registered again at once; elsewhere it is forgotten, so the
    /// next mark of any line is written.
    pub fn line_after_inline(&mut self, register: bool) {
        if let Some(line) = self.lines.after_inline(register) {
            self.restore_inlined_caller_line(line);
        }
    }

    /// Keep the caller's dead line after an inlined call whose body left no way past it. A
    /// short-circuit condition registers its line inside `line_after_inline`, before the ordinary
    /// mapper can deduplicate it.
    pub fn line_after_inlined_exit(&mut self, register: bool, line: u32) {
        debug_assert!(self.dead);
        let previous = std::mem::replace(&mut self.dead_line.kept, true);
        self.line_after_inline(register);
        self.mark_line(line);
        self.dead_line.kept = previous;
    }

    /// Record `line` at an offset BEHIND the current one — a spliced body's own line marks, whose
    /// positions the splice fixes and which are added once its bytes are already in place.
    ///
    /// The table must stay ascending by pc, so a mark that would land before the last one already
    /// recorded is refused rather than silently reordering it.
    pub fn add_line_mark_at(&mut self, pc: u16, line: u16) {
        // A `LineNumberTable` `start_pc` must index the code array (JVMS 4.7.12). A spliced body
        // whose bytes were dropped as unreachable leaves its recorded positions past the end, and an
        // entry there makes the whole class unloadable.
        if self.bytes.len() > u16::MAX as usize || pc as usize >= self.bytes.len() {
            return;
        }
        self.settle_dead_line(pc);
        match self.line_marks.last() {
            Some((last_pc, _)) if *last_pc > pc => {}
            Some((last_pc, last_line)) if *last_pc == pc => {
                if *last_line != line {
                    let index = self.line_marks.len() - 1;
                    self.line_marks[index].1 = line;
                    self.copied_line_starts.retain(|&(entry, _)| entry != index);
                }
            }
            // The line already in effect needs no entry of its own.
            Some((_, last_line)) if *last_line == line => {}
            _ => self.line_marks.push((pc, line)),
        }
    }

    /// Forget which line is in effect, so the next mark is written even for the same line: kotlinc
    /// resets its last line number after an inlined call (`markLineNumberAfterInlineIfNeeded`),
    /// whose code ran under the callee's lines rather than the caller's.
    /// Write `line` again where a cast follows an inlined body that ended on it: kotlinc forgets
    /// its last line after the body, so the cast writes the line even when the body's last entry
    /// was that line, but an entry already standing at this very offset is the same one.
    pub fn mark_line_at_cast(&mut self, line: u32) {
        self.forget_line();
        let at = self.bytes.len() as u16;
        let capped = line.min(u32::from(u16::MAX)) as u16;
        if self.line_marks.last() == Some(&(at, capped)) {
            self.lines.mark(capped);
        } else {
            self.mark_line(line);
        }
    }

    pub fn forget_line(&mut self) {
        let _ = self.lines.after_inline(false);
    }

    /// Line marks whose provenance is an inlined body or its caller-line restoration.
    pub fn inlined_line_marks(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.inlined_line_marks
            .iter()
            .copied()
            .filter(|mark| self.line_marks.contains(mark))
    }

    /// Whether the mapper holds no line, after an inlined body ([`Self::forget_line`]) or before
    /// the first mark, so the next mark of any line is written.
    pub fn line_forgotten(&self) -> bool {
        self.lines.last_line().is_none()
    }

    /// The line kotlinc's mapper last marked (`lastLineNumber`), if any.
    pub fn current_line(&self) -> Option<u16> {
        self.lines.last_line()
    }

    /// Write the dead code that follows as a copy kotlinc's dead-code pass removes, whose last
    /// line can survive it (see [`DeadLine`]), until [`Self::end_kept_dead_lines`].
    pub fn begin_kept_dead_lines(&mut self) {
        self.dead_line.kept = true;
    }

    /// End [`Self::begin_kept_dead_lines`].
    pub fn end_kept_dead_lines(&mut self) {
        self.dead_line.kept = false;
    }

    /// Forget the lines dead code marked so far. kotlinc removes the dead code of a lambda's
    /// body before it inlines it, so only the marks made around the inlined body remain.
    pub fn drop_dead_lines(&mut self) {
        if !self.dead_line.after_cleanup {
            self.dead_line.pending.clear();
        }
    }

    /// The dead code written so far is a return's line stated after an inlined cleanup: it is
    /// code of the inlined callee, which kotlinc's removal of the lambda's dead code leaves, so
    /// [`Self::drop_dead_lines`] keeps it.
    pub fn keep_dead_lines_after_cleanup(&mut self) {
        self.dead_line.after_cleanup = !self.dead_line.pending.is_empty();
    }

    /// Keep the dead lines written where the code resumed, even when a line is marked there
    /// before any instruction.
    pub fn keep_dead_lines(&mut self) {
        self.dead_line.revived = None;
    }

    /// Set whether dead code keeps its last line and jump targets, returning the previous state.
    pub fn set_kept_dead_lines(&mut self, kept: bool) -> bool {
        std::mem::replace(&mut self.dead_line.kept, kept)
    }

    pub(crate) fn keeps_dead_lines(&self) -> bool {
        self.dead_line.kept
    }

    /// Whether the last entry numbers `line` on a `nop` written just behind the cursor, the
    /// provisional anchor that closes a spliced lambda's frame.
    pub fn line_anchored_by_trailing_nop(&self, line: u16) -> bool {
        self.line_marks.last().is_some_and(|&(pc, marked)| {
            marked == line
                && usize::from(pc) + 1 == self.bytes.len()
                && self.bytes.last() == Some(&0x00)
        })
    }

    /// Whether the last entry already numbers `line` at the cursor, as the line an inlined frame
    /// resumes on after its return jump.
    pub fn line_marked_at_cursor(&self, line: u16) -> bool {
        self.line_marks
            .last()
            .is_some_and(|&(pc, marked)| marked == line && usize::from(pc) == self.bytes.len())
    }

    /// Whether the code ends on a `Unit` load that is popped again right behind a line's `nop`
    /// anchor: an inlined expansion's closing `nop` and its discarded result. The pair is dropped
    /// when the method is finished, which leaves the `nop` as the line's only instruction.
    pub fn ends_on_discarded_unit_after_anchor_nop(&self) -> bool {
        const GETSTATIC: u8 = 0xb2;
        const POP: u8 = 0x57;
        let len = self.bytes.len();
        len >= 5
            && self.bytes[len - 1] == POP
            && self.bytes[len - 4] == GETSTATIC
            && self.line_marks.last().is_some_and(|&(pc, _)| {
                usize::from(pc) + 5 == len && self.bytes[usize::from(pc)] == 0x00
            })
    }

    /// Place the inlined call's resumption line on the next instruction, leaving its preceding
    /// `nop` anchored. Move the repeated caller entry when both entries sit on the anchor.
    pub fn resume_inlined_line_after_trailing_nop(&mut self, line: u16) {
        if self.dead || !self.line_anchored_by_trailing_nop(line) {
            return;
        }
        let Ok(next) = u16::try_from(self.bytes.len()) else {
            return;
        };
        let anchor = (next - 1, line);
        if self.line_marks.ends_with(&[anchor, anchor]) {
            self.line_marks.pop();
            self.dead_line.removed_at(self.line_marks.len());
            self.remove_copied_line(self.line_marks.len());
            if let Some(position) = self
                .inlined_line_marks
                .iter()
                .rposition(|mark| *mark == anchor)
            {
                self.inlined_line_marks.remove(position);
            }
        }
        self.restore_inlined_caller_line(line);
    }

    /// The recorded `LineNumberTable` marks (empty for a body emitted without line info).
    pub fn line_marks(&self) -> &[(u16, u16)] {
        &self.line_marks
    }

    /// Resumption bytecode offset of a revived dead line at `index` in [`Self::line_marks`], if
    /// known.
    pub(crate) fn revived_dead_line_pc(&self, index: usize) -> Option<u16> {
        self.dead_line.revived_pc(index)
    }
}

/// The last line dead code marked, as kotlinc's dead-code pass treats its `LineNumberNode`.
///
/// kotlinc's codegen writes unreachable code (the fall-through copy of a `finally` after a `try`
/// body that returns, for one) with its line numbers, and `DeadCodeEliminationMethodTransformer`
/// removes the code afterwards. A line number survives when its forward scan, past labels and
/// line numbers of the same line, reaches a live instruction before a different line; the dead
/// label it started at is removed all the same, so ASM writes the entry at offset 0, in the place
/// the line number held in the method. Only the last line dead code put in effect can survive,
/// with every entry it was marked with: an earlier different line meets it first.
///
/// Only codegen's own dead copies reach that pass with their lines: other dead code krusty drops
/// as it emits (an `else` its constant condition rules out, for one) is gone from kotlinc's method
/// before then, or goes with the constant-condition pass that removes line numbers without a
/// scan. A line such code marks still ends the scan of a kept line before it.
#[derive(Clone, Default)]
pub(super) struct DeadLine {
    /// Whether the dead code being written is a copy kotlinc's dead-code pass removes.
    kept: bool,
    /// The entries of the line dead code last put in effect, while the code is still
    /// unreachable.
    pending: Vec<u16>,
    /// The pending line is a return's, stated after an inlined cleanup.
    after_cleanup: bool,
    /// The entries written for the pending line where reachable code resumed: the first one's
    /// index in the table, how many there are and the offset code resumed at. They are removed
    /// again when another entry is recorded there before any instruction.
    revived: Option<Revived>,
    /// Resumption offset `(line_marks_index, resume_pc)` for every revived dead line still in
    /// `line_marks`.
    revived_pcs: Vec<(usize, u16)>,
    /// The offset reachable code last resumed at after dead code, until an instruction follows.
    joined_at: Option<usize>,
    /// The code being written ended on a call that never returns, and no dead code has been
    /// resumed since.
    never_returning_run: bool,
    /// The dead run that ended at `joined_at` started right after a call that never returns.
    joined_after_never_returning: bool,
}

#[derive(Clone, Copy)]
struct Revived {
    index: usize,
    count: usize,
    pc: u16,
}

impl DeadLine {
    /// Dead code marked `line`, which the mapper now holds.
    fn marked(&mut self, line: u16) {
        if self.pending.last().is_some_and(|&pending| pending != line) {
            // A return's line stated after an inlined cleanup survives the line the caller
            // resumes on that kotlinc writes after it: both end up at offset 0.
            if !(self.after_cleanup && self.kept) {
                self.pending.clear();
                self.after_cleanup = false;
            }
        }
        if self.kept {
            self.pending.push(line);
        }
    }

    /// Reachable code resumes at `pc`: the pending line is written at offset 0 in this place.
    fn revive(&mut self, marks: &mut Vec<(u16, u16)>, pc: u16) {
        self.revived = None;
        self.after_cleanup = false;
        if self.pending.is_empty() {
            return;
        }
        let index = marks.len();
        let count = self.pending.len();
        for (entry, line) in self.pending.drain(..).enumerate() {
            self.revived_pcs.push((index + entry, pc));
            marks.push((0, line));
        }
        self.revived = Some(Revived { index, count, pc });
    }

    /// An entry is about to be recorded at `pc`. Reached before any instruction, it removes the
    /// revived ones. Returns the table indices removed, last first.
    fn settle(&mut self, marks: &mut Vec<(u16, u16)>, pc: u16) -> impl Iterator<Item = usize> {
        let removed = match self.revived.take() {
            Some(revived) if revived.pc == pc && revived.index + revived.count <= marks.len() => {
                revived.index..revived.index + revived.count
            }
            _ => 0..0,
        };
        for index in removed.clone().rev() {
            marks.remove(index);
            self.removed_at(index);
        }
        removed.rev()
    }

    fn shifted_after_insert(&mut self, inserted: usize) {
        for (entry, _) in &mut self.revived_pcs {
            if *entry >= inserted {
                *entry += 1;
            }
        }
        if let Some(revived) = &mut self.revived {
            if revived.index >= inserted {
                revived.index += 1;
            }
        }
    }

    fn removed_at(&mut self, removed: usize) {
        self.revived_pcs.retain_mut(|(entry, _)| {
            if *entry > removed {
                *entry -= 1;
                true
            } else {
                *entry != removed
            }
        });
    }

    fn revived_pc(&self, index: usize) -> Option<u16> {
        self.revived_pcs
            .iter()
            .rev()
            .find_map(|&(entry, pc)| (entry == index).then_some(pc))
    }
}

/// `marks`' lines with each `(before, line)` of `dropped` placed after its first `before` marks.
pub(super) fn interleave_dropped_lines(marks: &[(u16, u16)], dropped: &[(usize, u16)]) -> Vec<u16> {
    let mut lines = Vec::with_capacity(marks.len() + dropped.len());
    let mut dropped = dropped.iter().peekable();
    for (index, &(_, line)) in marks.iter().enumerate() {
        while let Some(&(_, dead)) = dropped.next_if(|&&(before, _)| before <= index) {
            lines.push(dead);
        }
        lines.push(line);
    }
    lines.extend(dropped.map(|&(_, dead)| dead));
    lines
}

#[cfg(test)]
mod tests {
    use super::super::{ClassWriter, CodeBuilder, ACC_PUBLIC, ACC_STATIC};

    #[test]
    fn a_line_for_a_dead_initializer_return_is_not_written() {
        let mut code = CodeBuilder::new(0);
        code.aconst_null();
        code.athrow();
        let dead_return = code.bytes.len() as u16;
        code.ret_void();
        code.link();

        let mut writer = ClassWriter::new("DeadReturn", "java/lang/Object");
        writer.add_method(ACC_STATIC, "<clinit>", "()V", &code);
        writer.set_method_lines("<clinit>", "()V", &[(0, 3), (dead_return, 4)]);
        let initializer =
            crate::jvm::classreader::read_method_code(&writer.finish(), "<clinit>", "()V")
                .expect("class initializer");
        assert_eq!(initializer.lines, vec![(0, 3)]);
    }

    #[test]
    fn a_repeated_inline_line_moves_to_the_instruction_after_its_anchor() {
        let mut code = CodeBuilder::new(0);
        code.inlined_line(4);
        code.inlined_line(4);
        code.nop();
        code.resume_inlined_line_after_trailing_nop(4);
        assert_eq!(code.line_marks(), &[(0, 4), (1, 4)]);
        assert_eq!(
            code.inlined_line_marks().collect::<Vec<_>>(),
            [(0, 4), (1, 4)]
        );
    }

    #[test]
    fn resuming_an_inlined_line_after_its_anchor_puts_that_line_in_effect() {
        let mut code = CodeBuilder::new(0);
        code.mark_line(4);
        code.nop();
        code.forget_line();
        code.resume_inlined_line_after_trailing_nop(4);
        code.mark_line(4);
        assert_eq!(code.line_marks(), &[(0, 4), (1, 4)]);
    }

    #[test]
    fn a_line_mark_can_identify_its_trailing_nop_anchor() {
        let mut code = CodeBuilder::new(0);
        code.mark_line(4);
        code.nop();
        assert!(code.line_anchored_by_trailing_nop(4));
        assert!(!code.line_anchored_by_trailing_nop(5));
        code.dup();
        assert!(!code.line_anchored_by_trailing_nop(4));
    }

    /// kotlinc copies an inlined body's lines into the source map before removing dead code, so
    /// a line left behind a non-local return still takes its place among the copier's lines.
    #[test]
    fn an_inlined_line_of_dead_code_is_kept_for_the_source_map_copier() {
        let mut code = CodeBuilder::new(0);
        code.mark_line(3);
        code.inlined_line(44);
        code.ret_void();
        code.inlined_line(45);
        assert_eq!(code.line_marks(), &[(0, 3), (0, 44)]);
        assert_eq!(code.copier_lines(), vec![3, 44, 45]);
    }

    /// The line unreachable code put in effect last survives kotlinc's dead-code pass when
    /// reachable code resumes with an instruction, at offset 0 where it stood.
    #[test]
    fn the_last_line_of_dead_code_stays_at_offset_zero_before_the_code_that_resumes() {
        let mut code = CodeBuilder::new(0);
        let resumed = code.new_label();
        code.mark_line(3);
        code.goto(resumed);
        code.begin_kept_dead_lines();
        code.mark_line(6);
        code.mark_line(7);
        code.aconst_null();
        code.end_kept_dead_lines();
        code.bind(resumed);
        code.mark_line(7);
        code.nop();
        code.mark_line(8);
        code.ret_void();
        assert_eq!(code.line_marks(), &[(0, 3), (0, 7), (4, 8)]);
    }

    /// Dead code krusty drops that is not a copy kotlinc's dead-code pass removes (an `else` its
    /// constant condition rules out) leaves no line where reachable code resumes.
    #[test]
    fn dead_code_outside_a_kept_copy_leaves_no_line() {
        let mut code = CodeBuilder::new(0);
        let resumed = code.new_label();
        code.mark_line(3);
        code.goto(resumed);
        code.mark_line(7);
        code.aconst_null();
        code.bind(resumed);
        code.nop();
        code.mark_line(8);
        code.ret_void();
        assert_eq!(code.line_marks(), &[(0, 3), (4, 8)]);
    }

    /// A different line dead code marks after a kept copy ends the scan of the copy's last line,
    /// as the line number it stands for does in kotlinc's method.
    #[test]
    fn a_later_dead_line_ends_the_kept_copy_line() {
        let mut code = CodeBuilder::new(0);
        let resumed = code.new_label();
        code.mark_line(3);
        code.goto(resumed);
        code.begin_kept_dead_lines();
        code.mark_line(7);
        code.end_kept_dead_lines();
        code.mark_line(9);
        code.aconst_null();
        code.bind(resumed);
        code.nop();
        code.mark_line(8);
        code.ret_void();
        assert_eq!(code.line_marks(), &[(0, 3), (4, 8)]);
    }

    /// A different line entered where reachable code resumes, before any instruction, removes
    /// the line dead code left in effect.
    #[test]
    fn a_line_marked_where_code_resumes_removes_the_dead_code_line() {
        let mut code = CodeBuilder::new(0);
        let resumed = code.new_label();
        code.mark_line(3);
        code.goto(resumed);
        code.begin_kept_dead_lines();
        code.mark_line(7);
        code.aconst_null();
        code.end_kept_dead_lines();
        code.bind(resumed);
        code.mark_line(8);
        code.ret_void();
        assert_eq!(code.line_marks(), &[(0, 3), (3, 8)]);
    }

    #[test]
    fn marks_at_one_offset_are_all_appended() {
        let mut code = CodeBuilder::new(0);
        code.mark_line(3);
        code.mark_line(4);
        code.aconst_null();
        assert_eq!(code.line_marks(), &[(0, 3), (0, 4)]);
    }

    #[test]
    fn the_line_marked_last_writes_no_second_entry_until_it_is_forgotten() {
        let mut code = CodeBuilder::new(0);
        code.mark_line(3);
        code.aconst_null();
        code.mark_line(3);
        assert_eq!(code.line_marks(), &[(0, 3)]);
        code.forget_line();
        code.mark_line(3);
        code.pop();
        assert_eq!(code.line_marks(), &[(0, 3), (1, 3)]);
    }

    #[test]
    fn an_in_place_call_entry_goes_ahead_of_its_arguments_entries() {
        let mut code = CodeBuilder::new(0);
        let index = code.line_entry_count();
        code.mark_line(5);
        code.aconst_null();
        code.mark_in_place_call_line(index, 0, 6);
        assert_eq!(code.line_marks(), &[(0, 6), (0, 5)]);
    }

    /// `set_kept_dead_lines` preserves outer state across nested regions, and an inlined line inside
    /// dead code survives at offset 0 once control revives at a handler or join.
    #[test]
    fn nested_kept_dead_lines_revive_inlined_line_at_zero() {
        let mut code = CodeBuilder::new(0);
        let target = code.new_label();
        let handler = code.new_label();
        code.mark_line(3);
        code.athrow();
        assert!(!code.keeps_dead_lines());
        let outer = code.set_kept_dead_lines(true);
        assert!(!outer);
        let inner = code.set_kept_dead_lines(true);
        assert!(inner);
        code.copy_inlined_line(6, handler);
        code.goto(target);
        assert_eq!(code.dead_jump_targets, vec![target]);
        assert!(code.set_kept_dead_lines(inner));
        assert!(code.keeps_dead_lines());
        assert!(code.set_kept_dead_lines(outer));
        assert!(!code.keeps_dead_lines());

        code.bind_external_target(handler);
        code.bind(target);
        code.ret_void();
        assert_eq!(code.line_marks(), &[(0, 3), (0, 6)]);
    }

    /// A return's line stated after an inlined cleanup stays when the caller's line follows it,
    /// and is dropped by the lambda's dead-code removal only where it is not such a return's.
    #[test]
    fn a_return_line_after_an_inlined_cleanup_survives_the_callers_resumption_line() {
        let mut code = CodeBuilder::new(0);
        code.mark_line(15);
        code.athrow();
        let kept = code.set_kept_dead_lines(true);
        code.mark_line(16);
        code.set_kept_dead_lines(kept);
        code.keep_dead_lines_after_cleanup();
        code.drop_dead_lines();
        let kept = code.set_kept_dead_lines(true);
        code.mark_line(14);
        code.set_kept_dead_lines(kept);
        code.revive_dead_line();
        code.ret_void();
        assert_eq!(code.line_marks(), &[(0, 15), (0, 16), (0, 14)]);
    }

    #[test]
    fn dead_lines_of_a_lambda_body_are_dropped_before_the_callers_resumption_line() {
        let mut code = CodeBuilder::new(0);
        code.mark_line(15);
        code.athrow();
        let kept = code.set_kept_dead_lines(true);
        code.mark_line(16);
        code.set_kept_dead_lines(kept);
        code.drop_dead_lines();
        let kept = code.set_kept_dead_lines(true);
        code.mark_line(14);
        code.set_kept_dead_lines(kept);
        code.revive_dead_line();
        code.ret_void();
        assert_eq!(code.line_marks(), &[(0, 15), (0, 14)]);
    }

    #[test]
    fn implicit_void_return_provenance_is_not_inferred_from_the_last_opcode() {
        let mut writer = ClassWriter::new("FooKt", "java/lang/Object");

        let mut implicit = CodeBuilder::new(0);
        implicit.implicit_ret_void();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "implicit", "()V", &implicit);
        assert_eq!(
            writer.method_implicit_void_return_pc("implicit", "()V"),
            Some(0)
        );

        let mut explicit = CodeBuilder::new(0);
        explicit.ret_void();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "explicit", "()V", &explicit);
        assert_eq!(
            writer.method_implicit_void_return_pc("explicit", "()V"),
            None
        );

        let mut diverging = CodeBuilder::new(0);
        diverging.aconst_null();
        diverging.athrow();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "diverging", "()V", &diverging);
        assert_eq!(
            writer.method_implicit_void_return_pc("diverging", "()V"),
            None
        );
    }
}
