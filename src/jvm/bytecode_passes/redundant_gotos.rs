//! kotlinc's `RedundantGotoMethodTransformer`, over a [`MethodNode`].
//!
//! It walks the instruction list backwards. Labels and `nop`s are transparent; a line number
//! or any other instruction ends the run of labels in front of it. A `goto` whose target is one of
//! the labels right after it does nothing and becomes a `nop`; and every jump to a label that leads
//! straight into a `goto` is threaded to where that `goto` (and any `goto` it leads into in turn)
//! finally goes.
//!
//! The `nop`s a removed `goto` leaves are for the cleanup after it (see `redundant_nops`).
//!
//! Jumps to a `pinned` label are left alone: a `goto` to one is neither redundant nor threaded
//! through, and a jump to one is not threaded. krusty pins the labels that stand after an
//! instruction its null-check rules inserted in front of the jump's original target, where kotlinc
//! would have a line number between them.

use crate::fx_hash::HashMap;
use std::collections::BTreeSet;

use crate::jvm::method_node::{Insn, LabelId, MethodNode, Node};

const GOTO: u8 = 0xa7;
const NOP: u8 = 0x00;

fn goto_target(node: &Node) -> Option<LabelId> {
    match node {
        Node::Insn(Insn::Jump { op: GOTO, target }) => Some(*target),
        _ => None,
    }
}

/// Where a jump to `label` finally goes through the `goto`s `leads_to` names; `None` on a cycle.
/// Results, cycles included, are cached for every label visited, so a long chain is walked once
/// rather than once per jump into it.
fn final_target(
    label: LabelId,
    leads_to: &HashMap<LabelId, LabelId>,
    resolved: &mut HashMap<LabelId, Option<LabelId>>,
) -> Option<LabelId> {
    let mut path = Vec::new();
    let mut seen = BTreeSet::new();
    let mut at = label;
    let result = loop {
        if let Some(result) = resolved.get(&at) {
            break *result;
        }
        if !seen.insert(at) {
            break None;
        }
        let Some(&next) = leads_to.get(&at) else {
            break Some(at);
        };
        path.push(at);
        at = next;
    };
    for label in path {
        resolved.insert(label, result);
    }
    result
}

fn is_nop(node: &Node) -> bool {
    matches!(node, Node::Insn(Insn::Op(NOP)))
}

/// Remove kotlinc's redundant `goto`s from `method` and thread jumps through `goto`s, leaving jumps
/// to a `pinned` label alone; `true` when anything changed.
pub(crate) fn remove(method: &mut MethodNode, pinned: &BTreeSet<LabelId>) -> bool {
    // Backwards: `run` holds the labels standing in front of the next instruction that is not a
    // `nop`. A label leads to a `goto` for a conditional jump (`leads_to`) across `nop`s, and for
    // a `goto` (`leads_to_goto`) across line numbers; `pending` and `pending_goto` are the target
    // of the `goto` that instruction is, for each.
    let mut run: BTreeSet<LabelId> = BTreeSet::new();
    let mut pending: Option<LabelId> = None;
    let mut pending_goto: Option<LabelId> = None;
    let mut leads_to: HashMap<LabelId, LabelId> = HashMap::default();
    let mut leads_to_goto: HashMap<LabelId, LabelId> = HashMap::default();
    let mut redundant: Vec<usize> = Vec::new();
    for (at, node) in method.nodes.iter().enumerate().rev() {
        match node {
            Node::Label(label) => {
                run.insert(*label);
                if let Some(to) = pending {
                    leads_to.insert(*label, to);
                }
                if let Some(to) = pending_goto {
                    leads_to_goto.insert(*label, to);
                }
            }
            _ if goto_target(node).is_some_and(|target| !pinned.contains(&target)) => {
                let target = goto_target(node).expect("matched a goto");
                pending = Some(target);
                pending_goto = Some(target);
                if run.contains(&target) {
                    redundant.push(at);
                } else {
                    run.clear();
                }
            }
            // A `nop` is no instruction for the cleanup after a conditional jump, but it stands
            // between a label and a `goto` behind it for a `goto`, as kotlinc's inliner leaves
            // it in front of the `goto` that replaces a return.
            _ if is_nop(node) => pending_goto = None,
            // A line number is the other way round: a `goto` reads through it, a conditional jump
            // stops at it, and it ends the run of labels a `goto` falls through to.
            Node::Line { .. } => {
                run.clear();
                pending = None;
            }
            Node::Insn(_) => {
                run.clear();
                pending = None;
                pending_goto = None;
            }
        }
    }

    let mut changed = false;
    // Thread every jump through the `goto`s its target leads into.
    let mut resolved = HashMap::default();
    let mut resolved_goto = HashMap::default();
    for node in &mut method.nodes {
        if let Node::Insn(Insn::Jump { op, target }) = node {
            if pinned.contains(target) {
                continue;
            }
            let last = if *op == GOTO {
                final_target(*target, &leads_to_goto, &mut resolved_goto)
            } else {
                final_target(*target, &leads_to, &mut resolved)
            };
            if let Some(last) = last {
                if last != *target {
                    *target = last;
                    changed = true;
                }
            }
        }
    }
    for &at in &redundant {
        method.nodes[at] = Node::Insn(Insn::Op(NOP));
    }
    changed || !redundant.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::bytecode_passes::labelled_body::{labelled_body, ops, LabelledBody};

    const IFEQ: u8 = 0x99;
    const IFNONNULL: u8 = 0xc7;
    const ARETURN: u8 = 0xb0;
    const IRETURN: u8 = 0xac;

    /// The body's instructions after the pass, or `None` when it changed nothing.
    fn run(body: LabelledBody) -> Option<Vec<Insn>> {
        run_pinned(body, &[])
    }

    fn run_pinned(mut body: LabelledBody, pinned: &[usize]) -> Option<Vec<Insn>> {
        let pinned = pinned.iter().map(|&k| body.labels[k]).collect();
        remove(&mut body.method, &pinned).then(|| body.method.instructions().cloned().collect())
    }

    #[test]
    fn a_goto_to_the_next_instruction_becomes_a_nop() {
        // `s ?: "d"` after the null-check fold: 0 aload_0; 1 dup; 2 ifnonnull 6; 3 pop;
        // 4 aconst_null; 5 goto 6; 6 areturn. The `nop` is the cleanup's to remove.
        let body = labelled_body(
            &[
                Ok(0x2a),
                Ok(0x59),
                Err((IFNONNULL, 6)),
                Ok(0x57),
                Ok(0x01),
                Err((GOTO, 6)),
                Ok(ARETURN),
            ],
            &[0],
            Some((0, 7)),
        );
        let mut expected = ops(&[0x2a, 0x59]);
        expected.push(body.jump(IFNONNULL, 6));
        expected.extend(ops(&[0x57, 0x01, NOP, ARETURN]));
        assert_eq!(run(body), Some(expected));
    }

    #[test]
    fn a_line_number_at_a_label_between_keeps_the_goto() {
        // 0 iconst_0; 1 goto 3; 2 (a line starts here) nop; 3 ireturn: the line between ends the
        // run, so nothing changes.
        let body = labelled_body(
            &[Ok(0x03), Err((GOTO, 3)), Ok(NOP), Ok(IRETURN)],
            &[0, 2],
            None,
        );
        assert_eq!(run(body), None);
    }

    #[test]
    fn a_goto_threads_through_a_goto_behind_a_line_number() {
        // 0 iload_0; 1 goto 4; 2 iconst_1; 3 ireturn; 4 (line) goto 6; 5 iconst_2; 6 iconst_0;
        // 7 ireturn. A `goto` reads through the line number in front of the `goto` it leads into.
        let body = labelled_body(
            &[
                Ok(0x1a),
                Err((GOTO, 4)),
                Ok(0x04),
                Ok(IRETURN),
                Err((GOTO, 6)),
                Ok(0x05),
                Ok(0x03),
                Ok(IRETURN),
            ],
            &[0, 4],
            None,
        );
        let mut expected = ops(&[0x1a]);
        expected.push(body.jump(GOTO, 6));
        expected.extend(ops(&[0x04, IRETURN]));
        expected.push(body.jump(GOTO, 6));
        expected.extend(ops(&[0x05, 0x03, IRETURN]));
        assert_eq!(run(body), Some(expected));
    }

    #[test]
    fn a_conditional_jump_does_not_thread_through_a_line_number() {
        // 0 iload_0; 1 ifeq 4; 2 iconst_1; 3 ireturn; 4 (line) goto 6; 5 iconst_2; 6 iconst_0;
        // 7 ireturn. The jump stays at the line number, as it does in kotlinc's safe-call code.
        let body = labelled_body(
            &[
                Ok(0x1a),
                Err((IFEQ, 4)),
                Ok(0x04),
                Ok(IRETURN),
                Err((GOTO, 6)),
                Ok(0x05),
                Ok(0x03),
                Ok(IRETURN),
            ],
            &[0, 4],
            None,
        );
        assert_eq!(run(body), None);
    }

    #[test]
    fn a_goto_does_not_thread_through_a_nop_in_front_of_a_goto() {
        // 0 iload_0; 1 goto 4; 2 iconst_1; 3 ireturn; 4 nop; 5 goto 7; 6 iconst_2; 7 iconst_0;
        // 8 ireturn. The `nop` is what kotlinc's inliner leaves in front of the `goto` that
        // replaces a return: a `goto` to its label stays there.
        let body = labelled_body(
            &[
                Ok(0x1a),
                Err((GOTO, 4)),
                Ok(0x04),
                Ok(IRETURN),
                Ok(NOP),
                Err((GOTO, 7)),
                Ok(0x05),
                Ok(0x03),
                Ok(IRETURN),
            ],
            &[],
            None,
        );
        assert_eq!(run(body), None);
    }

    #[test]
    fn a_goto_alone_on_its_line_becomes_a_nop() {
        // 0 iconst_0; 1 istore_0; 2 (line) goto 3; 3 (line) iload_0; 4 ireturn.
        let body = labelled_body(
            &[Ok(0x03), Ok(0x3b), Err((GOTO, 3)), Ok(0x1a), Ok(IRETURN)],
            &[0, 2, 3],
            None,
        );
        assert_eq!(run(body), Some(ops(&[0x03, 0x3b, NOP, 0x1a, IRETURN])));
    }

    #[test]
    fn a_jump_into_a_goto_goes_where_the_goto_goes() {
        // 0 iload_0; 1 ifeq 4; 2 iconst_1; 3 ireturn; 4 goto 6; 5 iconst_2; 6 iconst_0; 7 ireturn.
        let body = labelled_body(
            &[
                Ok(0x1a),
                Err((IFEQ, 4)),
                Ok(0x04),
                Ok(IRETURN),
                Err((GOTO, 6)),
                Ok(0x05),
                Ok(0x03),
                Ok(IRETURN),
            ],
            &[],
            None,
        );
        let mut expected = ops(&[0x1a]);
        expected.push(body.jump(IFEQ, 6));
        expected.extend(ops(&[0x04, IRETURN]));
        expected.push(body.jump(GOTO, 6));
        expected.extend(ops(&[0x05, 0x03, IRETURN]));
        assert_eq!(run(body), Some(expected));
    }

    #[test]
    fn a_goto_to_a_pinned_label_is_neither_threaded_through_nor_removed() {
        // The jump at 1 would go through the goto at 4 to 6, and the goto at 5 is redundant; both
        // target a pinned label.
        let body = labelled_body(
            &[
                Ok(0x1a),
                Err((IFEQ, 4)),
                Ok(0x04),
                Ok(IRETURN),
                Err((GOTO, 6)),
                Err((GOTO, 6)),
                Ok(0x03),
                Ok(IRETURN),
            ],
            &[],
            None,
        );
        assert_eq!(run_pinned(body, &[6]), None);
    }

    #[test]
    fn a_long_goto_chain_is_resolved_once_and_removed() {
        let links = 4_096;
        let end = links + 1;
        let mut insns = vec![Err((IFEQ, 1))];
        insns.extend((1..=links).map(|at| Err((GOTO, at + 1))));
        insns.push(Ok(ARETURN));
        let body = labelled_body(&insns, &[], None);
        let mut expected = vec![body.jump(IFEQ, end)];
        expected.extend(std::iter::repeat_n(Insn::Op(NOP), links));
        expected.push(Insn::Op(ARETURN));
        assert_eq!(run(body), Some(expected));
    }
}
