//! Function-value and checker-selected `invoke` convention FIR.

use super::*;
use crate::resolve::{
    ReceiverFnValueOrigin, ReceiverFunctionPropertyCallee, ResolvedCall, ResolvedContextArgument,
};
use crate::types::TyKind;

impl BodyFirChecker<'_> {
    /// `FunctionN.invoke` selected on a function value is the invocation of that value, whichever
    /// receiver syntax selected it: `f.invoke(a)`, `f?.invoke(a)`, or a bare `invoke(a)` whose
    /// implicit receiver is a function value (`fun ((A) -> R).f() = invoke(a)`). A function value
    /// is one of a function type or of a function classifier written nominally (`Function1<A, R>`);
    /// a class implementing a function type keeps its own `invoke` member. The selected member's
    /// parameters are the function type's, its context and extension receiver slots included.
    pub(super) fn function_classifier_invoke(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        selected: &crate::symbol_resolver::ResolvedMember,
        receiver: FirReceiver,
    ) -> Result<Option<FirExprKind>, BodyCheckFailure> {
        if selected.member.semantic_role
            != Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
        {
            return Ok(None);
        }
        let callee_ty = self
            .body
            .expr(receiver.value)
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?
            .ty;
        let function_value = match callee_ty.get().non_null().kind() {
            TyKind::Fun(_) => true,
            TyKind::Obj(classifier, _) => {
                crate::libraries::function_classifiers::classifier(classifier).is_some()
            }
            _ => false,
        };
        if !function_value {
            return Ok(None);
        }
        // The member's parameters are every slot of the function type, context parameters
        // included, all passed as source arguments; the shared publication splits them.
        let callee = self.convert_fir_value(receiver.value, callee_ty, receiver.conversion);
        self.invoke_on_value(
            expression,
            callee,
            arguments,
            &selected.member.params,
            InvokeKind::Function {
                context_params: Vec::new(),
                ret: selected.ret,
                suspend: selected.suspend,
            },
        )
        .map(Some)
    }

    pub(super) fn extension_function_binding(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
        callable: ExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let Some(ExprLowering::ExtensionFunctionBinding { target, result }) =
            self.info.expr_lowers.get(&expression).cloned()
        else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        };
        let (TyKind::Fun(target), TyKind::Fun(result)) =
            (target.non_null().kind(), result.non_null().kind())
        else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        };
        let receiver_parameter = target.context_count;
        if !target.has_receiver
            || receiver_parameter >= target.params.len()
            || result.has_receiver
            || result.context_count != target.context_count
            || result.params.len() + 1 != target.params.len()
            || result.ret != target.ret
            || result.suspend != target.suspend
        {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        let origin = self.expression_origin(expression)?;
        let receiver_value = self.expression(receiver)?;
        let receiver_ty = self
            .body
            .expr(receiver_value)
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(receiver),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?
            .ty;
        let expected_receiver = self.resolved_type(
            self.file
                .expr_span(receiver)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            target.params[receiver_parameter],
        )?;
        let callable = self.expression(callable)?;
        let target_parameters = target
            .params
            .iter()
            .copied()
            .map(|parameter| {
                self.resolved_type(
                    self.file.expr_span(expression).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    parameter,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(FirExprKind::ExtensionFunctionBinding {
            receiver: FirReceiver {
                value: receiver_value,
                conversion: self.selected_type_conversion(receiver_ty, expected_receiver, origin),
            },
            callable,
            target_parameters: target_parameters.into_boxed_slice(),
            receiver_parameter: u32::try_from(receiver_parameter).map_err(|_| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?,
            target_result: self.resolved_type(
                self.file
                    .expr_span(expression)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                target.ret,
            )?,
            suspend: target.suspend,
        })
    }

    pub(super) fn receiver_function_invoke(
        &mut self,
        expression: ExprId,
        explicit_receiver: Option<ExprId>,
        arguments: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let Some(ExprLowering::ReceiverFnInvoke {
            name,
            params,
            context_count,
            ret,
            origin,
            property_callee,
            implicit_receiver,
            suspend,
        }) = self.info.expr_lowers.get(&expression).cloned()
        else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        };
        if params.len() != context_count + 1 + arguments.len()
            || explicit_receiver.is_some() == implicit_receiver.is_some()
        {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        let origin_id = self.expression_origin(expression)?;
        let function_ty = self.resolved_type(
            self.file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            Ty::fun_with_shape(params.clone(), ret, context_count, true, suspend),
        )?;
        let callee = match origin {
            ReceiverFnValueOrigin::Local => match self.lexical_binding(&name) {
                Some(
                    outer_values::LexicalBinding::LocalDelegate(binding)
                    | outer_values::LexicalBinding::ClassDelegate(binding),
                ) => self.delegated_read(expression, u32::MAX, *binding)?,
                Some(outer_values::LexicalBinding::OuterDelegate {
                    enclosing_depth,
                    binding,
                }) => self.delegated_read(expression, enclosing_depth, *binding)?,
                Some(outer_values::LexicalBinding::Local(binding)) => {
                    // The checker selected the nearest binding of this name that holds a function
                    // value; a nearer one that cannot be called (`val designer = Designer()`
                    // beside the parameter `designer: Designer.() -> Unit`) does not hide it.
                    let binding = if binding.ty.get().is_fun() {
                        binding
                    } else {
                        self.lexical_binding_sources(&name)
                            .find(|(depth, candidate)| {
                                depth.is_none() && candidate.ty.get().is_fun()
                            })
                            .map_or(binding, |(_, candidate)| candidate)
                    };
                    self.body.add_expr(FirExpr {
                        origin: origin_id,
                        ty: binding.ty,
                        kind: FirExprKind::ValueRead(binding.value),
                    })
                }
                Some(outer_values::LexicalBinding::OuterValue {
                    enclosing_depth,
                    binding,
                }) => {
                    self.body.add_capture(FirCapture {
                        origin: origin_id,
                        enclosing_depth,
                        source: FirCaptureSource::Value(binding.value),
                        ty: binding.ty,
                        shared_cell: false,
                    });
                    self.body.add_expr(FirExpr {
                        origin: origin_id,
                        ty: binding.ty,
                        kind: FirExprKind::CapturedValueRead {
                            enclosing_depth,
                            source: binding.value,
                        },
                    })
                }
                Some(outer_values::LexicalBinding::ClassValue(_)) | None => {
                    return Err(self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnknownLocal,
                    ));
                }
            },
            ReceiverFnValueOrigin::ClassStorage(storage) => {
                let span = self
                    .file
                    .expr_span(expression)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
                let binding = self.selected_class_capture_binding(storage, span)?;
                let kind = self.capture_read_kind(expression, binding)?;
                self.body.add_expr(FirExpr {
                    origin: origin_id,
                    ty: function_ty,
                    kind,
                })
            }
            ReceiverFnValueOrigin::DispatchProperty { .. }
            | ReceiverFnValueOrigin::EnumEntryPropertyStorage { .. }
            | ReceiverFnValueOrigin::TopLevelProperty => {
                match property_callee.ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStablePropertyTarget,
                    )
                })? {
                    ReceiverFunctionPropertyCallee::Expression(callee) => {
                        self.expression(callee)?
                    }
                    ReceiverFunctionPropertyCallee::EnumEntry {
                        property,
                        declared_ty,
                        receiver,
                    } => {
                        let span = self.file.expr_span(expression);
                        let target =
                            self.selected_enum_entry_property(property).ok_or_else(|| {
                                self.failure(
                                    span,
                                    BodyCheckFailureKind::MissingStablePropertyTarget,
                                )
                            })?;
                        let dispatch_receiver = self
                            .materialize_implicit_receiver(origin_id, span, &receiver)?
                            .ok_or_else(|| {
                                self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                            })?;
                        let ty = self.resolved_type(
                            span.ok_or_else(|| {
                                self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                            })?,
                            declared_ty,
                        )?;
                        self.body.add_expr(FirExpr {
                            origin: origin_id,
                            ty,
                            kind: FirExprKind::PropertyRead {
                                target: FirPropertyTarget::of_module(target),
                                dispatch_receiver: Some(dispatch_receiver),
                                extension_receiver: None,
                                context_arguments: Box::new([]),
                                substitutions: Box::new([]),
                                delegated_forwarder: None,
                            },
                        })
                    }
                }
            }
        };
        let receiver = match explicit_receiver {
            Some(receiver) => FirReceiver {
                value: self.expression(receiver)?,
                conversion: None,
            },
            None => self.implicit_receiver(expression)?.ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?,
        };
        // `[context…, receiver, value…]`: the context arguments were selected by the checker, and
        // argument indices count from the receiver.
        let (context_params, receiver_and_values) = params.split_at(context_count);
        let context_arguments = self.function_context_arguments(expression, context_params)?;
        let receiver_conversion = self.receiver_conversion(
            expression,
            origin_id,
            receiver,
            receiver_and_values.first().copied(),
        )?;
        let mut checked_arguments = vec![FirCallArgument::Expression {
            parameter: 0,
            value: receiver.value,
            conversion: receiver_conversion,
        }];
        checked_arguments.extend(self.call_arguments_from(
            expression,
            arguments,
            receiver_and_values,
            1,
            None,
        )?);
        let parameter_types = params
            .iter()
            .copied()
            .map(|parameter| {
                self.resolved_type(
                    self.file.expr_span(expression).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    parameter,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(FirExprKind::FunctionInvoke {
            callee,
            context_arguments,
            arguments: checked_arguments.into_boxed_slice(),
            parameter_types: parameter_types.into_boxed_slice(),
            result: self.resolved_type(
                self.file
                    .expr_span(expression)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                ret,
            )?,
            suspend,
            owner: None,
        })
    }

    pub(super) fn invoke_result_type(
        &self,
        expression: ExprId,
        kind: &FirExprKind,
    ) -> Result<ResolvedTy, BodyCheckFailure> {
        let result = match kind {
            FirExprKind::FunctionInvoke { result, .. } => result.get(),
            FirExprKind::Call(call) => match &call.target {
                FirCallTarget::Module(target) => {
                    let callable = self.index.callable(*target).ok_or_else(|| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::MissingStableCallTarget,
                        )
                    })?;
                    let signature =
                        self.index.signature(callable.declaration).ok_or_else(|| {
                            self.failure(
                                self.file.expr_span(expression),
                                BodyCheckFailureKind::MissingStableCallTarget,
                            )
                        })?;
                    let bindings = call
                        .substitutions
                        .iter()
                        .filter_map(|substitution| {
                            let FirTypeParameterRef::Module(parameter) = substitution.parameter
                            else {
                                return None;
                            };
                            self.index
                                .type_parameter_semantic_name(parameter)
                                .map(|name| (name.to_owned(), substitution.value.get()))
                        })
                        .collect::<crate::fx_hash::HashMap<_, _>>();
                    crate::types::ty_subst_keep_unbound(signature.result.get(), &bindings)
                }
                FirCallTarget::External { result, .. }
                | FirCallTarget::Intrinsic { result, .. }
                | FirCallTarget::Classifier { result, .. }
                | FirCallTarget::Super { result, .. } => result.get(),
            },
            _ => {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
        };
        self.resolved_type(
            self.file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            result,
        )
    }

    pub(super) fn invoke(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
        arguments: &[ExprId],
        parameters: &[Ty],
        kind: InvokeKind,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let callee = self.expression(receiver)?;
        self.invoke_on_value(expression, callee, arguments, parameters, kind)
    }

    pub(super) fn invoke_on_value(
        &mut self,
        expression: ExprId,
        callee: FirExprId,
        arguments: &[ExprId],
        parameters: &[Ty],
        kind: InvokeKind,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        match kind {
            InvokeKind::Function {
                context_params,
                ret,
                suspend,
            } => {
                let callee_ty = self
                    .body
                    .expr(callee)
                    .ok_or_else(|| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::UnsupportedCallShape,
                        )
                    })?
                    .ty
                    .get();
                crate::trace_compiler!(
                    "fir",
                    "publish function invoke expression={expression:?} callee={callee:?} callee_ty={callee_ty:?} recorded_context={context_params:?} recorded_parameters={parameters:?} arguments={arguments:?}",
                );
                // A plain function value publishes its complete stable `Ty::Fun`. Callable
                // objects such as `KProperty0<V>` are nominal object types, so their resolver-
                // selected `InvokeKind::Function` signature is the authoritative checked shape.
                // Both paths cross `ResolvedTy` below; neither can publish pending/error types.
                let (context_params, parameters, ret, suspend) =
                    if let TyKind::Fun(signature) = callee_ty.non_null().kind() {
                        let implicit_context_count = context_params.len();
                        if signature.params.len()
                            != implicit_context_count.saturating_add(parameters.len())
                        {
                            return Err(self.failure(
                                self.file.expr_span(expression),
                                BodyCheckFailureKind::UnsupportedCallShape,
                            ));
                        }
                        let (context_params, parameters) =
                            signature.params.split_at(implicit_context_count);
                        (context_params, parameters, signature.ret, signature.suspend)
                    } else {
                        (context_params.as_slice(), parameters, ret, suspend)
                    };
                if parameters.len() != arguments.len() {
                    return Err(self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    ));
                };
                let context_arguments =
                    self.function_context_arguments(expression, context_params)?;
                let parameter_types = context_params
                    .iter()
                    .chain(parameters)
                    .map(|parameter| {
                        self.resolved_type(
                            self.file.expr_span(expression).ok_or_else(|| {
                                self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                            })?,
                            *parameter,
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let owner = match callee_ty.non_null().kind() {
                    TyKind::Obj(classifier, _)
                        if crate::libraries::function_classifiers::classifier(classifier)
                            .is_none() =>
                    {
                        Some(classifier)
                    }
                    _ => None,
                };
                Ok(FirExprKind::FunctionInvoke {
                    callee,
                    context_arguments,
                    arguments: self.call_arguments(expression, arguments, parameters)?,
                    parameter_types: parameter_types.into_boxed_slice(),
                    result: self.resolved_type(
                        self.file.expr_span(expression).ok_or_else(|| {
                            self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                        })?,
                        ret,
                    )?,
                    suspend,
                    owner,
                })
            }
            InvokeKind::Operator { target, .. } => {
                self.operator_invoke_on_value(expression, callee, arguments, *target)
            }
        }
    }

    fn function_context_arguments(
        &mut self,
        expression: ExprId,
        expected: &[Ty],
    ) -> Result<Box<[FirReceiver]>, BodyCheckFailure> {
        let selected = self
            .info
            .context_args
            .get(&expression)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if selected.len() != expected.len() {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        let cause = self.expression_origin(expression)?;
        selected
            .iter()
            .zip(expected)
            .map(|(argument, expected)| {
                let receiver = self.materialize_context_argument(expression, cause, argument)?;
                Ok(FirReceiver {
                    value: receiver.value,
                    conversion: self.receiver_conversion(
                        expression,
                        cause,
                        receiver,
                        Some(*expected),
                    )?,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()
            .map(Vec::into_boxed_slice)
    }

    pub(super) fn materialize_context_argument(
        &mut self,
        expression: ExprId,
        cause: OriginId,
        argument: &ResolvedContextArgument,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        self.materialize_context_argument_at(self.file.expr_span(expression), cause, argument)
    }

    /// The selected context arguments of a property access, each converted to the context
    /// parameter the property DECLARES. The accessor is compiled once against its declared types,
    /// so a substituted argument (`Int` for a context `T`) crosses that boundary here, exactly as
    /// the access's extension receiver does.
    pub(super) fn property_context_arguments(
        &mut self,
        span: Option<Span>,
        cause: OriginId,
        declaration: Option<DeclarationId>,
        arguments: &[ResolvedContextArgument],
    ) -> Result<Box<[FirReceiver]>, BodyCheckFailure> {
        // An external property (no stable declaration) is compiled elsewhere against the types
        // its arguments were selected for; a stable one must supply every declared context
        // parameter it was selected with.
        let declared: Vec<Ty> = match declaration {
            None => Vec::new(),
            Some(declaration) => {
                let property = self
                    .index
                    .property_for_declaration(declaration)
                    .and_then(|property| self.index.property(property))
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
                    })?;
                let count = property.context_parameter_count as usize;
                let parameters = self
                    .index
                    .signature(declaration)
                    .map(|signature| &signature.parameters)
                    .filter(|_| count == arguments.len())
                    .and_then(|parameters| parameters.get(..count))
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?;
                parameters.iter().map(|parameter| parameter.get()).collect()
            }
        };
        arguments
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                let mut receiver = self.materialize_context_argument_at(span, cause, argument)?;
                if let Some(&target) = declared.get(index) {
                    receiver.conversion = self.receiver_conversion_at(
                        span,
                        cause,
                        receiver,
                        Some(crate::types::stored_value_ty(target)),
                    )?;
                }
                Ok(receiver)
            })
            .collect()
    }

    /// Materialize a selected context argument for a synthetic call site. Operator conventions
    /// attached to statements have no call-expression arena id, so their checked FIR must use the
    /// statement span and origin directly instead of inventing a transient AST identity.
    pub(super) fn materialize_context_argument_at(
        &mut self,
        span: Option<Span>,
        cause: OriginId,
        argument: &ResolvedContextArgument,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        // kotlinc reads a context parameter passed on with no source offsets, so the call marks
        // its line only after the load; a dispatch, extension or lambda receiver passed as a
        // context argument is read at the call's own offsets, like any implicit receiver.
        let kind = match argument {
            ResolvedContextArgument::ImplicitReceiver(selection)
                if !selection.context_parameter =>
            {
                SyntheticOriginKind::ImplicitReceiver
            }
            _ => SyntheticOriginKind::ContextArgument,
        };
        let origin = self.origins.synthetic(cause, kind);
        let value = match argument {
            ResolvedContextArgument::Binding { name, source, .. } => {
                let receiver =
                    self.materialize_context_binding(span, cause, origin, name, *source)?;
                self.body.record_implicit_context_argument(receiver.value);
                return Ok(receiver);
            }
            ResolvedContextArgument::ImplicitReceiver(selection) => {
                self.materialize_implicit_receiver(origin, span, selection)?
                    .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?
                    .value
            }
        };
        self.body.record_implicit_context_argument(value);
        Ok(FirReceiver {
            value,
            conversion: None,
        })
    }

    /// Consume the selected source directly. A required capture is never retried as a
    /// same-named lexical value when its retained inventory is missing.
    pub(super) fn materialize_context_binding(
        &mut self,
        span: Option<Span>,
        cause: OriginId,
        origin: OriginId,
        name: &str,
        source: crate::resolve::ContextBindingSource,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        use crate::resolve::ContextBindingSource;
        let (ty, kind) = match source {
            ContextBindingSource::RequiredClassCapture { lexical_binding } => {
                let captured = self
                    .class_value_by_lexical_binding(lexical_binding)
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?;
                let kind = match self.constructor_parameter_capture_read(captured) {
                    Some(read) => read,
                    None => self.class_storage_read_kind(captured, origin)?,
                };
                (captured.ty, kind)
            }
            ContextBindingSource::ProvenLocalDepth { shadow_depth, .. } => {
                let (enclosing_depth, binding) = self
                    .binding_source_at_shadow_depth(name, shadow_depth)
                    .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnknownLocal))?;
                let kind = if let Some(enclosing_depth) = enclosing_depth {
                    self.body.add_capture(FirCapture {
                        origin: cause,
                        enclosing_depth,
                        source: FirCaptureSource::Value(binding.value),
                        ty: binding.ty,
                        shared_cell: false,
                    });
                    FirExprKind::CapturedValueRead {
                        enclosing_depth,
                        source: binding.value,
                    }
                } else {
                    FirExprKind::ValueRead(binding.value)
                };
                (binding.ty, kind)
            }
        };
        let value = self.body.add_expr(FirExpr { origin, ty, kind });
        Ok(FirReceiver {
            value,
            conversion: None,
        })
    }

    fn operator_invoke_on_value(
        &mut self,
        expression: ExprId,
        receiver: FirExprId,
        arguments: &[ExprId],
        selected: ResolvedCall,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let (
            target,
            substitutions,
            dispatch_receiver,
            extension_receiver,
            context_arguments,
            vararg_index,
            parameters,
            extension_parameter,
        ) = match selected {
            ResolvedCall::Member(member) => {
                let target = self.member_call_target(expression, &member)?;
                let parameters = self.selected_call_parameters(
                    expression,
                    member.member.stable_declaration,
                    &member.member.params,
                )?;
                let vararg = self.declared_argument_vararg(
                    self.file.expr_span(expression),
                    member.member.call_sig.vararg_index,
                    member.context_args.len(),
                )?;
                (
                    target.0,
                    target.1,
                    Some(FirReceiver {
                        value: receiver,
                        conversion: None,
                    }),
                    None,
                    member.context_args,
                    vararg,
                    parameters,
                    None,
                )
            }
            ResolvedCall::Extension(extension) => {
                let target = self.extension_call_target(expression, &extension)?;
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
                (
                    target.0,
                    target.1,
                    None,
                    Some(FirReceiver {
                        value: receiver,
                        conversion: None,
                    }),
                    extension.context_args,
                    ArgumentVararg::of_source_parameters(extension.vararg_index),
                    parameters,
                    None,
                )
            }
            ref selected @ ResolvedCall::MemberExtension {
                ref dispatch_receiver,
                ref context_args,
                ..
            } => {
                let target = self.member_extension_call_target(expression, selected)?;
                let cause = self.expression_origin(expression)?;
                let dispatch_receiver = self
                    .materialize_implicit_receiver(cause, span, dispatch_receiver)?
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?;
                (
                    target.target,
                    target.substitutions,
                    Some(dispatch_receiver),
                    Some(FirReceiver {
                        value: receiver,
                        conversion: None,
                    }),
                    context_args.clone(),
                    target.argument_vararg,
                    target.parameters,
                    target.extension_parameter,
                )
            }
            ResolvedCall::TopLevel(_)
            | ResolvedCall::Companion(_)
            | ResolvedCall::LocalFunction(_) => {
                return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
            }
        };
        let arguments = self.call_arguments_with_context(
            expression,
            arguments,
            &parameters,
            context_arguments.iter().map(Option::as_ref),
            vararg_index,
        )?;
        Ok(FirExprKind::Call(FirCall {
            target,
            dispatch_receiver,
            extension_receiver,
            parameter_types: self.published_parameter_types(span, &parameters)?,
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
}
