//! kotlinc's `insertAsyncStackTraceEntriesForTailCallFunction` (`+WrapContinuationForTailCallFunctions`,
//! from Kotlin 2.5): a named suspend function whose every suspension point is a tail call has no
//! continuation of its own, so it hands each callee its completion wrapped by
//! `TailCallAsyncStackTraceEntryKt.wrapContinuation`. With a debugger attached the wrapper records
//! the function's frame, and the async stack trace has no gap where it would be.

use super::super::analysis::is_meaningful;
use super::super::descriptors;
use super::super::insn_list::{EditableMethod, NodeId};
use super::super::opcodes::*;
use super::change_boxing::wrapper_class;
use super::markers::{int_constant_insn, is_suspend_inline_marker};
use super::state_machine::{line_of, previous_line};
use super::suspension_points::SuspensionPoint;
use super::CoroutineError;
use crate::jvm::method_node::{Constant, Insn, Node};

const WRAP_OWNER: &str = "kotlin/coroutines/jvm/internal/TailCallAsyncStackTraceEntryKt";
const WRAP_NAME: &str = "wrapContinuation";
const WRAP_DESCRIPTOR: &str = "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I\
[Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Lkotlin/coroutines/Continuation;";
const CONTINUATION: &str = "Lkotlin/coroutines/Continuation;";
/// A function value's `invoke` erases its continuation argument to this.
const ERASED_CONTINUATION: &str = "Ljava/lang/Object;";
/// `SUSPEND_FUNCTION_COMPLETION_PARAMETER_NAME`, which the wrapper does not list.
const COMPLETION: &str = "$completion";
/// `JvmAbi.DEFAULT_PARAMS_IMPL_SUFFIX`.
const DEFAULT_SUFFIX: &str = "$default";

/// The frame a wrapped continuation names.
pub(super) struct TailCallFrame<'a> {
    /// The internal name of the class declaring the method.
    pub owner: &'a str,
    pub source_file: &'a str,
    /// `getLastParameterIndex`: the slot holding the function's own completion.
    pub continuation_slot: u16,
}

/// Wraps the continuation each of `points` passes to its callee.
pub(super) fn wrap_tail_call_continuations(
    method: &mut EditableMethod,
    points: &[SuspensionPoint],
    frame: &TailCallFrame,
) -> Result<(), CoroutineError> {
    for point in points {
        if passes_no_continuation(method, point) {
            continue;
        }
        let wrap = wrap_continuation(method, point, frame);
        if let Some(load) = default_call_continuation_load(method, point)? {
            replace_load(method, load, wrap);
            continue;
        }
        // An ordinary call takes the continuation from right before the suspension marker; the
        // inliner may have shifted its slot, so any reference load there is the one.
        let load = previous_meaningful(method, point.begin);
        if let Some(load) = load.filter(|&id| is_reference_load(method.insns.node(id))) {
            replace_load(method, load, wrap);
            continue;
        }
        // No load before the marker: the call reads the continuation slot itself.
        let mut nodes = wrap;
        nodes.push(Node::Insn(Insn::Var {
            op: ASTORE,
            slot: frame.continuation_slot,
        }));
        method.insns.insert_before(point.begin, nodes);
    }
    Ok(())
}

/// A `$default` stub takes its mask and marker after the continuation: the load the call's
/// arguments put before them, counted back from the marker.
fn default_call_continuation_load(
    method: &EditableMethod,
    point: &SuspensionPoint,
) -> Result<Option<NodeId>, CoroutineError> {
    let Some(Node::Insn(Insn::Method { name, desc, .. })) =
        suspension_call_invoke(method, point).map(|id| method.insns.node(id))
    else {
        return Ok(None);
    };
    if !name.ends_with(DEFAULT_SUFFIX) {
        return Ok(None);
    }
    let arguments = descriptors::argument_types(desc).ok_or(CoroutineError::Unsupported(
        "a malformed descriptor of a suspend `$default` call",
    ))?;
    let mut cursor = previous_meaningful(method, point.begin);
    for argument in arguments.iter().rev() {
        if *argument == CONTINUATION {
            break;
        }
        cursor = cursor.and_then(|id| previous_meaningful(method, id));
    }
    match cursor {
        Some(id) if is_reference_load(method.insns.node(id)) => Ok(Some(id)),
        Some(_) => Err(CoroutineError::Unsupported(
            "a suspend `$default` call whose continuation is not a local load",
        )),
        None => Ok(None),
    }
}

/// A call whose last argument cannot be a continuation, such as a big-arity function value's
/// `invoke(Object[])` with the continuation stored in the array, hands its callee nothing to wrap.
/// kotlinc lowers that call to a plain call before it marks suspension points, so its transformer
/// never meets one. An ordinary function value's erased `invoke(…, Object)` still passes the
/// continuation last, as an `Object`.
fn passes_no_continuation(method: &EditableMethod, point: &SuspensionPoint) -> bool {
    let Some(Node::Insn(Insn::Method { desc, .. })) =
        suspension_call_invoke(method, point).map(|id| method.insns.node(id))
    else {
        return false;
    };
    descriptors::argument_types(desc).is_some_and(|arguments| {
        arguments
            .last()
            .is_none_or(|last| *last != CONTINUATION && *last != ERASED_CONTINUATION)
    })
}

/// `SuspensionPoint.suspensionCallInvoke`: the call after the opening marker, past the optional
/// marker a `Unit` or generic suspend call carries.
fn suspension_call_invoke(method: &EditableMethod, point: &SuspensionPoint) -> Option<NodeId> {
    let insns = &method.insns;
    let call_or_marker_code = insns.next(insns.next(point.begin)?)?;
    match insns.next(call_or_marker_code) {
        Some(marker) if is_suspend_inline_marker(insns.node(marker)) => insns.next(marker),
        _ => Some(call_or_marker_code),
    }
}

fn replace_load(method: &mut EditableMethod, load: NodeId, wrap: Vec<Node>) {
    let anchor = method.insns.prev(load);
    method.insns.remove(load);
    method.insns.insert_after(anchor, wrap);
}

fn previous_meaningful(method: &EditableMethod, id: NodeId) -> Option<NodeId> {
    let mut cursor = method.insns.prev(id);
    while let Some(current) = cursor {
        if is_meaningful(method.insns.node(current)) {
            return Some(current);
        }
        cursor = method.insns.prev(current);
    }
    None
}

fn is_reference_load(node: &Node) -> bool {
    matches!(node, Node::Insn(Insn::Var { op: ALOAD, .. }))
}

fn op(op: u8) -> Node {
    Node::Insn(Insn::Op(op))
}

fn int(value: i32) -> Node {
    Node::Insn(int_constant_insn(value))
}

fn string(value: &str) -> Node {
    Node::Insn(Insn::Ldc(Constant::String(value.into())))
}

fn invoke_static(owner: &str, name: &str, desc: &str) -> Node {
    Node::Insn(Insn::Method {
        op: INVOKESTATIC,
        owner: owner.to_string().into(),
        name: name.to_string().into(),
        desc: desc.to_string().into(),
        interface: false,
    })
}

/// `callWrapContinuation`, which leaves the wrapped continuation on the stack: the frame, its
/// line, and the locals live across the point as alternating names and boxed values.
fn wrap_continuation(
    method: &EditableMethod,
    point: &SuspensionPoint,
    frame: &TailCallFrame,
) -> Vec<Node> {
    let line = line_of(method, previous_line(method, point.begin)).unwrap_or(0);
    let begin = isize::try_from(method.insns.index_of(point.begin)).expect("a position fits isize");
    let visible = method.method.local_variables.iter().filter(|local| {
        local.name != COMPLETION
            && method.label_order(local.start) < begin
            && begin < method.label_order(local.end)
    });
    let visible: Vec<_> = visible.collect();
    let mut nodes = vec![
        string(&frame.owner.replace('/', ".")),
        string(&method.method.name),
        string(frame.source_file),
        int(i32::from(line)),
        int(i32::try_from(visible.len() * 2).expect("a local count fits i32")),
        Node::Insn(Insn::Type {
            op: ANEWARRAY,
            class: "java/lang/Object".to_string().into(),
        }),
    ];
    for (index, local) in visible.into_iter().enumerate() {
        let index = i32::try_from(index).expect("a local index fits i32");
        nodes.extend([op(DUP), int(2 * index), string(&local.name), op(AASTORE)]);
        nodes.extend([
            op(DUP),
            int(2 * index + 1),
            Node::Insn(Insn::Var {
                op: descriptors::typed_opcode(&local.desc, ILOAD),
                slot: local.slot,
            }),
        ]);
        if let Some(wrapper) = wrapper_class(&local.desc) {
            let desc = format!("({})L{wrapper};", local.desc);
            nodes.push(invoke_static(wrapper, "valueOf", &desc));
        }
        nodes.push(op(AASTORE));
    }
    nodes.push(Node::Insn(Insn::Var {
        op: ALOAD,
        slot: frame.continuation_slot,
    }));
    nodes.push(invoke_static(WRAP_OWNER, WRAP_NAME, WRAP_DESCRIPTOR));
    nodes
}
