//! kotlinc's `ConstantConditionEliminationMethodTransformer` over a [`MethodNode`]: an `int`
//! comparison whose outcome the constants reaching it decide becomes a `goto` or goes.
//!
//! A method is looked at only when it has both an `int` jump (`ifeq`…`ifle`,
//! `if_icmpeq`…`if_icmple`) and an `int` constant. Each round runs the constant-propagation
//! analysis ([`interpreter`]) and, at once:
//!
//! - an `if<cond>` on a known `int` gets a `pop` before it and becomes a `goto` to its target when
//!   the value satisfies the condition, or goes when it does not;
//! - an `if_icmp<cond>` on two known `int`s gets two `pop`s before it and becomes a `goto` or goes
//!   the same way;
//! - an `if_icmp<cond>` whose second operand is a known `0` gets a `pop` before it and becomes the
//!   `if<cond>` of its first operand;
//! - every node the analysis does not reach goes, except a label (line numbers go with the code).
//!
//! - from kotlinc 2.5, a `goto` that carries a known `int` to an `if<cond>` goes straight to the
//!   branch that value takes ([`goto_threading`]).
//!
//! The rounds repeat while a round changes anything, since a jump become a `goto` leaves code
//! unreachable and can make a merge see one value fewer. The popped operands stay for the later
//! passes, which remove a load or constant that is only popped.

mod goto_threading;
mod interpreter;

#[cfg(test)]
mod tests;

use super::analysis::{
    analyze_kept, opcode, AnalyzerError, AnalyzerOptions, FrameView, PlainFrames,
};
use super::opcodes::*;
use crate::jvm::method_node::{Insn, LabelId, MethodNode, Node};
use interpreter::{int_constant, ConstValue, ConstantPropagationInterpreter};
use std::collections::BTreeSet;

const IFLT: u8 = 0x9b;
const IFGE: u8 = 0x9c;
const IFGT: u8 = 0x9d;
const IF_ICMPLT: u8 = 0xa1;
const IF_ICMPGE: u8 = 0xa2;
const IF_ICMPGT: u8 = 0xa3;
const IF_ICMPLE: u8 = 0xa4;

/// What one round does to a jump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rewrite {
    /// Pop this many known operands, then jump unconditionally (`true`) or fall through.
    Decided { pops: usize, jumps: bool },
    /// Pop the known `0`, then compare the first operand with zero by this `if<cond>`.
    WithZero(u8),
}

/// What the pass changed, including the otherwise-unobservable labels it kept when deleting
/// unreachable instructions. Later adjacency-sensitive passes consume this provenance instead of
/// reconstructing whether constant-condition elimination ran from the rewritten body.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Elimination {
    pub(crate) changed: bool,
    /// The frame analysis ran, so it deleted every unreachable instruction: the dead `nop` kotlinc
    /// writes after a return no longer stands between that return and the next label.
    pub(crate) dead_code_removed: bool,
    pub(crate) preserved_unreachable_labels: BTreeSet<LabelId>,
}

/// Whether `value` satisfies the `if<cond>` `op` (`IFEQ`…`IFLE`).
fn holds_against_zero(op: u8, value: i32) -> bool {
    match op {
        IFEQ => value == 0,
        IFNE => value != 0,
        IFLT => value < 0,
        IFGE => value >= 0,
        IFGT => value > 0,
        _ => value <= 0,
    }
}

/// Whether `first <cond> second` holds for the `if_icmp<cond>` `op` (`IF_ICMPEQ`…`IF_ICMPLE`).
fn holds(op: u8, first: i32, second: i32) -> bool {
    match op {
        IF_ICMPEQ => first == second,
        IF_ICMPNE => first != second,
        IF_ICMPLT => first < second,
        IF_ICMPGE => first >= second,
        IF_ICMPGT => first > second,
        _ => first <= second,
    }
}

/// The `if<cond>` comparing with zero as the `if_icmp<cond>` `op` compares with its second operand.
fn against_zero(op: u8) -> u8 {
    op - IF_ICMPEQ + IFEQ
}

fn is_zero_jump(op: u8) -> bool {
    (IFEQ..=IFLE).contains(&op)
}

fn is_binary_jump(op: u8) -> bool {
    (IF_ICMPEQ..=IF_ICMPLE).contains(&op)
}

/// kotlinc's `hasOptimizableConditions`: an `int` jump and an `int` constant.
fn has_optimizable_conditions(method: &MethodNode) -> bool {
    method.instructions().any(|insn| {
        let op = opcode(insn);
        matches!(insn, Insn::Jump { .. }) && (is_zero_jump(op) || is_binary_jump(op))
    }) && method
        .instructions()
        .any(|insn| int_constant(insn).is_some())
}

/// The value `depth` entries below the top of `frame`'s stack.
fn peek<'a>(frame: FrameView<'a, ConstValue>, depth: usize) -> Option<&'a ConstValue> {
    frame.stack.iter().rev().nth(depth)
}

/// What the jump `op` becomes before `frame`, if the constants decide anything.
fn rewrite(op: u8, frame: FrameView<'_, ConstValue>) -> Option<Rewrite> {
    if is_zero_jump(op) {
        let value = peek(frame, 0)?.known()?;
        return Some(Rewrite::Decided {
            pops: 1,
            jumps: holds_against_zero(op, value),
        });
    }
    if !is_binary_jump(op) {
        return None;
    }
    let first = peek(frame, 1)?.known();
    let second = peek(frame, 0)?.known();
    match (first, second) {
        (Some(first), Some(second)) => Some(Rewrite::Decided {
            pops: 2,
            jumps: holds(op, first, second),
        }),
        (_, Some(0)) => Some(Rewrite::WithZero(against_zero(op))),
        _ => None,
    }
}

/// For each node, whether it is a label directly beside a reached one, with only labels between,
/// right after a `goto`. kotlinc normalizes such a run into one label before it optimizes, and its
/// own output has the same `goto` in front, so an unreached label there is the reached position
/// itself, not one retained from deleted code. After an `athrow` or a return the run stays apart:
/// kotlinc emits a dead continuation there (an inlined body's result path) that the elimination
/// deletes, so the label in front of the jump target is one it retained.
fn labels_sharing_a_reached_position(
    method: &MethodNode,
    reached: impl Fn(usize) -> bool,
) -> Vec<bool> {
    let mut shares = vec![false; method.nodes.len()];
    let mut start = 0;
    while start < method.nodes.len() {
        if !matches!(method.nodes[start], Node::Label(_)) {
            start += 1;
            continue;
        }
        let end = method.nodes[start..]
            .iter()
            .position(|node| !matches!(node, Node::Label(_)))
            .map_or(method.nodes.len(), |len| start + len);
        let after_goto = start > 0
            && matches!(
                method.nodes[start - 1],
                Node::Insn(Insn::Jump { op: GOTO, .. })
            );
        // A return is followed by kotlinc's dead continuation only where code was emitted after
        // it, or where an inlined body's scope ends; without either, the run is the position the
        // jump target stands at.
        let after_bare_return = start > 0
            && matches!(&method.nodes[start - 1],
                Node::Insn(Insn::Op(op)) if (IRETURN..=RETURN).contains(op))
            && (start..end).all(|at| match &method.nodes[at] {
                // The end of an inlined body's local scope is a label kotlinc retains there.
                Node::Label(label) => {
                    method.labels_without_dropped_dead_code.contains(label)
                        && !method
                            .local_variables
                            .iter()
                            .any(|local| local.end == *label)
                        && !method
                            .inline_local_ranges
                            .iter()
                            .any(|range| range.end == *label)
                }
                _ => false,
            });
        if (after_goto || after_bare_return) && (start..end).any(&reached) {
            shares[start..end].fill(true);
        }
        start = end;
    }
    shares
}

/// One round (`ConstantConditionsOptimization.run`); `true` when it changed the method.
fn round(
    method: &mut MethodNode,
    owner: &str,
    gotos: GotoThreading,
    preserved_unreachable_labels: &mut BTreeSet<LabelId>,
) -> Result<bool, AnalyzerError> {
    // Only a jump's frame decides anything; every other node needs only to be known reached.
    let frames = analyze_kept(
        method,
        owner,
        &mut ConstantPropagationInterpreter,
        &mut PlainFrames,
        AnalyzerOptions::default(),
        |_, node| matches!(node, Node::Insn(Insn::Jump { .. })),
    )?;
    let shares_reached_position =
        labels_sharing_a_reached_position(method, |at| frames.is_reached(at));
    // A line number whose label stands nowhere is the line of dead code the builder dropped
    // (see `CodeBuilder::mark_line`); in kotlinc that code is still here, unreached, and goes
    // with its line.
    let placed: BTreeSet<LabelId> = method
        .nodes
        .iter()
        .filter_map(|node| match node {
            Node::Label(label) => Some(*label),
            _ => None,
        })
        .collect();
    let mut changed = false;
    let mut nodes = Vec::with_capacity(method.nodes.len());
    // The nodes not reached yet, by their position in the analyzed body; a `goto` rewrite can place
    // a label among them.
    let mut ahead: Vec<(Option<usize>, Option<Node>)> = std::mem::take(&mut method.nodes)
        .into_iter()
        .enumerate()
        .map(|(at, node)| (Some(at), Some(node)))
        .collect();
    let mut next = 0;
    while next < ahead.len() {
        let (position, node) = &mut ahead[next];
        let (position, node) = (*position, node.take().expect("each node is reached once"));
        next += 1;
        let Some(at) = position else {
            nodes.push(node);
            continue;
        };
        let dropped_line = matches!(node, Node::Line { start, .. } if !placed.contains(&start));
        if !frames.is_reached(at) || dropped_line {
            if let Node::Label(label) = node {
                if !shares_reached_position[at] {
                    preserved_unreachable_labels.insert(label);
                }
                nodes.push(node);
            } else {
                changed = true;
            }
            continue;
        }
        let Node::Insn(Insn::Jump { op, target }) = node else {
            nodes.push(node);
            continue;
        };
        let frame = frames.get(at).expect("a reached jump keeps its frame");
        if op == GOTO {
            nodes.push(node);
            let known = peek(frame, 0).and_then(ConstValue::known);
            if let Some(value) = known.filter(|_| gotos == GotoThreading::ToTheBranchTaken) {
                let body = goto_threading::Body {
                    done: &mut nodes,
                    ahead: &mut ahead,
                    from: next,
                };
                changed |= goto_threading::thread(method, body, value);
            }
            continue;
        }
        let Some(action) = rewrite(op, frame) else {
            nodes.push(node);
            continue;
        };
        changed = true;
        match action {
            Rewrite::Decided { pops, jumps } => {
                nodes.extend((0..pops).map(|_| Node::Insn(Insn::Op(POP))));
                if jumps {
                    nodes.push(Node::Insn(Insn::Jump { op: GOTO, target }));
                }
            }
            Rewrite::WithZero(op) => {
                nodes.push(Node::Insn(Insn::Op(POP)));
                nodes.push(Node::Insn(Insn::Jump { op, target }));
            }
        }
    }
    if !method.dead_arrival_labels.is_empty() {
        method.dead_arrival_labels.clear();
        changed = true;
    }
    method.nodes = nodes;
    Ok(changed)
}

/// What the elimination does with a `goto` that carries a known `int` to an `if<cond>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GotoThreading {
    /// It stays (kotlinc before 2.5).
    Kept,
    /// It goes straight to the branch the value takes.
    ToTheBranchTaken,
}

impl GotoThreading {
    /// The behavior of the kotlinc release whose `quirks` the compilation reproduces.
    fn of(quirks: crate::kotlin_version::ReferenceProfile) -> Self {
        if quirks.has(crate::kotlin_version::Quirk::ConstantGotoNotThreadedToComparison) {
            GotoThreading::Kept
        } else {
            GotoThreading::ToTheBranchTaken
        }
    }
}

/// Fold every `int` jump of `method`, a member of `owner`, whose outcome its constant operands
/// decide, as the target kotlinc release does, and the exact labels retained in deleted
/// unreachable regions.
pub(crate) fn eliminate(
    method: &mut MethodNode,
    owner: &str,
    quirks: crate::kotlin_version::ReferenceProfile,
) -> Result<Elimination, AnalyzerError> {
    eliminate_as(method, owner, GotoThreading::of(quirks))
}

/// [`eliminate`] with the `goto` behavior given.
fn eliminate_as(
    method: &mut MethodNode,
    owner: &str,
    gotos: GotoThreading,
) -> Result<Elimination, AnalyzerError> {
    if !has_optimizable_conditions(method) {
        return Ok(Elimination::default());
    }
    let mut result = Elimination {
        dead_code_removed: true,
        ..Elimination::default()
    };
    while round(
        method,
        owner,
        gotos,
        &mut result.preserved_unreachable_labels,
    )? {
        result.changed = true;
    }
    Ok(result)
}
