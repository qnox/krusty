//! `WrapContinuationForTailCallFunctions` (kotlinc 2.5): a suspend function whose every suspension
//! point is a tail call has no state machine, so no frame of it would show in an async stack trace.
//! Each tail call therefore passes its callee a continuation wrapped by
//! `TailCallAsyncStackTraceEntryKt.wrapContinuation`, which records the function's class, name,
//! file, the call's line and the visible local variables.

use super::super::analysis::is_meaningful;
use super::super::descriptors;
use super::super::insn_list::{EditableMethod, NodeId};
use super::super::opcodes::*;
use super::markers::{int_constant_insn, is_suspend_inline_marker};
use super::state_machine::{line_of, previous_line};
use super::suspension_points::SuspensionPoint;
use super::{CoroutineError, NamedFunction};
use crate::jvm::method_node::{Constant, Insn, Node};

const AASTORE: u8 = 0x53;
const WRAPPER_OWNER: &str = "kotlin/coroutines/jvm/internal/TailCallAsyncStackTraceEntryKt";
const WRAPPER_DESC: &str =
    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I[Ljava/lang/Object;\
Lkotlin/coroutines/Continuation;)Lkotlin/coroutines/Continuation;";

/// One local variable the wrapper records: its name and the instructions loading it boxed.
struct SpilledLocal {
    name: String,
    load: Vec<Node>,
}

/// Wraps the continuation every tail call in `points` passes.
pub(crate) fn wrap_tail_call_continuations(
    method: &mut EditableMethod,
    points: &[SuspensionPoint],
    function: &NamedFunction,
) -> Result<(), CoroutineError> {
    for point in points {
        let (continuation_load, store_back) = match continuation_load(method, point) {
            Some(load) => (load, false),
            None => (
                intrinsic_continuation_load(method, point, function.completion_slot).ok_or(
                    CoroutineError::Unsupported(
                        "a tail call whose continuation argument is not loaded",
                    ),
                )?,
                true,
            ),
        };
        let line = line_of(method, previous_line(method, point.begin)).ok_or(
            CoroutineError::Unsupported("a tail call with no line number to record"),
        )?;
        let position = method.insns.index_of(continuation_load);
        let locals: Vec<SpilledLocal> = method
            .method
            .local_variables
            .iter()
            .filter(|local| {
                local.name != "$completion"
                    && method.label_index(local.start) <= position
                    && position < method.label_index(local.end)
            })
            .map(|local| SpilledLocal {
                name: local.name.clone(),
                load: boxed_load(&local.desc, local.slot),
            })
            .collect();
        let mut nodes = vec![
            string_constant(&function.owner.replace('/', ".")),
            string_constant(&method.method.name),
            string_constant(function.source_file),
            Node::Insn(int_constant_insn(i32::from(line))),
            Node::Insn(int_constant_insn(
                i32::try_from(locals.len() * 2).expect("a method has fewer than 2^31 locals"),
            )),
            Node::Insn(Insn::Type {
                op: ANEWARRAY,
                class: "java/lang/Object".to_string(),
            }),
        ];
        for (index, local) in locals.into_iter().enumerate() {
            let slot_index = i32::try_from(index * 2).expect("a method has fewer than 2^31 locals");
            nodes.push(Node::Insn(Insn::Op(DUP)));
            nodes.push(Node::Insn(int_constant_insn(slot_index)));
            nodes.push(string_constant(&local.name));
            nodes.push(Node::Insn(Insn::Op(AASTORE)));
            nodes.push(Node::Insn(Insn::Op(DUP)));
            nodes.push(Node::Insn(int_constant_insn(slot_index + 1)));
            nodes.extend(local.load);
            nodes.push(Node::Insn(Insn::Op(AASTORE)));
        }
        let wrapper = Node::Insn(Insn::Method {
            op: INVOKESTATIC,
            owner: WRAPPER_OWNER.to_string(),
            name: "wrapContinuation".to_string(),
            desc: WRAPPER_DESC.to_string(),
            interface: false,
        });
        if store_back {
            // The continuation an inlined `suspendCoroutineUninterceptedOrReturn` reads is the
            // wrapped one, kept in the completion's own slot.
            let load = method.insns.node(continuation_load).clone();
            let Node::Insn(Insn::Var { slot, .. }) = load else {
                unreachable!("an intrinsic continuation load is an ALOAD");
            };
            nodes.push(load);
            nodes.push(wrapper);
            nodes.push(Node::Insn(Insn::Var { op: ASTORE, slot }));
            method.insns.insert_before(continuation_load, nodes);
        } else {
            method.insns.insert_before(continuation_load, nodes);
            method
                .insns
                .insert_after(Some(continuation_load), vec![wrapper]);
        }
    }
    Ok(())
}

/// The load of the continuation, the last argument of the suspend call a point wraps: the
/// instruction before the call, past the `mark` calls and `nop`s that may sit between.
fn continuation_load(method: &EditableMethod, point: &SuspensionPoint) -> Option<NodeId> {
    let insns = &method.insns;
    // `end` is the closing `mark(1)` call, preceded by its id push; the suspend call is before both.
    let mut cursor = insns.prev(insns.prev(point.end)?);
    let mut call = None;
    while let Some(id) = cursor {
        if is_meaningful(insns.node(id)) {
            call = Some(id);
            break;
        }
        cursor = insns.prev(id);
    }
    // Arguments the callee takes after the continuation (a `$default` stub's mask and marker) are
    // loaded after it, one instruction each.
    let mut trailing = trailing_arguments(insns.node(call?))?;
    let mut cursor = insns.prev(call?);
    while let Some(id) = cursor {
        let node = insns.node(id);
        if !is_meaningful(node) {
            cursor = insns.prev(id);
        } else if is_suspend_inline_marker(node) {
            // The mark call and the id it pushes.
            cursor = insns.prev(id).and_then(|push| insns.prev(push));
        } else if matches!(node, Node::Insn(Insn::Op(NOP))) {
            cursor = insns.prev(id);
        } else if trailing > 0 {
            trailing -= 1;
            cursor = insns.prev(id);
        } else {
            return matches!(node, Node::Insn(Insn::Var { op: ALOAD, .. })).then_some(id);
        }
    }
    None
}

/// How many arguments the call takes after its `Continuation` parameter.
fn trailing_arguments(call: &Node) -> Option<usize> {
    let Node::Insn(Insn::Method { desc, .. }) = call else {
        return Some(0);
    };
    let arguments = descriptors::argument_types(desc)?;
    // A suspend function type's `invoke` erases the continuation to `Object`: it is the last one.
    Some(
        arguments
            .iter()
            .rposition(|argument| *argument == "Lkotlin/coroutines/Continuation;")
            .map_or(0, |continuation| arguments.len() - continuation - 1),
    )
}

/// The load of the continuation an inlined `suspendCoroutineUninterceptedOrReturn` casts: the first
/// load of the completion after the point opens.
fn intrinsic_continuation_load(
    method: &EditableMethod,
    point: &SuspensionPoint,
    completion_slot: u16,
) -> Option<NodeId> {
    let insns = &method.insns;
    let mut cursor = insns.next(point.begin);
    while let Some(id) = cursor {
        if id == point.end {
            return None;
        }
        if matches!(insns.node(id), Node::Insn(Insn::Var { op: ALOAD, slot }) if *slot == completion_slot)
        {
            return Some(id);
        }
        cursor = insns.next(id);
    }
    None
}

fn string_constant(value: &str) -> Node {
    Node::Insn(Insn::Ldc(Constant::String(value.into())))
}

/// The load of `slot` as a reference: a primitive is boxed through its wrapper's `valueOf`.
fn boxed_load(desc: &str, slot: u16) -> Vec<Node> {
    let (load, wrapper, primitive) = match desc {
        "Z" => (ILOAD, "java/lang/Boolean", "Z"),
        "B" => (ILOAD, "java/lang/Byte", "B"),
        "S" => (ILOAD, "java/lang/Short", "S"),
        "C" => (ILOAD, "java/lang/Character", "C"),
        "I" => (ILOAD, "java/lang/Integer", "I"),
        "J" => (LLOAD, "java/lang/Long", "J"),
        "F" => (FLOAD, "java/lang/Float", "F"),
        "D" => (DLOAD, "java/lang/Double", "D"),
        _ => return vec![Node::Insn(Insn::Var { op: ALOAD, slot })],
    };
    vec![
        Node::Insn(Insn::Var { op: load, slot }),
        Node::Insn(Insn::Method {
            op: INVOKESTATIC,
            owner: wrapper.to_string(),
            name: "valueOf".to_string(),
            desc: format!("({primitive})L{wrapper};"),
            interface: false,
        }),
    ]
}
