//! Give a structurally spliced lambda the slot order of the JVM inliner's method node.
//!
//! The caller already owns every slot below the lambda's recorded frame boundary. Its body uses
//! the same first-visit sorter as a compiled lambda. An exit that transfers a live local to the
//! caller, or a debug local that straddles the boundary, keeps the shared slot layout.

use std::collections::BTreeSet;
use std::ops::Range;

use super::analysis::{analyze_liveness_with_graph, ControlFlowGraph, VariableLiveness};
use super::insn_list::EditableMethod;
use super::optimization_limits::fits_optimization;
use crate::jvm::inliner::local_sorter::{instruction_slot, local_width, Sorter};
use crate::jvm::method_node::{InlineLocalRange, Insn, LabelId, MethodNode, Node};

struct Positions {
    labels: Vec<usize>,
    instructions: Vec<usize>,
}

impl Positions {
    fn new(method: &MethodNode) -> Self {
        let mut labels = vec![usize::MAX; method.label_count()];
        let mut instruction = 0;
        let instructions = method
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| match node {
                Node::Label(label) => {
                    labels[label.index()] = index;
                    instruction
                }
                Node::Insn(_) => {
                    let position = instruction;
                    instruction += 1;
                    position
                }
                Node::Line { .. } => instruction,
            })
            .collect();
        Self {
            labels,
            instructions,
        }
    }

    fn nodes(&self, start: LabelId, end: LabelId) -> Range<usize> {
        self.labels[start.index()]..self.labels[end.index()]
    }

    fn instructions(&self, nodes: Range<usize>) -> Range<usize> {
        self.instructions[nodes.start]..self.instructions[nodes.end]
    }
}

struct Remap {
    instructions: Vec<(usize, Insn)>,
    locals: Vec<(usize, u16)>,
    max_locals: u16,
}

struct BoundaryLiveness {
    flow: ControlFlowGraph,
    frames: Vec<VariableLiveness>,
}

fn record_moved(moved: &mut BTreeSet<u16>, from: u16, to: u16, width: u16) {
    moved.extend(from..from + width);
    moved.extend(to..to + width);
}

fn remap_range(
    method: &MethodNode,
    positions: &Positions,
    nodes: Range<usize>,
    first_local: u16,
    liveness: &mut Option<BoundaryLiveness>,
    preprocessed_order: Option<&[(u16, u16)]>,
) -> Option<Remap> {
    let body = positions.instructions(nodes.clone());
    let mut sorter = Sorter::new(first_local);
    // The inliner's sorter first meets the body as `preprocessNodeBeforeInline` left it.
    for &(slot, width) in preprocessed_order.unwrap_or_default() {
        sorter.remap(slot, width)?;
    }
    let mut moved = BTreeSet::new();
    let mut instructions = Vec::new();
    for (offset, node) in method.nodes[nodes.clone()].iter().enumerate() {
        let Node::Insn(original) = node else { continue };
        let mut changed = original.clone();
        let Some((slot, width)) = instruction_slot(&mut changed) else {
            continue;
        };
        let mapped = sorter.remap(*slot, width)?;
        if mapped != *slot {
            record_moved(&mut moved, *slot, mapped, width);
            *slot = mapped;
            instructions.push((nodes.start + offset, changed));
        }
    }

    let mut locals = Vec::new();
    let mut shared = BTreeSet::new();
    for (index, local) in method.local_variables.iter().enumerate() {
        let range = positions.instructions(positions.nodes(local.start, local.end));
        let width = local_width(local);
        if body.start <= range.start && range.end <= body.end {
            let mapped = sorter.remap(local.slot, width)?;
            if mapped != local.slot {
                record_moved(&mut moved, local.slot, mapped, width);
                locals.push((index, mapped));
            }
        } else if range.start < body.end && body.start < range.end {
            shared.extend(local.slot..local.slot.checked_add(width)?);
        }
    }
    if moved.is_empty() || !moved.is_disjoint(&shared) {
        return None;
    }
    let BoundaryLiveness { flow, frames } = liveness.get_or_insert_with(|| {
        let flow = ControlFlowGraph::build(method, true);
        let frames = analyze_liveness_with_graph(method, &flow);
        BoundaryLiveness { flow, frames }
    });
    for index in 0..method.nodes.len() {
        for &successor in flow.successors(index) {
            if nodes.contains(&index) != nodes.contains(&successor)
                && moved
                    .iter()
                    .any(|slot| frames[successor].is_alive(usize::from(*slot)))
            {
                return None;
            }
        }
    }
    Some(Remap {
        instructions,
        locals,
        max_locals: sorter.max_locals(),
    })
}

/// The slots a spliced body accesses, in the order the inliner's sorter first meets them once
/// `preprocessNodeBeforeInline` has removed dead code and the body's temporaries: instruction
/// accesses in node order, then the debug locals that survive inside the body. The range's labels
/// are never removed by either pass, so they always place in the preprocessed copy.
fn preprocessed_slot_order(method: &MethodNode, scope: &InlineLocalRange) -> Vec<(u16, u16)> {
    let mut copy = method.clone();
    // `false` means the analysis does not model this body and kotlinc leaves it as is.
    super::dead_code::eliminate(&mut copy);
    super::temporaries::eliminate_before_inlining(&mut copy, &(0..scope.first_local));
    let positions = Positions::new(&copy);
    let nodes = positions.nodes(scope.start, scope.end);
    let body = positions.instructions(nodes.clone());
    let mut order = Vec::new();
    for node in &copy.nodes[nodes] {
        let Node::Insn(original) = node else {
            continue;
        };
        let mut scratch = original.clone();
        if let Some((slot, width)) = instruction_slot(&mut scratch) {
            order.push((*slot, width));
        }
    }
    for local in &copy.local_variables {
        let range = positions.instructions(positions.nodes(local.start, local.end));
        if body.start <= range.start && range.end <= body.end {
            order.push((local.slot, local_width(local)));
        }
    }
    order
}

/// Apply the ranges in close order. An inner lambda's laid-out slots become inputs to the outer
/// lambda's sorter, as when the inliner inserts its node before visiting the enclosing body.
fn sort_ranges(method: &mut MethodNode, preprocess: bool) -> (bool, BTreeSet<LabelId>) {
    let ranges = std::mem::take(&mut method.inline_local_ranges);
    if ranges.is_empty() {
        return (false, BTreeSet::new());
    }
    // Splice boundaries that acquire an instruction or metadata reference remain real labels.
    let referenced = method.referenced_labels();
    let boundaries = ranges
        .iter()
        .flat_map(|scope| [scope.start, scope.end])
        .filter(|label| !referenced.contains(label))
        .collect();
    if !fits_optimization(method) {
        return (false, boundaries);
    }
    let positions = Positions::new(method);
    let mut liveness = None;
    let mut applied: Vec<Range<usize>> = Vec::new();
    for scope in ranges {
        let nodes = positions.nodes(scope.start, scope.end);
        // A remap preserves the live slots on every edge through its boundary. The original
        // frames therefore still answer boundary queries for disjoint or enclosing scopes.
        if applied.iter().any(|previous| {
            let overlaps = nodes.start < previous.end && previous.start < nodes.end;
            let encloses = nodes.start <= previous.start && previous.end <= nodes.end;
            overlaps && !encloses
        }) {
            continue;
        }
        let order = preprocess.then(|| preprocessed_slot_order(method, &scope));
        let Some(remap) = remap_range(
            method,
            &positions,
            nodes.clone(),
            scope.first_local,
            &mut liveness,
            order.as_deref(),
        ) else {
            continue;
        };
        for (index, instruction) in remap.instructions {
            method.nodes[index] = Node::Insn(instruction);
        }
        for (index, slot) in remap.locals {
            method.local_variables[index].slot = slot;
        }
        method.max_locals = method.max_locals.max(remap.max_locals);
        applied.push(nodes);
    }
    (!applied.is_empty(), boundaries)
}

fn sort_scoped_locals_with_mode(method: &mut MethodNode, preprocess: bool) -> bool {
    let (changed, boundaries) = sort_ranges(method, preprocess);
    if !boundaries.is_empty() {
        method
            .nodes
            .retain(|node| !matches!(node, Node::Label(label) if boundaries.contains(label)));
    }
    changed
}

pub(crate) fn sort_scoped_locals(method: &mut MethodNode) -> bool {
    sort_scoped_locals_with_mode(method, false)
}

/// Lay out spliced inline-body locals as kotlinc's `LocalVariablesSorter` sees them after
/// `preprocessNodeBeforeInline`, before `OptimizationMethodVisitor` transforms temporaries.
pub(crate) fn sort_scoped_locals_before_optimization(method: &mut MethodNode) -> bool {
    sort_scoped_locals_with_mode(method, true)
}

/// FixStack has materialized its reservations. Preserve the editable node identities, including
/// the anchors already owned by the coroutine transformer.
pub(super) fn sort_after_fix_stack(body: &mut EditableMethod) {
    if body.method.inline_local_ranges.is_empty() {
        return;
    }
    let mut method = body.snapshot();
    let (changed, boundaries) = sort_ranges(&mut method, false);
    body.method.inline_local_ranges.clear();
    for (id, node) in body.insns.ids().into_iter().zip(method.nodes) {
        if matches!(&node, Node::Label(label) if boundaries.contains(label)) {
            body.insns.remove(id);
        } else if changed && *body.insns.node(id) != node {
            body.insns.set(id, node);
        }
    }
    body.method.local_variables = method.local_variables;
    body.method.max_locals = method.max_locals;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::method_node::{InlineLocalRange, LocalVariable};

    fn var(op: u8, slot: u16) -> Node {
        Node::Insn(Insn::Var { op, slot })
    }

    fn two_locals() -> MethodNode {
        let mut method = MethodNode::new(0x0008, "f", "(I)V");
        let (start, local, end) = (method.new_label(), method.new_label(), method.new_label());
        let debug_end = method.new_label();
        method.max_locals = 3;
        method.inline_local_ranges.push(InlineLocalRange {
            start,
            end,
            first_local: 1,
        });
        method.nodes = vec![
            Node::Label(start),
            var(0x15, 0),
            var(0x36, 2),
            var(0x15, 2),
            var(0x36, 1),
            Node::Label(local),
            var(0x15, 1),
            Node::Insn(Insn::Op(0x57)),
            Node::Label(debug_end),
            Node::Label(end),
        ];
        method.local_variables.push(LocalVariable {
            name: "result".into(),
            desc: "I".into(),
            start: local,
            end: debug_end,
            slot: 1,
        });
        method
    }

    #[test]
    fn a_frame_keeps_caller_slots_and_sorts_its_own_slots() {
        let mut method = two_locals();
        method.nodes.push(Node::Insn(Insn::Op(0xb1)));
        assert!(sort_scoped_locals(&mut method));
        assert_eq!(method.nodes[0], var(0x15, 0));
        assert_eq!(method.nodes[1], var(0x36, 1));
        assert_eq!(method.nodes[3], var(0x36, 2));
        assert_eq!(method.local_variables[0].slot, 2);
    }

    #[test]
    fn a_splice_boundary_adopted_as_a_jump_target_survives_local_layout() {
        let mut method = two_locals();
        let range = &method.inline_local_ranges[0];
        let (start, end) = (range.start, range.end);
        method.nodes.splice(
            ..0,
            [
                var(0x15, 0),
                Node::Insn(Insn::Jump {
                    op: 0x99,
                    target: end,
                }),
            ],
        );
        method.nodes.push(Node::Insn(Insn::Op(0xb1)));

        sort_scoped_locals(&mut method);

        assert!(!method.nodes.contains(&Node::Label(start)));
        assert!(method.nodes.contains(&Node::Label(end)));
        assert!(method.referenced_labels().contains(&end));
    }

    #[test]
    fn a_local_read_after_the_scope_keeps_the_shared_layout() {
        let mut method = two_locals();
        method.nodes.extend([
            var(0x15, 2),
            Node::Insn(Insn::Op(0x57)),
            Node::Insn(Insn::Op(0xb1)),
        ]);
        assert!(!sort_scoped_locals(&mut method));
        assert_eq!(method.nodes[1], var(0x36, 2));
        assert_eq!(method.local_variables[0].slot, 1);
    }

    #[test]
    fn a_method_past_the_analysis_limit_keeps_its_layout() {
        let mut method = two_locals();
        method.max_locals = u16::MAX;
        method
            .nodes
            .extend(std::iter::repeat_n(Node::Insn(Insn::Op(0x00)), 1_000));
        method.nodes.push(Node::Insn(Insn::Op(0xb1)));
        assert!(!sort_scoped_locals(&mut method));
        assert_eq!(method.nodes[1], var(0x36, 2));
        assert_eq!(method.local_variables[0].slot, 1);
    }
}
