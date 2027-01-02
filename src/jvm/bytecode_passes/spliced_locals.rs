//! Give a structurally spliced lambda the slot order of the JVM inliner's method node.
//!
//! The caller already owns every slot below the lambda's recorded frame boundary. Its body uses
//! the same first-visit sorter as a compiled lambda. An exit that transfers a live local to the
//! caller, or a debug local that straddles the boundary, keeps the shared slot layout.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;

use super::analysis::{analyze_liveness_with_graph, ControlFlowGraph, VariableLiveness};
use super::coroutines::markers::{is_after_inline_marker, is_before_inline_marker};
use super::fix_stack::InlineSpill;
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

/// How the operand stacks FixStack saved constrain the sort of each splice, by its opening label.
#[derive(Default)]
struct SavedStackLayout {
    /// The nodes of a splice that restore a stack saved before it opened, with the result stores
    /// around them: their slots belong to the caller and no body local is numbered onto them.
    pinned: BTreeMap<LabelId, BTreeSet<usize>>,
    /// Splices around a stack FixStack saved inside them: sorted here, in the folded body's order,
    /// and not sorted again later.
    saved_inside: BTreeSet<LabelId>,
}

fn remap_range(
    method: &MethodNode,
    positions: &Positions,
    nodes: Range<usize>,
    first_local: u16,
    liveness: &mut Option<BoundaryLiveness>,
    preprocessed_order: Option<&[(u16, u16)]>,
    pinned: &BTreeSet<usize>,
) -> Option<Remap> {
    let body = positions.instructions(nodes.clone());
    let mut sorter = Sorter::new(first_local);
    // The slots a saved operand stack holds stay put, and no body local moves onto them.
    for &index in pinned.range(nodes.clone()) {
        let Node::Insn(original) = &method.nodes[index] else {
            continue;
        };
        if let Some((slot, width)) = instruction_slot(&mut original.clone()) {
            sorter.pin(*slot, width);
        }
    }
    // The inliner's sorter first meets the body as `preprocessNodeBeforeInline` left it.
    for &(slot, width) in preprocessed_order.unwrap_or_default() {
        sorter.remap(slot, width)?;
    }
    let mut moved = BTreeSet::new();
    let mut instructions = Vec::new();
    for (offset, node) in method.nodes[nodes.clone()].iter().enumerate() {
        let Node::Insn(original) = node else { continue };
        if pinned.contains(&(nodes.start + offset)) {
            continue;
        }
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
fn sort_ranges(
    method: &mut MethodNode,
    preprocess: bool,
    layout: &SavedStackLayout,
) -> (bool, BTreeSet<LabelId>) {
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
            layout.pinned.get(&scope.start).unwrap_or(&BTreeSet::new()),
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
    let (changed, boundaries) = sort_ranges(method, preprocess, &SavedStackLayout::default());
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
        let mut body = method.with_nodes(method.nodes[region.clone()].to_vec());
        body.inline_local_ranges.clear();
        body.marker_ends.clear();
        body.dead_arrival_labels.clear();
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
        let body_labels = body.label_count();
        let mut nodes = Vec::with_capacity(method.nodes.len());
        nodes.extend_from_slice(&method.nodes[..region.start]);
        nodes.extend(body.nodes);
        nodes.extend_from_slice(&method.nodes[region.end..]);
        let mut folded = method.with_nodes(nodes);
        // Folding the standalone copy may have allocated labels of its own; they come back with
        // its nodes, so the method has to count them too.
        while folded.label_count() < body_labels {
            folded.new_label();
        }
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

/// One stack FixStack saved: where its operands were stored, and the nodes that restore them under
/// the call's result (the result's own store and load included).
struct SavedStack {
    saved_at: usize,
    restored: BTreeSet<usize>,
}

fn saved_stacks(body: &EditableMethod, spills: &[InlineSpill]) -> Vec<SavedStack> {
    spills
        .iter()
        .filter_map(|spill| {
            let first = spill.stores.first()?;
            Some(SavedStack {
                saved_at: body.insns.index_of(*first),
                restored: spill
                    .restores
                    .iter()
                    .map(|id| body.insns.index_of(*id))
                    .collect(),
            })
        })
        .collect()
}

/// For each node of `body`, whether it lies inside a structurally spliced inline body.
pub(super) fn nodes_in_splices(body: &EditableMethod) -> Vec<bool> {
    let method = body.snapshot();
    let positions = Positions::new(&method);
    let mut inside = vec![false; method.nodes.len()];
    for range in &method.inline_local_ranges {
        for index in positions.nodes(range.start, range.end) {
            inside[index] = true;
        }
    }
    inside
}

/// For each node of `body` inside a structurally spliced inline body, the end of the highest local
/// slot that body (the innermost one around the node, nested bodies included) accesses; zero outside
/// any splice. kotlinc saves a stack inside a body above every local the body already holds.
pub(super) fn splice_local_ends(body: &EditableMethod) -> Vec<u16> {
    let method = body.snapshot();
    let positions = Positions::new(&method);
    let mut ends = vec![0u16; method.nodes.len()];
    let mut ranges: Vec<Range<usize>> = method
        .inline_local_ranges
        .iter()
        .map(|range| positions.nodes(range.start, range.end))
        .collect();
    // Outer ranges first, so the innermost range around a node writes last.
    ranges.sort_by_key(|nodes| std::cmp::Reverse(nodes.len()));
    for nodes in ranges {
        let end = nodes
            .clone()
            .filter_map(|index| match &method.nodes[index] {
                Node::Insn(insn) => {
                    instruction_slot(&mut insn.clone()).map(|(slot, width)| *slot + width)
                }
                _ => None,
            })
            .max()
            .unwrap_or(0);
        for index in nodes {
            ends[index] = end;
        }
    }
    ends
}

/// FixStack has materialized its reservations. Preserve the editable node identities, including
/// the anchors already owned by the coroutine transformer. `saved` holds the nodes FixStack
/// inserted to save a live operand stack.
pub(super) fn sort_after_fix_stack(
    body: &mut EditableMethod,
    saved: &HashSet<NodeId>,
    spills: &[InlineSpill],
) {
    if body.method.inline_local_ranges.is_empty() {
        return;
    }
    let mut method = body.snapshot();
    let saved_stacks = saved_stacks(body, spills);
    let inline_restored: BTreeSet<usize> = saved_stacks
        .iter()
        .flat_map(|stack| stack.restored.iter().copied())
        .collect();
    let ids = body.insns.ids();
    let positions = Positions::new(&method);
    let mut layout = SavedStackLayout::default();
    for range in &body.method.inline_local_ranges {
        let nodes = positions.nodes(range.start, range.end);
        let inside: Vec<usize> = nodes
            .clone()
            .filter(|&index| saved.contains(&ids[index]))
            .collect();
        if inside.is_empty() {
            continue;
        }
        let before: BTreeSet<u16> = (0..nodes.start)
            .filter_map(|index| match &method.nodes[index] {
                Node::Insn(insn) => saved_store_slot(insn),
                _ => None,
            })
            .collect();
        // One bracket's saved nodes stand together: the result store, the restore of the saved
        // words and the result load. A bracket opened before this splice and closed inside it
        // belongs to the caller: its words and its result are numbered after the saved stack,
        // not among the body's locals. A bracket this splice's own enclosing body opened
        // inside it numbers its locals in the body's first-meet order like any other local.
        let mut caller_owned: BTreeSet<usize> = inside
            .iter()
            .copied()
            .filter(|index| {
                saved_stacks
                    .iter()
                    .any(|stack| stack.saved_at < nodes.start && stack.restored.contains(index))
            })
            .collect();
        let mut run: Vec<usize> = Vec::new();
        let flush = |run: &mut Vec<usize>, owned: &mut BTreeSet<usize>| {
            let restores_before = run.iter().any(|&index| {
                matches!(&method.nodes[index], Node::Insn(insn)
                    if saved_access_slot(insn).is_some_and(|slot| before.contains(&slot)))
            });
            if restores_before {
                owned.extend(run.iter().copied());
            }
            run.clear();
        };
        for index in nodes.clone() {
            match &method.nodes[index] {
                Node::Insn(_)
                    if saved.contains(&ids[index]) && !inline_restored.contains(&index) =>
                {
                    run.push(index)
                }
                Node::Insn(_) => flush(&mut run, &mut caller_owned),
                Node::Label(_) | Node::Line { .. } => {}
            }
        }
        flush(&mut run, &mut caller_owned);
        if caller_owned.is_empty() {
            layout.saved_inside.insert(range.start);
        } else {
            layout.pinned.insert(range.start, caller_owned);
        }
    }
    // A splice around saved slots is laid out once here. Every other splice stays
    // pending afterwards: kotlinc folds an inlined body's temporaries before its locals are
    // sorted, so the fold and the sort that precede the optimizer still have to run over it.
    let ranges = std::mem::take(&mut body.method.inline_local_ranges);
    method.inline_local_ranges = ranges.clone();
    let (changed, boundaries) = sort_ranges(&mut method, true, &layout);
    let laid_out =
        |start: LabelId| layout.pinned.contains_key(&start) || layout.saved_inside.contains(&start);
    let closed: BTreeSet<LabelId> = ranges
        .iter()
        .filter(|range| laid_out(range.start))
        .flat_map(|range| [range.start, range.end])
        .filter(|label| boundaries.contains(label))
        .collect();
    body.method.inline_local_ranges = ranges
        .into_iter()
        .filter(|range| !laid_out(range.start))
        .collect();
    for (id, node) in ids.into_iter().zip(method.nodes) {
        if matches!(&node, Node::Label(label) if closed.contains(label)) {
            body.insns.remove(id);
        } else if changed && *body.insns.node(id) != node {
            body.insns.set(id, node);
        }
    }
    if changed {
        body.method.local_variables = method.local_variables;
        body.method.max_locals = method.max_locals;
    }
}

fn saved_store_slot(insn: &Insn) -> Option<u16> {
    match insn {
        Insn::Var { op, slot } if (0x36..=0x3a).contains(op) => Some(*slot),
        _ => None,
    }
}

fn saved_access_slot(insn: &Insn) -> Option<u16> {
    match insn {
        Insn::Var { slot, .. } => Some(*slot),
        _ => None,
    }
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
