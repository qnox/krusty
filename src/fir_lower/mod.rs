//! Consuming checked-FIR to common-IR lowering.
//!
//! This layer receives final semantic decisions. It never accepts parser arenas, resolver state,
//! imports, or source spellings used for lookup.

mod annotation_constructions;
mod anonymous_objects;
mod array_references;
mod arrays;
mod assertions;
mod binding_stability;
#[cfg(test)]
mod binding_stability_tests;
mod body_local_ownership;
#[cfg(feature = "trace")]
mod body_trace;
#[cfg(test)]
mod bottom_value_tests;
mod builtin_calls;
#[cfg(test)]
mod builtin_operation_tests;
#[cfg(test)]
mod call_result_tests;
#[cfg(test)]
mod call_target_tests;
mod callable_reference_adapters;
mod char_sequence_loops;
mod checked;
mod checked_arguments;
mod class_activation;
mod classifier_references;
mod companion_blocks;
mod constant_evaluation;
#[cfg(test)]
mod construction_target_tests;
mod constructors;
mod data_classes;
mod declaration_results;
mod delegated_calls;
mod delegated_properties;
mod dependency_templates;
mod elvis_chain;
#[cfg(test)]
mod entry_point_tests;
mod equals_guards;
mod erased_parameters;
mod error;
mod expect_realization;
mod expression;
mod external_delegate_calls;
mod external_references;
#[cfg(test)]
mod fact_completeness_tests;
mod floating_equality;
mod function_references;
mod function_value_conversions;
mod generics;
mod inherited_superclass_members;
mod initialization;
mod inline_body;
#[cfg(test)]
mod inline_catch_tests;
mod inline_returns;
mod inlining;
mod interface_delegation;
mod local_callables;
pub(crate) use local_callables::{
    captured_value_parameter_identity, create_lambda_expression, finalize_lambda_bodies,
    record_lambda_origin, record_lambda_provenance, LambdaBodySpec, LambdaExprSpec,
    LambdaOriginSpec,
};
mod local_delegates;
#[cfg(test)]
mod local_property_reference_tests;
mod local_property_references;
mod local_type_parameters;
mod loops;
mod member_dispatch;
mod metadata_constants;
mod module_declarations;
pub(crate) use module_declarations::{
    module_callable_record, publish_callable, publish_module_classifier,
};
mod node_positions;
mod package_declarations;
mod properties;
#[cfg(test)]
mod property_dispatch_tests;
mod property_references;
mod sam_conversions;
#[cfg(test)]
mod sam_target_tests;
mod shared_cells;
mod sink;
mod source_calls;
mod statement;
mod string_concatenation;
mod synthesized_lambda;
pub(crate) use synthesized_lambda::{
    declare_synthesized_lambda, expand_synthesized_invocation, finish_synthesized_lambda,
    release_expanded_lambda_name, SynthesizedLambdaBody, SynthesizedLambdaDeclaration,
};
mod tailrec;
mod type_operations;
mod version_wrappers;
mod when_expressions;
use when_expressions::CheckedWhen;
#[cfg(test)]
mod when_result_type_tests;
mod with_index_loops;

pub(crate) use dependency_templates::DependencyTemplateCache;
pub use dependency_templates::{DependencyInlineTemplate, DependencyInlineTemplates};
pub use error::*;
pub use sink::*;
pub(crate) use source_calls::{
    lower_plugin_binary, lower_plugin_external_call, lower_plugin_external_property_access,
    lower_plugin_module_call, lower_plugin_numeric_conversion, lower_plugin_primitive_compare,
    lower_plugin_string_plus, lower_plugin_unary, DispatchOperand, ExternalCallRequest,
    ExternalPropertyRequest, ModuleCallRequest, PluginBinaryRequest,
};

use crate::fir::{BodyOwnerId, FirBody, FirExprId, FirStatementId, ResolvedModuleIndex};
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{ExprId, IrExpr, IrFile, IrNodeOrigin, IrTypeOp};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoweredFirBody {
    pub owner: BodyOwnerId,
    pub roots: Box<[ExprId]>,
    pub defaults: Box<[(u32, ExprId)]>,
    pub result_type: Option<crate::types::Ty>,
    pub implicit_return: bool,
    pub property_storage_type: Option<crate::types::Ty>,
    pub property_delegate: Option<crate::fir::FirPropertyDelegatePlan>,
    /// Where this body put its receiver and parameters.
    pub slots: BodySlots,
    /// The block the body's root lowered from, when it is one. A callable body is its scope.
    pub root_block: Option<ExprId>,
}

/// The value slots a body assigned to the things a CALLER supplies.
///
/// `BodyLowering::value_slot` is the authority on this layout, and it has more contributors than
/// "`this`, then the parameters": captures, a local class's constructor captures and context values,
/// context parameters and an extension receiver all take slots first. A pass that REASSIGNS
/// parameters — the `tailrec` loop rewrite is the only one — must write the slots the body actually
/// read, so the lowering reports them here rather than leaving them to be derived a second time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BodySlots {
    /// The dispatch receiver's slot, for a member.
    pub dispatch_receiver: Option<u32>,
    /// The slot of the first entry of the IR function's parameter list — which includes an
    /// extension receiver, inserted at its own position, so this is that receiver's slot for an
    /// extension.
    pub first_parameter: u32,
}

fn callable_parameter_identity(
    index: &ResolvedModuleIndex,
    callable: crate::fir::CallableId,
    ordinal: u32,
    context_count: u32,
) -> Option<crate::ir::IrParameterIdentity> {
    let header = index.callable(callable)?;
    (header.shape.context_parameter_count == context_count)
        .then(|| index.callable_parameter_identity(callable, ordinal))
        .flatten()
        .map(|identity| resolved_parameter_identity(&identity))
}

pub(super) fn resolved_parameter_identity(
    identity: &crate::fir::ResolvedParameterIdentity,
) -> crate::ir::IrParameterIdentity {
    crate::ir::IrParameterIdentity::resolved(identity)
}

/// Whether `declaration` is, or belongs to, an `expect` classifier an `actual typealias`
/// actualized, or is an `expect` function or property an `actual` replaces. Common code types each
/// by its own declaration and every target realizes the actual, so nothing of the `expect` is
/// lowered. An `@OptionalExpectation` annotation without an
/// actual is no such classifier: it is lowered as declared.
pub(super) fn within_actualized_expect(
    index: &ResolvedModuleIndex,
    declaration: crate::fir::DeclarationId,
) -> bool {
    std::iter::successors(Some(declaration), |&current| {
        index.declaration_anchor(current)?.owner
    })
    .any(|current| {
        index.source_fragments().replacing_actual(current).is_some()
            || index
                .declaration_header(current)
                .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::EXPECT))
                && index.classifier_header(current).is_some_and(|classifier| {
                    index
                        .type_alias_by_identity(classifier.classifier)
                        .is_some()
                })
    })
}

/// Whether `target` is what the `actual typealias` of `expect` names.
pub(super) fn actualizes_expect(
    index: &ResolvedModuleIndex,
    expect: crate::types::TypeName,
    target: crate::types::TypeName,
) -> bool {
    index
        .type_alias_by_identity(expect)
        .is_some_and(|alias| alias.target == target)
}

/// Declarations a per-file lowering pass must visit: this source's anchors, in declaration-id
/// order, plus inline-payload declarations copied in from another source. Scanning the whole
/// module for each file was quadratic.
pub(super) fn declarations_for_lowering(
    index: &ResolvedModuleIndex,
    source: crate::fir::SourceFileId,
    inline_payload: &crate::fx_hash::HashSet<crate::fir::DeclarationId>,
) -> Vec<crate::fir::DeclarationId> {
    let mut ids = index
        .declarations_in_source(source)
        .iter()
        .copied()
        .filter(|&declaration| !within_actualized_expect(index, declaration))
        .collect::<Vec<_>>();
    if inline_payload.is_empty() {
        return ids;
    }
    for &declaration in inline_payload {
        let Some(anchor) = index.declaration_anchor(declaration) else {
            continue;
        };
        if anchor.source != source {
            ids.push(declaration);
        }
    }
    ids.sort_by_key(|declaration| declaration.raw());
    ids.dedup();
    ids
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LoweringState {
    Uncomputed,
    Computing,
    Lowered(ExprId),
}

pub fn lower_body(
    body: FirBody,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) -> Result<LoweredFirBody, FirLoweringFailure> {
    lower_body_with_context(body, index, ir, &mut FileLoweringContext::default())
}

/// What lowering one file's bodies carries from one body to the next: the realizations of the
/// body-local callables lowered so far, and the inline dependency templates asked for so far.
#[derive(Clone, Debug, Default)]
pub(crate) struct FileLoweringContext {
    realizations: HashMap<crate::fir::BodyLocalCallableDeclarationId, LocalCallableRealization>,
    dependency_templates: dependency_templates::DependencyTemplateCache,
}

pub(crate) fn lower_body_with_context(
    body: FirBody,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    local_callables: &mut FileLoweringContext,
) -> Result<LoweredFirBody, FirLoweringFailure> {
    let owner = body.owner();
    // A default value kept for an override is checked in the file that declares the default: its
    // line count is that file's, and the file lowered here keeps its own.
    if !body.is_default_fragment() {
        ir.source_line_count = ir.source_line_count.max(body.source_line_count());
    }
    local_callables::record_lifting_sites(&body, index, ir)?;
    interface_delegation::record_delegate_calls(&body, ir);
    #[cfg(feature = "trace")]
    body_trace::trace_checked_body(&body, index);
    let declaration = crate::fir::DeclarationId::from_raw(owner.raw());
    let enclosing_classifier = index
        .enclosing_classifier(declaration)
        .map(|classifier| classifier.classifier);
    let has_dispatch_receiver = enclosing_classifier.is_some();
    let first_expression = ir.exprs.len();
    let mut lowering = BodyLowering::new(
        &body,
        index,
        ir,
        has_dispatch_receiver,
        BodyScopes {
            capture_slots: HashMap::default(),
            local_callable_scopes: vec![HashMap::default()],
            published_local_callables: local_callables.realizations.clone(),
        },
        &mut local_callables.dependency_templates,
    );
    // A `const val` initializer is evaluated by kotlinc's frontend, which renders every constant
    // as text on every target and folds NaN results.
    if index
        .declaration_header(declaration)
        .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::CONST))
    {
        lowering.constants = constant_evaluation::ConstantEvaluation::for_const_initializer();
    }
    let root_is_default = body.is_default_fragment();
    lowering.expansion_enclosure = root_enclosure(index, lowering.ir, declaration)?;
    lowering.allows_empty_inline_caller_name = matches!(
        lowering.expansion_enclosure,
        Some(
            crate::ir::IrEnclosure::Constructor { .. }
                | crate::ir::IrEnclosure::File
                | crate::ir::IrEnclosure::ClassInitializer(_)
                | crate::ir::IrEnclosure::Classifier(_)
                | crate::ir::IrEnclosure::PropertyAccessor { .. }
        )
    );
    lowering.inline_declaration = index
        .declaration_header(declaration)
        .filter(|header| header.flags.has(crate::fir::DeclarationFlags::INLINE))
        .map(|header| crate::ir::IrInlineDeclaration {
            declaration,
            visibility: header.visibility,
        });
    if lowering.inline_declaration.is_some() {
        lowering.inline_parameter_values =
            source_calls::InlineParameterValues::of_inline_function(&body);
    }
    if root_is_default {
        lowering.enclosure = default_enclosure(lowering.expansion_enclosure);
    } else {
        lowering.enclosure = lowering.expansion_enclosure;
    }
    lowering.prepare_local_delegate_plans()?;
    lowering.prepare_local_functions()?;
    lowering.realize_local_functions()?;
    lowering.in_default_argument = true;
    if !root_is_default && !body.default_values().is_empty() {
        lowering.enclosure = default_enclosure(lowering.expansion_enclosure);
    }
    let defaults = body
        .default_values()
        .iter()
        .map(|default| {
            let target = default.ty.get();
            let source = body
                .expr(default.value)
                .ok_or(FirLoweringFailure::MissingExpression(default.value))?
                .ty
                .get();
            let value = lowering.expression(default.value)?;
            // A checked default is consumed at its declaration parameter boundary. Preserve that
            // already-proven implicit conversion in common IR whenever the expression's own type
            // is narrower or differently represented; target backends then realize the conversion
            // without rediscovering assignability. In particular, a companion singleton whose
            // class implements the parameter interface remains a singleton read followed by an
            // ordinary conversion to the parameter type.
            let value = if source != target {
                let converted = lowering.ir.add_expr(IrExpr::type_op(
                    IrTypeOp::ImplicitCoercion,
                    value,
                    target,
                ));
                lowering.ir.copy_position(value, converted);
                lowering.ir.copy_inline_copy_mark(value, converted);
                lowering.ir.set_logical_type(converted, target);
                converted
            } else {
                value
            };
            Ok((default.parameter, value))
        })
        .collect::<Result<Vec<_>, FirLoweringFailure>>()?;
    lowering.enclosure = if root_is_default {
        default_enclosure(lowering.expansion_enclosure)
    } else {
        lowering.expansion_enclosure
    };
    lowering.in_default_argument = root_is_default;
    let mut roots = lowering.equality_bound_prologue(declaration)?;
    for root in body.roots().iter().copied() {
        let lowered = lowering.statement(root)?;
        // A destructuring declaration lowers to several declarations in the surrounding lexical
        // scope. `IrExpr::Block` deliberately scopes its locals, so retaining the wrapper would
        // make the component locals disappear before the following source statement. Flatten only
        // this checked statement form at the callable-root boundary; expression blocks and control
        // flow blocks keep their ordinary lexical scope.
        if matches!(
            body.statement(root).map(|statement| &statement.kind),
            Some(crate::fir::FirStatementKind::Destructure { .. })
        ) {
            let crate::ir::IrExpr::Block { stmts, value: None } = lowering.ir.expr(lowered) else {
                return Err(FirLoweringFailure::MalformedDestructureLowering {
                    origin: body
                        .statement(root)
                        .expect("a FIR root must be a statement")
                        .origin,
                });
            };
            let stmts = stmts.clone();
            if let (Some(&first), Some(line)) = (stmts.first(), lowering.ir.statement_line(lowered))
            {
                lowering.ir.set_statement_line(first, line);
            }
            roots.extend(stmts.iter().copied());
        } else {
            roots.push(lowered);
        }
    }
    lowering.settle_body_positions();
    let lowered = LoweredFirBody {
        owner,
        roots: roots.into_boxed_slice(),
        defaults: defaults.into_boxed_slice(),
        result_type: body.result_type().map(crate::fir::ResolvedTy::get),
        implicit_return: body.has_implicit_return(),
        property_storage_type: body
            .property_storage_type()
            .map(crate::fir::ResolvedTy::get),
        property_delegate: body.property_delegate().cloned(),
        slots: lowering.body_slots(),
        root_block: lowering.lowered_root_block,
    };
    local_callables.realizations = lowering.published_local_callables;
    if let Some(classifier) = enclosing_classifier {
        for raw in first_expression..lowering.ir.exprs.len() {
            lowering
                .ir
                .expression_owners
                .insert(raw as ExprId, classifier);
        }
    }
    Ok(lowered)
}

/// A later link of an elvis chain `a ?: b ?: c`, which kotlinc folds into one `when`.
#[derive(Clone, Copy)]
struct ElvisChainLink {
    /// The line the chain starts on.
    start: u32,
    /// Whether this link's left operand is the right side of a chain that starts on a safe call.
    /// `JvmSafeCallChainFoldingLowering` inlines such a safe call's branches into the chain when
    /// its selected result is not nullable; a safe call further along the chain stays a value the
    /// chain tests.
    follows_safe_call_head: bool,
}

struct BodyLowering<'a> {
    body: &'a FirBody,
    /// Constant values of this body's operations, folded as kotlinc's `ConstEvaluationLowering`
    /// folds them.
    constants: constant_evaluation::ConstantEvaluation,
    index: &'a ResolvedModuleIndex,
    ir: &'a mut IrFile,
    expression_states: Vec<LoweringState>,
    statement_states: Vec<LoweringState>,
    next_temporary: u32,
    has_dispatch_receiver: bool,
    context_parameter_count: u32,
    context_value_count: u32,
    context_value_ordinals: Vec<u32>,
    has_extension_receiver: bool,
    /// Where the lifted capture parameters start: after the context parameters and extension
    /// receiver of a local function, which take the leading slots (see
    /// [`crate::fir::FirBody::capture_parameter_start`]), and at zero for every other body.
    capture_start: u32,
    capture_count: u32,
    class_constructor_capture_count: u32,
    class_constructor_context_count: u32,
    capture_slots: HashMap<(u32, crate::fir::FirCaptureSource), CaptureSlot>,
    /// The reads this body lowered that yield an inline function's `crossinline` parameter, by
    /// that parameter's slot in the function declaring it. Recorded where each read is produced,
    /// so an argument keeps its provenance however an inline expansion stages it.
    crossinline_reads: HashMap<ExprId, u32>,
    implicit_receiver_capture_slots: Vec<(crate::fir::FirImplicitReceiverCapture, u32)>,
    direct_inlined_lambdas: HashSet<FirExprId>,
    shared_locals: HashMap<crate::fir::LocalValueId, crate::fir::ResolvedTy>,
    /// Checked source-binding reassignment facts, inventoried before expression lowering so every
    /// declaration form has the same answer independent of lowering order.
    binding_stability: HashMap<crate::fir::LocalValueId, crate::ir::IrBindingStability>,
    local_class_captures: HashMap<crate::types::TypeName, Vec<(ExprId, crate::types::Ty)>>,
    local_callable_scopes: Vec<HashMap<crate::fir::LocalCallableId, LocalCallableRealization>>,
    published_local_callables:
        HashMap<crate::fir::BodyLocalCallableDeclarationId, LocalCallableRealization>,
    /// The inline dependency templates this file's calls expand.
    dependency_templates: &'a mut dependency_templates::DependencyTemplateCache,
    control_path: Vec<crate::fir::LocalCallableId>,
    /// Nesting depth of the recursive expression funnel, used to decide when to re-check the
    /// remaining stack. See [`BodyLowering::expression`].
    expression_depth: u32,
    /// The chain whose next link is being lowered. kotlinc folds `a ?: b ?: c` into one chain, so
    /// every later link declares its temporary at the chain's start.
    elvis_chain_start: Option<ElvisChainLink>,
    /// The executable scope the classes this body declares or generates belong to.
    enclosure: Option<crate::ir::IrEnclosure>,
    /// The declaration whose body or default fragment contains an inline expansion. Unlike
    /// `enclosure`, this retains a default fragment's lexical callable/constructor identity.
    expansion_enclosure: Option<crate::ir::IrEnclosure>,
    /// A checked nameless root context, inherited through source lambdas but not named local
    /// functions. Such a lambda legitimately has no source caller-name segment for inline copies.
    allows_empty_inline_caller_name: bool,
    /// Checked source inline declaration whose body copies this nested callable and its locals.
    inline_declaration: Option<crate::ir::IrInlineDeclaration>,
    /// The values of this body that hold an inline parameter of that declaration.
    inline_parameter_values: source_calls::InlineParameterValues,
    declaration_lambda: Option<crate::ir::FunId>,
    /// Whether the expression currently being lowered belongs to a default-argument fragment.
    in_default_argument: bool,
    /// Interface-delegation field initializers run after `super(...)`, once `this` and `this$0`
    /// are initialized.
    in_interface_delegation_initializer: bool,
    /// The checked block this body's root evaluates, when it is one, and the block it lowered to.
    /// A callable body publishes the lowered block as its own scope (see
    /// [`crate::ir::IrFile::callable_scopes`]).
    root_block: Option<FirExprId>,
    lowered_root_block: Option<ExprId>,
    /// The call each `{ val t = operand…; call(t…) }` block this body built evaluates once its
    /// stored operands are bound, recorded when the block is created.
    operand_bound_calls: HashMap<ExprId, ExprId>,
    /// The first node this body built. Every node from here on is this body's.
    first_expression: usize,
    /// The lambda literal about to be lowered for a functional interface whose method returns
    /// `Unit`: its implementation returns nothing, as the interface method does, rather than the
    /// `Unit` value a function type's `invoke` returns.
    unit_method_lambda: Option<FirExprId>,
    /// Unnamed compiler temporaries whose constant initializers fold into their reads.
    folded_constant_temporaries: HashMap<crate::fir::LocalValueId, ExprId>,
    /// Statement identities of those folded temporaries, omitted from their enclosing block.
    folded_temporary_statements: HashSet<FirStatementId>,
}

/// The block a body's executable root evaluates, through the implicit conversions checking put on
/// its result (a lambda's `Unit` coercion). A secondary constructor owns a leading delegation
/// statement in addition to that executable root; the delegation is its entry contract, not a
/// lexical scope boundary for the following body.
fn root_scope_block(body: &FirBody) -> Option<FirExprId> {
    let mut roots = body.roots();
    if roots
        .first()
        .and_then(|root| body.statement(*root))
        .is_some_and(|statement| {
            matches!(
                &statement.kind,
                crate::fir::FirStatementKind::ConstructorDelegation(_)
            )
        })
    {
        roots = &roots[1..];
    }
    let [root] = roots else {
        return None;
    };
    let crate::fir::FirStatementKind::Expression(mut expression) = body.statement(*root)?.kind
    else {
        return None;
    };
    loop {
        match &body.expr(expression)?.kind {
            crate::fir::FirExprKind::ImplicitConversion { value, .. } => expression = *value,
            // An expression body made from `when (val subject = value)` evaluates the subject's
            // own block. That nested block is not the callable's root lexical scope.
            crate::fir::FirExprKind::Block {
                statements,
                result: Some(result),
            } if is_declared_when_subject_block(body, statements, *result) => {
                return None;
            }
            crate::fir::FirExprKind::Block { .. } => return Some(expression),
            _ => return None,
        }
    }
}

fn is_declared_when_subject_block(
    body: &FirBody,
    statements: &[FirStatementId],
    result: FirExprId,
) -> bool {
    let [statement] = statements else {
        return false;
    };
    let Some(crate::fir::FirStatementKind::Local { target, .. }) =
        body.statement(*statement).map(|statement| &statement.kind)
    else {
        return false;
    };
    matches!(
        body.expr(result).map(|result| &result.kind),
        Some(crate::fir::FirExprKind::When {
            subject_variable: Some(subject),
            ..
        }) if subject == target
    )
}

/// The declaration whose executable scope owns a root body or default-argument fragment.
pub(super) fn root_enclosure(
    index: &ResolvedModuleIndex,
    ir: &IrFile,
    declaration: crate::fir::DeclarationId,
) -> Result<Option<crate::ir::IrEnclosure>, FirLoweringFailure> {
    use crate::fir::DeclarationKind;
    let classifier = || initialized_class(index, ir, declaration);
    let Some(anchor) = index.declaration_anchor(declaration) else {
        return Ok(None);
    };
    Ok(match anchor.kind {
        DeclarationKind::Function => index
            .callable_for_declaration(declaration)
            .and_then(|callable| ir.checked_callable_functions.get(&callable.id))
            .map(|&function| crate::ir::IrEnclosure::Function(function)),
        DeclarationKind::Property => Some(
            classifier().map_or(crate::ir::IrEnclosure::File, |classifier| {
                crate::ir::IrEnclosure::ClassInitializer(classifier)
            }),
        ),
        DeclarationKind::Accessor => {
            let Some(property_declaration) = anchor.owner else {
                return Ok(None);
            };
            let Some(property) = index.property_for_declaration(property_declaration) else {
                return Ok(None);
            };
            match anchor.sibling {
                0 => Some(crate::ir::IrEnclosure::PropertyAccessor {
                    property,
                    setter: false,
                }),
                1 => Some(crate::ir::IrEnclosure::PropertyAccessor {
                    property,
                    setter: true,
                }),
                _ => None,
            }
        }
        DeclarationKind::Constructor => {
            classifier().map(|class| crate::ir::IrEnclosure::Constructor {
                class,
                ordinal: anchor.sibling,
            })
        }
        DeclarationKind::Initializer => classifier().map(crate::ir::IrEnclosure::ClassInitializer),
        DeclarationKind::EnumEntry => {
            if index.enum_entry_has_body(declaration) {
                let class = ir
                    .checked_enum_entry_classes
                    .get(&declaration)
                    .copied()
                    .ok_or(FirLoweringFailure::MissingEnumEntryClass(declaration))?;
                Some(crate::ir::IrEnclosure::Constructor { class, ordinal: 0 })
            } else {
                anchor
                    .owner
                    .and_then(|owner| initialized_class(index, ir, owner))
                    .map(crate::ir::IrEnclosure::Classifier)
            }
        }
        _ => None,
    })
}

fn default_enclosure(enclosure: Option<crate::ir::IrEnclosure>) -> Option<crate::ir::IrEnclosure> {
    match enclosure {
        Some(crate::ir::IrEnclosure::Function(function)) => {
            Some(crate::ir::IrEnclosure::DefaultFunction(function))
        }
        Some(crate::ir::IrEnclosure::Constructor { class, ordinal }) => {
            Some(crate::ir::IrEnclosure::DefaultConstructor { class, ordinal })
        }
        other => other,
    }
}

/// The class whose initialization runs `declaration`: the nearest classifier declaring it, or the
/// class an enum entry with a body compiles to, which initializes what that body declares.
fn initialized_class(
    index: &ResolvedModuleIndex,
    ir: &IrFile,
    declaration: crate::fir::DeclarationId,
) -> Option<crate::ir::ClassId> {
    let mut current = declaration;
    let class = loop {
        let anchor = index.declaration_anchor(current)?;
        if anchor.kind == crate::fir::DeclarationKind::EnumEntry {
            return ir.checked_enum_entry_classes.get(&current).copied();
        }
        if let Some(classifier) = index.classifier_header(current) {
            break classifier.classifier;
        }
        current = anchor.owner?;
    };
    ir.class_id_by_name(class)
}

#[derive(Clone, Debug)]
pub(crate) struct LocalCallableRealization {
    function: crate::ir::FunId,
    suspend: bool,
    owner: Option<crate::types::TypeName>,
    source_name: Box<str>,
    captures: Vec<crate::fir::FirCapture>,
    implicit_receiver_captures: Vec<crate::fir::FirImplicitReceiverCapture>,
    /// The physical order of `captures` and `implicit_receiver_captures`.
    capture_parameters: Vec<crate::fir::FirCaptureParameter>,
    /// The physical position of the first capture (see
    /// [`crate::fir::FirBody::capture_parameter_start`]).
    capture_start: u32,
    context_parameter_count: u32,
    has_extension_receiver: bool,
    /// The type parameters the callable's closure captures (see `local_type_parameters`).
    captured_type_parameters: Box<[crate::types::Ty]>,
}

impl LocalCallableRealization {
    fn capture_count(&self) -> usize {
        self.captures.len() + self.implicit_receiver_captures.len()
    }

    /// One item per capture, given as the values then the receivers, in physical order.
    fn in_capture_order<T>(&self, items: Vec<T>) -> Vec<T> {
        in_capture_order(&self.capture_parameters, items, self.captures.len())
    }

    /// The physical position of the logical parameter `logical`: the callable's own context
    /// parameters, extension receiver and value parameters, which the captures interrupt.
    fn physical_parameter(&self, logical: usize) -> usize {
        lifted_physical_parameter(self.capture_start as usize, self.capture_count(), logical)
    }

    /// The physical parameter list of a call whose captures are `captures`, in physical order,
    /// and whose logical arguments are `logical`.
    fn physical_arguments<T>(&self, captures: Vec<T>, logical: Vec<T>) -> Vec<T> {
        with_lifted_captures(self.capture_start as usize, captures, logical)
    }

    /// The callable's logical parameters among its `physical` ones.
    fn logical_parameters<T: Copy>(&self, physical: &[T]) -> Vec<T> {
        let start = self.capture_start as usize;
        physical[..start]
            .iter()
            .chain(&physical[start + self.capture_count()..])
            .copied()
            .collect()
    }
}

/// See [`LocalCallableRealization::physical_parameter`].
fn lifted_physical_parameter(capture_start: usize, captures: usize, logical: usize) -> usize {
    if logical < capture_start {
        logical
    } else {
        logical + captures
    }
}

/// `logical`, a lifted callable's own parameters, with `captures` placed at `capture_start`.
fn with_lifted_captures<T>(capture_start: usize, captures: Vec<T>, logical: Vec<T>) -> Vec<T> {
    let mut logical = logical.into_iter();
    let mut physical = logical.by_ref().take(capture_start).collect::<Vec<_>>();
    physical.extend(captures);
    physical.extend(logical);
    physical
}

/// `items`, a lifted callable's captures given as its `values` captured values then its captured
/// receivers, placed in the physical `order`.
fn in_capture_order<T>(
    order: &[crate::fir::FirCaptureParameter],
    items: Vec<T>,
    values: usize,
) -> Vec<T> {
    let mut items = items.into_iter().map(Some).collect::<Vec<_>>();
    order
        .iter()
        .map(|parameter| {
            let at = match *parameter {
                crate::fir::FirCaptureParameter::Value(ordinal) => ordinal as usize,
                crate::fir::FirCaptureParameter::Receiver(ordinal) => values + ordinal as usize,
            };
            items[at]
                .take()
                .expect("a capture order names each capture once")
        })
        .collect()
}

#[derive(Clone, Debug)]
struct CaptureSlot {
    slot: u32,
    ty: crate::fir::ResolvedTy,
    shared_cell: bool,
    /// The capture belongs to a directly-inlined lambda whose enclosing body kept this mutable
    /// binding out of a shared cell, so writes update `slot` directly instead of `Ref$*`.
    direct_mutable: bool,
    /// The captured declaration is a `val` or a parameter, which no code can reassign.
    stable: bool,
    /// When the captured declaration is a `crossinline` parameter: its value slot in the inline
    /// function that declares it.
    crossinline_parameter: Option<u32>,
    /// The captured declaration as the callable that supplies this slot named and classified it.
    /// A callable nested deeper captures the same value through this slot, and names it the same.
    declared: CapturedDeclaration,
}

#[derive(Clone, Debug)]
struct CapturedDeclaration {
    name: Option<String>,
    declaration: crate::ir::IrCapturedDeclaration,
}

/// The captures and local callables a body is lowered within: its own capture slots, the local
/// callables of each enclosing scope, and those the file has published so far.
struct BodyScopes {
    capture_slots: HashMap<(u32, crate::fir::FirCaptureSource), CaptureSlot>,
    local_callable_scopes: Vec<HashMap<crate::fir::LocalCallableId, LocalCallableRealization>>,
    published_local_callables:
        HashMap<crate::fir::BodyLocalCallableDeclarationId, LocalCallableRealization>,
}

impl<'a> BodyLowering<'a> {
    fn new(
        body: &'a FirBody,
        index: &'a ResolvedModuleIndex,
        ir: &'a mut IrFile,
        has_dispatch_receiver: bool,
        scopes: BodyScopes,
        dependency_templates: &'a mut dependency_templates::DependencyTemplateCache,
    ) -> Self {
        let BodyScopes {
            capture_slots,
            local_callable_scopes,
            published_local_callables,
        } = scopes;
        let first_expression = ir.exprs.len();
        let direct_inlined_lambdas = shared_cells::direct_inlined_lambdas(body);
        let shared_locals = shared_cells::shared_locals_for_body(body, &direct_inlined_lambdas);
        let context_parameter_count = u32::try_from(body.context_receiver_types().len())
            .expect("too many FIR context parameters");
        let context_value_count = body.context_value_count();
        let context_value_ordinals = body
            .context_parameter_kinds()
            .iter()
            .enumerate()
            .filter(|(_, kind)| **kind == crate::types::ContextParameterKind::Named)
            .map(|(ordinal, _)| u32::try_from(ordinal).expect("too many FIR context parameters"))
            .collect::<Vec<_>>();
        let unbound_context_count = context_parameter_count
            .checked_sub(context_value_count)
            .expect("FIR context values exceed context receivers");
        let has_extension_receiver = body.receiver_type().is_some();
        let capture_count =
            u32::try_from(body.captures().len() + body.implicit_receiver_captures().len())
                .expect("too many FIR captures");
        let implicit_receiver_capture_slots = body
            .implicit_receiver_captures()
            .iter()
            .enumerate()
            .map(|(ordinal, capture)| (capture.clone(), body.receiver_capture_position(ordinal)))
            .collect();
        let class_constructor_capture_count = body.constructor_capture_parameter_count();
        let class_constructor_context_count = body.constructor_context_parameter_count();
        let value_slot_count = body
            .local_value_count()
            .checked_add(capture_count)
            .and_then(|count| count.checked_add(class_constructor_capture_count))
            .and_then(|count| count.checked_add(class_constructor_context_count))
            .and_then(|count| count.checked_add(u32::from(has_dispatch_receiver)))
            .and_then(|count| count.checked_add(unbound_context_count))
            .and_then(|count| count.checked_add(u32::from(has_extension_receiver)))
            .and_then(|count| count.checked_add(body.forwarded_super_argument_count()))
            .expect("too many FIR value slots");
        Self {
            constants: constant_evaluation::ConstantEvaluation::for_body(ir),
            expression_states: vec![LoweringState::Uncomputed; body.expression_count()],
            statement_states: vec![LoweringState::Uncomputed; body.statement_count()],
            body,
            index,
            ir,
            next_temporary: value_slot_count,
            has_dispatch_receiver,
            context_parameter_count,
            context_value_count,
            context_value_ordinals,
            has_extension_receiver,
            capture_start: body.capture_parameter_start(),
            capture_count,
            class_constructor_capture_count,
            class_constructor_context_count,
            capture_slots,
            crossinline_reads: HashMap::default(),
            implicit_receiver_capture_slots,
            direct_inlined_lambdas,
            shared_locals,
            binding_stability: binding_stability::inventory(body),
            local_class_captures: HashMap::default(),
            local_callable_scopes,
            published_local_callables,
            dependency_templates,
            control_path: Vec::new(),
            enclosure: None,
            expansion_enclosure: None,
            allows_empty_inline_caller_name: false,
            inline_declaration: None,
            inline_parameter_values: Default::default(),
            declaration_lambda: None,
            in_default_argument: body.is_default_fragment(),
            in_interface_delegation_initializer: false,
            expression_depth: 0,
            elvis_chain_start: None,
            root_block: root_scope_block(body),
            lowered_root_block: None,
            operand_bound_calls: HashMap::default(),
            first_expression,
            unit_method_lambda: None,
            folded_constant_temporaries: HashMap::default(),
            folded_temporary_statements: HashSet::default(),
        }
    }

    fn control_label(
        &self,
        target_depth: u32,
        target: crate::fir::ControlTargetId,
    ) -> Result<String, FirLoweringFailure> {
        let target_depth = usize::try_from(target_depth).map_err(|_| {
            FirLoweringFailure::MissingControlTarget {
                target,
                target_depth,
            }
        })?;
        let path_len = self.control_path.len();
        let keep =
            path_len
                .checked_sub(target_depth)
                .ok_or(FirLoweringFailure::MissingControlTarget {
                    target,
                    target_depth: u32::try_from(target_depth).unwrap_or(u32::MAX),
                })?;
        let mut label = format!("$fir_control_{}", self.body.owner().raw());
        for callable in &self.control_path[..keep] {
            label.push('_');
            label.push_str(&callable.raw().to_string());
        }
        label.push('_');
        label.push_str(&target.raw().to_string());
        Ok(label)
    }

    fn shared_local_type(&self, value: crate::fir::LocalValueId) -> Option<crate::fir::ResolvedTy> {
        self.shared_locals.get(&value).copied()
    }

    fn expression_state(&self, expression: FirExprId) -> Option<LoweringState> {
        self.expression_states
            .get(expression.raw() as usize)
            .copied()
    }

    fn set_expression_state(&mut self, expression: FirExprId, state: LoweringState) {
        self.expression_states[expression.raw() as usize] = state;
    }

    fn statement_state(&self, statement: FirStatementId) -> Option<LoweringState> {
        self.statement_states.get(statement.raw() as usize).copied()
    }

    fn set_statement_state(&mut self, statement: FirStatementId, state: LoweringState) {
        self.statement_states[statement.raw() as usize] = state;
    }

    fn allocate_temporary(&mut self) -> u32 {
        let temporary = self.next_temporary;
        self.next_temporary = self
            .next_temporary
            .checked_add(1)
            .expect("too many FIR lowering temporaries");
        temporary
    }

    /// Declare a temporary holding `value`, as fir2ir's `createTemporaryVariable` does: the
    /// variable is built at its initializer's offsets, so it states the line `value` starts on.
    fn value_temporary(&mut self, value: ExprId, ty: crate::types::Ty) -> (ExprId, u32) {
        let temporary = self.allocate_temporary();
        let declaration = self.ir.add_expr(IrExpr::Variable {
            index: temporary,
            ty,
            init: Some(value),
            named: false,
        });
        self.ir
            .settle_positions_of(declaration as usize..declaration as usize + 1, value);
        (declaration, temporary)
    }

    /// Attach a generated static helper to the class that lexically owns this checked FIR body.
    /// The body carries the stable declaration identity; callers never recover ownership from a
    /// generated function name or from the source expression that happens to reference it.
    fn attach_generated_static_to_lexical_class(&mut self, function: crate::ir::FunId) {
        let Some(owner) = self.body.lexical_class_owner() else {
            return;
        };
        let Some(class) = self
            .ir
            .checked_classifier_classes
            .get(&owner)
            .or_else(|| self.ir.checked_enum_entry_classes.get(&owner))
            .copied()
        else {
            return;
        };
        if !self.ir.classes[class as usize].methods.contains(&function) {
            self.ir.classes[class as usize].methods.push(function);
            self.ir.note_class_method(class, function);
        }
        let owner = self.ir.classes[class as usize].fq_name_id();
        self.ir.class_static_local_functions.insert(function, owner);
    }

    fn value_slot(&self, value: crate::fir::LocalValueId) -> u32 {
        if value.raw() < self.context_value_count {
            return self.context_parameter_start()
                + self.context_value_ordinals[value.raw() as usize];
        }
        self.capture_count
            + self.class_constructor_capture_count
            + self.class_constructor_context_count
            + u32::from(self.has_dispatch_receiver)
            + self.context_parameter_count
            + u32::from(self.has_extension_receiver)
            + value.raw()
            - self.context_value_count
    }

    /// The slot of this body's first context parameter, which its extension receiver follows. A
    /// local function's own receivers lead its captures; every other body's follow them, its
    /// dispatch receiver and a local class's constructor prefix.
    fn context_parameter_start(&self) -> u32 {
        if self.capture_start != 0 {
            return 0;
        }
        self.capture_count
            + u32::from(self.has_dispatch_receiver)
            + self.class_constructor_capture_count
            + self.class_constructor_context_count
    }

    fn implicit_receiver_slot(&self, current: bool, depth: u32) -> Option<u32> {
        let mut receivers = self.receiver_slots();
        if current {
            receivers.next()
        } else {
            receivers.nth(depth as usize)
        }
    }

    /// The slots of this body's own implicit receivers, innermost first: the extension receiver,
    /// the context receivers, then the dispatch receiver.
    fn receiver_slots(&self) -> impl Iterator<Item = u32> + '_ {
        let context_start = self.context_parameter_start();
        let extension = self
            .has_extension_receiver
            .then_some(context_start + self.context_parameter_count);
        let dispatch = self.dispatch_receiver_slot();
        extension
            .into_iter()
            .chain(
                (0..self.context_parameter_count)
                    .filter(|ordinal| !self.context_value_ordinals.contains(ordinal))
                    .rev()
                    .map(move |ordinal| context_start + ordinal),
            )
            .chain(dispatch)
    }

    fn implicit_receiver_capture_slot(
        &self,
        enclosing_depth: u32,
        current: bool,
        depth: u32,
        path: &[crate::fir::DeclarationId],
    ) -> Option<u32> {
        self.implicit_receiver_capture_slots
            .iter()
            .find_map(|(capture, slot)| {
                (capture.enclosing_depth == enclosing_depth
                    && capture.current == current
                    && capture.depth == depth
                    && capture.path.as_ref() == path)
                    .then_some(*slot)
            })
    }

    fn dispatch_receiver_slot(&self) -> Option<u32> {
        self.has_dispatch_receiver.then_some(self.capture_count)
    }

    /// The slots a caller's values occupy — see [`BodySlots`].
    fn body_slots(&self) -> BodySlots {
        BodySlots {
            dispatch_receiver: self.dispatch_receiver_slot(),
            first_parameter: self.capture_count
                + self.class_constructor_capture_count
                + self.class_constructor_context_count
                + u32::from(self.has_dispatch_receiver),
        }
    }

    fn record_expression_origins(
        &mut self,
        first: usize,
        root: ExprId,
        cause: crate::fir::OriginId,
    ) {
        let generated_kind = if self.body.is_plugin_operand_origin(cause) {
            crate::fir::SyntheticOriginKind::PluginOperand
        } else {
            crate::fir::SyntheticOriginKind::GeneratedControlFlow
        };
        for raw in first..self.ir.exprs.len() {
            let expression = u32::try_from(raw).expect("too many common IR expressions");
            self.ir
                .fir_origins
                .entry(expression)
                .or_insert(IrNodeOrigin::Synthetic {
                    cause,
                    kind: generated_kind,
                });
        }
        // A statement whose root is an expression that ends an inlined call (`d.code;`), a
        // directly invoked lambda/reference, or a plugin-synthesized operand keeps that provenance.
        if !matches!(
            self.ir.fir_origins.get(&root),
            Some(IrNodeOrigin::Synthetic {
                kind: crate::fir::SyntheticOriginKind::InlinedCall
                    | crate::fir::SyntheticOriginKind::DirectInvokeBlock
                    | crate::fir::SyntheticOriginKind::PluginOperand,
                ..
            })
        ) {
            let root_origin = if self.body.is_plugin_operand_origin(cause) {
                IrNodeOrigin::Synthetic {
                    cause,
                    kind: crate::fir::SyntheticOriginKind::PluginOperand,
                }
            } else {
                IrNodeOrigin::Fir(cause)
            };
            self.ir.fir_origins.insert(root, root_origin);
        }
    }
}

/// Mechanical lowering of checker-selected captured-receiver provenance. Both lifted callables
/// and local-class constructor captures use this exact cross-phase contract.
fn lower_captured_receiver(
    receiver: &crate::fir::FirCapturedReceiver,
) -> crate::ir::IrCapturedReceiver {
    match receiver {
        crate::fir::FirCapturedReceiver::Enclosing { classifier, owner } => {
            crate::ir::IrCapturedReceiver::Enclosing {
                classifier: *classifier,
                owner: *owner,
            }
        }
        crate::fir::FirCapturedReceiver::Callable { label, owner } => {
            crate::ir::IrCapturedReceiver::Callable {
                label: label.clone(),
                owner: *owner,
            }
        }
        crate::fir::FirCapturedReceiver::Lambda(label) => {
            crate::ir::IrCapturedReceiver::Lambda(label.clone())
        }
        crate::fir::FirCapturedReceiver::SuspendLambda(label) => {
            crate::ir::IrCapturedReceiver::SuspendLambda(label.clone())
        }
        crate::fir::FirCapturedReceiver::Context { kind, types, index } => {
            crate::ir::IrCapturedReceiver::Context {
                kind: *kind,
                types: types.iter().map(|ty| ty.get()).collect(),
                index: *index,
            }
        }
    }
}

/// How a callable's body is returned, beyond its checked result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CallableBodyShape {
    /// The body's `Unit` result is a value the callable returns.
    pub(super) unit_as_value: bool,
    /// The body is a lambda's, which completes a `Nothing` tail without a result.
    pub(super) lambda_body: bool,
}

impl CallableBodyShape {
    /// A declared or local function, which returns the value its body produces.
    pub(super) const DECLARED: Self = Self {
        unit_as_value: false,
        lambda_body: false,
    };
}

/// The source line an implicit `Unit` return carries, which depends on the body's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UnitReturnLine {
    /// A lambda falls off its closing `}` on this line. kotlinc's
    /// `setExtraLineNumberForVoidReturningFunction` marks it before the `Unit` the lambda returns.
    ClosingBrace(u32),
    /// An expression body `= expression`. fir2ir's `ExpressionBodyTransformer` builds the return
    /// at the expression's end offset, so the return instruction carries the expression's END
    /// line once its value has been evaluated.
    ExpressionEnd,
}

/// The line an expression body's implicit return carries: fir2ir's `ExpressionBodyTransformer`
/// builds that return at the expression's end offset, for a function and an accessor alike.
///
/// A block's value is what returns: a lambda body's block ends at its closing `}`, which kotlinc
/// does not mark for the value it returns. The innermost value that records an end line gives it.
/// A same-module inline expansion is different: its outer region carries the call expression's
/// end, while its nested values retain declaration/lambda ends for SMAP. The caller's generated
/// return belongs to that call expression, so keep the region's end.
pub(super) fn implicit_return_end(ir: &IrFile, value: ExprId) -> Option<u32> {
    let mut end = ir.end_line(value);
    // The outermost inline expansion owns the call's end line. A region nested inside it, and the
    // value that region returns, keep their own ends for SMAP and do not replace the call.
    // `suspendCoroutineUninterceptedOrReturn` is an inline call too, whose block is its body.
    let is_inline_call = |expression| {
        ir.inline_regions.contains(&expression)
            || ir.is_unintercepted_suspension(expression)
            || matches!(
                ir.fir_origins.get(&expression),
                Some(crate::ir::IrNodeOrigin::Synthetic {
                    kind: crate::fir::SyntheticOriginKind::DirectInvokeBlock,
                    ..
                })
            )
    };
    let mut inline_call_end = is_inline_call(value);
    let mut returned = value;
    while let crate::ir::IrExpr::Block {
        value: Some(inner), ..
    } = ir.expr(returned)
    {
        returned = *inner;
        let inner_end = ir.end_line(returned);
        if is_inline_call(returned) {
            if !inline_call_end {
                inline_call_end = true;
                end = inner_end.or(end);
            }
            continue;
        }
        end = if inline_call_end {
            end.or(inner_end)
        } else {
            inner_end.or(end)
        };
    }
    end
}

fn finish_callable_body(
    ir: &mut IrFile,
    mut roots: Vec<ExprId>,
    result: crate::types::Ty,
    implicit_return: bool,
    shape: CallableBodyShape,
    unit_return_line: Option<UnitReturnLine>,
    origin: crate::fir::OriginId,
) -> Result<ExprId, FirLoweringFailure> {
    let CallableBodyShape {
        unit_as_value,
        lambda_body,
    } = shape;
    let first_generated = ir.exprs.len();
    if unit_as_value {
        inline_returns::materialize_unit_callable_returns(ir, &roots);
    }
    let body = if !implicit_return {
        ir.add_expr(crate::ir::IrExpr::Block {
            stmts: roots,
            value: None,
        })
    } else if result == crate::types::Ty::Unit
        && !roots
            .last()
            .is_some_and(|&t| returns_erased_generic_unit(ir, t))
    {
        let expression_end = roots
            .last()
            .and_then(|&trailing| unit_expression_end(ir, trailing));
        consume_trailing_unit_result(ir, &mut roots);
        let return_unit = if unit_as_value {
            let unit = ir.add_expr(crate::ir::IrExpr::UnitInstance);
            ir.add_expr(crate::ir::IrExpr::Return(Some(unit)))
        } else {
            ir.add_expr(crate::ir::IrExpr::Return(None))
        };
        let exit = match unit_return_line {
            Some(UnitReturnLine::ClosingBrace(line)) => {
                Some(crate::ir::UnitBodyExit::ClosingBrace(line))
            }
            Some(UnitReturnLine::ExpressionEnd) => {
                expression_end.map(crate::ir::UnitBodyExit::ExpressionEnd)
            }
            None => None,
        };
        if let Some(exit) = exit {
            ir.mark_unit_body_exit(return_unit, exit);
        }
        roots.push(return_unit);
        ir.add_expr(crate::ir::IrExpr::Block {
            stmts: roots,
            value: None,
        })
    } else {
        let value = roots
            .pop()
            .ok_or(FirLoweringFailure::MissingBodyResult { origin })?;
        // A lambda that ends by reading a `Nothing` value produces no result: kotlinc drops the read
        // and the backend completes the return with its own default for the physical type.
        let implicit_end = implicit_return_end(ir, value);
        let reads_nothing = lambda_body
            && result.non_null() != crate::types::Ty::Nothing
            && reads_value_only(ir, value)
            && ir
                .logical_type(value)
                .is_some_and(|ty| !ty.is_nullable() && ty.non_null() == crate::types::Ty::Nothing);
        let value = if reads_nothing {
            ir.add_expr(crate::ir::IrExpr::NoResult)
        } else {
            value
        };
        let return_value = ir.add_expr(crate::ir::IrExpr::Return(Some(value)));
        if let Some(end) = implicit_end {
            ir.mark_implicit_return_end_line(return_value, end);
        }
        roots.push(return_value);
        ir.add_expr(crate::ir::IrExpr::Block {
            stmts: roots,
            value: None,
        })
    };
    // The body and any block built here around its roots are the callable's own scope.
    for raw in first_generated..ir.exprs.len() {
        let expression = u32::try_from(raw).expect("too many common IR expressions");
        if matches!(ir.expr(expression), crate::ir::IrExpr::Block { .. }) {
            ir.callable_scopes.insert(expression);
        }
        ir.fir_origins.insert(
            expression,
            IrNodeOrigin::Synthetic {
                cause: origin,
                kind: crate::fir::SyntheticOriginKind::GeneratedControlFlow,
            },
        );
    }
    Ok(body)
}

/// Whether `expression` is a call that fills an omitted parameter and declares a type parameter as
/// its result, which this call substituted with `Unit`. kotlinc routes such a call through the
/// declaration's default-argument bridge, whose result stays the erased value the callee produced
/// (`= lock.withLock { save() }` returns the inlined result); a call that declares `Unit`, or
/// omits no parameter, runs for effect and returns the singleton.
pub(super) fn returns_erased_generic_unit(ir: &IrFile, expression: ExprId) -> bool {
    let IrExpr::Call { callee, .. } = ir.expr(expression) else {
        return false;
    };
    matches!(&**callee, crate::ir::Callee::External { defaults, .. } if !defaults.is_empty())
        && ir
            .call_declared_ret
            .get(&expression)
            .is_some_and(|declared| declared.non_null().is_ty_param())
        && ir.logical_type(expression) == Some(crate::types::Ty::Unit)
}

/// Whether `expression` is a plain local read, possibly in blocks that hold nothing else.
fn reads_value_only(ir: &IrFile, mut expression: ExprId) -> bool {
    loop {
        match ir.expr(expression) {
            crate::ir::IrExpr::GetValue(_) => return true,
            crate::ir::IrExpr::Block {
                stmts,
                value: Some(value),
            } if stmts.is_empty() => expression = *value,
            _ => return false,
        }
    }
}

/// The end line of a `Unit` expression body's trailing root. A checked `CoerceToUnit` wraps the
/// expression in `Block { effects, value: UnitInstance }`; its last effect is then the expression.
pub(super) fn unit_expression_end(ir: &IrFile, trailing: ExprId) -> Option<u32> {
    ir.end_line(trailing).or_else(|| {
        let crate::ir::IrExpr::Block {
            stmts,
            value: Some(value),
        } = ir.expr(trailing)
        else {
            return None;
        };
        if !matches!(ir.expr(*value), crate::ir::IrExpr::UnitInstance) {
            return None;
        }
        ir.end_line(*stmts.last()?)
    })
}

/// Consume the implicit result of a Unit body before adding the callable's one physical return.
/// A checked `CoerceToUnit` is represented as `Block { effects, value: UnitInstance }`; retaining
/// that value at statement position makes a value-returning lambda load and pop `Unit.INSTANCE`
/// immediately before loading the same singleton for its return. Keep every effect and discard only
/// the already-proven Unit value. This is common-IR normalization, independent of target storage.
fn consume_trailing_unit_result(ir: &mut IrFile, roots: &mut Vec<ExprId>) {
    let Some(&trailing) = roots.last() else {
        return;
    };
    match ir.expr(trailing) {
        crate::ir::IrExpr::UnitInstance => {
            roots.pop();
        }
        crate::ir::IrExpr::Block {
            stmts,
            value: Some(value),
        } if matches!(ir.expr(*value), crate::ir::IrExpr::UnitInstance) => {
            // A same-file inline expansion's terminal Unit can be semantically discarded while
            // still owning the inlined function frame's closing source point. Keep its block
            // intact: flattening it would also flatten its lexical scope and extend the inlined
            // locals through the caller's return.
            if ir.retains_inline_unit_line(*value) {
                return;
            }
            // A dependency's inline expansion closes its frame on the block itself, which writes
            // the declaration's closing line on a `nop`. A replacement block would not own it.
            if ir.external_frame_closes.contains_key(&trailing) {
                return;
            }
            let effects = stmts.clone();
            if effects.is_empty() {
                roots.pop();
            } else {
                let effect = ir.add_expr(crate::ir::IrExpr::Block {
                    stmts: effects,
                    value: None,
                });
                *roots.last_mut().expect("a trailing Unit root exists") = effect;
            }
        }
        _ => {}
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod single_source_lowering;
#[cfg(test)]
pub(crate) mod tests;

// A sibling of `tests` rather than a child of it: the root test module is already over the size
// this repository lets a file reach, so a new responsibility is declared here instead of growing it.
#[cfg(test)]
mod callable_scope_tests;
#[cfg(test)]
mod constructor_capture_tests;
