//! Translation of checker-selected calls into stable checked FIR call nodes.

use super::inline_body_plan::publish as publish_inline_body_plan;
use super::*;

mod companion_calls;
mod member_extensions;
pub(super) mod substitutions;
mod super_calls;
mod targets;
pub(super) use targets::{is_intrinsic_const, MemberExtensionFirTarget, SelectedOperatorTarget};
use targets::{ExpressionMemberOperatorTarget, ExternalCallTarget};
pub(crate) use targets::{ExternalParameterSignature, ExternalReceiverParameter};

use crate::resolve::ResolvedCall;

pub(super) fn selected_extension_intrinsic(
    extension: &crate::resolve::ResolvedExtensionCall,
) -> Option<crate::libraries::CompilerIntrinsic> {
    extension
        .callable
        .compiler_intrinsic
        .or(match extension.callable.member_realization {
            crate::libraries::MemberRealization::Intrinsic(intrinsic) => Some(intrinsic),
            _ => None,
        })
}

/// The first non-reified type parameter named by `ty` whose declared bound graph contains a
/// cycle. Source occurrences are bound in the current declaration scope once; recursive traversal
/// then follows the stable parameter identities published in the module index.
fn recursive_type_of_parameter(
    index: &ResolvedModuleIndex,
    owner: DeclarationId,
    ty: Ty,
) -> Option<crate::fir::TypeParameterId> {
    let mut names = Vec::new();
    crate::ir::type_reflection::type_parameters_named_by(ty, &mut names);
    names.into_iter().find_map(|name| {
        let parameter = index.type_parameter_in_declaration_scope(owner, name)?;
        let header = index.type_parameter_header(parameter)?;
        (!header.flags.is_reified()
            && parameter_references_recursive_bound(index, parameter, &mut Vec::new()))
        .then_some(parameter)
    })
}

fn parameter_references_recursive_bound(
    index: &ResolvedModuleIndex,
    parameter: crate::fir::TypeParameterId,
    path: &mut Vec<crate::fir::TypeParameterId>,
) -> bool {
    if path.contains(&parameter) {
        return true;
    }
    let Some(header) = index.type_parameter_header(parameter) else {
        return false;
    };
    path.push(parameter);
    let recursive = header
        .bounds
        .iter()
        .any(|bound| type_references_recursive_bound(index, bound.ty.get(), path));
    path.pop();
    recursive
}

fn type_references_recursive_bound(
    index: &ResolvedModuleIndex,
    ty: Ty,
    path: &mut Vec<crate::fir::TypeParameterId>,
) -> bool {
    let mut names = Vec::new();
    crate::ir::type_reflection::type_parameters_named_by(ty, &mut names);
    names.into_iter().any(|name| {
        index
            .type_parameter_by_semantic_name(name)
            .is_some_and(|parameter| parameter_references_recursive_bound(index, parameter, path))
    })
}

impl BodyFirChecker<'_> {
    fn primitive_compare_operand(selected: &crate::symbol_resolver::ResolvedMember) -> Option<Ty> {
        if selected.member.realization
            != crate::libraries::MemberRealization::Intrinsic(
                crate::libraries::CompilerIntrinsic::PrimitiveCompare,
            )
        {
            return None;
        }
        let [parameter] = selected.member.params.as_slice() else {
            return None;
        };
        crate::libraries::builtin_member_realization::primitive_compare_operand(
            Self::compare_declaring_receiver(selected),
            *parameter,
        )
    }

    /// The builtin scalar a `compareTo` is declared on. A receiver typed by a type parameter
    /// bounded by that scalar (`x: T` with `T : Int`) selects the same declaration, which compares
    /// as the declaring scalar.
    fn compare_declaring_receiver(selected: &crate::symbol_resolver::ResolvedMember) -> Ty {
        match selected.member.declaration_owner {
            Some(crate::types::SemanticCallableOwner::Classifier(owner)) => Ty::obj_name(owner),
            _ => selected.receiver,
        }
    }

    fn primitive_compare_call(
        &mut self,
        expression: ExprId,
        receiver: FirReceiver,
        arguments: &[ExprId],
        selected: &crate::symbol_resolver::ResolvedMember,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let [argument] = arguments else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        };
        let [_parameter] = selected.member.params.as_slice() else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        };
        let operand = Self::primitive_compare_operand(selected).ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )
        })?;
        let operand = self.resolved_type(
            self.file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            operand,
        )?;
        let result = self.resolved_type(
            self.file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            Ty::Int,
        )?;
        let cause = self.expression_origin(expression)?;
        // `Char` compares as `Int`, but a boxed `Char` (a platform-typed lambda parameter, an
        // element of a generic list) unboxes as `Character.charValue`, never as `Number.intValue`:
        // the operands are brought to the primitive they have and only then compared.
        let carrier = if operand.get() == Ty::Int
            && Self::compare_declaring_receiver(selected)
                .canonical_semantic()
                .non_null()
                == Ty::Char
        {
            self.resolved_type(
                self.file
                    .expr_span(expression)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                Ty::Char,
            )?
        } else {
            operand
        };
        let receiver = FirReceiver {
            value: receiver.value,
            conversion: self.receiver_conversion(
                expression,
                cause,
                receiver,
                Some(carrier.get()),
            )?,
        };
        Ok(FirExprKind::Call(FirCall {
            target: FirCallTarget::Intrinsic {
                operation: FirIntrinsic::PrimitiveCompare {
                    operand,
                    direct_relational: !selected.actualized_expect_member,
                },
                receiver: Some(operand),
                parameters: vec![operand].into_boxed_slice(),
                result,
            },
            dispatch_receiver: Some(receiver),
            extension_receiver: None,
            parameter_types: vec![operand].into_boxed_slice(),
            arguments: self.call_arguments_with_context(
                expression,
                &[*argument],
                &[carrier.get()],
                std::iter::empty(),
                None,
            )?,
            substitutions: Box::new([]),
            delegated_forwarder: None,
            fake_override_siblings: Box::new([]),
        }))
    }

    pub(super) fn explicit_receiver(
        &mut self,
        expression: ExprId,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let value = self.expression(expression)?;
        // Only a smart cast of the receiver's OWN value. `narrowed_this_member` is not one: it is
        // keyed by a BARE member access and says that the implicit `this` INSIDE that access needs
        // narrowing before the field is read (see its declaration in `resolve`). Where such an
        // access is itself a call's receiver — `node.tag()` for an implicit `this.node` — the
        // access has already been lowered by `self.expression` above, which narrows the `this` it
        // loads through `implicit_receiver_with_narrowing`. Reading the map again here cast the
        // PROPERTY's value to the narrowed receiver type instead, which for `node.tag()` meant a
        // `Node` checked against `Light`: a `ClassCastException` on the JVM and a verifier-rejected
        // method before that.
        let conversion = self
            .info
            .selected_value_smartcasts
            .get(&expression)
            .copied()
            .map(|target| {
                let to = ResolvedTy::new(target).map_err(|error| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnpublishableType(error),
                    )
                })?;
                Ok(FirConversion {
                    origin: self.expression_origin(expression)?,
                    kind: super::arguments::checked_smart_cast(
                        self.body
                            .expr(value)
                            .expect("checked receiver expression")
                            .ty,
                        to,
                    ),
                })
            })
            .transpose()?;
        let conversion = match conversion {
            Some(conversion) => Some(conversion),
            None => self.bound_receiver_view(expression)?,
        };
        Ok(FirReceiver { value, conversion })
    }

    /// The bound the checker selected a type-parameter receiver's member through, recorded as a
    /// view that converts nothing.
    fn bound_receiver_view(
        &mut self,
        expression: ExprId,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        let Some(bound) = self.info.selected_bound_receivers.get(&expression).copied() else {
            return Ok(None);
        };
        let to = ResolvedTy::new(bound).map_err(|error| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnpublishableType(error),
            )
        })?;
        Ok(Some(FirConversion {
            origin: self.expression_origin(expression)?,
            kind: FirConversionKind::BoundView { to },
        }))
    }

    /// Whether the provider selected the language's compiler-supplied range construction rather
    /// than an ordinary user/library operator implementation. This consumes the semantic
    /// realization attached to the selected declaration; spelling alone never identifies a
    /// builtin range.
    pub(super) fn selected_range_construction(&self, expression: ExprId, convention: &str) -> bool {
        let realization = match self.info.resolved_operator_call(expression, convention) {
            Some(ResolvedCall::Member(selected)) => selected.member.realization,
            Some(ResolvedCall::Extension(selected)) => selected.callable.member_realization,
            Some(
                ResolvedCall::TopLevel(_)
                | ResolvedCall::Companion(_)
                | ResolvedCall::MemberExtension { .. }
                | ResolvedCall::LocalFunction(_),
            )
            | None => return false,
        };
        matches!(
            realization,
            crate::libraries::MemberRealization::RangeConstruction { .. }
        )
    }

    /// Consume the implementation marker on an exact checker-selected primitive operator. These
    /// declarations have semantic callable identities for overload selection but no runtime method;
    /// checked FIR must publish the operation before the external realization table is discarded.
    pub(super) fn selected_primitive_binary_operation(
        &self,
        expression: ExprId,
        convention: &str,
    ) -> Option<(
        FirBinaryOperation,
        Ty,
        Ty,
        Option<crate::ir::ZeroDivisorCheck>,
    )> {
        let ResolvedCall::Member(selected) =
            self.info.resolved_operator_call(expression, convention)?
        else {
            return None;
        };
        let crate::libraries::MemberRealization::Intrinsic(intrinsic) = selected.member.realization
        else {
            return None;
        };
        let (operation, lhs, rhs) = super::compiler_intrinsics::binary_semantics(
            intrinsic,
            *selected.member.params.first()?,
            selected.member.ret,
        )?;
        Some((operation, lhs, rhs, intrinsic.zero_divisor_check()))
    }

    /// A primitive floating relational operator has IEEE-754 ordering semantics, distinct from an
    /// explicit `Float.compareTo`/`Double.compareTo` call's total ordering (`-0.0 < 0.0` is false,
    /// while `(-0.0).compareTo(0.0) < 0` is true). The selected intrinsic proves both the callable
    /// identity and common operand; syntax or backend representation does not participate.
    pub(super) fn selected_ieee_relational_operation(&self, expression: ExprId) -> bool {
        let Some(ResolvedCall::Member(selected)) =
            self.info.resolved_operator_call(expression, "compareTo")
        else {
            return false;
        };
        !selected.actualized_expect_member
            && matches!(
                Self::primitive_compare_operand(selected),
                Some(Ty::Float | Ty::Double)
            )
    }

    pub(super) fn qualified_call(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
        arguments: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        if let Some(ExprLowering::BuiltinUnaryCall { operation }) =
            self.info.expr_lowers.get(&expression)
        {
            if !arguments.is_empty() {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
            return Ok(FirExprKind::Unary {
                operation: match operation {
                    crate::resolve::BuiltinUnaryOperation::Negate => FirUnaryOperation::Negate,
                    crate::resolve::BuiltinUnaryOperation::Identity => FirUnaryOperation::Identity,
                },
                operand: self.builtin_unary_operand(receiver)?,
            });
        }
        if let Some(target) = self.info.resolved_super_call(expression).cloned() {
            return self.selected_super_call(expression, arguments, &target);
        }
        let selected = self.info.resolved_calls.get(&expression).cloned();
        crate::trace_compiler!(
            "fir",
            "qualified call expression={expression:?} span={:?} selected={selected:?}",
            self.file.expr_span(expression),
        );
        match selected {
            Some(ResolvedCall::Member(_)) => self.member_call(expression, receiver, arguments),
            Some(ResolvedCall::TopLevel(selected)) => {
                self.selected_top_level_call(expression, arguments, *selected)
            }
            Some(ResolvedCall::Extension(extension)) => {
                if let Some(constant) =
                    self.selected_constant_string_normalization(receiver, arguments, &extension)
                {
                    return Ok(FirExprKind::Constant(FirConstant::String(constant)));
                }
                let receiver =
                    self.explicit_extension_receiver(expression, receiver, extension.receiver)?;
                self.selected_extension_call(expression, arguments, *extension, Some(receiver))
            }
            Some(ResolvedCall::MemberExtension {
                dispatch_receiver,
                context_args,
                ..
            }) => {
                let selected = self
                    .info
                    .resolved_calls
                    .get(&expression)
                    .expect("the cloned member-extension call came from this entry");
                let target = self.member_extension_call_target(expression, selected)?;
                let cause = self.expression_origin(expression)?;
                let dispatch_receiver = self
                    .materialize_implicit_receiver(
                        cause,
                        self.file.expr_span(expression),
                        &dispatch_receiver,
                    )?
                    .ok_or_else(|| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::UnsupportedCallShape,
                        )
                    })?;
                let arguments = self.call_arguments_with_context(
                    expression,
                    arguments,
                    &target.parameters,
                    context_args.iter().map(Option::as_ref),
                    target.argument_vararg,
                )?;
                let parameter_types = self.published_parameter_types(
                    self.file.expr_span(expression),
                    &target.parameters,
                )?;
                Ok(FirExprKind::Call(FirCall {
                    target: target.target,
                    dispatch_receiver: Some(dispatch_receiver),
                    extension_receiver: Some(self.explicit_extension_receiver(
                        expression,
                        receiver,
                        target.extension_receiver,
                    )?),
                    parameter_types,
                    arguments: self.member_extension_arguments(
                        expression,
                        arguments,
                        target.extension_parameter,
                    )?,
                    substitutions: target.substitutions,
                    delegated_forwarder: None,
                    fake_override_siblings: Box::new([]),
                }))
            }
            Some(ResolvedCall::LocalFunction(local)) => {
                self.local_function_call(expression, arguments, *local)
            }
            Some(ResolvedCall::Companion(member)) => {
                self.selected_companion_call(expression, arguments, &member)
            }
            None => Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )),
        }
    }

    pub(super) fn unqualified_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        if let Some(ResolvedCall::LocalFunction(local)) =
            self.info.resolved_calls.get(&expression).cloned()
        {
            return self.local_function_call(expression, arguments, *local);
        }
        if let Some(ResolvedCall::MemberExtension {
            dispatch_receiver,
            context_args,
            ..
        }) = self.info.resolved_calls.get(&expression).cloned()
        {
            let selected = self
                .info
                .resolved_calls
                .get(&expression)
                .expect("the cloned member-extension call came from this entry");
            let target = self.member_extension_call_target(expression, selected)?;
            let cause = self.expression_origin(expression)?;
            let dispatch_receiver = self
                .materialize_implicit_receiver(
                    cause,
                    self.file.expr_span(expression),
                    &dispatch_receiver,
                )?
                .ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?;
            let extension_receiver = self.implicit_receiver(expression)?.ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
            let arguments = self.call_arguments_with_context(
                expression,
                arguments,
                &target.parameters,
                context_args.iter().map(Option::as_ref),
                target.argument_vararg,
            )?;
            let parameter_types = self
                .published_parameter_types(self.file.expr_span(expression), &target.parameters)?;
            return Ok(FirExprKind::Call(FirCall {
                target: target.target,
                dispatch_receiver: Some(dispatch_receiver),
                extension_receiver: Some(extension_receiver),
                parameter_types,
                arguments: self.member_extension_arguments(
                    expression,
                    arguments,
                    target.extension_parameter,
                )?,
                substitutions: target.substitutions,
                delegated_forwarder: None,
                fake_override_siblings: Box::new([]),
            }));
        }
        if let Some(ResolvedCall::Extension(extension)) =
            self.info.resolved_calls.get(&expression).cloned()
        {
            let receiver = Some(self.implicit_receiver(expression)?.ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?);
            return self.selected_extension_call(expression, arguments, *extension, receiver);
        }
        if self.info.resolved_top_level_call(expression).is_some() {
            return self.top_level_call(expression, arguments);
        }
        if let Some(ResolvedCall::Companion(member)) =
            self.info.resolved_calls.get(&expression).cloned()
        {
            return self.selected_companion_call(expression, arguments, &member);
        }
        let selected = self.info.resolved_member(expression).cloned();
        let Some(selected) = selected else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        };
        let receiver = self.implicit_receiver(expression)?.ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )
        })?;
        self.selected_member_call_with_semantics(expression, arguments, &selected, receiver)
    }

    /// Fold a constant receiver only after resolution selected the compiler-owned `kotlin.text`
    /// declaration. Source callables with the same spelling carry no intrinsic identity and remain
    /// ordinary checked calls. The fold is performed while the bounded source AST is alive; checked
    /// FIR retains only the resulting UTF-16 value.
    fn selected_constant_string_normalization(
        &self,
        receiver: ExprId,
        arguments: &[ExprId],
        extension: &crate::resolve::ResolvedExtensionCall,
    ) -> Option<crate::kt_string::KtString> {
        if extension.callable.singleton_dispatch.is_some() || !arguments.is_empty() {
            return None;
        }
        let intrinsic = selected_extension_intrinsic(extension)?;
        let receiver = self.file.const_string_value(receiver)?;
        match intrinsic {
            crate::libraries::CompilerIntrinsic::TrimIndent => {
                Some(crate::kt_string::trim_indent(&receiver))
            }
            crate::libraries::CompilerIntrinsic::TrimMargin => crate::kt_string::trim_margin(
                &receiver,
                &crate::kt_string::KtString::from(crate::kt_string::DEFAULT_MARGIN_PREFIX),
            ),
            _ => None,
        }
    }

    fn selected_extension_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        extension: crate::resolve::ResolvedExtensionCall,
        extension_receiver: Option<FirReceiver>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let dispatch_receiver = extension
            .callable
            .singleton_dispatch
            .as_deref()
            .map(|singleton| self.singleton_call_receiver(expression, singleton))
            .transpose()?;
        let context_count = extension
            .callable
            .context_count
            .min(extension.callable.params.len());
        let parameters = extension.callable.params[..context_count]
            .iter()
            .copied()
            .chain(extension.params.iter().copied())
            .collect::<Vec<_>>();
        let parameters =
            self.selected_call_parameters(expression, extension.stable_declaration, &parameters)?;
        let (mut target, substitutions) = self.extension_call_target(expression, &extension)?;
        // A classifier-associated extension is exposed to source as an ordinary extension call:
        // its explicit receiver is the resolved singleton value, while the declaration itself has
        // no singleton dispatch. Publish that exact checked edge on the external target before
        // common lowering can stage the receiver through a local. Backends consume the frozen
        // classifier; they never recover singleton authority from the eventual receiver syntax.
        if let FirCallTarget::External {
            singleton_dispatch, ..
        } = &mut target
        {
            if singleton_dispatch.is_none() {
                *singleton_dispatch = self.authenticated_singleton_receiver(
                    extension_receiver.as_ref(),
                    extension.receiver,
                );
            }
        }
        if let Some(body_plan @ crate::libraries::InlineBodyPlan::Iteration { .. }) =
            extension.callable.inline_body_plan.as_deref()
        {
            let span = self.file.expr_span(expression);
            let FirCallTarget::External {
                receiver: Some(receiver),
                parameters: target_parameters,
                inline_plan,
                ..
            } = &mut target
            else {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            };
            let published = super::inline_body_plan::publish_extension_iteration(
                body_plan,
                context_count,
                *receiver,
                target_parameters,
            )
            .map_err(|error| {
                crate::trace_compiler!(
                    "fir",
                    "inline iteration publication failed expression={expression:?} receiver={receiver:?} parameters={target_parameters:?} context_count={context_count} plan={body_plan:?} error={error:?}",
                );
                self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
            })?;
            *inline_plan = Some(Box::new(published));
        }
        let collection_transform = extension
            .callable
            .inline_body_plan
            .as_deref()
            .filter(|plan| {
                matches!(
                    plan,
                    crate::libraries::InlineBodyPlan::CollectionTransform { .. }
                )
            })
            .filter(|_| {
                arguments.iter().any(|argument| {
                    matches!(self.file.expr(*argument), Expr::Lambda { .. })
                        || matches!(
                            self.info.expr_lowers.get(argument),
                            Some(crate::resolve::ExprLowering::ConstructorRef { .. })
                        )
                })
            });
        if let Some(body_plan) = collection_transform {
            let span = self.file.expr_span(expression);
            let FirCallTarget::External {
                receiver: Some(receiver),
                parameters: target_parameters,
                inline_plan,
                ..
            } = &mut target
            else {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            };
            let published = super::inline_body_plan::publish_extension_collection_transform(
                body_plan,
                context_count,
                *receiver,
                target_parameters,
                extension.callable.ret,
            )
            .map_err(|error| {
                crate::trace_compiler!(
                    "fir",
                    "collection transform publication failed expression={expression:?} receiver={receiver:?} parameters={target_parameters:?} context_count={context_count} plan={body_plan:?} error={error:?}",
                );
                self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
            })?;
            *inline_plan = Some(Box::new(published));
        }
        let extension_parameter = match &target {
            FirCallTarget::External {
                extension_receiver_parameter,
                ..
            } => *extension_receiver_parameter,
            FirCallTarget::Module(_)
            | FirCallTarget::Intrinsic { .. }
            | FirCallTarget::Classifier { .. }
            | FirCallTarget::Super { .. } => None,
        };
        let checked_arguments = self.call_arguments_with_context(
            expression,
            arguments,
            &parameters,
            extension.context_args.iter().map(Option::as_ref),
            ArgumentVararg::of_source_parameters(extension.vararg_index),
        )?;
        let arguments = self.string_plus_arguments(&target, arguments, checked_arguments);
        Ok(FirExprKind::Call(FirCall {
            target,
            dispatch_receiver,
            extension_receiver,
            parameter_types: self
                .published_parameter_types(self.file.expr_span(expression), &parameters)?,
            arguments: self.member_extension_arguments(
                expression,
                arguments,
                extension_parameter,
            )?,
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings: Box::new([]),
        }))
    }

    pub(super) fn extension_call_target(
        &self,
        expression: ExprId,
        extension: &crate::resolve::ResolvedExtensionCall,
    ) -> Result<(FirCallTarget, Box<[FirTypeSubstitution]>), BodyCheckFailure> {
        let selected_intrinsic = selected_extension_intrinsic(extension);
        // Iteration plans are completed by `selected_extension_call` after their provider-owned
        // traversal identities have been specialized to the selected receiver. Every other plan
        // must convert successfully before an external target can be published.
        let deferred_iteration_plan = matches!(
            extension.callable.inline_body_plan.as_deref(),
            Some(
                crate::libraries::InlineBodyPlan::Iteration { .. }
                    | crate::libraries::InlineBodyPlan::CollectionTransform { .. }
            )
        );
        let inline_plan = if deferred_iteration_plan {
            None
        } else {
            extension.callable.inline_body_plan.as_deref()
        };
        let inline_dependency = extension
            .callable
            .external_identity
            .filter(|_| extension.callable.inline.can_inline());
        let operation = if super::string_plus::is_string_plus_extension(extension) {
            Some(FirIntrinsic::StringPlus {
                operator: matches!(self.file.expr(expression), Expr::Binary { .. }),
                inline_dependency,
            })
        } else {
            (selected_intrinsic == Some(crate::libraries::CompilerIntrinsic::NullableAnyToString))
                .then_some(FirIntrinsic::NullableAnyToString { inline_dependency })
        };
        if let Some(operation) = operation {
            if extension.callable.singleton_dispatch.is_some() {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
            let context_count = extension
                .callable
                .context_count
                .min(extension.callable.params.len());
            let parameters = extension.callable.params[..context_count]
                .iter()
                .copied()
                .chain(extension.params.iter().copied())
                .collect::<Vec<_>>();
            let parameters = self.selected_call_parameters(
                expression,
                extension.stable_declaration,
                &parameters,
            )?;
            let span = self.file.expr_span(expression);
            let resolved = |ty| {
                ResolvedTy::new(ty).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            };
            return Ok((
                FirCallTarget::Intrinsic {
                    operation,
                    receiver: Some(resolved(extension.receiver)?),
                    parameters: parameters
                        .iter()
                        .copied()
                        .map(resolved)
                        .collect::<Result<Vec<_>, _>>()?
                        .into_boxed_slice(),
                    result: resolved(extension.callable.ret)?,
                },
                Vec::<FirTypeSubstitution>::new().into_boxed_slice(),
            ));
        }
        if let Some(declaration) = extension.stable_declaration {
            let callable = self
                .index
                .callable_for_declaration(declaration)
                .ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStableCallTarget,
                    )
                })?;
            Ok((
                FirCallTarget::Module(callable.id),
                self.call_substitutions(expression, declaration)?,
            ))
        } else {
            let context_count = extension
                .callable
                .context_count
                .min(extension.callable.params.len());
            let parameters = extension.callable.params[..context_count]
                .iter()
                .copied()
                .chain(extension.params.iter().copied())
                .collect::<Vec<_>>();
            if let Some(singleton) = extension.callable.singleton_dispatch.as_deref() {
                let mut target_parameters = parameters;
                target_parameters.insert(context_count, extension.receiver);
                let signature = ExternalParameterSignature::from_selected(
                    extension.callable.declared_params.as_deref(),
                    extension.callable.inline,
                    &extension.callable.inline_modifiers,
                    ExternalReceiverParameter::InsertIntoModifiersOnly {
                        slot: context_count,
                    },
                )
                .map_err(|kind| self.failure(self.file.expr_span(expression), kind))?;
                let declaration = extension.callable.external_identity.ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStableCallTarget,
                    )
                })?;
                let (mut target, substitutions) = self.external_call_target_with_identity(
                    expression,
                    ExternalCallTarget {
                        declaration,
                        singleton_dispatch: Some(singleton.classifier),
                        receiver: Some(singleton.ty()),
                        declared_receiver: None,
                        declaring_receiver: None,
                        parameters: target_parameters,
                        declared_parameters: signature.declared_parameters,
                        inline_modifiers: signature.inline_modifiers,
                        result: extension.callable.ret,
                        declared_result: extension.callable.declared_ret,
                        overridden_results: &extension.callable.overridden_results,
                        semantic_role: extension.callable.semantic_role,
                        intrinsic_const: targets::is_intrinsic_const(
                            &extension.callable.annotations,
                        ),
                        numeric_unary:
                            crate::libraries::intrinsic_const_numeric::selected_callable_unary(
                                &extension.callable,
                            ),
                        overridden_declarations: &extension.callable.overridden_declarations,
                        suspend: extension.callable.suspend,
                        inline: extension.callable.inline,
                        inline_plan,
                        inline_receiver_parameter: None,
                        inline_signature: extension.callable.generic_sig.as_deref(),
                        reified_type_parameter_ordinals: &extension
                            .callable
                            .reified_type_parameter_ordinals,
                    },
                )?;
                let FirCallTarget::External {
                    extension_receiver_parameter,
                    ..
                } = &mut target
                else {
                    unreachable!("external target builder must produce an external call")
                };
                *extension_receiver_parameter =
                    Some(u32::try_from(context_count).map_err(|_| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::UnsupportedCallShape,
                        )
                    })?);
                Ok((target, substitutions))
            } else {
                self.external_call_target(
                    expression,
                    &extension.callable,
                    Some(extension.receiver),
                    parameters,
                    Some(context_count),
                    inline_plan,
                )
            }
        }
    }

    pub(super) fn singleton_call_receiver(
        &mut self,
        expression: ExprId,
        singleton: &crate::libraries::SingletonDispatch,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let cause = self.expression_origin(expression)?;
        let origin = self
            .origins
            .synthetic(cause, SyntheticOriginKind::ImplicitReceiver);
        let classifier = singleton.classifier;
        let ty = ResolvedTy::new(singleton.ty())
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let value = self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: FirExprKind::SingletonValue { classifier },
        });
        Ok(FirReceiver {
            value,
            conversion: None,
        })
    }

    fn expression_member_operator_target(
        &self,
        expression: ExprId,
        convention: &str,
    ) -> Result<ExpressionMemberOperatorTarget, BodyCheckFailure> {
        let selected = if convention == "get" {
            self.info.resolved_index_get_call(expression)
        } else {
            self.info.resolved_operator_call(expression, convention)
        };
        match selected {
            Some(ResolvedCall::Member(selected)) => {
                let (target, substitutions) = self.member_call_target(expression, selected)?;
                let declaration = self.resolved_member_declaration(selected);
                let parameters = self.selected_call_parameters(
                    expression,
                    declaration,
                    &selected.member.params,
                )?;
                Ok(ExpressionMemberOperatorTarget {
                    target,
                    substitutions,
                    extension: false,
                    context_arguments: selected.context_args.clone(),
                    vararg_index: self.declared_argument_vararg(
                        self.file.expr_span(expression),
                        selected.member.call_sig.vararg_index,
                        selected.context_args.len(),
                    )?,
                    parameters,
                    fake_override_siblings: self
                        .resolved_fake_override_siblings(&selected.member.fake_override_siblings),
                })
            }
            Some(ResolvedCall::Extension(selected)) => {
                let (target, substitutions) = self.extension_call_target(expression, selected)?;

                let context_count = selected
                    .callable
                    .context_count
                    .min(selected.callable.params.len());
                let parameters = selected.callable.params[..context_count]
                    .iter()
                    .copied()
                    .chain(selected.params.iter().copied())
                    .collect::<Vec<_>>();
                let parameters = self.selected_call_parameters(
                    expression,
                    selected.stable_declaration,
                    &parameters,
                )?;
                Ok(ExpressionMemberOperatorTarget {
                    target,
                    substitutions,
                    extension: true,
                    context_arguments: selected.context_args.clone(),
                    vararg_index: ArgumentVararg::of_source_parameters(selected.vararg_index),
                    parameters,
                    fake_override_siblings: Box::new([]),
                })
            }
            Some(
                ResolvedCall::TopLevel(_)
                | ResolvedCall::Companion(_)
                | ResolvedCall::MemberExtension { .. }
                | ResolvedCall::LocalFunction(_),
            )
            | None => Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )),
        }
    }

    fn statement_operator_target(
        &self,
        statement: StmtId,
        convention: &str,
    ) -> Result<(SelectedOperatorTarget, Box<[FirTypeSubstitution]>), BodyCheckFailure> {
        let span = self.file.stmt_spans.get(statement.0 as usize).copied();
        let selection = self
            .info
            .resolved_stmt_operator_selection(statement, convention)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
        let target = self.selected_call_target(span, Some(&selection.call))?;
        let substitutions = self.operator_substitutions(span, &target.target, selection)?;
        Ok((target, substitutions))
    }

    /// Map one already-selected operator call onto a checked FIR target.
    ///
    /// Module and dependency providers differ only in linkage: a same-module target carries its
    /// stable `CallableId`, a dependency target its `ExternalCallableId` plus the semantic signature
    /// the emitter needs. Every operator convention — index access, in-place compound assignment,
    /// increment — routes through here, so a convention cannot silently support source receivers
    /// only.
    pub(super) fn selected_call_target(
        &self,
        span: Option<crate::diag::Span>,
        call: Option<&ResolvedCall>,
    ) -> Result<SelectedOperatorTarget, BodyCheckFailure> {
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        match call {
            Some(ResolvedCall::Member(selected)) => {
                let target = if let Some(declaration) = self.resolved_member_declaration(selected) {
                    self.index
                        .callable_for_declaration(declaration)
                        .map(|callable| FirCallTarget::Module(callable.id))
                        .ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?
                } else {
                    let (declared_parameters, inline_modifiers) =
                        ExternalParameterSignature::from_selected(
                            selected.member.declared_params.as_deref(),
                            selected.member.inline,
                            &selected.member.call_sig.inline_modifiers,
                            ExternalReceiverParameter::None,
                        )
                        .map_err(|kind| self.failure(span, kind))?
                        .resolve(resolved)?;
                    FirCallTarget::External {
                        declaring_receiver: selected
                            .declaring_receiver
                            .map(resolved)
                            .transpose()?,
                        declaration: selected.member.external_identity.ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?,
                        singleton_dispatch: selected
                            .member
                            .singleton_dispatch
                            .as_deref()
                            .map(|singleton| singleton.classifier),
                        default_provider: selected.member.external_default_provider,
                        receiver: Some(resolved(selected.receiver)?),
                        declared_receiver: None,
                        parameters: selected
                            .member
                            .params
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        declared_parameters,
                        inline_modifiers,
                        result: resolved(selected.ret)?,
                        declared_result: selected.member.declared_ret.map(resolved).transpose()?,
                        overridden_results: selected
                            .member
                            .overridden_results
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        semantic_role: selected.member.semantic_role,
                        intrinsic_const: targets::is_intrinsic_const(&selected.member.annotations),
                        numeric_unary:
                            crate::libraries::intrinsic_const_numeric::selected_member_unary(
                                &selected.member,
                            ),
                        overridden_declarations: selected.member.overridden_declarations.clone(),
                        suspend: selected.member.suspend(),
                        inline: selected.member.inline,
                        inline_plan: publish_inline_body_plan(
                            selected.member.inline_body_plan.as_deref(),
                            None,
                            selected.member.generic_sig.as_ref(),
                        )
                        .map_err(|_| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?,
                        extension_receiver_parameter: None,
                    }
                };
                let context_count = selected.context_args.len();
                let parameters = selected
                    .member
                    .params
                    .get(context_count..)
                    .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let context_parameters = selected.member.params[..context_count]
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                Ok(SelectedOperatorTarget {
                    target,
                    extension: false,
                    context_parameters,
                    value_parameters: parameters,
                    vararg: self.declared_argument_vararg(
                        span,
                        selected.member.call_sig.vararg_index,
                        selected.context_args.len(),
                    )?,
                    context_arguments: selected.context_args.clone(),
                    fake_override_siblings: self
                        .resolved_fake_override_siblings(&selected.member.fake_override_siblings),
                })
            }
            Some(ResolvedCall::Extension(selected)) => {
                let context_count = selected
                    .callable
                    .context_count
                    .min(selected.callable.params.len());
                let target = if let Some(declaration) = selected.stable_declaration {
                    self.index
                        .callable_for_declaration(declaration)
                        .map(|callable| FirCallTarget::Module(callable.id))
                        .ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?
                } else {
                    let (declared_parameters, inline_modifiers) =
                        ExternalParameterSignature::from_selected(
                            selected.callable.declared_params.as_deref(),
                            selected.callable.inline,
                            &selected.callable.inline_modifiers,
                            ExternalReceiverParameter::RemoveFromDeclared {
                                slot: context_count,
                            },
                        )
                        .map_err(|kind| self.failure(span, kind))?
                        .resolve(resolved)?;
                    FirCallTarget::External {
                        declaration: selected.callable.external_identity.ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?,
                        singleton_dispatch: selected
                            .callable
                            .singleton_dispatch
                            .as_deref()
                            .map(|singleton| singleton.classifier),
                        default_provider: selected.callable.external_default_provider,
                        receiver: Some(resolved(selected.receiver)?),
                        declared_receiver: selected
                            .callable
                            .source_receiver
                            .map(resolved)
                            .transpose()?,
                        declaring_receiver: None,
                        parameters: selected.callable.params[..context_count]
                            .iter()
                            .copied()
                            .chain(selected.params.iter().copied())
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        declared_parameters,
                        inline_modifiers,
                        result: resolved(selected.callable.ret)?,
                        declared_result: selected
                            .callable
                            .declared_ret
                            .map(resolved)
                            .transpose()?,
                        overridden_results: selected
                            .callable
                            .overridden_results
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        semantic_role: selected.callable.semantic_role,
                        intrinsic_const: targets::is_intrinsic_const(
                            &selected.callable.annotations,
                        ),
                        numeric_unary:
                            crate::libraries::intrinsic_const_numeric::selected_callable_unary(
                                &selected.callable,
                            ),
                        overridden_declarations: selected.callable.overridden_declarations.clone(),
                        suspend: selected.callable.suspend,
                        inline: selected.callable.inline,
                        inline_plan: publish_inline_body_plan(
                            selected.callable.inline_body_plan.as_deref(),
                            Some(context_count),
                            selected.callable.generic_sig.as_deref(),
                        )
                        .map_err(|_| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?,
                        extension_receiver_parameter: None,
                    }
                };
                let parameters = selected
                    .params
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let context_parameters = selected.callable.params[..context_count]
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                Ok(SelectedOperatorTarget {
                    target,
                    extension: true,
                    context_parameters,
                    value_parameters: parameters,
                    vararg: ArgumentVararg::of_source_parameters(selected.vararg_index),
                    context_arguments: selected.context_args.clone(),
                    fake_override_siblings: Box::new([]),
                })
            }
            Some(ResolvedCall::MemberExtension {
                stable_declaration,
                external_identity,
                external_default_provider,
                dispatch_receiver,
                extension_receiver,
                params,
                physical_params,
                declared_params,
                inline_modifiers,
                context_args,
                ret,
                declared_ret,
                overridden_results,
                suspend,
                inline,
                inline_body_plan,
                vararg_index,
                generic_sig,
                ..
            }) => {
                let context_count = context_args.len();
                let mut params = params.clone();
                self.restore_member_extension_vararg(
                    span,
                    &mut params,
                    physical_params,
                    *vararg_index,
                )?;
                let parameters = params
                    .get(context_count..)
                    .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let target = if let Some(declaration) = stable_declaration {
                    self.index
                        .callable_for_declaration(*declaration)
                        .map(|callable| FirCallTarget::Module(callable.id))
                        .ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?
                } else {
                    let extension_parameter = u32::try_from(context_count).map_err(|_| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?;
                    let mut target_parameters = params.clone();
                    target_parameters.insert(context_count, *extension_receiver);
                    let (declared_parameters, target_inline_modifiers) =
                        ExternalParameterSignature::from_selected(
                            Some(declared_params),
                            *inline,
                            inline_modifiers,
                            ExternalReceiverParameter::InsertIntoBoth {
                                slot: context_count,
                                generic_sig: generic_sig.as_deref(),
                                selected_receiver: *extension_receiver,
                            },
                        )
                        .map_err(|kind| self.failure(span, kind))?
                        .resolve(resolved)?;
                    FirCallTarget::External {
                        declaration: external_identity.ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?,
                        singleton_dispatch: dispatch_receiver
                            .singleton
                            .as_ref()
                            .map(|singleton| singleton.classifier),
                        default_provider: *external_default_provider,
                        receiver: Some(resolved(dispatch_receiver.ty)?),
                        declared_receiver: None,
                        declaring_receiver: None,
                        parameters: target_parameters
                            .into_iter()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        declared_parameters,
                        inline_modifiers: target_inline_modifiers,
                        result: resolved(*ret)?,
                        declared_result: declared_ret.map(resolved).transpose()?,
                        overridden_results: overridden_results
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        semantic_role: None,
                        intrinsic_const: false,
                        numeric_unary: None,
                        overridden_declarations: Box::new([]),
                        suspend: *suspend,
                        inline: *inline,
                        inline_plan: publish_inline_body_plan(
                            inline_body_plan.as_deref(),
                            None,
                            None,
                        )
                        .map_err(|_| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?,
                        extension_receiver_parameter: Some(extension_parameter),
                    }
                };
                let context_parameters = params[..context_count]
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                Ok(SelectedOperatorTarget {
                    target,
                    extension: true,
                    context_parameters,
                    value_parameters: parameters,
                    vararg: self.declared_argument_vararg(span, *vararg_index, context_count)?,
                    context_arguments: context_args.clone(),
                    fake_override_siblings: Box::new([]),
                })
            }
            Some(
                ResolvedCall::TopLevel(_)
                | ResolvedCall::Companion(_)
                | ResolvedCall::LocalFunction(_),
            )
            | None => Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)),
        }
    }

    /// The selected type arguments of the call published for `expression`. The range builder of
    /// `x in a..b` shares its expression key with the `contains` call, so it reads none.
    pub(super) fn external_call_target(
        &self,
        expression: ExprId,
        callable: &crate::libraries::LibraryCallable,
        receiver: Option<Ty>,
        parameters: impl IntoIterator<Item = Ty>,
        inline_receiver_parameter: Option<usize>,
        inline_plan: Option<&crate::libraries::InlineBodyPlan>,
    ) -> Result<(FirCallTarget, Box<[FirTypeSubstitution]>), BodyCheckFailure> {
        let declaration = callable.external_identity.ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStableCallTarget,
            )
        })?;
        let signature = ExternalParameterSignature::from_selected(
            callable.declared_params.as_deref(),
            callable.inline,
            &callable.inline_modifiers,
            match inline_receiver_parameter {
                Some(slot) => ExternalReceiverParameter::RemoveFromDeclared { slot },
                None => ExternalReceiverParameter::None,
            },
        )
        .map_err(|kind| self.failure(self.file.expr_span(expression), kind))?;
        let (mut target, substitutions) = self.external_call_target_with_identity(
            expression,
            ExternalCallTarget {
                declaration,
                singleton_dispatch: callable
                    .singleton_dispatch
                    .as_deref()
                    .map(|singleton| singleton.classifier),
                receiver,
                declared_receiver: callable.source_receiver,
                declaring_receiver: None,
                parameters: parameters.into_iter().collect(),
                declared_parameters: signature.declared_parameters,
                inline_modifiers: signature.inline_modifiers,
                result: callable.ret,
                declared_result: callable.declared_ret,
                overridden_results: &callable.overridden_results,
                semantic_role: callable.semantic_role,
                intrinsic_const: targets::is_intrinsic_const(&callable.annotations),
                numeric_unary: crate::libraries::intrinsic_const_numeric::selected_callable_unary(
                    callable,
                ),
                overridden_declarations: &callable.overridden_declarations,
                suspend: callable.suspend,
                inline: callable.inline,
                inline_plan,
                inline_receiver_parameter,
                inline_signature: callable.generic_sig.as_deref(),
                reified_type_parameter_ordinals: &callable.reified_type_parameter_ordinals,
            },
        )?;
        let FirCallTarget::External {
            default_provider, ..
        } = &mut target
        else {
            unreachable!("external target builder must produce an external call")
        };
        *default_provider = callable.external_default_provider;
        Ok((target, substitutions))
    }

    fn external_call_target_with_identity(
        &self,
        expression: ExprId,
        call: ExternalCallTarget<'_>,
    ) -> Result<(FirCallTarget, Box<[FirTypeSubstitution]>), BodyCheckFailure> {
        let ExternalCallTarget {
            declaration,
            singleton_dispatch,
            receiver,
            declared_receiver,
            declaring_receiver,
            parameters,
            declared_parameters,
            inline_modifiers,
            result,
            declared_result,
            overridden_results,
            semantic_role,
            intrinsic_const,
            numeric_unary,
            overridden_declarations,
            suspend,
            inline,
            inline_plan,
            inline_receiver_parameter,
            inline_signature,
            reified_type_parameter_ordinals,
        } = call;
        let resolved = |ty| {
            ResolvedTy::new(ty).map_err(|error| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnpublishableType(error),
                )
            })
        };
        let parameters = parameters
            .into_iter()
            .map(resolved)
            .collect::<Result<Vec<_>, _>>()?;
        let declared_parameters = declared_parameters
            .map(|params| {
                params
                    .into_iter()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()
                    .map(Vec::into_boxed_slice)
            })
            .transpose()?;
        let substitutions = self.external_substitutions(
            self.file.expr_span(expression),
            declaration,
            reified_type_parameter_ordinals,
            self.checked_type_arguments(expression),
        )?;
        Ok((
            FirCallTarget::External {
                declaring_receiver: declaring_receiver.map(resolved).transpose()?,
                declaration,
                singleton_dispatch,
                default_provider: None,
                receiver: receiver.map(resolved).transpose()?,
                declared_receiver: declared_receiver.map(resolved).transpose()?,
                parameters: parameters.clone().into_boxed_slice(),
                declared_parameters,
                inline_modifiers: inline_modifiers.into_boxed_slice(),
                result: resolved(result)?,
                declared_result: declared_result.map(resolved).transpose()?,
                overridden_results: overridden_results
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice(),
                semantic_role,
                intrinsic_const,
                numeric_unary,
                overridden_declarations: overridden_declarations.into(),
                suspend,
                inline,
                inline_plan: publish_inline_body_plan(
                    inline_plan,
                    inline_receiver_parameter,
                    inline_signature,
                )
                .map_err(|_| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?,
                extension_receiver_parameter: None,
            },
            substitutions,
        ))
    }

    pub(super) fn top_level_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let selected = self
            .info
            .resolved_top_level_call(expression)
            .cloned()
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        self.selected_top_level_call(expression, arguments, selected)
    }

    fn selected_top_level_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        selected: crate::resolve::ResolvedTopLevelCall,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        crate::trace_compiler!(
            "fir",
            "selected top-level call expression={expression:?} declaration={:?} external={:?} suspend={} params={:?} result={:?} type_args={:?}",
            selected.stable_declaration,
            selected.callable.external_identity,
            selected.callable.suspend,
            selected.callable.params,
            selected.callable.ret,
            self.info.resolved_call_type_arguments(expression),
        );
        if let Some(crate::libraries::CompilerIntrinsic::ArrayFactory(kind)) =
            selected.callable.compiler_intrinsic
        {
            return self.array_operation(expression, arguments, kind);
        }
        if selected.callable.compiler_intrinsic == Some(crate::libraries::CompilerIntrinsic::TypeOf)
            && !self.file.language.recursive_type_of
        {
            let ty = self
                .info
                .resolved_call_type_arguments(expression)
                .and_then(|arguments| arguments.first())
                .copied()
                .flatten()
                .ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?;
            let owner = DeclarationId::from_raw(self.body.owner().raw());
            if let Some(parameter) = recursive_type_of_parameter(self.index, owner, ty) {
                let name = self.index.type_parameter_name(parameter).ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStableCallTarget,
                    )
                })?;
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::RecursiveTypeOf(name.into()),
                ));
            }
        }
        let dispatch_receiver = selected
            .callable
            .singleton_dispatch
            .as_deref()
            .map(|singleton| self.singleton_call_receiver(expression, singleton))
            .transpose()?;
        let dispatch_ty = selected
            .callable
            .singleton_dispatch
            .as_deref()
            .map(|singleton| singleton.ty());
        let selected_classifier_intrinsic = super::enum_reflection::selected_classifier_call(
            selected.callable.compiler_intrinsic,
            selected.callable.ret,
        );
        let reified_enum_operation = super::enum_reflection::reified_parameter_operation(
            selected.callable.compiler_intrinsic,
            selected.callable.ret,
            |classifier| {
                ResolvedTy::new(classifier).map_err(|error| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnpublishableType(error),
                    )
                })
            },
        )?;
        let selected_intrinsic = self
            .selected_library_intrinsic(expression, &selected, dispatch_ty)?
            .or(reified_enum_operation);
        let (target, substitutions) =
            if let Some((classifier, operation)) = selected_classifier_intrinsic {
                if dispatch_receiver.is_some() {
                    return Err(self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    ));
                }
                let span = self.file.expr_span(expression);
                let resolved = |ty| {
                    ResolvedTy::new(ty).map_err(|error| {
                        self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                    })
                };
                (
                    FirCallTarget::Classifier {
                        classifier,
                        operation,
                        parameters: selected
                            .callable
                            .params
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        result: resolved(selected.callable.ret)?,
                    },
                    Vec::<FirTypeSubstitution>::new().into_boxed_slice(),
                )
            } else if let Some(operation) = selected_intrinsic {
                if dispatch_receiver.is_some() {
                    return Err(self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    ));
                }
                let span = self.file.expr_span(expression);
                let resolved = |ty| {
                    ResolvedTy::new(ty).map_err(|error| {
                        self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                    })
                };
                (
                    FirCallTarget::Intrinsic {
                        operation,
                        receiver: None,
                        parameters: selected
                            .callable
                            .params
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        result: resolved(selected.callable.ret)?,
                    },
                    Vec::<FirTypeSubstitution>::new().into_boxed_slice(),
                )
            } else if let Some(declaration) = selected.stable_declaration {
                let callable = self
                    .index
                    .callable_for_declaration(declaration)
                    .ok_or_else(|| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::MissingStableCallTarget,
                        )
                    })?;
                (
                    FirCallTarget::Module(callable.id),
                    self.call_substitutions(expression, declaration)?,
                )
            } else {
                self.external_call_target(
                    expression,
                    &selected.callable,
                    dispatch_ty,
                    selected.callable.params.iter().copied(),
                    None,
                    selected.callable.inline_body_plan.as_deref(),
                )?
            };
        let parameters = self.selected_call_parameters(
            expression,
            selected.stable_declaration,
            &selected.callable.params,
        )?;
        let checked_arguments = self.call_arguments_with_context(
            expression,
            arguments,
            &parameters,
            selected.context_args.iter().map(Option::as_ref),
            self.declared_argument_vararg(
                self.file.expr_span(expression),
                selected.vararg_index,
                selected.context_args.len(),
            )?,
        )?;
        if super::static_c_function::is_static_c_function(&selected.callable) {
            self.check_static_c_function_argument(expression, arguments, &checked_arguments)?;
        }
        Ok(FirExprKind::Call(FirCall {
            target,
            dispatch_receiver,
            extension_receiver: None,
            parameter_types: self
                .published_parameter_types(self.file.expr_span(expression), &parameters)?,
            arguments: checked_arguments,
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings: Box::new([]),
        }))
    }

    pub(super) fn member_call(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
        arguments: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let selected = self
            .info
            .resolved_member(expression)
            .cloned()
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        let receiver_expression = receiver;
        let receiver = self.explicit_dispatch_receiver(receiver)?;
        let mut call =
            self.selected_member_call_with_semantics(expression, arguments, &selected, receiver)?;
        if let FirExprKind::Call(checked) = &mut call {
            self.guard_defaulted_call_receiver(receiver_expression, checked)?;
        }
        Ok(call)
    }

    /// A member call that omits an argument runs the member's `$default` stub, which takes the
    /// receiver as its first value parameter. kotlinc's implicit not-null cast guards a Java value
    /// at that parameter, so a platform receiver is checked although a call that supplies every
    /// argument leaves it unchecked.
    fn guard_defaulted_call_receiver(
        &mut self,
        receiver: ExprId,
        call: &mut FirCall,
    ) -> Result<(), BodyCheckFailure> {
        let omits_argument = call
            .arguments
            .iter()
            .any(|argument| matches!(argument, FirCallArgument::Default { .. }));
        let Some(dispatch) = call.dispatch_receiver.as_mut() else {
            return Ok(());
        };
        if !omits_argument
            || dispatch.conversion.is_some()
            || !self.info.produces_unchecked_java_value(receiver)
        {
            return Ok(());
        }
        let span = self
            .file
            .expr_span(receiver)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let received = self.info.semantic_ty(receiver).platform_lower_bound();
        let target = self.resolved_type(span, received)?;
        let cause = self.expression_origin(receiver)?;
        dispatch.conversion =
            Some(self.platform_producer_conversion(receiver, dispatch.value, cause, target));
        Ok(())
    }

    /// Publish compiler-supplied member realizations from the exact selected declaration. Explicit
    /// and implicit receiver syntax must converge here; neither the callable spelling nor the
    /// backend is allowed to rediscover whether the declaration is an intrinsic or range builder.
    fn selected_member_call_with_semantics(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        selected: &crate::symbol_resolver::ResolvedMember,
        receiver: FirReceiver,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        if let Some(invoke) =
            self.function_classifier_invoke(expression, arguments, selected, receiver)?
        {
            return Ok(invoke);
        }
        if let crate::libraries::MemberRealization::RangeConstruction { open_end } =
            selected.member.realization
        {
            let [end] = arguments else {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            };
            return Ok(FirExprKind::Range {
                operation: if open_end {
                    FirRangeOperation::OpenEnd
                } else {
                    FirRangeOperation::Through
                },
                start: receiver.value,
                start_type: self.resolved_type(
                    self.file.expr_span(expression).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    selected.receiver,
                )?,
                end: self.expression(*end)?,
                end_type: self.resolved_type(
                    self.file.expr_span(*end).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    selected.member.params[0],
                )?,
                ends_inlined_call: selected.member.inline.can_inline(),
                declaration: selected.member.external_identity,
            });
        }
        let primitive_operation = match selected.member.realization {
            crate::libraries::MemberRealization::Intrinsic(intrinsic) => Some(intrinsic),
            crate::libraries::MemberRealization::Dispatch
            | crate::libraries::MemberRealization::Direct { .. }
            | crate::libraries::MemberRealization::RangeConstruction { .. } => None,
        };
        if let Some(operation) =
            primitive_operation.and_then(super::compiler_intrinsics::binary_operation)
        {
            let [argument] = arguments else {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            };
            // A platform/generic wrapper may select Kotlin's primitive operator while its source
            // value still occupies a reference slot (`java.util.Map<K, Int>.forEach` exposes its
            // second SAM parameter as flexible `Int!`). The selected intrinsic fixes the semantic
            // primitive operands; publish both representation boundaries in FIR so common lowering
            // never has to infer an unbox from the eventual arithmetic instruction.
            let cause = self.expression_origin(expression)?;
            let (_, lhs_target, rhs_target) = super::compiler_intrinsics::binary_semantics(
                primitive_operation.expect("primitive binary operation"),
                selected.member.params[0],
                selected.member.ret,
            )
            .expect("the selected intrinsic already mapped to a binary operation");
            let lhs_target = ResolvedTy::new(lhs_target).map_err(|error| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnpublishableType(error),
                )
            })?;
            let rhs_target = ResolvedTy::new(rhs_target).map_err(|error| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnpublishableType(error),
                )
            })?;
            let lhs_actual = self
                .body
                .expr(receiver.value)
                .ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?
                .ty;
            let lhs_conversion = self
                .selected_type_conversion(lhs_actual, lhs_target, cause)
                .or(receiver.conversion);
            let lhs = self.convert_fir_value(receiver.value, lhs_target, lhs_conversion);
            let rhs = self.value_at_selected_boundary(*argument, rhs_target)?;
            return Ok(FirExprKind::Binary {
                operation,
                lhs,
                rhs,
                zero_divisor: primitive_operation
                    .and_then(crate::libraries::CompilerIntrinsic::zero_divisor_check),
                source_operator: false,
            });
        }
        if primitive_operation == Some(crate::libraries::CompilerIntrinsic::PrimitiveCompare) {
            return self.primitive_compare_call(expression, receiver, arguments, selected);
        }
        if let Some(crate::libraries::CompilerIntrinsic::PrimitiveUnary(operation)) =
            primitive_operation
        {
            if !arguments.is_empty() {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
            let cause = self.expression_origin(expression)?;
            let target = ResolvedTy::new(selected.receiver.canonical_semantic().non_null())
                .map_err(|error| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnpublishableType(error),
                    )
                })?;
            let actual = self
                .body
                .expr(receiver.value)
                .ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?
                .ty;
            let conversion = self
                .selected_type_conversion(actual, target, cause)
                .or(receiver.conversion);
            return Ok(FirExprKind::Unary {
                operation: match operation {
                    crate::libraries::PrimitiveUnaryIntrinsic::Identity => {
                        FirUnaryOperation::Identity
                    }
                    crate::libraries::PrimitiveUnaryIntrinsic::Negate => FirUnaryOperation::Negate,
                },
                operand: self.convert_fir_value(receiver.value, target, conversion),
            });
        }
        if primitive_operation == Some(crate::libraries::CompilerIntrinsic::PrimitiveBitNot) {
            if !arguments.is_empty() {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
            return Ok(FirExprKind::Unary {
                operation: FirUnaryOperation::BitwiseNot,
                operand: receiver.value,
            });
        }
        if primitive_operation == Some(crate::libraries::CompilerIntrinsic::BooleanNot) {
            if !arguments.is_empty() {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
            return Ok(FirExprKind::Unary {
                operation: FirUnaryOperation::BooleanNot,
                operand: receiver.value,
            });
        }
        let operation = if super::string_plus::is_string_plus_member(&selected.member) {
            Some(FirIntrinsic::StringPlus {
                operator: matches!(self.file.expr(expression), Expr::Binary { .. }),
                inline_dependency: None,
            })
        } else {
            match primitive_operation {
                Some(crate::libraries::CompilerIntrinsic::StringGet) => {
                    Some(FirIntrinsic::StringGet)
                }
                Some(crate::libraries::CompilerIntrinsic::NullableAnyToString) => {
                    Some(FirIntrinsic::NullableAnyToString {
                        inline_dependency: None,
                    })
                }
                _ => None,
            }
        };
        if let Some(operation) = operation {
            let expected_arguments = usize::from(!matches!(
                operation,
                FirIntrinsic::NullableAnyToString { .. }
            ));
            if arguments.len() != expected_arguments {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
            let resolved = |ty| {
                ResolvedTy::new(ty).map_err(|error| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnpublishableType(error),
                    )
                })
            };
            let target = FirCallTarget::Intrinsic {
                operation,
                receiver: Some(resolved(selected.receiver)?),
                parameters: selected
                    .member
                    .params
                    .iter()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice(),
                result: resolved(selected.ret)?,
            };
            let parameter_types = selected
                .member
                .params
                .iter()
                .copied()
                .map(resolved)
                .collect::<Result<Vec<_>, _>>()?
                .into_boxed_slice();
            let checked_arguments = self.call_arguments_with_context(
                expression,
                arguments,
                &selected.member.params,
                selected.context_args.iter().map(Option::as_ref),
                self.declared_argument_vararg(
                    self.file.expr_span(expression),
                    selected.member.call_sig.vararg_index,
                    selected.context_args.len(),
                )?,
            )?;
            return Ok(FirExprKind::Call(FirCall {
                arguments: self.string_plus_arguments(&target, arguments, checked_arguments),
                target,
                dispatch_receiver: Some(receiver),
                extension_receiver: None,
                parameter_types,
                substitutions: Box::new([]),
                delegated_forwarder: None,
                fake_override_siblings: Box::new([]),
            }));
        }
        if selected.member.realization
            == crate::libraries::MemberRealization::Intrinsic(
                crate::libraries::CompilerIntrinsic::NumericConversion,
            )
        {
            if !arguments.is_empty() {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
            let cause = self.expression_origin(expression)?;
            let target = ResolvedTy::new(selected.ret.canonical_semantic()).map_err(|error| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnpublishableType(error),
                )
            })?;
            return Ok(FirExprKind::ImplicitConversion {
                value: receiver.value,
                conversion: FirConversion {
                    origin: cause,
                    kind: FirConversionKind::NumericConversion { to: target },
                },
            });
        }
        self.selected_member_call_with_receiver(expression, arguments, selected, receiver)
    }

    /// Publish an exact member callable after another checked source construct (notably an
    /// accessor-derived property) has already materialized its dispatch receiver. Selection is
    /// complete; this only converts the selected callable and argument mapping into stable FIR.
    pub(super) fn selected_member_call_with_receiver(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        selected: &crate::symbol_resolver::ResolvedMember,
        receiver: FirReceiver,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let cause = self.expression_origin(expression)?;
        let receiver = self.unnarrowed_receiver(expression, receiver)?;
        let receiver = FirReceiver {
            value: receiver.value,
            conversion: self.receiver_conversion(
                expression,
                cause,
                receiver,
                Some(selected.receiver),
            )?,
        };
        let (target, substitutions) = self.member_call_target(expression, selected)?;
        let declaration = self.resolved_member_declaration(selected);
        let parameters =
            self.selected_call_parameters(expression, declaration, &selected.member.params)?;
        Ok(FirExprKind::Call(FirCall {
            target,
            dispatch_receiver: Some(receiver),
            extension_receiver: None,
            parameter_types: self
                .published_parameter_types(self.file.expr_span(expression), &parameters)?,
            arguments: self.call_arguments_with_context(
                expression,
                arguments,
                &parameters,
                selected.context_args.iter().map(Option::as_ref),
                self.declared_argument_vararg(
                    self.file.expr_span(expression),
                    selected.member.call_sig.vararg_index,
                    selected.context_args.len(),
                )?,
            )?,
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings: self
                .resolved_fake_override_siblings(&selected.member.fake_override_siblings),
        }))
    }

    /// `receiver` without the smart cast that narrowed it, when the checker selected the call's
    /// member on the type the receiver had before that cast (`resolve::unnarrowed_member_receiver`):
    /// the call dispatches on the unnarrowed value, so no cast is emitted.
    pub(super) fn unnarrowed_receiver(
        &mut self,
        expression: ExprId,
        receiver: FirReceiver,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let Some(selected) = self
            .info
            .unnarrowed_dispatch_calls
            .get(&expression)
            .copied()
        else {
            return Ok(receiver);
        };
        let value = match self.body.expr(receiver.value).map(|value| &value.kind) {
            // A narrowed read is its unnarrowed value under a smart cast.
            Some(FirExprKind::ImplicitConversion {
                value,
                conversion:
                    FirConversion {
                        kind: FirConversionKind::SmartCast { .. },
                        ..
                    },
            }) if receiver.conversion.is_none() => *value,
            _ => receiver.value,
        };
        // A receiver or property read whose own node carries the narrowed type reads the same
        // runtime value as its declared type.
        let span = self.file.expr_span(expression);
        let unnarrowed = ResolvedTy::new(selected)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        if let Some(read) = self.body.expr_mut(value) {
            read.ty = unnarrowed;
        }
        Ok(FirReceiver {
            value,
            conversion: None,
        })
    }

    /// Statement-form property setter call. There is no source call expression to use for argument
    /// mapping: `value` is the setter's argument, not the call site itself. Build the already-known
    /// context/value slots directly so checking the value cannot recurse into itself.
    pub(super) fn selected_member_setter_call(
        &mut self,
        value: ExprId,
        selected: &crate::symbol_resolver::ResolvedMember,
        receiver: FirReceiver,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let cause = self.expression_origin(value)?;
        let span = self.file.expr_span(value);
        let (target, substitutions) = self.member_call_target(value, selected)?;
        let parameters = self.selected_call_parameters(
            value,
            self.resolved_member_declaration(selected),
            &selected.member.params,
        )?;
        let mut arguments = selected
            .context_args
            .iter()
            .enumerate()
            .map(|(parameter, argument)| {
                let argument = argument.as_ref().ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                })?;
                let context = self.materialize_context_argument(value, cause, argument)?;
                Ok(FirCallArgument::Expression {
                    parameter: u32::try_from(parameter).map_err(|_| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?,
                    value: context.value,
                    conversion: self.receiver_conversion(
                        value,
                        cause,
                        context,
                        parameters.get(parameter).copied(),
                    )?,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        let parameter = selected.context_args.len();
        let target_ty = parameters
            .get(parameter)
            .copied()
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        let value_expression = self.expression(value)?;
        arguments.push(FirCallArgument::Expression {
            parameter: u32::try_from(parameter)
                .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?,
            value: value_expression,
            conversion: self.selected_value_conversion(
                value,
                value_expression,
                ResolvedTy::new(target_ty).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })?,
                cause,
            )?,
        });
        Ok(FirExprKind::Call(FirCall {
            target,
            dispatch_receiver: Some(receiver),
            extension_receiver: None,
            parameter_types: self.published_parameter_types(span, &parameters)?,
            arguments: arguments.into_boxed_slice(),
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings: self
                .resolved_fake_override_siblings(&selected.member.fake_override_siblings),
        }))
    }

    fn resolved_fake_override_siblings(
        &self,
        siblings: &[crate::libraries::FakeOverrideSibling],
    ) -> Box<[crate::fir::ResolvedFunctionOverrideTarget]> {
        siblings
            .iter()
            .filter_map(|sibling| match *sibling {
                crate::libraries::FakeOverrideSibling::Module(declaration) => self
                    .index
                    .callable_for_declaration(declaration)
                    .map(|callable| {
                        crate::fir::ResolvedFunctionOverrideTarget::Module(callable.id)
                    }),
                crate::libraries::FakeOverrideSibling::External(external) => Some(
                    crate::fir::ResolvedFunctionOverrideTarget::External(external),
                ),
            })
            .collect()
    }

    fn resolved_member_declaration(
        &self,
        selected: &crate::symbol_resolver::ResolvedMember,
    ) -> Option<DeclarationId> {
        selected.member.stable_declaration.or_else(|| {
            super::redeclared_members::redeclared_library_member(
                self.index,
                self.source.raw(),
                &selected.member,
                selected.context_args.len(),
            )
            .map(|(declaration, _)| declaration)
        })
    }

    pub(super) fn member_call_target(
        &self,
        expression: ExprId,
        selected: &crate::symbol_resolver::ResolvedMember,
    ) -> Result<(FirCallTarget, Box<[FirTypeSubstitution]>), BodyCheckFailure> {
        if let Some(declaration) = self.resolved_member_declaration(selected) {
            crate::trace_compiler!(
                "fir",
                "publish member call expression={expression:?} declaration={declaration:?} name={} type_args={:?}",
                selected.member.name,
                self.info.resolved_call_type_arguments(expression),
            );
            let callable = self
                .index
                .callable_for_declaration(declaration)
                .ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStableCallTarget,
                    )
                })?;
            return Ok((
                FirCallTarget::Module(callable.id),
                self.call_substitutions(expression, declaration)?,
            ));
        }
        let declaration = selected.member.external_identity.ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStableCallTarget,
            )
        })?;
        crate::trace_compiler!(
            "fir",
            "checked external member target id={declaration:?} owner={:?} name={} params={:?} result={:?}",
            selected.member.owner,
            selected.member.name,
            selected.member.params,
            selected.ret,
        );
        let signature = ExternalParameterSignature::from_selected(
            selected.member.declared_params.as_deref(),
            selected.member.inline,
            &selected.member.call_sig.inline_modifiers,
            ExternalReceiverParameter::None,
        )
        .map_err(|kind| self.failure(self.file.expr_span(expression), kind))?;
        let (mut target, substitutions) = self.external_call_target_with_identity(
            expression,
            ExternalCallTarget {
                declaration,
                singleton_dispatch: selected
                    .member
                    .singleton_dispatch
                    .as_deref()
                    .map(|singleton| singleton.classifier),
                receiver: Some(selected.receiver),
                declared_receiver: None,
                declaring_receiver: selected.declaring_receiver,
                parameters: selected.member.params.clone(),
                declared_parameters: signature.declared_parameters,
                inline_modifiers: signature.inline_modifiers,
                result: selected.ret,
                declared_result: selected.member.declared_ret,
                overridden_results: &selected.member.overridden_results,
                semantic_role: selected.member.semantic_role,
                intrinsic_const: targets::is_intrinsic_const(&selected.member.annotations),
                numeric_unary: crate::libraries::intrinsic_const_numeric::selected_member_unary(
                    &selected.member,
                ),
                overridden_declarations: &selected.member.overridden_declarations,
                suspend: selected.member.suspend(),
                inline: selected.member.inline,
                inline_plan: selected.member.inline_body_plan.as_deref(),
                inline_receiver_parameter: None,
                inline_signature: selected.member.generic_sig.as_ref(),
                reified_type_parameter_ordinals: &selected
                    .member
                    .call_sig
                    .reified_type_parameter_ordinals,
            },
        )?;
        let FirCallTarget::External {
            default_provider, ..
        } = &mut target
        else {
            unreachable!("external member builder must produce an external call")
        };
        *default_provider = selected.member.external_default_provider;
        Ok((target, substitutions))
    }

    pub(super) fn source_member_operator_call(
        &mut self,
        expression: ExprId,
        convention: &str,
        receiver: ExprId,
        operands: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let selected = self
            .info
            .resolved_operator_call(expression, convention)
            .cloned()
            .or_else(|| {
                (convention == "get")
                    .then(|| self.info.resolved_index_get_call(expression).cloned())
                    .flatten()
            });
        if let Some(ResolvedCall::Member(member)) = selected.as_ref() {
            match member.member.realization {
                crate::libraries::MemberRealization::Intrinsic(
                    crate::libraries::CompilerIntrinsic::PrimitiveCompare,
                ) => {
                    let receiver = self.explicit_receiver(receiver)?;
                    return self.primitive_compare_call(expression, receiver, operands, member);
                }
                // `"abc"[1]` and `"a" + b` select the same `String.get` and `String.plus` as the
                // explicit calls and keep their intrinsic identity rather than becoming ordinary
                // external calls.
                crate::libraries::MemberRealization::Intrinsic(
                    crate::libraries::CompilerIntrinsic::StringGet
                    | crate::libraries::CompilerIntrinsic::StringPlus,
                ) => {
                    let receiver = self.explicit_receiver(receiver)?;
                    return self.selected_member_call_with_semantics(
                        expression, operands, member, receiver,
                    );
                }
                _ => {}
            }
        }
        let dispatch_receiver = self.expression(receiver)?;
        if let Some(ResolvedCall::LocalFunction(selected)) = selected {
            let cause = self.expression_origin(expression)?;
            return self.local_operator_call_on_value(
                self.file.expr_span(expression),
                cause,
                crate::resolve::capture_field_order::CaptureReadSite::Expr(expression),
                &selected,
                dispatch_receiver,
                operands,
            );
        }
        let mut call = self.source_member_operator_call_on_value(
            expression,
            convention,
            dispatch_receiver,
            operands,
        )?;
        self.guard_operator_extension_receiver(receiver, &mut call)?;
        Ok(FirExprKind::Call(call))
    }

    /// The checked call of a member-extension operator convention: the implicit dispatch receiver
    /// the checker selected, the explicit value as the extension receiver, then the operands.
    pub(super) fn member_extension_operator_call_on_value(
        &mut self,
        expression: ExprId,
        selected: &ResolvedCall,
        explicit_receiver: FirExprId,
        operands: &[ExprId],
    ) -> Result<FirCall, BodyCheckFailure> {
        let ResolvedCall::MemberExtension {
            dispatch_receiver,
            context_args,
            ..
        } = selected
        else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        };
        let target = self.member_extension_call_target(expression, selected)?;
        let cause = self.expression_origin(expression)?;
        let dispatch_receiver = self
            .materialize_implicit_receiver(
                cause,
                self.file.expr_span(expression),
                dispatch_receiver,
            )?
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        let arguments = self.call_arguments_with_context(
            expression,
            operands,
            &target.parameters,
            context_args.iter().map(Option::as_ref),
            target.argument_vararg,
        )?;
        let parameter_types =
            self.published_parameter_types(self.file.expr_span(expression), &target.parameters)?;
        Ok(FirCall {
            target: target.target,
            dispatch_receiver: Some(dispatch_receiver),
            extension_receiver: Some(FirReceiver {
                value: explicit_receiver,
                conversion: None,
            }),
            parameter_types,
            arguments: self.member_extension_arguments(
                expression,
                arguments,
                target.extension_parameter,
            )?,
            substitutions: target.substitutions,
            delegated_forwarder: None,
            fake_override_siblings: Box::new([]),
        })
    }

    pub(super) fn source_member_operator_call_on_value(
        &mut self,
        expression: ExprId,
        convention: &str,
        explicit_receiver: FirExprId,
        operands: &[ExprId],
    ) -> Result<FirCall, BodyCheckFailure> {
        let selection = self
            .info
            .resolved_operator_selection(expression, convention);
        self.with_operator_selection(expression, selection, |checker| {
            checker.checked_operator_call_on_value(
                expression,
                convention,
                explicit_receiver,
                operands,
            )
        })
    }

    fn checked_operator_call_on_value(
        &mut self,
        expression: ExprId,
        convention: &str,
        explicit_receiver: FirExprId,
        operands: &[ExprId],
    ) -> Result<FirCall, BodyCheckFailure> {
        let info = self.info;
        if let Some(selected @ ResolvedCall::MemberExtension { .. }) = info
            .resolved_operator_call(expression, convention)
            .or_else(|| {
                (convention == "get")
                    .then(|| info.resolved_index_get_call(expression))
                    .flatten()
            })
        {
            return self.member_extension_operator_call_on_value(
                expression,
                selected,
                explicit_receiver,
                operands,
            );
        }
        let ExpressionMemberOperatorTarget {
            target,
            substitutions,
            extension,
            context_arguments,
            vararg_index,
            parameters,
            fake_override_siblings,
        } = self.expression_member_operator_target(expression, convention)?;
        let arguments = self.call_arguments_with_context(
            expression,
            operands,
            &parameters,
            context_arguments.iter().map(Option::as_ref),
            vararg_index,
        )?;
        let receiver = FirReceiver {
            value: explicit_receiver,
            conversion: None,
        };
        Ok(FirCall {
            target,
            dispatch_receiver: (!extension).then_some(receiver),
            extension_receiver: extension.then_some(receiver),
            parameter_types: self
                .published_parameter_types(self.file.expr_span(expression), &parameters)?,
            arguments,
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings,
        })
    }

    pub(super) fn source_member_statement_operator_call(
        &mut self,
        statement: StmtId,
        convention: &str,
        receiver: ExprId,
        operands: &[ExprId],
    ) -> Result<FirCall, BodyCheckFailure> {
        let member_extension_dispatch =
            match self.info.resolved_stmt_operator_call(statement, convention) {
                Some(ResolvedCall::MemberExtension {
                    dispatch_receiver, ..
                }) => Some(dispatch_receiver.clone()),
                _ => None,
            };
        let (selected, substitutions) = self.statement_operator_target(statement, convention)?;
        let parameter_types = selected.parameter_types();
        let cause = self.statement_origin(statement)?;
        let mut arguments = selected
            .context_arguments
            .iter()
            .enumerate()
            .map(|(parameter, argument)| {
                let receiver = self.materialize_context_argument(
                    receiver,
                    cause,
                    argument.as_ref().ok_or_else(|| {
                        self.failure(
                            self.file.stmt_spans.get(statement.0 as usize).copied(),
                            BodyCheckFailureKind::UnsupportedCallShape,
                        )
                    })?,
                )?;
                Ok(FirCallArgument::Expression {
                    parameter: parameter as u32,
                    value: receiver.value,
                    conversion: receiver.conversion,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        let commitment = self
            .info
            .resolved_stmt_operator_selection(statement, convention)
            .and_then(|selection| selection.arguments.as_deref());
        let slots = self
            .info
            .resolved_stmt_operator_arg_slots(statement, convention)
            .map(<[_]>::to_vec);
        let span = self.file.stmt_spans.get(statement.0 as usize).copied();
        let mut saw_vararg = false;
        for (source, operand) in operands.iter().copied().enumerate() {
            let committed = commitment.and_then(|arguments| {
                arguments
                    .argument_bindings
                    .iter()
                    .find(|binding| binding.argument == operand)
            });
            let parameter = committed
                .map(|binding| binding.parameter)
                .or_else(|| {
                    slots
                        .as_deref()
                        .and_then(|slots| slots.iter().position(|slot| *slot == Some(operand)))
                })
                .or_else(|| {
                    selected
                        .vararg
                        .map(ArgumentVararg::index)
                        .filter(|vararg| source >= *vararg)
                })
                .unwrap_or(source);
            let parameter_ty = selected
                .value_parameters
                .get(parameter)
                .copied()
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            let parameter_id = u32::try_from(parameter + selected.context_arguments.len())
                .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            let value = self.expression(operand)?;
            if selected.vararg.map(ArgumentVararg::index) != Some(parameter) {
                arguments.push(FirCallArgument::Expression {
                    parameter: parameter_id,
                    value,
                    conversion: self.selected_value_conversion(
                        operand,
                        value,
                        parameter_ty,
                        cause,
                    )?,
                });
                continue;
            }
            saw_vararg = true;
            let whole_array = committed.map_or_else(
                || {
                    self.info
                        .resolved_whole_array_vararg_args
                        .contains(&operand)
                },
                |binding| !binding.vararg_element,
            );
            if whole_array {
                arguments.push(FirCallArgument::Vararg {
                    parameter: parameter_id,
                    origin: cause,
                    elements: vec![FirVarargElement {
                        value,
                        spread: true,
                        conversion: self.selected_value_conversion(
                            operand,
                            value,
                            parameter_ty,
                            cause,
                        )?,
                    }]
                    .into_boxed_slice(),
                });
                continue;
            }
            let expected = if self.file.is_spread_arg(operand) {
                parameter_ty
            } else {
                let element = parameter_ty.get().array_read_elem().ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                })?;
                self.resolved_type(
                    span.ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    element,
                )?
            };
            arguments.push(FirCallArgument::Vararg {
                parameter: parameter_id,
                origin: cause,
                elements: vec![FirVarargElement {
                    value,
                    spread: self.file.is_spread_arg(operand),
                    conversion: self.selected_value_conversion(operand, value, expected, cause)?,
                }]
                .into_boxed_slice(),
            });
        }
        if let Some(parameter) = selected
            .vararg
            .map(ArgumentVararg::index)
            .filter(|_| !saw_vararg)
        {
            arguments.push(FirCallArgument::Vararg {
                parameter: u32::try_from(parameter + selected.context_arguments.len())
                    .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?,
                origin: self
                    .origins
                    .synthetic(cause, SyntheticOriginKind::VarargArray),
                elements: Box::new([]),
            });
        }
        if let Some(slots) = slots {
            for (parameter, slot) in slots.iter().enumerate() {
                if slot.is_none() && selected.vararg.map(ArgumentVararg::index) != Some(parameter) {
                    arguments.push(FirCallArgument::Default {
                        parameter: u32::try_from(parameter + selected.context_arguments.len())
                            .map_err(|_| {
                                self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                            })?,
                        origin: self
                            .origins
                            .synthetic(cause, SyntheticOriginKind::DefaultArgument),
                    });
                }
            }
        }
        let receiver_source = receiver;
        let receiver = FirReceiver {
            value: self.expression(receiver)?,
            conversion: None,
        };
        if let Some(dispatch) = member_extension_dispatch {
            let extension_parameter = match &selected.target {
                FirCallTarget::External {
                    extension_receiver_parameter,
                    ..
                } => *extension_receiver_parameter,
                FirCallTarget::Module(_)
                | FirCallTarget::Intrinsic { .. }
                | FirCallTarget::Classifier { .. }
                | FirCallTarget::Super { .. } => None,
            };
            if let Some(extension_parameter) = extension_parameter {
                for argument in &mut arguments {
                    let parameter = match argument {
                        FirCallArgument::Expression { parameter, .. }
                        | FirCallArgument::Default { parameter, .. }
                        | FirCallArgument::Vararg { parameter, .. } => parameter,
                    };
                    if *parameter >= extension_parameter {
                        *parameter = parameter.checked_add(1).ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?;
                    }
                }
            }
            let dispatch_receiver = self
                .materialize_implicit_receiver(cause, span, &dispatch)?
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            let mut call = FirCall {
                target: selected.target,
                dispatch_receiver: Some(dispatch_receiver),
                extension_receiver: Some(receiver),
                parameter_types,
                arguments: arguments.into_boxed_slice(),
                substitutions,
                delegated_forwarder: None,
                fake_override_siblings: Box::new([]),
            };
            self.guard_operator_extension_receiver(receiver_source, &mut call)?;
            return Ok(call);
        }
        let mut call = FirCall {
            target: selected.target,
            dispatch_receiver: (!selected.extension).then_some(receiver),
            extension_receiver: selected.extension.then_some(receiver),
            parameter_types,
            arguments: arguments.into_boxed_slice(),
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings: selected.fake_override_siblings,
        };
        self.guard_operator_extension_receiver(receiver_source, &mut call)?;
        Ok(call)
    }

    pub(super) fn source_member_statement_operator_on_value(
        &mut self,
        statement: StmtId,
        convention: &str,
        receiver: FirExprId,
    ) -> Result<FirCall, BodyCheckFailure> {
        let member_extension_dispatch =
            match self.info.resolved_stmt_operator_call(statement, convention) {
                Some(ResolvedCall::MemberExtension {
                    dispatch_receiver, ..
                }) => Some(dispatch_receiver.clone()),
                _ => None,
            };
        let (selected, substitutions) = self.statement_operator_target(statement, convention)?;
        let parameter_types = selected.parameter_types();
        let span = self.file.stmt_spans.get(statement.0 as usize).copied();
        if selected.vararg.is_some() {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        }
        let cause = self.statement_origin(statement)?;
        let mut arguments = selected
            .context_arguments
            .iter()
            .enumerate()
            .map(|(parameter, argument)| {
                let argument = argument.as_ref().ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                })?;
                let receiver = self.materialize_context_argument_at(span, cause, argument)?;
                Ok(FirCallArgument::Expression {
                    parameter: u32::try_from(parameter).map_err(|_| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?,
                    value: receiver.value,
                    conversion: receiver.conversion,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        if !selected.value_parameters.is_empty() {
            let slots = self
                .info
                .resolved_stmt_operator_arg_slots(statement, convention)
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            if slots.len() != selected.value_parameters.len() || slots.iter().any(Option::is_some) {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            }
            arguments.extend(
                slots
                    .iter()
                    .enumerate()
                    .map(|(parameter, _)| {
                        Ok(FirCallArgument::Default {
                            parameter: u32::try_from(parameter + selected.context_arguments.len())
                                .map_err(|_| {
                                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                                })?,
                            origin: self
                                .origins
                                .synthetic(cause, SyntheticOriginKind::DefaultArgument),
                        })
                    })
                    .collect::<Result<Vec<_>, BodyCheckFailure>>()?,
            );
        }
        let receiver = FirReceiver {
            value: receiver,
            conversion: None,
        };
        if let Some(dispatch) = member_extension_dispatch {
            let extension_parameter = match &selected.target {
                FirCallTarget::External {
                    extension_receiver_parameter,
                    ..
                } => *extension_receiver_parameter,
                FirCallTarget::Module(_)
                | FirCallTarget::Intrinsic { .. }
                | FirCallTarget::Classifier { .. }
                | FirCallTarget::Super { .. } => None,
            };
            if let Some(extension_parameter) = extension_parameter {
                for argument in &mut arguments {
                    let parameter = match argument {
                        FirCallArgument::Expression { parameter, .. }
                        | FirCallArgument::Default { parameter, .. }
                        | FirCallArgument::Vararg { parameter, .. } => parameter,
                    };
                    if *parameter >= extension_parameter {
                        *parameter = parameter.checked_add(1).ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?;
                    }
                }
            }
            let dispatch_receiver = self
                .materialize_implicit_receiver(cause, span, &dispatch)?
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            return Ok(FirCall {
                target: selected.target,
                dispatch_receiver: Some(dispatch_receiver),
                extension_receiver: Some(receiver),
                parameter_types,
                arguments: arguments.into_boxed_slice(),
                substitutions,
                delegated_forwarder: None,
                fake_override_siblings: Box::new([]),
            });
        }
        Ok(FirCall {
            target: selected.target,
            dispatch_receiver: (!selected.extension).then_some(receiver),
            extension_receiver: selected.extension.then_some(receiver),
            parameter_types,
            arguments: arguments.into_boxed_slice(),
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings: selected.fake_override_siblings,
        })
    }

    /// Build checked FIR for a selected zero-argument convention in expression position. Local
    /// extensions use the body's stable local-callable identity; all non-local targets keep the
    /// ordinary checked-call representation.
    pub(super) fn zero_arg_expression_operator_call(
        &mut self,
        expression: ExprId,
        convention: &str,
        receiver: ExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        if let Some(ResolvedCall::LocalFunction(selected)) = self
            .info
            .resolved_operator_call(expression, convention)
            .cloned()
        {
            let value = self.expression(receiver)?;
            let cause = self.expression_origin(expression)?;
            return self.local_operator_call_on_value(
                self.file.expr_span(expression),
                cause,
                crate::resolve::capture_field_order::CaptureReadSite::Expr(expression),
                &selected,
                value,
                &[],
            );
        }
        self.source_member_operator_call(expression, convention, receiver, &[])
    }

    /// Statement-position counterpart of [`Self::zero_arg_expression_operator_call`]. The caller
    /// has already synthesized the storage read that becomes the extension receiver.
    pub(super) fn zero_arg_statement_operator_call_on_value(
        &mut self,
        statement: StmtId,
        convention: &str,
        receiver: FirExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        if let Some(ResolvedCall::LocalFunction(selected)) = self
            .info
            .resolved_stmt_operator_call(statement, convention)
            .cloned()
        {
            let cause = self.statement_origin(statement)?;
            return self.local_operator_call_on_value(
                self.file.stmt_spans.get(statement.0 as usize).copied(),
                cause,
                crate::resolve::capture_field_order::CaptureReadSite::Stmt(statement),
                &selected,
                receiver,
                &[],
            );
        }
        self.source_member_statement_operator_on_value(statement, convention, receiver)
            .map(FirExprKind::Call)
    }
}
