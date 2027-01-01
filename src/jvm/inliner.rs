//! kotlinc's bytecode inliner, ported over [`crate::jvm::method_node`].
//!
//! kotlinc inlines a call by reading the callee's compiled body as an ASM `MethodNode` and letting
//! `MethodInliner` rewrite it into the caller: parameters become the call's temporaries (or the
//! caller locals the arguments already live in), the body's own locals move above them, every
//! `return` becomes a jump to the end of the inlined code, dead code and parameter null checks go,
//! and the body's debug information is renamed (`x$iv`) or dropped (`@InlineOnly`). This module is
//! that rewrite; the call site (`ir_emit`) evaluates the arguments and writes the result into the
//! caller's method.
//!
//! The port follows the order of kotlinc's own passes, because each one sees the previous one's
//! output: `prepareNode`, `removeFakeVariablesInitializationIfPresent`, `LocalReturnsNormalizer`,
//! dead-code removal, `LocalVariablesSorter`, `removeClosureAssertions`, `LocalVarRemapper` and
//! `processReturns`. Each expanded lambda stays bracketed by `InlineMarker.beforeInlineCall` /
//! `afterInlineCall`, for the caller's FixStack (when its class is written) to save the operand stack
//! around it.
//!
//! A `$default` bridge's mask header is expanded for the call's constant masks before the body is
//! inlined ([`expand_default_masks`]), and an omitted inline lambda parameter's default lambda is
//! inlined from its class ([`load_default_lambda`]). A lambda's non-local `return` stays a return
//! of the caller, with the inlined function's `finally` blocks copied in front of it
//! (`InternalFinallyBlockInliner`, see `finally_blocks`). Bodies on this route do not fall back to
//! the legacy byte splicer.

mod anonymous_object;
mod callee_shape;
mod class_roles;
mod default_lambda;
mod default_masks;
mod finally_blocks;
mod finally_markers;
mod functional_arguments;
pub(crate) mod inline_scopes;
mod lambda_expansion;
pub(crate) mod local_sorter;
mod name_generator;
mod object_regeneration;
mod parameters;
mod preparation;
mod reified;
mod reified_type_checks;
mod returns;
mod suspend_invoke_markers;
mod try_blocks;

#[cfg(test)]
mod tests;

use crate::jvm::method_node::{Insn, MethodNode, Node, ShapeError};
use crate::jvm::{
    bytecode_passes::coroutines::markers::is_suspend_inline_marker,
    bytecode_passes::fix_stack::{fix_stack, FixStackError},
    bytecode_passes::insn_list::EditableMethod,
    bytecode_passes::local_slots,
    bytecode_passes::temporaries,
};

pub use anonymous_object::{
    copy_sam_wrapper, copy_when_mapping, regenerate, CallSite, CallSiteSource, Regeneration,
    RegenerationError,
};
pub use callee_shape::{
    can_inline_arguments_in_place, constructs_regenerated_object, requires_empty_stack_on_entry,
    unsupported_shape, UnsupportedShape,
};
pub use class_roles::ClassRoles;
pub use default_lambda::load as load_default_lambda;
pub use default_masks::{expand as expand_default_masks, DefaultMasks, ExtractedDefaultLambda};
pub use functional_arguments::{keeps_lambda_as_value, lambda_placements};
pub use inline_scopes::InlineScopes;
pub use lambda_expansion::{Lambda, SourceLines, ValueClassCoercion};
pub use name_generator::ClassNameGenerators;
pub use object_regeneration::{AnonymousObjects, ObjectLambda, RegeneratedObject};
pub use parameters::{Binding, Parameter, Parameters};
pub use preparation::{
    inline_only_body_moves_with_its_arguments, loads_local_repeatedly, reads_local,
};
pub use reified::has_reified_markers;
pub use returns::{is_non_local_return_marker, non_local_return_marker, non_local_return_name};

/// Why a body could not be inlined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineError {
    /// The operand stack could not be followed through the body.
    Stack(ShapeError),
    /// The body returns with different return opcodes (not valid bytecode for one method).
    MixedReturns,
    /// A parameter null check is not the `aload; ldc; invokestatic` triple kotlinc writes.
    MalformedNullCheck,
    /// The body writes a captured value a regenerated object keeps in a field.
    StoreToCapturedField,
    /// An `iinc` names a parameter that lives in a caller local of another kind, or in a field.
    IncrementOfCallerValue,
    /// A reified marker did not have kotlinc's exact operation/name/call shape.
    MalformedReifiedMarker,
    /// A declaration-body finally marker has no adjacent constant depth argument.
    MalformedFinallyMarker,
    /// The selected call did not publish the substitution named by a reified marker.
    MissingReifiedArgument(String),
    /// The declaration of the enum a reified `enumEntries` reads could not be read at this call.
    UnknownEnumEntries(String),
    /// The body's data flow could not be followed (`markPlacesForInlineAndRemoveInlinable`).
    Analysis(String),
    /// An inline-call stack already present in the body could not be normalized before this body
    /// entered its caller's local-variable sorter.
    FixStack(FixStackError),
    /// The body reads an inline lambda parameter as a value rather than invoking it.
    LambdaParameterAccess,
    /// The body reads a parameter whose null check was its only use.
    UnreadParameterAccess,
    /// An `invoke` passes a lambda more or fewer arguments than it takes.
    LambdaArity,
    /// An anonymous object's `new` and constructor calls do not pair up.
    UnpairedAnonymousObject,
    /// An anonymous object the body constructs could not be regenerated for the call site.
    Regeneration(RegenerationError),
    /// `needClassReification` is still paired with a class whose methods use a reified parameter.
    UnreifiedClass,
    /// An omitted parameter's default lambda is a shape the port does not inline yet.
    DefaultLambda(&'static str),
}

/// What one call's inlining reports to its caller (kotlinc's `InliningContext`): where the body's
/// lines are mapped, which classes it names are anonymous objects, and where the ones it constructs
/// are regenerated.
pub struct InliningContext<'a> {
    pub lines: &'a mut dyn SourceLines,
    pub classes: &'a dyn ClassRoles,
    pub objects: &'a mut dyn AnonymousObjects,
    pub enum_entries: &'a mut dyn crate::jvm::reified_arguments::EnumEntriesReads,
    /// The caller method's scope numbering, under `-Xuse-inline-scopes-numbers`.
    pub scopes: Option<&'a mut InlineScopes>,
    /// Keep spliced `InlineMarker.finallyStart`/`finallyEnd` markers when inlining into an `inline`
    /// caller, so a downstream inliner can copy those `finally` blocks ahead of non-local returns.
    pub keep_finally_markers: bool,
    /// How many inline expansions the call itself sits in. Each one inlines the callee's code
    /// once more, and kotlinc suffixes the callee's own locals with one more `$iv` per level; a
    /// lambda argument names its own locals, from the code it was written in.
    pub enclosing_expansions: usize,
}

/// Rewrite `callee` into the code that replaces a call to it: kotlinc's `MethodInliner.doInline`
/// for a root call, followed by `IrInlineCodegen`'s leading `nop`.
///
/// The result starts with that `nop` and ends with the label every `return` now jumps to. Its
/// locals are the caller's: parameters are where `parameters` binds them and the body's own locals
/// sit above `frame_base` plus the temporaries. Each `invoke` of one of `lambdas` is replaced by
/// that lambda's body. The body's line numbers go through `call.lines`, the lambdas' stay as they
/// are; an `@InlineOnly` body has no lines of its own, and no local variables either.
pub fn inline(
    callee: &MethodNode,
    parameters: &Parameters,
    lambdas: &[Lambda],
    inline_only: bool,
    frame_base: u16,
    reified_arguments: &crate::jvm::reified_arguments::ReifiedArguments,
    call: InliningContext<'_>,
) -> Result<MethodNode, InlineError> {
    let InliningContext {
        lines,
        classes,
        objects,
        enum_entries,
        mut scopes,
        keep_finally_markers,
        enclosing_expansions,
    } = call;
    let mut node = callee.clone();
    reified::specialize(&mut node, reified_arguments, enum_entries)?;
    let numbered_markers = scopes.as_deref_mut().map(|scopes| {
        let own_scope = scopes.number(&mut node, false);
        inline_scopes::nested_markers(&node, own_scope)
    });
    let mut node = preparation::prepare(
        &node,
        inline_only,
        parameters,
        scopes.is_some(),
        enclosing_expansions,
    );
    default_lambda::store_captured_values(&mut node, parameters, lambdas)?;
    try_blocks::move_try_starts_to_their_first_instruction(&mut node)?;
    let mut node = preprocess_node_before_inline(node, parameters)?;
    // kotlinc's `TemporaryVariablesEliminationTransformer` ends with `removeUnusedLocalVariables`,
    // so the splice numbers the called body's slots, and the ones it hands the lambdas, from the
    // compacted body. The parameters and the captured values keep their slots, and a body with
    // suspend inline markers is left untouched.
    if !node.nodes.iter().any(is_suspend_inline_marker) {
        local_slots::compact(&mut node, &(0..parameters.args_size()).collect());
    }
    preparation::remove_fake_variable_initializations(&mut node);
    returns::normalize_local_returns(&mut node)?;
    let constructors =
        object_regeneration::regenerate_objects(&mut node, parameters, lambdas, classes, objects)?;
    let invokes = functional_arguments::mark_places(&mut node, parameters, &constructors)?;
    object_regeneration::complete_constructor_calls(&mut node, constructors)?;
    let context = lambda_expansion::Context {
        parameters,
        lambdas,
        inline_only,
        inline_markers: true,
        keep_unmarked: false,
        in_inline_function: false,
    };
    let lambda_expansion::Expanded {
        mut node,
        lambda_blocks,
        ..
    } = lambda_expansion::expand(&node, &context, invokes, &mut *lines, scopes)?;
    preparation::remove_closure_assertions(&mut node)?;
    let mut node = parameters.remap(&node, frame_base)?;
    let end = node.new_label();
    node.nodes.push(Node::Label(end));
    finally_blocks::inline_finally_blocks(&mut node, lambda_blocks)?;
    returns::process_returns(&mut node, end);
    // The declaration retains finally markers for an inliner; an `inline` caller keeps spliced
    // markers for its own downstream callers, while a non-inline caller never executes them.
    if !keep_finally_markers {
        finally_markers::remove(&mut node)?;
    }
    if let Some(markers) = numbered_markers {
        inline_scopes::map_call_site_lines(&mut node, &markers, |line| lines.map(line));
    }
    node.nodes.insert(0, Node::Insn(Insn::Op(NOP)));
    Ok(node)
}

/// kotlinc's `preprocessNodeBeforeInline` over a body about to be inlined.
///
/// `FixStackWithLabelNormalizationMethodTransformer` normalizes the inline-call stack brackets
/// already in the body: its synthetic spill accesses must reach the enclosing
/// `LocalVariablesSorter` before the body's own locals do. Brackets introduced while expanding
/// this body remain for the finished caller's FixStack pass.
///
/// `TemporaryVariablesEliminationTransformer` then folds the body's temporaries on their own, after
/// an `@InlineOnly` body lost its variable table. An unused store becomes a `pop` there, so a marker
/// `iconst_0; istore` of an inline the body called stays between a receiver's store and its load,
/// and the caller's own pass keeps that store, as it keeps `find`'s copy of `firstOrNull`'s receiver.
///
/// The body's captured values are the caller's variables, read in place: a default lambda's
/// captures stored before this pass, or a tail call's parameter writes inside a lambda, are read
/// by the caller after the body, so the pass never treats a store to one as a temporary. kotlinc's
/// bodies never write one (a lambda writes a captured `var` through its `Ref`).
fn preprocess_node_before_inline(
    node: MethodNode,
    parameters: &Parameters,
) -> Result<MethodNode, InlineError> {
    // A body already inlined into this one was preprocessed on its own, whether or not this one
    // suspends; FixStack then renumbers its locals.
    let mut node = node;
    crate::jvm::bytecode_passes::spliced_locals::preprocess_bodies_before_fix_stack(&mut node);
    let mut editable = EditableMethod::new(node);
    fix_stack(&mut editable, "fake").map_err(InlineError::FixStack)?;
    crate::jvm::bytecode_passes::coroutines::process_uninitialized_stores(&mut editable)
        .map_err(|error| InlineError::Analysis(format!("{error:?}")))?;
    let mut node = editable.finish();
    temporaries::eliminate_before_inlining(&mut node, &parameters.captured_slots());
    Ok(node)
}

/// [`preprocess_node_before_inline`] for a lambda written in the caller. kotlinc saves a stacked
/// `new`/`dup` around the lambda's inline calls there too, but regenerates the construction only in
/// the caller's own normalization, after a suspension's stack was saved, so those temporaries take
/// slots above it.
fn preprocess_lambda_before_inline(
    node: MethodNode,
    parameters: &Parameters,
) -> Result<MethodNode, InlineError> {
    // A body already inlined into this lambda was preprocessed on its own before FixStack
    // renumbers its locals, just as in `preprocess_node_before_inline`.
    let mut node = node;
    crate::jvm::bytecode_passes::spliced_locals::preprocess_bodies_before_fix_stack(&mut node);
    let mut editable = EditableMethod::new(node);
    fix_stack(&mut editable, "fake").map_err(InlineError::FixStack)?;
    let mut node = editable.finish();
    temporaries::eliminate_before_inlining(&mut node, &parameters.captured_slots());
    Ok(node)
}

const NOP: u8 = 0x00;
