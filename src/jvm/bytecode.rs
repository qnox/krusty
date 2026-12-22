//! Structural operations over encoded JVM instructions.
//!
//! This boundary is deliberately independent of the emitter and inliner. Readers, relocators,
//! coroutine-marker scans, and classfile debug-table code all need to walk the same byte stream;
//! none of those consumers owns the JVM instruction format.

/// The length in bytes of the instruction at `pc` (opcode + operands), including the
/// variable-length `tableswitch`/`lookupswitch`/`wide` forms. Returns `None` for an out-of-range,
/// malformed, or truncated instruction.
pub fn instruction_len(code: &[u8], pc: usize) -> Option<usize> {
    let op = *code.get(pc)?;
    let len = match op {
        0xc4 => match code.get(pc + 1)? {
            0x84 => 6,
            0x15..=0x19 | 0x36..=0x3a | 0xa9 => 4,
            _ => return None,
        },
        0xaa => {
            let base = pc.checked_add(1)?;
            let pad = (4 - (base % 4)) % 4;
            let operands = base.checked_add(pad)?;
            let low = i32::from_be_bytes(code.get(operands + 4..operands + 8)?.try_into().ok()?);
            let high = i32::from_be_bytes(code.get(operands + 8..operands + 12)?.try_into().ok()?);
            let count = i64::from(high) - i64::from(low) + 1;
            let count = usize::try_from(count).ok().filter(|count| *count > 0)?;
            operands
                .checked_add(12)?
                .checked_add(count.checked_mul(4)?)?
                .checked_sub(pc)?
        }
        0xab => {
            let base = pc.checked_add(1)?;
            let pad = (4 - (base % 4)) % 4;
            let operands = base.checked_add(pad)?;
            let pairs = i32::from_be_bytes(code.get(operands + 4..operands + 8)?.try_into().ok()?);
            let pairs = usize::try_from(pairs).ok()?;
            operands
                .checked_add(8)?
                .checked_add(pairs.checked_mul(8)?)?
                .checked_sub(pc)?
        }
        0x10 | 0x12 | 0x15..=0x19 | 0x36..=0x3a | 0xa9 | 0xbc => 2,
        0x11
        | 0x13
        | 0x14
        | 0x84
        | 0x99..=0xa8
        | 0xb2..=0xb8
        | 0xbb
        | 0xbd
        | 0xc0
        | 0xc1
        | 0xc6
        | 0xc7 => 3,
        0xc5 => 4,
        // krusty's temporary coroutine-site marker (`impdep1` + kind + ordinal).
        0xfe => 4,
        // krusty's stand-in for one of kotlinc's `InlineMarker` calls (`impdep2` + kind).
        CODEGEN_MARKER_OP => 2,
        0xb9 | 0xba | 0xc8 | 0xc9 => 5,
        _ => 1,
    };
    pc.checked_add(len).filter(|end| *end <= code.len())?;
    Some(len)
}

/// The opcode krusty writes in place of a call of kotlinc's `kotlin/jvm/internal/InlineMarker`.
///
/// kotlinc's codegen leaves those calls in a body for the passes that follow it: the coroutine
/// transformer and FixStack read them and delete every one. Writing the calls themselves would
/// intern `InlineMarker` into the class's constant pool, where kotlinc's final class has no such
/// entry. `impdep2` (`0xff`) is reserved by JVMS §6.2 for an implementation's own use, so it is
/// written instead, and a body read into a method node gets the call back (see [`CodegenMarker`]).
pub(crate) const CODEGEN_MARKER_OP: u8 = 0xff;

/// Which `InlineMarker` method a [`CODEGEN_MARKER_OP`] stands for; its one operand byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodegenMarker {
    /// `mark(I)V`: the id is pushed by an ordinary constant instruction before it.
    Mark = 1,
    BeforeInlineCall = 2,
    AfterInlineCall = 3,
    /// An opening marker whose stack slots were reserved in the emitter before the inline
    /// lambda's frame marker was allocated. It is an internal transport distinction: both forms
    /// decode to stack-normalization boundaries and are removed before the class is written.
    BeforeInlineCallWithReservedLocals = 4,
    /// Save the non-empty operand stack before entering a `try` region.
    SaveStackBeforeTry = 5,
    /// Reload the saved operand stack on entry to a `try` body or its typed `catch` handlers.
    RestoreStackInTryCatch = 6,
}

impl CodegenMarker {
    pub const OWNER: &'static str = "kotlin/jvm/internal/InlineMarker";

    pub(crate) fn from_operand(operand: u8) -> Option<CodegenMarker> {
        Some(match operand {
            1 => CodegenMarker::Mark,
            2 => CodegenMarker::BeforeInlineCall,
            3 => CodegenMarker::AfterInlineCall,
            4 => CodegenMarker::BeforeInlineCallWithReservedLocals,
            5 => CodegenMarker::SaveStackBeforeTry,
            6 => CodegenMarker::RestoreStackInTryCatch,
            _ => return None,
        })
    }

    /// The `InlineMarker` method's name and descriptor.
    pub fn method(self) -> (&'static str, &'static str) {
        match self {
            CodegenMarker::Mark => ("mark", "(I)V"),
            CodegenMarker::BeforeInlineCall => ("beforeInlineCall", "()V"),
            CodegenMarker::AfterInlineCall => ("afterInlineCall", "()V"),
            CodegenMarker::BeforeInlineCallWithReservedLocals => {
                ("beforeInlineCallWithReservedLocals", "()V")
            }
            CodegenMarker::SaveStackBeforeTry => ("saveStackBeforeTry", "()V"),
            CodegenMarker::RestoreStackInTryCatch => ("restoreStackInTryCatch", "()V"),
        }
    }
}

/// One side of an `InlineMarker.beforeInlineCall`/`afterInlineCall` bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineCallBracket {
    Open,
    Close,
}

impl InlineCallBracket {
    /// The bracket side a decoded instruction is, if it is one.
    pub(crate) fn of_insn(insn: &crate::jvm::inline::Insn) -> Option<InlineCallBracket> {
        let crate::jvm::inline::Insn::Plain { op, operands } = insn else {
            return None;
        };
        if *op != CODEGEN_MARKER_OP {
            return None;
        }
        match CodegenMarker::from_operand(*operands.first()?)? {
            CodegenMarker::BeforeInlineCall | CodegenMarker::BeforeInlineCallWithReservedLocals => {
                Some(InlineCallBracket::Open)
            }
            CodegenMarker::AfterInlineCall => Some(InlineCallBracket::Close),
            CodegenMarker::Mark
            | CodegenMarker::SaveStackBeforeTry
            | CodegenMarker::RestoreStackInTryCatch => None,
        }
    }
}

/// One marker for operand-stack save/restore across a `try`/`catch` block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TryStackMarker {
    Save,
    Restore,
}

impl TryStackMarker {
    /// The `try`-stack marker a decoded instruction is, if it is one.
    pub(crate) fn of_insn(insn: &crate::jvm::inline::Insn) -> Option<TryStackMarker> {
        let crate::jvm::inline::Insn::Plain { op, operands } = insn else {
            return None;
        };
        if *op != CODEGEN_MARKER_OP {
            return None;
        }
        match CodegenMarker::from_operand(*operands.first()?)? {
            CodegenMarker::SaveStackBeforeTry => Some(TryStackMarker::Save),
            CodegenMarker::RestoreStackInTryCatch => Some(TryStackMarker::Restore),
            _ => None,
        }
    }

    /// The `try`-stack marker a `MethodNode` node is, if it is one.
    pub(crate) fn of_node(node: &crate::jvm::method_node::Node) -> Option<TryStackMarker> {
        let crate::jvm::method_node::Node::Insn(crate::jvm::method_node::Insn::Method {
            op: 0xb8,
            owner,
            name,
            desc,
            interface: false,
        }) = node
        else {
            return None;
        };
        if owner != CodegenMarker::OWNER || desc != "()V" {
            return None;
        }
        match name.as_str() {
            "saveStackBeforeTry" => Some(TryStackMarker::Save),
            "restoreStackInTryCatch" => Some(TryStackMarker::Restore),
            _ => None,
        }
    }
}

/// Pairs each `RestoreStackInTryCatch` marker (both the one at the start of the `try` body and the
/// ones after each typed `catch`'s exception store) with the `SaveStackBeforeTry` marker emitted
/// immediately before that `try` block's opening `nop`.
#[derive(Clone, Debug, Default)]
pub(crate) struct TryStackPairs {
    /// By index: which `try`-stack marker it is.
    markers: Vec<Option<TryStackMarker>>,
    /// By `Restore` index: the paired `Save` index.
    save_of_restore: Vec<Option<usize>>,
}

impl TryStackPairs {
    /// Pair `Save` and `Restore` markers across a body of length `len`.
    pub(crate) fn pair(
        len: usize,
        mut marker_at: impl FnMut(usize) -> Option<TryStackMarker>,
        mut is_real_insn: impl FnMut(usize) -> bool,
        mut skip_handler_preamble: impl FnMut(usize) -> Option<usize>,
        try_ranges: impl IntoIterator<Item = (usize, usize)>,
    ) -> TryStackPairs {
        let mut markers = Vec::new();
        let mut first_marker = None;
        for index in 0..len {
            if let Some(marker) = marker_at(index) {
                if first_marker.is_none() {
                    markers = vec![None; index];
                    first_marker = Some(index);
                }
                markers.push(Some(marker));
            } else if first_marker.is_some() {
                markers.push(None);
            }
        }
        if first_marker.is_none() {
            return Self::default();
        }
        let mut save_of_restore = vec![None; len];
        let mut save_at_start = std::collections::HashMap::new();
        let next_real_insn = |from: usize,
                              is_real: &mut dyn FnMut(usize) -> bool|
         -> Option<usize> { (from..len).find(|&idx| is_real(idx)) };
        for (save_idx, marker) in markers.iter().enumerate() {
            if *marker != Some(TryStackMarker::Save) {
                continue;
            }
            let Some(first_insn) = next_real_insn(save_idx + 1, &mut is_real_insn) else {
                continue;
            };
            save_at_start.insert(first_insn, save_idx);
            if let Some(restore_idx) = next_real_insn(first_insn + 1, &mut is_real_insn) {
                if markers[restore_idx] == Some(TryStackMarker::Restore) {
                    save_of_restore[restore_idx] = Some(save_idx);
                }
            }
        }
        for (start_idx, handler_idx) in try_ranges {
            let Some(start_insn) = next_real_insn(start_idx, &mut is_real_insn) else {
                continue;
            };
            let Some(&save_idx) = save_at_start.get(&start_insn) else {
                continue;
            };
            if let Some(after_preamble) = skip_handler_preamble(handler_idx) {
                if let Some(restore_idx) = next_real_insn(after_preamble, &mut is_real_insn) {
                    if markers[restore_idx] == Some(TryStackMarker::Restore) {
                        save_of_restore[restore_idx] = Some(save_idx);
                    }
                }
            }
        }
        TryStackPairs {
            markers,
            save_of_restore,
        }
    }

    /// Pair `Save` and `Restore` markers over decoded instructions.
    pub(crate) fn of_insns(
        insns: &[crate::jvm::inline::Insn],
        try_ranges: impl IntoIterator<Item = (usize, usize)>,
    ) -> TryStackPairs {
        let is_astore = |insn: &crate::jvm::inline::Insn| {
            matches!(
                insn,
                crate::jvm::inline::Insn::Plain {
                    op: 0x3a | 0x4b..=0x4e,
                    ..
                }
            ) || matches!(
                insn,
                crate::jvm::inline::Insn::Plain {
                    op: 0xc4,
                    operands,
                } if operands.first().copied() == Some(0x3a)
            )
        };
        let is_reified_preamble = |from: usize| -> bool {
            let Some(i0) = insns.get(from) else {
                return false;
            };
            let Some(i1) = insns.get(from + 1) else {
                return false;
            };
            let Some(i2) = insns.get(from + 2) else {
                return false;
            };
            let is_push_int = matches!(
                i0,
                crate::jvm::inline::Insn::Plain {
                    op: 0x02..=0x08 | 0x10..=0x13,
                    ..
                }
            );
            let is_ldc = matches!(
                i1,
                crate::jvm::inline::Insn::Plain {
                    op: 0x12 | 0x13,
                    ..
                }
            );
            let is_invokestatic = matches!(i2, crate::jvm::inline::Insn::Plain { op: 0xb8, .. });
            is_push_int && is_ldc && is_invokestatic
        };
        TryStackPairs::pair(
            insns.len(),
            |idx| TryStackMarker::of_insn(&insns[idx]),
            |_| true,
            |handler_idx| {
                let first = insns.get(handler_idx)?;
                if is_astore(first) {
                    Some(handler_idx + 1)
                } else if is_reified_preamble(handler_idx)
                    && insns.get(handler_idx + 3).is_some_and(is_astore)
                {
                    Some(handler_idx + 4)
                } else {
                    None
                }
            },
            try_ranges,
        )
    }

    /// Pair `Save` and `Restore` markers over `MethodNode` nodes.
    pub(crate) fn of_nodes(
        nodes: &[crate::jvm::method_node::Node],
        try_ranges: impl IntoIterator<Item = (usize, usize)>,
    ) -> TryStackPairs {
        use crate::jvm::method_node::{Insn as MInsn, Node};
        let next_real = |from: usize| -> Option<usize> {
            (from..nodes.len()).find(|&idx| matches!(nodes[idx], Node::Insn(_)))
        };
        TryStackPairs::pair(
            nodes.len(),
            |idx| TryStackMarker::of_node(&nodes[idx]),
            |idx| matches!(nodes[idx], Node::Insn(_)),
            |handler_idx| {
                let first = next_real(handler_idx)?;
                if matches!(nodes[first], Node::Insn(MInsn::Var { op: 0x3a, .. })) {
                    return Some(first + 1);
                }
                let second = next_real(first + 1)?;
                let third = next_real(second + 1)?;
                let fourth = next_real(third + 1)?;
                let is_reified = matches!(
                    &nodes[third],
                    Node::Insn(MInsn::Method {
                        op: 0xb8,
                        owner,
                        name,
                        desc,
                        interface: false,
                    }) if owner == "kotlin/jvm/internal/Intrinsics"
                        && name == "reifiedOperationMarker"
                        && desc == "(ILjava/lang/String;)V"
                );
                if is_reified && matches!(nodes[fourth], Node::Insn(MInsn::Var { op: 0x3a, .. })) {
                    Some(fourth + 1)
                } else {
                    None
                }
            },
            try_ranges,
        )
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.markers.is_empty()
    }

    pub(crate) fn save_of(&self, restore_idx: usize) -> Option<usize> {
        self.save_of_restore.get(restore_idx).copied().flatten()
    }

    /// The first `Restore` index that has no paired `Save`, if any.
    pub(crate) fn first_unpaired_restore(&self) -> Option<usize> {
        self.markers.iter().enumerate().find_map(|(idx, marker)| {
            (*marker == Some(TryStackMarker::Restore) && self.save_of(idx).is_none()).then_some(idx)
        })
    }

    /// Follow the instruction at `index` on `stack`: `Save` clears `stack` and returns what was
    /// saved; `Restore` replaces `stack` with what its paired `Save` captured.
    pub(crate) fn follow<T: Clone>(
        &self,
        index: usize,
        stack: &mut Vec<T>,
        before_save: impl FnOnce(usize) -> Option<Vec<T>>,
    ) -> Result<Option<Vec<T>>, UnpairedInlineCallMarker> {
        match self.markers.get(index).copied().flatten() {
            None => Ok(None),
            Some(TryStackMarker::Save) => Ok(Some(std::mem::take(stack))),
            Some(TryStackMarker::Restore) => {
                let saved = self
                    .save_of(index)
                    .and_then(before_save)
                    .ok_or(UnpairedInlineCallMarker)?;
                *stack = saved;
                Ok(None)
            }
        }
    }
}

/// A closing `afterInlineCall` with no `beforeInlineCall` opening it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnpairedInlineCallMarker;

/// The `beforeInlineCall`/`afterInlineCall` brackets of a body, followed as kotlinc's FixStack
/// (`FixStackAnalyzer`) rewrites them when the class is written: the opening marker saves the
/// operand stack into locals and clears it, the closing one reloads the saved values under the
/// bracketed code's result. Every analysis that reads a body still carrying the markers (the frame
/// computation, the coroutine machine's frame typing, the method-node stack shapes) follows them
/// through this one model, so the states they compute are those of the rewritten body, which is
/// what the class file carries.
#[derive(Clone, Debug, Default)]
pub(crate) struct InlineCallBrackets {
    /// By instruction: which side of a bracket it is.
    sides: Vec<Option<InlineCallBracket>>,
    /// By closing instruction: the opening one, by nesting (`FixStackContext`).
    opening: Vec<Option<usize>>,
}

impl InlineCallBrackets {
    /// Pair the brackets of a body given each instruction's side.
    pub(crate) fn pair(
        sides: impl IntoIterator<Item = Option<InlineCallBracket>>,
    ) -> InlineCallBrackets {
        let mut instructions = sides.into_iter().enumerate();
        let Some((first, side)) = instructions.find_map(|(index, side)| Some((index, side?)))
        else {
            return Self::default();
        };
        let sides: Vec<_> = std::iter::repeat_n(None, first)
            .chain(std::iter::once(Some(side)))
            .chain(instructions.map(|(_, side)| side))
            .collect();
        let mut opening = vec![None; sides.len()];
        let mut open = Vec::new();
        for (index, side) in sides.iter().enumerate() {
            match side {
                Some(InlineCallBracket::Open) => open.push(index),
                Some(InlineCallBracket::Close) => opening[index] = open.pop(),
                None => {}
            }
        }
        InlineCallBrackets { sides, opening }
    }

    /// The brackets of a decoded body.
    pub(crate) fn of_insns(insns: &[crate::jvm::inline::Insn]) -> InlineCallBrackets {
        InlineCallBrackets::pair(insns.iter().map(InlineCallBracket::of_insn))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.sides.is_empty()
    }

    /// Follow the instruction at `index` on `stack`, the stack it left (a marker itself is
    /// stack-neutral). An opening marker clears the stack and returns what it saved; a closing one
    /// puts `before_opening(opening)` — the stack before its opening marker — back under the
    /// bracketed code's result. Anything else leaves the stack alone.
    pub(crate) fn follow<T>(
        &self,
        index: usize,
        stack: &mut Vec<T>,
        before_opening: impl FnOnce(usize) -> Option<Vec<T>>,
    ) -> Result<Option<Vec<T>>, UnpairedInlineCallMarker> {
        match self.sides.get(index).copied().flatten() {
            None => Ok(None),
            Some(InlineCallBracket::Open) => Ok(Some(std::mem::take(stack))),
            Some(InlineCallBracket::Close) => {
                let under = self.opening[index]
                    .and_then(before_opening)
                    .ok_or(UnpairedInlineCallMarker)?;
                // The bracketed code's result, normally one value or none; a body that left more
                // is FixStack's to reject, so its values are kept.
                let inner = std::mem::replace(stack, under);
                stack.extend(inner);
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::instruction_len;
    use super::{InlineCallBracket, InlineCallBrackets, UnpairedInlineCallMarker};

    #[test]
    fn marker_free_bodies_do_not_allocate_bracket_tables() {
        let brackets = InlineCallBrackets::pair((0..256).map(|_| None));
        assert_eq!(brackets.sides.capacity(), 0);
        assert_eq!(brackets.opening.capacity(), 0);
        let mut stack = vec!["dest"];
        assert_eq!(
            brackets.follow(255, &mut stack, |_| panic!("no opening marker")),
            Ok(None)
        );
        assert_eq!(stack, ["dest"]);
    }

    #[test]
    fn a_bracket_saves_the_stack_and_puts_it_back_under_the_result() {
        use InlineCallBracket::{Close, Open};
        // 0: push ; 1: open ; 2: push ; 3: open ; 4: push ; 5: close ; 6: close ; 7: close
        let brackets = InlineCallBrackets::pair([
            None,
            Some(Open),
            None,
            Some(Open),
            None,
            Some(Close),
            Some(Close),
            Some(Close),
        ]);
        let before = [
            vec![],
            vec!["dest"],
            vec![],
            vec!["inner"],
            vec![],
            vec!["x"],
            vec!["inner", "x"],
        ];
        let mut stack = vec!["dest"];
        assert_eq!(brackets.follow(0, &mut stack, |_| None), Ok(None));
        assert_eq!(
            brackets.follow(1, &mut stack, |_| None),
            Ok(Some(vec!["dest"]))
        );
        assert!(stack.is_empty());
        let mut inner = vec!["x"];
        // The inner closing marker reloads what its own opening saved.
        assert_eq!(
            brackets.follow(5, &mut inner, |opening| Some(before[opening].clone())),
            Ok(None)
        );
        assert_eq!(inner, ["inner", "x"]);
        let mut result = vec!["r"];
        assert_eq!(
            brackets.follow(6, &mut result, |opening| Some(before[opening].clone())),
            Ok(None)
        );
        assert_eq!(result, ["dest", "r"]);
        assert_eq!(
            brackets.follow(7, &mut result, |opening| Some(before[opening].clone())),
            Err(UnpairedInlineCallMarker)
        );
    }

    #[test]
    fn instruction_lengths_cover_switches_wide_forms_and_malformed_operands() {
        assert_eq!(instruction_len(&[0x10, 0x05], 0), Some(2));
        assert_eq!(instruction_len(&[0xb8, 0, 6, 0xb1], 0), Some(3));
        assert_eq!(instruction_len(&[0xc4, 0x84, 0, 1, 0, 1], 0), Some(6));
        assert_eq!(instruction_len(&[0xc8, 0, 0, 0, 4], 0), Some(5));
        assert_eq!(instruction_len(&[0x60], 0), Some(1));
        assert_eq!(instruction_len(&[0xc4, 0x60, 0, 1], 0), None);
        assert_eq!(
            instruction_len(&[0xaa, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1], 0,),
            None,
        );
        assert_eq!(
            instruction_len(&[0xab, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff], 0),
            None
        );
    }
}
