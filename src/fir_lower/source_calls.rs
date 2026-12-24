//! Realization of stable same-file callable identities as ordinary common-IR calls.

pub(super) mod argument_boundaries;
mod dependency_inline;
pub(super) use dependency_inline::ConstructorExpansion;
mod inline_route;
mod reordered_operands;

pub(super) use inline_route::InlineParameterValues;

use crate::fir::{
    CallableId, DeclarationKind, ExternalCallableId, ExternalPropertyId, FirAnnotationConstruction,
    FirAnnotationDefaultValue, FirConstant, ResolvedTy,
};
use crate::ir::{
    Callee, ExprId, IrCheckedArgument, IrConst, IrContextArgumentRole, IrDebugLocalProvenance,
    IrExpr, IrInlineLocalRole, IrTypeOp,
};
use crate::types::{Ty, TypeName};

use super::checked_arguments::{
    materialize_checked_arguments, CheckedArgumentSlot, CheckedArgumentValue,
};
use super::dependency_templates::DependencyInlineDecision;
use super::inline_body::{ExternalCollectionTransformPlan, ExternalInlineCallRequest};
use super::{BodyLowering, FirLoweringFailure};

#[derive(Clone, Copy)]
enum CheckedArgumentPolicy<'a> {
    Selected {
        defaults: SelectedDefaultMode,
        preserve_inline_lambdas: bool,
    },
    SameFileInline {
        declared_parameters: &'a [Ty],
        inline: bool,
    },
}

struct NormalizedCheckedArguments {
    statements: Vec<ExprId>,
    slots: Vec<Option<ExprId>>,
    inline_lambdas: Vec<Option<ExprId>>,
    defaults: Vec<u32>,
    boundary_coercions: Vec<ExprId>,
}

#[derive(Clone, Copy)]
pub(super) enum SelectedOperandMode {
    DirectWhenOrdered,
    Materialized,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum SelectedDefaultMode {
    Reject,
    Omit,
    Materialize,
}

pub(super) struct SelectedOperandRequest<'a> {
    pub(super) receiver_ty: Option<ResolvedTy>,
    pub(super) parameter_types: &'a [Ty],
    pub(super) dispatch_receiver: Option<ExprId>,
    pub(super) extension_receiver: Option<ExprId>,
    pub(super) arguments: &'a [IrCheckedArgument],
    pub(super) defaults: SelectedDefaultMode,
    pub(super) preserve_inline_lambdas: bool,
    pub(super) extension_receiver_parameter: Option<u32>,
    pub(super) mode: SelectedOperandMode,
}

/// A member call's lowered dispatch receiver with the module class it statically has.
#[derive(Clone, Copy)]
pub(crate) struct DispatchOperand {
    pub(crate) receiver: Option<ExprId>,
    pub(crate) class: Option<TypeName>,
}

/// One intrinsic call: the selected operation and the operands already lowered for it.
pub(super) struct IntrinsicCall<'a> {
    pub(super) operation: crate::ir::IrIntrinsic,
    pub(super) receiver_ty: Option<ResolvedTy>,
    pub(super) parameters: &'a [ResolvedTy],
    pub(super) result: ResolvedTy,
    pub(super) dispatch_receiver: Option<ExprId>,
    pub(super) extension_receiver: Option<ExprId>,
    pub(super) arguments: &'a [IrCheckedArgument],
}

/// One same-file call after its receivers and arguments have been lowered.
pub(super) struct SameFileCall<'a> {
    pub(super) target: CallableId,
    pub(super) dispatch: DispatchOperand,
    pub(super) extension_receiver: Option<ExprId>,
    pub(super) arguments: &'a [IrCheckedArgument],
    pub(super) specialized_parameters: &'a [Ty],
    pub(super) substitutions: &'a [crate::fir::FirTypeSubstitution],
    pub(super) source_line: Option<u32>,
}

/// The statements, dispatch receiver, positional arguments, and default ordinals of one call.
pub(super) struct SelectedSemanticOperands {
    pub(super) statements: Vec<ExprId>,
    pub(super) receiver: Option<ExprId>,
    pub(super) args: Vec<ExprId>,
    pub(super) defaults: Vec<u32>,
}

impl DispatchOperand {
    /// A receiver whose static class does not name the call's owner.
    pub(super) fn plain(receiver: Option<ExprId>) -> Self {
        Self {
            receiver,
            class: None,
        }
    }
}

pub(crate) struct ExternalPropertyRequest<'a> {
    pub(crate) target: ExternalPropertyId,
    pub(crate) dispatch: crate::fir::FirPropertyDispatch,
    pub(crate) receiver_ty: Option<ResolvedTy>,
    /// The checked type the getter's expansion binds its class parameters from.
    pub(crate) dispatch_type: Option<ResolvedTy>,
    pub(crate) parameters: &'a [ResolvedTy],
    pub(crate) result: ResolvedTy,
    pub(crate) extension_receiver_parameter: Option<u32>,
    pub(crate) dispatch_receiver: DispatchOperand,
    pub(crate) extension_receiver: Option<ExprId>,
    pub(crate) arguments: &'a [IrCheckedArgument],
    pub(crate) substitutions: &'a [crate::fir::FirTypeSubstitution],
    pub(crate) write: bool,
}

pub(crate) struct ExternalCallRequest<'a> {
    pub(crate) target: ExternalCallableId,
    pub(crate) singleton_dispatch: Option<TypeName>,
    pub(crate) default_provider: Option<ExternalCallableId>,
    pub(crate) receiver_ty: Option<ResolvedTy>,
    pub(crate) declared_receiver: Option<ResolvedTy>,
    /// The checked dispatch receiver applied as the member's generic declaring class, when the
    /// receiver names a subclass of it.
    pub(crate) declaring_receiver: Option<ResolvedTy>,
    pub(crate) parameters: &'a [ResolvedTy],
    pub(crate) declared_parameters: Option<&'a [ResolvedTy]>,
    pub(crate) inline_modifiers: &'a [crate::types::InlineParameterModifier],
    pub(crate) result: ResolvedTy,
    pub(crate) declared_result: Option<ResolvedTy>,
    pub(crate) overridden_results: &'a [ResolvedTy],
    pub(crate) semantic_role: Option<crate::types::SemanticCallRole>,
    pub(crate) overridden_declarations: &'a [crate::types::OverriddenDeclaration],
    pub(crate) suspend: bool,
    pub(crate) inline: crate::fir::InlineKind,
    pub(crate) inline_plan: Option<&'a crate::fir::FirInlineBodyPlan>,
    pub(crate) substitutions: &'a [crate::fir::FirTypeSubstitution],
    pub(crate) extension_receiver_parameter: Option<u32>,
    pub(crate) dispatch_receiver: Option<ExprId>,
    /// The module class `dispatch_receiver` statically has, when it names the call's owner.
    pub(crate) dispatch_class: Option<TypeName>,
    pub(crate) extension_receiver: Option<ExprId>,
    pub(crate) arguments: &'a [IrCheckedArgument],
    /// Source line of the call, when the lowering site carries one. An inline-body expansion
    /// attributes its frame to it; an ordinary dependency call does not consume it.
    pub(crate) source_line: Option<u32>,
}

/// A checked construction of a dependency constructor. `parameters` are the selected specialized
/// types; `declared_parameters` are the same slots before classifier type-argument substitution.
pub(super) struct ExternalConstructorRequest<'a> {
    pub(super) declaration: ExternalCallableId,
    pub(super) classifier: crate::types::TypeName,
    pub(super) parameters: &'a [ResolvedTy],
    pub(super) declared_parameters: &'a [ResolvedTy],
    pub(super) context_parameter_count: u32,
    pub(super) outer_parameter: Option<ResolvedTy>,
    pub(super) outer_receiver: Option<ExprId>,
    pub(super) arguments: &'a [IrCheckedArgument],
    pub(super) annotation: Option<&'a FirAnnotationConstruction>,
}

pub(super) struct ModuleConstructorRequest<'a> {
    pub(super) classifier: crate::types::TypeName,
    /// The checked constructor declaration the call selected.
    pub(super) constructor: crate::fir::DeclarationId,
    pub(super) argument_parameter_types: &'a [Ty],
    pub(super) declaration_parameter_types: &'a [Ty],
    pub(super) primary_in_current_file: bool,
    pub(super) target: crate::ir::IrConstructorTarget,
    pub(super) context_parameter_count: u32,
    pub(super) outer_receiver: Option<ExprId>,
    pub(super) external_capture_arguments: Option<&'a [(ExprId, Ty)]>,
    pub(super) arguments: &'a [IrCheckedArgument],
    pub(super) annotation: Option<&'a FirAnnotationConstruction>,
}

/// Whether the checked source-order operand stream is already in selected parameter order. Missing
/// defaults have no evaluation and therefore do not disturb the order; repeated vararg fragments
/// remain adjacent at one parameter and are grouped without reordering their elements.
impl BodyLowering<'_> {
    /// Whether a checked common-IR operand contains a suspension that belongs to the current body.
    /// The checker/lowering maps are authoritative; this performs no callable lookup. A lambda body
    /// remains a separate semantic body, while evaluating its captures still belongs to the caller.
    pub(super) fn operand_suspends(&self, expression: ExprId) -> bool {
        if self.ir.suspend_calls.contains_key(&expression) {
            return true;
        }
        match self.ir.expr(expression) {
            IrExpr::Call { callee, .. }
                if let Callee::Local { function, .. } | Callee::ClassStatic { function, .. } =
                    &**callee =>
            {
                if self.ir.suspend_funs.contains(function) {
                    return true;
                }
            }
            IrExpr::MethodCall { class, index, .. } => {
                if self.ir.classes[*class as usize]
                    .methods
                    .get(*index as usize)
                    .is_some_and(|function| self.ir.suspend_funs.contains(function))
                {
                    return true;
                }
            }
            IrExpr::Lambda { captures, .. } => {
                return captures
                    .iter()
                    .any(|capture| self.operand_suspends(*capture));
            }
            _ => {}
        }
        let mut suspends = false;
        crate::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
            if !suspends && self.operand_suspends(child) {
                suspends = true;
            }
        });
        suspends
    }

    /// Inline the already-checked block passed to one of Kotlin's coroutine primitives.
    ///
    /// FIR has selected the intrinsic declaration and its sole lambda argument. Common lowering
    /// therefore performs no lookup: it invokes that exact retained lambda body with the semantic
    /// current-continuation placeholder, reusing the ordinary inline-lambda splicer for captures and
    /// local-value rebasing. The resulting structural block is recorded as one atomic suspension
    /// point for target coroutine realization.
    pub(super) fn suspend_coroutine_primitive(
        &mut self,
        operation: &crate::fir::FirIntrinsic,
        dispatch_receiver: Option<ExprId>,
        extension_receiver: Option<ExprId>,
        arguments: &[crate::fir::FirCallArgument],
        result: ResolvedTy,
        call_line: u32,
    ) -> Option<ExprId> {
        if dispatch_receiver.is_some() || extension_receiver.is_some() {
            return None;
        }
        let [crate::fir::FirCallArgument::Expression {
            parameter: 0,
            value,
            conversion,
        }] = arguments
        else {
            return None;
        };
        let lambda = self.expression_with_conversion(*value, *conversion).ok()?;
        let kept = match operation {
            crate::fir::FirIntrinsic::SuspendCoroutineUninterceptedOrReturn {
                kept_call: Some(kept),
                ..
            } => super::BodyLowering::kept_suspension_call(kept),
            _ => None,
        };
        let invocation = self.ir.invoke_with_current_continuation(lambda)?;
        // The unintercepted primitive is kotlinc's own inline intrinsic: the block it is given
        // opens a frame named after it.
        let crate::fir::FirIntrinsic::SuspendCoroutineUninterceptedOrReturn { callee, .. } =
            operation
        else {
            return None;
        };
        self.splice_inline_lambda(
            invocation,
            super::inlining::LambdaParameterBinding::Declared {
                callee: Some(callee),
                default_entry: false,
                default_lambda: None,
                specialization: None,
            },
        )?;
        // The primitive is `@InlineOnly`: where the block's body starts on the call's line,
        // kotlinc's inliner separates the two with the synthetic inline line at the block's frame
        // marker, as it does for every `@InlineOnly` call.
        if call_line != 0 {
            if let IrExpr::Block {
                stmts,
                value: Some(body),
            } = self.ir.expr(invocation).clone()
            {
                let marker = stmts.iter().copied().find(|&statement| {
                    matches!(
                        self.ir.debug_local_provenance(statement),
                        Some(crate::ir::IrDebugLocalProvenance::LambdaFrameMarker { .. })
                    )
                });
                if let Some(marker) = marker {
                    self.ir.set_statement_line(marker, call_line);
                    if block_start_line(self.ir, body) == Some(call_line) {
                        self.ir.inline_synthetic_lines.insert(marker);
                    }
                }
            }
        }
        self.ir
            .mark_unintercepted_suspension(invocation, result.get(), kept);
        Some(invocation)
    }

    pub(super) fn external_property_access(
        &mut self,
        request: ExternalPropertyRequest<'_>,
    ) -> Option<ExprId> {
        let ExternalPropertyRequest {
            target,
            dispatch,
            receiver_ty,
            dispatch_type,
            parameters,
            result,
            extension_receiver_parameter,
            dispatch_receiver:
                DispatchOperand {
                    receiver: dispatch_receiver,
                    class: dispatch_class,
                },
            extension_receiver,
            arguments,
            substitutions,
            write,
        } = request;
        let source_receiver = dispatch_receiver
            .is_some()
            .then_some(receiver_ty)
            .flatten()
            .map(ResolvedTy::get);
        let parameter_types = parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        // A read of an `inline` dependency property is a call of its getter, expanded from the
        // getter's template as a call of an inline function is. A getter without a template is
        // an ordinary read unless it must be inlined.
        if !write && self.ir.same_module_inlining() == crate::ir::SameModuleInlining::ExpandInIr {
            if let Some((getter, must_inline)) =
                self.dependency_templates.inline_property_getter(target)
            {
                match self
                    .dependency_templates
                    .inline_decision(self.ir, getter, must_inline)
                {
                    DependencyInlineDecision::Expand(template) => {
                        return self.dependency_inline_call(
                            dependency_inline::DependencyInlineCall {
                                target: getter,
                                template,
                                parameter_types: &parameter_types,
                                dispatch_receiver,
                                dispatch_type: dispatch_type.map(|receiver| receiver.get()),
                                extension_receiver,
                                extension_receiver_parameter,
                                arguments,
                                substitutions,
                            },
                        );
                    }
                    DependencyInlineDecision::Unsupported => return None,
                    DependencyInlineDecision::Ordinary => {}
                }
            }
        }
        let SelectedSemanticOperands {
            statements,
            receiver,
            args: arguments,
            defaults,
        } = self.selected_semantic_operands(SelectedOperandRequest {
            receiver_ty,
            parameter_types: &parameter_types,
            dispatch_receiver,
            extension_receiver,
            arguments,
            defaults: SelectedDefaultMode::Reject,
            preserve_inline_lambdas: false,
            extension_receiver_parameter,
            mode: SelectedOperandMode::DirectWhenOrdered,
        })?;
        debug_assert!(defaults.is_empty());
        let operation = if write {
            crate::ir::IrCheckedOperation::ExternalPropertyWrite {
                target,
                dispatch: match dispatch {
                    crate::fir::FirPropertyDispatch::Ordinary => {
                        crate::ir::IrPropertyDispatch::Ordinary
                    }
                    crate::fir::FirPropertyDispatch::Super { owner, interface } => {
                        crate::ir::IrPropertyDispatch::Super { owner, interface }
                    }
                },
                receiver,
                arguments,
                parameters: parameter_types,
                result: result.get(),
                substitutions: super::checked::lower_substitutions(substitutions),
                source_receiver,
            }
        } else {
            crate::ir::IrCheckedOperation::ExternalPropertyRead {
                target,
                dispatch: match dispatch {
                    crate::fir::FirPropertyDispatch::Ordinary => {
                        crate::ir::IrPropertyDispatch::Ordinary
                    }
                    crate::fir::FirPropertyDispatch::Super { owner, interface } => {
                        crate::ir::IrPropertyDispatch::Super { owner, interface }
                    }
                },
                receiver,
                arguments,
                parameters: parameter_types,
                result: result.get(),
                substitutions: super::checked::lower_substitutions(substitutions),
                source_receiver,
            }
        };
        let access = self.ir.add_expr(IrExpr::Checked(Box::new(operation)));
        self.record_dispatch_class(access, dispatch_class);
        Some(self.wrap_call_statements(statements, access))
    }

    /// Materialize a checked dependency call without exposing its physical owner or descriptor.
    /// Argument ordinals were selected by the checker; this routine only preserves source
    /// evaluation order and lays the already-mapped values into semantic parameter order.
    pub(super) fn external_call(&mut self, request: ExternalCallRequest<'_>) -> Option<ExprId> {
        let ExternalCallRequest {
            target,
            singleton_dispatch,
            default_provider,
            receiver_ty,
            declared_receiver,
            declaring_receiver,
            parameters,
            declared_parameters,
            inline_modifiers,
            result,
            declared_result,
            overridden_results,
            semantic_role,
            overridden_declarations,
            suspend,
            inline,
            inline_plan,
            substitutions,
            extension_receiver_parameter,
            dispatch_receiver,
            dispatch_class,
            extension_receiver,
            arguments,
            source_line,
        } = request;
        // Preserve the checked SOURCE receiver across dependency realization. An extension records
        // its declaration receiver (a generic `T` deliberately records nothing); a member records
        // its selected dispatch type. The JVM realization may turn either into argument zero of a
        // static method, at which point the descriptor alone cannot distinguish a value-class
        // carrier from an ordinary erased `Object` parameter.
        let source_receiver = declared_receiver
            .or_else(|| dispatch_receiver.is_some().then_some(receiver_ty).flatten());
        let parameter_types = parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        // The JVM inlines a suspending literal into the current method before transforming its
        // coroutine. Keep the structural expansion when the body itself is an inline template
        // (its caller still owns the source map), or when the literal exits its caller's frame.
        let compiled_suspend_lambda = self.ir.same_module_inlining()
            == crate::ir::SameModuleInlining::CompiledBodies
            && self.inline_declaration.is_none()
            && inline.can_inline()
            && matches!(inline_plan, Some(crate::fir::FirInlineBodyPlan::InvokeLambda { lambda_parameter, .. })
            if arguments.iter().any(|argument| {
                let IrCheckedArgument::Expression { parameter, value, .. } = *argument else {
                    return false;
                };
                if parameter != *lambda_parameter {
                    return false;
                }
                let IrExpr::Lambda { inline_body: Some(body), .. } = *self.ir.expr(value) else {
                    return false;
                };
                self.operand_suspends(body) && !self.ir.record_lambda_exit(body)
            }));
        if let Some(plan) = inline_plan.filter(|_| !compiled_suspend_lambda) {
            // A checked plan is an obligation, not an optimization hint. If its already-validated
            // operands cannot be materialized, propagate failure to `checked_call` as an unsupported
            // external call; never retry the same source as an ordinary dependency invocation.
            let first_expanded = self.ir.exprs.len();
            let expanded = self.external_inline_call(ExternalInlineCallRequest {
                target,
                plan,
                receiver_ty,
                parameter_types: &parameter_types,
                result,
                dispatch_receiver,
                extension_receiver,
                arguments,
                substitutions,
                extension_receiver_parameter,
                source_line,
            })?;
            self.settle_inline_expansion_positions(first_expanded);
            self.ir.inline_regions.insert(expanded);
            return Some(expanded);
        }
        if inline.can_inline()
            && self.ir.same_module_inlining() == crate::ir::SameModuleInlining::ExpandInIr
        {
            match self
                .dependency_templates
                .inline_decision(self.ir, target, inline.must_inline())
            {
                // A selected template is an obligation: a call it cannot expand fails the
                // file, never retried as a call of the dependency function.
                DependencyInlineDecision::Expand(template) => {
                    return self.dependency_inline_call(dependency_inline::DependencyInlineCall {
                        target,
                        template,
                        parameter_types: &parameter_types,
                        dispatch_receiver,
                        dispatch_type: declaring_receiver
                            .or(receiver_ty)
                            .map(|receiver| receiver.get()),
                        extension_receiver,
                        extension_receiver_parameter,
                        arguments,
                        substitutions,
                    });
                }
                // A declaration without a legal call has no fallback when its body cannot be
                // expanded: the call is unsupported rather than an ordinary dependency call.
                DependencyInlineDecision::Unsupported => {
                    crate::trace_compiler!(
                        "lower",
                        "the must-inline dependency function {target:?} has no template"
                    );
                    return None;
                }
                DependencyInlineDecision::Ordinary => {}
            }
        }
        let SelectedSemanticOperands {
            statements,
            receiver,
            args,
            mut defaults,
        } = self.selected_semantic_operands(SelectedOperandRequest {
            receiver_ty,
            parameter_types: &parameter_types,
            dispatch_receiver,
            extension_receiver,
            arguments,
            defaults: SelectedDefaultMode::Omit,
            preserve_inline_lambdas: inline.can_inline(),
            extension_receiver_parameter,
            mode: SelectedOperandMode::DirectWhenOrdered,
        })?;
        let boundary_defaults = defaults.clone();
        let boundary_parameters = parameter_types.clone();
        // The external FIR target temporarily inserts a MEMBER EXTENSION receiver into its parameter
        // vector so every operand has one checked slot. It is still a receiver, not a source value
        // parameter, and Kotlin default-mask ordinals count only value parameters. Publish the
        // backend-neutral semantic ordinals on common IR before the target realizes its bridge.
        if let Some(extension_parameter) = extension_receiver_parameter {
            for default in &mut defaults {
                if *default == extension_parameter {
                    return None;
                }
                if *default > extension_parameter {
                    *default -= 1;
                }
            }
        }
        let delegated_forwarder = dispatch_receiver
            .is_some()
            .then(|| self.delegated_forwarder(dispatch_class, target))
            .flatten();
        let arg_count = args.len();
        let call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder,
                target,
                default_provider,
                params: parameter_types,
                ret: result.get(),
                substitutions: super::checked::lower_substitutions(substitutions),
                defaults,
                extension_receiver_parameter,
                operator: None,
            }),
            dispatch_receiver: receiver,
            args,
        });
        // This is the selected callable's checked result, not a type recovered from the eventual
        // dependency ABI. Ordinary source expressions publish the same fact at the outer lowering
        // boundary, but generated consumers (notably callable-reference adapters) invoke this
        // operation directly and therefore need the call node itself to carry it.
        self.ir.set_logical_type(call, result.get());
        if let Some(singleton) = singleton_dispatch {
            self.ir
                .external_singleton_dispatches
                .insert(call, singleton);
        }
        argument_boundaries::record(self.ir, call, &boundary_parameters, &boundary_defaults, &[]);
        if let Some(role) = semantic_role {
            self.ir.semantic_call_roles.insert(call, role);
        }
        self.ir
            .record_external_overridden_declarations(target, overridden_declarations);
        if let Some(receiver) = source_receiver {
            self.ir
                .ext_call_source_receiver
                .insert(call, receiver.get());
        }
        if dispatch_receiver.is_some() {
            self.record_dispatch_class(call, dispatch_class);
        }
        if let Some(result) = declared_result {
            self.ir.call_declared_ret.insert(call, result.get());
        }
        if inline.can_inline() {
            let kept = (0..boundary_parameters.len())
                .filter(|slot| !boundary_defaults.contains(&(*slot as u32)))
                .collect::<Vec<_>>();
            if kept.len() == arg_count {
                if inline_modifiers.len() == boundary_parameters.len() {
                    let modifiers = kept
                        .iter()
                        .map(|&slot| {
                            if extension_receiver_parameter == Some(slot as u32) {
                                crate::types::InlineParameterModifier::Noinline
                            } else {
                                inline_modifiers[slot]
                            }
                        })
                        .collect::<Box<[crate::types::InlineParameterModifier]>>();
                    self.ir.call_inline_modifiers.insert(call, modifiers);
                }
                if let Some(declared) = declared_parameters
                    .filter(|declared| declared.len() == boundary_parameters.len())
                {
                    let params = kept
                        .iter()
                        .map(|&slot| declared[slot].get())
                        .collect::<Box<[Ty]>>();
                    self.ir.call_declared_params.insert(call, params);
                }
            }
            self.ir.inline_call_sites.insert(call);
        }
        if suspend {
            self.ir.suspend_calls.insert(call, result.get());
            if !overridden_results.is_empty() {
                self.ir.suspend_call_overridden_results.insert(
                    call,
                    overridden_results
                        .iter()
                        .map(|result| result.get())
                        .collect(),
                );
            }
            crate::trace_compiler!(
                "fir",
                "published external suspend call expression={call} target={target:?} result={:?}",
                result.get(),
            );
        }
        let region = self.wrap_call_statements(statements, call);
        if inline.can_inline() {
            self.ir.inline_regions.insert(region);
        }
        Some(region)
    }

    /// Expand the checked structural body of an exact collection-transform declaration.
    /// The checker attaches this plan only when the selected argument is a source lambda whose
    /// body suspends. Common lowering consumes that decision without inspecting callable or body
    /// semantics again.
    pub(super) fn external_inline_collection_transform(
        &mut self,
        plan: ExternalCollectionTransformPlan<'_>,
        receiver_ty: Option<ResolvedTy>,
        parameter_types: &[Ty],
        dispatch_receiver: Option<ExprId>,
        extension_receiver: Option<ExprId>,
        arguments: &[IrCheckedArgument],
    ) -> Option<ExprId> {
        let ExternalCollectionTransformPlan {
            lambda_parameter,
            local_names,
            traversal,
            factory,
            factory_classifier,
            factory_parameters,
            capacity,
            append,
            accumulator_ty,
        } = plan;
        let SelectedSemanticOperands {
            mut statements,
            receiver,
            args,
            defaults,
        } = self.selected_semantic_operands(SelectedOperandRequest {
            receiver_ty,
            parameter_types,
            dispatch_receiver,
            extension_receiver,
            arguments,
            defaults: SelectedDefaultMode::Reject,
            preserve_inline_lambdas: false,
            extension_receiver_parameter: None,
            mode: SelectedOperandMode::Materialized,
        })?;
        debug_assert!(defaults.is_empty());
        let iterable = receiver?;
        let lambda_slot = match self.ir.expr(*args.get(lambda_parameter as usize)?) {
            IrExpr::GetValue(slot) => *slot,
            _ => return None,
        };
        let declaration_position = statements.iter().position(|statement| {
            matches!(
                self.ir.expr(*statement),
                IrExpr::Variable { index, .. } if *index == lambda_slot
            )
        })?;
        let lambda = match self.ir.expr(statements[declaration_position]).clone() {
            IrExpr::Variable {
                init: Some(lambda), ..
            } => lambda,
            _ => return None,
        };
        let (implementation, captures, inline_body, arity) =
            inline_argument_template(self.ir, lambda)?;
        if arity != 1 {
            return None;
        }

        statements.remove(declaration_position);
        let mut capture_declarations = Vec::with_capacity(captures.len());
        let mut formal_slots = Vec::with_capacity(captures.len() + 1);
        for (capture_ordinal, capture) in captures.into_iter().enumerate() {
            if self.ir.shared_capture_parameters.contains_key(&(
                implementation,
                u32::try_from(capture_ordinal).expect("too many inline captures"),
            )) {
                let IrExpr::GetValue(slot) = self.ir.expr(capture) else {
                    return None;
                };
                formal_slots.push(*slot);
                continue;
            }
            // A capture that is already a plain local READ needs no copy: the spliced body can read
            // that local directly, exactly as kotlinc's inlining does. Copying it would put a second
            // live value on the same data at every suspension in the lambda — an extra spill field
            // kotlinc never allocates.
            if let IrExpr::GetValue(slot) = self.ir.expr(capture) {
                formal_slots.push(*slot);
                continue;
            }
            let slot = self.allocate_temporary();
            let ty = *self
                .ir
                .functions
                .get(implementation as usize)?
                .params
                .get(capture_ordinal)?;
            capture_declarations.push(self.ir.add_expr(IrExpr::Variable {
                index: slot,
                ty,
                init: Some(capture),
                named: false,
            }));
            formal_slots.push(slot);
        }
        self.ir
            .call_operand_bindings
            .extend(capture_declarations.iter().copied());
        statements.splice(
            declaration_position..declaration_position,
            capture_declarations,
        );

        let element_ty = *self
            .ir
            .functions
            .get(implementation as usize)?
            .params
            .get(formal_slots.len())?;
        let part_ty = self.ir.functions.get(implementation as usize)?.ret;
        let element_slot = self.allocate_temporary();
        formal_slots.push(element_slot);
        let local_base = self.next_temporary;
        let local_count =
            rehome_inline_body_values(self.ir, inline_body, &formal_slots, local_base)?;
        self.next_temporary = local_base.checked_add(local_count)?;
        self.ir.functions[implementation as usize].body = None;
        self.ir.inline_only_fns.insert(implementation);

        // Preserve the provider-recorded inline frame locals as source names plus typed
        // role/depth. The JVM backend owns their eventual debug spelling.
        let receiver_ty = receiver_ty.map_or_else(|| accumulator_ty.get(), ResolvedTy::get);
        let outer_slot = self.allocate_temporary();
        let outer_declaration = self.ir.add_expr(IrExpr::Variable {
            index: outer_slot,
            ty: receiver_ty,
            init: Some(iterable),
            named: true,
        });
        self.ir
            .value_names
            .insert(outer_declaration, local_names.outer_receiver.to_string());
        self.ir.set_debug_local_provenance(
            outer_declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::ExtensionReceiver, 1),
        );
        statements.push(outer_declaration);
        let outer_read = self.ir.add_expr(IrExpr::GetValue(outer_slot));
        let inner_slot = self.allocate_temporary();
        let inner_declaration = self.ir.add_expr(IrExpr::Variable {
            index: inner_slot,
            ty: receiver_ty,
            init: Some(outer_read),
            named: true,
        });
        self.ir
            .value_names
            .insert(inner_declaration, local_names.inner_receiver.to_string());
        self.ir.set_debug_local_provenance(
            inner_declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::ExtensionReceiver, 2),
        );
        statements.push(inner_declaration);

        let factory_arguments = match capacity {
            None => Vec::new(),
            Some(crate::fir::FirInlineCollectionCapacity::Member(member)) => {
                let receiver = self.ir.add_expr(IrExpr::GetValue(outer_slot));
                vec![self.external_inline_iteration_member_call(member, receiver, &[])?]
            }
            Some(crate::fir::FirInlineCollectionCapacity::Extension { call, default }) => {
                let [_, default_parameter] = call.parameters.as_ref() else {
                    return None;
                };
                if default_parameter.get() != Ty::Int || call.result.get() != Ty::Int {
                    return None;
                }
                let receiver = self.ir.add_expr(IrExpr::GetValue(outer_slot));
                let default = self.ir.add_expr(IrExpr::Const(IrConst::Int(*default)));
                let capacity_call = self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::External {
                        delegated_forwarder: None,
                        target: call.declaration,
                        default_provider: None,
                        params: call.parameters.iter().map(|ty| ty.get()).collect(),
                        ret: call.result.get(),
                        substitutions: Vec::new(),
                        defaults: Vec::new(),
                        extension_receiver_parameter: None,
                        operator: None,
                    }),
                    dispatch_receiver: Some(receiver),
                    args: vec![default],
                });
                self.ir
                    .ext_call_source_receiver
                    .insert(capacity_call, call.source_receiver.get());
                vec![capacity_call]
            }
        };
        let factory_call = self.ir.add_expr(IrExpr::New {
            internal: factory_classifier,
            args: factory_arguments,
            ctor_params: Some(factory_parameters.iter().map(|ty| ty.get()).collect()),
            declared_params: None,
            ctor_desc: None,
            external_target: Some(factory),
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        let accumulator_slot = self.allocate_temporary();
        let accumulator_declaration = self.ir.add_expr(IrExpr::Variable {
            index: accumulator_slot,
            ty: accumulator_ty.get(),
            init: Some(factory_call),
            named: true,
        });
        self.ir
            .value_names
            .insert(accumulator_declaration, local_names.destination.to_string());
        self.ir.set_debug_local_provenance(
            accumulator_declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::Value, 2),
        );
        statements.push(accumulator_declaration);

        let crate::fir::FirInlineIterationTraversal::Iterator {
            prepare,
            has_next,
            next,
        } = traversal
        else {
            return None;
        };
        let mut iterator_value = self.ir.add_expr(IrExpr::GetValue(inner_slot));
        for call in prepare {
            iterator_value =
                self.external_inline_iteration_member_call(call, iterator_value, &[])?;
        }
        let iterator_ty = prepare.last()?.result.get();
        let iterator_slot = self.allocate_temporary();
        statements.push(self.ir.add_expr(IrExpr::Variable {
            index: iterator_slot,
            ty: iterator_ty,
            init: Some(iterator_value),
            named: true,
        }));
        let iterator_read = self.ir.add_expr(IrExpr::GetValue(iterator_slot));
        let condition = self.external_inline_iteration_member_call(has_next, iterator_read, &[])?;
        let iterator_read = self.ir.add_expr(IrExpr::GetValue(iterator_slot));
        let element = self.external_inline_iteration_member_call(next, iterator_read, &[])?;
        // The expansion's provider-recorded loop element and the lambda's own parameter are
        // separate locals. Both are live at a suspension in the lambda body, so preserve both
        // source/debug identities; the target decides their rendered names.
        let element_iv_slot = self.allocate_temporary();
        let element_iv_declaration = self.ir.add_expr(IrExpr::Variable {
            index: element_iv_slot,
            ty: element_ty,
            init: Some(element),
            named: true,
        });
        self.ir
            .value_names
            .insert(element_iv_declaration, local_names.element.to_string());
        self.ir.set_debug_local_provenance(
            element_iv_declaration,
            IrDebugLocalProvenance::inline_value(IrInlineLocalRole::Value, 2),
        );
        let element_read = self.ir.add_expr(IrExpr::GetValue(element_iv_slot));
        let element_declaration = self.ir.add_expr(IrExpr::Variable {
            index: element_slot,
            ty: element_ty,
            init: Some(element_read),
            named: true,
        });
        if let Some(name) = self
            .ir
            .function_parameter_identities(implementation)
            .and_then(|identities| identities.get(formal_slots.len() - 1))
            .and_then(|identity| identity.source_name.clone())
        {
            self.ir.value_names.insert(element_declaration, name);
        }

        let (mut body_statements, body_value) = match self.ir.expr(inline_body).clone() {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => (stmts, value),
            IrExpr::Block { value: None, .. } => return None,
            _ => (Vec::new(), inline_body),
        };
        let part_slot = self.allocate_temporary();
        body_statements.push(self.ir.add_expr(IrExpr::Variable {
            index: part_slot,
            ty: part_ty,
            init: Some(body_value),
            named: false,
        }));
        let part = self.ir.add_expr(IrExpr::GetValue(part_slot));
        let accumulator = self.ir.add_expr(IrExpr::GetValue(accumulator_slot));
        let (
            append_target,
            dispatch_receiver,
            append_args,
            append_params,
            extension_parameter,
            append_source_receiver,
        ) = match append {
            crate::fir::FirInlineCollectionAppend::Member(member) => {
                let [append_parameter] = member.parameters.as_ref() else {
                    return None;
                };
                let append_argument = self.ir.add_expr(IrExpr::type_op(
                    IrTypeOp::ImplicitCoercion,
                    part,
                    append_parameter.get(),
                ));
                (
                    member.declaration,
                    Some(accumulator),
                    vec![append_argument],
                    vec![append_parameter.get()],
                    None,
                    accumulator_ty.get(),
                )
            }
            crate::fir::FirInlineCollectionAppend::Extension(call) => {
                let [accumulator_parameter, part_parameter] = call.parameters.as_ref() else {
                    return None;
                };
                (
                    call.declaration,
                    Some(accumulator),
                    vec![part],
                    vec![accumulator_parameter.get(), part_parameter.get()],
                    None,
                    call.source_receiver.get(),
                )
            }
        };
        let append_call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target: append_target,
                default_provider: None,
                params: append_params,
                ret: match append {
                    crate::fir::FirInlineCollectionAppend::Member(member) => member.result.get(),
                    crate::fir::FirInlineCollectionAppend::Extension(call) => call.result.get(),
                },
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: extension_parameter,
                operator: None,
            }),
            dispatch_receiver,
            args: append_args,
        });
        self.ir
            .ext_call_source_receiver
            .insert(append_call, append_source_receiver);
        body_statements.push(append_call);
        let mut loop_statements = Vec::with_capacity(body_statements.len() + 2);
        loop_statements.push(element_iv_declaration);
        loop_statements.push(element_declaration);
        loop_statements.extend(body_statements);
        let loop_body = self.ir.add_expr(IrExpr::Block {
            stmts: loop_statements,
            value: None,
        });
        let loop_label = format!("$fir_inline_collect_{iterator_slot}");
        statements.push(self.ir.add_expr(IrExpr::While {
            cond: condition,
            body: loop_body,
            update: None,
            post_test: false,
            label: Some(loop_label),
            inline_return_frame: false,
        }));
        let result = self.ir.add_expr(IrExpr::GetValue(accumulator_slot));
        Some(self.ir.add_expr(IrExpr::Block {
            stmts: statements,
            value: Some(result),
        }))
    }

    pub(super) fn intrinsic_call(&mut self, call: IntrinsicCall<'_>) -> Option<ExprId> {
        let IntrinsicCall {
            operation,
            receiver_ty,
            parameters,
            result,
            dispatch_receiver,
            extension_receiver,
            arguments,
        } = call;
        let parameter_types = parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        self.selected_semantic_call(
            Callee::Intrinsic {
                operation,
                ret: result.get(),
            },
            receiver_ty,
            parameter_types,
            dispatch_receiver,
            extension_receiver,
            arguments,
        )
    }

    fn selected_semantic_call(
        &mut self,
        callee: Callee,
        receiver_ty: Option<ResolvedTy>,
        parameter_types: Vec<Ty>,
        dispatch_receiver: Option<ExprId>,
        extension_receiver: Option<ExprId>,
        arguments: &[IrCheckedArgument],
    ) -> Option<ExprId> {
        let SelectedSemanticOperands {
            statements,
            receiver,
            args,
            defaults,
        } = self.selected_semantic_operands(SelectedOperandRequest {
            receiver_ty,
            parameter_types: &parameter_types,
            dispatch_receiver,
            extension_receiver,
            arguments,
            defaults: SelectedDefaultMode::Reject,
            preserve_inline_lambdas: false,
            extension_receiver_parameter: None,
            mode: SelectedOperandMode::DirectWhenOrdered,
        })?;
        debug_assert!(defaults.is_empty());
        let call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(callee),
            dispatch_receiver: receiver,
            args,
        });
        argument_boundaries::record(self.ir, call, &parameter_types, &defaults, &[]);
        Some(self.wrap_call_statements(statements, call))
    }

    pub(super) fn selected_semantic_operands(
        &mut self,
        request: SelectedOperandRequest<'_>,
    ) -> Option<SelectedSemanticOperands> {
        let SelectedOperandRequest {
            receiver_ty,
            parameter_types,
            dispatch_receiver,
            extension_receiver,
            arguments,
            defaults,
            preserve_inline_lambdas,
            extension_receiver_parameter,
            mode,
        } = request;
        let member_extension = dispatch_receiver.is_some() && extension_receiver.is_some();
        if member_extension != extension_receiver_parameter.is_some() {
            return None;
        }
        // A dependency inline call is still expanded by the target from retained bytecode. Keep its
        // non-lambda operands in source-order locals: captured lambda operands then reference those
        // locals, which is the explicit contract consumed by the JVM splicer. Inline lambda literals
        // remain substitution nodes through `preserve_inline_lambdas` below. Ordinary
        // calls have no such retained-body boundary and may keep an already ordered operand stream
        // direct.
        let passable =
            matches!(mode, SelectedOperandMode::DirectWhenOrdered) && !preserve_inline_lambdas;
        let direct = passable
            && argument_boundaries::follow_parameter_order(arguments, extension_receiver_parameter);
        let mut statements = Vec::new();
        let receiver = if member_extension {
            dispatch_receiver
        } else {
            dispatch_receiver.or(extension_receiver)
        };
        let receiver = match (receiver, receiver_ty) {
            (Some(receiver), Some(receiver_ty))
                if direct || (passable && self.passes_reordered_operand_in_place(receiver)) =>
            {
                Some(self.direct_call_operand(receiver, receiver_ty.get()))
            }
            (Some(receiver), Some(receiver_ty)) if passable => {
                Some(self.spill_reordered_operand(receiver, receiver_ty.get(), &mut statements))
            }
            (Some(receiver), Some(receiver_ty)) => {
                Some(self.spill_call_operand(receiver, receiver_ty.get(), &mut statements))
            }
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => return None,
        };
        let extension_operand = if let Some(parameter) = extension_receiver_parameter {
            let parameter = parameter as usize;
            let parameter_ty = *parameter_types.get(parameter)?;
            let extension_receiver = extension_receiver?;
            Some((
                parameter,
                if direct
                    || (passable && self.passes_reordered_operand_in_place(extension_receiver))
                {
                    self.direct_call_operand(extension_receiver, parameter_ty)
                } else if passable {
                    self.spill_reordered_operand(extension_receiver, parameter_ty, &mut statements)
                } else {
                    self.spill_call_operand(extension_receiver, parameter_ty, &mut statements)
                },
            ))
        } else {
            None
        };
        let normalized = self.normalize_checked_arguments(
            parameter_types,
            arguments,
            CheckedArgumentPolicy::Selected {
                defaults,
                preserve_inline_lambdas,
            },
            direct,
            passable,
        )?;
        statements.extend(normalized.statements);
        let mut slots = normalized.slots;
        if let Some((parameter, extension_receiver)) = extension_operand {
            if slots.get(parameter)?.is_some() {
                return None;
            }
            slots[parameter] = Some(extension_receiver);
        }
        let args = if defaults == SelectedDefaultMode::Omit {
            if slots.iter().enumerate().any(|(parameter, slot)| {
                slot.is_none() && !normalized.defaults.contains(&(parameter as u32))
            }) {
                return None;
            }
            slots.into_iter().flatten().collect()
        } else {
            slots.into_iter().collect::<Option<Vec<_>>>()?
        };
        // A retained-body expansion stores each operand into the callee's own parameter slot
        // itself, so a caller local that only copies an operand into it is a second copy. kotlinc
        // writes no such copy, with or without an inline lambda among the operands: its inliner
        // stores the argument once, into the parameter's slot, or not at all for an `@InlineOnly`
        // callee that reads it in place.
        let (statements, receiver, args) = if preserve_inline_lambdas {
            self.fold_back_unneeded_operand_locals(statements, receiver, args)
        } else {
            (statements, receiver, args)
        };
        Some(SelectedSemanticOperands {
            statements,
            receiver,
            args,
            defaults: normalized.defaults,
        })
    }

    /// Call `visit` for every caller local this expression reads, including nested operands and a
    /// preserved inline lambda's captures.
    ///
    /// The lambda's `inline_body` keeps the lambda's own value numbering until the splice rehomes
    /// it. Those indices are not caller slots: walking them counted a lambda local as a use of the
    /// operand temporary and kept a copy kotlinc never emits (`repeat(n) { … }` spilling `n`).
    fn for_each_value_read(&self, expression: ExprId, visit: &mut impl FnMut(u32)) {
        if let IrExpr::Lambda { captures, .. } = self.ir.expr(expression) {
            for capture in captures.clone() {
                self.for_each_value_read(capture, visit);
            }
            return;
        }
        if let IrExpr::GetValue(slot) = self.ir.expr(expression) {
            visit(*slot);
        }
        let mut children = Vec::new();
        crate::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
            children.push(child)
        });
        for child in children {
            self.for_each_value_read(child, visit);
        }
    }

    /// Whether this expression declares or assigns caller slot `slot`.
    ///
    /// A lambda `inline_body` is skipped for the same reason [`Self::for_each_value_read`] skips
    /// it: its stores name the lambda's own locals, not the caller's.
    pub(super) fn writes_value(&self, expression: ExprId, slot: u32) -> bool {
        if let IrExpr::Lambda { captures, .. } = self.ir.expr(expression) {
            return captures
                .clone()
                .into_iter()
                .any(|capture| self.writes_value(capture, slot));
        }
        let writes_here = match self.ir.expr(expression) {
            IrExpr::Variable { index, .. } => *index == slot,
            IrExpr::SetValue { var, .. } => *var == slot,
            _ => false,
        };
        if writes_here {
            return true;
        }
        let mut children = Vec::new();
        crate::ir::for_each_child(&self.ir.exprs, expression, &mut |child| {
            children.push(child)
        });
        children
            .into_iter()
            .any(|child| self.writes_value(child, slot))
    }

    /// Drop an operand local the splice contract does not need.
    ///
    /// A dependency inline call keeps its non-lambda operands in source-order locals so that a
    /// captured lambda operand can reference them. A root operand that is already a plain value —
    /// a local read or a constant — and is used exactly once by this very call needs no local of
    /// its own: re-reading it where the call consumes it is the same value in the same order. So
    /// does the last operand local whatever its value, unless it suspends. A receiver with no
    /// supplied value arguments can suspend in place: there is no intervening operand evaluation,
    /// and coroutine lowering still identifies the suspension within the receiver.
    /// Evaluating the folded value where the call consumes it still runs it after every surviving
    /// statement. The target then reads an `@InlineOnly` callee's argument in place as kotlinc does.
    /// A direct element of a vararg operand also folds back because the array is built when that
    /// argument is evaluated, so the element runs after the
    /// arguments before it and is stored into the array instead of into a local of its own.
    /// Keeping a foldable local costs a slot and a copy the reference compiler does not emit, and
    /// shifts every local the spliced body goes on to use.
    ///
    /// Only a value whose source is not written by any surviving statement qualifies, so folding it
    /// back cannot move a read across a write.
    fn fold_back_unneeded_operand_locals(
        &mut self,
        statements: Vec<ExprId>,
        receiver: Option<ExprId>,
        args: Vec<ExprId>,
    ) -> (Vec<ExprId>, Option<ExprId>, Vec<ExprId>) {
        let reads_of = |lowering: &Self, slot: u32, expression: ExprId| -> usize {
            let mut seen = 0;
            lowering.for_each_value_read(expression, &mut |read| {
                if read == slot {
                    seen += 1;
                }
            });
            seen
        };
        let mut statements = statements;
        let mut receiver = receiver;
        let mut args = args;
        // Walk back from the last statement: an operand whose evaluation has effects folds back
        // only while it is the last statement left, so it still runs after every one before it.
        let mut index = statements.len();
        while index > 0 {
            index -= 1;
            let IrExpr::Variable {
                index: slot,
                init: Some(init),
                ..
            } = self.ir.expr(statements[index]).clone()
            else {
                continue;
            };
            // A representation coercion of a constant or of a local read (`4` read as `Int!`)
            // evaluates nothing of its own, so it folds back like the value it wraps.
            let mut plain = init;
            while let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } = self.ir.expr(plain)
            {
                plain = *arg;
            }
            let sole_receiver = || {
                args.is_empty()
                    && receiver
                        .is_some_and(|operand| self.reads_slot_through_coercions(operand, slot))
            };
            let source = match self.ir.expr(plain) {
                IrExpr::GetValue(source) => Some(*source),
                IrExpr::Const(_) => None,
                _ if index + 1 == statements.len()
                    && (sole_receiver() || !self.operand_suspends(init)) =>
                {
                    None
                }
                _ => continue,
            };
            // Replacement is a root call operand, or one direct element of its vararg array.
            // Require exactly one such read, and fail closed if the slot is also read by a nested
            // operand or surviving statement; otherwise removing the declaration would leave that
            // nested read dangling.
            let root_uses = args
                .iter()
                .chain(receiver.iter())
                .filter(|&&operand| self.reads_slot_through_coercions(operand, slot))
                .count();
            // One direct `GetValue` element of a vararg array is the same single use as a root
            // operand: folding it back evaluates the element while the array is filled.
            let element_uses = args
                .iter()
                .chain(receiver.iter())
                .map(|&operand| {
                    let IrExpr::Vararg { elements, .. } = self.ir.expr(operand) else {
                        return 0;
                    };
                    let elements = elements.clone();
                    elements
                        .iter()
                        .filter(|&&element| {
                            matches!(self.ir.expr(element), IrExpr::GetValue(read) if *read == slot)
                        })
                        .count()
                })
                .sum::<usize>();
            let all_uses: usize = args
                .iter()
                .chain(receiver.iter())
                .map(|&operand| reads_of(self, slot, operand))
                .sum::<usize>()
                + statements
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, &statement)| reads_of(self, slot, statement))
                    .sum::<usize>();
            let rewritten = source.is_some_and(|source| {
                statements.iter().enumerate().any(|(other, &statement)| {
                    other != index && self.writes_value(statement, source)
                })
            });
            let uses = root_uses + element_uses;
            if uses != 1 || all_uses != uses || rewritten {
                continue;
            }
            statements.remove(index);
            let mut vararg_elements = Vec::new();
            for operand in args.iter_mut().chain(receiver.iter_mut()) {
                if matches!(self.ir.expr(*operand), IrExpr::GetValue(read) if *read == slot) {
                    *operand = init;
                    continue;
                }
                // A coercion of the read stays, around the folded value.
                let mut wrapper = *operand;
                while let IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } = self.ir.expr(wrapper)
                {
                    if matches!(self.ir.expr(*arg), IrExpr::GetValue(read) if *read == slot) {
                        if let IrExpr::TypeOp { arg, .. } = &mut self.ir.exprs[wrapper as usize] {
                            *arg = init;
                        }
                        break;
                    }
                    wrapper = *arg;
                }
                let IrExpr::Vararg { elements, .. } = self.ir.expr(*operand) else {
                    continue;
                };
                let indexes = elements
                    .clone()
                    .into_iter()
                    .enumerate()
                    .filter(|(_, element)| {
                        matches!(self.ir.expr(*element), IrExpr::GetValue(read) if *read == slot)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                if !indexes.is_empty() {
                    vararg_elements.push((*operand, indexes));
                }
            }
            for (operand, indexes) in vararg_elements {
                let IrExpr::Vararg { elements, .. } = &mut self.ir.exprs[operand as usize] else {
                    continue;
                };
                for index in indexes {
                    elements[index] = init;
                }
            }
        }
        (statements, receiver, args)
    }

    /// Whether `operand` is a read of `slot`, possibly under representation coercions.
    fn reads_slot_through_coercions(&self, operand: ExprId, slot: u32) -> bool {
        let mut current = operand;
        loop {
            match self.ir.expr(current) {
                IrExpr::GetValue(read) => return *read == slot,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => current = *arg,
                _ => return false,
            }
        }
    }

    pub(super) fn wrap_call_statements(&mut self, statements: Vec<ExprId>, call: ExprId) -> ExprId {
        if statements.is_empty() {
            return call;
        }
        let binds_operands_only = statements
            .iter()
            .all(|statement| self.ir.call_operand_bindings.contains(statement));
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: statements,
            value: Some(call),
        });
        if binds_operands_only {
            self.operand_bound_calls.insert(block, call);
        }
        block
    }

    pub(super) fn external_constructor_call(
        &mut self,
        request: ExternalConstructorRequest<'_>,
    ) -> Option<ExprId> {
        let ExternalConstructorRequest {
            declaration,
            classifier,
            parameters,
            declared_parameters,
            context_parameter_count,
            outer_parameter,
            outer_receiver,
            arguments,
            annotation,
        } = request;
        if declared_parameters.len() != parameters.len() {
            return None;
        }
        let parameter_types = parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        let SelectedSemanticOperands {
            statements,
            receiver,
            mut args,
            mut defaults,
        } = self.selected_semantic_operands(SelectedOperandRequest {
            receiver_ty: None,
            parameter_types: &parameter_types,
            dispatch_receiver: None,
            extension_receiver: None,
            arguments,
            defaults: SelectedDefaultMode::Omit,
            preserve_inline_lambdas: false,
            extension_receiver_parameter: None,
            mode: SelectedOperandMode::DirectWhenOrdered,
        })?;
        debug_assert!(receiver.is_none());
        if context_parameter_count as usize > parameter_types.len() {
            return None;
        }
        for parameter in &mut defaults {
            *parameter = parameter.checked_sub(context_parameter_count)?;
        }
        // An `inner` constructor's enclosing instance is an explicit checked FIR receiver, but is
        // not one of its source value parameters. Put it before those arguments, matching the JVM
        // constructor realization already interned by the provider. Default-mask ordinals remain
        // source-parameter ordinals, so they deliberately are not shifted here.
        if outer_receiver.is_some() != outer_parameter.is_some() {
            return None;
        }
        let mut physical_parameter_types = parameter_types;
        // The declaration shape is aligned operand for operand: leading contexts are already in
        // both lists, and the enclosing instance is prepended to both.
        let mut declared_parameter_types = declared_parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        let mut default_prefix_count = context_parameter_count;
        if let Some((outer_receiver, outer_parameter)) = outer_receiver.zip(outer_parameter) {
            args.insert(0, outer_receiver);
            physical_parameter_types.insert(0, outer_parameter.get());
            declared_parameter_types.insert(0, outer_parameter.get());
            default_prefix_count = default_prefix_count.checked_add(1)?;
        }
        let construction = self.ir.add_expr(IrExpr::New {
            internal: classifier,
            args,
            ctor_params: Some(physical_parameter_types),
            declared_params: Some(declared_parameter_types.into_boxed_slice()),
            ctor_desc: None,
            external_target: Some(declaration),
            defaults: defaults.into_boxed_slice(),
            default_prefix_count,
        });
        self.record_annotation_construction(construction, classifier, annotation, true)?;
        Some(self.wrap_call_statements(statements, construction))
    }

    fn record_annotation_construction(
        &mut self,
        construction: ExprId,
        classifier: crate::types::TypeName,
        annotation: Option<&FirAnnotationConstruction>,
        external: bool,
    ) -> Option<()> {
        let Some(annotation) = annotation else {
            return Some(());
        };
        if annotation.members.len() != annotation.defaults.len() {
            return None;
        }
        let members = annotation
            .members
            .iter()
            .map(|(name, ty)| (name.to_string(), ty.get()))
            .collect::<Vec<_>>();
        let first_default = self.ir.exprs.len();
        let defaults = annotation
            .defaults
            .iter()
            .map(|default| match default {
                Some(default) => self.lower_annotation_default(default).map(Some),
                None => Some(None),
            })
            .collect::<Option<Vec<_>>>()?;
        // The element defaults are the annotation declaration's values, which kotlinc builds
        // without offsets in the implementation class it generates: no node of the construction
        // site's call gives them a position.
        self.ir.settle_positions(
            first_default..self.ir.exprs.len(),
            crate::ir::IrNodePosition::default(),
        );
        let enclosing_class = self
            .body
            .lexical_class_owner()
            .and_then(|owner| self.index.classifier_header(owner))
            .map(|owner| owner.classifier);
        self.ir.annotation_constructions.insert(
            construction,
            crate::ir::IrAnnotationConstruction {
                interface: classifier,
                members,
                arguments: annotation.arguments.clone(),
                defaults,
                scopes: vec![enclosing_class],
                external,
            },
        );
        Some(())
    }

    fn lower_annotation_default(&mut self, default: &FirAnnotationDefaultValue) -> Option<ExprId> {
        match default {
            FirAnnotationDefaultValue::Singleton(classifier) => {
                Some(self.ir.add_expr(IrExpr::SingletonValue {
                    classifier: *classifier,
                }))
            }
            FirAnnotationDefaultValue::Constant(constant) => {
                Some(self.ir.add_expr(IrExpr::Const(match constant {
                    FirConstant::Int(value) => IrConst::Int(i32::try_from(*value).ok()?),
                    FirConstant::Long(value) | FirConstant::ULong(value) => IrConst::Long(*value),
                    FirConstant::UInt(value) => IrConst::Int(u32::try_from(*value).ok()? as i32),
                    FirConstant::Double(value) => IrConst::Double(*value),
                    FirConstant::Float(value) => IrConst::Float(*value),
                    FirConstant::Boolean(value) => IrConst::Boolean(*value),
                    FirConstant::String(value) => IrConst::String(value.clone()),
                    FirConstant::Char(value) => IrConst::Char(*value),
                    FirConstant::Null => IrConst::Null,
                })))
            }
            FirAnnotationDefaultValue::EnumEntry { classifier, name } => {
                Some(self.ir.add_expr(IrExpr::EnumEntry {
                    classifier: *classifier,
                    name: name.clone(),
                    self_receiver: None,
                }))
            }
            FirAnnotationDefaultValue::KClass(classifier) => {
                Some(self.ir.add_expr(IrExpr::KClassLiteral {
                    classifier: Some(*classifier),
                    value: None,
                    type_argument: classifier.ty_param_name().is_some(),
                }))
            }
            FirAnnotationDefaultValue::Array {
                array_type,
                elements,
            } => {
                let elements = elements
                    .iter()
                    .map(|element| self.lower_annotation_default(element))
                    .collect::<Option<Vec<_>>>()?;
                let spreads = vec![false; elements.len()];
                Some(self.ir.add_expr(IrExpr::Vararg {
                    array_type: *array_type,
                    spreads,
                    elements,
                    spreads_read_when_filled: Default::default(),
                }))
            }
            FirAnnotationDefaultValue::Annotation {
                constructor,
                classifier,
                members,
                values,
                defaults,
                arguments,
            } => {
                if members.len() != values.len() || members.len() != defaults.len() {
                    return None;
                }
                let mut args = Vec::new();
                let mut omitted_defaults = Vec::new();
                for (ordinal, value) in values.iter().enumerate() {
                    let ordinal_u32 = u32::try_from(ordinal).ok()?;
                    if arguments.omits(ordinal_u32) && defaults[ordinal].is_some() {
                        omitted_defaults.push(ordinal_u32);
                    } else {
                        args.push(self.lower_annotation_default(value)?);
                    }
                }
                let lowered_defaults = defaults
                    .iter()
                    .map(|default| match default {
                        Some(default) => self.lower_annotation_default(default).map(Some),
                        None => Some(None),
                    })
                    .collect::<Option<Vec<_>>>()?;
                let ctor_params = members.iter().map(|(_, ty)| *ty).collect();
                let construction = self.ir.add_expr(IrExpr::New {
                    internal: *classifier,
                    args,
                    ctor_params: Some(ctor_params),
                    declared_params: None,
                    ctor_desc: None,
                    external_target: None,
                    defaults: omitted_defaults.into_boxed_slice(),
                    default_prefix_count: 0,
                });
                if let Some(constructor) = *constructor {
                    self.ir
                        .module_constructions
                        .selected
                        .insert(construction, constructor);
                }
                self.ir.annotation_constructions.insert(
                    construction,
                    crate::ir::IrAnnotationConstruction {
                        interface: *classifier,
                        members: members.clone(),
                        arguments: arguments.clone(),
                        defaults: lowered_defaults,
                        // Evaluated where the constructions omitting this element are.
                        scopes: Vec::new(),
                        external: constructor.is_none(),
                    },
                );
                Some(construction)
            }
        }
    }

    pub(super) fn module_constructor_call(
        &mut self,
        request: ModuleConstructorRequest<'_>,
    ) -> Option<ExprId> {
        let ModuleConstructorRequest {
            classifier,
            constructor,
            argument_parameter_types,
            declaration_parameter_types,
            primary_in_current_file,
            target,
            context_parameter_count,
            outer_receiver,
            external_capture_arguments,
            arguments,
            annotation,
        } = request;
        let mut declaration_parameter_types = declaration_parameter_types.to_vec();
        let selected = self.selected_semantic_operands(SelectedOperandRequest {
            receiver_ty: None,
            parameter_types: argument_parameter_types,
            dispatch_receiver: None,
            extension_receiver: None,
            arguments,
            defaults: SelectedDefaultMode::Omit,
            preserve_inline_lambdas: false,
            extension_receiver_parameter: None,
            mode: SelectedOperandMode::DirectWhenOrdered,
        });
        crate::trace_compiler!(
            "lower",
            "module constructor classifier={classifier} parameters={argument_parameter_types:?} arguments={arguments:?} selected={}",
            selected.is_some(),
        );
        let SelectedSemanticOperands {
            statements,
            receiver,
            mut args,
            mut defaults,
        } = selected?;
        debug_assert!(receiver.is_none());
        if context_parameter_count as usize > argument_parameter_types.len() {
            return None;
        }
        for parameter in &mut defaults {
            *parameter = parameter.checked_sub(context_parameter_count)?;
        }
        let mut default_prefix_count = context_parameter_count;
        if let Some(outer_receiver) = outer_receiver {
            let declaration = self.index.classifier_declaration(classifier)?;
            let outer = self.index.enclosing_owner_classifier(declaration)?;
            args.insert(0, outer_receiver);
            let outer = Ty::obj_name(outer.classifier);
            declaration_parameter_types.insert(0, outer);
            default_prefix_count += 1;
        }
        if let Some(captures) = external_capture_arguments {
            let capture_count = captures.len() as u32;
            args.splice(0..0, captures.iter().map(|(value, _)| *value));
            declaration_parameter_types.splice(0..0, captures.iter().map(|(_, ty)| *ty));
            default_prefix_count += capture_count;
        } else if let Some(captures) = self.local_class_captures.get(&classifier) {
            let capture_count = captures.len() as u32;
            args.splice(0..0, captures.iter().map(|(value, _)| *value));
            declaration_parameter_types.splice(0..0, captures.iter().map(|(_, ty)| *ty));
            default_prefix_count += capture_count;
        }
        let declared_parameters = declaration_parameter_types.clone().into_boxed_slice();
        let construction = self.ir.add_expr(IrExpr::New {
            internal: classifier,
            args,
            ctor_params: (!primary_in_current_file).then_some(declaration_parameter_types),
            declared_params: Some(declared_parameters),
            ctor_desc: None,
            external_target: None,
            defaults: defaults.into_boxed_slice(),
            default_prefix_count,
        });
        self.ir.construction_targets.insert(construction, target);
        self.ir
            .module_constructions
            .selected
            .insert(construction, constructor);
        self.record_annotation_construction(construction, classifier, annotation, false)?;
        Some(self.wrap_call_statements(statements, construction))
    }

    /// A receiver operand (dispatch or extension) of a same-file or inline call whose declaration
    /// takes it as `declared`, selected as `specialized`: passed in place when ordered or
    /// non-effectful, or held in a temporary at its evaluated representation when reordered with
    /// effects, and coerced to a reference where the call takes a scalar receiver as one.
    pub(super) fn inline_receiver_operand(
        &mut self,
        receiver: ExprId,
        declared: Ty,
        specialized: Ty,
        direct: bool,
        statements: &mut Vec<ExprId>,
        boundary_coercions: Option<&mut Vec<ExprId>>,
    ) -> ExprId {
        let receiver = if direct || self.passes_reordered_operand_in_place(receiver) {
            // Passed in place, a scalar receiver the declaration takes as a reference
            // (`Int?.inc()` on an `Int` value) is boxed here; when spilled as a reordered
            // operand, `spill_reordered_operand` keeps the unboxed temporary and boxes at replay.
            let operand = self.ir.carried_type(receiver);
            let receiver = self.direct_call_operand(receiver, specialized);
            if operand.is_some_and(|operand| !operand.is_reference()) && specialized.is_reference()
            {
                self.ir.add_expr(IrExpr::type_op(
                    IrTypeOp::ImplicitCoercion,
                    receiver,
                    specialized,
                ))
            } else {
                receiver
            }
        } else {
            self.spill_reordered_operand(receiver, specialized, statements)
        };
        if !specialized.is_reference() && declared.is_reference() {
            let coercion = self.ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                receiver,
                declared,
            ));
            if let Some(boundary_coercions) = boundary_coercions {
                boundary_coercions.push(coercion);
            }
            coercion
        } else {
            receiver
        }
    }

    /// Normalize source-order checked arguments into physical parameter order. An already ordered
    /// operand stream stays direct; a reordered stream is first moved to body-local temporaries so
    /// named arguments cannot reorder user effects. Default and vararg decisions are consumed here
    /// rather than reconstructed by the backend.
    pub(super) fn same_file_call(
        &mut self,
        call: SameFileCall<'_>,
    ) -> Option<Result<ExprId, FirLoweringFailure>> {
        let SameFileCall {
            target,
            dispatch,
            extension_receiver,
            arguments,
            specialized_parameters,
            substitutions,
            source_line,
        } = call;
        let DispatchOperand {
            receiver: dispatch_receiver,
            class: dispatch_class,
        } = dispatch;
        let callable = self.index.callable(target)?;
        let declaration = self.index.declaration_anchor(callable.declaration)?;
        if declaration.kind != DeclarationKind::Function {
            return None;
        }
        let signature = self.index.signature(callable.declaration)?;
        let declaration_flags = self.index.declaration_header(callable.declaration)?.flags;
        let declared_receiver = self.index.callable_receiver(callable);
        let companion_associated =
            declared_receiver.is_some_and(|receiver| receiver.value().is_none());
        let suspend = declaration_flags.has(crate::fir::DeclarationFlags::SUSPEND);
        if companion_associated && extension_receiver.is_some() {
            return None;
        }
        let declared_extension_receiver =
            declared_receiver.and_then(crate::fir::DeclaredReceiver::value);
        let function = self.ir.checked_callable_functions.get(&target).copied();
        let enum_entry_class = declaration
            .owner
            .and_then(|owner| self.ir.checked_enum_entry_classes.get(&owner).copied());
        let mut statements = Vec::new();
        // kotlinc passes a call's operands in physical order: the context arguments, then the
        // extension receiver, then the value arguments. A receiver-ordered context argument
        // (`receiver().f(context = value())`) is evaluated after the receiver, as it is written,
        // so one with an effect to order reorders the call unless the receiver itself has none.
        let context_count = callable.shape.context_parameter_count;
        let receiver_precedes_contexts = extension_receiver.is_none_or(|receiver| {
            self.passes_reordered_operand_in_place(receiver)
                || arguments.iter().all(|argument| match argument {
                    IrCheckedArgument::Expression {
                        parameter,
                        value,
                        context,
                    } => {
                        *parameter >= context_count
                            || *context != IrContextArgumentRole::AfterReceiver
                            || self.passes_reordered_operand_in_place(*value)
                    }
                    IrCheckedArgument::Default { .. } | IrCheckedArgument::Vararg { .. } => true,
                })
        });
        let direct = argument_boundaries::follow_parameter_order(arguments, None)
            && receiver_precedes_contexts;
        let bindings = substitutions
            .iter()
            .filter_map(|substitution| match substitution.parameter {
                crate::fir::FirTypeParameterRef::Module(parameter) => self
                    .index
                    .type_parameter_semantic_name(parameter)
                    .map(|name| (name.to_owned(), substitution.value.get())),
                crate::fir::FirTypeParameterRef::External { .. } => None,
            })
            .collect::<crate::fx_hash::HashMap<_, _>>();

        let dispatch_receiver = match dispatch_receiver {
            Some(receiver) if direct || self.passes_reordered_operand_in_place(receiver) => {
                let classifier = self.index.enclosing_classifier(callable.declaration)?;
                Some(self.direct_call_operand(receiver, Ty::obj_name(classifier.classifier)))
            }
            Some(receiver) => {
                // A held receiver keeps the class it statically has, as kotlinc's temporary does.
                let classifier = self.index.enclosing_classifier(callable.declaration)?;
                let semantic_receiver =
                    Ty::obj_name(dispatch_class.unwrap_or(classifier.classifier));
                let storage_receiver = self.ir.physical_type(receiver).unwrap_or(semantic_receiver);
                Some(self.spill_reordered_operand(receiver, storage_receiver, &mut statements))
            }
            None => None,
        };
        let mut boundary_coercions = Vec::new();
        let extension_receiver = match extension_receiver {
            Some(receiver) => {
                let ty = declared_extension_receiver?.get();
                let specialized = crate::types::ty_subst_keep_unbound(ty, &bindings);
                Some(self.inline_receiver_operand(
                    receiver,
                    ty,
                    specialized,
                    direct,
                    &mut statements,
                    Some(&mut boundary_coercions),
                ))
            }
            None => None,
        };

        let declared_parameters = signature
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        let normalized = self.normalize_checked_arguments(
            specialized_parameters,
            arguments,
            CheckedArgumentPolicy::SameFileInline {
                declared_parameters: &declared_parameters,
                inline: callable.is_inline(),
            },
            direct,
            true,
        )?;
        statements.extend(normalized.statements);
        boundary_coercions.extend(normalized.boundary_coercions);
        let mut slots = normalized.slots;
        let mut inline_lambdas = normalized.inline_lambdas;

        let extension_position = context_count as usize;
        if let Some(receiver) = extension_receiver {
            if extension_position > slots.len() {
                return None;
            }
            slots.insert(extension_position, Some(receiver));
            inline_lambdas.insert(extension_position, None);
        }
        let default_argument_positions = slots
            .iter()
            .enumerate()
            .filter_map(|(position, argument)| {
                argument
                    .is_none()
                    .then(|| u32::try_from(position).ok())
                    .flatten()
            })
            .collect::<Vec<_>>();
        let has_defaults = slots.iter().any(Option::is_none);
        let inherited_default_provider = has_defaults
            .then(|| self.index.callable_default_provider(target))
            .flatten();
        let default_provider = inherited_default_provider
            .unwrap_or(crate::fir::ResolvedFunctionOverrideTarget::Module(target));
        let default_dispatch_receiver_ty = match default_provider {
            crate::fir::ResolvedFunctionOverrideTarget::Module(provider) => self
                .index
                .callable(provider)
                .and_then(|provider| self.index.enclosing_classifier(provider.declaration))
                .map(|classifier| Ty::obj_name(classifier.classifier)),
            crate::fir::ResolvedFunctionOverrideTarget::External(_) => self
                .index
                .enclosing_classifier(callable.declaration)
                .map(|classifier| Ty::obj_name(classifier.classifier)),
        };
        let mut selected_parameter_types = specialized_parameters.to_vec();
        if let Some(receiver) = declared_extension_receiver {
            selected_parameter_types.insert(
                extension_position,
                crate::types::ty_subst_keep_unbound(receiver.get(), &bindings),
            );
        }
        // Keep the declaration's unspecialized signature separate from the selected semantic
        // argument/result types. A sibling generic member `fun <T> id(T): T`, selected as
        // `id<String>`, still links as `(Object)Object`; the expression-level coercion below turns
        // that physical result into `String`.
        let mut declaration_parameter_types = signature
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        if let Some(receiver) = declared_extension_receiver {
            declaration_parameter_types.insert(extension_position, receiver.get());
        }
        let selected_declaration_parameter_types = declaration_parameter_types.clone();
        let declaration_result = signature.result.get();
        // kotlinc inlines every call of a same-module inline function, whichever class declares
        // it: the checked template is cloned here with its receiver as an explicit operand, and a
        // target backend adds the synthetic accessors its private member uses need.
        crate::trace_compiler!(
            "lower",
            "same-file call target={target:?} inline={} function={function:?} defaults={has_defaults} substitutions={substitutions:?}"
            , callable.is_inline()
        );
        // A call that takes its defaults from an overridden declaration dispatches through that
        // declaration's default stub, as kotlinc's does, so it expands nothing here. Any other call
        // either stays a call the backend inlines from the callee's compiled body, or expands the
        // callee's template here.
        // A function the file declares inlines its compiled `$default` stub when the call omits
        // arguments, as kotlinc does; a template of another file still expands.
        let inlines_default_stub = has_defaults
            && function
                .is_some_and(|function| !self.ir.foreign_inline_templates.contains(&function));
        let route = (callable.is_inline() && inherited_default_provider.is_none()).then(|| {
            self.same_module_inline_route(target, function, has_defaults && !inlines_default_stub)
        });
        if let Some(inline_route::InlineCallRoute::Expansion(reason)) = route {
            crate::trace_compiler!(
                "lower",
                "inline call target={target:?} expanded: {reason:?}"
            );
            let declined = FirLoweringFailure::InlineExpansionDeclined(target);
            let Some(function) = function else {
                return Some(Err(declined));
            };
            let mut operands =
                Vec::with_capacity(slots.len() + usize::from(dispatch_receiver.is_some()));
            let mut inlined_lambda_operands =
                Vec::with_capacity(inline_lambdas.len() + usize::from(dispatch_receiver.is_some()));
            if let Some(receiver) = dispatch_receiver {
                operands.push(Some(receiver));
                inlined_lambda_operands.push(None);
            }
            operands.extend(slots.iter().copied());
            inlined_lambda_operands.extend(inline_lambdas.iter().copied());
            let first_generated = self.ir.exprs.len();
            let mut malformed_anonymous = None;
            let Some(inlined) = self.inline_same_file_call(
                &super::inlining::InlineCallee::Module(target),
                function,
                &operands,
                &inlined_lambda_operands,
                substitutions,
                &mut malformed_anonymous,
            ) else {
                return Some(Err(malformed_anonymous.unwrap_or(declined)));
            };
            if let Some(source_line) = source_line {
                for expression in first_generated..self.ir.exprs.len() {
                    self.ir
                        .record_inline_copy_call_line(expression as u32, source_line);
                }
            }
            // The expansion is the callee's code, which kotlinc's inliner copies with the callee's
            // own lines: what it copied keeps the template's positions, and what it built to bind
            // operands and splice lambdas has none of the call's.
            self.settle_inline_expansion_positions(first_generated);
            let expanded = if statements.is_empty() {
                inlined
            } else {
                self.ir.add_expr(IrExpr::Block {
                    stmts: statements,
                    value: Some(inlined),
                })
            };
            self.ir.inline_regions.insert(expanded);
            self.ir.record_inline_expansion(expanded, target);
            return Some(Ok(expanded));
        }
        let physical_function =
            function.filter(|function| !self.ir.foreign_inline_templates.contains(function));
        let call = match dispatch_receiver {
            Some(receiver)
                if physical_function.is_some() && inherited_default_provider.is_none() =>
            {
                let function = physical_function.expect("same-file callable realization");
                let class = match enum_entry_class {
                    Some(class) => class,
                    None => {
                        let classifier = self.index.enclosing_classifier(callable.declaration)?;
                        self.ir
                            .checked_classifier_classes
                            .get(&classifier.declaration)
                            .copied()?
                    }
                };
                let method = self.ir.classes[class as usize]
                    .methods
                    .iter()
                    .position(|candidate| *candidate == function)?
                    as u32;
                let receiver = if enum_entry_class.is_some() {
                    self.ir.add_expr(IrExpr::type_op(
                        crate::ir::IrTypeOp::Cast,
                        receiver,
                        Ty::obj_name(self.ir.classes[class as usize].fq_name_id()),
                    ))
                } else {
                    receiver
                };
                let type_arguments = match self.local_call_type_arguments(function, substitutions) {
                    Ok(type_arguments) => type_arguments,
                    Err(error) => return Some(Err(error)),
                };
                self.ir.add_expr(IrExpr::MethodCall {
                    class,
                    index: method,
                    receiver,
                    args: slots,
                    type_arguments,
                })
            }
            Some(receiver) if !has_defaults => {
                let classifier = self.index.enclosing_classifier(callable.declaration)?;
                let flags = self.index.declaration_header(classifier.declaration)?.flags;
                self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::Virtual {
                        owner: classifier.classifier,
                        name: self.index.callable_name(target)?.to_owned(),
                        descriptor: String::new(),
                        params: Some((declaration_parameter_types, declaration_result)),
                        interface: flags.has(crate::fir::DeclarationFlags::INTERFACE),
                        module_target: Some(target),
                        target: Some(crate::ir::IrVirtualTarget::Function(
                            crate::fir::ResolvedFunctionOverrideTarget::Module(target),
                        )),
                    }),
                    dispatch_receiver: Some(receiver),
                    args: slots.into_iter().collect::<Option<Vec<_>>>()?,
                })
            }
            Some(receiver)
                if physical_function.is_none() || inherited_default_provider.is_some() =>
            {
                // Preserve the checked source call. A target backend owns the static bridge, masks,
                // marker parameter, and dispatch-receiver placement.
                self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::ModuleWithDefaults {
                        target,
                        default_provider,
                        name: self.index.callable_name(target)?.to_owned(),
                        params: declaration_parameter_types,
                        ret: declaration_result,
                        defaults: default_argument_positions.clone().into_boxed_slice(),
                        dispatch_receiver_ty: default_dispatch_receiver_ty,
                        extension_receiver_parameter: declared_extension_receiver.map(|_| {
                            u32::try_from(extension_position).expect("too many source parameters")
                        }),
                    }),
                    dispatch_receiver: Some(receiver),
                    args: slots.into_iter().flatten().collect(),
                })
            }
            Some(_) => return None,
            None if has_defaults => {
                if let Some(function) = physical_function {
                    let type_arguments =
                        match self.local_call_type_arguments(function, substitutions) {
                            Ok(type_arguments) => type_arguments,
                            Err(error) => return Some(Err(error)),
                        };
                    self.ir.add_expr(IrExpr::Call {
                        callee: Box::new(Callee::LocalWithDefaults {
                            function,
                            defaults: default_argument_positions.clone().into_boxed_slice(),
                            type_arguments,
                        }),
                        dispatch_receiver: None,
                        args: slots.into_iter().flatten().collect(),
                    })
                } else {
                    self.ir.add_expr(IrExpr::Call {
                        callee: Box::new(Callee::ModuleWithDefaults {
                            target,
                            default_provider,
                            name: self.index.callable_name(target)?.to_owned(),
                            params: declaration_parameter_types,
                            ret: declaration_result,
                            defaults: default_argument_positions.clone().into_boxed_slice(),
                            dispatch_receiver_ty: None,
                            extension_receiver_parameter: declared_extension_receiver.map(|_| {
                                u32::try_from(extension_position)
                                    .expect("too many source parameters")
                            }),
                        }),
                        dispatch_receiver: None,
                        args: slots.into_iter().flatten().collect(),
                    })
                }
            }
            None if !has_defaults && physical_function.is_some() => {
                let function = physical_function.expect("same-file callable realization");
                let type_arguments = match self.local_call_type_arguments(function, substitutions) {
                    Ok(type_arguments) => type_arguments,
                    Err(error) => return Some(Err(error)),
                };
                self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::Local {
                        function,
                        type_arguments,
                    }),
                    dispatch_receiver: None,
                    args: slots.into_iter().collect::<Option<Vec<_>>>()?,
                })
            }
            None if !has_defaults => self.ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Module {
                    target,
                    name: self.index.callable_name(target)?.to_owned(),
                    params: declaration_parameter_types,
                    ret: declaration_result,
                }),
                dispatch_receiver: None,
                args: slots.into_iter().collect::<Option<Vec<_>>>()?,
            }),
            None => return None,
        };
        if route == Some(inline_route::InlineCallRoute::CompiledBody) {
            let function = function.expect("a compiled-body route names the callee's template");
            self.ir.record_compiled_inline_call(call, function);
            self.record_compiled_type_arguments(call, function, substitutions);
        }
        argument_boundaries::record(
            self.ir,
            call,
            &selected_declaration_parameter_types,
            &default_argument_positions,
            &boundary_coercions,
        );
        // Preserve the declaration's unspecialized result on the concrete call node. Value-class
        // realization needs this checked distinction: a member declared to return `X` yields X's raw
        // carrier, while a generic `T` merely specialized to `X` yields a boxed value across erasure.
        // External/library calls publish the same fact in their respective constructors.
        self.ir.call_declared_ret.insert(call, declaration_result);
        // A call inlined from the compiled `$default` stub names each declared parameter, omitted
        // ones included, as the stub's operands do.
        if !has_defaults || route == Some(inline_route::InlineCallRoute::CompiledBody) {
            self.ir.call_declared_params.insert(
                call,
                selected_declaration_parameter_types.into_boxed_slice(),
            );
        }
        if dispatch_receiver.is_some() && !has_defaults {
            self.record_dispatch_class(call, dispatch_class);
            self.ir.module_member_accesses.insert(
                call,
                crate::ir::IrModuleMemberAccess::Callable {
                    target,
                    selected_parameters: selected_parameter_types.into_boxed_slice(),
                },
            );
        }
        // A sibling-source callable is realized into `CrossFile` only after common lowering. Keep
        // its checked suspend behavior on the concrete expression now, while the stable module
        // declaration is still available; JVM coroutine lowering must append the continuation and
        // must not infer suspendness from the eventual method name or descriptor.
        if suspend {
            self.ir.suspend_calls.insert(call, signature.result.get());
        }
        Some(Ok(self.wrap_call_statements(statements, call)))
    }

    /// Checked type arguments passed to a same-file generic `function`, in the order of its
    /// declared type parameters. Fails unless every own parameter of `function` has a single
    /// checked substitution.
    fn local_call_type_arguments(
        &self,
        function: crate::ir::FunId,
        substitutions: &[crate::fir::FirTypeSubstitution],
    ) -> Result<Box<[Ty]>, super::FirLoweringFailure> {
        checked_local_call_type_arguments(self.ir, self.index, function, substitutions)
    }

    /// Consume the checker's parameter mapping once for all ordinary source calls. This is the
    /// only lowering operation that groups repeated vararg fragments, preserves source evaluation
    /// order, and distinguishes an omitted default from an expression. Call kinds may choose how a
    /// present value crosses their semantic boundary, but must not reimplement argument mapping.
    fn normalize_checked_arguments(
        &mut self,
        parameter_types: &[Ty],
        arguments: &[IrCheckedArgument],
        policy: CheckedArgumentPolicy<'_>,
        direct: bool,
        // Whether operands are stored only because named arguments reorder them, so the ones
        // kotlinc passes in place may stay there.
        passable: bool,
    ) -> Option<NormalizedCheckedArguments> {
        let mut statements = Vec::new();
        let mut inline_lambdas = vec![None; parameter_types.len()];
        let mut defaults = Vec::new();
        let mut boundary_coercions = Vec::new();
        let implicit_context_values = arguments
            .iter()
            .filter_map(|argument| match argument {
                IrCheckedArgument::Expression {
                    value,
                    context: IrContextArgumentRole::Implicit,
                    ..
                } => Some(*value),
                _ => None,
            })
            .collect::<Vec<_>>();
        let slots = materialize_checked_arguments(
            arguments,
            parameter_types.len(),
            |parameter| Some(parameter as usize),
            |parameter, argument| {
                let parameter_ty = *parameter_types.get(parameter)?;
                match argument {
                    CheckedArgumentValue::Expression(value) => {
                        let preserve = match policy {
                            CheckedArgumentPolicy::Selected {
                                preserve_inline_lambdas,
                                ..
                            } => preserve_inline_lambdas && inline_argument_stays(self.ir, value),
                            CheckedArgumentPolicy::SameFileInline { inline, .. } => {
                                inline && inline_argument_stays(self.ir, value)
                            }
                        };
                        if matches!(policy, CheckedArgumentPolicy::SameFileInline { .. })
                            && preserve
                        {
                            inline_lambdas[parameter] = Some(value);
                        }
                        if let IrExpr::Lambda { impl_fn, .. } = *self.ir.expr(value) {
                            if preserve {
                                self.ir.facts_mut(impl_fn).inlined_by_callee = true;
                            }
                        }
                        let value = if preserve || self.ir.is_delegated_property_operand(value) {
                            value
                        } else if direct
                            || (passable
                                && (implicit_context_values.contains(&value)
                                    || self.passes_reordered_operand_in_place(value)))
                        {
                            self.direct_call_operand(value, parameter_ty)
                        } else if passable {
                            self.spill_reordered_operand(value, parameter_ty, &mut statements)
                        } else {
                            self.spill_materialized_operand(value, parameter_ty, &mut statements)
                        };
                        Some(match policy {
                            CheckedArgumentPolicy::SameFileInline {
                                declared_parameters,
                                ..
                            } => {
                                let declared = *declared_parameters.get(parameter)?;
                                if !parameter_ty.is_reference() && declared.is_reference() {
                                    let coercion = self.ir.add_expr(IrExpr::type_op(
                                        IrTypeOp::ImplicitCoercion,
                                        value,
                                        declared,
                                    ));
                                    boundary_coercions.push(coercion);
                                    coercion
                                } else {
                                    value
                                }
                            }
                            CheckedArgumentPolicy::Selected { .. } => value,
                        })
                    }
                    CheckedArgumentValue::VarargElement {
                        value,
                        array_type,
                        spread,
                    } => {
                        let element_ty = array_type.array_read_elem()?;
                        Some(if direct {
                            self.direct_call_operand(
                                value,
                                if spread { array_type } else { element_ty },
                            )
                        } else {
                            self.spill_call_operand(
                                value,
                                if spread { array_type } else { element_ty },
                                &mut statements,
                            )
                        })
                    }
                }
            },
        )?;
        let slots = slots
            .into_iter()
            .enumerate()
            .map(|(parameter, slot)| match slot {
                CheckedArgumentSlot::Missing => Some(None),
                CheckedArgumentSlot::Expression(value) => Some(Some(value)),
                CheckedArgumentSlot::Default(ordinal) => match policy {
                    CheckedArgumentPolicy::Selected {
                        defaults:
                            mode @ (SelectedDefaultMode::Omit | SelectedDefaultMode::Materialize),
                        ..
                    } => {
                        defaults.push(ordinal);
                        if mode == SelectedDefaultMode::Omit {
                            Some(None)
                        } else {
                            let parameter_ty = *parameter_types.get(parameter)?;
                            Some(Some(self.ir.add_expr(IrExpr::Const(
                                IrConst::zero_for_value_type(parameter_ty),
                            ))))
                        }
                    }
                    CheckedArgumentPolicy::Selected {
                        defaults: SelectedDefaultMode::Reject,
                        ..
                    } => None,
                    CheckedArgumentPolicy::SameFileInline { .. } => Some(None),
                },
                CheckedArgumentSlot::Vararg {
                    array_type,
                    elements,
                    spreads,
                    source_line,
                } => Some(Some(super::checked_arguments::vararg_value(
                    self.ir,
                    array_type,
                    elements,
                    spreads,
                    source_line,
                ))),
            })
            .collect::<Option<Vec<_>>>()?;
        Some(NormalizedCheckedArguments {
            statements,
            slots,
            inline_lambdas,
            defaults,
            boundary_coercions,
        })
    }

    pub(super) fn spill_call_operand(
        &mut self,
        value: ExprId,
        ty: Ty,
        statements: &mut Vec<ExprId>,
    ) -> ExprId {
        let (declaration, temporary) = self.value_temporary(value, ty);
        self.ir.call_operand_bindings.insert(declaration);
        statements.push(declaration);
        let read = self.ir.add_expr(IrExpr::GetValue(temporary));
        // This read is generated while normalizing checked argument evaluation order, so it has no
        // source FIR node of its own. Preserve the already-specialized semantic operand type anyway:
        // a backend may need to distinguish `UInt` from its `int` carrier when the selected
        // declaration stores the value in an erased reference slot.
        self.ir.set_logical_type(read, ty);
        read
    }

    /// Preserve the checker-selected logical operand type on the allocation-free ordered path.
    /// Any representation-changing conversion is already explicit on the checked FIR receiver or
    /// argument and was lowered before this point. The consumer's selected parameter is already on
    /// the call node; writing it onto `value` would mutate the producer's semantic type (`Char - Int`
    /// consumed by `compareTo(Int)` must remain `Char`).
    fn direct_call_operand(&mut self, value: ExprId, _target: Ty) -> ExprId {
        value
    }
}

/// Checked type arguments passed to a same-file generic `function`, in the order of its own
/// declared type parameters (excluding captured enclosing parameters). Fails cleanly if a generic
/// call lacks an unambiguous checked substitution for every own parameter.
pub(super) fn checked_local_call_type_arguments(
    ir: &crate::ir::IrFile,
    index: &crate::fir::ResolvedModuleIndex,
    function: crate::ir::FunId,
    substitutions: &[crate::fir::FirTypeSubstitution],
) -> Result<Box<[Ty]>, super::FirLoweringFailure> {
    checked_call_type_arguments(
        ir,
        index,
        function,
        substitutions.iter().map(|substitution| {
            (
                substitution.parameter,
                substitution.value.get(),
                substitution
                    .additional_bounds
                    .iter()
                    .map(|bound| bound.get()),
            )
        }),
    )
}

pub(super) fn checked_ir_call_type_arguments(
    ir: &crate::ir::IrFile,
    index: &crate::fir::ResolvedModuleIndex,
    function: crate::ir::FunId,
    substitutions: &[crate::ir::IrCheckedSubstitution],
) -> Result<Box<[Ty]>, super::FirLoweringFailure> {
    checked_call_type_arguments(
        ir,
        index,
        function,
        substitutions.iter().map(|substitution| {
            (
                substitution.parameter,
                substitution.value,
                substitution.additional_bounds.iter().copied(),
            )
        }),
    )
}

fn checked_call_type_arguments<B>(
    ir: &crate::ir::IrFile,
    index: &crate::fir::ResolvedModuleIndex,
    function: crate::ir::FunId,
    substitutions: impl IntoIterator<Item = (crate::fir::FirTypeParameterRef, Ty, B)>,
) -> Result<Box<[Ty]>, super::FirLoweringFailure>
where
    B: IntoIterator<Item = Ty>,
{
    let Some(signature) = ir.signatures.get(&function) else {
        return Ok(Box::default());
    };
    let declared = signature
        .declared_type_parameters()
        .map(|formal| formal.semantic_name.as_str())
        .collect::<Vec<_>>();
    if declared.is_empty() {
        return Ok(Box::default());
    }
    let arguments =
        bind_declared_type_arguments(index, &declared, substitutions).map_err(|parameter| {
            super::FirLoweringFailure::DuplicateLocalTypeArgument {
                function,
                parameter,
            }
        })?;
    let actual = arguments.iter().flatten().count();
    arguments
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .map(Vec::into_boxed_slice)
        .ok_or(super::FirLoweringFailure::MissingLocalTypeArguments {
            function,
            expected: declared.len(),
            actual,
        })
}

/// Binds each declared type parameter, named by its semantic name, to its single checked
/// substitution. A slot stays `None` when the call has no substitution for it; the error is the
/// semantic name of a parameter substituted twice.
pub(super) fn bind_declared_type_arguments<B>(
    index: &crate::fir::ResolvedModuleIndex,
    declared: &[&str],
    substitutions: impl IntoIterator<Item = (crate::fir::FirTypeParameterRef, Ty, B)>,
) -> Result<Vec<Option<Ty>>, String>
where
    B: IntoIterator<Item = Ty>,
{
    let mut arguments = vec![None; declared.len()];
    for (parameter, primary, additional_bounds) in substitutions {
        let crate::fir::FirTypeParameterRef::Module(parameter) = parameter else {
            continue;
        };
        let Some(semantic) = index.type_parameter_semantic_name(parameter) else {
            continue;
        };
        let Some(slot) = declared.iter().position(|formal| *formal == semantic) else {
            continue;
        };
        if arguments[slot].is_some() {
            return Err(semantic.to_owned());
        }
        let mut additional = additional_bounds.into_iter().peekable();
        let value = if additional.peek().is_none() {
            primary
        } else {
            let mut parts = vec![primary];
            parts.extend(additional);
            Ty::intersection(&parts)
        };
        arguments[slot] = Some(value);
    }
    Ok(arguments)
}

/// A lambda literal, or a callable reference whose adapter is that literal, stays in the argument
/// position. Spilling either would be the function object the splice is there to avoid.
fn inline_argument_stays(ir: &crate::ir::IrFile, value: ExprId) -> bool {
    match ir.expr(value) {
        IrExpr::Lambda {
            inline_body: Some(_),
            ..
        } => true,
        IrExpr::CallableReference(_) => inline_argument_template(ir, value).is_some(),
        _ => false,
    }
}

/// The inline template of a lambda, or of a callable reference whose adapter is that template and
/// whose selected declaration is not itself suspend. The reference's target is not consulted: the adapter's captures, bound receiver, and
/// one returned value are the invocation. A stored reference never reaches this helper.
pub(crate) fn inline_argument_template(
    ir: &crate::ir::IrFile,
    expression: ExprId,
) -> Option<(u32, Vec<ExprId>, ExprId, usize)> {
    let expression_node = ir.expr(expression).clone();
    match expression_node {
        IrExpr::Lambda {
            impl_fn,
            captures,
            inline_body: Some(inline_body),
            arity,
            ..
        } => Some((impl_fn, captures, inline_body, usize::from(arity))),
        IrExpr::Lambda {
            impl_fn,
            captures,
            inline_body: None,
            arity,
            ..
        } if ir.lambda_class_provenance(impl_fn)
            == Some(crate::ir::type_reflection::LambdaClassProvenance::SynthesizedAdapter) =>
        {
            let arity = usize::from(arity);
            let function = ir.functions.get(impl_fn as usize)?;
            let body = function.body?;
            let inline_body = *ir.callable_reference_adapter_results.get(&body)?;
            let body_arity = function.params.len();
            if body_arity != arity + captures.len() {
                return None;
            }
            Some((impl_fn, captures, inline_body, arity))
        }
        IrExpr::CallableReference(_) => ir.callable_reference_inline_template(expression),
        _ => None,
    }
}

pub(super) use crate::inline_expansion::rehome_inline_body_values;

/// The line a spliced block body starts on: the first statement's line, or the start of the first
/// expression it reaches. An implicit coercion writes no line before its operand, so the body
/// starts where that operand does (kotlinc's `InlineOnlySmapSkipper` reads the lambda's first line
/// number).
fn block_start_line(ir: &crate::ir::IrFile, body: ExprId) -> Option<u32> {
    let mut expression = body;
    loop {
        if let Some(line) = ir.statement_line(expression).filter(|&line| line != 0) {
            return Some(line);
        }
        match ir.expr(expression) {
            IrExpr::Block { stmts, value } => expression = *stmts.first().or(value.as_ref())?,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => expression = *arg,
            _ => {
                return ir
                    .start_line(expression)
                    .or_else(|| ir.source_line(expression))
            }
        }
    }
}

/// Inputs for lowering one plugin-introduced module call through [`BodyLowering::same_file_call`].
pub(crate) struct ModuleCallRequest<'a> {
    pub target: CallableId,
    pub dispatch: DispatchOperand,
    pub extension_receiver: Option<ExprId>,
    pub arguments: &'a [IrCheckedArgument],
    pub specialized_parameters: &'a [Ty],
    pub substitutions: &'a [crate::fir::FirTypeSubstitution],
    pub source_line: Option<u32>,
}

/// Lowers one plugin-introduced module call through [`BodyLowering::same_file_call`], publishing
/// cross-file callable headers and preserving argument boundaries, inline routes, suspend markers,
/// and receiver facts.
pub(crate) fn lower_plugin_module_call(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: ModuleCallRequest<'_>,
) -> Option<Result<ExprId, FirLoweringFailure>> {
    if !ir.checked_callable_functions.contains_key(&request.target) {
        super::module_declarations::publish_callable(index, ir, request.target).ok()?;
    }
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        lowering.same_file_call(SameFileCall {
            target: request.target,
            dispatch: request.dispatch,
            extension_receiver: request.extension_receiver,
            arguments: request.arguments,
            specialized_parameters: request.specialized_parameters,
            substitutions: request.substitutions,
            source_line: request.source_line,
        })
    })
}

/// Lowers one plugin-introduced external call through [`BodyLowering::external_call`], preserving
/// inline expansion, argument boundaries, override edges, default ordinals, and receiver facts.
pub(crate) fn lower_plugin_external_call(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: ExternalCallRequest<'_>,
) -> Option<ExprId> {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        lowering.external_call(request)
    })
}

/// Lowers a plugin-introduced unary builtin (`Boolean.not`, unary +/-, `inv`) through
/// [`BodyLowering::lower_unary_op`] and records its `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_unary(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    operation: crate::fir::FirUnaryOperation,
    operand: (ExprId, Ty),
    result: Ty,
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        if let Some(constant) =
            super::constant_evaluation::fold_ir_unary(lowering.ir, operation, operand, result)
        {
            let expr = lowering.ir.add_expr(IrExpr::Const(constant));
            lowering.ir.set_logical_type(expr, result);
            return expr;
        }
        let (operand_id, operand_ty) = operand;
        let (operand_id, effective_ty) = if matches!(
            operation,
            crate::fir::FirUnaryOperation::Identity | crate::fir::FirUnaryOperation::Negate
        ) && operand_ty != result
        {
            let widened = lowering.lower_numeric_conversion(operand_id, result);
            lowering.ir.set_logical_type(widened, result);
            (widened, result)
        } else {
            (operand_id, operand_ty)
        };
        let expr = lowering.lower_unary_op(operation, operand_id, result);
        lowering.ir.set_logical_type(expr, result);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::Unary(operation),
                result,
                operands: vec![effective_ty],
            },
        );
        expr
    })
}

/// Checked operands and operation metadata for a plugin-introduced primitive binary operator.
pub(crate) struct PluginBinaryRequest {
    pub(crate) operation: crate::fir::FirBinaryOperation,
    pub(crate) zero_divisor: Option<crate::ir::ZeroDivisorCheck>,
    pub(crate) lhs: (ExprId, Ty, Ty),
    pub(crate) rhs: (ExprId, Ty, Ty),
    pub(crate) result: Ty,
}

/// Lowers a plugin-introduced primitive binary builtin (arithmetic, bitwise, or shift) through
/// [`BodyLowering::lower_binary_op`] with operand widening and records `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_binary(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: PluginBinaryRequest,
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        if let Some(constant) = super::constant_evaluation::fold_ir_binary(
            lowering.ir,
            request.operation,
            request.lhs,
            request.rhs,
            request.result,
        ) {
            let expr = lowering.ir.add_expr(IrExpr::Const(constant));
            lowering.ir.set_logical_type(expr, request.result);
            return expr;
        }
        let widen = |lowering: &mut BodyLowering<'_>, (id, actual, target): (ExprId, Ty, Ty)| {
            if actual == target {
                return id;
            }
            let converted = lowering.lower_numeric_conversion(id, target);
            lowering.ir.set_logical_type(converted, target);
            converted
        };
        let (_, _, lhs_target) = request.lhs;
        let (_, _, rhs_target) = request.rhs;
        let lhs_id = widen(lowering, request.lhs);
        let rhs_id = widen(lowering, request.rhs);
        let expr = lowering.lower_binary_op(
            request.operation,
            lhs_id,
            rhs_id,
            request.result,
            request.zero_divisor,
            false,
        );
        lowering.ir.set_logical_type(expr, request.result);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::Binary(request.operation),
                result: request.result,
                operands: vec![lhs_target, rhs_target],
            },
        );
        expr
    })
}

/// Lowers a plugin-introduced `String.plus` / `String?.plus` call as a checked
/// [`IrExpr::StringConcat`] template node without inserting a `builtin_calls` provenance entry.
pub(crate) fn lower_plugin_string_plus(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    lhs: (ExprId, Ty),
    rhs: (ExprId, Ty),
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        if let Some(constant) = super::constant_evaluation::fold_ir_binary(
            lowering.ir,
            crate::fir::FirBinaryOperation::Add,
            (lhs.0, lhs.1, lhs.1),
            (rhs.0, rhs.1, rhs.1),
            Ty::String,
        ) {
            let expr = lowering.ir.add_expr(IrExpr::Const(constant));
            lowering.ir.set_logical_type(expr, Ty::String);
            return expr;
        }
        let (lhs_id, lhs_ty) = lhs;
        let (rhs_id, rhs_ty) = rhs;
        lowering.ir.set_logical_type(lhs_id, lhs_ty);
        lowering.ir.set_logical_type(rhs_id, rhs_ty);
        let expr = lowering.ir.add_expr(IrExpr::StringConcat(
            vec![lhs_id, rhs_id],
            crate::ir::IrConcatForm::Template,
        ));
        lowering.ir.set_logical_type(expr, Ty::String);
        expr
    })
}

/// Lowers a plugin-introduced numeric conversion (`toInt`, `toLong`, etc.) through
/// [`BodyLowering::lower_numeric_conversion`] and records its `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_numeric_conversion(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    operand: (ExprId, Ty),
    to: Ty,
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        let (operand_id, operand_ty) = operand;
        let expr = lowering.lower_numeric_conversion(operand_id, to);
        lowering.ir.set_logical_type(expr, to);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::NumericConversion,
                result: to,
                operands: vec![operand_ty],
            },
        );
        expr
    })
}

/// Lowers a plugin-introduced primitive `compareTo` call through [`BodyLowering::intrinsic_call`]
/// with operand widening through [`BodyLowering::lower_numeric_conversion`], recording its
/// `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_primitive_compare(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    operand_ty: Ty,
    lhs: (ExprId, Ty),
    rhs: (ExprId, Ty),
) -> Option<ExprId> {
    let resolved_operand = ResolvedTy::new(operand_ty).ok()?;
    let resolved_int = ResolvedTy::new(Ty::Int).ok()?;
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        let widen = |lowering: &mut BodyLowering<'_>, (value, from): (ExprId, Ty)| {
            if from == operand_ty {
                return value;
            }
            let widened = lowering.lower_numeric_conversion(value, operand_ty);
            lowering.ir.set_logical_type(widened, operand_ty);
            widened
        };
        let lhs = widen(lowering, lhs);
        let rhs = widen(lowering, rhs);
        let fir_intrinsic = crate::fir::FirIntrinsic::PrimitiveCompare {
            operand: resolved_operand,
            direct_relational: false,
        };
        let args = [IrCheckedArgument::Expression {
            parameter: 0,
            value: rhs,
            context: Default::default(),
        }];
        let expr = lowering.intrinsic_call(IntrinsicCall {
            operation: super::checked::lower_fir_intrinsic(&fir_intrinsic),
            receiver_ty: Some(resolved_operand),
            parameters: &[resolved_operand],
            result: resolved_int,
            dispatch_receiver: Some(lhs),
            extension_receiver: None,
            arguments: &args,
        })?;
        lowering.ir.set_logical_type(expr, Ty::Int);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::Intrinsic,
                result: Ty::Int,
                operands: Vec::new(),
            },
        );
        Some(expr)
    })
}

/// Lowers one plugin-introduced dependency property read or write through
/// [`BodyLowering::external_property_access`].
pub(crate) fn lower_plugin_external_property_access(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: ExternalPropertyRequest<'_>,
) -> Option<ExprId> {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        lowering.external_property_access(request)
    })
}

fn with_plugin_lowering<T>(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut super::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    lower: impl FnOnce(&mut BodyLowering<'_>) -> T,
) -> T {
    let body = crate::fir::FirBody::new(crate::fir::BodyOwnerId::from_raw(owner.raw()));
    let next_temporary = crate::inline_expansion::fresh_value_base(ir);
    let mut lowering = BodyLowering::new(
        &body,
        index,
        ir,
        false,
        super::BodyScopes {
            capture_slots: Default::default(),
            local_callable_scopes: vec![Default::default()],
            published_local_callables: Default::default(),
        },
        templates,
    );
    lowering.next_temporary = next_temporary;
    lower(&mut lowering)
}
