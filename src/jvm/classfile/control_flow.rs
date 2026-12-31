//! Label ownership, branches, and offset relocation for a method's bytecode stream.

use super::{CodeBuilder, Label};

/// A pool-relocated inline body and the stack effect of appending it.
///
/// `bytes` already name this method's constant pool. `external_branches` are offsets in those
/// bytes whose destinations belong to the caller. The remaining fields are the body's own peak,
/// the highest local it uses, the words the caller pushed for it, the words it leaves, and whether
/// control falls out of it.
pub struct InlineSplice<'a> {
    pub bytes: &'a [u8],
    pub external_branches: &'a [(usize, Label)],
    pub body_stack: u16,
    pub top_local: u16,
    pub arg_words: i32,
    pub ret_words: i32,
    pub falls_through: bool,
}

impl CodeBuilder {
    /// Whether `label` was bound inside a dropped dead region (see `dead_bound`).
    pub(super) fn is_dead_bound(&self, label: u32) -> bool {
        self.dead_bound
            .get(label as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn owns_label(&self, label: Label) -> bool {
        label.builder == self.id
    }

    pub(super) fn label_index(&self, label: Label) -> usize {
        assert_eq!(
            label.builder, self.id,
            "a label can only be bound by its owning bytecode builder"
        );
        label.index as usize
    }

    /// `nop`: occupies an offset and touches nothing. Its use is the caller's business — an
    /// exception table's bounds are one, since a range delimited by a real instruction of its own
    /// does not depend on what happens to sit next to it.
    pub fn nop(&mut self) {
        self.op(0x00, 0);
    }

    pub fn is_dead(&self) -> bool {
        self.dead
    }

    fn record_bind(&mut self, index: usize) {
        self.next_bind += 1;
        self.bind_sequence[index] = self.next_bind;
    }

    /// When label `index` was bound relative to the others: later labels at one offset stand after
    /// earlier ones. `0` for a label never bound.
    pub(crate) fn bind_sequence(&self, index: usize) -> u32 {
        self.bind_sequence.get(index).copied().unwrap_or(0)
    }

    pub fn new_label(&mut self) -> Label {
        let id = self.labels.len() as u32;
        self.labels.push(usize::MAX);
        self.dead_bound.push(false);
        self.bind_sequence.push(0);
        self.stack_widths.new_label();
        Label {
            builder: self.id,
            index: id,
        }
    }

    /// Bind `l` here. Inside a dropped dead region this revives emission only if control can actually
    /// arrive: some branch to `l` was already emitted. Switch destinations are arrivals too.
    pub fn bind(&mut self, l: Label) {
        let index = self.label_index(l);
        self.labels[index] = self.bytes.len();
        self.record_bind(index);
        if self.dead {
            let branched_here = self.fixups.iter().any(|&(_, target)| target == l)
                || self.switch_fixups.iter().any(|&(_, _, target)| target == l);
            if branched_here {
                self.dead = false;
                self.revive_dead_line();
                self.stack_widths.bind_label(index, true);
            } else {
                self.dead_bound[index] = true;
            }
        }
    }

    /// Bind `l` at an explicit offset that some ALREADY-EMITTED branch targets, whatever the
    /// stream's reachability is now.
    ///
    /// [`Self::bind_at`] declines while the stream is dead, which is right for a label bound where
    /// emission has stopped. A coroutine machine's states are different: their positions are found
    /// after the whole body is emitted — so the stream has just ended in a `return` — and the
    /// dispatch that reaches them was emitted long before.
    pub fn bind_target_at(&mut self, l: Label, offset: usize) {
        let index = self.label_index(l);
        self.labels[index] = offset;
        self.record_bind(index);
        self.dead_bound[index] = false;
    }

    /// Bind `l` as the target of a branch this builder cannot see.
    ///
    /// A coroutine machine's resume state is reached only from the dispatch in the enclosing method,
    /// and is emitted right after the `areturn` that leaves the frame on suspension. That return
    /// makes the stream dead, so the state — reachable in the finished method — would be dropped as
    /// unreachable here. Binding it this way says the arrival exists even though no branch to it has
    /// been emitted.
    pub fn bind_external_target(&mut self, l: Label) {
        let index = self.label_index(l);
        self.labels[index] = self.bytes.len();
        self.record_bind(index);
        if self.dead {
            self.dead = false;
            self.revive_dead_line();
        }
        self.dead_bound[index] = false;
    }

    /// Bind `l` as an exception-handler entry guarding already-bound `[start, end)` ranges.
    pub fn bind_handler(&mut self, l: Label, protects: &[(Label, Label)]) {
        let index = self.label_index(l);
        self.labels[index] = self.bytes.len();
        self.record_bind(index);
        let guards_live_code = protects.iter().any(|&(s, e)| {
            let (s_index, e_index) = (self.label_index(s), self.label_index(e));
            let (s_off, e_off) = (self.labels[s_index], self.labels[e_index]);
            s_off != usize::MAX && s_off < e_off && !self.is_dead_bound(s.index)
        });
        if guards_live_code {
            if self.dead {
                self.dead = false;
                self.revive_dead_line();
            }
        } else if self.dead {
            self.dead_bound[index] = true;
        }
    }

    /// Bind a label at an explicit byte offset inside a live, spliced inline body.
    pub fn bind_at(&mut self, l: Label, offset: usize) {
        if self.dead {
            return;
        }
        let index = self.label_index(l);
        self.labels[index] = offset;
        self.record_bind(index);
    }

    /// Record a jump target from an unreachable `goto` omitted during dead emission.
    pub fn record_dead_jump_target(&mut self, l: Label) {
        self.dead_jump_targets.push(l);
    }

    /// Record the `goto over` kotlinc writes behind a diverging branch, in front of the branch
    /// bound at `next`. It is unreachable, so it is not written, but until dead code is removed it
    /// keeps the instruction before it from falling into `next`.
    pub fn record_dead_goto(&mut self, over: Label, next: Label) {
        self.record_dead_jump_target(over);
        self.flow_ended_labels.push(next);
    }

    pub(super) fn branch(&mut self, opcode: u8, l: Label, delta: i32) {
        if self.dead {
            if self.keeps_dead_lines() {
                self.dead_jump_targets.push(l);
            }
            self.adjust(delta);
            return;
        }
        self.bytes.push(opcode);
        let pos = self.bytes.len();
        self.fixups.push((pos, l));
        self.bytes.extend_from_slice(&[0, 0]);
        self.adjust(delta);
        if self.owns_label(l) {
            let index = self.label_index(l);
            self.stack_widths.record_label(index);
        }
    }

    /// A jump an inlined body names by opcode (`goto` or any conditional), moving the stack by
    /// `delta` words. After a `goto` nothing is reachable until an arrival is bound.
    pub fn jump(&mut self, opcode: u8, l: Label, delta: i32) {
        self.branch(opcode, l, delta);
        if opcode == 0xa7 {
            self.dead = true;
        }
    }

    /// One instruction of an inlined body, already encoded: no branch operand and no padding that
    /// depends on its offset. It moves the stack by `delta` words; after a `terminal` one (`athrow`,
    /// a return) nothing is reachable until an arrival is bound.
    pub fn instruction(&mut self, bytes: &[u8], delta: i32, terminal: bool) {
        if !self.dead {
            self.bytes.extend_from_slice(bytes);
        }
        match bytes.first().copied() {
            Some(0x85 | 0x87 | 0x8c | 0x8d) => self.adjust_pop_push(1, 2),
            Some(0x88 | 0x89 | 0x8e | 0x90) => self.adjust_pop_push(2, 1),
            Some(0x94 | 0x97 | 0x98) => self.adjust_pop_push(4, 1),
            Some(0x2f | 0x31) => self.adjust_pop_push(2, 2),
            _ => self.adjust(delta),
        }
        self.dead |= terminal;
    }

    pub fn goto(&mut self, l: Label) {
        self.branch(0xa7, l, 0);
        self.dead = true;
    }

    /// `tableswitch low..=high`, one target per key in range. The table is four-byte aligned from
    /// the code-array start, and each four-byte target offset is measured from the opcode.
    pub fn tableswitch(&mut self, low: i32, high: i32, default: Label, targets: &[Label]) {
        debug_assert_eq!(
            targets.len() as i64,
            i64::from(high) - i64::from(low) + 1,
            "a tableswitch needs one target per key in low..=high"
        );
        if self.dead {
            if self.keeps_dead_lines() {
                self.dead_jump_targets.push(default);
                self.dead_jump_targets.extend(targets.iter().copied());
            }
            self.adjust(-1);
            return;
        }
        let opcode = self.bytes.len();
        self.bytes.push(0xaa);
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        self.switch_operand(opcode, default);
        self.bytes.extend_from_slice(&low.to_be_bytes());
        self.bytes.extend_from_slice(&high.to_be_bytes());
        for &target in targets {
            self.switch_operand(opcode, target);
        }
        self.adjust(-1);
        if self.owns_label(default) {
            let index = self.label_index(default);
            self.stack_widths.record_label(index);
        }
        for &target in targets {
            if self.owns_label(target) {
                let index = self.label_index(target);
                self.stack_widths.record_label(index);
            }
        }
        self.dead = true;
    }

    /// `lookupswitch` over explicit keys. The JVM requires ascending key order.
    pub fn lookupswitch(&mut self, default: Label, pairs: &[(i32, Label)]) {
        debug_assert!(
            pairs.windows(2).all(|w| w[0].0 < w[1].0),
            "a lookupswitch needs its keys in ascending order"
        );
        if self.dead {
            if self.keeps_dead_lines() {
                self.dead_jump_targets.push(default);
                self.dead_jump_targets
                    .extend(pairs.iter().map(|&(_, target)| target));
            }
            self.adjust(-1);
            return;
        }
        let opcode = self.bytes.len();
        self.bytes.push(0xab);
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        self.switch_operand(opcode, default);
        self.bytes
            .extend_from_slice(&(pairs.len() as i32).to_be_bytes());
        for &(key, target) in pairs {
            self.bytes.extend_from_slice(&key.to_be_bytes());
            self.switch_operand(opcode, target);
        }
        self.adjust(-1);
        if self.owns_label(default) {
            let index = self.label_index(default);
            self.stack_widths.record_label(index);
        }
        for &(_, target) in pairs {
            if self.owns_label(target) {
                let index = self.label_index(target);
                self.stack_widths.record_label(index);
            }
        }
        self.dead = true;
    }

    fn switch_operand(&mut self, opcode: usize, l: Label) {
        self.switch_fixups.push((self.bytes.len(), opcode, l));
        self.bytes.extend_from_slice(&[0, 0, 0, 0]);
    }

    pub fn ifeq(&mut self, l: Label) {
        self.branch(0x99, l, -1);
    }
    pub fn ifne(&mut self, l: Label) {
        self.branch(0x9a, l, -1);
    }
    pub fn if_icmpeq(&mut self, l: Label) {
        self.branch(0x9f, l, -2);
    }
    pub fn if_icmpne(&mut self, l: Label) {
        self.branch(0xa0, l, -2);
    }
    pub fn if_icmplt(&mut self, l: Label) {
        self.branch(0xa1, l, -2);
    }
    pub fn if_icmpge(&mut self, l: Label) {
        self.branch(0xa2, l, -2);
    }
    pub fn if_icmpgt(&mut self, l: Label) {
        self.branch(0xa3, l, -2);
    }
    pub fn if_icmple(&mut self, l: Label) {
        self.branch(0xa4, l, -2);
    }
    pub fn lcmp(&mut self) {
        self.op_pop_push(0x94, 4, 1);
    }
    pub fn dcmpg(&mut self) {
        self.op_pop_push(0x98, 4, 1);
    }
    pub fn dcmpl(&mut self) {
        self.op_pop_push(0x97, 4, 1);
    }
    pub fn ifnull(&mut self, l: Label) {
        self.branch(0xc6, l, -1);
    }
    pub fn ifnonnull(&mut self, l: Label) {
        self.branch(0xc7, l, -1);
    }
    pub fn iflt(&mut self, l: Label) {
        self.branch(0x9b, l, -1);
    }
    pub fn ifge(&mut self, l: Label) {
        self.branch(0x9c, l, -1);
    }
    pub fn ifgt(&mut self, l: Label) {
        self.branch(0x9d, l, -1);
    }
    pub fn ifle(&mut self, l: Label) {
        self.branch(0x9e, l, -1);
    }

    /// Append a pool-relocated inline body whose arguments are already on the stack.
    pub fn splice_inline(&mut self, splice: InlineSplice<'_>) {
        let InlineSplice {
            bytes,
            external_branches,
            body_stack,
            top_local,
            arg_words,
            ret_words,
            falls_through,
        } = splice;
        let baseline = self.cur_stack - arg_words;
        // A dead splice has unbound inner frames/handlers and no pushed arguments to consume;
        // only its height bookkeeping survives for the enclosing emitter.
        if self.dead {
            self.cur_stack = baseline + ret_words;
            self.stack_widths.pop_and_push(arg_words, ret_words as u8);
            return;
        }
        self.fixups.extend(external_branches.iter().copied());
        if top_local > self.max_locals {
            self.max_locals = top_local;
        }
        // Peak is the larger of the args-present prologue height and the body's internal peak.
        let peak = (baseline + arg_words).max(baseline + body_stack as i32);
        if peak > self.max_stack as i32 {
            self.max_stack = peak as u16;
        }
        self.bytes.extend_from_slice(bytes);
        self.cur_stack = baseline + ret_words;
        self.stack_widths.pop_and_push(arg_words, ret_words as u8);
        if self.cur_stack > self.max_stack as i32 {
            self.max_stack = self.cur_stack as u16;
        }
        self.dead |= !falls_through;
    }

    /// Resolve all branch offsets whose destinations belong to this builder.
    pub fn link_local_branches(&mut self) {
        for &(pos, label) in &self.fixups {
            if label.builder != self.id {
                continue;
            }
            let target = self.labels[label.index as usize];
            debug_assert!(target != usize::MAX, "unbound label {}", label.index);
            let off = target as i64 - (pos - 1) as i64;
            let bytes = (off as i16).to_be_bytes();
            self.bytes[pos..pos + 2].copy_from_slice(&bytes);
        }
        for &(pos, opcode, label) in &self.switch_fixups {
            if label.builder != self.id {
                continue;
            }
            let target = self.labels[label.index as usize];
            debug_assert!(target != usize::MAX, "unbound label {}", label.index);
            let off = (target as i64 - opcode as i64) as i32;
            self.bytes[pos..pos + 4].copy_from_slice(&off.to_be_bytes());
        }
    }

    /// The bytes with every local branch resolved, without touching the builder.
    ///
    /// A pass that reads the body's control flow before the method is linked — the coroutine
    /// machine's discovery runs on the first emission, whose bytes are then discarded — would
    /// otherwise decode every forward branch as a placeholder `[0, 0]`, which is a branch to itself.
    /// `None` when a destination is still unbound, so such a pass declines rather than analyzes a
    /// graph that is not the method's.
    pub fn resolved_bytes(&self) -> Option<Vec<u8>> {
        let mut bytes = self.bytes.clone();
        for &(pos, label) in &self.fixups {
            if label.builder != self.id {
                continue;
            }
            let target = *self.labels.get(label.index as usize)?;
            if target == usize::MAX {
                return None;
            }
            let off = i16::try_from(target as i64 - (pos - 1) as i64).ok()?;
            bytes
                .get_mut(pos..pos + 2)?
                .copy_from_slice(&off.to_be_bytes());
        }
        for &(pos, opcode, label) in &self.switch_fixups {
            if label.builder != self.id {
                continue;
            }
            let target = *self.labels.get(label.index as usize)?;
            if target == usize::MAX {
                return None;
            }
            let off = (target as i64 - opcode as i64) as i32;
            bytes
                .get_mut(pos..pos + 4)?
                .copy_from_slice(&off.to_be_bytes());
        }
        Some(bytes)
    }

    /// Branch operands whose destinations belong to an enclosing bytecode builder.
    pub fn external_branches(&self) -> Vec<(usize, Label)> {
        self.fixups
            .iter()
            .filter(|(_, label)| label.builder != self.id)
            .copied()
            .collect()
    }

    /// Resolve every branch in a completed method; foreign destinations are an ownership error.
    pub fn link(&mut self) {
        assert!(
            self.fixups
                .iter()
                .all(|(_, label)| label.builder == self.id)
                && self
                    .switch_fixups
                    .iter()
                    .all(|(_, _, label)| label.builder == self.id),
            "an external inline branch reached final method linking"
        );
        self.link_local_branches();
    }
}

#[cfg(test)]
mod tests {
    use crate::jvm::classfile::CodeBuilder;

    /// Before `link()` a forward branch's operand is a placeholder, which decodes as a branch to
    /// itself; the resolved view has the real offset and leaves the builder untouched.
    #[test]
    fn resolved_bytes_links_a_forward_branch_without_mutating_the_builder() {
        let mut code = CodeBuilder::new(1);
        let end = code.new_label();
        code.iload(0);
        code.ifeq(end);
        code.nop();
        code.bind(end);
        code.ret_void();
        assert_eq!(code.bytes[2..4], [0, 0]);
        let resolved = code.resolved_bytes().expect("every label is bound");
        // `ifeq` at 1 targets 5: the offset is measured from the opcode.
        assert_eq!(resolved[2..4], [0, 4]);
        assert_eq!(code.bytes[2..4], [0, 0]);
    }

    #[test]
    fn resolved_bytes_declines_while_a_destination_is_unbound() {
        let mut code = CodeBuilder::new(1);
        let later = code.new_label();
        code.iload(0);
        code.ifeq(later);
        assert!(code.resolved_bytes().is_none());
    }
}
