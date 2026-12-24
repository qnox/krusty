//! Checked FIR for local destructuring declarations.

use super::*;
use crate::resolve::ResolvedCall;

impl BodyFirChecker<'_> {
    pub(super) fn destructure_statement(
        &mut self,
        statement: StmtId,
        entries: &[crate::ast::DestructureEntry],
        initializer_source: ExprId,
        origin: OriginId,
    ) -> Result<FirStatementId, BodyCheckFailure> {
        let initializer = self.expression(initializer_source)?;
        let is_lambda_param = self
            .file
            .destructuring
            .lambda_parameters
            .contains(&statement);
        let mut checked = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            if entry.ignored
                && self
                    .info
                    .resolved_destructure_component(statement, index)
                    .is_none()
            {
                checked.push(FirDestructureEntry::Ignored {
                    origin,
                    component: None,
                });
                continue;
            }
            let name = &entry.name;
            let entry_origin = self.origins.source(self.source, entry.entry_span);
            let property_origin = self.origins.source(self.source, entry.property_span);

            let target = self
                .info
                .resolved_destructure_component(statement, index)
                .cloned()
                .ok_or_else(|| {
                    self.failure(
                        self.file.stmt_spans.get(statement.0 as usize).copied(),
                        BodyCheckFailureKind::UnsupportedStatement(StatementForm::Destructure),
                    )
                })?;
            let component_ty = self.resolved_type(
                self.file
                    .stmt_spans
                    .get(statement.0 as usize)
                    .copied()
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                target.ret(),
            )?;
            // A selected `const val` is its constant: the destructured value is evaluated once by
            // the declaration, so the entry needs no receiver of its own.
            let component_kind =
                if let Some(constant) = self.info.resolved_destructure_constant(statement, index) {
                    FirExprKind::Constant(crate::fir::library_constant_value(constant))
                } else {
                    self.destructure_component_call(
                        statement,
                        initializer_source,
                        initializer,
                        *target,
                        entry_origin,
                    )?
                };
            // A folded `const val` is still the read of the entry's named property: kotlinc marks
            // its source line as it does the read's.
            let is_property_read = matches!(
                component_kind,
                FirExprKind::PropertyRead { .. } | FirExprKind::Constant(_)
            );
            // Positional destructuring on a lambda parameter has no source line on `componentN()`
            // or its local declaration; name-based entries and non-lambda destructurings mark each
            // entry on its own line.
            let marks_entry = is_property_read || !is_lambda_param;
            let component_origin = if is_property_read {
                property_origin
            } else if marks_entry {
                entry_origin
            } else {
                origin
            };
            let binding_origin = if marks_entry { entry_origin } else { origin };
            let component = self.body.add_expr(FirExpr {
                origin: component_origin,
                ty: component_ty,
                kind: component_kind,
            });
            if entry.ignored {
                checked.push(FirDestructureEntry::Ignored {
                    origin: binding_origin,
                    component: Some(component),
                });
                continue;
            }
            let declared_ty = self
                .file
                .destructuring
                .entry_types
                .get(&statement.0)
                .and_then(|types| types.get(index))
                .and_then(Option::as_ref)
                .map(|annotation| {
                    let ty = self.info.resolved_type(annotation).ok_or_else(|| {
                        self.failure(
                            Some(annotation.span),
                            BodyCheckFailureKind::UnresolvedTypeSyntax,
                        )
                    })?;
                    self.resolved_type(annotation.span, ty)
                })
                .transpose()?
                .unwrap_or(component_ty);
            let by_property = self
                .file
                .destructuring
                .source_properties
                .get(&statement.0)
                .and_then(|properties| properties.get(index))
                .is_some_and(Option::is_some);
            // kotlinc `FirVariable.irTypeForPotentiallyComponentCall`: an immutable positional
            // destructuring binding initialized from a `componentN` call uses that call's return
            // type as its IR storage type, while retaining the declared type for frontend checks.
            let positional_val = !entry.mutable && !by_property && !is_property_read;
            let binding_ty = if positional_val {
                component_ty
            } else {
                declared_ty
            };
            let conversion =
                self.selected_stored_type_conversion(component, component_ty, binding_ty, origin);
            let target = self.bind_variable_with_declared_type(
                name,
                binding_ty,
                declared_ty,
                entry.mutable,
                false,
            );
            checked.push(FirDestructureEntry::Binding {
                origin: binding_origin,
                target,
                ty: binding_ty,
                mutable: entry.mutable,
                component,
                conversion,
            });
        }

        Ok(self.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Destructure {
                initializer,
                entries: checked.into_boxed_slice(),
            },
        }))
    }

    fn destructure_component_call(
        &mut self,
        statement: StmtId,
        receiver_source: ExprId,
        receiver: FirExprId,
        selected: crate::resolve::ResolvedOperatorCall,
        origin: OriginId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.stmt_spans.get(statement.0 as usize).copied();
        let resolved = |ty| {
            ResolvedTy::new(ty).map_err(|error| BodyCheckFailure {
                span,
                kind: BodyCheckFailureKind::UnpublishableType(error),
            })
        };
        crate::trace_compiler!(
            "fir",
            "checked destructure component statement={statement:?} selected={selected:?}",
        );
        let (target, dispatch_receiver, extension_receiver) = match (*selected.call).clone() {
            ResolvedCall::Member(member) => {
                let target = if let Some(declaration) = member.member.stable_declaration {
                    if let Some(property) = self.index.property_for_declaration(declaration) {
                        return Ok(FirExprKind::PropertyRead {
                            target: FirPropertyTarget::of_module(property),
                            dispatch_receiver: Some(self.destructure_receiver(
                                receiver_source,
                                receiver,
                                member.receiver,
                                origin,
                            )?),
                            extension_receiver: None,
                            context_arguments: Box::new([]),
                            substitutions: Box::new([]),
                            delegated_forwarder: None,
                        });
                    }
                    self.index
                        .callable_for_declaration(declaration)
                        .map(|callable| FirCallTarget::Module(callable.id))
                        .ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?
                } else {
                    if let Some(external) = Self::external_member_getter(&member) {
                        return Ok(FirExprKind::PropertyRead {
                            target: self.property_target_at(
                                span,
                                None,
                                Some(external),
                                false,
                                &[],
                            )?,
                            dispatch_receiver: Some(self.destructure_receiver(
                                receiver_source,
                                receiver,
                                member.receiver,
                                origin,
                            )?),
                            extension_receiver: None,
                            context_arguments: Box::new([]),
                            substitutions: Box::new([]),
                            delegated_forwarder: None,
                        });
                    }
                    let declaration = member.member.external_identity.ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?;
                    let (declared_parameters, inline_modifiers) =
                        super::calls::ExternalParameterSignature::from_selected(
                            member.member.declared_params.as_deref(),
                            member.member.inline,
                            &member.member.call_sig.inline_modifiers,
                            super::calls::ExternalReceiverParameter::None,
                        )
                        .map_err(|kind| self.failure(span, kind))?
                        .resolve(resolved)?;
                    FirCallTarget::External {
                        declaration,
                        singleton_dispatch: member
                            .member
                            .singleton_dispatch
                            .as_deref()
                            .map(|singleton| singleton.classifier),
                        default_provider: member.member.external_default_provider,
                        receiver: Some(resolved(member.receiver)?),
                        declared_receiver: None,
                        declaring_receiver: member.declaring_receiver.map(resolved).transpose()?,
                        parameters: member
                            .member
                            .params
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        declared_parameters,
                        inline_modifiers,
                        result: resolved(member.ret)?,
                        declared_result: member.member.declared_ret.map(resolved).transpose()?,
                        overridden_results: member
                            .member
                            .overridden_results
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        semantic_role: member.member.semantic_role,
                        intrinsic_const: super::calls::is_intrinsic_const(
                            &member.member.annotations,
                        ),
                        numeric_unary:
                            crate::libraries::intrinsic_const_numeric::selected_member_unary(
                                &member.member,
                            ),
                        overridden_declarations: member.member.overridden_declarations.clone(),
                        suspend: member.member.suspend(),
                        inline: member.member.inline,
                        inline_plan: super::inline_body_plan::publish(
                            member.member.inline_body_plan.as_deref(),
                            None,
                            member.member.generic_sig.as_ref(),
                        )
                        .map_err(|_| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?,
                        extension_receiver_parameter: None,
                    }
                };
                (
                    target,
                    Some(self.destructure_receiver(
                        receiver_source,
                        receiver,
                        member.receiver,
                        origin,
                    )?),
                    None,
                )
            }
            ResolvedCall::Extension(extension)
                if extension.context_args.is_empty() && extension.vararg_index.is_none() =>
            {
                let target = if let Some(declaration) = extension.stable_declaration {
                    self.index
                        .callable_for_declaration(declaration)
                        .map(|callable| FirCallTarget::Module(callable.id))
                        .ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?
                } else {
                    let callable = &extension.callable;
                    let (declared_parameters, inline_modifiers) =
                        super::calls::ExternalParameterSignature::from_selected(
                            callable.declared_params.as_deref(),
                            callable.inline,
                            &callable.inline_modifiers,
                            super::calls::ExternalReceiverParameter::RemoveFromDeclared { slot: 0 },
                        )
                        .map_err(|kind| self.failure(span, kind))?
                        .resolve(resolved)?;
                    FirCallTarget::External {
                        declaration: callable.external_identity.ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?,
                        singleton_dispatch: callable
                            .singleton_dispatch
                            .as_deref()
                            .map(|singleton| singleton.classifier),
                        default_provider: callable.external_default_provider,
                        receiver: Some(resolved(extension.receiver)?),
                        declared_receiver: callable.source_receiver.map(resolved).transpose()?,
                        declaring_receiver: None,
                        parameters: extension
                            .params
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        declared_parameters,
                        inline_modifiers,
                        result: resolved(callable.ret)?,
                        declared_result: callable.declared_ret.map(resolved).transpose()?,
                        overridden_results: callable
                            .overridden_results
                            .iter()
                            .copied()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        semantic_role: callable.semantic_role,
                        intrinsic_const: super::calls::is_intrinsic_const(&callable.annotations),
                        numeric_unary:
                            crate::libraries::intrinsic_const_numeric::selected_callable_unary(
                                callable,
                            ),
                        overridden_declarations: callable.overridden_declarations.clone(),
                        suspend: callable.suspend,
                        inline: callable.inline,
                        inline_plan: super::inline_body_plan::publish(
                            callable.inline_body_plan.as_deref(),
                            Some(0),
                            callable.generic_sig.as_deref(),
                        )
                        .map_err(|_| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?,
                        extension_receiver_parameter: None,
                    }
                };
                (
                    target,
                    None,
                    Some(self.destructure_receiver(
                        receiver_source,
                        receiver,
                        extension.receiver,
                        origin,
                    )?),
                )
            }
            ResolvedCall::MemberExtension {
                stable_declaration,
                external_identity,
                external_default_provider,
                dispatch_receiver,
                extension_receiver: declared_extension_receiver,
                params,
                declared_params,
                inline_modifiers,
                context_args,
                ret,
                inline,
                inline_body_plan,
                suspend,
                declared_ret,
                overridden_results,
                vararg_index,
                generic_sig,
                ..
            } if context_args.is_empty() && vararg_index.is_none() => {
                let dispatch_ty = dispatch_receiver.ty;
                let singleton_dispatch = dispatch_receiver
                    .singleton
                    .as_ref()
                    .map(|singleton| singleton.classifier);
                let dispatch_receiver = self
                    .materialize_implicit_receiver(origin, span, &dispatch_receiver)?
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?;
                let target = if let Some(declaration) = stable_declaration {
                    self.index
                        .callable_for_declaration(declaration)
                        .map(|callable| FirCallTarget::Module(callable.id))
                        .ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                        })?
                } else {
                    let declaration = external_identity.ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?;
                    let mut parameters = params.clone();
                    parameters.insert(0, declared_extension_receiver);
                    let (declared_parameters, target_inline_modifiers) =
                        super::calls::ExternalParameterSignature::from_selected(
                            Some(&declared_params),
                            inline,
                            &inline_modifiers,
                            super::calls::ExternalReceiverParameter::InsertIntoBoth {
                                slot: 0,
                                generic_sig: generic_sig.as_deref(),
                                selected_receiver: declared_extension_receiver,
                            },
                        )
                        .map_err(|kind| self.failure(span, kind))?
                        .resolve(resolved)?;
                    FirCallTarget::External {
                        declaration,
                        singleton_dispatch,
                        default_provider: external_default_provider,
                        receiver: Some(resolved(dispatch_ty)?),
                        declared_receiver: None,
                        declaring_receiver: None,
                        parameters: parameters
                            .into_iter()
                            .map(resolved)
                            .collect::<Result<Vec<_>, _>>()?
                            .into_boxed_slice(),
                        declared_parameters,
                        inline_modifiers: target_inline_modifiers,
                        result: resolved(ret)?,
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
                        suspend,
                        inline,
                        inline_plan: super::inline_body_plan::publish(
                            inline_body_plan.as_deref(),
                            None,
                            None,
                        )
                        .map_err(|_| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?,
                        extension_receiver_parameter: Some(0),
                    }
                };
                (
                    target,
                    Some(dispatch_receiver),
                    Some(self.destructure_receiver(
                        receiver_source,
                        receiver,
                        declared_extension_receiver,
                        origin,
                    )?),
                )
            }
            ResolvedCall::LocalFunction(local)
                if local.context_args.is_empty()
                    && local.sig.vararg_index.is_none()
                    && local
                        .sig
                        .params
                        .get(local.sig.context_count.min(local.sig.params.len())..)
                        .is_some_and(<[Ty]>::is_empty) =>
            {
                let target = self
                    .local_callable_ref(
                        local.stmt_id,
                        origin,
                        crate::resolve::capture_field_order::CaptureReadSite::Stmt(statement),
                    )?
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?;
                let expected_receiver = local.sig.source_receiver.ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                })?;
                return Ok(FirExprKind::LocalCall {
                    target,
                    extension_receiver: Some(self.destructure_receiver(
                        receiver_source,
                        receiver,
                        expected_receiver,
                        origin,
                    )?),
                    arguments: Box::new([]),
                    parameter_types: self.published_parameter_types(span, &local.sig.params)?,
                    type_arguments: self.published_parameter_types(span, &local.type_arguments)?,
                });
            }
            ResolvedCall::TopLevel(_)
            | ResolvedCall::Companion(_)
            | ResolvedCall::LocalFunction(_)
            | ResolvedCall::Extension(_)
            | ResolvedCall::MemberExtension { .. } => {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            }
        };
        let substitutions = self.operator_substitutions(span, &target, &selected)?;
        Ok(FirExprKind::Call(FirCall {
            target,
            dispatch_receiver,
            extension_receiver,
            parameter_types: Box::new([]),
            arguments: Box::new([]),
            substitutions,
            delegated_forwarder: None,
        }))
    }

    /// Publish the exact receiver view selected by semantic destructuring resolution. A flow
    /// intersection has no synthetic runtime classifier: each component call projects the shared
    /// initializer onto the constituent that owns that operator, and FIR must retain that cast so
    /// lowering never has to rediscover the intersection or member owner.
    fn destructure_receiver(
        &self,
        source: ExprId,
        value: FirExprId,
        target: Ty,
        origin: OriginId,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let actual = self.expression_type(source)?;
        let target = ResolvedTy::new(target).map_err(|error| {
            self.failure(
                self.file.expr_span(source),
                BodyCheckFailureKind::UnpublishableType(error),
            )
        })?;
        let conversion = self
            .selected_type_conversion(actual, target, origin)
            .or_else(|| {
                (actual != target).then_some(FirConversion {
                    origin,
                    kind: super::arguments::checked_smart_cast(actual, target),
                })
            });
        Ok(FirReceiver { value, conversion })
    }
}
