//! Checked handoff for frontend-plugin expression plans.

use super::*;

impl BodyFirChecker<'_> {
    pub(super) fn plugin_expression(
        &mut self,
        expression: ExprId,
        plan: crate::plugins::PluginExpressionPlan,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let cause = self.expression_origin(expression)?;
        let span = self
            .file
            .expr_span(expression)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let plan = match plan {
            crate::plugins::PluginExpressionPlan::Operation(plan) => plan,
            crate::plugins::PluginExpressionPlan::Synthesized(operand) => {
                self.record_expression_suspension(expression);
                return self.synthesized_plugin_operand(span, cause, operand);
            }
        };
        let types = plan
            .types
            .into_iter()
            .map(|ty| self.resolved_type(span, ty))
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        let mut operands = Vec::new();
        if plan.implicit_receiver {
            let receiver = self.implicit_receiver(expression)?.ok_or_else(|| {
                self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
            })?;
            operands.push(FirPluginOperand {
                value: receiver.value,
                conversion: receiver.conversion,
            });
        }
        operands.extend(
            plan.operands
                .into_iter()
                .map(|(source, expected)| {
                    let span = self.file.expr_span(source).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?;
                    let expected = self.resolved_type(span, expected)?;
                    let value = self.expression(source)?;
                    Ok(FirPluginOperand {
                        value,
                        conversion: self
                            .selected_value_conversion(source, value, expected, cause)?,
                    })
                })
                .collect::<Result<Vec<_>, BodyCheckFailure>>()?,
        );
        for synthesized in plan.synthesized {
            let value = self.synthesized_plugin_operand(span, cause, synthesized)?;
            operands.push(FirPluginOperand {
                value,
                conversion: None,
            });
        }
        self.add_expression(
            expression,
            FirExprKind::PluginExpression {
                plugin: plan.plugin,
                operation: plan.operation,
                data: plan.data.into_boxed_slice(),
                types: types.into_boxed_slice(),
                operands: operands.into_boxed_slice(),
            },
        )
    }

    /// Check the operands a plugin plans for the markers in the compiled body `call` inlines. The
    /// call stays the ordinary selected call; the operands travel beside it.
    pub(super) fn record_reified_plugin_markers(
        &mut self,
        source: ExprId,
        call: FirExprId,
    ) -> Result<(), BodyCheckFailure> {
        let info = self.info;
        let Some(markers) = info.reified_plugin_markers.get(&source) else {
            return Ok(());
        };
        if !matches!(
            self.body.expr(call).map(|expression| &expression.kind),
            Some(FirExprKind::Call(_))
        ) {
            return Ok(());
        }
        let cause = self.expression_origin(source)?;
        let span = self
            .file
            .expr_span(source)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let mut checked = Vec::with_capacity(markers.len());
        for marker in markers {
            checked.push(crate::fir::FirReifiedPluginMarker {
                type_parameter: marker.type_parameter,
                argument: marker.argument,
                stubs: marker.stubs,
                operand: self.synthesized_plugin_operand(span, cause, marker.operand.clone())?,
            });
        }
        self.body
            .record_reified_plugin_markers(call, checked.into_boxed_slice());
        Ok(())
    }

    fn plugin_operand_origin(&mut self, cause: OriginId) -> OriginId {
        let origin = self
            .origins
            .synthetic(cause, SyntheticOriginKind::PluginOperand);
        self.body.record_plugin_operand_origin(origin);
        origin
    }

    /// Materialize one operand a plugin plan composed from frontend-selected declarations. A
    /// selected call keeps its stable module or dependency identity, so lowering realizes exactly
    /// that declaration on its singleton receiver; nothing downstream selects a member again.
    fn synthesized_plugin_operand(
        &mut self,
        span: crate::diag::Span,
        cause: OriginId,
        operand: crate::plugins::PluginSynthesizedOperand,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let origin = self.plugin_operand_origin(cause);
        match operand {
            crate::plugins::PluginSynthesizedOperand::SingletonCall { call, arguments } => {
                if call.argument_parameters.len() != arguments.len()
                    || call.selected.member.params.len() != arguments.len()
                {
                    return Err(
                        self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                    );
                }
                let receiver_ty = self.resolved_type(span, call.selected.receiver)?;
                let receiver_origin = self.plugin_operand_origin(cause);
                let receiver_value = self.body.add_expr(FirExpr {
                    origin: receiver_origin,
                    ty: receiver_ty,
                    kind: FirExprKind::SingletonValue {
                        classifier: call.receiver,
                    },
                });
                let parameters = call
                    .selected
                    .member
                    .params
                    .iter()
                    .map(|&parameter| self.resolved_type(span, parameter))
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let result = self.resolved_type(span, call.selected.ret)?;
                let arguments = arguments
                    .into_iter()
                    .zip(call.argument_parameters.iter().copied())
                    .map(|(argument, parameter)| {
                        Ok(FirCallArgument::Expression {
                            parameter,
                            value: self.synthesized_plugin_operand(span, cause, argument)?,
                            conversion: None,
                        })
                    })
                    .collect::<Result<Vec<_>, BodyCheckFailure>>()?
                    .into_boxed_slice();
                let (target, substitutions) = self.synthesized_member_call_target(span, &call)?;
                Ok(self.body.add_expr(FirExpr {
                    origin,
                    ty: result,
                    kind: FirExprKind::Call(FirCall {
                        target,
                        dispatch_receiver: Some(FirReceiver {
                            value: receiver_value,
                            conversion: None,
                        }),
                        extension_receiver: None,
                        parameter_types: parameters,
                        arguments,
                        substitutions,
                        delegated_forwarder: None,
                    }),
                }))
            }
            crate::plugins::PluginSynthesizedOperand::Operation {
                plugin,
                operation,
                data,
                types,
                result,
                operands,
            } => {
                let types = types
                    .into_iter()
                    .map(|ty| self.resolved_type(span, ty))
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let result = self.resolved_type(span, result)?;
                let operands = operands
                    .into_iter()
                    .map(|operand| {
                        Ok(FirPluginOperand {
                            value: self.synthesized_plugin_operand(span, cause, operand)?,
                            conversion: None,
                        })
                    })
                    .collect::<Result<Vec<_>, BodyCheckFailure>>()?
                    .into_boxed_slice();
                Ok(self.body.add_expr(FirExpr {
                    origin,
                    ty: result,
                    kind: FirExprKind::PluginExpression {
                        plugin,
                        operation,
                        data: data.into_boxed_slice(),
                        types,
                        operands,
                    },
                }))
            }
        }
    }

    fn synthesized_member_call_target(
        &self,
        span: crate::diag::Span,
        call: &crate::plugins::FrontendResolvedSingletonCall,
    ) -> Result<(FirCallTarget, Box<[FirTypeSubstitution]>), BodyCheckFailure> {
        let selected = &call.selected;
        let resolved = |ty| {
            ResolvedTy::new(ty).map_err(|error| {
                self.failure(Some(span), BodyCheckFailureKind::UnpublishableType(error))
            })
        };
        let declaration = selected.member.stable_declaration;
        let target = if let Some(declaration) = declaration {
            let callable = self
                .index
                .callable_for_declaration(declaration)
                .ok_or_else(|| {
                    self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                })?;
            FirCallTarget::Module(callable.id)
        } else {
            let external = selected.member.external_identity.ok_or_else(|| {
                self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
            })?;
            let (declared_parameters, inline_modifiers) =
                super::calls::ExternalParameterSignature::from_selected(
                    selected.member.declared_params.as_deref(),
                    selected.member.inline,
                    &selected.member.call_sig.inline_modifiers,
                    super::calls::ExternalReceiverParameter::None,
                )
                .map_err(|kind| self.failure(Some(span), kind))?
                .resolve(resolved)?;
            FirCallTarget::External {
                declaration: external,
                singleton_dispatch: selected
                    .member
                    .singleton_dispatch
                    .as_deref()
                    .map(|singleton| singleton.classifier),
                default_provider: selected.member.external_default_provider,
                receiver: Some(resolved(selected.receiver)?),
                declared_receiver: None,
                declaring_receiver: None,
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
                intrinsic_const: super::calls::is_intrinsic_const(&selected.member.annotations),
                numeric_unary: crate::libraries::intrinsic_const_numeric::selected_member_unary(
                    &selected.member,
                ),
                overridden_declarations: selected.member.overridden_declarations.clone(),
                suspend: selected.suspend,
                inline: selected.member.inline,
                inline_plan: super::inline_body_plan::publish(
                    selected.member.inline_body_plan.as_deref(),
                    None,
                    selected.member.generic_sig.as_ref(),
                )
                .map_err(|_| {
                    self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                })?,
                extension_receiver_parameter: None,
            }
        };
        let substitutions = call
            .type_arguments
            .iter()
            .enumerate()
            .map(|(ordinal, argument)| {
                let ordinal = u32::try_from(ordinal).map_err(|_| {
                    self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                })?;
                let value = argument.ok_or_else(|| {
                    self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                })?;
                let additional_bounds = call
                    .type_argument_bounds
                    .get(ordinal as usize)
                    .into_iter()
                    .flatten()
                    .copied()
                    .map(resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice();
                let (parameter, reified) = match declaration {
                    Some(declaration) => {
                        let parameter = self
                            .index
                            .type_parameter(declaration, ordinal)
                            .ok_or_else(|| {
                                self.failure(
                                    Some(span),
                                    BodyCheckFailureKind::MissingStableCallTarget,
                                )
                            })?;
                        let header =
                            self.index.type_parameter_header(parameter).ok_or_else(|| {
                                self.failure(
                                    Some(span),
                                    BodyCheckFailureKind::MissingStableCallTarget,
                                )
                            })?;
                        (parameter.into(), header.flags.is_reified())
                    }
                    None => {
                        let external = selected.member.external_identity.ok_or_else(|| {
                            self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                        })?;
                        (
                            FirTypeParameterRef::External {
                                callable: external,
                                ordinal,
                            },
                            selected
                                .member
                                .call_sig
                                .reified_type_parameter_ordinals
                                .contains(&ordinal),
                        )
                    }
                };
                let value = resolved(value)?;
                Ok(FirTypeSubstitution {
                    parameter,
                    reified,
                    value,
                    reified_runtime: self.reified_substitution_runtime(reified, value, None),
                    additional_bounds,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?
            .into_boxed_slice();
        Ok((target, substitutions))
    }
}
