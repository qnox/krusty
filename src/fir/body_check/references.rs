//! Checked callable-reference bindings with stable declaration identities.

use super::*;
use crate::resolve::{AdaptedRefArgument, CallableReferenceBinding, CallableReferenceTarget};
use crate::types::TyKind;

impl BodyFirChecker<'_> {
    fn reference_function_type(&self, expression: ExprId) -> Result<ResolvedTy, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let function = self
            .info
            .callable_reference_realized_type(expression)
            .filter(|ty| ty.non_null().is_fun())
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        ResolvedTy::new(function)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
    }

    fn reference_is_reflective(&self, expression: ExprId) -> bool {
        let semantic = self.info.semantic_ty(expression);
        let reflective =
            self.info.callable_reference_is_reflective(expression) || !semantic.non_null().is_fun();
        crate::trace_compiler!(
            "callable_ref",
            "FIR reference expression={expression:?} semantic={semantic:?} reflective={reflective}"
        );
        reflective
    }

    /// Carry the place the file's lifting walk gave the `::` reference `source` onto its node.
    pub(super) fn record_reference_lifting_site(&mut self, source: ExprId, expression: FirExprId) {
        if !matches!(self.file.expr(source), Expr::CallableRef { .. }) {
            return;
        }
        if let Some(site) = self.file.expression_lifting_sites.get(&source.0) {
            self.body.add_reference_lifting_site(
                expression,
                crate::fir::FirLiftingSite::from_source(site, false),
            );
        }
    }

    pub(super) fn callable_reference(
        &mut self,
        expression: ExprId,
        receiver: Option<ExprId>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let mut kind = self.callable_reference_target(expression, receiver)?;
        if let Some(selected) = self.info.context_args.get(&expression).cloned() {
            let cause = self.expression_origin(expression)?;
            let span = self.file.expr_span(expression);
            let materialized = selected
                .iter()
                .map(|argument| self.materialize_context_argument_at(span, cause, argument))
                .collect::<Result<Vec<_>, _>>()?
                .into_boxed_slice();
            match &mut kind {
                FirExprKind::CallableReference {
                    context_arguments, ..
                }
                | FirExprKind::PropertyReference {
                    context_arguments, ..
                }
                | FirExprKind::LocalCallableReference {
                    context_arguments, ..
                } => *context_arguments = materialized,
                _ => return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)),
            }
        }
        Ok(kind)
    }

    fn callable_reference_target(
        &mut self,
        expression: ExprId,
        receiver: Option<ExprId>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        if let Some(ExprLowering::ClassLiteral { unbound, .. }) =
            self.info.expr_lowers.get(&expression).cloned()
        {
            return match unbound {
                Some(classifier) => Ok(FirExprKind::ClassLiteral {
                    classifier: Some(self.resolved_type(
                        span.ok_or_else(|| {
                            self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                        })?,
                        crate::libraries::function_classifiers::class_literal_classifier(
                            classifier,
                        ),
                    )?),
                    value: None,
                }),
                None => Ok(FirExprKind::ClassLiteral {
                    classifier: None,
                    value: Some(self.expression(receiver.ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?)?),
                }),
            };
        }
        if let Some(ExprLowering::FunctionInvokeReference { target, signature }) =
            self.info.expr_lowers.get(&expression).cloned()
        {
            let (TyKind::Fun(target), TyKind::Fun(reference)) =
                (target.non_null().kind(), signature.non_null().kind())
            else {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            };
            let callee = receiver
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            let callee = self.expression(callee)?;
            let mut resolved = |ty| {
                ResolvedTy::new(ty).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            };
            return Ok(FirExprKind::FunctionInvokeReference {
                callee,
                target_parameters: target
                    .params
                    .iter()
                    .copied()
                    .map(&mut resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice(),
                target_result: resolved(target.ret)?,
                target_suspend: target.suspend,
                reference_parameters: reference
                    .params
                    .iter()
                    .copied()
                    .map(&mut resolved)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice(),
                reference_result: resolved(reference.ret)?,
                suspend: reference.suspend,
                reflective: self.reference_is_reflective(expression),
            });
        }
        if let Some(ExprLowering::TopLevelFunctionRef(reference)) =
            self.info.expr_lowers.get(&expression).cloned()
        {
            return if let Some(declaration) = reference.stable_declaration {
                self.reference_to_declaration(
                    expression,
                    declaration,
                    ReferenceReceivers::static_binding(),
                    None,
                    None,
                    None,
                )
            } else {
                self.reference_to_external(
                    expression,
                    ExternalReferenceDeclaration::callable(
                        &reference.target,
                        &reference.target.params,
                    ),
                    ReferenceReceivers::static_binding(),
                    None,
                    None,
                )
            };
        }

        if let Some(ExprLowering::SamConstructorReference { signature, sam, .. }) =
            self.info.expr_lowers.get(&expression).cloned()
        {
            let internal = sam.internal;
            let TyKind::Fun(function) = signature.non_null().kind() else {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            };
            let source_suspend = sam.suspend;
            let mut resolved = |ty| {
                ResolvedTy::new(ty).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            };
            let conversion = self.published_sam_conversion(span, &sam, false, source_suspend)?;
            let parameters = function
                .params
                .iter()
                .copied()
                .map(&mut resolved)
                .collect::<Result<Vec<_>, _>>()?
                .into_boxed_slice();
            return Ok(FirExprKind::CallableReference {
                target: FirCallableReferenceTarget::Classifier {
                    classifier: internal,
                    operation: crate::fir::FirClassifierCallable::SamConstructor {
                        conversion: Box::new(conversion),
                    },
                    parameters,
                    result: resolved(function.ret)?,
                },
                function_type: self.reference_function_type(expression)?,
                reflective: self.reference_is_reflective(expression),
                binding: FirCallableReferenceBinding::Static,
                dispatch_receiver: None,
                extension_receiver: None,
                context_arguments: Box::new([]),
                substitutions: Box::new([]),
                adaptation: None,
                reflection_owner: None,
            });
        }

        if let Some(ExprLowering::AdaptedRef {
            target,
            stable_declaration,
            adapted_params,
            ret,
            resolved_argument_mapping,
            suspend_conversion,
            ..
        }) = self.info.expr_lowers.get(&expression).cloned()
        {
            let adaptation = self.reference_adaptation(
                expression,
                resolved_argument_mapping,
                &adapted_params,
                ret,
                suspend_conversion,
            )?;
            return if let Some(declaration) = stable_declaration {
                self.reference_to_declaration(
                    expression,
                    declaration,
                    ReferenceReceivers::static_binding(),
                    Some(adaptation),
                    None,
                    None,
                )
            } else {
                self.reference_to_external(
                    expression,
                    ExternalReferenceDeclaration::callable(&target, &target.params),
                    ReferenceReceivers::static_binding(),
                    Some(adaptation),
                    None,
                )
            };
        }

        if let Some(ExprLowering::AdaptedCallableReference {
            binding,
            target,
            argument_mapping,
            signature,
        }) = self.info.expr_lowers.get(&expression).cloned()
        {
            let TyKind::Fun(function) = signature.non_null().kind() else {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            };
            // A reference whose EXPRESSION type is reflective (`KFunction1<…>`) needs a real
            // callable-reference object, not a lambda: `kotlin.reflect.KFunction` is not a function
            // interface and the adapter would fail its cast at run time. Only a reference used as a
            // plain function value is materialized here.
            // Binding context arguments alone leaves the plain carrier, which is a reflective
            // reference, so only a reference that adapts its value parameters is refused.
            let mut next = None;
            let binds_contexts_only = argument_mapping.iter().all(|argument| match argument {
                AdaptedRefArgument::Context => true,
                AdaptedRefArgument::Value(ordinal) => {
                    let in_order = next.is_none_or(|expected| *ordinal == expected);
                    next = Some(*ordinal + 1);
                    in_order
                }
                _ => false,
            });
            if !binds_contexts_only && !self.info.semantic_ty(expression).non_null().is_fun() {
                return Err(self.failure(
                    span,
                    BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::CallableRef),
                ));
            }
            let adaptation = self.reference_adaptation(
                expression,
                argument_mapping,
                &function.params,
                function.ret,
                false,
            )?;
            return self.selected_reference(
                expression,
                receiver,
                binding,
                target,
                Some(adaptation),
            );
        }

        if let Some(ExprLowering::AdaptedLocalFunctionRef {
            stmt_id,
            bound_receiver,
            argument_mapping,
            signature,
            suspend_conversion,
            type_arguments,
            ..
        }) = self.info.expr_lowers.get(&expression).cloned()
        {
            let origin = self.expression_origin(expression)?;
            let TyKind::Fun(function) = signature.non_null().kind() else {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            };
            let target = self
                .local_callable_ref(
                    stmt_id,
                    origin,
                    crate::resolve::capture_field_order::CaptureReadSite::Expr(expression),
                )?
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
            let adaptation = self.reference_adaptation(
                expression,
                argument_mapping,
                &function.params,
                function.ret,
                suspend_conversion,
            )?;
            return Ok(FirExprKind::LocalCallableReference {
                target,
                function_type: self.reference_function_type(expression)?,
                reflective: self.reference_is_reflective(expression),
                extension_receiver: bound_receiver
                    .then(|| {
                        let receiver = receiver.ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?;
                        Ok(FirReceiver {
                            value: self.expression(receiver)?,
                            conversion: None,
                        })
                    })
                    .transpose()?,
                context_arguments: Box::new([]),
                adaptation: Some(Box::new(adaptation)),
                type_arguments: self.published_parameter_types(span, &type_arguments)?,
            });
        }

        if let Some(ExprLowering::LocalFunction {
            stmt_id,
            bound_receiver,
            type_arguments,
        }) = self.info.expr_lowers.get(&expression).cloned()
        {
            let origin = self.expression_origin(expression)?;
            let target = self
                .local_callable_ref(
                    stmt_id,
                    origin,
                    crate::resolve::capture_field_order::CaptureReadSite::Expr(expression),
                )?
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
            return Ok(FirExprKind::LocalCallableReference {
                target,
                function_type: self.reference_function_type(expression)?,
                reflective: self.reference_is_reflective(expression),
                extension_receiver: bound_receiver
                    .then(|| {
                        let receiver = receiver.ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })?;
                        Ok(FirReceiver {
                            value: self.expression(receiver)?,
                            conversion: None,
                        })
                    })
                    .transpose()?,
                context_arguments: Box::new([]),
                adaptation: None,
                type_arguments: self.published_parameter_types(span, &type_arguments)?,
            });
        }

        if let Some(ExprLowering::ConstructorRef {
            internal: constructor_owner,
            constructor,
            outer,
            has_outer_instance,
            argument_mapping,
            signature,
            ..
        }) = self.info.expr_lowers.get(&expression).cloned()
        {
            let TyKind::Fun(function) = signature.non_null().kind() else {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            };
            let reference_parameters = function
                .params
                .iter()
                .copied()
                .map(ResolvedTy::new)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })?;
            let result = ResolvedTy::new(function.ret).map_err(|error| {
                self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
            })?;
            if constructor.stable_declaration.is_none()
                && matches!(&outer, crate::resolve::ConstructorReferenceOuter::Unbound)
                && argument_mapping.is_none()
            {
                if let Some(element) = function.ret.array_elem() {
                    return Ok(FirExprKind::CallableReference {
                        target: FirCallableReferenceTarget::Classifier {
                            classifier: constructor_owner,
                            operation: crate::fir::FirClassifierCallable::ArrayConstructor {
                                element: ResolvedTy::new(element).map_err(|error| {
                                    self.failure(
                                        span,
                                        BodyCheckFailureKind::UnpublishableType(error),
                                    )
                                })?,
                            },
                            parameters: reference_parameters.into_boxed_slice(),
                            result,
                        },
                        function_type: self.reference_function_type(expression)?,
                        reflective: self.reference_is_reflective(expression),
                        binding: FirCallableReferenceBinding::Static,
                        dispatch_receiver: None,
                        extension_receiver: None,
                        context_arguments: Box::new([]),
                        substitutions: Box::new([]),
                        adaptation: None,
                        reflection_owner: None,
                    });
                }
            }
            // Some source constructor candidates still lack their stable declaration coordinate.
            // Recover the already-selected declaration structurally under the resolved classifier:
            // Kotlin forbids two constructors with the same semantic parameter signature, so this
            // yields at most one identity and also covers classes with secondary constructors only.
            let classifier_declaration = self.index.classifier_declaration(constructor_owner);
            let indexed_constructor = classifier_declaration.and_then(|classifier| {
                let matches = (0..self.index.declaration_count())
                    .filter_map(|raw| {
                        let candidate = crate::fir::DeclarationId::from_raw(
                            u32::try_from(raw).expect("too many stable declarations"),
                        );
                        let anchor = self.index.declaration_anchor(candidate)?;
                        let signature = self.index.signature(candidate)?;
                        (anchor.kind == crate::fir::DeclarationKind::Constructor
                            && anchor.owner == Some(classifier)
                            && signature
                                .parameters
                                .iter()
                                .map(|parameter| parameter.get())
                                .eq(constructor.params.iter().copied()))
                        .then_some(candidate)
                    })
                    .collect::<Vec<_>>();
                match matches.as_slice() {
                    [declaration] => Some(*declaration),
                    [] => {
                        // Generic specialization changes the selected provider member's parameter
                        // types (`Wrapper<T>(T)` becomes `Wrapper<String>(String)`), while the stable
                        // declaration signature intentionally remains symbolic. If this classifier
                        // declares exactly one constructor, its identity is nevertheless exact and
                        // no overload selection is being repeated here.
                        let constructors = (0..self.index.declaration_count())
                            .filter_map(|raw| {
                                let candidate = crate::fir::DeclarationId::from_raw(
                                    u32::try_from(raw).expect("too many stable declarations"),
                                );
                                let anchor = self.index.declaration_anchor(candidate)?;
                                (anchor.kind == crate::fir::DeclarationKind::Constructor
                                    && anchor.owner == Some(classifier))
                                .then_some(candidate)
                            })
                            .collect::<Vec<_>>();
                        match constructors.as_slice() {
                            [declaration] => Some(*declaration),
                            [] | [_, _, ..] => None,
                        }
                    }
                    [_, _, ..] => None,
                }
            });
            let target_parameters = constructor
                .params
                .iter()
                .copied()
                .map(ResolvedTy::new)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })?;
            let target = if let Some(declaration) = constructor
                .stable_declaration
                .or_else(|| {
                    super::redeclared_members::redeclared_constructor_declaration(
                        self.index,
                        self.source.raw(),
                        constructor_owner,
                        constructor.constructor_declaration_params(),
                    )
                })
                .or(indexed_constructor)
            {
                let callable = self
                    .index
                    .callable_for_declaration(declaration)
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?;
                crate::fir::FirConstructorTarget::Module {
                    declaration: callable.id,
                    annotation: None,
                }
            } else if let Some(declaration) = constructor.external_identity {
                crate::fir::FirConstructorTarget::External {
                    declaration,
                    classifier: constructor_owner,
                    parameters: target_parameters.clone().into_boxed_slice(),
                    declared_parameters: constructor
                        .constructor_declaration_params()
                        .iter()
                        .copied()
                        .map(ResolvedTy::new)
                        .collect::<Result<Box<[_]>, _>>()
                        .map_err(|error| {
                            self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                        })?,
                    annotation: None,
                }
            } else {
                crate::trace_compiler!(
                    "fir",
                    "constructor reference has no declaration identity: stable={:?} external={:?} outer={:?} adaptation={}",
                    constructor.stable_declaration,
                    constructor.external_identity,
                    outer,
                    argument_mapping.is_some(),
                );
                return Err(self.failure(
                    span,
                    BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::CallableRef),
                ));
            };
            let classifier = constructor_owner;
            let outer_type = has_outer_instance
                .then(|| match &outer {
                    // The selected reference signature owns the exact applied leading parameter.
                    // Rebuilding it from the outer classifier header erases type arguments fixed by
                    // a qualified inner/typealias LHS (`Foo<String>::InnerAlias`).
                    crate::resolve::ConstructorReferenceOuter::Unbound => {
                        function.params.first().copied().ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                        })
                    }
                    crate::resolve::ConstructorReferenceOuter::Expression(receiver) => {
                        self.expression_type(*receiver).map(ResolvedTy::get)
                    }
                    crate::resolve::ConstructorReferenceOuter::Implicit(selection) => {
                        Ok(selection.ty)
                    }
                })
                .transpose()?
                .map(ResolvedTy::new)
                .transpose()
                .map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })?;
            // A constructor constructs its class, so a reference typed with a `Unit` result was
            // selected through Unit coercion: kotlinc adapts it even when every argument passes
            // through in order.
            let argument_mapping = argument_mapping.or_else(|| {
                // An unbound inner constructor takes its outer instance first, which is not one
                // of the constructor's own arguments.
                let outer_slots = usize::from(
                    outer_type.is_some()
                        && matches!(&outer, crate::resolve::ConstructorReferenceOuter::Unbound),
                );
                (function.ret == Ty::Unit).then(|| {
                    (0..function.params.len() - outer_slots)
                        .map(AdaptedRefArgument::Value)
                        .collect()
                })
            });
            let adaptation = argument_mapping
                .map(|mut mapping| {
                    if outer_type.is_some()
                        && matches!(&outer, crate::resolve::ConstructorReferenceOuter::Unbound)
                    {
                        for argument in &mut mapping {
                            match argument {
                                AdaptedRefArgument::Value(value) => *value += 1,
                                AdaptedRefArgument::Vararg { values, .. } => {
                                    values.iter_mut().for_each(|value| *value += 1);
                                }
                                AdaptedRefArgument::Context | AdaptedRefArgument::Default => {}
                            }
                        }
                    }
                    self.reference_adaptation(
                        expression,
                        mapping,
                        &function.params,
                        function.ret,
                        false,
                    )
                })
                .transpose()?;
            let (binding, dispatch_receiver) = match outer {
                crate::resolve::ConstructorReferenceOuter::Unbound => {
                    (FirCallableReferenceBinding::Unbound, None)
                }
                crate::resolve::ConstructorReferenceOuter::Expression(receiver) => (
                    FirCallableReferenceBinding::Bound,
                    Some(FirReceiver {
                        value: self.expression(receiver)?,
                        conversion: None,
                    }),
                ),
                crate::resolve::ConstructorReferenceOuter::Implicit(selection) => {
                    let cause = self.expression_origin(expression)?;
                    (
                        FirCallableReferenceBinding::Bound,
                        Some(
                            self.materialize_implicit_receiver(cause, span, &selection)?
                                .ok_or_else(|| {
                                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                                })?,
                        ),
                    )
                }
            };
            return Ok(FirExprKind::CallableReference {
                target: FirCallableReferenceTarget::Constructor {
                    target,
                    classifier,
                    outer: outer_type,
                    parameters: target_parameters.into_boxed_slice(),
                    vararg_parameter: constructor.call_sig.vararg_index.map(|index| {
                        u32::try_from(index).expect("too many constructor-reference parameters")
                    }),
                    result,
                },
                function_type: self.reference_function_type(expression)?,
                reflective: self.reference_is_reflective(expression),
                binding,
                dispatch_receiver,
                extension_receiver: None,
                context_arguments: Box::new([]),
                substitutions: Box::new([]),
                adaptation: adaptation.map(Box::new),
                reflection_owner: None,
            });
        }
        let Some(ExprLowering::CallableReference { binding, target }) =
            self.info.expr_lowers.get(&expression).cloned()
        else {
            return Err(self.failure(
                span,
                BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::CallableRef),
            ));
        };
        self.selected_reference(expression, receiver, binding, target, None)
    }

    fn selected_reference(
        &mut self,
        expression: ExprId,
        receiver: Option<ExprId>,
        binding: CallableReferenceBinding,
        target: CallableReferenceTarget,
        adaptation: Option<FirReferenceAdaptation>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        match target {
            CallableReferenceTarget::Member {
                receiver: receiver_ty,
                member,
            } => {
                let (binding, dispatch_receiver) =
                    self.reference_receiver(expression, receiver, binding)?;
                let member_extension = member.is_member_extension();
                let effective_receiver_ty = if member_extension {
                    receiver_ty
                } else {
                    self.bound_reference_receiver_type(binding, dispatch_receiver, receiver_ty)
                };
                let declared_owner = member
                    .stable_declaration
                    .and_then(|declaration| self.index.enclosing_classifier(declaration))
                    .map(|classifier| classifier.classifier)
                    .or(member.owner);
                // An instance member referenced through a subtype classifier (unbound `Derived::foo`
                // or bound `::foo` / `derived::foo` / `O::foo`) is reflected and dispatched on that
                // subtype rather than its declaring supertype. Member extensions and private members
                // keep the declaring owner.
                let reflection_owner = if matches!(
                    binding,
                    FirCallableReferenceBinding::Unbound | FirCallableReferenceBinding::Bound
                ) && !member_extension
                    && member.visibility != crate::types::Visibility::Private
                {
                    match (
                        effective_receiver_ty.non_null().obj_internal(),
                        declared_owner,
                    ) {
                        (Some(written), Some(declared)) if written != declared => Some(written),
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(declaration) = member.stable_declaration {
                    let bound_member_vararg = if binding == FirCallableReferenceBinding::Bound {
                        self.selected_bound_member_vararg(declaration, &member)
                    } else {
                        None
                    };
                    self.reference_to_declaration(
                        expression,
                        declaration,
                        ReferenceReceivers {
                            binding,
                            dispatch_receiver,
                            extension_receiver: None,
                        },
                        adaptation,
                        reflection_owner,
                        bound_member_vararg,
                    )
                } else {
                    self.reference_to_external(
                        expression,
                        ExternalReferenceDeclaration {
                            receiver: Some(effective_receiver_ty),
                            ..ExternalReferenceDeclaration::member(&member)
                        },
                        ReferenceReceivers {
                            binding,
                            dispatch_receiver,
                            extension_receiver: None,
                        },
                        adaptation,
                        reflection_owner,
                    )
                }
            }
            CallableReferenceTarget::Extension {
                callable,
                stable_declaration,
            } => {
                let adaptation = self.extension_reference_adaptation(
                    expression,
                    &binding,
                    callable.params.len().saturating_sub(1),
                    adaptation,
                )?;
                let (binding, extension_receiver) =
                    self.reference_receiver(expression, receiver, binding)?;
                if let Some(declaration) = stable_declaration {
                    self.reference_to_declaration(
                        expression,
                        declaration,
                        ReferenceReceivers {
                            binding,
                            dispatch_receiver: None,
                            extension_receiver,
                        },
                        adaptation,
                        None,
                        None,
                    )
                } else {
                    let declared_receiver = callable.params.first().copied().ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?;
                    let (receiver_ty, extension_target, parameters) = (
                        Some(declared_receiver),
                        true,
                        callable.params.get(1..).unwrap_or_default(),
                    );
                    self.reference_to_external(
                        expression,
                        ExternalReferenceDeclaration {
                            receiver: receiver_ty,
                            extension_receiver_target: extension_target,
                            ..ExternalReferenceDeclaration::callable(&callable, parameters)
                        },
                        ReferenceReceivers {
                            binding,
                            dispatch_receiver: None,
                            extension_receiver,
                        },
                        adaptation,
                        None,
                    )
                }
            }
            CallableReferenceTarget::Classifier(member) => {
                if let Some(operation) = member.implicit_classifier_callable {
                    let classifier = member.owner.ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?;
                    let operation = match operation {
                        crate::libraries::ImplicitClassifierCallable::EnumValues => {
                            crate::fir::FirClassifierCallable::EnumValues
                        }
                        crate::libraries::ImplicitClassifierCallable::EnumValueOf => {
                            crate::fir::FirClassifierCallable::EnumValueOf
                        }
                    };
                    let parameters = member
                        .params
                        .iter()
                        .copied()
                        .map(ResolvedTy::new)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|error| {
                            self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                        })?;
                    let result = ResolvedTy::new(member.ret).map_err(|error| {
                        self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                    })?;
                    return Ok(FirExprKind::CallableReference {
                        target: FirCallableReferenceTarget::Classifier {
                            classifier,
                            operation,
                            parameters: parameters.into_boxed_slice(),
                            result,
                        },
                        function_type: self.reference_function_type(expression)?,
                        reflective: self.reference_is_reflective(expression),
                        binding: FirCallableReferenceBinding::Static,
                        dispatch_receiver: None,
                        extension_receiver: None,
                        context_arguments: Box::new([]),
                        substitutions: Box::new([]),
                        adaptation: adaptation.map(Box::new),
                        reflection_owner: None,
                    });
                }
                if let Some(declaration) = member.stable_declaration {
                    self.reference_to_declaration(
                        expression,
                        declaration,
                        ReferenceReceivers::static_binding(),
                        adaptation,
                        None,
                        None,
                    )
                } else {
                    self.reference_to_external(
                        expression,
                        ExternalReferenceDeclaration::member(&member),
                        ReferenceReceivers::static_binding(),
                        adaptation,
                        None,
                    )
                }
            }
            CallableReferenceTarget::Property(property) => {
                crate::trace_compiler!(
                    "fir",
                    "property reference expression={expression:?} name={} stable={:?} reflection_owner={:?}",
                    property.name,
                    property.stable_declaration,
                    property.reflection_owner,
                );
                if let Some(declaration) = property.stable_declaration {
                    crate::trace_compiler!(
                        "fir",
                        "property reference stable target declaration={declaration:?} name={:?} indexed={:?} header={:?}",
                        self.index.declaration_name(declaration),
                        self.index.property_for_declaration(declaration),
                        self.index.declaration_header(declaration),
                    );
                }
                let (binding, receiver) = self.reference_receiver(expression, receiver, binding)?;
                let target_is_extension = property.extension_facade.is_some();
                let (dispatch_receiver, extension_receiver) = if target_is_extension {
                    (None, receiver)
                } else {
                    (receiver, None)
                };
                let effective_owner_ty = if target_is_extension {
                    property.reflection_owner
                } else {
                    self.bound_reference_receiver_type(
                        binding,
                        dispatch_receiver,
                        property.reflection_owner,
                    )
                };
                if let Some(declaration) = property.stable_declaration {
                    let receiver_type = Some(effective_owner_ty);
                    let substitutions = self.selected_getter_substitutions(
                        expression,
                        declaration,
                        &property.getter,
                        receiver_type,
                        property.prop_ty,
                    )?;
                    self.property_reference_to_declaration(
                        expression,
                        declaration,
                        ReferenceReceivers {
                            binding,
                            dispatch_receiver,
                            extension_receiver,
                        },
                        SelectedPropertyView {
                            mutable: property.setter.is_some(),
                            receiver_type,
                            reflection_owner: (!target_is_extension)
                                .then(|| effective_owner_ty.kotlin_class_internal())
                                .flatten(),
                            extension_receiver: target_is_extension,
                            property_type: property.prop_ty,
                            getter_name: &property.getter.name,
                            setter_name: property
                                .setter
                                .as_ref()
                                .map(|setter| setter.name.as_str()),
                        },
                        substitutions,
                        adaptation,
                    )
                } else {
                    self.property_reference_to_external(
                        expression,
                        binding,
                        dispatch_receiver,
                        extension_receiver,
                        Some(effective_owner_ty),
                        target_is_extension,
                        &property.getter,
                        property.setter.as_ref(),
                        property.prop_ty,
                        adaptation,
                    )
                }
            }
            CallableReferenceTarget::TopLevelProperty(property) => {
                if let Some(declaration) = property.stable_declaration {
                    let substitutions = self.selected_getter_substitutions(
                        expression,
                        declaration,
                        &property.getter,
                        property.receiver,
                        property.ty,
                    )?;
                    self.property_reference_to_declaration(
                        expression,
                        declaration,
                        ReferenceReceivers {
                            binding: FirCallableReferenceBinding::Static,
                            dispatch_receiver: None,
                            extension_receiver: None,
                        },
                        SelectedPropertyView {
                            mutable: property.setter.is_some(),
                            receiver_type: None,
                            reflection_owner: None,
                            extension_receiver: false,
                            property_type: property.ty,
                            getter_name: &property.getter.name,
                            setter_name: property
                                .setter
                                .as_ref()
                                .map(|setter| setter.name.as_str()),
                        },
                        substitutions,
                        adaptation,
                    )
                } else {
                    self.property_reference_to_external(
                        expression,
                        FirCallableReferenceBinding::Static,
                        None,
                        None,
                        None,
                        false,
                        &property.getter,
                        property.setter.as_deref(),
                        property.ty,
                        adaptation,
                    )
                }
            }
            CallableReferenceTarget::ClassifierProperty {
                owner, property, ..
            } => self.classifier_property_reference(
                expression,
                owner,
                match property.operation {
                    crate::libraries::ImplicitClassifierProperty::EnumEntries => {
                        FirClassifierProperty::EnumEntries
                    }
                },
                property.ty,
                adaptation,
            ),
        }
    }

    /// Resolution models an unbound extension receiver as the leading pseudo-parameter while it
    /// compares the callable against an expected function type. Checked FIR models that receiver
    /// independently through [`FirCallableReferenceBinding::Unbound`], so its target-parameter plan
    /// must contain declaration value parameters only. Value ordinals deliberately remain in the
    /// adapter function's namespace: after removing `Value(0)` for the receiver, `Value(1)` still
    /// denotes the first value parameter of `Receiver.(P) -> R`.
    fn extension_reference_adaptation(
        &self,
        expression: ExprId,
        binding: &CallableReferenceBinding,
        target_parameter_count: usize,
        mut adaptation: Option<FirReferenceAdaptation>,
    ) -> Result<Option<FirReferenceAdaptation>, BodyCheckFailure> {
        if !matches!(binding, CallableReferenceBinding::Unbound) {
            return Ok(adaptation);
        }
        let Some(plan) = adaptation.as_mut() else {
            return Ok(adaptation);
        };
        if plan.arguments.len() == target_parameter_count {
            return Ok(adaptation);
        }
        if plan.arguments.len() != target_parameter_count.saturating_add(1) {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        let mut arguments = std::mem::take(&mut plan.arguments).into_vec();
        // The receiver follows the context arguments the reference site binds.
        let receiver = arguments
            .iter()
            .take_while(|argument| matches!(argument, FirAdaptedReferenceArgument::Context))
            .count();
        if arguments.get(receiver) != Some(&FirAdaptedReferenceArgument::Value(0)) {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        arguments.remove(receiver);
        plan.arguments = arguments.into_boxed_slice();
        Ok(adaptation)
    }

    /// The checked receiver type for a bound reference when an unconverted implicit or
    /// captured receiver refines the resolver's receiver type (such as an enum entry's subclass).
    fn bound_reference_receiver_type(
        &self,
        binding: FirCallableReferenceBinding,
        receiver: Option<FirReceiver>,
        fallback: Ty,
    ) -> Ty {
        if binding != FirCallableReferenceBinding::Bound {
            return fallback;
        }
        let Some(receiver) = receiver else {
            return fallback;
        };
        let checked = match receiver.conversion.map(|conversion| conversion.kind) {
            Some(FirConversionKind::SmartCast { to, .. } | FirConversionKind::BoundView { to }) => {
                to.get()
            }
            _ => match self.body.expr(receiver.value) {
                Some(expression) => expression.ty.get(),
                None => return fallback,
            },
        };
        if checked.non_null().obj_internal().is_some()
            && fallback.non_null().obj_internal().is_some()
        {
            if fallback.is_nullable() {
                checked
            } else {
                checked.non_null()
            }
        } else {
            fallback
        }
    }

    fn reference_receiver(
        &mut self,
        expression: ExprId,
        receiver: Option<ExprId>,
        binding: CallableReferenceBinding,
    ) -> Result<(FirCallableReferenceBinding, Option<FirReceiver>), BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        match binding {
            CallableReferenceBinding::Bound => {
                let receiver = receiver.ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                })?;
                Ok((
                    FirCallableReferenceBinding::Bound,
                    Some(FirReceiver {
                        value: self.expression(receiver)?,
                        conversion: None,
                    }),
                ))
            }
            CallableReferenceBinding::Unbound => Ok((FirCallableReferenceBinding::Unbound, None)),
            CallableReferenceBinding::ImplicitThis => Ok((
                FirCallableReferenceBinding::Bound,
                Some(self.implicit_receiver(expression)?.ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                })?),
            )),
            CallableReferenceBinding::Singleton(singleton) => Ok((
                FirCallableReferenceBinding::Bound,
                Some(FirReceiver {
                    value: self.reference_singleton(expression, singleton.classifier)?,
                    conversion: None,
                }),
            )),
        }
    }

    /// The singleton object a reference binds as its receiver (`Object::member`).
    fn reference_singleton(
        &mut self,
        expression: ExprId,
        classifier: crate::types::TypeName,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let cause = self.expression_origin(expression)?;
        let origin = self
            .origins
            .synthetic(cause, SyntheticOriginKind::ImplicitReceiver);
        let ty = ResolvedTy::new(Ty::obj_name(classifier)).map_err(|error| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnpublishableType(error),
            )
        })?;
        Ok(self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: FirExprKind::SingletonValue { classifier },
        }))
    }

    /// A `KCallable.name` read of the reference literal `reference` that kotlinc replaces by the
    /// name it reads: the value the reference binds is evaluated and discarded, and the reference
    /// itself is never created.
    pub(super) fn reference_name_read(
        &mut self,
        read: ExprId,
        replacement: crate::frontend::ReferenceNameRead,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let name = FirExprKind::Constant(FirConstant::String(crate::kt_string::KtString::from(
            &*replacement.name,
        )));
        let Some(receiver) = replacement.receiver else {
            return Ok(name);
        };
        let value = match receiver {
            crate::frontend::NameReadReceiver::Expression(receiver) => self.expression(receiver)?,
            crate::frontend::NameReadReceiver::Singleton(classifier) => {
                self.reference_singleton(read, classifier)?
            }
        };
        // A literal receiver has no effect to keep, so the read is the constant name, which
        // kotlinc folds further (`"s"::length.name == "length"`).
        if matches!(
            self.body.expr(value).map(|value| &value.kind),
            Some(FirExprKind::Constant(_))
        ) {
            return Ok(name);
        }
        let origin = self.expression_origin(read)?;
        let statement = self.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(value),
        });
        let ty = ResolvedTy::new(Ty::String).expect("String is publishable FIR");
        let result = self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: name,
        });
        Ok(FirExprKind::Block {
            statements: Box::new([statement]),
            result: Some(result),
        })
    }

    fn selected_bound_member_vararg(
        &self,
        declaration: DeclarationId,
        member: &crate::libraries::LibraryMember,
    ) -> Option<Ty> {
        let parameter = member.call_sig.vararg_index?;
        let owner = self.index.enclosing_classifier(declaration)?.declaration;
        let signature = self.index.signature(declaration)?;
        let element = signature
            .parameters
            .get(parameter)?
            .get()
            .array_read_elem()?;
        let formal = self
            .index
            .type_parameter_by_semantic_name(element.ty_param_name()?)?;
        let selected = *member.params.get(parameter)?;
        self.index
            .classifier_type_arguments(owner)?
            .contains(&formal)
            .then_some(selected)
    }

    fn reference_to_declaration(
        &self,
        expression: ExprId,
        declaration: DeclarationId,
        receivers: ReferenceReceivers,
        adaptation: Option<FirReferenceAdaptation>,
        reflection_owner: Option<crate::types::TypeName>,
        bound_member_vararg: Option<Ty>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let ReferenceReceivers {
            binding,
            dispatch_receiver,
            extension_receiver,
        } = receivers;
        let span = self.file.expr_span(expression);
        let callable = self
            .index
            .callable_for_declaration(declaration)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
        let bound_member_vararg = bound_member_vararg
            .map(|ty| {
                ResolvedTy::new(ty).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            })
            .transpose()?;
        Ok(FirExprKind::CallableReference {
            target: FirCallableReferenceTarget::Module {
                callable: callable.id,
                bound_member_vararg,
            },
            function_type: self.reference_function_type(expression)?,
            reflective: self.reference_is_reflective(expression),
            binding,
            dispatch_receiver,
            extension_receiver,
            context_arguments: Box::new([]),
            substitutions: self.call_substitutions(expression, declaration)?,
            adaptation: adaptation.map(Box::new),
            reflection_owner,
        })
    }

    fn reference_to_external(
        &self,
        expression: ExprId,
        target: ExternalReferenceDeclaration<'_>,
        receivers: ReferenceReceivers,
        adaptation: Option<FirReferenceAdaptation>,
        reflection_owner: Option<crate::types::TypeName>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let ReferenceReceivers {
            binding,
            dispatch_receiver,
            extension_receiver,
        } = receivers;
        let ExternalReferenceDeclaration {
            declaration,
            mut singleton_dispatch,
            default_provider,
            compiler_intrinsic,
            semantic_role,
            overridden_declarations,
            receiver,
            declared_receiver,
            declared_result,
            extension_receiver_target,
            parameters,
            vararg_parameter,
            result,
            suspend,
            inline,
            reified_type_parameter_ordinals,
        } = target;
        let span = self.file.expr_span(expression);
        let declaration = declaration
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
        // A classifier-associated extension is exposed as an ordinary bound extension reference:
        // its checked receiver is the resolved singleton value, while the provider declaration has
        // no singleton dispatch. Freeze that exact edge before callable-reference lowering stages
        // the receiver through a local; no later phase may infer it from spelling or local syntax.
        if singleton_dispatch.is_none()
            && extension_receiver_target
            && binding == FirCallableReferenceBinding::Bound
        {
            singleton_dispatch = receiver.and_then(|expected| {
                self.authenticated_singleton_receiver(extension_receiver.as_ref(), expected)
            });
        }
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        let parameters = parameters
            .iter()
            .copied()
            .map(resolved)
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(crate::libraries::CompilerIntrinsic::ArrayFactory(operation)) =
            compiler_intrinsic
        {
            if receiver.is_some()
                || extension_receiver_target
                || binding != FirCallableReferenceBinding::Static
                || dispatch_receiver.is_some()
                || extension_receiver.is_some()
            {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            }
            let array_type = resolved(result)?;
            let element_type = result
                .array_elem()
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            return Ok(FirExprKind::CallableReference {
                target: FirCallableReferenceTarget::ArrayFactory {
                    declaration,
                    operation,
                    array_type,
                    element_type: resolved(element_type)?,
                    parameters: parameters.into_boxed_slice(),
                },
                function_type: self.reference_function_type(expression)?,
                reflective: self.reference_is_reflective(expression),
                binding,
                dispatch_receiver: None,
                extension_receiver: None,
                context_arguments: Box::new([]),
                substitutions: Box::new([]),
                adaptation: adaptation.map(Box::new),
                reflection_owner,
            });
        }
        let substitutions = self
            .info
            .materialized_call_type_arguments(expression)
            .map(|(ordinal, value)| {
                let ordinal = u32::try_from(ordinal)
                    .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
                let reified = reified_type_parameter_ordinals.contains(&ordinal);
                let value = resolved(value)?;
                Ok(FirTypeSubstitution {
                    parameter: FirTypeParameterRef::External {
                        callable: declaration,
                        ordinal,
                    },
                    reified,
                    value,
                    reified_runtime: self.reified_substitution_runtime(reified, value, None),
                    additional_bounds: Box::new([]),
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        crate::trace_compiler!(
            "fir",
            "checked external callable reference expression={expression:?} target={declaration:?} receiver={receiver:?} extension={extension_receiver_target} parameters={parameters:?} result={result:?} binding={binding:?} adaptation={adaptation:?}",
        );
        Ok(FirExprKind::CallableReference {
            target: FirCallableReferenceTarget::External {
                declaration,
                singleton_dispatch,
                default_provider,
                receiver: receiver.map(resolved).transpose()?,
                declared_receiver: declared_receiver.map(resolved).transpose()?,
                extension_receiver: extension_receiver_target,
                parameters: parameters.into_boxed_slice(),
                vararg_parameter: vararg_parameter.map(|index| {
                    u32::try_from(index).expect("too many external callable-reference parameters")
                }),
                result: resolved(result)?,
                declared_result: declared_result.map(resolved).transpose()?,
                suspend,
                inline,
                semantic_role,
                overridden_declarations: overridden_declarations.into(),
            },
            function_type: self.reference_function_type(expression)?,
            reflective: self.reference_is_reflective(expression),
            binding,
            dispatch_receiver,
            extension_receiver,
            context_arguments: Box::new([]),
            substitutions: substitutions.into_boxed_slice(),
            adaptation: adaptation.map(Box::new),
            reflection_owner,
        })
    }

    fn property_reference_to_declaration(
        &self,
        expression: ExprId,
        declaration: DeclarationId,
        receivers: ReferenceReceivers,
        view: SelectedPropertyView<'_>,
        substitutions: Box<[FirTypeSubstitution]>,
        adaptation: Option<FirReferenceAdaptation>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let ReferenceReceivers {
            binding,
            dispatch_receiver,
            extension_receiver,
        } = receivers;
        let SelectedPropertyView {
            mutable,
            receiver_type,
            reflection_owner,
            extension_receiver: extension_receiver_target,
            property_type,
            getter_name,
            setter_name,
        } = view;
        let span = self.file.expr_span(expression);
        if self
            .index
            .declaration_header(declaration)
            .is_some_and(|header| {
                header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    && header
                        .flags
                        .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
            })
        {
            return Err(self.failure(
                self.file
                    .exact_member_name_spans
                    .get(&expression.0)
                    .copied()
                    .or(span),
                BodyCheckFailureKind::LocalVariableCallableReference,
            ));
        }
        let target = self
            .index
            .property_for_declaration(declaration)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        let property = self
            .index
            .property(target)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        let declared_receiver =
            if extension_receiver_target {
                Some(property.extension_receiver.ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                })?)
            } else {
                None
            };
        let declared_property_type = self
            .index
            .signature(declaration)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?
            .result;
        let getter_inline_splice =
            self.inline_accessor_splice(span, declaration, false, &substitutions)?;
        Ok(FirExprKind::PropertyReference {
            target: FirPropertyReferenceTarget::SpecializedModule {
                property: target,
                reflection_owner,
                getter_name: getter_name.into(),
                setter_name: setter_name.map(Into::into),
                receiver: receiver_type.map(resolved).transpose()?,
                extension_receiver: extension_receiver_target,
                property_type: resolved(property_type)?,
                declared_receiver,
                declared_property_type,
                getter_inline_splice,
            },
            function_type: self.reference_function_type(expression)?,
            reflective: self.reference_is_reflective(expression),
            binding,
            dispatch_receiver,
            extension_receiver,
            context_arguments: Box::new([]),
            mutable,
            substitutions,
            adaptation: adaptation.map(Box::new),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn property_reference_to_external(
        &self,
        expression: ExprId,
        binding: FirCallableReferenceBinding,
        dispatch_receiver: Option<FirReceiver>,
        extension_receiver: Option<FirReceiver>,
        receiver: Option<Ty>,
        extension_receiver_target: bool,
        getter: &crate::libraries::LibraryCallable,
        setter: Option<&crate::libraries::LibraryCallable>,
        property_type: Ty,
        adaptation: Option<FirReferenceAdaptation>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let (getter_callable, setter_callable, property_type_ty) = (getter, setter, property_type);
        let getter = self.external_property_reference_accessor(
            expression,
            receiver,
            extension_receiver_target,
            getter,
        )?;
        let setter = setter
            .map(|setter| {
                self.external_property_reference_accessor(
                    expression,
                    receiver,
                    extension_receiver_target,
                    setter,
                )
            })
            .transpose()?;
        let property_type = ResolvedTy::new(property_type)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let reflection_owner = receiver
            .map(ResolvedTy::new)
            .transpose()
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let mutable = setter.is_some();
        // A callable reference has no selected generic-call record, so each accessor's type
        // arguments are reconstructed from the specialized receiver and result and keyed to that
        // accessor's own identity: one instantiation of the property, two accessor declarations.
        let getter_substitutions = self.selected_accessor_substitutions(
            expression,
            None,
            getter_callable,
            receiver,
            property_type_ty,
            false,
        )?;
        let setter_substitutions = match setter_callable {
            Some(setter) => self.selected_accessor_substitutions(
                expression,
                None,
                setter,
                receiver,
                property_type_ty,
                true,
            )?,
            None => Box::new([]),
        };
        Ok(FirExprKind::PropertyReference {
            target: FirPropertyReferenceTarget::External {
                reflection_owner,
                getter: Box::new(getter),
                setter: setter.map(Box::new),
                extension_receiver: extension_receiver_target,
                property_type,
                setter_substitutions,
            },
            function_type: self.reference_function_type(expression)?,
            reflective: self.reference_is_reflective(expression),
            binding,
            dispatch_receiver,
            extension_receiver,
            context_arguments: Box::new([]),
            mutable,
            substitutions: getter_substitutions,
            adaptation: adaptation.map(Box::new),
        })
    }

    fn classifier_property_reference(
        &self,
        expression: ExprId,
        owner: crate::types::TypeName,
        property: FirClassifierProperty,
        property_type: Ty,
        adaptation: Option<FirReferenceAdaptation>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        Ok(FirExprKind::PropertyReference {
            target: FirPropertyReferenceTarget::Classifier {
                owner,
                property,
                property_type: resolved(property_type)?,
            },
            function_type: self.reference_function_type(expression)?,
            reflective: self.reference_is_reflective(expression),
            binding: FirCallableReferenceBinding::Static,
            dispatch_receiver: None,
            extension_receiver: None,
            context_arguments: Box::new([]),
            mutable: false,
            substitutions: Box::new([]),
            adaptation: adaptation.map(Box::new),
        })
    }

    fn external_property_reference_accessor(
        &self,
        expression: ExprId,
        receiver: Option<Ty>,
        extension_receiver_target: bool,
        callable: &crate::libraries::LibraryCallable,
    ) -> Result<FirPropertyTarget, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let property = callable
            .external_property_identity
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        let parameters = if extension_receiver_target {
            callable.params.get(1..).ok_or_else(|| {
                self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
            })?
        } else {
            callable.params.as_slice()
        };
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        Ok(FirPropertyTarget::External {
            dispatch_type: receiver.map(resolved).transpose()?,
            property,
            receiver: receiver.map(resolved).transpose()?,
            parameters: parameters
                .iter()
                .copied()
                .map(resolved)
                .collect::<Result<Vec<_>, _>>()?
                .into_boxed_slice(),
            result: resolved(callable.ret)?,
            extension_receiver_parameter: None,
            dispatch: crate::fir::FirPropertyDispatch::Ordinary,

            metadata_constant_read: false,
            semantic_role: None,
        })
    }

    fn reference_adaptation(
        &self,
        expression: ExprId,
        arguments: Vec<AdaptedRefArgument>,
        parameter_types: &[Ty],
        result_type: Ty,
        suspend_conversion: bool,
    ) -> Result<FirReferenceAdaptation, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let arguments = arguments
            .into_iter()
            .map(|argument| match argument {
                AdaptedRefArgument::Value(value) => u32::try_from(value)
                    .map(FirAdaptedReferenceArgument::Value)
                    .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)),
                AdaptedRefArgument::Context => Ok(FirAdaptedReferenceArgument::Context),
                AdaptedRefArgument::Default => Ok(FirAdaptedReferenceArgument::Default),
                AdaptedRefArgument::Vararg {
                    values,
                    whole_array,
                    mapped_whole,
                    default_at_or_before,
                    array,
                } => {
                    let array_type = ResolvedTy::new(array).map_err(|error| {
                        self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                    })?;
                    values
                        .into_iter()
                        .map(|value| {
                            u32::try_from(value).map_err(|_| {
                                self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()
                        .map(|values| FirAdaptedReferenceArgument::Vararg {
                            values: values.into_boxed_slice(),
                            whole_array,
                            mapped_whole,
                            default_at_or_before,
                            array_type,
                        })
                }
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_boxed_slice();
        let parameter_types = parameter_types
            .iter()
            .copied()
            .map(|ty| {
                ResolvedTy::new(ty).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_boxed_slice();
        let result_type = ResolvedTy::new(result_type)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        Ok(FirReferenceAdaptation {
            arguments,
            parameter_types,
            result_type,
            suspend_conversion,
        })
    }
}

/// How a callable or property reference is bound: its binding kind and the receivers the
/// reference captured.
struct ReferenceReceivers {
    binding: FirCallableReferenceBinding,
    dispatch_receiver: Option<FirReceiver>,
    extension_receiver: Option<FirReceiver>,
}

impl ReferenceReceivers {
    fn static_binding() -> Self {
        Self {
            binding: FirCallableReferenceBinding::Static,
            dispatch_receiver: None,
            extension_receiver: None,
        }
    }
}

/// The selected property as the reference sees it: specialized receiver and property types, and
/// the accessors the provider-selected candidate declares.
struct SelectedPropertyView<'a> {
    mutable: bool,
    receiver_type: Option<Ty>,
    /// Exact written classifier retained by the winning property candidate. This is distinct from
    /// both the selected receiver's specialized type and the accessor's declaring owner.
    reflection_owner: Option<crate::types::TypeName>,
    extension_receiver: bool,
    property_type: Ty,
    getter_name: &'a str,
    setter_name: Option<&'a str>,
}

/// The selected dependency declaration a callable reference names, as the provider normalized it.
struct ExternalReferenceDeclaration<'a> {
    declaration: Option<ExternalCallableId>,
    singleton_dispatch: Option<crate::types::TypeName>,
    default_provider: Option<ExternalCallableId>,
    compiler_intrinsic: Option<crate::libraries::CompilerIntrinsic>,
    semantic_role: Option<crate::types::SemanticCallRole>,
    overridden_declarations: &'a [crate::types::OverriddenDeclaration],
    /// The receiver type a member or extension is referenced on.
    receiver: Option<Ty>,
    /// The provider's declared receiver and result, before call-site substitution.
    declared_receiver: Option<Ty>,
    declared_result: Option<Ty>,
    extension_receiver_target: bool,
    parameters: &'a [Ty],
    vararg_parameter: Option<usize>,
    result: Ty,
    /// The declaration itself is `suspend`, as opposed to a reference suspend-converted to a
    /// `suspend` function type.
    suspend: bool,
    inline: crate::libraries::InlineKind,
    reified_type_parameter_ordinals: &'a [u32],
}

impl<'a> ExternalReferenceDeclaration<'a> {
    fn callable(callable: &'a crate::libraries::LibraryCallable, parameters: &'a [Ty]) -> Self {
        Self {
            declaration: callable.external_identity,
            singleton_dispatch: callable
                .singleton_dispatch
                .as_deref()
                .map(|singleton| singleton.classifier),
            default_provider: callable.external_default_provider,
            compiler_intrinsic: callable.compiler_intrinsic,
            semantic_role: callable.semantic_role,
            overridden_declarations: &callable.overridden_declarations,
            receiver: None,
            declared_receiver: callable.source_receiver,
            declared_result: callable.declared_ret,
            extension_receiver_target: false,
            parameters,
            vararg_parameter: callable.vararg_index,
            result: callable.ret,
            suspend: callable.suspend,
            inline: callable.inline,
            reified_type_parameter_ordinals: &callable.reified_type_parameter_ordinals,
        }
    }

    fn member(member: &'a crate::libraries::LibraryMember) -> Self {
        Self {
            declaration: member.external_identity,
            singleton_dispatch: member
                .singleton_dispatch
                .as_deref()
                .map(|singleton| singleton.classifier),
            default_provider: member.external_default_provider,
            compiler_intrinsic: None,
            semantic_role: member.semantic_role,
            overridden_declarations: &member.overridden_declarations,
            receiver: None,
            declared_receiver: None,
            declared_result: member.declared_ret,
            extension_receiver_target: false,
            parameters: &member.params,
            vararg_parameter: member.call_sig.vararg_index,
            result: member.ret,
            suspend: member.suspend(),
            inline: member.inline,
            reified_type_parameter_ordinals: &member.call_sig.reified_type_parameter_ordinals,
        }
    }
}
