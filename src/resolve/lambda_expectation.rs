use crate::ast::{Expr, ExprId, File};
use crate::libraries::{CallSig, SemanticPlatform};
use crate::symbol_resolver::LambdaCallShape;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

use super::{
    call_argument_parameter_indices, generic_member_lambda_params, is_packed_vararg_argument,
    module_member_lambda_params, packed_vararg_element, CheckerScope, ContextualCallShape,
    GenericMemberPlan, GenericMemberQuery, GenericMethod,
};

/// Whether the declared parameter type is a function whose result mentions one of the callee's
/// type variables: inference solves it with the call, after the body is typed.
pub(super) fn declares_variable_result<F: crate::types::TyParamKey>(
    declared: Option<Ty>,
    formals: &[F],
) -> bool {
    matches!(
        declared.map(|ty| ty.non_null().kind()),
        Some(TyKind::Fun(function)) if crate::types::ty_mentions_param(function.ret, formals)
    )
}

impl super::Checker<'_> {
    /// Record, when `variable` holds, that the body of the lambda `argument` has the call's own
    /// type variable as its result: its tail is typed on its own and converted to the solution once.
    pub(super) fn record_variable_result_body(&mut self, argument: ExprId, variable: bool) {
        if let (true, Expr::Lambda { body, .. }) = (variable, self.file.expr(argument)) {
            let body = *body;
            self.lambda_returns.variable_result_bodies.insert(body);
        }
    }

    /// What checking `argument` against `expectation` leaves for its body: whether the call
    /// inlines it, and whether its result is one of the call's own type variables.
    pub(super) fn record_argument_lambda_expectation(
        &mut self,
        argument: ExprId,
        expectation: &FunctionalArgumentExpectation,
    ) {
        self.argument_lambda_inlining
            .insert(argument, expectation.inlined);
        self.record_variable_result_body(argument, expectation.result_is_variable);
    }

    /// The same, for an argument whose declared parameter is `declared` in the signature `sig`.
    pub(super) fn record_declared_variable_result(
        &mut self,
        argument: ExprId,
        declared: Option<Ty>,
        sig: &super::Signature,
    ) {
        let variable = sig
            .generic_sig
            .as_ref()
            .is_some_and(|generic| declares_variable_result(declared, &generic.formals));
        self.record_variable_result_body(argument, variable);
    }
}

/// The source parameter layout of one expected function shape.
pub(super) struct FunctionLambdaInputLayout<'a> {
    pub(super) contexts: &'a [Ty],
    pub(super) receiver: Option<Ty>,
    pub(super) values: &'a [Ty],
}

impl<'a> FunctionLambdaInputLayout<'a> {
    pub(super) fn new(
        file: &File,
        expression: ExprId,
        parameters: &'a [Ty],
        context_count: usize,
        has_receiver: bool,
    ) -> Self {
        let contexts = context_count.min(parameters.len());
        let remaining = &parameters[contexts..];
        // A regular anonymous function may spell an extension receiver as its first parameter.
        // A literal or a function with its own written receiver keeps that receiver implicit.
        let physical_parameters = file.anon_fun_lambdas.contains(&expression.0)
            && !file.anon_fun_receivers.contains_key(&expression.0)
            && matches!(file.expr(expression), Expr::Lambda { params, .. } if params.len() == remaining.len());
        let (receiver, values) = if has_receiver && !physical_parameters {
            match remaining.split_first() {
                Some((&receiver, values)) => (Some(receiver), values),
                None => (None, remaining),
            }
        } else {
            (None, remaining)
        };
        Self {
            contexts: &parameters[..contexts],
            receiver,
            values,
        }
    }
}

/// The selected member's generic signature and argument mapping for postponed references.
pub(super) struct MemberReferenceShape {
    pub(super) signature: crate::libraries::GenericSig,
    pub(super) parameter_indices: Vec<usize>,
    pub(super) postponed: LambdaCallShape,
}

impl MemberReferenceShape {
    pub(super) fn from_member(
        signature: &crate::libraries::GenericSig,
        bindings: &crate::symbol_resolver::GSigBinds,
        indices: &[usize],
        is_packed: impl Fn(usize, usize) -> bool,
        file: &File,
        args: &[ExprId],
    ) -> Option<Self> {
        if signature.formals.is_empty()
            || !args
                .iter()
                .any(|&argument| matches!(file.expr(argument), Expr::CallableRef { .. }))
        {
            return None;
        }
        Some(Self {
            signature: signature.clone(),
            parameter_indices: indices.to_vec(),
            postponed: LambdaCallShape {
                generic_formals: signature.formals.clone(),
                fixed_input_bindings: bindings.clone(),
                argument_parameters: indices
                    .iter()
                    .enumerate()
                    .map(|(index, &parameter)| {
                        packed_vararg_element(
                            signature.params[parameter],
                            is_packed(index, parameter),
                        )
                    })
                    .collect(),
                ..LambdaCallShape::default()
            },
        })
    }

    /// Apply the current call bindings to the exact parameter this argument mapped to.
    pub(super) fn parameter_type(
        &self,
        argument: usize,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> Option<Ty> {
        let declared = *self.postponed.argument_parameters.get(argument)?;
        Some(crate::symbol_resolver::ty_subst_keep_unbound(
            declared, bindings,
        ))
    }
}

/// Contextual lambda shapes supplied by one selected module member, in source-argument order.
pub(super) struct MemberLambdaShape {
    pub(super) references: Option<MemberReferenceShape>,
    pub(super) param_types: Vec<Option<Vec<Ty>>>,
    pub(super) expected_types: Vec<Option<Ty>>,
    pub(super) signatures: Vec<Option<&'static crate::types::FnSig>>,
    pub(super) receivers: Vec<Option<Ty>>,
    /// Per source argument, whether its lambda result is bounded only from above by the call's
    /// expected type, so the lambda keeps its own inferred result type.
    pub(super) bounded_results: Vec<bool>,
    /// Per argument, whether the selected parameter inlines a lambda into the caller's frame.
    pub(super) inlined: Vec<bool>,
    /// The same shape as the call's open generic formals see it, for a generic member whose
    /// lambdas are analyzed before the call is solved.
    pub(super) postponed: Option<crate::symbol_resolver::LambdaCallShape>,
}

/// The written arguments of a call whose lambda shapes a member supplies.
pub(super) struct WrittenCallArguments<'a> {
    pub(super) args: &'a [crate::ast::ExprId],
    pub(super) names: Option<&'a [Option<String>]>,
    pub(super) trailing_lambda: bool,
    pub(super) file: &'a crate::ast::File,
}

impl<'a> super::Checker<'a> {
    pub(super) fn written_call_arguments<'b>(
        &'b self,
        args: &'b [crate::ast::ExprId],
        names: Option<&'b [Option<String>]>,
        trailing_lambda: bool,
    ) -> WrittenCallArguments<'b> {
        WrittenCallArguments {
            args,
            names,
            trailing_lambda,
            file: self.file,
        }
    }
}

pub(super) fn module_member_lambda_shape(
    source: &dyn SymbolSource,
    member: &crate::libraries::LibraryMember,
    generic_member: Option<&GenericMemberPlan>,
    contextual: &ContextualCallShape,
    written: WrittenCallArguments<'_>,
) -> Option<MemberLambdaShape> {
    let WrittenCallArguments {
        args,
        names,
        trailing_lambda,
        file,
    } = written;
    let visible_indices = call_argument_parameter_indices(
        args.len(),
        contextual.params.len(),
        names,
        trailing_lambda,
        &contextual.call_sig,
    )?;
    let indices = visible_indices
        .into_iter()
        .map(|parameter| contextual.parameter_indices.get(parameter).copied())
        .collect::<Option<Vec<_>>>()?;
    let packed = indices
        .iter()
        .zip(args)
        .enumerate()
        .map(|(argument, (&parameter, &expr))| {
            is_packed_vararg_argument(
                member.call_sig.vararg_index,
                parameter,
                names,
                argument,
                file.is_spread_arg(expr),
            )
        })
        .collect::<Vec<_>>();
    let expected_types: Vec<_> = indices
        .iter()
        .zip(&packed)
        .map(|(&parameter, &packed)| {
            generic_member
                .and_then(|plan| {
                    plan.method
                        .signature
                        .params
                        .get(parameter)
                        .copied()
                        .map(|shape| {
                            crate::symbol_resolver::ty_subst_keep_unbound(
                                shape,
                                &plan.call_bindings,
                            )
                        })
                })
                .or_else(|| member.params.get(parameter).copied())
                .map(|shape| packed_vararg_element(shape, packed))
                .map(|expected| lambda_function_expectation(source, expected))
        })
        .collect();
    let bounded_results: Vec<bool> = indices
        .iter()
        .zip(&packed)
        .map(|(&parameter, &packed)| {
            generic_member.is_some_and(|plan| {
                plan.method
                    .signature
                    .params
                    .get(parameter)
                    .copied()
                    .map(|declared| packed_vararg_element(declared, packed))
                    .and_then(|declared| crate::symbol_resolver::function_shape(source, declared))
                    .and_then(Ty::fun_ret)
                    .is_some_and(|ret| {
                        crate::types::ty_mentions_param(ret, &plan.expected_only_formals)
                    })
            })
        })
        .collect();
    let mut shape = MemberLambdaShape {
        references: generic_member.and_then(|plan| {
            MemberReferenceShape::from_member(
                &plan.method.signature,
                &plan.call_bindings,
                &indices,
                |index, _| packed[index],
                file,
                args,
            )
        }),
        param_types: indices
            .iter()
            .zip(&packed)
            .map(|(&parameter, &packed)| {
                generic_member
                    .and_then(|plan| generic_member_lambda_params(source, plan, parameter, packed))
                    .or_else(|| module_member_lambda_params(source, member, parameter, packed))
            })
            .collect(),
        signatures: indices
            .iter()
            .zip(&packed)
            .enumerate()
            .map(|(index, (&parameter, &packed))| {
                let semantic = if generic_member.is_some() {
                    expected_types[index]
                } else {
                    member
                        .generic_sig
                        .as_ref()
                        .and_then(|signature| signature.params.get(parameter).copied())
                        .or_else(|| member.params.get(parameter).copied())
                        .map(|shape| packed_vararg_element(shape, packed))
                };
                // A functional interface parameter expects the function shape of its abstract
                // method, result included, as a function-typed one does.
                semantic.and_then(|parameter| {
                    match crate::symbol_resolver::function_shape(source, parameter)?.kind() {
                        TyKind::Fun(signature) => Some(signature),
                        _ => None,
                    }
                })
            })
            .collect(),
        expected_types,
        receivers: indices
            .iter()
            .map(|&parameter| {
                member
                    .call_sig
                    .lambda_receivers
                    .get(parameter)
                    .copied()
                    .flatten()
            })
            .collect(),
        bounded_results: bounded_results.clone(),
        inlined: indices
            .iter()
            .map(|&parameter| {
                member.inline.can_inline()
                    && crate::types::InlineParameterModifier::runs_parameter_in_caller_frame(
                        &member.call_sig.inline_modifiers,
                        parameter,
                    )
            })
            .collect(),
        postponed: None,
    };
    shape.postponed = generic_member.map(|plan| {
        // A plan that does not cover a selected parameter is not a plan for this call. Checking
        // the lambda on the ordinary path would hide that mismatch.
        let argument_parameters =
            postponed_argument_parameters(&plan.method.signature.params, &indices, &packed);
        let fixed_expected_types = shape
            .expected_types
            .iter()
            .map(|expected| {
                (*expected).filter(|parameter| {
                    let TyKind::Fun(function) = parameter.non_null().kind() else {
                        return false;
                    };
                    !crate::types::ty_mentions_param(function.ret, &plan.method.signature.formals)
                })
            })
            .collect();
        LambdaCallShape {
            generic_formals: plan
                .method
                .signature
                .formals
                .iter()
                .filter(|formal| !plan.call_bindings.contains_key(formal.as_str()))
                .cloned()
                .collect(),
            fixed_input_bindings: plan.call_bindings.clone(),
            argument_parameters,
            // An argument whose parameter is not function-typed has no lambda inputs.
            param_types: Some(
                shape
                    .param_types
                    .iter()
                    .map(|inputs| inputs.clone().unwrap_or_default())
                    .collect(),
            ),
            expected_types: Some(shape.expected_types.clone()),
            fixed_expected_types: Some(fixed_expected_types),
            expected_only_formals: plan.expected_only_formals.clone(),
            bounded_results: Some(bounded_results),
            receivers: Some(shape.receivers.clone()),
            // The context parameters of each expected function type; a parameter that is not
            // function-typed has none.
            context_counts: Some(
                shape
                    .expected_types
                    .iter()
                    .map(|expected| match expected.map(|ty| ty.non_null().kind()) {
                        Some(TyKind::Fun(function)) => function.context_count,
                        _ => 0,
                    })
                    .collect(),
            ),
            boxes_captures: Some(shape.inlined.iter().map(|inlined| Some(!inlined)).collect()),
            inline: shape.inlined.iter().any(|inlined| *inlined),
        }
    });
    Some(shape)
}

/// The expectation a lambda argument is shaped against: a functional interface parameter expects
/// the function type of its abstract method, result included, as a function-typed one does, so
/// the postponed lambda frame reads one shape for both. Any other expectation stays as it is.
fn lambda_function_expectation(source: &dyn SymbolSource, expected: Ty) -> Ty {
    if expected.non_null().is_fun() {
        return expected;
    }
    match crate::symbol_resolver::function_shape(source, expected) {
        Some(function) if expected.is_nullable() => Ty::nullable(function),
        Some(function) => function,
        None => expected,
    }
}

/// Declared parameter types of a generic member plan, in source-argument order.
///
/// A missing parameter is an invariant failure. The ordinary lambda path is a different rule, and
/// it must not run because this plan failed to describe the call that selected it.
fn postponed_argument_parameters(
    signature_params: &[Ty],
    indices: &[usize],
    packed: &[bool],
) -> Vec<Ty> {
    indices
        .iter()
        .zip(packed)
        .map(|(&parameter, &packed)| {
            let declared = signature_params
                .get(parameter)
                .copied()
                .expect("a generic member plan covers every selected parameter");
            packed_vararg_element(declared, packed)
        })
        .collect()
}

/// Whether the parameter selected for source argument `argument` inlines a lambda into the
/// caller's frame, from the call's member shape, else its extension shape.
pub(super) fn shaped_argument_inlining(
    module: Option<&MemberLambdaShape>,
    extension: Option<&crate::symbol_resolver::LambdaCallShape>,
    argument: usize,
) -> Option<bool> {
    match module {
        Some(shape) => shape.inlined.get(argument).copied(),
        None => extension.and_then(|shape| shape.inlines_argument(argument)),
    }
}

/// Whether any shaped call argument inlines its lambda into the caller's frame.
pub(super) fn any_shaped_argument_inlined(
    module: Option<&MemberLambdaShape>,
    extension: Option<&crate::symbol_resolver::LambdaCallShape>,
    argument_count: usize,
) -> bool {
    (0..argument_count)
        .any(|argument| shaped_argument_inlining(module, extension, argument) == Some(true))
}

/// The `crossinline`/`noinline` modifier a source parameter wrote.
pub(in crate::resolve) fn written_inline_modifier(
    parameter: &crate::ast::Param,
) -> crate::types::InlineParameterModifier {
    crate::types::InlineParameterModifier::written(
        parameter.is_materialized_lambda,
        parameter.is_crossinline,
    )
}

/// The functional shape at one argument position of a selected provider candidate. Lambdas consume
/// the split context/receiver/value inputs; callable references consume `callable_type`. Keeping one
/// carrier prevents the two syntax forms from running separate candidate selection paths.
#[derive(Clone, Debug)]
pub(super) struct FunctionalArgumentExpectation {
    pub(super) context_types: Vec<Ty>,
    pub(super) value_params: Vec<Ty>,
    pub(super) receiver: Option<Ty>,
    /// The parameter's declared result. A lambda whose expected result is `Unit` ends in statement
    /// position, which is what makes a trailing `when` with no `else` legal in every builder block.
    /// `None` when the parameter shape was recovered from metadata alone and carries no result.
    pub(super) result: Option<Ty>,
    pub(super) callable_type: Option<Ty>,
    pub(super) sam_conversion: bool,
    /// The selected parameter inlines a lambda into the caller's frame: the callable is inline and
    /// the parameter is neither `crossinline` nor `noinline`.
    pub(super) inlined: bool,
    /// Stable identities of the selected callable's own type parameters. A result that mentions one
    /// remains open until this call's inference solves it. Other type parameters belong to an
    /// enclosing declaration and are fixed inside the body being checked.
    callee_formals: Vec<crate::types::TyParamName>,
    /// The result is only bounded by the call's expected type: its variable was solved by that
    /// bound alone, so the body sees it as a hint and the call keeps the variable open.
    pub(super) result_bounded: bool,
    /// The declaration's own result is one of the callee's type variables (`() -> R`). Inference
    /// solves it with the call, so the body's tail is typed on its own and converted to the
    /// solution once; a result the declaration spells (`(MatchResult) -> CharSequence`) is the
    /// expected type the tail is checked against.
    pub(super) result_is_variable: bool,
}

impl FunctionalArgumentExpectation {
    /// The result the lambda body is checked against once the selected declaration has fixed it.
    pub(super) fn fixed_result(&self) -> Option<Ty> {
        self.result.filter(|result| {
            !result.mentions_error()
                && !result.mentions_pending()
                && !crate::types::ty_mentions_param(*result, &self.callee_formals)
        })
    }
}

/// Derive the expected shape of a lambda argument from its selected candidate parameter. Kotlin
/// function types contribute context, receiver, value, and result types; Java SAMs contribute their
/// single abstract method, its first parameter as the receiver under kotlinc's sam-with-receiver
/// convention, which `sam_source` (the federated module and dependency providers) carries. Any
/// other parameter gives no expectation. `callee` is the selected callable's own generic signature;
/// only its formals remain open in the expected result.
pub(super) fn functional_argument_expectation(
    platform: &dyn SemanticPlatform,
    sam_source: &dyn crate::symbol_source::SymbolSource,
    call_sig: &CallSig,
    inline: bool,
    index: usize,
    param: Ty,
    callee: Option<&crate::libraries::GenericSig>,
) -> Option<FunctionalArgumentExpectation> {
    let callee_formals = callee.map_or_else(Vec::new, |signature| signature.formals.clone());
    let inlined = inline
        && crate::types::InlineParameterModifier::runs_parameter_in_caller_frame(
            &call_sig.inline_modifiers,
            index,
        );
    let has_receiver = call_sig
        .lambda_receiver_params
        .get(index)
        .copied()
        .unwrap_or(false);
    let metadata_receiver = call_sig.lambda_receivers.get(index).copied().flatten();
    {
        let param = param.non_null();
        match param.kind() {
            TyKind::Fun(signature) => {
                // A parameter declared as a type variable carries no receiver flag of its own; the
                // function type the variable was bound to says it has a receiver.
                let (receiver, skip) = if has_receiver || signature.has_receiver {
                    // Prefer the call-site-substituted function input: it retains declaration type
                    // arguments and nullability. The compact metadata receiver is recovery data for an
                    // erased function shape, never a precision upgrade.
                    let receiver = signature
                        .params
                        .get(signature.context_count)
                        .copied()
                        .or(metadata_receiver)?;
                    (Some(receiver), signature.context_count + 1)
                } else {
                    (None, signature.context_count)
                };
                Some(FunctionalArgumentExpectation {
                    context_types: signature.params
                        [..signature.context_count.min(signature.params.len())]
                        .to_vec(),
                    value_params: signature.params.get(skip..).unwrap_or_default().to_vec(),
                    receiver,
                    result: Some(signature.ret),
                    callable_type: Some(Ty::from(TyKind::Fun(signature))),
                    sam_conversion: false,
                    inlined,
                    callee_formals,
                    result_bounded: false,
                    result_is_variable: false,
                })
            }
            _ if has_receiver => {
                // This recovery arm exists precisely because the function type was erased. Metadata
                // retains receiver/input facts but cannot supply a declared result.
                let receiver = metadata_receiver?;
                let context_count = call_sig
                    .lambda_context_counts
                    .get(index)
                    .copied()
                    .unwrap_or_default();
                let decoded = call_sig.lambda_param_types.get(index);
                let value_params = decoded
                    .filter(|params| !params.is_empty())
                    .map(|params| params.get(context_count + 1..).unwrap_or_default().to_vec())
                    .unwrap_or_else(|| {
                        let arity = platform.function_like_arity(param).unwrap_or(1);
                        vec![Ty::Error; arity.saturating_sub(context_count + 1)]
                    });
                Some(FunctionalArgumentExpectation {
                    context_types: decoded
                        .map(|params| {
                            params
                                .get(..context_count.min(params.len()))
                                .unwrap_or_default()
                                .to_vec()
                        })
                        .unwrap_or_default(),
                    value_params,
                    receiver: Some(receiver),
                    result: None,
                    callable_type: None,
                    sam_conversion: false,
                    inlined,
                    callee_formals,
                    result_bounded: false,
                    result_is_variable: false,
                })
            }
            _ => {
                let target = param.non_null();
                if let TyKind::Fun(shape) = target.kind() {
                    let (context_types, receiver, value_params) = shape.split();
                    return Some(FunctionalArgumentExpectation {
                        context_types,
                        value_params,
                        receiver,
                        result: Some(shape.ret),
                        callable_type: Some(target),
                        sam_conversion: false,
                        inlined,
                        callee_formals,
                        result_bounded: false,
                        result_is_variable: false,
                    });
                }
                let sam = crate::symbol_resolver::semantic_sam_signature(sam_source, target)?;
                let rigid = sam.argument_function_shape();
                let TyKind::Fun(rigid_shape) = rigid.kind() else {
                    unreachable!("a SAM signature always produces a function type");
                };
                let (context_types, receiver, value_params) = rigid_shape.split();
                let result = Some(sam.ret);
                let callable_type = Some(sam.function_shape());
                Some(FunctionalArgumentExpectation {
                    context_types,
                    value_params,
                    receiver,
                    result,
                    callable_type,
                    sam_conversion: true,
                    inlined,
                    callee_formals,
                    result_bounded: false,
                    result_is_variable: false,
                })
            }
        }
    }
}

impl<'a> super::Checker<'a> {
    /// Check the lambda argument `argument` of a call whose selected parameter inlines it into the
    /// caller's frame (`inlined`) or not. The same fact permits mutating captured locals in place
    /// and lets a return leave through the lambda.
    pub(super) fn with_argument_lambda<R>(
        &mut self,
        argument: crate::ast::ExprId,
        inlined: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        crate::trace_compiler!(
            "resolve",
            "argument lambda expression={argument:?} inlined={inlined}"
        );
        self.argument_lambda_inlining.insert(argument, inlined);
        self.with_lambda_mutation(inlined, f)
    }

    pub(super) fn with_lambda_mutation<R>(
        &mut self,
        allow: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prev = std::mem::replace(&mut self.allow_lambda_mutation, allow);
        let r = f(self);
        self.allow_lambda_mutation = prev;
        r
    }

    pub(super) fn enter_shaped_lambda_mutation(
        &mut self,
        module: Option<&MemberLambdaShape>,
        extension: Option<&crate::symbol_resolver::LambdaCallShape>,
        argument_count: usize,
    ) -> bool {
        let allow = any_shaped_argument_inlined(module, extension, argument_count);
        std::mem::replace(&mut self.allow_lambda_mutation, allow)
    }

    /// For the already-selected generic higher-order member (`box.map { it.length }` where
    /// `box: Box<String>`), produce its lambda-shaping plan: the member's [`GenericMethod`] shape
    /// paired with the receiver class bindings, explicit/contextual/partial argument bindings, and
    /// any enclosing postponed call constraints. Returns `None` when the selected member carries no
    /// generic signature, belongs to an unreachable owner (e.g. a nested constructor), or needs no
    /// symbolic signature inference.
    pub(super) fn plan_generic_member(
        &self,
        rt: Ty,
        member: &crate::libraries::LibraryMember,
        query: GenericMemberQuery<'_>,
    ) -> Option<GenericMemberPlan> {
        let GenericMemberQuery {
            args,
            partial_args,
            partial_arg_names,
            explicit_type_args,
            expected_result,
        } = query;
        let signature = member.generic_sig.as_ref()?.clone();
        let selected_owner = member.owner?;
        let source = self.fed_source();
        let (owner, owner_ty, _) = crate::symbol_resolver::applied_hierarchy(&source, rt)
            .into_iter()
            .find(|(owner, _, _)| *owner == selected_owner)?;
        let class = source.classifier(owner)?;
        let mut class_binds = crate::symbol_resolver::classifier_bindings(&class, owner_ty);
        // A raw/projected receiver has no denotable argument in `owner_ty`. Keep the stable
        // classifier parameter identity while contextually checking a callable that mentions
        // it, so every declared upper bound remains available in the lambda scope. Erasing the
        // slot to its first bound here loses the rest of an intersection before the selected
        // SAM/function shape can consume it.
        for (index, formal) in class.type_params().iter().enumerate() {
            if owner_ty.type_args().get(index).is_some() {
                continue;
            }
            let bound = class
                .type_param_bounds()
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .filter(|bound| *bound != Ty::Error)
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
            class_binds.insert(
                crate::types::TyParamName::new(formal),
                Ty::ty_param(formal, bound),
            );
        }
        let gm = GenericMethod {
            signature,
            params: member.params.clone(),
            param_names: member.call_sig.param_names.to_vec(),
        };
        let has_symbolic_signature =
            gm.signature.params.iter().any(|parameter| {
                parameter.is_fun()
                    || crate::types::ty_mentions_param(*parameter, class.type_params())
                    || crate::types::ty_mentions_param(*parameter, &gm.signature.formals)
            }) || crate::types::ty_mentions_param(gm.signature.ret, class.type_params())
                || crate::types::ty_mentions_param(gm.signature.ret, &gm.signature.formals);
        crate::trace_compiler!(
            "expected_call",
            "generic member plan name={} ret_shape={:?} method_tparams={:?} class_tparams={:?} symbolic={has_symbolic_signature} expected={expected_result:?}",
            member.name,
            gm.signature.ret,
            gm.signature.formals,
            class.type_params(),
        );
        if !has_symbolic_signature && !self.symbolic_signature_inference {
            return None;
        }
        let mut input_subst = class_binds;
        for (formal, actual) in gm.signature.formals.iter().zip(explicit_type_args) {
            input_subst.insert(crate::types::TyParamName::new(formal), *actual);
        }
        let mut expected_only_formals = Vec::new();
        if let Some(expected) = expected_result.filter(|expected| *expected != Ty::Error) {
            let source = self.fed_source();
            let contextual = crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                &source,
                &gm.signature,
                expected,
                |actual, bound| self.receiver_is_assignable(actual, bound),
            );
            crate::trace_compiler!(
                "expected_call",
                "generic member result shape={:?} expected={expected:?} contextual={contextual:?}",
                gm.signature.ret,
            );
            if let Some(bindings) = contextual {
                let equality = crate::symbol_resolver::expected_result_equality_formals(
                    &source,
                    &gm.signature,
                    expected,
                    &bindings,
                );
                expected_only_formals = super::lambda_returns::merge_expected_result_bindings(
                    &mut input_subst,
                    None,
                    bindings,
                );
                expected_only_formals.retain(|formal| !equality.contains(formal));
            }
        }
        let typed = partial_args.unwrap_or_default();
        for (formal, actual) in
            self.typed_member_argument_bindings(member, &gm, args, typed, partial_arg_names)
        {
            input_subst.entry(formal).or_insert(actual);
        }
        let mut call_bindings = input_subst;
        // The receiver may itself contain an enclosing postponed-call variable. Keep
        // declaration/class substitution and the enclosing call's current solution in
        // one semantic map so a following lambda is shaped from the accumulated
        // constraints rather than from the variable's erased upper bound.
        for constraints in &self.postponed_call_constraints {
            call_bindings.extend(
                constraints
                    .lower
                    .iter()
                    .map(|(formal, actual)| (*formal, *actual)),
            );
        }
        Some(GenericMemberPlan {
            method: gm,
            call_bindings,
            expected_only_formals,
        })
    }

    /// Check one lambda argument shaped by a selected module member.
    pub(super) fn check_module_member_lambda(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        shape: &MemberLambdaShape,
        index: usize,
        argument: ExprId,
        label: Option<&str>,
    ) -> Option<Ty> {
        let pt = shape.param_types.get(index).and_then(Option::as_deref)?;
        let receiver = shape.receivers.get(index).copied().flatten();
        if let Some(signature) = shape.signatures.get(index).copied().flatten() {
            let bounded = self.delegate_receiver_expectation != Some(call)
                && shape.bounded_results.get(index) == Some(&true);
            let result_constraint =
                if bounded && Self::type_is_lexically_fixed(scope, signature.ret) {
                    self.lambda_result_constraint(scope, argument, signature.ret, true)
                } else {
                    self.function_result_constraint(scope, signature.ret)
                };
            return Some(
                self.check_lambda_with_function_type_and_params_mode_labeled(
                    scope,
                    argument,
                    super::FunctionLambdaShape {
                        signature,
                        specialized_params: pt,
                        has_receiver: receiver.is_some(),
                        result_constraint,
                    },
                    label,
                ),
            );
        }
        if let Some(receiver) = receiver {
            return Some(self.check_lambda_with_receiver_labeled(
                scope,
                argument,
                receiver,
                pt.get(1..).unwrap_or_default(),
                label,
            ));
        }
        Some(self.check_lambda_with_types_labeled(scope, argument, pt, label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expectation(result: Ty, callee_formals: &[&str]) -> FunctionalArgumentExpectation {
        FunctionalArgumentExpectation {
            context_types: Vec::new(),
            value_params: Vec::new(),
            receiver: None,
            result: Some(result),
            callable_type: None,
            sam_conversion: false,
            inlined: false,
            callee_formals: callee_formals
                .iter()
                .map(|formal| crate::types::TyParamName::new(formal))
                .collect(),
            result_bounded: false,
            result_is_variable: false,
        }
    }

    #[test]
    fn an_enclosing_declarations_type_parameter_is_a_fixed_lambda_result() {
        let enclosing = "\0tp:enclosing:T";
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let result = Ty::obj_args(
            "kotlin/collections/MutableList",
            &[Ty::ty_param(enclosing, any)],
        );

        assert_eq!(
            expectation(result, &["\0tp:callee:R"]).fixed_result(),
            Some(result)
        );
    }

    #[test]
    fn the_selected_callables_own_type_parameter_keeps_the_lambda_result_open() {
        let callee = "\0tp:callee:R";
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let result = Ty::obj_args(
            "kotlin/collections/MutableList",
            &[Ty::ty_param(callee, any)],
        );

        assert_eq!(expectation(result, &[callee]).fixed_result(), None);
    }

    #[test]
    fn unresolved_markers_keep_the_lambda_result_open() {
        let pending = Ty::obj_args("kotlin/collections/List", &[Ty::Pending]);
        let error = Ty::obj_args("kotlin/collections/List", &[Ty::Error]);

        assert_eq!(expectation(pending, &[]).fixed_result(), None);
        assert_eq!(expectation(error, &[]).fixed_result(), None);
    }

    #[test]
    fn a_covering_plan_keeps_each_selected_parameter() {
        let parameters =
            postponed_argument_parameters(&[Ty::Int, Ty::String], &[1, 0], &[false, false]);

        assert_eq!(parameters, vec![Ty::String, Ty::Int]);
    }

    #[test]
    #[should_panic(expected = "a generic member plan covers every selected parameter")]
    fn a_plan_that_misses_a_selected_parameter_is_rejected() {
        postponed_argument_parameters(&[Ty::Int], &[1], &[false]);
    }

    #[test]
    fn member_calls_solve_bounded_lambda_results_and_raise_null_only_lower_bounds() {
        let source = "\
interface Out<out T>
interface Both<T>
class O<out T>(val f: () -> T) : Out<T>
class B<T>(val f: () -> T) : Both<T>
interface An
class Cat : An
class Fac {
    fun <T> o(f: () -> T): Out<T> = O(f)
    fun <T> b(f: () -> T): Both<T> = B(f)
    fun <T> two(f: () -> T, g: () -> T): Out<T> = O(f)
}
val fc = Fac()
fun fail(): Nothing = fail()
fun <T> mk(): T = fail()

fun cov(): Out<An> = fc.o { Cat() }
fun inv(): Both<An> = fc.b { Cat() }
fun nullAny(): Out<Any?> = fc.o { null }
fun nullStr(): Out<String?> = fc.o { null }
fun nothingAny(): Out<Any?> = fc.o { fail() }
fun mkStr(): Out<String> = fc.o { mk() }
fun twoNullCat(): Out<Any?> = fc.two({ null }, { Cat() })
fun longLit(): Out<Long> = fc.o { 1 }
fun byteNull(): Out<Byte?> = fc.o { 1 }
";
        let mut diagnostics = crate::diag::DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);

        let selected_arg = |fun_name: &str, call_name: &str| {
            let fundecl = file
                .decls
                .iter()
                .find_map(|id| match file.decl(*id) {
                    crate::ast::Decl::Fun(f) if f.name == fun_name => Some(f),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing function {fun_name}"));
            let call = file
                .expr_arena
                .iter()
                .enumerate()
                .find_map(|(index, expr)| match expr {
                    Expr::Call { callee, .. } => {
                        let span = file.expr_spans[index];
                        (span.lo >= fundecl.span.lo
                            && span.hi <= fundecl.span.hi
                            && matches!(
                                file.expr(*callee),
                                Expr::Member { name, .. } if name == call_name
                            ))
                        .then_some(ExprId(index as u32))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing call {call_name} in {fun_name}"));
            info.selected_generic_calls
                .get(&call)
                .and_then(|selected| selected.arguments().first().copied().flatten())
                .unwrap_or_else(|| panic!("missing generic call arg for {fun_name}"))
        };

        let any = Ty::obj("kotlin/Any");
        assert_eq!(selected_arg("cov", "o"), Ty::obj("Cat"));
        assert_eq!(selected_arg("inv", "b"), Ty::obj("An"));
        assert_eq!(selected_arg("nullAny", "o"), Ty::nullable(any));
        assert_eq!(selected_arg("nullStr", "o"), Ty::nullable(Ty::String));
        assert_eq!(selected_arg("nothingAny", "o"), Ty::Nothing);
        assert_eq!(selected_arg("mkStr", "o"), Ty::String);
        assert_eq!(
            selected_arg("twoNullCat", "two"),
            Ty::nullable(Ty::obj("Cat"))
        );
        assert_eq!(selected_arg("longLit", "o"), Ty::Long);
        assert_eq!(selected_arg("byteNull", "o"), Ty::Byte);
    }

    #[test]
    fn non_null_expectation_rejects_null_only_member_lambda_result() {
        let source = "\
interface Out<out T>
class O<out T>(val f: () -> T) : Out<T>
class Fac { fun <T> o(f: () -> T): Out<T> = O(f) }
val fc = Fac()
fun bad(): Out<String> = fc.o { null }
";
        let mut diagnostics = crate::diag::DiagSink::new();
        crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let actual: Vec<_> = diagnostics
            .diags
            .iter()
            .map(|d| {
                (
                    d.severity,
                    d.message(crate::diag::DiagnosticNames::default())
                        .into_owned(),
                )
            })
            .collect();
        assert_eq!(
            actual,
            vec![(
                crate::diag::Severity::Error,
                "null cannot be a value of a non-null type 'String'.".to_string()
            )]
        );
    }
}
