//! Translation of companion-associated and classifier-generated calls into checked FIR.

use super::super::*;
use super::targets::ExternalCallTarget;

impl BodyFirChecker<'_> {
    pub(super) fn classifier_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        member: &crate::libraries::LibraryMember,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let classifier = member
            .owner
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
        let operation = match member.implicit_classifier_callable {
            Some(crate::libraries::ImplicitClassifierCallable::EnumValues) => {
                crate::fir::FirClassifierCallable::EnumValues
            }
            Some(crate::libraries::ImplicitClassifierCallable::EnumValueOf) => {
                crate::fir::FirClassifierCallable::EnumValueOf
            }
            None => {
                return Err(self.failure(span, BodyCheckFailureKind::MissingStableCallTarget));
            }
        };
        let parameter_types = member.params.clone();
        let parameters = parameter_types
            .iter()
            .copied()
            .map(ResolvedTy::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let result = ResolvedTy::new(member.ret)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        Ok(FirExprKind::Call(FirCall {
            target: FirCallTarget::Classifier {
                classifier,
                operation,
                parameters: parameters.clone().into_boxed_slice(),
                result,
            },
            dispatch_receiver: None,
            extension_receiver: None,
            parameter_types: parameters.clone().into_boxed_slice(),
            arguments: self.call_arguments_with_context(
                expression,
                arguments,
                &parameter_types,
                std::iter::empty(),
                self.declared_argument_vararg(
                    self.file.expr_span(expression),
                    member.call_sig.vararg_index,
                    0,
                )?,
            )?,
            substitutions: Box::new([]),
            delegated_forwarder: None,
            fake_override_siblings: Box::new([]),
        }))
    }

    pub(super) fn selected_companion_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        member: &crate::libraries::LibraryMember,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        if member.implicit_classifier_callable.is_some() {
            return self.classifier_call(expression, arguments, member);
        }
        let span = self.file.expr_span(expression);
        let dispatch_receiver = member
            .singleton_dispatch
            .as_deref()
            .map(|singleton| self.singleton_call_receiver(expression, singleton))
            .transpose()?;
        let stable_declaration = member.stable_declaration.or_else(|| {
            super::super::redeclared_members::redeclared_library_member(
                self.index,
                self.source.raw(),
                member,
                0,
            )
            .map(|(declaration, _)| declaration)
        });
        let parameters =
            self.selected_call_parameters(expression, stable_declaration, &member.params)?;
        let (target, substitutions) = if let Some(declaration) = stable_declaration {
            let callable = self
                .index
                .callable_for_declaration(declaration)
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
            (
                FirCallTarget::Module(callable.id),
                self.call_substitutions(expression, declaration)?,
            )
        } else {
            let signature = super::ExternalParameterSignature::from_selected(
                member.declared_params.as_deref(),
                member.inline,
                &member.call_sig.inline_modifiers,
                super::ExternalReceiverParameter::None,
            )
            .map_err(|kind| self.failure(span, kind))?;
            self.external_call_target_with_identity(
                expression,
                ExternalCallTarget {
                    declaration: member.external_identity.ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?,
                    singleton_dispatch: member
                        .singleton_dispatch
                        .as_deref()
                        .map(|singleton| singleton.classifier),
                    receiver: member
                        .singleton_dispatch
                        .as_deref()
                        .map(|singleton| singleton.ty()),
                    declared_receiver: None,
                    declaring_receiver: None,
                    parameters: parameters.clone(),
                    declared_parameters: signature.declared_parameters,
                    inline_modifiers: signature.inline_modifiers,
                    result: member.ret,
                    declared_result: member.declared_ret,
                    overridden_results: &member.overridden_results,
                    semantic_role: member.semantic_role,
                    intrinsic_const: super::targets::is_intrinsic_const(&member.annotations),
                    numeric_unary: crate::libraries::intrinsic_const_numeric::selected_member_unary(
                        member,
                    ),
                    overridden_declarations: &member.overridden_declarations,
                    suspend: member.suspend(),
                    inline: member.inline,
                    inline_plan: member.inline_body_plan.as_deref(),
                    inline_receiver_parameter: None,
                    inline_signature: member.generic_sig.as_ref(),
                    reified_type_parameter_ordinals: &member
                        .call_sig
                        .reified_type_parameter_ordinals,
                },
            )?
        };
        Ok(FirExprKind::Call(FirCall {
            target,
            dispatch_receiver,
            extension_receiver: None,
            parameter_types: self.published_parameter_types(span, &parameters)?,
            arguments: self.call_arguments_with_context(
                expression,
                arguments,
                &parameters,
                std::iter::empty(),
                self.declared_argument_vararg(
                    self.file.expr_span(expression),
                    member.call_sig.vararg_index,
                    0,
                )?,
            )?,
            substitutions,
            delegated_forwarder: None,
            fake_override_siblings: Box::new([]),
        }))
    }
}
