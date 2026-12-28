//! Reified marker specialization over the symbolic method tree.

use crate::jvm::method_node::{Constant, Insn, LabelId, MethodNode, Node};
use crate::jvm::reified_arguments::{
    EnumEntriesRead, EnumEntriesReads, ReifiedArgument, ReifiedArguments,
};
use crate::jvm::type_of::{TypeOfInsn, TYPE_OF_MARKER};

use super::reified_type_checks::{self, ReifiedTarget};
use super::InlineError;
use crate::ir::TypeCheckRole;

const INVOKESTATIC: u8 = 0xb8;
const INTRINSICS: &str = "kotlin/jvm/internal/Intrinsics";
const MARKER_DESCRIPTOR: &str = "(ILjava/lang/String;)V";
/// `ReifiedTypeInliner` mode for `catch (e: T)`. The marker is the handler's first instructions;
/// the exception table still names the parameter's erasure until a concrete argument replaces it.
const CATCH_MARKER: i32 = 7;
/// `ReifiedTypeInliner` mode for `enumValueOf<T>`, `enumValues<T>` and `enumEntries<T>`: the marker
/// precedes an erased placeholder that a concrete argument rewrites into the enum's own member
/// (`processSpecialEnumFunction`).
const ENUM_MARKER: i32 = 5;
const ACONST_NULL: u8 = 0x01;
const ICONST_0: u8 = 0x03;
const ALOAD: u8 = 0x19;
const ANEWARRAY: u8 = 0xbd;
const CHECKCAST: u8 = 0xc0;
const GETSTATIC: u8 = 0xb2;
const ENUM_ENTRIES: &str = "kotlin/enums/EnumEntries";
const ENUM: &str = "java/lang/Enum";
const ERASED_VALUE_OF: &str = "(Ljava/lang/Class;Ljava/lang/String;)Ljava/lang/Enum;";

enum Repoint {
    Class {
        instruction: usize,
        mode: i32,
        class: String,
        nullable: bool,
        intrinsic: Option<TypeCheckRole>,
        rendered: String,
    },
    Forwarded {
        name_instruction: usize,
        name: String,
    },
    TypeOf {
        placeholder: usize,
        argument: String,
    },
    /// A plugin-defined operation: the placeholder becomes the plugin's `nodes` and the `removed`
    /// instructions after it (the magic call and the stub the plugin consumes) go.
    Plugin {
        placeholder: usize,
        removed: Vec<usize>,
        nodes: Vec<Node>,
    },
    /// A concrete `catch (e: T)`: rewrite every agreeing typed entry of this handler to `class`.
    Catch { class: String },
    /// A concrete enum operation: `placeholder` is replaced by `with`, and `consumed` (the rest of
    /// the erased form) is removed.
    Enum {
        placeholder: usize,
        with: Vec<Node>,
        consumed: usize,
    },
}

/// The erased form a mode-5 marker at `call` precedes, as kotlinc's reified enum templates write
/// it: `aconst_null; aload; invokestatic Enum.valueOf`, `iconst_0; anewarray`, or
/// `aconst_null; checkcast EnumEntries`.
enum EnumOperation {
    ValueOf { placeholder: usize, call: usize },
    Values { placeholder: usize, array: usize },
    Entries { placeholder: usize, cast: usize },
}

fn enum_operation(node: &MethodNode, call: usize) -> Option<EnumOperation> {
    let at = |offset: usize| node.nodes.get(call + offset);
    match (at(1)?, at(2)?) {
        (Node::Insn(Insn::Op(ACONST_NULL)), Node::Insn(Insn::Var { op: ALOAD, .. })) => {
            is_erased_value_of(at(3)?).then_some(EnumOperation::ValueOf {
                placeholder: call + 1,
                call: call + 3,
            })
        }
        (
            Node::Insn(Insn::Op(ICONST_0)),
            Node::Insn(Insn::Type {
                op: ANEWARRAY,
                class,
            }),
        ) if class == ENUM => Some(EnumOperation::Values {
            placeholder: call + 1,
            array: call + 2,
        }),
        (
            Node::Insn(Insn::Op(ACONST_NULL)),
            Node::Insn(Insn::Type {
                op: CHECKCAST,
                class,
            }),
        ) if class == ENUM_ENTRIES => Some(EnumOperation::Entries {
            placeholder: call + 1,
            cast: call + 2,
        }),
        _ => None,
    }
}

/// The erased call a reified `enumValueOf` template ends with: exactly the static, non-interface
/// `java/lang/Enum.valueOf(Class, String)`.
fn is_erased_value_of(node: &Node) -> bool {
    matches!(
        node,
        Node::Insn(Insn::Method {
            op: INVOKESTATIC,
            owner,
            name,
            desc,
            interface: false,
        }) if owner == ENUM && name == "valueOf" && desc == ERASED_VALUE_OF
    )
}

/// The concrete form of `operation` for enum `class` (semantic identity `classifier`): its own
/// static `valueOf(String)` and `values()`, and its entries as the call site reads them, by the
/// declaration `classifier` names. kotlinc writes the entries operation as
/// `aconst_null; checkcast EnumEntries`, so the accessor call or mapping read replaces the
/// `aconst_null` and the `checkcast` goes.
fn enum_repoint(
    operation: EnumOperation,
    class: &str,
    classifier: Option<crate::types::TypeName>,
    enum_entries: &mut dyn EnumEntriesReads,
) -> Result<Repoint, InlineError> {
    let invoke =
        |name: &str, desc: String| vec![Node::Insn(method(INVOKESTATIC, class, name, &desc))];
    Ok(match operation {
        EnumOperation::ValueOf { placeholder, call } => Repoint::Enum {
            placeholder: call,
            with: invoke("valueOf", format!("(Ljava/lang/String;)L{class};")),
            consumed: placeholder,
        },
        EnumOperation::Values { placeholder, array } => Repoint::Enum {
            placeholder,
            with: invoke("values", format!("()[L{class};")),
            consumed: array,
        },
        EnumOperation::Entries { placeholder, cast } => Repoint::Enum {
            placeholder,
            with: match classifier
                .and_then(|classifier| enum_entries.entries(classifier, class))
                .ok_or_else(|| InlineError::UnknownEnumEntries(class.to_owned()))?
            {
                EnumEntriesRead::Accessor {
                    owner,
                    name,
                    descriptor,
                } => vec![Node::Insn(method(INVOKESTATIC, &owner, &name, &descriptor))],
                EnumEntriesRead::Mapping { class, field } => vec![Node::Insn(Insn::Field {
                    op: GETSTATIC,
                    owner: class.into(),
                    name: field.into(),
                    desc: format!("L{ENUM_ENTRIES};").into(),
                })],
            },
            consumed: cast,
        },
    })
}

struct Marker {
    operation: usize,
    name: usize,
    call: usize,
    repoint: Repoint,
}

/// Whether `node` calls `Intrinsics.reifiedOperationMarker`: its reified type parameters must be
/// specialized for the call site, which only this inliner does.
pub fn has_reified_markers(node: &MethodNode) -> bool {
    node.nodes.iter().any(|entry| {
        matches!(
            entry,
            Node::Insn(Insn::Method { owner, name, .. })
                if owner == INTRINSICS && name == "reifiedOperationMarker"
        )
    })
}

/// Specialize every exact `reifiedOperationMarker` before ordinary inliner transforms inspect the
/// stack. Planning is all-or-nothing: malformed or unbound markers leave `node` untouched.
pub(super) fn specialize(
    node: &mut MethodNode,
    arguments: &ReifiedArguments,
    enum_entries: &mut dyn EnumEntriesReads,
) -> Result<(), InlineError> {
    let markers = plan(node, arguments, enum_entries)?;

    // Replacements that change the node count are applied last to first, so every recorded index
    // still names its node when its turn comes. Recursive `typeOf` temporaries start above the
    // locals the body already owns and stay distinct across every marker in this method.
    let mut replacements: Vec<(usize, Vec<Node>)> = Vec::new();
    let mut next_local = node.max_locals;
    for marker in &markers {
        match &marker.repoint {
            Repoint::Class {
                instruction,
                mode,
                class,
                nullable,
                intrinsic,
                rendered,
            } => {
                let stub = node.nodes[*instruction].clone();
                set_type_operand(&mut node.nodes[*instruction], class)?;
                erase_marker(node, marker);
                let target = ReifiedTarget {
                    class,
                    nullable: *nullable,
                    intrinsic: *intrinsic,
                    rendered,
                    reference: arguments.reference,
                };
                if let Some(nodes) = reified_type_checks::expand(node, *mode, &stub, &target) {
                    replacements.push((*instruction, nodes));
                }
            }
            Repoint::Forwarded {
                name_instruction,
                name,
            } => {
                node.nodes[*name_instruction] =
                    Node::Insn(Insn::Ldc(Constant::String(name.clone().into())));
            }
            Repoint::Catch { class } => {
                retarget_catch(node, marker.operation, class)?;
                erase_marker(node, marker);
            }
            Repoint::Enum {
                placeholder,
                with,
                consumed,
            } => {
                erase_marker(node, marker);
                replacements.push((*placeholder, with.clone()));
                replacements.push((*consumed, Vec::new()));
            }
            Repoint::Plugin {
                placeholder,
                removed,
                nodes,
            } => {
                erase_marker(node, marker);
                replacements.push((*placeholder, nodes.clone()));
                replacements.extend(removed.iter().map(|&at| (at, Vec::new())));
            }
            Repoint::TypeOf {
                placeholder,
                argument,
            } => {
                erase_marker(node, marker);
                let realization = arguments
                    .type_of
                    .get(argument)
                    .ok_or_else(|| InlineError::MissingReifiedArgument(argument.clone()))?;
                let (nodes, after) = type_of_realization(realization, next_local);
                next_local = after;
                replacements.push((*placeholder, nodes));
            }
        }
    }
    node.max_locals = node.max_locals.max(next_local);
    replacements.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, nodes) in replacements {
        node.nodes.splice(at..=at, nodes);
    }
    Ok(())
}

/// Every marker of `node` and what `arguments` make of it.
fn plan(
    node: &MethodNode,
    arguments: &ReifiedArguments,
    enum_entries: &mut dyn EnumEntriesReads,
) -> Result<Vec<Marker>, InlineError> {
    let mut markers = Vec::new();

    for (call, entry) in node.nodes.iter().enumerate() {
        let Node::Insn(Insn::Method {
            op,
            owner,
            name,
            desc,
            interface,
        }) = entry
        else {
            continue;
        };
        if owner != INTRINSICS || name != "reifiedOperationMarker" {
            continue;
        }
        if *op != INVOKESTATIC || desc != MARKER_DESCRIPTOR || *interface {
            return Err(InlineError::MalformedReifiedMarker);
        }
        let operation = call
            .checked_sub(2)
            .ok_or(InlineError::MalformedReifiedMarker)?;
        let name_instruction = call - 1;
        let mode =
            pushed_int(node.nodes.get(operation)).ok_or(InlineError::MalformedReifiedMarker)?;
        let argument = loaded_string(node.nodes.get(name_instruction))
            .ok_or(InlineError::MalformedReifiedMarker)?;
        let repoint = if let Some(plugin) = plugin_repoint(node, call, mode, argument, arguments)? {
            plugin
        } else if mode == TYPE_OF_MARKER {
            let placeholder = call + 1;
            if !matches!(
                node.nodes.get(placeholder),
                Some(Node::Insn(Insn::Op(0x01)))
            ) {
                return Err(InlineError::MalformedReifiedMarker);
            }
            if !arguments.type_of.contains_key(argument) {
                return Err(InlineError::MissingReifiedArgument(argument.to_owned()));
            }
            Repoint::TypeOf {
                placeholder,
                argument: argument.to_owned(),
            }
        } else if mode == CATCH_MARKER {
            catch_repoint(node, operation, name_instruction, argument, arguments)?
        } else if mode == ENUM_MARKER {
            let erased = enum_operation(node, call).ok_or(InlineError::MalformedReifiedMarker)?;
            match arguments.classes.get(argument) {
                Some(ReifiedArgument::Class {
                    internal,
                    classifier,
                    ..
                }) => enum_repoint(erased, internal, *classifier, enum_entries)?,
                Some(ReifiedArgument::Forwarded { name, nullable }) => Repoint::Forwarded {
                    name_instruction,
                    name: forwarded_marker_name(name, *nullable, argument),
                },
                None => return Err(InlineError::MissingReifiedArgument(argument.to_owned())),
            }
        } else {
            let target = (call + 1..node.nodes.len())
                .find(|&at| is_type_bearing(node.nodes.get(at)))
                .ok_or(InlineError::MalformedReifiedMarker)?;
            let (depth, parameter) = reification_argument(argument);
            match arguments.classes.get(parameter) {
                // An array of the parameter (`[T`) is the array class of the call-site class, as
                // kotlinc's `ReificationArgument.arrayDepth` makes it; no `is`/`as` intrinsic of
                // the element class applies to it.
                Some(ReifiedArgument::Class {
                    internal,
                    nullable,
                    intrinsic,
                    rendered,
                    ..
                }) => Repoint::Class {
                    instruction: target,
                    mode,
                    class: array_class(internal, depth),
                    nullable: *nullable || argument.ends_with('?'),
                    intrinsic: if depth == 0 { *intrinsic } else { None },
                    rendered: rendered.clone(),
                },
                Some(ReifiedArgument::Forwarded { name, nullable }) => Repoint::Forwarded {
                    name_instruction,
                    name: format!(
                        "{}{}",
                        "[".repeat(depth),
                        forwarded_marker_name(name, *nullable, argument)
                    ),
                },
                None => return Err(InlineError::MissingReifiedArgument(argument.to_owned())),
            }
        };
        markers.push(Marker {
            operation,
            name: name_instruction,
            call,
            repoint,
        });
    }
    Ok(markers)
}

/// One plugin-defined operation a body performs: the marker string it loads and the reified
/// parameter (`T`, or `T?`) it applies to, so a call site builds code only for operations the
/// body actually contains.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginMarkerUse {
    pub marker: String,
    pub parameter: String,
}

/// Every plugin-defined operation of `node`.
pub fn plugin_marker_uses(node: &MethodNode) -> Vec<PluginMarkerUse> {
    let mut uses = Vec::new();
    for (call, entry) in node.nodes.iter().enumerate() {
        let Node::Insn(Insn::Method { owner, name, .. }) = entry else {
            continue;
        };
        if owner != INTRINSICS || name != "reifiedOperationMarker" || call < 2 {
            continue;
        }
        let (
            Some(TYPE_OF_MARKER),
            Some(parameter),
            Some(Node::Insn(Insn::Op(0x01))),
            Some(marker),
            Some(Node::Insn(Insn::Method { owner, name, .. })),
        ) = (
            pushed_int(node.nodes.get(call - 2)),
            loaded_string(node.nodes.get(call - 1)),
            node.nodes.get(call + 1),
            loaded_string(node.nodes.get(call + 2)),
            node.nodes.get(call + 3),
        )
        else {
            continue;
        };
        if owner == MAGIC_API_INTRINSICS && name == MAGIC_API_CALL {
            uses.push(PluginMarkerUse {
                marker: marker.to_owned(),
                parameter: parameter.to_owned(),
            });
        }
    }
    uses
}

const MAGIC_API_INTRINSICS: &str = "kotlin/jvm/internal/MagicApiIntrinsics";
const MAGIC_API_CALL: &str = "voidMagicApiCall";
const MAGIC_API_DESCRIPTOR: &str = "(Ljava/lang/Object;)V";

/// The rewrite a plugin supplied for the operation marker at `call`, kotlinc's
/// `ReifiedTypeInliner.processPlugin`: the marker is followed by the `aconst_null` placeholder, the
/// plugin's marker string and a call to `MagicApiIntrinsics.voidMagicApiCall`. A marker string no
/// plugin answers for stays an ordinary `typeOf` marker.
fn plugin_repoint(
    node: &MethodNode,
    call: usize,
    mode: i32,
    argument: &str,
    arguments: &ReifiedArguments,
) -> Result<Option<Repoint>, InlineError> {
    if mode != TYPE_OF_MARKER || arguments.plugin_markers.is_empty() {
        return Ok(None);
    }
    let (
        Some(Node::Insn(Insn::Op(0x01))),
        Some(key),
        Some(Node::Insn(Insn::Method {
            op,
            owner,
            name,
            desc,
            interface,
        })),
    ) = (
        node.nodes.get(call + 1),
        loaded_string(node.nodes.get(call + 2)),
        node.nodes.get(call + 3),
    )
    else {
        return Ok(None);
    };
    if *op != INVOKESTATIC
        || owner != MAGIC_API_INTRINSICS
        || name != MAGIC_API_CALL
        || desc != MAGIC_API_DESCRIPTOR
        || *interface
    {
        return Ok(None);
    }
    let Some(by_parameter) = arguments.plugin_markers.get(key) else {
        return Ok(None);
    };
    // The plugin planned nothing for this argument (a type it cannot build a serializer for, or a
    // parameter the host forwards): the body keeps its library `typeOf` form.
    let Some(rewrite) = by_parameter.get(argument) else {
        return Ok(None);
    };
    let removed = (call + 2..=call + 3 + rewrite.consumed).collect::<Vec<_>>();
    if call + 3 + rewrite.consumed >= node.nodes.len() {
        return Err(InlineError::MalformedReifiedMarker);
    }
    let slot = if rewrite.reads_loaded_operand {
        match node.nodes.get(call + 4) {
            Some(Node::Insn(Insn::Var { op: ALOAD, slot })) => Some(*slot),
            _ => return Err(InlineError::MalformedReifiedMarker),
        }
    } else {
        None
    };
    let nodes = rewrite
        .nodes
        .iter()
        .map(|entry| match (entry, slot) {
            (
                Node::Insn(Insn::Var {
                    op,
                    slot: crate::jvm::reified_arguments::PLUGIN_OPERAND_SLOT,
                }),
                Some(slot),
            ) => Node::Insn(Insn::Var { op: *op, slot }),
            _ => entry.clone(),
        })
        .collect();
    Ok(Some(Repoint::Plugin {
        placeholder: call + 1,
        removed,
        nodes,
    }))
}

fn erase_marker(node: &mut MethodNode, marker: &Marker) {
    for at in [marker.operation, marker.name, marker.call] {
        node.nodes[at] = Node::Insn(Insn::Op(0x00));
    }
}

/// A mode-7 marker names one handler. The nearest preceding label is that handler when it owns
/// typed exception entries. kotlinc also emits a separate line-number label between the handler
/// and the marker (`handler`, `line`, `LineNumber`, marker); that label is not a handler, and the
/// label before it is. Every typed entry of the handler is the catch when they name the same class.
fn catch_repoint(
    node: &MethodNode,
    operation: usize,
    name_instruction: usize,
    argument: &str,
    arguments: &ReifiedArguments,
) -> Result<Repoint, InlineError> {
    let handler =
        handler_label_before(node, operation).ok_or(InlineError::MalformedReifiedMarker)?;
    agreeing_typed_catches(node, handler)?;
    match arguments.classes.get(argument.trim_end_matches('?')) {
        Some(ReifiedArgument::Class { internal, .. }) => Ok(Repoint::Catch {
            class: internal.clone(),
        }),
        Some(ReifiedArgument::Forwarded { name, nullable }) => Ok(Repoint::Forwarded {
            name_instruction,
            name: forwarded_marker_name(name, *nullable, argument),
        }),
        None => Err(InlineError::MissingReifiedArgument(argument.to_owned())),
    }
}

fn typed_handler_entries(node: &MethodNode, handler: LabelId) -> Vec<usize> {
    node.try_catch_blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.handler == handler && block.catch_type.is_some())
        .map(|(index, _)| index)
        .collect()
}

/// Typed entries of `handler`, when every one of them names the same class. A catch-all on the
/// same label is not one of them. Zero entries, or two entries whose classes differ, are not a
/// catch this marker can name.
fn agreeing_typed_catches(node: &MethodNode, handler: LabelId) -> Result<Vec<usize>, InlineError> {
    let entries = typed_handler_entries(node, handler);
    let Some(&first) = entries.first() else {
        return Err(InlineError::MalformedReifiedMarker);
    };
    let expected = node.try_catch_blocks[first].catch_type.clone();
    if entries
        .iter()
        .any(|&index| node.try_catch_blocks[index].catch_type != expected)
    {
        return Err(InlineError::MalformedReifiedMarker);
    }
    Ok(entries)
}

fn retarget_catch(node: &mut MethodNode, operation: usize, class: &str) -> Result<(), InlineError> {
    let handler =
        handler_label_before(node, operation).ok_or(InlineError::MalformedReifiedMarker)?;
    for index in agreeing_typed_catches(node, handler)? {
        node.try_catch_blocks[index].catch_type = Some(class.to_owned().into());
    }
    Ok(())
}

/// The handler label kotlinc's `ReifiedTypeInliner.processCatch` selects.
///
/// The nearest preceding label is the handler when it owns a typed exception entry. A line-number
/// label followed only by matching line metadata is not: the label before that one is. Executable
/// instructions and line metadata naming another label fail closed instead of broadening the search.
fn handler_label_before(node: &MethodNode, at: usize) -> Option<LabelId> {
    let nearest = preceding_debug_label(node, at)?;
    if !typed_handler_entries(node, nearest.label).is_empty() {
        return Some(nearest.label);
    }
    if !nearest.has_line {
        return None;
    }
    let preceding = preceding_debug_label(node, nearest.index)?;
    (!typed_handler_entries(node, preceding.label).is_empty()).then_some(preceding.label)
}

struct PrecedingLabel {
    index: usize,
    label: LabelId,
    has_line: bool,
}

/// The label immediately preceding `before`, separated only by line metadata that names that same
/// label. This recognizes debug layout without skipping an executable instruction.
fn preceding_debug_label(node: &MethodNode, before: usize) -> Option<PrecedingLabel> {
    let mut index = before;
    let mut line_starts = Vec::new();
    while index > 0 {
        index -= 1;
        match &node.nodes[index] {
            Node::Line { start, .. } => line_starts.push(*start),
            Node::Label(label) => {
                if line_starts.iter().any(|start| start != label) {
                    return None;
                }
                return Some(PrecedingLabel {
                    index,
                    label: *label,
                    has_line: !line_starts.is_empty(),
                });
            }
            Node::Insn(_) => return None,
        }
    }
    None
}

/// A marker argument's array depth and the reified parameter it names: kotlinc writes
/// `ReificationArgument.asString` as a `[` per array level, the parameter's name, and `?` when
/// the operand is marked nullable.
fn reification_argument(argument: &str) -> (usize, &str) {
    let parameter = argument.trim_start_matches('[');
    (
        argument.len() - parameter.len(),
        parameter.trim_end_matches('?'),
    )
}

/// The internal name of the `depth`-dimensional array of class `internal` (itself when `depth`
/// is zero).
fn array_class(internal: &str, depth: usize) -> String {
    if depth == 0 {
        return internal.to_owned();
    }
    let element = if internal.starts_with('[') {
        internal.to_owned()
    } else {
        format!("L{internal};")
    };
    format!("{}{element}", "[".repeat(depth))
}

fn forwarded_marker_name(name: &str, nullable: bool, argument: &str) -> String {
    let suffix = if nullable || argument.ends_with('?') {
        "?"
    } else {
        ""
    };
    format!("{name}{suffix}")
}

fn pushed_int(node: Option<&Node>) -> Option<i32> {
    match node? {
        Node::Insn(Insn::Op(op @ 0x02..=0x08)) => Some(i32::from(*op) - 0x03),
        Node::Insn(Insn::Int {
            op: 0x10 | 0x11,
            operand,
        }) => Some(*operand),
        _ => None,
    }
}

fn loaded_string(node: Option<&Node>) -> Option<&str> {
    match node? {
        Node::Insn(Insn::Ldc(Constant::String(value))) => value.as_str(),
        _ => None,
    }
}

fn is_type_bearing(node: Option<&Node>) -> bool {
    matches!(
        node,
        Some(Node::Insn(
            Insn::Type {
                op: 0xbd | 0xc0 | 0xc1,
                ..
            } | Insn::MultiANewArray { .. }
                | Insn::Ldc(Constant::Class(_))
        ))
    )
}

fn set_type_operand(node: &mut Node, class: &str) -> Result<(), InlineError> {
    match node {
        Node::Insn(Insn::Type { class: target, .. })
        | Node::Insn(Insn::MultiANewArray { desc: target, .. })
        | Node::Insn(Insn::Ldc(Constant::Class(target))) => {
            *target = class.to_owned().into();
            Ok(())
        }
        _ => Err(InlineError::MalformedReifiedMarker),
    }
}

/// The nodes of one `typeOf` realization. Temporaries occupy `local_base` upward; the returned
/// slot is the first one this realization did not use.
fn type_of_realization(realization: &[TypeOfInsn], local_base: u16) -> (Vec<Node>, u16) {
    let mut slots = crate::fx_hash::HashMap::<u32, u16>::default();
    let mut next = local_base;
    let mut nodes = Vec::new();
    for instruction in realization {
        match instruction {
            TypeOfInsn::StoreTemp(id) => {
                let slot = *slots.entry(*id).or_insert_with(|| {
                    let slot = next;
                    next += 1;
                    slot
                });
                nodes.push(Node::Insn(Insn::Var { op: 0x3a, slot }));
            }
            TypeOfInsn::LoadTemp(id) => {
                let slot = slots[id];
                nodes.push(Node::Insn(Insn::Var { op: 0x19, slot }));
            }
            other => nodes.extend(type_of_nodes(other)),
        }
    }
    (nodes, next)
}

fn type_of_nodes(instruction: &TypeOfInsn) -> Vec<Node> {
    let instruction = match instruction {
        TypeOfInsn::LdcClass(class) => Insn::Ldc(Constant::Class(class.clone().into())),
        TypeOfInsn::PrimitiveClass(wrapper) => Insn::Field {
            op: 0xb2,
            owner: (*wrapper).to_owned().into(),
            name: "TYPE".to_owned().into(),
            desc: "Ljava/lang/Class;".to_owned().into(),
        },
        TypeOfInsn::LdcString(value) => Insn::Ldc(Constant::String(value.clone().into())),
        TypeOfInsn::PushInt(value) => push_int(*value),
        TypeOfInsn::AconstNull => Insn::Op(0x01),
        TypeOfInsn::Dup => Insn::Op(0x59),
        TypeOfInsn::New(class) => Insn::Type {
            op: 0xbb,
            class: (*class).to_owned().into(),
        },
        TypeOfInsn::ANewArray(class) => Insn::Type {
            op: 0xbd,
            class: (*class).to_owned().into(),
        },
        TypeOfInsn::AAStore => Insn::Op(0x53),
        TypeOfInsn::GetStatic {
            owner,
            name,
            descriptor,
        } => Insn::Field {
            op: 0xb2,
            owner: (*owner).to_owned().into(),
            name: (*name).to_owned().into(),
            desc: (*descriptor).to_owned().into(),
        },
        TypeOfInsn::InvokeStatic {
            owner,
            name,
            descriptor,
        } => method(0xb8, owner, name, descriptor),
        TypeOfInsn::InvokeSpecial {
            owner,
            name,
            descriptor,
        } => method(0xb7, owner, name, descriptor),
        TypeOfInsn::StoreTemp(_) | TypeOfInsn::LoadTemp(_) => {
            unreachable!("a recursive typeOf temporary is encoded with its local slot")
        }
        TypeOfInsn::ReifiedMarker(argument) => {
            return vec![
                Node::Insn(push_int(TYPE_OF_MARKER)),
                Node::Insn(Insn::Ldc(Constant::String(argument.clone().into()))),
                Node::Insn(method(
                    INVOKESTATIC,
                    INTRINSICS,
                    "reifiedOperationMarker",
                    MARKER_DESCRIPTOR,
                )),
            ];
        }
    };
    vec![Node::Insn(instruction)]
}

fn push_int(value: i32) -> Insn {
    match value {
        -1..=5 => Insn::Op((0x03 + value) as u8),
        -128..=127 => Insn::Int {
            op: 0x10,
            operand: value,
        },
        _ => Insn::Int {
            op: 0x11,
            operand: value,
        },
    }
}

fn method(op: u8, owner: &str, name: &str, desc: &str) -> Insn {
    Insn::Method {
        op,
        owner: owner.to_owned().into(),
        name: name.to_owned().into(),
        desc: desc.to_owned().into(),
        interface: false,
    }
}

#[cfg(test)]
mod tests {
    use crate::fx_hash::HashMap;
    use crate::jvm::reified_arguments::{NoEnumEntriesReads, PluginMarkerRewrite};

    use super::*;
    use crate::jvm::method_node::TryCatchBlock;

    fn marker(argument: &str, mode: i32) -> Vec<Node> {
        vec![
            Node::Insn(push_int(mode)),
            Node::Insn(Insn::Ldc(Constant::String(argument.into()))),
            Node::Insn(method(
                INVOKESTATIC,
                INTRINSICS,
                "reifiedOperationMarker",
                MARKER_DESCRIPTOR,
            )),
        ]
    }

    #[test]
    fn concrete_argument_erases_marker_and_repoints_symbolic_type() {
        let mut node = MethodNode::new(0x0008, "isT", "(Ljava/lang/Object;)Z");
        node.nodes = marker("T", 3);
        node.nodes.push(Node::Insn(Insn::Type {
            op: 0xc1,
            class: "java/lang/Object".into(),
        }));
        let arguments = ReifiedArguments {
            classes: HashMap::from_iter([(
                "T".to_owned(),
                ReifiedArgument::Class {
                    internal: "java/lang/String".to_owned(),
                    classifier: None,
                    nullable: false,
                    intrinsic: None,
                    rendered: String::new(),
                },
            )]),
            ..Default::default()
        };

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("specializes");

        assert!(node.nodes[..3]
            .iter()
            .all(|node| matches!(node, Node::Insn(Insn::Op(0x00)))));
        assert!(matches!(
            &node.nodes[3],
            Node::Insn(Insn::Type { op: 0xc1, class }) if class == "java/lang/String"
        ));
    }

    #[test]
    fn a_nullable_instance_check_accepts_null_before_the_instanceof() {
        for (marker_name, nullable) in [("T?", false), ("T", true)] {
            let mut node = MethodNode::new(0x0008, "isT", "(Ljava/lang/Object;)Z");
            node.nodes = marker(marker_name, 3);
            node.nodes.push(Node::Insn(Insn::Type {
                op: 0xc1,
                class: "java/lang/Object".into(),
            }));
            let arguments = ReifiedArguments {
                reference: crate::kotlin_version::ReferenceProfile::of_release(
                    crate::kotlin_version::KotlinVersion::V2_4_21,
                ),
                classes: HashMap::from_iter([(
                    "T".to_owned(),
                    ReifiedArgument::Class {
                        internal: "java/lang/String".to_owned(),
                        classifier: None,
                        nullable,
                        intrinsic: None,
                        rendered: String::new(),
                    },
                )]),
                ..Default::default()
            };

            specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("specializes");

            // The first two labels a fresh method mints are the ones the check introduced.
            let mut fresh = MethodNode::new(0x0008, "isT", "(Ljava/lang/Object;)Z");
            let null = fresh.new_label();
            let end = fresh.new_label();
            let nop = Node::Insn(Insn::Op(0x00));
            assert_eq!(
                node.nodes,
                vec![
                    nop.clone(),
                    nop.clone(),
                    nop,
                    Node::Insn(Insn::Op(0x59)),
                    Node::Insn(Insn::Jump {
                        op: 0xc6,
                        target: null,
                    }),
                    Node::Insn(Insn::Type {
                        op: 0xc1,
                        class: "java/lang/String".into(),
                    }),
                    Node::Insn(Insn::Jump {
                        op: 0xa7,
                        target: end,
                    }),
                    Node::Label(null),
                    Node::Insn(Insn::Op(0x57)),
                    Node::Insn(Insn::Op(0x04)),
                    Node::Label(end),
                ],
                "{marker_name} with a nullable={nullable} argument"
            );
        }
    }

    #[test]
    fn a_suspend_function_argument_tests_the_marker_and_the_jvm_arity() {
        let mut node = MethodNode::new(0x0008, "isT", "(Ljava/lang/Object;)Z");
        node.nodes = marker("T", 3);
        node.nodes.push(Node::Insn(Insn::Type {
            op: 0xc1,
            class: "kotlin/jvm/functions/Function1".into(),
        }));
        let arguments = ReifiedArguments {
            classes: HashMap::from_iter([(
                "T".to_owned(),
                ReifiedArgument::Class {
                    internal: "kotlin/jvm/functions/Function1".to_owned(),
                    classifier: None,
                    nullable: false,
                    intrinsic: Some(crate::ir::TypeCheckRole::SuspendFunctionOfArity(0)),
                    rendered: String::new(),
                },
            )]),
            ..Default::default()
        };

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("specializes");

        let mut fresh = MethodNode::new(0x0008, "isT", "(Ljava/lang/Object;)Z");
        let fail = fresh.new_label();
        let end = fresh.new_label();
        let nop = Node::Insn(Insn::Op(0x00));
        assert_eq!(
            node.nodes,
            vec![
                nop.clone(),
                nop.clone(),
                nop,
                Node::Insn(Insn::Op(0x59)),
                Node::Insn(Insn::Type {
                    op: 0xc1,
                    class: "kotlin/coroutines/jvm/internal/SuspendFunction".into(),
                }),
                Node::Insn(Insn::Jump {
                    op: 0x99,
                    target: fail,
                }),
                Node::Insn(Insn::Op(0x04)),
                Node::Insn(method(
                    0xb8,
                    "kotlin/jvm/internal/TypeIntrinsics",
                    "isFunctionOfArity",
                    "(Ljava/lang/Object;I)Z",
                )),
                Node::Insn(Insn::Jump {
                    op: 0xa7,
                    target: end,
                }),
                Node::Label(fail),
                Node::Insn(Insn::Op(0x57)),
                Node::Insn(Insn::Op(0x03)),
                Node::Label(end),
            ]
        );
    }

    #[test]
    fn a_marker_call_makes_a_reified_body() {
        let mut node = MethodNode::new(0x0008, "t", "()V");
        assert!(!has_reified_markers(&node));
        node.nodes = marker("T", 3);
        assert!(has_reified_markers(&node));
    }

    #[test]
    fn forwarded_argument_keeps_marker_and_renames_nullability() {
        let mut node = MethodNode::new(0x0008, "isT", "(Ljava/lang/Object;)Z");
        node.nodes = marker("T?", 3);
        node.nodes.push(Node::Insn(Insn::Type {
            op: 0xc1,
            class: "java/lang/Object".into(),
        }));
        let arguments = ReifiedArguments {
            classes: HashMap::from_iter([(
                "T".to_owned(),
                ReifiedArgument::Forwarded {
                    name: "R".to_owned(),
                    nullable: false,
                },
            )]),
            ..Default::default()
        };

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("forwards");

        assert!(matches!(
            &node.nodes[1],
            Node::Insn(Insn::Ldc(Constant::String(name))) if name.as_str() == Some("R?")
        ));
        assert!(matches!(
            &node.nodes[2],
            Node::Insn(Insn::Method { name, .. }) if name == "reifiedOperationMarker"
        ));
    }

    #[test]
    fn type_of_placeholder_is_replaced_by_its_symbolic_realization() {
        let mut node = MethodNode::new(0x0008, "type", "()Ljava/lang/Object;");
        node.nodes = marker("T", TYPE_OF_MARKER);
        node.nodes.push(Node::Insn(Insn::Op(0x01)));
        let arguments = ReifiedArguments {
            type_of: HashMap::from_iter([(
                "T".to_owned(),
                vec![TypeOfInsn::LdcClass("java/lang/String".to_owned())],
            )]),
            ..Default::default()
        };

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("specializes typeOf");

        assert!(matches!(
            &node.nodes[3],
            Node::Insn(Insn::Ldc(Constant::Class(class))) if class == "java/lang/String"
        ));
    }

    fn plugin_marker_body(key: &str, stub: Vec<Node>) -> MethodNode {
        let mut node = MethodNode::new(0x0008, "serializer", "()Ljava/lang/Object;");
        node.nodes = marker("T", TYPE_OF_MARKER);
        node.nodes.push(Node::Insn(Insn::Op(0x01)));
        node.nodes
            .push(Node::Insn(Insn::Ldc(Constant::String(key.into()))));
        node.nodes.push(Node::Insn(method(
            INVOKESTATIC,
            MAGIC_API_INTRINSICS,
            MAGIC_API_CALL,
            MAGIC_API_DESCRIPTOR,
        )));
        node.nodes.extend(stub);
        node.nodes.push(Node::Insn(Insn::Op(0xb0)));
        node
    }

    fn plugin_arguments(key: &str, rewrite: PluginMarkerRewrite) -> ReifiedArguments {
        ReifiedArguments {
            plugin_markers: HashMap::from_iter([(
                key.to_owned(),
                HashMap::from_iter([("T".to_owned(), rewrite)]),
            )]),
            ..Default::default()
        }
    }

    fn live(node: &MethodNode) -> Vec<&Node> {
        node.nodes
            .iter()
            .filter(|entry| !matches!(entry, Node::Insn(Insn::Op(0x00))))
            .collect()
    }

    #[test]
    fn a_plugin_marker_is_replaced_by_the_plugins_code_and_its_stub_call_goes() {
        let key = "plugin.simple";
        let stub = vec![Node::Insn(method(
            INVOKESTATIC,
            "p/Stub",
            "serializer",
            "(Lkotlin/reflect/KType;)Ljava/lang/Object;",
        ))];
        let mut node = plugin_marker_body(key, stub);
        let arguments = plugin_arguments(
            key,
            PluginMarkerRewrite {
                consumed: 1,
                reads_loaded_operand: false,
                nodes: vec![Node::Insn(Insn::Field {
                    op: GETSTATIC,
                    owner: "p/Serial".into(),
                    name: "INSTANCE".into(),
                    desc: "Lp/Serial;".into(),
                })],
            },
        );

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("rewrites the marker");

        assert!(matches!(
            live(&node).as_slice(),
            [
                Node::Insn(Insn::Field { owner, name, .. }),
                Node::Insn(Insn::Op(0xb0)),
            ] if owner == "p/Serial" && name == "INSTANCE"
        ));
    }

    #[test]
    fn a_plugin_rewrite_reads_the_local_its_stub_loaded() {
        let key = "plugin.withModule";
        let stub = vec![
            Node::Insn(Insn::Var { op: ALOAD, slot: 7 }),
            Node::Insn(Insn::Op(0x5f)),
            Node::Insn(method(
                INVOKESTATIC,
                "p/Stub",
                "serializer",
                "(Lp/Module;Lkotlin/reflect/KType;)Ljava/lang/Object;",
            )),
        ];
        let mut node = plugin_marker_body(key, stub);
        let arguments = plugin_arguments(
            key,
            PluginMarkerRewrite {
                consumed: 3,
                reads_loaded_operand: true,
                nodes: vec![Node::Insn(Insn::Var {
                    op: ALOAD,
                    slot: crate::jvm::reified_arguments::PLUGIN_OPERAND_SLOT,
                })],
            },
        );

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("rewrites the marker");

        assert!(matches!(
            live(&node).as_slice(),
            [
                Node::Insn(Insn::Var { op: ALOAD, slot: 7 }),
                Node::Insn(Insn::Op(0xb0)),
            ]
        ));
    }

    #[test]
    fn a_marker_string_no_plugin_answers_for_stays_a_type_of_marker() {
        let mut node = plugin_marker_body("other.simple", Vec::new());
        let arguments = ReifiedArguments {
            plugin_markers: HashMap::from_iter([("plugin.simple".to_owned(), HashMap::default())]),
            type_of: HashMap::from_iter([(
                "T".to_owned(),
                vec![TypeOfInsn::LdcClass("java/lang/String".to_owned())],
            )]),
            ..Default::default()
        };

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("specializes typeOf");

        assert!(matches!(
            &node.nodes[3],
            Node::Insn(Insn::Ldc(Constant::Class(class))) if class == "java/lang/String"
        ));
    }

    #[test]
    fn an_unbound_marker_rejects_without_mutating_the_method() {
        let mut node = MethodNode::new(0x0008, "isT", "(Ljava/lang/Object;)Z");
        node.nodes = marker("T", 3);
        node.nodes.push(Node::Insn(Insn::Type {
            op: 0xc1,
            class: "java/lang/Object".into(),
        }));
        let original = node.clone();

        assert_eq!(
            specialize(
                &mut node,
                &ReifiedArguments::default(),
                &mut NoEnumEntriesReads
            ),
            Err(InlineError::MissingReifiedArgument("T".to_owned())),
        );
        assert_eq!(node, original);
    }

    #[test]
    fn a_similarly_named_non_marker_method_is_rejected() {
        let mut node = MethodNode::new(0x0008, "isT", "()V");
        node.nodes = marker("T", 3);
        let Node::Insn(Insn::Method {
            desc, interface, ..
        }) = &mut node.nodes[2]
        else {
            unreachable!()
        };
        *desc = "()V".to_owned().into();
        *interface = true;
        let original = node.clone();

        assert_eq!(
            specialize(
                &mut node,
                &ReifiedArguments::default(),
                &mut NoEnumEntriesReads
            ),
            Err(InlineError::MalformedReifiedMarker),
        );
        assert_eq!(node, original);
    }

    fn concrete_enum() -> ReifiedArguments {
        ReifiedArguments {
            classes: HashMap::from_iter([(
                "T".to_owned(),
                ReifiedArgument::Class {
                    internal: "Color".to_owned(),
                    classifier: Some(crate::types::type_name("Color")),
                    nullable: false,
                    intrinsic: None,
                    rendered: String::new(),
                },
            )]),
            ..Default::default()
        }
    }

    /// A mode-5 marker followed by the erased `enumValueOf` form, ending with `call`.
    fn enum_value_of(call: Insn) -> MethodNode {
        let mut node = MethodNode::new(0x0008, "parsed", "(Ljava/lang/String;)Ljava/lang/Enum;");
        node.nodes = marker("T", ENUM_MARKER);
        node.nodes.extend([
            Node::Insn(Insn::Op(ACONST_NULL)),
            Node::Insn(Insn::Var { op: ALOAD, slot: 0 }),
            Node::Insn(call),
        ]);
        node
    }

    fn rejected_unchanged(mut node: MethodNode) {
        let original = node.clone();
        assert_eq!(
            specialize(&mut node, &concrete_enum(), &mut NoEnumEntriesReads),
            Err(InlineError::MalformedReifiedMarker),
        );
        assert_eq!(node, original);
    }

    #[test]
    fn the_canonical_enum_value_of_becomes_the_enum_s_own_value_of() {
        let mut node = enum_value_of(method(INVOKESTATIC, ENUM, "valueOf", ERASED_VALUE_OF));
        specialize(&mut node, &concrete_enum(), &mut NoEnumEntriesReads).expect("specializes");
        assert_eq!(
            node.nodes[3..],
            [
                Node::Insn(Insn::Var { op: ALOAD, slot: 0 }),
                Node::Insn(method(
                    INVOKESTATIC,
                    "Color",
                    "valueOf",
                    "(Ljava/lang/String;)LColor;"
                )),
            ]
        );
    }

    #[test]
    fn an_enum_value_of_with_another_owner_is_malformed() {
        rejected_unchanged(enum_value_of(method(
            INVOKESTATIC,
            "Color",
            "valueOf",
            ERASED_VALUE_OF,
        )));
    }

    #[test]
    fn an_enum_value_of_with_another_descriptor_is_malformed() {
        rejected_unchanged(enum_value_of(method(
            INVOKESTATIC,
            ENUM,
            "valueOf",
            "(Ljava/lang/String;)Ljava/lang/Enum;",
        )));
    }

    #[test]
    fn an_interface_enum_value_of_is_malformed() {
        let Insn::Method {
            op,
            owner,
            name,
            desc,
            ..
        } = method(INVOKESTATIC, ENUM, "valueOf", ERASED_VALUE_OF)
        else {
            unreachable!()
        };
        rejected_unchanged(enum_value_of(Insn::Method {
            op,
            owner,
            name,
            desc,
            interface: true,
        }));
    }

    #[test]
    fn an_enum_values_array_of_another_class_is_malformed() {
        let mut node = MethodNode::new(0x0008, "all", "()[Ljava/lang/Enum;");
        node.nodes = marker("T", ENUM_MARKER);
        node.nodes.extend([
            Node::Insn(Insn::Op(ICONST_0)),
            Node::Insn(Insn::Type {
                op: ANEWARRAY,
                class: "java/lang/Object".to_owned().into(),
            }),
        ]);
        rejected_unchanged(node);
    }

    /// A mode-5 marker followed by `aconst_null; checkcast class`.
    fn enum_entries_of(class: &str) -> MethodNode {
        let mut node = MethodNode::new(0x0008, "listed", "()Ljava/util/List;");
        node.nodes = marker("T", ENUM_MARKER);
        node.nodes.extend([
            Node::Insn(Insn::Op(ACONST_NULL)),
            Node::Insn(Insn::Type {
                op: CHECKCAST,
                class: class.to_owned().into(),
            }),
        ]);
        node
    }

    #[test]
    fn an_enum_entries_cast_to_another_class_is_malformed() {
        rejected_unchanged(enum_entries_of("java/util/List"));
    }

    /// Answers every entries read with one accessor and records the identity it was asked about.
    struct RecordedAccessor(Vec<(crate::types::TypeName, String)>);

    impl EnumEntriesReads for RecordedAccessor {
        fn entries(
            &mut self,
            classifier: crate::types::TypeName,
            internal: &str,
        ) -> Option<EnumEntriesRead> {
            self.0.push((classifier, internal.to_owned()));
            Some(EnumEntriesRead::Accessor {
                owner: "Color".to_owned(),
                name: "getEntries".to_owned(),
                descriptor: format!("()L{ENUM_ENTRIES};"),
            })
        }
    }

    #[test]
    fn enum_entries_call_the_accessor_the_classifier_s_declaration_publishes() {
        let mut node = enum_entries_of(ENUM_ENTRIES);
        let mut reads = RecordedAccessor(Vec::new());
        specialize(&mut node, &concrete_enum(), &mut reads).expect("specializes");
        assert_eq!(
            reads.0,
            [(crate::types::type_name("Color"), "Color".to_owned())]
        );
        assert_eq!(
            node.nodes[3..],
            [Node::Insn(method(
                INVOKESTATIC,
                "Color",
                "getEntries",
                &format!("()L{ENUM_ENTRIES};")
            ))]
        );
    }

    #[test]
    fn enum_entries_of_an_argument_without_a_classifier_are_refused() {
        let mut node = enum_entries_of(ENUM_ENTRIES);
        let original = node.clone();
        let mut arguments = concrete_enum();
        if let Some(ReifiedArgument::Class { classifier, .. }) = arguments.classes.get_mut("T") {
            *classifier = None;
        }
        assert_eq!(
            specialize(&mut node, &arguments, &mut RecordedAccessor(Vec::new())),
            Err(InlineError::UnknownEnumEntries("Color".to_owned())),
        );
        assert_eq!(node, original);
    }

    fn child_failure() -> ReifiedArguments {
        ReifiedArguments {
            classes: HashMap::from_iter([(
                "E".to_owned(),
                ReifiedArgument::Class {
                    internal: "ChildFailure".to_owned(),
                    classifier: None,
                    nullable: false,
                    intrinsic: None,
                    rendered: String::new(),
                },
            )]),
            ..Default::default()
        }
    }

    fn catch_handler(argument: &str) -> MethodNode {
        let mut node = MethodNode::new(0x0009, "eval", "()V");
        let handler = node.new_label();
        let other = node.new_label();
        let start = node.new_label();
        let end = node.new_label();
        node.nodes.push(Node::Label(handler));
        node.nodes.push(Node::Line {
            line: 4,
            start: handler,
        });
        node.nodes.extend(marker(argument, CATCH_MARKER));
        node.nodes.push(Node::Insn(Insn::Var { op: 0x3a, slot: 1 }));
        node.try_catch_blocks = vec![
            TryCatchBlock {
                start,
                end,
                handler,
                catch_type: Some("java/lang/Throwable".to_owned().into()),
            },
            TryCatchBlock {
                start,
                end,
                handler,
                catch_type: None,
            },
            TryCatchBlock {
                start,
                end,
                handler: other,
                catch_type: Some("java/lang/Throwable".to_owned().into()),
            },
        ];
        node
    }

    #[test]
    fn a_concrete_catch_argument_repoints_the_exception_table_and_erases_the_marker() {
        let mut node = catch_handler("E");
        specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads).expect("specializes");

        assert_eq!(
            node.try_catch_blocks[0].catch_type.as_deref(),
            Some("ChildFailure")
        );
        assert_eq!(node.try_catch_blocks[1].catch_type, None);
        assert_eq!(
            node.try_catch_blocks[2].catch_type.as_deref(),
            Some("java/lang/Throwable")
        );
        assert!(node.nodes[2..5]
            .iter()
            .all(|node| matches!(node, Node::Insn(Insn::Op(0x00)))));
        assert!(matches!(
            &node.nodes[5],
            Node::Insn(Insn::Var { op: 0x3a, slot: 1 })
        ));
    }

    #[test]
    fn a_forwarded_catch_renames_the_marker_and_keeps_the_erasure() {
        let mut node = catch_handler("E");
        let arguments = ReifiedArguments {
            classes: HashMap::from_iter([(
                "E".to_owned(),
                ReifiedArgument::Forwarded {
                    name: "T".to_owned(),
                    nullable: false,
                },
            )]),
            ..Default::default()
        };

        specialize(&mut node, &arguments, &mut NoEnumEntriesReads).expect("forwards");

        assert!(matches!(
            &node.nodes[3],
            Node::Insn(Insn::Ldc(Constant::String(name))) if name.as_str() == Some("T")
        ));
        assert!(matches!(
            &node.nodes[4],
            Node::Insn(Insn::Method { name, .. }) if name == "reifiedOperationMarker"
        ));
        assert_eq!(
            node.try_catch_blocks[0].catch_type.as_deref(),
            Some("java/lang/Throwable")
        );
        assert_eq!(node.try_catch_blocks[1].catch_type, None);
    }

    #[test]
    fn a_line_number_label_before_the_marker_still_repoints_the_handler() {
        let mut node = MethodNode::new(0x0009, "eval", "()V");
        let handler = node.new_label();
        let line_label = node.new_label();
        let start = node.new_label();
        let end = node.new_label();
        node.nodes.push(Node::Label(handler));
        node.nodes.push(Node::Label(line_label));
        node.nodes.push(Node::Line {
            line: 4,
            start: line_label,
        });
        node.nodes.extend(marker("E", CATCH_MARKER));
        node.nodes.push(Node::Insn(Insn::Var { op: 0x3a, slot: 1 }));
        node.try_catch_blocks = vec![TryCatchBlock {
            start,
            end,
            handler,
            catch_type: Some("java/lang/Throwable".to_owned().into()),
        }];

        specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads).expect("specializes");

        assert_eq!(
            node.try_catch_blocks[0].catch_type.as_deref(),
            Some("ChildFailure")
        );
        assert!(node.nodes[3..6]
            .iter()
            .all(|node| matches!(node, Node::Insn(Insn::Op(0x00)))));
        assert!(matches!(
            &node.nodes[6],
            Node::Insn(Insn::Var { op: 0x3a, slot: 1 })
        ));
    }

    #[test]
    fn an_ambiguous_catch_handler_is_rejected_unchanged() {
        let mut node = catch_handler("E");
        let mut second = node.try_catch_blocks[0].clone();
        second.catch_type = Some("java/lang/Exception".to_owned().into());
        node.try_catch_blocks.insert(1, second);
        let original = node.clone();

        assert_eq!(
            specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads),
            Err(InlineError::MalformedReifiedMarker),
        );
        assert_eq!(node, original);
    }

    #[test]
    fn executable_code_between_the_handler_metadata_and_marker_is_rejected_unchanged() {
        let mut node = catch_handler("E");
        node.nodes.insert(2, Node::Insn(Insn::Op(0x00)));
        let original = node.clone();

        assert_eq!(
            specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads),
            Err(InlineError::MalformedReifiedMarker),
        );
        assert_eq!(node, original);
    }

    #[test]
    fn a_line_node_naming_the_handler_does_not_belong_to_a_separate_line_label() {
        let mut node = catch_handler("E");
        let line_label = node.new_label();
        node.nodes.insert(1, Node::Label(line_label));
        let original = node.clone();

        assert_eq!(
            specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads),
            Err(InlineError::MalformedReifiedMarker),
        );
        assert_eq!(node, original);
    }

    #[test]
    fn an_unmarked_label_between_the_handler_and_marker_is_rejected_unchanged() {
        let mut node = catch_handler("E");
        let unrelated = node.new_label();
        node.nodes.insert(2, Node::Label(unrelated));
        let original = node.clone();

        assert_eq!(
            specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads),
            Err(InlineError::MalformedReifiedMarker),
        );
        assert_eq!(node, original);
    }

    #[test]
    fn a_catch_marker_without_its_handler_is_rejected_unchanged() {
        let mut node = MethodNode::new(0x0009, "eval", "()V");
        node.nodes = marker("E", CATCH_MARKER);
        node.nodes.push(Node::Insn(Insn::Var { op: 0x3a, slot: 1 }));
        let original = node.clone();

        assert_eq!(
            specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads),
            Err(InlineError::MalformedReifiedMarker),
        );
        assert_eq!(node, original);
    }

    #[test]
    fn a_split_handler_retargets_every_agreeing_range_and_leaves_the_catch_all() {
        let mut node = catch_handler("E");
        let mut second = node.try_catch_blocks[0].clone();
        second.start = node.new_label();
        second.end = node.new_label();
        node.try_catch_blocks.insert(1, second);

        specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads).expect("specializes");

        assert_eq!(
            node.try_catch_blocks[0].catch_type.as_deref(),
            Some("ChildFailure")
        );
        assert_eq!(
            node.try_catch_blocks[1].catch_type.as_deref(),
            Some("ChildFailure")
        );
        assert_eq!(node.try_catch_blocks[2].catch_type, None);
        assert_eq!(
            node.try_catch_blocks[3].catch_type.as_deref(),
            Some("java/lang/Throwable")
        );
    }

    #[test]
    fn a_line_label_before_the_marker_still_names_the_handler() {
        let mut node = MethodNode::new(0x0009, "eval", "()V");
        let handler = node.new_label();
        let line_label = node.new_label();
        let start = node.new_label();
        let end = node.new_label();
        let later = node.new_label();
        node.nodes.push(Node::Label(handler));
        node.nodes.push(Node::Label(line_label));
        node.nodes.push(Node::Line {
            line: 4,
            start: line_label,
        });
        node.nodes.extend(marker("E", CATCH_MARKER));
        node.nodes.push(Node::Insn(Insn::Var { op: 0x3a, slot: 1 }));
        node.try_catch_blocks = vec![
            TryCatchBlock {
                start,
                end,
                handler,
                catch_type: Some("java/lang/Throwable".to_owned().into()),
            },
            TryCatchBlock {
                start: later,
                end,
                handler,
                catch_type: Some("java/lang/Throwable".to_owned().into()),
            },
            TryCatchBlock {
                start,
                end,
                handler,
                catch_type: None,
            },
        ];

        specialize(&mut node, &child_failure(), &mut NoEnumEntriesReads).expect("specializes");

        assert_eq!(
            node.try_catch_blocks[0].catch_type.as_deref(),
            Some("ChildFailure")
        );
        assert_eq!(
            node.try_catch_blocks[1].catch_type.as_deref(),
            Some("ChildFailure")
        );
        assert_eq!(node.try_catch_blocks[2].catch_type, None);
    }
}
