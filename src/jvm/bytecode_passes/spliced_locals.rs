//! Give a structurally spliced lambda the slot order of the JVM inliner's method node.
//!
//! The caller already owns every slot below the lambda's recorded frame boundary. Its body uses
//! the same first-visit sorter as a compiled lambda. An exit that transfers a live local to the
//! caller, or a debug local that straddles the boundary, keeps the shared slot layout.

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

use super::analysis::{analyze_liveness_with_graph, ControlFlowGraph, VariableLiveness};
use super::coroutines::markers::{is_after_inline_marker, is_before_inline_marker};
use super::insn_list::{EditableMethod, NodeId};
use super::optimization_limits::fits_optimization;
use crate::jvm::inliner::local_sorter::{instruction_slot, local_width, Sorter};

use crate::jvm::method_node::{InlineLocalRange, Insn, LabelId, LocalVariable, MethodNode, Node};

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

/// The slots the instructions of `scope` access, in node order.
fn accessed_slots(method: &MethodNode, scope: &InlineLocalRange) -> Vec<(u16, u16)> {
    let positions = Positions::new(method);
    let nodes = positions.nodes(scope.start, scope.end);
    method.nodes[nodes]
        .iter()
        .filter_map(|node| {
            let Node::Insn(original) = node else {
                return None;
            };
            let mut scratch = original.clone();
            instruction_slot(&mut scratch).map(|(slot, width)| (*slot, width))
        })
        .collect()
}

/// The slots a spliced body accesses, in the order the inliner's sorter first meets them once
/// `preprocessNodeBeforeInline` has removed dead code and the body's temporaries: instruction
/// accesses in node order, then the debug locals that survive inside the body. The range's labels
/// are never removed by either pass, so they always place in the preprocessed copy.
fn preprocessed_slot_order(method: &MethodNode, scope: &InlineLocalRange) -> Vec<(u16, u16)> {
    let plain = accessed_slots(method, scope);
    let mut copy = method.clone();
    // `false` means the analysis does not model this body and kotlinc leaves it as is.
    super::dead_code::eliminate(&mut copy);
    super::temporaries::eliminate_before_inlining(&mut copy, &(0..scope.first_local));
    let positions = Positions::new(&copy);
    let nodes = positions.nodes(scope.start, scope.end);
    let body = positions.instructions(nodes.clone());
    let mut order = accessed_slots(&copy, scope);
    // Only a body that lost a temporary to the preprocessing meets its slots in another order. A
    // temporary is a store read back once; a slot the splice binds an argument to is read again
    // and stays.
    let lost_only_temporaries = plain.iter().all(|&(slot, _)| {
        order.iter().any(|&(kept, _)| kept == slot)
            || plain.iter().filter(|&&(other, _)| other == slot).count() <= 2
    });
    if order.len() == plain.len() || !lost_only_temporaries {
        return Vec::new();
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
    let preprocessed = preprocess_spliced_bodies(method);
    sort_scoped_locals_with_mode(method, true) || preprocessed
}

/// `items` with the ones `is_inside` selects replaced by their counterpart in `replacement`
/// (the entry that `same` pairs with it), each standing where the original stood: a debug table
/// lists entries in declaration order, which a body's neighbours outside it share. Entries the
/// replacement adds follow the last one replaced; one it lacks is dropped.
fn replace_in_place<T>(
    items: Vec<T>,
    is_inside: impl Fn(&T) -> bool,
    same: impl Fn(&T, &T) -> bool,
    mut replacement: Vec<T>,
) -> Vec<T> {
    let last_inside = items.iter().rposition(&is_inside);
    let mut out = Vec::with_capacity(items.len());
    for (at, item) in items.into_iter().enumerate() {
        if !is_inside(&item) {
            out.push(item);
        } else if let Some(found) = replacement.iter().position(|new| same(&item, new)) {
            out.push(replacement.remove(found));
        }
        if Some(at) == last_inside {
            out.append(&mut replacement);
        }
    }
    out.append(&mut replacement);
    out
}

/// kotlinc preprocesses an inlined body as a node of its own (`preprocessNodeBeforeInline`) and
/// only then splices it, so the body's temporaries are folded before the caller's own pass sees
/// them. A structurally spliced body is folded here the same way: as a standalone method over
/// its range, with the caller's locals below the range's first local left alone. The range's
/// labels stay. A body the analysis does not model, or a rewrite that would drop a label a table
/// outside the body still names, is left as it is.
fn preprocess_spliced_bodies(method: &mut MethodNode) -> bool {
    preprocess_ranges(method, method.inline_local_ranges.clone())
}

/// The bodies to preprocess before FixStack runs over `method`: those outside every inline-call
/// bracket and holding none. FixStack lays a bracketed body's saved operand stack out over the
/// accesses the body still has.
pub(crate) fn preprocess_bodies_before_fix_stack(method: &mut MethodNode) -> bool {
    let mut open = 0_usize;
    let depths: Vec<usize> = method
        .nodes
        .iter()
        .map(|node| {
            if is_before_inline_marker(node) {
                open += 1;
            } else if is_after_inline_marker(node) {
                open = open.saturating_sub(1);
            }
            open
        })
        .collect();
    let positions = Positions::new(method);
    let ranges = method
        .inline_local_ranges
        .iter()
        .filter(|range| {
            depths[positions.nodes(range.start, range.end)]
                .iter()
                .all(|&depth| depth == 0)
        })
        .cloned()
        .collect();
    preprocess_ranges(method, ranges)
}

fn preprocess_ranges(method: &mut MethodNode, ranges: Vec<InlineLocalRange>) -> bool {
    let mut changed = false;
    for scope in ranges {
        let positions = Positions::new(method);
        let nodes = positions.nodes(scope.start, scope.end);
        if nodes.start >= nodes.end || nodes.end >= method.nodes.len() {
            continue;
        }
        let region = nodes.start..nodes.end + 1;
        let inside: BTreeSet<LabelId> = method.nodes[region.clone()]
            .iter()
            .filter_map(|node| match node {
                Node::Label(label) => Some(*label),
                _ => None,
            })
            .collect();
        let mut body = method.clone();
        body.inline_local_ranges.clear();
        body.marker_ends.clear();
        body.dead_arrival_labels.clear();
        body.nodes = method.nodes[region.clone()].to_vec();
        body.try_catch_blocks = method
            .try_catch_blocks
            .iter()
            .filter(|block| {
                inside.contains(&block.start)
                    && inside.contains(&block.end)
                    && inside.contains(&block.handler)
            })
            .cloned()
            .collect();
        body.local_variables = method
            .local_variables
            .iter()
            .filter(|local| inside.contains(&local.start) && inside.contains(&local.end))
            .cloned()
            .collect();
        // A jump that leaves the region has no target in the standalone copy.
        let jumps_out = body.nodes.iter().any(|node| match node {
            Node::Insn(insn) => insn
                .jump_targets()
                .into_iter()
                .any(|label| !inside.contains(&label)),
            Node::Line { .. } | Node::Label(_) => false,
        });
        if jumps_out {
            continue;
        }
        // A variable that starts in the body and ends after it still keeps a `nop` at its start.
        // It joins the standalone copy with the body's end for that, and does not come back.
        let kept_open: Vec<_> = method
            .local_variables
            .iter()
            .filter(|local| inside.contains(&local.start) && !inside.contains(&local.end))
            .cloned()
            .collect();
        body.local_variables
            .extend(kept_open.iter().cloned().map(|local| LocalVariable {
                end: scope.end,
                ..local
            }));
        let before = body.nodes.clone();
        super::temporaries::eliminate_spliced_body(&mut body, &(0..scope.first_local));
        if body.nodes == before {
            continue;
        }
        body.local_variables.retain(|local| {
            !kept_open.iter().any(|open| {
                open.name == local.name && open.desc == local.desc && open.start == local.start
            })
        });
        let mut folded = method.clone();
        // Folding the standalone copy may have allocated labels of its own; they come back with
        // its nodes, so the method has to count them too.
        while folded.label_count() < body.label_count() {
            folded.new_label();
        }
        folded.nodes.splice(region, body.nodes);
        // Entries of the standalone copy replace the originals it was built from, where the
        // first of them stood.
        folded.local_variables = replace_in_place(
            std::mem::take(&mut folded.local_variables),
            |local| inside.contains(&local.start) && inside.contains(&local.end),
            |old, new| old.name == new.name && old.desc == new.desc,
            body.local_variables,
        );
        folded.try_catch_blocks = replace_in_place(
            std::mem::take(&mut folded.try_catch_blocks),
            |block| {
                inside.contains(&block.start)
                    && inside.contains(&block.end)
                    && inside.contains(&block.handler)
            },
            |old, new| old.start == new.start && old.handler == new.handler,
            body.try_catch_blocks,
        );
        let defined: BTreeSet<LabelId> = folded
            .nodes
            .iter()
            .filter_map(|node| match node {
                Node::Label(label) => Some(*label),
                _ => None,
            })
            .collect();
        let named_elsewhere = folded
            .referenced_labels()
            .into_iter()
            .chain(
                folded
                    .inline_local_ranges
                    .iter()
                    .flat_map(|range| [range.start, range.end]),
            )
            .chain(folded.marker_ends.iter().copied())
            .chain(folded.dead_arrival_labels.iter().copied());
        if named_elsewhere
            .into_iter()
            .all(|label| defined.contains(&label))
        {
            *method = folded;
            changed = true;
        }
    }
    changed
}

/// FixStack has materialized its reservations. Preserve the editable node identities, including
/// the anchors already owned by the coroutine transformer. `saved` holds the nodes FixStack
/// inserted to save a live operand stack.
pub(super) fn sort_after_fix_stack(body: &mut EditableMethod, saved: &HashSet<NodeId>) {
    if body.method.inline_local_ranges.is_empty() {
        return;
    }
    let mut method = body.snapshot();
    let positions = Positions::new(&method);
    let ids = body.insns.ids();
    let around_saved_stack = method.inline_local_ranges.iter().any(|range| {
        ids[positions.nodes(range.start, range.end)]
            .iter()
            .any(|id| saved.contains(id))
    });
    // A body the preprocessing still changes holds accesses kotlinc's sorter never meets. Its
    // ranges wait for the pass that folds them, unless a saved operand stack was laid out here.
    if !around_saved_stack && preprocess_spliced_bodies(&mut method.clone()) {
        return;
    }
    // The order is the one kotlinc's sorter meets after `preprocessNodeBeforeInline`: a temporary
    // folded later (an elvis temporary whose slot a following local reuses) must not be met first.
    let (changed, boundaries) = sort_ranges(&mut method, true);
    if !changed {
        // No splice moved its locals here. A splice whose temporaries are not folded yet kept the
        // accesses kotlinc's preprocessed body no longer has, so the layout sorts it once they
        // are. A splice around a saved operand stack is laid out as FixStack left it: the saved
        // slots stay above the folded temporaries' gap, which only compaction closes.
        let ids = body.insns.ids();
        let positions = Positions::new(&method);
        let (laid_out, pending): (Vec<_>, Vec<_>) =
            std::mem::take(&mut body.method.inline_local_ranges)
                .into_iter()
                .partition(|range| {
                    ids[positions.nodes(range.start, range.end)]
                        .iter()
                        .any(|id| saved.contains(id))
                });
        let closed: BTreeSet<LabelId> = laid_out
            .iter()
            .flat_map(|range| [range.start, range.end])
            .filter(|label| boundaries.contains(label))
            .collect();
        body.method.inline_local_ranges = pending;
        for (id, node) in ids.into_iter().zip(method.nodes) {
            if matches!(&node, Node::Label(label) if closed.contains(label)) {
                body.insns.remove(id);
            }
        }
        return;
    }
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
