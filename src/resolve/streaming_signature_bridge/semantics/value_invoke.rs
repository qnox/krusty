//! Selection of the `invoke` convention on a callee value. No applicable `invoke` is a typed
//! outcome, not a failure, so a bare call's tower can move on to its later levels.

use super::*;

impl ProductionSignatureSemantics<'_> {
    pub(in crate::resolve::streaming_signature_bridge) fn invoke_argument_expectations_for_refresh(
        &self,
        scope: crate::fir::SignatureScope,
        callee: crate::fir::ResolvedTy,
        arguments: &[crate::fir::SigCallArgumentProbe<'_>],
        refresh_typed_postponed: bool,
    ) -> Result<Box<[Option<crate::fir::CallArgumentExpectation>]>, crate::fir::DiagnosticId> {
        if !refresh_typed_postponed
            && arguments
                .iter()
                .all(|argument| matches!(argument, crate::fir::SigCallArgumentProbe::Typed(_)))
        {
            return Ok(vec![None; arguments.len()].into_boxed_slice());
        }
        let callable = crate::symbol_resolver::classifier_callable_signature(
            &*self.table.libraries,
            callee.get().non_null(),
        );
        let signature = match callable.map(|ty| ty.kind()) {
            Some(TyKind::Fun(signature)) => signature,
            _ => {
                let (parameters, slots) = self.with_resolver(scope, |resolver| {
                    let (mut functions, properties) = resolver
                        .receiver_callables(callee.get(), "invoke")
                        .into_parts();
                    functions
                        .overloads
                        .retain(|candidate| candidate.flags.operator);
                    let callables = crate::libraries::Callables::from_parts(functions, properties);
                    self.receiver_family_postponed_parameters(
                        resolver,
                        callables,
                        crate::resolve::streaming_signature_bridge::postponed_calls::PostponedReceiverCall {
                            scope,
                            receiver: callee.get(),
                            spelling: "invoke",
                            arguments,
                            type_arguments: &[],
                            trailing_lambda: arguments.last().is_some_and(|a| a.trailing_lambda()),
                        },
                    )
                })?;
                return Ok(Self::postponed_expectations(
                    arguments,
                    &slots,
                    &parameters,
                    crate::fir::IntegerLiteralBounds::empty(),
                    refresh_typed_postponed,
                ));
            }
        };
        if arguments.iter().any(|argument| match argument {
            crate::fir::SigCallArgumentProbe::Typed(argument) => {
                argument.name.is_some() || argument.spread
            }
            crate::fir::SigCallArgumentProbe::PostponedLambda { name, spread, .. }
            | crate::fir::SigCallArgumentProbe::PostponedCallableReference {
                name, spread, ..
            } => name.is_some() || *spread,
        }) {
            return Err(Self::failure());
        }
        let implicit_prefix = signature
            .context_count
            .saturating_add(usize::from(signature.has_receiver))
            .min(signature.params.len());
        let parameters = if signature.params.len() == arguments.len() {
            &signature.params[..]
        } else if signature.params.len() - implicit_prefix == arguments.len() {
            &signature.params[implicit_prefix..]
        } else {
            return Err(Self::failure());
        };
        parameters
            .iter()
            .copied()
            .map(|parameter| {
                let expectation = crate::symbol_resolver::classifier_callable_signature(
                    &*self.table.libraries,
                    parameter.non_null(),
                );
                expectation
                    .map(crate::fir::ResolvedTy::new)
                    .transpose()
                    .map(|expectation| expectation.map(crate::fir::CallArgumentExpectation::plain))
                    .map_err(|_| Self::failure())
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Vec::into_boxed_slice)
    }

    pub(super) fn select_value_invoke(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        callee: crate::fir::ResolvedTy,
        arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<crate::fir::InvokeSelection, crate::fir::DiagnosticId> {
        crate::trace_compiler!(
            "signature",
            "select invoke callee={:?} arguments={:?}",
            callee.get(),
            arguments
                .iter()
                .map(|argument| argument.ty.get())
                .collect::<Vec<_>>(),
        );
        let callable = crate::symbol_resolver::classifier_callable_signature(
            &*self.table.libraries,
            callee.get().non_null(),
        );
        if let Some(TyKind::Fun(signature)) = callable.map(|ty| ty.kind()) {
            let Some(implicit_prefix) =
                crate::resolve::lexical_value_invoke::signature_function_value_invoke_shape(
                    self.table,
                    scope.source.raw(),
                    &self.active_postponed_type_variables(scope),
                    signature,
                    arguments,
                )
            else {
                return Ok(crate::fir::InvokeSelection::Inapplicable(Self::failure()));
            };
            self.record_function_value_invoke_constraints(
                scope,
                signature,
                implicit_prefix,
                arguments,
            );
            return Self::selected_invoke(signature.ret);
        }

        let selected = self.with_resolver(scope, |resolver| {
            let (mut functions, properties) = resolver
                .receiver_callables(callee.get(), "invoke")
                .into_parts();
            functions
                .overloads
                .retain(|candidate| candidate.flags.operator);
            functions.overloads = self.implicit_context_candidates(scope, functions.overloads);
            let callables = crate::libraries::Callables::from_parts(functions, properties);
            let mapped = Self::family_arguments(
                &callables,
                arguments,
                arguments.last().is_some_and(|a| a.trailing_lambda),
            )?;
            let crate::symbol_resolver::CandidateSelection::Selected((
                selected,
                parameters,
                result,
            )) = resolver.select_receiver_function_with_params_tracking(
                callee.get(),
                "invoke",
                mapped.family(&mapped.kinds),
                &[],
                &callables,
                None,
            )
            else {
                return None;
            };
            let argument_types = mapped.selected_types(&selected);
            Some((selected, parameters, result, argument_types))
        });
        if let Ok((selected, parameters, result, argument_types)) = selected {
            if selected.kind == crate::libraries::FnKind::Member {
                let mut member = selected.member_with_return(result);
                member.params = parameters;
                if let Some(signature) =
                    self.demanded_member_signature(member.stable_declaration, demand)?
                {
                    return self
                        .apply_demanded_member(
                            scope,
                            callee.get(),
                            &member,
                            &signature,
                            &argument_types,
                            &[],
                        )
                        .map(crate::fir::InvokeSelection::Selected);
                }
            }
            if let Some(source) = selected.source_key {
                if let Some(signature) =
                    self.demanded_source_signature(selected.stable_declaration, demand)?
                {
                    return self
                        .apply_demanded_source_callable(
                            scope,
                            source,
                            super::super::demanded_source_call::DemandedSourceCall::with_mapped_arguments(
                                Some(callee.get()),
                                &signature,
                                &argument_types,
                                &[],
                                None,
                            ),
                        )
                        .map(crate::fir::InvokeSelection::Selected);
                }
            }
            return Self::selected_invoke(result);
        }

        let argument_names = Self::written_argument_names(arguments);
        let argument_kinds = arguments
            .iter()
            .map(Self::call_argument_kind)
            .collect::<Vec<_>>();
        for dispatch in self.signature_dispatch_receivers(scope) {
            let selected = self.signature_member_extension_call(
                scope,
                callee.get(),
                dispatch,
                "invoke",
                super::super::lookups::SignatureMemberExtensionArguments {
                    arguments: &argument_kinds,
                    names: argument_names.as_deref(),
                    ..Default::default()
                },
                super::super::super::CallResultConstraint::None,
                super::super::super::MemberExtensionSelection::Operators,
            );
            let (result, declaration) = match selected {
                super::super::lookups::SignatureMemberExtensionCallSelection::Selected {
                    result,
                    declaration,
                } => (result, declaration),
                super::super::lookups::SignatureMemberExtensionCallSelection::None(_) => continue,
                super::super::lookups::SignatureMemberExtensionCallSelection::Ambiguous(_) => {
                    return Err(self.record_ambiguous_member(scope.owner, origin, "invoke"));
                }
            };
            if let Some(declaration) = declaration {
                if self
                    .headers
                    .stub(declaration)
                    .is_some_and(|stub| stub.signature_inference.is_some())
                {
                    return demand(declaration)
                        .map(|signature| crate::fir::InvokeSelection::Selected(signature.result));
                }
            }
            return Self::selected_invoke(result);
        }
        Ok(crate::fir::InvokeSelection::Inapplicable(Self::failure()))
    }

    /// The result of the `invoke` selected on `callee`; an inapplicable callee is a failure here.
    pub(super) fn invoke_result(
        &self,
        scope: crate::fir::SignatureScope,
        origin: crate::fir::OriginId,
        callee: crate::fir::ResolvedTy,
        arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
        demand: &mut crate::fir::SignatureDemand<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        match self.select_value_invoke(scope, origin, callee, arguments, demand)? {
            crate::fir::InvokeSelection::Selected(result) => Ok(result),
            crate::fir::InvokeSelection::Inapplicable(diagnostic) => Err(diagnostic),
        }
    }

    /// The result of an `invoke` the callee selected.
    fn selected_invoke(
        result: Ty,
    ) -> Result<crate::fir::InvokeSelection, crate::fir::DiagnosticId> {
        Self::resolved(result).map(crate::fir::InvokeSelection::Selected)
    }

    pub(in crate::resolve::streaming_signature_bridge) fn invoke_argument_expectations_for_refresh(
        &self,
        scope: crate::fir::SignatureScope,
        callee: crate::fir::ResolvedTy,
        arguments: &[crate::fir::SigCallArgumentProbe<'_>],
        refresh_typed_postponed: bool,
    ) -> Result<Box<[crate::fir::SigCallArgumentExpectation]>, crate::fir::DiagnosticId> {
        if !refresh_typed_postponed
            && arguments
                .iter()
                .all(|argument| matches!(argument, crate::fir::SigCallArgumentProbe::Typed(_)))
        {
            return Ok(crate::fir::SigCallArgumentExpectation::empty(
                arguments.len(),
            ));
        }
        let callable = crate::symbol_resolver::classifier_callable_signature(
            &*self.table.libraries,
            callee.get().non_null(),
        );
        let signature = match callable.map(|ty| ty.kind()) {
            Some(TyKind::Fun(signature)) => signature,
            _ => {
                let (parameters, slots, inlined) = self.with_resolver(scope, |resolver| {
                    let (mut functions, properties) = resolver
                        .receiver_callables(callee.get(), "invoke")
                        .into_parts();
                    functions
                        .overloads
                        .retain(|candidate| candidate.flags.operator);
                    let callables = crate::libraries::Callables::from_parts(functions, properties);
                    self.receiver_family_postponed_parameters(
                        resolver,
                        callables,
                        super::super::postponed_calls::PostponedReceiverCall {
                            scope,
                            receiver: callee.get(),
                            spelling: "invoke",
                            arguments,
                            type_arguments: &[],
                            trailing_lambda: arguments.last().is_some_and(|a| a.trailing_lambda()),
                        },
                    )
                })?;
                return Ok(
                    crate::resolve::signature_call_expectations::postponed_expectations(
                        arguments,
                        &slots,
                        &parameters,
                        &inlined,
                        refresh_typed_postponed,
                    ),
                );
            }
        };
        if arguments.iter().any(|argument| match argument {
            crate::fir::SigCallArgumentProbe::Typed(argument) => {
                argument.name.is_some() || argument.spread
            }
            crate::fir::SigCallArgumentProbe::PostponedLambda { name, spread, .. }
            | crate::fir::SigCallArgumentProbe::PostponedCallableReference { name, spread } => {
                name.is_some() || *spread
            }
        }) {
            return Err(Self::failure());
        }
        let implicit_prefix = signature
            .context_count
            .saturating_add(usize::from(signature.has_receiver))
            .min(signature.params.len());
        let parameters = if signature.params.len() == arguments.len() {
            &signature.params[..]
        } else if signature.params.len() - implicit_prefix == arguments.len() {
            &signature.params[implicit_prefix..]
        } else {
            return Err(Self::failure());
        };
        parameters
            .iter()
            .copied()
            .map(|parameter| {
                let expectation = crate::symbol_resolver::classifier_callable_signature(
                    &*self.table.libraries,
                    parameter.non_null(),
                );
                expectation
                    .map(crate::fir::ResolvedTy::new)
                    .transpose()
                    .map(crate::fir::SigCallArgumentExpectation::deferred)
                    .map_err(|_| Self::failure())
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Vec::into_boxed_slice)
    }
}
