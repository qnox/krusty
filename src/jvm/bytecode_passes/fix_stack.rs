//! kotlinc's `FixStackMethodTransformer` (`codegen/optimization/fixStack/`): saves the operand stack
//! around a call bracketed by `InlineMarker.beforeInlineCall`/`afterInlineCall` and around a
//! `try`/`catch` entered with values on the stack (`saveStackBeforeTry`/`restoreStackInTryCatch`).
//! Whatever is on the stack at the opening marker is stored into fresh locals above existing ones,
//! and reloaded at the closing inline marker (under the call's result) or at the start of the
//! `try` body and each typed `catch` handler. A suspension point needs this as well, because
//! resuming enters the method with an empty stack.

use super::analysis::{
    analyze_with, AnalyzerError, AnalyzerOptions, At, BasicInterpreter, BasicValue, Executor,
    Frame, Interpreter, Value,
};
use super::insn_list::{EditableMethod, NodeId};
use super::opcodes::*;
use crate::jvm::bytecode::TryStackPairs;
use crate::jvm::bytecode_passes::coroutines::markers::{
    has_reserved_inline_locals, is_after_inline_marker, is_before_inline_marker, is_inline_marker,
    is_restore_stack_in_try_catch_marker, is_save_stack_before_try_marker,
};
use crate::jvm::method_node::{Insn, Node};

/// kotlinc's `FixStackValue`: a stack word's kind, as loads, stores and pops need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FixStackValue {
    Int,
    Long,
    Float,
    Double,
    Object,
    Uninitialized,
}

impl Value for FixStackValue {
    fn size(&self) -> usize {
        match self {
            FixStackValue::Long | FixStackValue::Double => 2,
            _ => 1,
        }
    }
}

impl FixStackValue {
    fn of(value: &BasicValue) -> FixStackValue {
        match value {
            BasicValue::Uninitialized => FixStackValue::Uninitialized,
            BasicValue::Int
            | BasicValue::Boolean
            | BasicValue::Char
            | BasicValue::Byte
            | BasicValue::Short => FixStackValue::Int,
            BasicValue::Long => FixStackValue::Long,
            BasicValue::Float => FixStackValue::Float,
            BasicValue::Double => FixStackValue::Double,
            BasicValue::Reference(_) | BasicValue::Null => FixStackValue::Object,
        }
    }

    /// A basic value of this kind, for the basic interpreter to compute a result from.
    fn representative(self) -> BasicValue {
        match self {
            FixStackValue::Int => BasicValue::Int,
            FixStackValue::Long => BasicValue::Long,
            FixStackValue::Float => BasicValue::Float,
            FixStackValue::Double => BasicValue::Double,
            FixStackValue::Object => BasicValue::reference("Ljava/lang/Object;"),
            FixStackValue::Uninitialized => BasicValue::Uninitialized,
        }
    }

    fn load(self) -> u8 {
        match self {
            FixStackValue::Int => ILOAD,
            FixStackValue::Long => LLOAD,
            FixStackValue::Float => FLOAD,
            FixStackValue::Double => DLOAD,
            FixStackValue::Object | FixStackValue::Uninitialized => ALOAD,
        }
    }

    fn store(self) -> u8 {
        self.load() - ILOAD + ISTORE
    }
}

/// kotlinc's `FixStackInterpreter`: the basic interpreter's result, reduced to its kind.
struct FixStackInterpreter;

fn representatives(values: &[FixStackValue]) -> Vec<BasicValue> {
    values.iter().map(|value| value.representative()).collect()
}

fn kind(result: Option<BasicValue>) -> Option<FixStackValue> {
    result.as_ref().map(FixStackValue::of)
}

impl Interpreter for FixStackInterpreter {
    type V = FixStackValue;

    fn new_value(&mut self, ty: Option<&str>) -> Option<FixStackValue> {
        kind(BasicInterpreter.new_value(ty))
    }

    fn new_operation(&mut self, at: &At) -> Result<FixStackValue, AnalyzerError> {
        Ok(FixStackValue::of(&BasicInterpreter.new_operation(at)?))
    }

    fn copy_operation(
        &mut self,
        at: &At,
        value: &FixStackValue,
    ) -> Result<FixStackValue, AnalyzerError> {
        Ok(match at.insn {
            Insn::Var { op: ILOAD, .. } => FixStackValue::Int,
            Insn::Var { op: LLOAD, .. } => FixStackValue::Long,
            Insn::Var { op: FLOAD, .. } => FixStackValue::Float,
            Insn::Var { op: DLOAD, .. } => FixStackValue::Double,
            Insn::Var { op: ALOAD, .. } => FixStackValue::Object,
            _ => *value,
        })
    }

    fn unary_operation(
        &mut self,
        at: &At,
        value: &FixStackValue,
    ) -> Result<Option<FixStackValue>, AnalyzerError> {
        Ok(kind(
            BasicInterpreter.unary_operation(at, &value.representative())?,
        ))
    }

    fn binary_operation(
        &mut self,
        at: &At,
        first: &FixStackValue,
        second: &FixStackValue,
    ) -> Result<Option<FixStackValue>, AnalyzerError> {
        Ok(kind(BasicInterpreter.binary_operation(
            at,
            &first.representative(),
            &second.representative(),
        )?))
    }

    fn ternary_operation(
        &mut self,
        _at: &At,
        _first: &FixStackValue,
        _second: &FixStackValue,
        _third: &FixStackValue,
    ) -> Result<Option<FixStackValue>, AnalyzerError> {
        Ok(None)
    }

    fn nary_operation(
        &mut self,
        at: &At,
        values: &[FixStackValue],
    ) -> Result<Option<FixStackValue>, AnalyzerError> {
        Ok(kind(
            BasicInterpreter.nary_operation(at, &representatives(values))?,
        ))
    }

    fn return_operation(
        &mut self,
        _at: &At,
        _value: &FixStackValue,
        _expected: &FixStackValue,
    ) -> Result<(), AnalyzerError> {
        Ok(())
    }

    fn merge(&mut self, first: &FixStackValue, _second: &FixStackValue) -> FixStackValue {
        // The fast stack analyzer never merges: a node keeps the first frame that reaches it.
        *first
    }
}

/// `FixStackAnalyzer.FixStackFrame`: an opening marker saves the stack and clears it; the matching
/// closing inline marker puts saved values back under the call's result, and a paired `try`/`catch`
/// restore marker puts its saved values back as the stack.
struct FixStackFrames<'a> {
    /// The opening marker of each closing one, by node index.
    opening: &'a [Option<usize>],
    /// Paired `saveStackBeforeTry`/`restoreStackInTryCatch` markers.
    try_pairs: &'a TryStackPairs,
    /// The stack each opening or `Save` marker saved, by node index.
    spilled: Vec<Option<Vec<FixStackValue>>>,
}

impl Executor<FixStackInterpreter> for FixStackFrames<'_> {
    fn execute(
        &mut self,
        frame: &mut Frame<FixStackValue>,
        at: &At,
        interpreter: &mut FixStackInterpreter,
    ) -> Result<(), AnalyzerError> {
        let node = Node::Insn(at.insn.clone());
        if is_before_inline_marker(&node) || is_save_stack_before_try_marker(&node) {
            self.spilled[at.index] = Some(std::mem::take(&mut frame.stack));
        } else if is_after_inline_marker(&node) {
            let saved = self.opening[at.index]
                .and_then(|opening| self.spilled[opening].clone())
                .ok_or_else(|| AnalyzerError {
                    index: at.index,
                    message: "a closing inline marker whose opening one saved no stack".to_string(),
                })?;
            let result = frame.stack.pop();
            frame.stack = saved;
            frame.stack.extend(result);
        } else if is_restore_stack_in_try_catch_marker(&node) {
            let saved = self
                .try_pairs
                .save_of(at.index)
                .and_then(|save| self.spilled[save].clone())
                .ok_or_else(|| AnalyzerError {
                    index: at.index,
                    message: "a try/catch restore marker whose save marker saved no stack"
                        .to_string(),
                })?;
            frame.stack = saved;
        }
        frame.execute(at, interpreter)
    }
}

/// Why the stack could not be fixed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixStackError {
    Analysis(AnalyzerError),
    /// A closing marker where more than the call's result is on the stack.
    ResultShape(usize),
    /// An uninitialized value on the stack an opening marker saves.
    UninitializedValue(usize),
    /// A reserved opening marker is not followed by the inline-frame local whose slot bounds the
    /// reservation, or that reservation overlaps another saved stack.
    ReservedLocalLayout(usize),
}

/// A saved stack: its values bottom-first and the first local they are stored from
/// (`SavedStackDescriptor`).
#[derive(Clone, Debug)]
struct SavedStack {
    values: Vec<FixStackValue>,
    first_local: u16,
}

impl SavedStack {
    fn first_unused_local(&self) -> u16 {
        self.first_local
            + self
                .values
                .iter()
                .map(|value| value.size() as u16)
                .sum::<u16>()
    }
}

/// A change to the body, made once the analysis that decided it is no longer read.
type DeferredAction = Box<dyn FnOnce(&mut EditableMethod)>;

/// The nodes FixStack inserted around one inline call: the stores that save the operands before
/// the call opens, and the loads (with the result's store and load) that restore them after it.
#[derive(Default)]
pub(super) struct InlineSpill {
    pub(super) stores: Vec<NodeId>,
    pub(super) restores: Vec<NodeId>,
}

type InlineSpills = std::rc::Rc<std::cell::RefCell<std::collections::HashMap<NodeId, InlineSpill>>>;

/// The first word reserved for a stack spill. A reserved opening marker is emitted immediately
/// before the inline-frame marker's `iconst_0; istore`: the frame map placed that local after one
/// word per word on the operand stack, so subtracting the spill width recovers the reservation.
fn reserved_first_local(method: &EditableMethod, opening: NodeId, words: u16) -> Option<u16> {
    let mut cursor = method.insns.next(opening);
    let mut saw_zero = false;
    while let Some(id) = cursor {
        match method.insns.node(id) {
            Node::Insn(Insn::Op(ICONST_0)) if !saw_zero => saw_zero = true,
            Node::Insn(Insn::Var { op: ISTORE, slot }) if saw_zero => {
                return slot.checked_sub(words);
            }
            Node::Insn(_) => return None,
            Node::Label(_) | Node::Line { .. } => {}
        }
        cursor = method.insns.next(id);
    }
    None
}

/// `FixStackMethodTransformer.transform`, for the inline-call markers.
pub(crate) fn fix_stack(method: &mut EditableMethod, owner: &str) -> Result<(), FixStackError> {
    let existing: std::collections::HashSet<NodeId> = method.insns.ids().into_iter().collect();
    // kotlinc's inliner has already saved the stacks inside an inlined body when the caller's
    // FixStack runs, so the stacks the caller saves itself sit above all of them. A trial run
    // over a copy finds where the bodies' own stacks end.
    let mut inner_high = 0;
    {
        let mut trial = EditableMethod::new(method.snapshot());
        normalize_inline_stacks(&mut trial, owner, 0, &mut inner_high)?;
    }
    let spills = normalize_inline_stacks(method, owner, inner_high, &mut 0)?;
    let spills: Vec<InlineSpill> = spills.into_iter().map(|(_, spill)| spill).collect();
    let saved: std::collections::HashSet<NodeId> = method
        .insns
        .ids()
        .into_iter()
        .filter(|id| !existing.contains(id))
        .collect();
    super::spliced_locals::sort_after_fix_stack(method, &saved, &spills);
    Ok(())
}

fn normalize_inline_stacks(
    method: &mut EditableMethod,
    owner: &str,
    top_floor: u16,
    inner_high: &mut u16,
) -> Result<std::collections::HashMap<NodeId, InlineSpill>, FixStackError> {
    let spills = InlineSpills::default();
    let ids = method.insns.ids();
    // FixStackContext: pair each closing inline marker with its opening one, and check for try-stack
    // markers.
    let mut open = Vec::new();
    let mut pairs: Vec<(NodeId, NodeId)> = Vec::new();
    let mut has_try_markers = false;
    for &id in &ids {
        let node = method.insns.node(id);
        if is_before_inline_marker(node) {
            open.push(id);
        } else if is_after_inline_marker(node) {
            let opening = open.pop().ok_or_else(|| {
                FixStackError::Analysis(AnalyzerError {
                    index: method.insns.index_of(id),
                    message: "a closing inline marker without an opening one".to_string(),
                })
            })?;
            pairs.push((opening, id));
        } else if is_save_stack_before_try_marker(node)
            || is_restore_stack_in_try_catch_marker(node)
        {
            has_try_markers = true;
        }
    }
    if pairs.is_empty() && open.is_empty() && !has_try_markers {
        return Ok(Default::default());
    }
    if !open.is_empty() {
        // Inconsistent markers are dropped rather than acted on, as kotlinc does.
        for id in ids {
            let node = method.insns.node(id);
            if is_inline_marker(node, None)
                || is_save_stack_before_try_marker(node)
                || is_restore_stack_in_try_catch_marker(node)
            {
                method.insns.remove(id);
            }
        }
        return Ok(Default::default());
    }
    let snapshot = method.snapshot();
    let mut opening = vec![None; snapshot.nodes.len()];
    for (before, after) in &pairs {
        opening[method.insns.index_of(*after)] = Some(method.insns.index_of(*before));
    }
    let mut label_positions = vec![None; snapshot.label_count()];
    for (idx, node) in snapshot.nodes.iter().enumerate() {
        if let Node::Label(label) = node {
            if let Some(slot) = label_positions.get_mut(label.index()) {
                *slot = Some(idx);
            }
        }
    }
    let try_pairs = TryStackPairs::of_nodes(
        &snapshot.nodes,
        snapshot.try_catch_blocks.iter().filter_map(|block| {
            let start = label_positions
                .get(block.start.index())
                .copied()
                .flatten()?;
            let handler = label_positions
                .get(block.handler.index())
                .copied()
                .flatten()?;
            Some((start, handler))
        }),
    );
    if let Some(unpaired) = try_pairs.first_unpaired_restore() {
        return Err(FixStackError::Analysis(AnalyzerError {
            index: unpaired,
            message: "an unpaired try/catch restore marker".to_string(),
        }));
    }
    let mut frames_hook = FixStackFrames {
        opening: &opening,
        try_pairs: &try_pairs,
        spilled: vec![None; snapshot.nodes.len()],
    };
    let frames = analyze_with(
        &snapshot,
        owner,
        &mut FixStackInterpreter,
        &mut frames_hook,
        AnalyzerOptions {
            prune_exception_edges: false,
            fast_handlers: true,
            fast_merge: true,
            ..AnalyzerOptions::default()
        },
    )
    .map_err(FixStackError::Analysis)?;

    // LocalVariablesManager: saved stacks take locals above every other saved stack. Inline
    // brackets keep a LIFO range while live; `try`/`catch` saves monotonically advance a
    // high-water mark matching kotlinc's `LocalVariablesManager`.
    let initial_max_locals = method.method.max_locals;
    let in_splice = super::spliced_locals::nodes_in_splices(method);
    let mut top_level: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    let mut try_high_water = initial_max_locals;
    // Stacks saved inside inlined bodies keep their own mark: the caller's spills sit above them,
    // and a body's spill must never be numbered onto a caller's live one.
    let mut inner_high_water = initial_max_locals;
    let mut try_saved: Vec<Option<SavedStack>> = vec![None; snapshot.nodes.len()];
    let mut live: Vec<(NodeId, SavedStack)> = Vec::new();
    let live_first_unused = |live: &[(NodeId, SavedStack)]| {
        live.iter()
            // An enclosing bracket whose opening stack was empty owns no local range. In
            // particular, the suspend-call bracket around an inline argument may be live while
            // the argument's reserved bracket uses locals below `initial_max_locals`.
            .filter(|(_, saved)| !saved.values.is_empty())
            .map(|(_, saved)| saved.first_unused_local())
            .max()
            .unwrap_or(0)
    };
    let first_unused = |live: &[(NodeId, SavedStack)], try_high_water: u16| {
        try_high_water.max(live_first_unused(live))
    };
    let mut actions: Vec<DeferredAction> = Vec::new();
    for id in ids {
        let node = method.insns.node(id).clone();
        let index = method.insns.index_of(id);
        if is_before_inline_marker(&node) {
            let values = frames_hook.spilled[index].clone().unwrap_or_default();
            let live_marker = frames_hook.spilled[index].is_some();
            if values.contains(&FixStackValue::Uninitialized) {
                return Err(FixStackError::UninitializedValue(index));
            }
            let after = pairs
                .iter()
                .find(|(before, _)| *before == id)
                .map(|(_, after)| *after)
                .expect("every opening marker was paired");
            let after_reachable = frames.get(method.insns.index_of(after)).is_some();
            if live_marker && !values.is_empty() && !after_reachable {
                live.push((
                    id,
                    SavedStack {
                        values: Vec::new(),
                        first_local: 0,
                    },
                ));
                actions.push(Box::new(move |method| {
                    method.insns.insert_before(id, pops(&values));
                    method.insns.remove(id);
                }));
                continue;
            }
            let words = values.iter().map(|value| value.size() as u16).sum::<u16>();
            let is_top_level = !in_splice[index];
            let first_local = if has_reserved_inline_locals(&node) {
                let Some(reserved) = reserved_first_local(method, id, words) else {
                    return Err(FixStackError::ReservedLocalLayout(index));
                };
                // An enclosing stack saved in the method's own body lies above `maxLocals`, one
                // saved inside an inline lambda below this reservation; neither may share a word.
                let Some(end) = reserved.checked_add(words) else {
                    return Err(FixStackError::ReservedLocalLayout(index));
                };
                if end > initial_max_locals
                    || live.iter().any(|(_, saved)| {
                        !saved.values.is_empty()
                            && saved.first_local < end
                            && reserved < saved.first_unused_local()
                    })
                {
                    return Err(FixStackError::ReservedLocalLayout(index));
                }
                reserved
            } else if is_top_level {
                first_unused(&live, try_high_water).max(top_floor)
            } else {
                // A body's own stacks do not see the caller's, which are numbered after them.
                let visible: Vec<_> = live
                    .iter()
                    .filter(|(opening, _)| !top_level.contains(opening))
                    .cloned()
                    .collect();
                first_unused(&visible, inner_high_water)
            };
            let saved = SavedStack {
                values,
                first_local,
            };
            if is_top_level {
                top_level.insert(id);
            } else {
                *inner_high = (*inner_high).max(saved.first_unused_local());
            }
            method.method.max_locals = method.method.max_locals.max(saved.first_unused_local());
            live.push((id, saved.clone()));
            let spills = spills.clone();
            actions.push(Box::new(move |method| {
                if live_marker {
                    let inserted = method.insns.insert_before(id, stores(&saved));
                    spills.borrow_mut().entry(id).or_default().stores = inserted;
                }
                method.insns.remove(id);
            }));
        } else if is_after_inline_marker(&node) {
            let (before, _) = pairs
                .iter()
                .find(|(_, after)| *after == id)
                .expect("every closing marker was paired");
            let position = live
                .iter()
                .position(|(opening, _)| opening == before)
                .expect("an opening marker's stack is saved until its closing one");
            let saved = live[position].1.clone();
            let stack = frames.get(index).map(|frame| frame.stack);
            match stack {
                Some(stack) if !saved.values.is_empty() => match stack {
                    [result] => {
                        let result = *result;
                        let result_local = if top_level.contains(before) {
                            first_unused(&live, try_high_water).max(top_floor)
                        } else {
                            let visible: Vec<_> = live
                                .iter()
                                .filter(|(opening, _)| !top_level.contains(opening))
                                .cloned()
                                .collect();
                            let local = first_unused(&visible, inner_high_water);
                            *inner_high = (*inner_high).max(local + result.size() as u16);
                            local
                        };
                        method.method.max_locals = method
                            .method
                            .max_locals
                            .max(result_local + result.size() as u16);
                        let opening = *before;
                        let spills = spills.clone();
                        actions.push(Box::new(move |method| {
                            let mut nodes = vec![Node::Insn(Insn::Var {
                                op: result.store(),
                                slot: result_local,
                            })];
                            nodes.extend(loads(&saved));
                            nodes.push(Node::Insn(Insn::Var {
                                op: result.load(),
                                slot: result_local,
                            }));
                            let inserted = method.insns.insert_before(id, nodes);
                            spills.borrow_mut().entry(opening).or_default().restores = inserted;
                            method.insns.remove(id);
                        }));
                    }
                    [] => {
                        let opening = *before;
                        let spills = spills.clone();
                        actions.push(Box::new(move |method| {
                            let inserted = method.insns.insert_before(id, loads(&saved));
                            spills.borrow_mut().entry(opening).or_default().restores = inserted;
                            method.insns.remove(id);
                        }));
                    }
                    _ => return Err(FixStackError::ResultShape(index)),
                },
                _ => actions.push(Box::new(move |method| method.insns.remove(id))),
            }
            // A bracket around a `try` keeps its saved stack's locals for the rest of the method:
            // kotlinc's restore at the handlers' exits does not free them for a later call.
            let opening_index = method.insns.index_of(*before);
            let holds_try = snapshot.try_catch_blocks.iter().any(|block| {
                label_positions
                    .get(block.start.index())
                    .copied()
                    .flatten()
                    .is_some_and(|start| opening_index < start && start < index)
            });
            if holds_try && !live[position].1.values.is_empty() {
                let end = live[position].1.first_unused_local();
                if top_level.contains(before) {
                    try_high_water = try_high_water.max(end);
                } else {
                    inner_high_water = inner_high_water.max(end);
                }
            }
            live.remove(position);
        } else if is_save_stack_before_try_marker(&node) {
            let values = frames_hook.spilled[index].clone().unwrap_or_default();
            let live_marker = frames_hook.spilled[index].is_some();
            if values.contains(&FixStackValue::Uninitialized) {
                return Err(FixStackError::UninitializedValue(index));
            }
            if live_marker && !values.is_empty() {
                let inner = in_splice[index];
                let first_local = if inner {
                    let visible: Vec<_> = live
                        .iter()
                        .filter(|(opening, _)| !top_level.contains(opening))
                        .cloned()
                        .collect();
                    first_unused(&visible, inner_high_water)
                } else {
                    first_unused(&live, try_high_water).max(top_floor)
                };
                let saved = SavedStack {
                    values,
                    first_local,
                };
                if inner {
                    inner_high_water = saved.first_unused_local();
                    *inner_high = (*inner_high).max(inner_high_water);
                } else {
                    try_high_water = saved.first_unused_local();
                }
                method.method.max_locals = method.method.max_locals.max(saved.first_unused_local());
                try_saved[index] = Some(saved.clone());
                actions.push(Box::new(move |method| {
                    method.insns.insert_before(id, stores(&saved));
                    method.insns.remove(id);
                }));
            } else {
                actions.push(Box::new(move |method| method.insns.remove(id)));
            }
        } else if is_restore_stack_in_try_catch_marker(&node) {
            let saved = try_pairs
                .save_of(index)
                .and_then(|save| try_saved[save].clone());
            if let Some(saved) = saved {
                actions.push(Box::new(move |method| {
                    method.insns.insert_before(id, loads(&saved));
                    method.insns.remove(id);
                }));
            } else {
                actions.push(Box::new(move |method| method.insns.remove(id)));
            }
        }
    }
    for action in actions {
        action(method);
    }
    Ok(spills.take())
}

fn stores(saved: &SavedStack) -> Vec<Node> {
    let mut local = saved.first_unused_local();
    let mut stores = Vec::with_capacity(saved.values.len());
    for value in saved.values.iter().rev() {
        local -= value.size() as u16;
        stores.push(Node::Insn(Insn::Var {
            op: value.store(),
            slot: local,
        }));
    }
    stores
}

fn pops(values: &[FixStackValue]) -> Vec<Node> {
    values
        .iter()
        .rev()
        .map(|value| Node::Insn(Insn::Op(if value.size() == 2 { POP2 } else { POP })))
        .collect()
}

fn loads(saved: &SavedStack) -> Vec<Node> {
    let mut local = saved.first_local;
    saved
        .values
        .iter()
        .map(|value| {
            let node = Node::Insn(Insn::Var {
                op: value.load(),
                slot: local,
            });
            local += value.size() as u16;
            node
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::method_node::MethodNode;

    fn marker(name: &str) -> Node {
        Node::Insn(Insn::Method {
            op: INVOKESTATIC,
            owner: "kotlin/jvm/internal/InlineMarker".to_string(),
            name: name.to_string(),
            desc: "()V".to_string(),
            interface: false,
        })
    }

    #[test]
    fn a_reserved_spill_precedes_the_inline_frame_local() {
        let mut method = MethodNode::new(0x0008, "f", "()I");
        method.max_locals = 2;
        method.nodes = vec![
            Node::Insn(Insn::Op(ICONST_1)),
            marker("beforeInlineCallWithReservedLocals"),
            Node::Insn(Insn::Op(ICONST_0)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 1,
            }),
            marker("afterInlineCall"),
            Node::Insn(Insn::Op(IRETURN)),
        ];
        let mut editable = EditableMethod::new(method);

        fix_stack(&mut editable, "T").expect("the reserved bracket is valid");
        let finished = editable.finish();

        assert_eq!(finished.max_locals, 2);
        assert_eq!(
            finished.nodes,
            vec![
                Node::Insn(Insn::Op(ICONST_1)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 0,
                }),
                Node::Insn(Insn::Op(ICONST_0)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 1,
                }),
                Node::Insn(Insn::Var { op: ILOAD, slot: 0 }),
                Node::Insn(Insn::Op(IRETURN)),
            ]
        );
    }

    #[test]
    fn a_reserved_spill_nests_below_a_stack_saved_above_max_locals() {
        let mut method = MethodNode::new(0x0008, "f", "()I");
        method.max_locals = 3;
        method.nodes = vec![
            Node::Insn(Insn::Op(ICONST_1)),
            marker("beforeInlineCall"),
            Node::Insn(Insn::Op(ICONST_0)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 0,
            }),
            Node::Insn(Insn::Op(ICONST_5)),
            marker("beforeInlineCallWithReservedLocals"),
            Node::Insn(Insn::Op(ICONST_0)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 2,
            }),
            marker("afterInlineCall"),
            marker("afterInlineCall"),
            Node::Insn(Insn::Op(IADD)),
            Node::Insn(Insn::Op(IRETURN)),
        ];
        let mut editable = EditableMethod::new(method);

        fix_stack(&mut editable, "T")
            .expect("the outer save above maxLocals does not overlap the inner reservation");
        let finished = editable.finish();

        assert_eq!(finished.max_locals, 5);
        assert_eq!(
            finished.nodes,
            vec![
                Node::Insn(Insn::Op(ICONST_1)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 3,
                }),
                Node::Insn(Insn::Op(ICONST_0)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 0,
                }),
                Node::Insn(Insn::Op(ICONST_5)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 1,
                }),
                Node::Insn(Insn::Op(ICONST_0)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 2,
                }),
                Node::Insn(Insn::Var { op: ILOAD, slot: 1 }),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 4,
                }),
                Node::Insn(Insn::Var { op: ILOAD, slot: 3 }),
                Node::Insn(Insn::Var { op: ILOAD, slot: 4 }),
                Node::Insn(Insn::Op(IADD)),
                Node::Insn(Insn::Op(IRETURN)),
            ]
        );
    }

    #[test]
    fn an_empty_enclosing_bracket_does_not_occupy_the_reserved_local_range() {
        let mut method = MethodNode::new(0x0008, "f", "()V");
        method.max_locals = 2;
        method.nodes = vec![
            marker("beforeInlineCall"),
            Node::Insn(Insn::Op(ICONST_1)),
            marker("beforeInlineCallWithReservedLocals"),
            Node::Insn(Insn::Op(ICONST_0)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 1,
            }),
            marker("afterInlineCall"),
            Node::Insn(Insn::Op(POP)),
            marker("afterInlineCall"),
            Node::Insn(Insn::Op(RETURN)),
        ];
        let mut editable = EditableMethod::new(method);

        fix_stack(&mut editable, "T")
            .expect("an empty outer save does not overlap the inner reserved spill");
        let finished = editable.finish();

        assert_eq!(finished.max_locals, 2);
        assert_eq!(
            finished.nodes,
            vec![
                Node::Insn(Insn::Op(ICONST_1)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 0,
                }),
                Node::Insn(Insn::Op(ICONST_0)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 1,
                }),
                Node::Insn(Insn::Var { op: ILOAD, slot: 0 }),
                Node::Insn(Insn::Op(POP)),
                Node::Insn(Insn::Op(RETURN)),
            ]
        );
    }

    const ICONST_2: u8 = 0x05;
    const ICONST_3: u8 = 0x06;
    const ICONST_4: u8 = 0x07;

    #[test]
    fn saves_and_restores_stack_around_try_and_catch() {
        use crate::jvm::method_node::TryCatchBlock;
        let mut method = MethodNode::new(0x0008, "f", "()I");
        method.max_locals = 2;
        let start = method.new_label();
        let end = method.new_label();
        let handler = method.new_label();
        let after = method.new_label();
        method.try_catch_blocks.push(TryCatchBlock {
            start,
            end,
            handler,
            catch_type: Some("java/lang/Exception".to_string()),
        });
        method.nodes = vec![
            Node::Insn(Insn::Op(ICONST_1)),
            marker("saveStackBeforeTry"),
            Node::Label(start),
            Node::Insn(Insn::Op(NOP)),
            marker("restoreStackInTryCatch"),
            Node::Insn(Insn::Op(ICONST_2)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 0,
            }),
            Node::Insn(Insn::Jump {
                op: GOTO,
                target: after,
            }),
            Node::Label(end),
            Node::Label(handler),
            Node::Insn(Insn::Var {
                op: ASTORE,
                slot: 1,
            }),
            marker("restoreStackInTryCatch"),
            Node::Insn(Insn::Op(ICONST_3)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 0,
            }),
            Node::Label(after),
            Node::Insn(Insn::Var { op: ILOAD, slot: 0 }),
            Node::Insn(Insn::Op(IADD)),
            Node::Insn(Insn::Op(IRETURN)),
        ];
        let mut editable = EditableMethod::new(method);

        fix_stack(&mut editable, "T").expect("try/catch stack save and restore are valid");
        let finished = editable.finish();

        assert_eq!(finished.max_locals, 3);
        assert_eq!(
            finished.nodes,
            vec![
                Node::Insn(Insn::Op(ICONST_1)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 2,
                }),
                Node::Label(start),
                Node::Insn(Insn::Op(NOP)),
                Node::Insn(Insn::Var { op: ILOAD, slot: 2 }),
                Node::Insn(Insn::Op(ICONST_2)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 0,
                }),
                Node::Insn(Insn::Jump {
                    op: GOTO,
                    target: after,
                }),
                Node::Label(end),
                Node::Label(handler),
                Node::Insn(Insn::Var {
                    op: ASTORE,
                    slot: 1,
                }),
                Node::Insn(Insn::Var { op: ILOAD, slot: 2 }),
                Node::Insn(Insn::Op(ICONST_3)),
                Node::Insn(Insn::Var {
                    op: ISTORE,
                    slot: 0,
                }),
                Node::Label(after),
                Node::Insn(Insn::Var { op: ILOAD, slot: 0 }),
                Node::Insn(Insn::Op(IADD)),
                Node::Insn(Insn::Op(IRETURN)),
            ]
        );
    }

    #[test]
    fn sequential_and_nested_try_blocks_allocate_monotonic_slots() {
        use crate::jvm::method_node::TryCatchBlock;
        let mut method = MethodNode::new(0x0008, "f", "()I");
        method.max_locals = 2;
        let s1 = method.new_label();
        let e1 = method.new_label();
        let h1 = method.new_label();
        let a1 = method.new_label();
        let s2 = method.new_label();
        let e2 = method.new_label();
        let h2 = method.new_label();
        let a2 = method.new_label();
        let s3 = method.new_label();
        let e3 = method.new_label();
        let h3 = method.new_label();
        let a3 = method.new_label();
        // Inner nested in s1, then sequential s3 after s1.
        method.try_catch_blocks.push(TryCatchBlock {
            start: s2,
            end: e2,
            handler: h2,
            catch_type: Some("java/lang/Exception".to_string()),
        });
        method.try_catch_blocks.push(TryCatchBlock {
            start: s1,
            end: e1,
            handler: h1,
            catch_type: Some("java/lang/Exception".to_string()),
        });
        method.try_catch_blocks.push(TryCatchBlock {
            start: s3,
            end: e3,
            handler: h3,
            catch_type: None,
        });
        method.nodes = vec![
            Node::Insn(Insn::Op(ICONST_1)),
            marker("saveStackBeforeTry"),
            Node::Label(s1),
            Node::Insn(Insn::Op(NOP)),
            marker("restoreStackInTryCatch"),
            marker("saveStackBeforeTry"),
            Node::Label(s2),
            Node::Insn(Insn::Op(NOP)),
            marker("restoreStackInTryCatch"),
            Node::Insn(Insn::Op(ICONST_2)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 0,
            }),
            Node::Insn(Insn::Jump {
                op: GOTO,
                target: a2,
            }),
            Node::Label(e2),
            Node::Label(h2),
            Node::Insn(Insn::Var {
                op: ASTORE,
                slot: 1,
            }),
            marker("restoreStackInTryCatch"),
            Node::Insn(Insn::Op(ICONST_3)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 0,
            }),
            Node::Label(a2),
            Node::Insn(Insn::Jump {
                op: GOTO,
                target: a1,
            }),
            Node::Label(e1),
            Node::Label(h1),
            Node::Insn(Insn::Var {
                op: ASTORE,
                slot: 1,
            }),
            marker("restoreStackInTryCatch"),
            Node::Insn(Insn::Op(ICONST_4)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 0,
            }),
            Node::Label(a1),
            Node::Insn(Insn::Var { op: ILOAD, slot: 0 }),
            marker("saveStackBeforeTry"),
            Node::Label(s3),
            Node::Insn(Insn::Op(NOP)),
            marker("restoreStackInTryCatch"),
            Node::Insn(Insn::Op(ICONST_5)),
            Node::Insn(Insn::Var {
                op: ISTORE,
                slot: 0,
            }),
            Node::Insn(Insn::Jump {
                op: GOTO,
                target: a3,
            }),
            Node::Label(e3),
            Node::Label(h3),
            Node::Insn(Insn::Var {
                op: ASTORE,
                slot: 1,
            }),
            Node::Insn(Insn::Var { op: ALOAD, slot: 1 }),
            Node::Insn(Insn::Op(ATHROW)),
            Node::Label(a3),
            Node::Insn(Insn::Var { op: ILOAD, slot: 0 }),
            Node::Insn(Insn::Op(IADD)),
            Node::Insn(Insn::Op(IADD)),
            Node::Insn(Insn::Op(IRETURN)),
        ];
        let mut editable = EditableMethod::new(method);

        fix_stack(&mut editable, "T").expect("nested, sequential, and finally try saves are valid");
        let finished = editable.finish();

        // Slot 2 for outer try, slot 3 for inner try, slots 4 and 5 for sequential try ([I, I]).
        assert_eq!(finished.max_locals, 6);
        let save_slots: Vec<u16> = finished
            .nodes
            .iter()
            .filter_map(|node| match node {
                Node::Insn(Insn::Var { op: ISTORE, slot }) if *slot >= 2 => Some(*slot),
                _ => None,
            })
            .collect();
        assert_eq!(save_slots, vec![2, 3, 5, 4]);
    }

    #[test]
    fn unreachable_after_inline_pops_saved_stack_without_allocating_locals() {
        let mut method = MethodNode::new(0x0008, "f", "()I");
        method.max_locals = 1;
        let loop_head = method.new_label();
        method.nodes = vec![
            Node::Insn(Insn::Op(ICONST_1)),
            Node::Insn(Insn::Op(LCONST_0)),
            Node::Insn(Insn::Op(ICONST_2)),
            marker("beforeInlineCall"),
            Node::Label(loop_head),
            Node::Insn(Insn::Op(ICONST_3)),
            Node::Insn(Insn::Op(IRETURN)),
            Node::Insn(Insn::Jump {
                op: GOTO,
                target: loop_head,
            }),
            marker("afterInlineCall"),
            Node::Insn(Insn::Op(POP)),
            Node::Insn(Insn::Op(POP2)),
            Node::Insn(Insn::Op(IRETURN)),
        ];
        let mut editable = EditableMethod::new(method);

        fix_stack(&mut editable, "T").expect("dead afterInlineCall pops the saved stack");
        let finished = editable.finish();

        assert_eq!(finished.max_locals, 1);
        assert_eq!(
            finished.nodes,
            vec![
                Node::Insn(Insn::Op(ICONST_1)),
                Node::Insn(Insn::Op(LCONST_0)),
                Node::Insn(Insn::Op(ICONST_2)),
                Node::Insn(Insn::Op(POP)),
                Node::Insn(Insn::Op(POP2)),
                Node::Insn(Insn::Op(POP)),
                Node::Label(loop_head),
                Node::Insn(Insn::Op(ICONST_3)),
                Node::Insn(Insn::Op(IRETURN)),
                Node::Insn(Insn::Jump {
                    op: GOTO,
                    target: loop_head,
                }),
                Node::Insn(Insn::Op(POP)),
                Node::Insn(Insn::Op(POP2)),
                Node::Insn(Insn::Op(IRETURN)),
            ]
        );
    }
}
