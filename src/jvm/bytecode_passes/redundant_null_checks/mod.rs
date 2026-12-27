//! kotlinc's `RedundantNullCheckMethodTransformer` over a [`MethodNode`]: a null check or
//! `instanceof` whose operand is known to be `null`, or known not to be, is folded.
//!
//! One round (`TransformerPass.run`) writes into a copy of the method what each check of a local
//! teaches about it (`assumptions`), runs the nullability analysis over that copy (`nullability`),
//! and rewrites the checks of the method whose operand the analysis knows (`rewrite`). The rounds
//! repeat while a round folds a jump or an `instanceof`, since a folded branch can make another
//! operand known. A method with no null jump, `instanceof` or `checkNotNull*` call is left as it is.

mod assumptions;
mod nullability;
mod rewrite;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use super::analysis::{analyze, analyze_kept, opcode, AnalyzerError, AnalyzerOptions, PlainFrames};
use super::opcodes::*;
use super::redundant_boxing::ValueClasses;
use crate::jvm::method_node::{Insn, LabelId, LabelPositions, MethodNode, Node};
use assumptions::Listing;
use nullability::{NullValue, Nullability, NullabilityInterpreter};
use rewrite::Rewrite;

const INTRINSICS: &str = "kotlin/jvm/internal/Intrinsics";
const OBJECT_AND_MESSAGE: &str = "(Ljava/lang/Object;Ljava/lang/String;)V";

/// The `Intrinsics` null checks, as kotlinc recognizes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    /// `checkNotNull(Object)`.
    NotNull,
    /// `checkNotNull(Object, String)`.
    NotNullWithMessage,
    /// `checkNotNullParameter` / `checkParameterIsNotNull`.
    Parameter,
    /// `checkNotNullExpressionValue` / `checkExpressionValueIsNotNull`.
    ExpressionValue,
}

impl Check {
    fn of(insn: &Insn) -> Option<Check> {
        let Insn::Method {
            op: INVOKESTATIC,
            owner,
            name,
            desc,
            ..
        } = insn
        else {
            return None;
        };
        if owner != INTRINSICS {
            return None;
        }
        Some(match (name.as_str(), desc.as_str()) {
            ("checkNotNull", "(Ljava/lang/Object;)V") => Check::NotNull,
            ("checkNotNull", OBJECT_AND_MESSAGE) => Check::NotNullWithMessage,
            ("checkParameterIsNotNull" | "checkNotNullParameter", OBJECT_AND_MESSAGE) => {
                Check::Parameter
            }
            (
                "checkExpressionValueIsNotNull" | "checkNotNullExpressionValue",
                OBJECT_AND_MESSAGE,
            ) => Check::ExpressionValue,
            _ => return None,
        })
    }
}

/// `isThrowIntrinsic`: a call of an `Intrinsics` helper that never returns.
fn is_throw_intrinsic(insn: &Insn) -> bool {
    matches!(insn, Insn::Method { op: INVOKESTATIC, owner, name, .. }
    if owner == INTRINSICS
        && matches!(
            name.as_str(),
            "throwNpe"
                | "throwUninitializedProperty"
                | "throwUninitializedPropertyAccessException"
                | "throwAssert"
                | "throwIllegalArgument"
                | "throwIllegalState"
                | "throwParameterIsNullException"
                | "throwUndefinedForReified"
        ))
}

/// `isInstanceOfOrNullCheck`.
fn is_instance_of_or_null_check(insn: &Insn) -> bool {
    matches!(opcode(insn), INSTANCEOF | IFNULL | IFNONNULL)
}

/// `isOptimizable`: an instruction a round can rewrite.
fn is_optimizable(insn: &Insn) -> bool {
    is_instance_of_or_null_check(insn)
        || matches!(
            Check::of(insn),
            Some(Check::NotNull | Check::NotNullWithMessage | Check::ExpressionValue)
        )
}

/// Nullability frames retained across the method. This is a hard ceiling, not a heuristic: without
/// it a legal 65,535-byte method with 65,535 local slots, or as deep an operand stack, could
/// allocate billions of analysis cells.
const ANALYSIS_CELL_LIMIT: usize = 50 * 1024 * 1024;

/// Operand-stack slots an assumption adds on top of the method's own `max_stack`: its
/// `aload; AS_NOT_NULL; astore` (or `aconst_null; astore`) holds one value above what the method
/// holds where it is placed.
const ASSUMPTION_STACK: usize = 1;

/// Cells each retained frame holds besides its locals and stack: the frame itself.
const FRAME_OVERHEAD: usize = 1;

/// Whether analyzing `nodes` nodes, one frame per node plus the entry, fits the ceiling when each
/// frame holds `max_locals` locals and at most `max_stack` operand-stack values.
fn analysis_within_limit(nodes: usize, max_locals: usize, max_stack: usize) -> bool {
    let width = max_locals
        .checked_add(max_stack)
        .and_then(|width| width.checked_add(ASSUMPTION_STACK + FRAME_OVERHEAD));
    nodes
        .checked_add(1)
        .zip(width)
        .and_then(|(points, width)| points.checked_mul(width))
        .is_some_and(|cells| cells <= ANALYSIS_CELL_LIMIT)
}

/// Run the pass over `method`, a member of `owner`; `false` when it changes nothing. A round that
/// fails leaves `method` as it was.
pub(crate) fn eliminate(
    method: &mut MethodNode,
    owner: &str,
    value_classes: &dyn ValueClasses,
) -> Result<bool, AnalyzerError> {
    let mut original = None;
    loop {
        match run_round(method, owner, value_classes, &mut original) {
            Ok(true) => {}
            Ok(false) => return Ok(original.is_some()),
            Err(error) => {
                if let Some(nodes) = original {
                    method.nodes = nodes;
                }
                return Err(error);
            }
        }
    }
}

/// `TransformerPass.run`: whether another round is due. The first edit keeps the list it replaces
/// in `original`, for a later round that fails.
fn run_round(
    method: &mut MethodNode,
    owner: &str,
    value_classes: &dyn ValueClasses,
    original: &mut Option<Vec<Node>>,
) -> Result<bool, AnalyzerError> {
    if !method.instructions().any(is_optimizable) {
        return Ok(false);
    }
    let listing = Listing::of(method);
    let known = analyze_nullabilities(&listing, method, owner, value_classes)?;
    let mut rewrite = Rewrite::new(&method.nodes, listing);
    rewrite.apply(&known);
    let changes = rewrite.changes;
    if rewrite.edited {
        let rewritten = rewrite.finish();
        let replaced = std::mem::replace(&mut method.nodes, rewritten);
        original.get_or_insert(replaced);
    }
    Ok(changes)
}

/// `analyzeNullabilities`: each check whose operand the analysis knows is `null` or non-null, by
/// node position, in order.
fn analyze_nullabilities(
    listing: &Listing,
    method: &MethodNode,
    owner: &str,
    value_classes: &dyn ValueClasses,
) -> Result<Vec<(usize, NullValue)>, AnalyzerError> {
    let assumed = assumptions::inject(listing, method);
    if !analysis_within_limit(
        assumed.method.nodes.len(),
        usize::from(assumed.method.max_locals),
        usize::from(assumed.method.max_stack),
    ) {
        crate::trace_compiler!(
            "bytecode",
            "null checks: {} is too large to analyze",
            method.name
        );
        return Ok(Vec::new());
    }
    let mut interpreter = NullabilityInterpreter::new(value_classes, assumed.placements);
    // The operand depth of each check the analysis decides, at its node in the analyzed body.
    let mut depths = vec![None; assumed.method.nodes.len()];
    for (at, node) in method.nodes.iter().enumerate() {
        let Node::Insn(insn) = node else {
            continue;
        };
        let depth = if is_instance_of_or_null_check(insn) {
            0
        } else {
            match Check::of(insn) {
                Some(Check::NotNull) => 0,
                Some(Check::NotNullWithMessage | Check::ExpressionValue) => 1,
                Some(Check::Parameter) | None => continue,
            }
        };
        depths[assumed.moved_to[at]] = Some(depth);
    }
    let frames = analyze_kept(
        &assumed.method,
        owner,
        &mut interpreter,
        &mut PlainFrames,
        AnalyzerOptions::default(),
        |index, _| depths[index].is_some(),
    )?;
    let mut known = Vec::new();
    for at in 0..method.nodes.len() {
        let Some(depth) = depths[assumed.moved_to[at]] else {
            continue;
        };
        let Some(frame) = frames.get(assumed.moved_to[at]) else {
            continue;
        };
        let Some(value) = frame
            .stack
            .len()
            .checked_sub(depth + 1)
            .map(|index| &frame.stack[index])
        else {
            continue;
        };
        if value.nullability() != Nullability::Nullable {
            known.push((at, value.clone()));
        }
    }
    Ok(known)
}

/// Whether the operand-stack top before each node is known not to be null.
///
/// This is a query for a later pass. It does not feed the null-check rewriter: `ifnull` pops the
/// tested reference and leaves the same frame for its fall-through and its target, so recording
/// the survivor as non-null there would also mark the null path.
///
/// A check's assumptions make a later load of that local non-null. Two stack shapes are not a
/// load: `dup` immediately before `ifnull`, and `dup` immediately before `checkNotNull`. Each
/// leaves the other copy of the tested reference, and only the fall-through is non-null. A value
/// already known to be null is not that copy.
pub(crate) fn non_null_stack_top(
    method: &MethodNode,
    owner: &str,
    value_classes: &dyn ValueClasses,
) -> Result<Vec<bool>, AnalyzerError> {
    // The same assumptions the null-check pass writes, so a local `ifnull` or `checkNotNull`
    // proved non-null stays non-null at a later load. The facts are not written into `method`.
    let listing = assumptions::Listing::of(method);
    let assumed = assumptions::inject(&listing, method);
    if !analysis_within_limit(
        assumed.method.nodes.len(),
        usize::from(assumed.method.max_locals),
        usize::from(assumed.method.max_stack),
    ) {
        return Ok(vec![false; method.nodes.len()]);
    }
    let mut interpreter = NullabilityInterpreter::new(value_classes, assumed.placements);
    let frames = analyze(&assumed.method, owner, &mut interpreter)?;
    let mut proven = vec![false; method.nodes.len()];
    for (proven_at, &moved) in proven.iter_mut().zip(assumed.moved_to.iter()) {
        let Some(frame) = frames.get(moved) else {
            continue;
        };
        if frame
            .stack
            .last()
            .is_some_and(|top| top.nullability() == Nullability::NotNull)
        {
            *proven_at = true;
        }
    }
    let positions = LabelPositions::of(method);
    let branches = branch_targets(method);
    for (index, proven_at) in proven.iter_mut().enumerate() {
        if *proven_at || frames.get(assumed.moved_to[index]).is_none() {
            continue;
        }
        let Some(ifnull_at) = previous_code(&method.nodes, index, &branches) else {
            continue;
        };
        if !ifnull_falls_through(&method.nodes, &positions, ifnull_at, index) {
            continue;
        }
        let Some(dup_at) = previous_code(&method.nodes, ifnull_at, &branches) else {
            continue;
        };
        if !matches!(&method.nodes[dup_at], Node::Insn(Insn::Op(DUP))) {
            continue;
        }
        let Some(before_dup) = frames.get(assumed.moved_to[dup_at]) else {
            continue;
        };
        if before_dup
            .stack
            .last()
            .is_some_and(|top| top.nullability() != Nullability::Null)
        {
            *proven_at = true;
        }
    }
    for (index, proven_at) in proven.iter_mut().enumerate() {
        if *proven_at || frames.get(assumed.moved_to[index]).is_none() {
            continue;
        }
        let Some(reload) = previous_code(&method.nodes, index, &branches) else {
            continue;
        };
        let Some(slot) = reference_load(&method.nodes[reload]) else {
            continue;
        };
        let Some(ifnull_at) = previous_code(&method.nodes, reload, &branches) else {
            continue;
        };
        if !ifnull_falls_through(&method.nodes, &positions, ifnull_at, reload) {
            continue;
        }
        let Some(tested) = previous_code(&method.nodes, ifnull_at, &branches) else {
            continue;
        };
        if reference_load(&method.nodes[tested]) != Some(slot) {
            continue;
        }
        let Some(before_check) = frames.get(assumed.moved_to[ifnull_at]) else {
            continue;
        };
        if before_check
            .stack
            .last()
            .is_some_and(|top| top.nullability() != Nullability::Null)
        {
            *proven_at = true;
        }
    }
    // `dup; checkNotNull` throws for null and leaves the other copy. The assumption updates the
    // local, not that copy, so the unbox's receiver is read off the shape.
    for (index, proven_at) in proven.iter_mut().enumerate() {
        if *proven_at || !checked_copy_survives(&method.nodes, index, &branches) {
            continue;
        }
        *proven_at = true;
    }
    Ok(proven)
}

/// `dup` (or `dup; ldc`) immediately before a null check that pops the copy and returns. A
/// `checkcast` after the check keeps that same reference.
fn checked_copy_survives(nodes: &[Node], index: usize, branches: &BTreeSet<LabelId>) -> bool {
    let Some(check_at) = previous_value(nodes, index, branches) else {
        return false;
    };
    let Node::Insn(check) = &nodes[check_at] else {
        return false;
    };
    let before = match Check::of(check) {
        Some(Check::NotNull) => previous_code(nodes, check_at, branches),
        Some(Check::NotNullWithMessage | Check::ExpressionValue) => {
            let Some(message) = previous_code(nodes, check_at, branches) else {
                return false;
            };
            if !matches!(&nodes[message], Node::Insn(Insn::Ldc(_))) {
                return false;
            }
            previous_code(nodes, message, branches)
        }
        _ => None,
    };
    matches!(before, Some(at) if matches!(&nodes[at], Node::Insn(Insn::Op(DUP))))
}

/// `aload` of a reference slot.
fn reference_load(node: &Node) -> Option<u16> {
    match node {
        Node::Insn(Insn::Var { op: ALOAD, slot }) => Some(*slot),
        _ => None,
    }
}

/// Labels a jump, a switch or a handler can land on. A line number or a local-variable range uses
/// a label too, and nothing branches to it.
fn branch_targets(method: &MethodNode) -> BTreeSet<LabelId> {
    let mut labels = BTreeSet::new();
    for node in &method.nodes {
        if let Node::Insn(insn) = node {
            labels.extend(insn.jump_targets());
        }
    }
    for block in &method.try_catch_blocks {
        labels.insert(block.handler);
    }
    labels
}

/// [`previous_code`], also stepping over `checkcast`. A cast keeps the reference it checked.
fn previous_value(nodes: &[Node], index: usize, branches: &BTreeSet<LabelId>) -> Option<usize> {
    let mut at = index;
    loop {
        at = previous_code(nodes, at, branches)?;
        if matches!(&nodes[at], Node::Insn(Insn::Type { op: CHECKCAST, .. })) {
            continue;
        }
        return Some(at);
    }
}

/// The nearest instruction before `index`, skipping line numbers, their labels and `nop`s. A
/// label something can branch to stops the walk.
fn previous_code(nodes: &[Node], index: usize, branches: &BTreeSet<LabelId>) -> Option<usize> {
    let mut at = index;
    while at > 0 {
        at -= 1;
        match &nodes[at] {
            Node::Line { .. } | Node::Insn(Insn::Op(NOP)) => {}
            Node::Label(label) if !branches.contains(label) => {}
            Node::Insn(_) => return Some(at),
            Node::Label(_) => return None,
        }
    }
    None
}

/// `ifnull` at `ifnull_at` falls through to `fall_through`, and its null path goes somewhere else.
fn ifnull_falls_through(
    nodes: &[Node],
    positions: &LabelPositions,
    ifnull_at: usize,
    fall_through: usize,
) -> bool {
    let Node::Insn(Insn::Jump { op: IFNULL, target }) = &nodes[ifnull_at] else {
        return false;
    };
    positions.at(*target) != fall_through
}
