//! The body placed into the caller with its inline lambdas expanded: kotlinc's
//! `MethodInliner.doInline(node)`, whose visitor runs the body through a `LocalVariablesSorter` and
//! replaces each `invoke` of a lambda with the lambda's own inlined body.
//!
//! At an `invoke` the arguments are on the stack as `Object`s. Each is coerced to the lambda's
//! parameter type and stored, the last first, to slots above every local the body has used so far
//! (and above its inline markers); the lambda's body is inlined with its parameters read from those
//! slots and its captured values from the caller's; its result is boxed back to the `Object`
//! `invoke` returns. The lambda's code goes through the same sorter as the body's, so its locals
//! share the numbering the body's locals get.

use crate::jvm::bytecode_passes::coroutines::markers::{
    inline_call_marker, int_constant, is_suspend_inline_marker, SuspendMarker,
};
use crate::jvm::bytecode_passes::descriptors;
use crate::jvm::method_node::{Category, Insn, LabelId, LocalVariable, MethodNode, Node};

use super::functional_arguments::{is_invoke_on_lambda, InvokeTarget};
use super::inline_scopes::{self, InlineScopes};
use super::local_sorter::Sorter;
use super::{preparation, returns, InlineError, Parameter, Parameters};

const NOP: u8 = 0x00;
const ACONST_NULL: u8 = 0x01;
const POP: u8 = 0x57;
const DUP: u8 = 0x59;
const GOTO: u8 = 0xa7;
const CHECKCAST: u8 = 0xc0;
const IFNULL: u8 = 0xc6;
const GETSTATIC: u8 = 0xb2;
const INVOKEVIRTUAL: u8 = 0xb6;
const INVOKESTATIC: u8 = 0xb8;

/// A value class whose unboxed representation crosses a lambda's `Object` `invoke` boundary.
/// When `nullable` is true, `null` represents a `null` value-class value rather than a value
/// to pass to `unbox-impl`/`box-impl`, so coercion preserves `null`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueClassCoercion {
    pub class: String,
    pub nullable: bool,
}

/// `$i$f$` and `$i$a$`: the marker variables of an inlined function and an inlined lambda
/// (`JvmAbi.isFakeLocalVariableForInline`).
const INLINE_MARKER_PREFIXES: [&str; 2] = ["$i$f$", "$i$a$"];

/// An inline lambda argument, as kotlinc's `LambdaInfo` hands it to the inliner.
#[derive(Clone, Debug)]
pub struct Lambda {
    /// The lambda's compiled body: its parameters (an extension receiver first) from slot 0, then
    /// the values it captures, then its own locals. It ends each path with a return of
    /// `return_type`.
    pub node: MethodNode,
    /// The descriptors of the lambda's parameters (`invokeMethod.argumentTypes`).
    pub parameter_types: Vec<String>,
    /// The descriptor of what the lambda returns (`invokeMethod.returnType`), `V` for `Unit`.
    pub return_type: String,
    /// For each parameter the lambda takes as the unboxed representation of a value class, that
    /// class (the Kotlin types of `invokeMethodParameters`): `invoke` passes its box.
    pub value_class_parameters: Vec<Option<ValueClassCoercion>>,
    /// The value class the lambda returns unboxed, which `invoke` returns boxed
    /// (`invokeMethodReturnType`).
    pub value_class_return: Option<ValueClassCoercion>,
    /// The lambda's captured values: this range of [`Parameters::captured`].
    pub captured: std::ops::Range<usize>,
    /// The name of each captured value (`capturedVars`: `$x` for a captured `x`), which a
    /// regenerated object that inlines the lambda names its field after; `None` for a value the
    /// port does not name yet.
    pub capture_names: Vec<Option<String>>,
    /// For an omitted parameter's default lambda, the dependency class it was read from: its
    /// lines are that class's (`SourceMapCopier(parent, classSMAP, callSite)`), and one that
    /// starts on the invoking line is separated from it as an `@InlineOnly` call's lambda is.
    pub default_class: Option<String>,
    /// A suspend lambda (`isSuspend`): its body's suspension points pass a fake continuation,
    /// which only a suspend method's `$$forInline` copy replaces.
    pub suspend: bool,
    /// The body's last instruction is a `void` return the lambda adapter wrote so a branch to the
    /// instruction after the lambda's own return stays inside the method. Only the lambda inliner
    /// removes that instruction. An ordinary inline body, and a lambda the adapter did not close
    /// this way, has none.
    pub generated_return_landing: bool,
}

impl Lambda {
    /// The descriptors of the lambda's captured values, which its node takes after its parameters.
    pub fn captured_types(&self) -> Option<Vec<String>> {
        let arguments = descriptors::argument_types(&self.node.desc)?;
        arguments
            .get(self.parameter_types.len()..)
            .map(|captured| captured.iter().map(|ty| ty.to_string()).collect())
    }
}

/// The name kotlinc gives a captured outer instance (`AsmUtil.CAPTURED_THIS_FIELD`).
pub(crate) const CAPTURED_THIS: &str = "this$0";

/// How the inlined code's line numbers reach the caller's line table (kotlinc's `SourceMapper`).
pub trait SourceLines {
    /// `SourceMapCopier.mapLineNumber` of a line of the inlined function's own file; `None` for a
    /// line nothing maps, which is dropped.
    fn map(&mut self, line: u16) -> Option<u16>;
    /// `mapSyntheticLineNumber(LOCAL_VARIABLE_INLINE_ARGUMENT_SYNTHETIC_LINE_NUMBER)`: the line
    /// that separates an `@InlineOnly` call's line from a lambda starting on the same line.
    fn synthetic(&mut self) -> Option<u16>;
    /// The line of the call.
    fn call_site(&self) -> Option<u16>;
    /// A line of an inlined lambda, which is a line of the caller's code: it stays as it is where
    /// the lambda is inlined into the caller itself, and is mapped where a regenerated object
    /// inlines it (`None` drops it).
    fn lambda(&mut self, line: u16) -> Option<u16> {
        Some(line)
    }
    /// A line of a default lambda's `invoke` (`invoke_desc`) in `class`, mapped through that
    /// class's own source map.
    fn default_lambda(&mut self, _class: &str, _invoke_desc: &str, line: u16) -> Option<u16> {
        Some(line)
    }
}

/// A lambda's lines are lines of the caller's own file, which map to themselves.
struct CallerLines;

impl SourceLines for CallerLines {
    fn map(&mut self, line: u16) -> Option<u16> {
        Some(line)
    }
    fn synthetic(&mut self) -> Option<u16> {
        None
    }
    fn call_site(&self) -> Option<u16> {
        None
    }
}

/// What the body being placed is.
pub(super) struct Context<'a> {
    pub parameters: &'a Parameters,
    pub lambdas: &'a [Lambda],
    pub inline_only: bool,
    /// Whether each expanded lambda is bracketed by `InlineMarker.beforeInlineCall` and
    /// `afterInlineCall` (`addInlineMarker`), for FixStack to save the operand stack around it.
    pub inline_markers: bool,
    /// Whether the body is also kept as it was before each invoke of a function value the call
    /// does not inline was surrounded by suspend markers (see [`Expanded::unmarked`]).
    pub keep_unmarked: bool,
}

/// kotlinc's `calcMarkerShift`: past the last inline marker variable, in the slots the prepared
/// body's parameters take.
fn marker_shift(parameters: &Parameters, node: &MethodNode) -> i32 {
    let after_last_marker = node
        .local_variables
        .iter()
        .filter(|local| {
            INLINE_MARKER_PREFIXES
                .iter()
                .any(|prefix| local.name.starts_with(prefix))
        })
        .map(|local| i32::from(local.slot) + 1)
        .max()
        .unwrap_or(-1);
    after_last_marker - i32::from(parameters.real_size()) + i32::from(parameters.args_size())
}

fn var_size(op: u8) -> u16 {
    if matches!(op, 0x16 | 0x18 | 0x37 | 0x39) {
        2
    } else {
        1
    }
}

fn wrapper(primitive: &str) -> Option<(&'static str, &'static str)> {
    Some(match primitive {
        "Z" => ("java/lang/Boolean", "boolean"),
        "C" => ("java/lang/Character", "char"),
        "B" => ("java/lang/Byte", "byte"),
        "S" => ("java/lang/Short", "short"),
        "I" => ("java/lang/Integer", "int"),
        "J" => ("java/lang/Long", "long"),
        "F" => ("java/lang/Float", "float"),
        "D" => ("java/lang/Double", "double"),
        _ => return None,
    })
}

fn method(op: u8, owner: &str, name: &str, desc: &str) -> Node {
    Node::Insn(Insn::Method {
        op,
        owner: owner.to_string(),
        name: name.to_string(),
        desc: desc.to_string(),
        interface: false,
    })
}

/// Emits `convert` over the reference on the stack, or, when `nullable` is true, branches around
/// it so `null` stays `null`.
fn push_null_preserving(out: &mut MethodNode, nullable: bool, convert: Node) {
    if !nullable {
        out.nodes.push(convert);
        return;
    }
    let null_case = out.new_label();
    let done = out.new_label();
    out.nodes.push(Node::Insn(Insn::Op(DUP)));
    out.nodes.push(Node::Insn(Insn::Jump {
        op: IFNULL,
        target: null_case,
    }));
    out.nodes.push(convert);
    out.nodes.push(Node::Insn(Insn::Jump {
        op: GOTO,
        target: done,
    }));
    out.nodes.push(Node::Label(null_case));
    out.nodes.push(Node::Insn(Insn::Op(POP)));
    out.nodes.push(Node::Insn(Insn::Op(ACONST_NULL)));
    out.nodes.push(Node::Label(done));
}

/// `StackValue.coerce` from the `Object` `invoke` receives to a lambda parameter's type, the
/// unboxed representation of `value_class` when there is one.
fn coerce_from_object(out: &mut MethodNode, desc: &str, value_class: Option<&ValueClassCoercion>) {
    if let Some(ValueClassCoercion { class, nullable }) = value_class {
        out.nodes.push(Node::Insn(Insn::Type {
            op: CHECKCAST,
            class: class.clone(),
        }));
        push_null_preserving(
            out,
            *nullable,
            method(INVOKEVIRTUAL, class, "unbox-impl", &format!("(){desc}")),
        );
        return;
    }
    if let Some((owner, primitive)) = wrapper(desc) {
        let class = if matches!(desc, "Z" | "C") {
            owner
        } else {
            "java/lang/Number"
        };
        out.nodes.extend([
            Node::Insn(Insn::Type {
                op: CHECKCAST,
                class: class.to_string(),
            }),
            method(
                INVOKEVIRTUAL,
                class,
                &format!("{primitive}Value"),
                &format!("(){desc}"),
            ),
        ]);
        return;
    }
    if desc == "Ljava/lang/Object;" {
        return;
    }
    out.nodes.push(Node::Insn(Insn::Type {
        op: CHECKCAST,
        class: descriptors::internal_name(desc).to_string(),
    }));
}

/// `StackValue.coerce` from a lambda's result to the `Object` `invoke` returns: a value class's
/// unboxed representation goes through its `box-impl`.
fn coerce_to_object(out: &mut MethodNode, desc: &str, value_class: Option<&ValueClassCoercion>) {
    if let Some(ValueClassCoercion { class, nullable }) = value_class {
        push_null_preserving(
            out,
            *nullable,
            method(
                INVOKESTATIC,
                class,
                "box-impl",
                &format!("({desc})L{class};"),
            ),
        );
        return;
    }
    if desc == "V" {
        out.nodes.push(Node::Insn(Insn::Field {
            op: GETSTATIC,
            owner: "kotlin/Unit".to_string(),
            name: "INSTANCE".to_string(),
            desc: "Lkotlin/Unit;".to_string(),
        }));
        return;
    }
    if let Some((owner, _)) = wrapper(desc) {
        out.nodes.push(method(
            INVOKESTATIC,
            owner,
            "valueOf",
            &format!("({desc})L{owner};"),
        ));
    }
}

/// Copies nodes of another method into `out`, giving each of its labels a fresh label of `out`.
struct LabelImport {
    labels: Vec<LabelId>,
}

impl LabelImport {
    fn new(from: &MethodNode, out: &mut MethodNode) -> LabelImport {
        LabelImport {
            labels: (0..from.label_count()).map(|_| out.new_label()).collect(),
        }
    }

    fn label(&self, label: LabelId) -> LabelId {
        self.labels[label.index()]
    }

    fn insn(&self, insn: &Insn) -> Insn {
        match insn {
            Insn::Jump { op, target } => Insn::Jump {
                op: *op,
                target: self.label(*target),
            },
            Insn::TableSwitch {
                low,
                high,
                default,
                labels,
            } => Insn::TableSwitch {
                low: *low,
                high: *high,
                default: self.label(*default),
                labels: labels.iter().map(|label| self.label(*label)).collect(),
            },
            Insn::LookupSwitch {
                default,
                keys,
                labels,
            } => Insn::LookupSwitch {
                default: self.label(*default),
                keys: keys.clone(),
                labels: labels.iter().map(|label| self.label(*label)).collect(),
            },
            other => other.clone(),
        }
    }
}

/// The body with its lambdas expanded and every local renumbered, its lines mapped into the
/// caller's source map. `invokes` names what each `FunctionN.invoke` of the body calls: an inline
/// lambda's body replaces it, and one of a value the call passes for an inline suspend parameter
/// without inlining it is marked as a suspension point (kotlinc's `markNoinlineLambdaIfSuspend`
/// and `surroundInvokesWithSuspendMarkersIfNeeded`).
/// `scopes` numbers each lambda's scopes as it is inlined; kotlinc renames the lambda's own node,
/// so a lambda invoked again is numbered from the names its previous expansion gave it.
pub fn expand(
    node: &MethodNode,
    context: &Context<'_>,
    invokes: Vec<InvokeTarget>,
    lines: &mut dyn SourceLines,
    mut scopes: Option<&mut InlineScopes>,
) -> Result<Expanded, InlineError> {
    let mut numbered_lambdas: Vec<Option<MethodNode>> = vec![None; context.lambdas.len()];
    let mut out = node.clone();
    out.nodes = Vec::with_capacity(node.nodes.len());
    out.local_variables = Vec::new();
    out.try_catch_blocks = Vec::new();
    let args_size = context.parameters.args_size();
    let mut sorter = Sorter::new(args_size);
    let mut next_local_index = i32::from(args_size);
    let marker_shift = marker_shift(context.parameters, node);
    let mut current_line: i32 = if context.inline_only {
        lines.call_site().map_or(-1, i32::from)
    } else {
        -1
    };
    let mut invokes = invokes.into_iter();
    let mut suspend_invokes = Vec::new();
    // The `mark(AFTER_INLINE_SUSPEND)` call that followed an invoke the lambda's body replaced.
    let mut consumed_marker = 0;
    for (at, entry) in node.nodes.iter().enumerate() {
        if consumed_marker > 0 {
            consumed_marker -= 1;
            continue;
        }
        match entry {
            Node::Line { line, start } => {
                if !context.inline_only {
                    current_line = i32::from(*line);
                }
                if let Some(line) = lines.map(*line) {
                    out.nodes.push(Node::Line {
                        line,
                        start: *start,
                    });
                }
            }
            Node::Insn(insn) if is_invoke_on_lambda(insn) => {
                let lambda = invokes.next().ok_or_else(|| {
                    InlineError::Analysis("an invoke the analysis did not see".to_string())
                })?;
                match lambda {
                    InvokeTarget::Value => out.nodes.push(entry.clone()),
                    InvokeTarget::NonInlineSuspend => {
                        suspend_invokes.push(out.nodes.len());
                        out.nodes.push(entry.clone());
                    }
                    InvokeTarget::Lambda(lambda) => {
                        let expansion = Expansion {
                            context,
                            lambda: &context.lambdas[lambda],
                            marker_shift,
                            current_line,
                        };
                        let Insn::Method { desc, .. } = insn else {
                            unreachable!("an invoke is a method instruction");
                        };
                        expansion.expand(
                            desc,
                            &mut out,
                            &mut sorter,
                            next_local_index,
                            lines,
                            scopes.as_deref_mut().map(|scopes| Numbering {
                                scopes,
                                node: &mut numbered_lambdas[lambda],
                            }),
                        )?;
                        // The marker said the result was an inline suspend call's. A lambda body
                        // that ends on a suspension point has that result, and kotlinc's coroutine
                        // transformer consumes the marker with it; any other body leaves it.
                        if follows_after_inline_suspend_marker(&node.nodes, at)
                            && ends_on_suspension(&out.nodes)
                        {
                            consumed_marker = 2;
                        }
                    }
                }
            }
            Node::Insn(insn) => {
                if let Insn::Var { op, slot } = insn {
                    next_local_index =
                        next_local_index.max(i32::from(*slot) + i32::from(var_size(*op)));
                } else if let Insn::Iinc { slot, .. } = insn {
                    next_local_index = next_local_index.max(i32::from(*slot) + 1);
                }
                let mut insn = insn.clone();
                sorter.visit(&mut insn);
                out.nodes.push(Node::Insn(insn));
            }
            Node::Label(_) => out.nodes.push(entry.clone()),
        }
    }
    // The body's try/catch blocks and variable table are visited last.
    let lambda_blocks = out.try_catch_blocks.len();
    out.try_catch_blocks
        .extend(node.try_catch_blocks.iter().cloned());
    for local in &node.local_variables {
        let mut local = local.clone();
        sorter.visit_local(&mut local);
        out.local_variables.push(local);
    }
    out.max_locals = sorter.max_locals();
    let unmarked = context.keep_unmarked.then(|| out.clone());
    super::suspend_invoke_markers::surround_invokes(&mut out, &suspend_invokes)?;
    Ok(Expanded {
        node: out,
        lambda_blocks,
        unmarked,
    })
}

/// Whether `mark(AFTER_INLINE_SUSPEND)` is the call right after the node at `at`.
fn follows_after_inline_suspend_marker(nodes: &[Node], at: usize) -> bool {
    matches!(
        nodes.get(at + 1..at + 3),
        Some([push, call])
            if int_constant(push) == Some(SuspendMarker::AfterInlineSuspend as i32)
                && is_suspend_inline_marker(call)
    )
}

/// Whether the code ends on the resume of a suspension point, ignoring the `Unit` the expansion
/// leaves and discards after it and the inline call's closing marker.
fn ends_on_suspension(nodes: &[Node]) -> bool {
    for (at, node) in nodes.iter().enumerate().rev() {
        match node {
            Node::Insn(Insn::Op(NOP | POP) | Insn::Jump { op: GOTO, .. }) => {}
            Node::Insn(Insn::Field {
                op: GETSTATIC,
                owner,
                name,
                ..
            }) if owner == "kotlin/Unit" && name == "INSTANCE" => {}
            Node::Insn(Insn::Method { owner, name, .. })
                if owner == "kotlin/jvm/internal/InlineMarker" && name == "afterInlineCall" => {}
            Node::Insn(_) if is_suspend_inline_marker(node) => {
                return at >= 1
                    && int_constant(&nodes[at - 1]) == Some(SuspendMarker::AfterSuspend as i32);
            }
            Node::Insn(_) => return false,
            _ => {}
        }
    }
    false
}

/// A body with its lambdas expanded.
pub(super) struct Expanded {
    pub node: MethodNode,
    /// How many of its try/catch blocks, first in its table, come from the lambdas.
    pub lambda_blocks: usize,
    /// The body before its non-inlined suspend invokes were surrounded by suspend markers, which
    /// kotlinc adds only to the copy a state machine is built from.
    pub unmarked: Option<MethodNode>,
}

/// The caller's scope numbering at one `invoke`, and the lambda's node as earlier expansions
/// numbered it.
struct Numbering<'a> {
    scopes: &'a mut InlineScopes,
    node: &'a mut Option<MethodNode>,
}

/// One `invoke` of a lambda, being replaced by the lambda's body.
struct Expansion<'a> {
    context: &'a Context<'a>,
    lambda: &'a Lambda,
    marker_shift: i32,
    current_line: i32,
}

impl Expansion<'_> {
    /// Where a line of the lambda's body stands in the caller: a default lambda's through its
    /// class's source map, read from its `invoke` (whose descriptor its node extends with the
    /// captured values), a literal's through the caller's.
    fn lambda_line(&self, lines: &mut dyn SourceLines, line: u16) -> Option<u16> {
        match &self.lambda.default_class {
            Some(class) => {
                let invoke = format!(
                    "({}){}",
                    self.lambda.parameter_types.concat(),
                    self.lambda.return_type
                );
                lines.default_lambda(class, &invoke, line)
            }
            None => lines.lambda(line),
        }
    }

    fn expand(
        &self,
        invoke_desc: &str,
        out: &mut MethodNode,
        sorter: &mut Sorter,
        next_local_index: i32,
        lines: &mut dyn SourceLines,
        numbering: Option<Numbering<'_>>,
    ) -> Result<(), InlineError> {
        let types = &self.lambda.parameter_types;
        let arguments = descriptors::argument_types(invoke_desc)
            .ok_or_else(|| InlineError::Analysis(format!("malformed descriptor {invoke_desc}")))?;
        if arguments.len() != types.len() {
            return Err(InlineError::LambdaArity);
        }
        let mut value_param_shift = next_local_index.max(self.marker_shift)
            + types
                .iter()
                .map(|ty| descriptors::size(ty) as i32)
                .sum::<i32>();
        // kotlinc stores the arguments with `InstructionAdapter.store`, which writes to the
        // delegate and so never advances `InlineAdapter.nextLocalIndex`: a later invoke stores its
        // arguments in the same slots.
        for (index, ty) in types.iter().enumerate().rev() {
            let value_class = self
                .lambda
                .value_class_parameters
                .get(index)
                .and_then(Option::as_ref);
            coerce_from_object(out, ty, value_class);
            value_param_shift -= descriptors::size(ty) as i32;
            let slot = u16::try_from(value_param_shift).map_err(|_| InlineError::LambdaArity)?;
            let op = Category::of_descriptor(ty).store_op();
            let mut store = Insn::Var { op, slot };
            sorter.visit(&mut store);
            out.nodes.push(Node::Insn(store));
        }
        if types.is_empty() {
            out.nodes.push(Node::Insn(Insn::Op(NOP)));
        }
        let first_line = self.lambda.node.nodes.iter().find_map(|node| match node {
            Node::Line { line, .. } => Some(i32::from(*line)),
            _ => None,
        });
        // An `@InlineOnly` call's code all has the call's line, so a lambda starting on that line
        // would run into it unseen: a synthetic line keeps the two apart for the debugger. A
        // default lambda's lines are the declaration's, like the body's, outside such a call.
        if (self.lambda.default_class.is_some() != self.context.inline_only)
            && self.current_line >= 0
            && first_line == Some(self.current_line)
        {
            let label = out.new_label();
            out.nodes.push(Node::Label(label));
            if let Some(line) = lines.synthetic() {
                out.nodes.push(Node::Line { line, start: label });
            }
        }
        if self.context.inline_markers {
            out.nodes.push(inline_call_marker(true));
        }
        let slot = u16::try_from(value_param_shift).map_err(|_| InlineError::LambdaArity)?;
        let (lambda_node, nested_markers) = match numbering {
            Some(Numbering { scopes, node }) => {
                scopes.call_site_line = match u16::try_from(self.current_line) {
                    Err(_) => 0,
                    Ok(line) if self.context.inline_only => i32::from(line),
                    Ok(line) => lines.map(line).map_or(-1, i32::from),
                };
                let node = node.get_or_insert_with(|| self.lambda.node.clone());
                let own_scope = scopes.number(node, false);
                let markers = inline_scopes::nested_markers(node, own_scope);
                (&*node, Some(markers))
            }
            None => (&self.lambda.node, None),
        };
        let mut inlined = inline_lambda(self.lambda, lambda_node, self.context.parameters, slot)?;
        if let Some(markers) = nested_markers {
            inline_scopes::map_call_site_lines(&mut inlined, &markers, |line| {
                self.lambda_line(lines, line)
            });
        }
        let import = LabelImport::new(&inlined, out);
        for block in &inlined.try_catch_blocks {
            out.try_catch_blocks
                .push(crate::jvm::method_node::TryCatchBlock {
                    start: import.label(block.start),
                    end: import.label(block.end),
                    handler: import.label(block.handler),
                    catch_type: block.catch_type.clone(),
                });
        }
        for node in &inlined.nodes {
            out.nodes.push(match node {
                Node::Label(label) => Node::Label(import.label(*label)),
                Node::Line { line, start } => match self.lambda_line(lines, *line) {
                    Some(line) => Node::Line {
                        line,
                        start: import.label(*start),
                    },
                    None => continue,
                },
                Node::Insn(insn) => {
                    let mut insn = import.insn(insn);
                    sorter.visit(&mut insn);
                    Node::Insn(insn)
                }
            });
        }
        for local in &inlined.local_variables {
            let mut local = LocalVariable {
                start: import.label(local.start),
                end: import.label(local.end),
                ..local.clone()
            };
            sorter.visit_local(&mut local);
            out.local_variables.push(local);
        }
        coerce_to_object(
            out,
            &self.lambda.return_type,
            self.lambda.value_class_return.as_ref(),
        );
        if self.context.inline_markers {
            out.nodes.push(inline_call_marker(false));
        }
        if self.current_line >= 0 {
            let line = u16::try_from(self.current_line).expect("a line number fits u16");
            let line = if self.context.inline_only {
                Some(line)
            } else {
                lines.map(line)
            };
            let label = out.new_label();
            out.nodes.push(Node::Label(label));
            if let Some(line) = line {
                out.nodes.push(Node::Line { line, start: label });
            }
        }
        Ok(())
    }
}

/// The lambda's own `MethodInliner.doInline` at an `invoke` whose arguments were stored from
/// `value_param_shift`: its parameters are read from there, its captured values from the caller's
/// (the body's captured parameters), and its locals follow its parameters. Every return becomes a
/// jump to the end, leaving its value on the stack.
fn inline_lambda(
    lambda: &Lambda,
    lambda_node: &MethodNode,
    host: &Parameters,
    value_param_shift: u16,
) -> Result<MethodNode, InlineError> {
    let parameters = lambda_parameters(lambda, host);
    let mut node = lambda_node.clone();
    super::try_blocks::move_try_starts_to_their_first_instruction(&mut node)?;
    let mut node = super::preprocess_node_before_inline(node, &parameters)?;
    preparation::remove_fake_variable_initializations(&mut node);
    returns::normalize_local_returns(&mut node)?;
    let invokes = super::functional_arguments::mark_places(&mut node, &parameters, &[])?;
    let context = Context {
        parameters: &parameters,
        lambdas: &[],
        inline_only: false,
        inline_markers: false,
        keep_unmarked: false,
    };
    let Expanded {
        mut node,
        lambda_blocks,
        ..
    } = expand(&node, &context, invokes, &mut CallerLines, None)?;
    super::try_blocks::order_around_finally_blocks(&mut node, lambda_blocks);
    preparation::remove_closure_assertions(&mut node)?;
    let mut node = remap_lambda(&node, lambda, host, value_param_shift)?;
    let end = node.new_label();
    node.nodes.push(Node::Label(end));
    if lambda.generated_return_landing {
        returns::process_returns_dropping_generated_landing(&mut node, end);
    } else {
        returns::process_returns(&mut node, end);
    }
    Ok(node)
}

/// The lambda's parameters as its own inliner sees them: the real ones, then its captured values.
fn lambda_parameters(lambda: &Lambda, host: &Parameters) -> Parameters {
    let real = lambda
        .parameter_types
        .iter()
        .map(|ty| Parameter {
            category: Category::of_descriptor(ty),
            binding: super::Binding::Temporary,
        })
        .collect();
    Parameters {
        parameters: real,
        captured: host.captured[lambda.captured.clone()].to_vec(),
        capture_owners: Vec::new(),
        non_inline_suspend: Vec::new(),
    }
}

/// `LocalVarRemapper(lambdaParameters, valueParamShift)`: a real parameter reads the slot its
/// argument was stored to, a captured value reads the body's captured parameter (so the body's own
/// binding of it decides where it lives), and a local moves above the stored arguments. Only
/// what moved keeps its variable-table entry.
fn remap_lambda(
    node: &MethodNode,
    lambda: &Lambda,
    host: &Parameters,
    value_param_shift: u16,
) -> Result<MethodNode, InlineError> {
    let real_size: u16 = lambda
        .parameter_types
        .iter()
        .map(|ty| descriptors::size(ty) as u16)
        .sum();
    let words = |parameters: &[Parameter]| -> u16 {
        parameters
            .iter()
            .map(|parameter| parameter.category.words() as u16)
            .sum()
    };
    let captured_size = words(&host.captured[lambda.captured.clone()]);
    let host_captured_base = host.real_size() + words(&host.captured[..lambda.captured.start]);
    // `None` for a captured value, which keeps the body's slot and loses its entry.
    let place = |slot: u16| -> (u16, bool) {
        if slot < real_size {
            (slot + value_param_shift, true)
        } else if slot < real_size + captured_size {
            (host_captured_base + slot - real_size, false)
        } else {
            (slot - captured_size + value_param_shift, true)
        }
    };
    let mut out = node.clone();
    for entry in &mut out.nodes {
        if let Node::Insn(Insn::Var { slot, .. } | Insn::Iinc { slot, .. }) = entry {
            *slot = place(*slot).0;
        }
    }
    out.local_variables = node
        .local_variables
        .iter()
        .filter_map(|local| {
            let (slot, shifted) = place(local.slot);
            shifted.then(|| LocalVariable {
                slot,
                ..local.clone()
            })
        })
        .collect();
    Ok(out)
}
