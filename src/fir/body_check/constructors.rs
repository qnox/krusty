//! Checked constructor applications and constructor body units with final semantic targets.

use super::*;
use crate::ast::{ClassDecl, CtorDelegation, Decl, DeclId, SecondaryCtor};
use crate::libraries::LibraryMember;
use crate::resolve::{
    ResolvedAnnotationConstruction, ResolvedConstructor, ResolvedContextArgument,
    ResolvedCtorDelegation, ResolvedCtorDelegationTarget,
};

struct SourceConstructorRequest<'a> {
    expression: ExprId,
    arguments: &'a [ExprId],
    owner: crate::types::TypeName,
    primary: bool,
    context_args: Vec<ResolvedContextArgument>,
    parameters: Vec<Ty>,
    stable_declaration: Option<DeclarationId>,
    outer: Option<ExprId>,
    argument_slots: Vec<usize>,
    omitted: Vec<usize>,
    vararg: Option<usize>,
}

/// Source arguments of one constructor call, the parameters they fill, and the arguments
/// already evaluated at an anonymous object's construction site.
struct ForwardedConstructorArguments<'a> {
    arguments: &'a [ExprId],
    parameters: &'a [Ty],
    argument_slots: Vec<usize>,
    omitted: Vec<usize>,
    vararg: Option<usize>,
    /// Arguments evaluated at the construction site. The constructor must not resolve names
    /// inside those source expressions.
    forwarded: &'a [ExprId],
    /// The vararg slot whose array the construction site already built.
    packed: Option<usize>,
}

struct ExternalConstructorRequest<'a> {
    expression: ExprId,
    arguments: &'a [ExprId],
    owner: crate::types::TypeName,
    outer: Option<ExprId>,
    member: LibraryMember,
    context_args: Vec<ResolvedContextArgument>,
    argument_slots: Vec<usize>,
    omitted: Vec<usize>,
    annotation: Option<ResolvedAnnotationConstruction>,
}

fn annotation_default_value(default: crate::libraries::DefaultValue) -> FirAnnotationDefaultValue {
    use crate::libraries::DefaultValue;

    match default {
        DefaultValue::Int(value) => FirAnnotationDefaultValue::Constant(FirConstant::Int(value)),
        DefaultValue::Long(value) => FirAnnotationDefaultValue::Constant(FirConstant::Long(value)),
        DefaultValue::Double(value) => {
            FirAnnotationDefaultValue::Constant(FirConstant::Double(value))
        }
        DefaultValue::Float(value) => {
            FirAnnotationDefaultValue::Constant(FirConstant::Float(value))
        }
        DefaultValue::Bool(value) => {
            FirAnnotationDefaultValue::Constant(FirConstant::Boolean(value))
        }
        DefaultValue::Char(value) => FirAnnotationDefaultValue::Constant(FirConstant::Char(value)),
        DefaultValue::Str(value) => FirAnnotationDefaultValue::Constant(FirConstant::String(value)),
        DefaultValue::Null => FirAnnotationDefaultValue::Constant(FirConstant::Null),
        DefaultValue::Object(classifier) => FirAnnotationDefaultValue::Singleton(classifier),
        DefaultValue::EnumEntry { classifier, name } => FirAnnotationDefaultValue::EnumEntry {
            classifier,
            name: name.into_boxed_str(),
        },
        DefaultValue::KClass(classifier) => FirAnnotationDefaultValue::KClass(
            crate::libraries::function_classifiers::class_literal_classifier(classifier),
        ),
        DefaultValue::Array {
            array_type,
            elements,
        } => FirAnnotationDefaultValue::Array {
            array_type,
            elements: elements.into_iter().map(annotation_default_value).collect(),
        },
        DefaultValue::Annotation {
            constructor,
            classifier,
            members,
            values,
            defaults,
            arguments,
        } => FirAnnotationDefaultValue::Annotation {
            constructor,
            classifier,
            members,
            values: values.into_iter().map(annotation_default_value).collect(),
            defaults: defaults
                .into_iter()
                .map(|default| default.map(annotation_default_value))
                .collect(),
            arguments,
        },
    }
}

impl BodyFirChecker<'_> {
    /// The type of the field an interface delegation stores `value` in: the type of the delegate
    /// expression `source`. As in kotlinc, `if`, `when`, `try`, `?:` and `!!` are resolved against
    /// the delegated `interface`, which is then their type.
    fn delegate_storage(
        &mut self,
        source: ExprId,
        value: crate::fir::FirExprId,
        interface: ResolvedTy,
    ) -> Result<ResolvedTy, CheckedBodyDriverFailure> {
        Ok(match self.file.expr(source) {
            source
                if crate::resolve::interface_delegate_calls::takes_delegated_interface_type(
                    source,
                ) =>
            {
                interface
            }
            _ => {
                self.body
                    .expr(value)
                    .ok_or(CheckedBodyDriverFailure::ParameterShapeMismatch)?
                    .ty
            }
        })
    }

    pub(super) fn constructor_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let selected = self
            .info
            .resolved_constructor(expression)
            .cloned()
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        crate::trace_compiler!(
            "fir",
            "constructor expression={expression:?} type={:?} arguments={arguments:?} selected={selected:?}",
            self.info.expr_types.get(expression.0 as usize),
        );
        match selected {
            ResolvedConstructor::Source {
                owner,
                stable_declaration,
                outer,
                primary,
                context_args,
                params,
                argument_slots,
                omitted,
                vararg,
                ..
            } => self.source_constructor_call(SourceConstructorRequest {
                expression,
                arguments,
                owner,
                primary,
                context_args,
                parameters: params,
                stable_declaration,
                outer,
                argument_slots,
                omitted,
                vararg,
            }),
            ResolvedConstructor::Plain {
                owner,
                outer,
                member,
                annotation,
                context_args,
                args,
            } => {
                let argument_slots = (0..args.len())
                    .map(|parameter| {
                        member
                            .call_sig
                            .vararg_index
                            .filter(|vararg| parameter >= *vararg)
                            .unwrap_or(parameter)
                    })
                    .collect::<Vec<_>>();
                let stable_declaration = member.stable_declaration.or_else(|| {
                    super::redeclared_members::redeclared_constructor_declaration(
                        self.index,
                        self.source.raw(),
                        owner,
                        member.constructor_declaration_params(),
                    )
                });
                crate::trace_compiler!(
                    "fir",
                    "plain constructor owner={owner} stable={:?} module_classifier={:?} external={:?}",
                    stable_declaration,
                    self.index.classifier_declaration(owner),
                    member.external_identity,
                );
                if stable_declaration.is_some()
                    || self.index.classifier_declaration(owner).is_some()
                {
                    let primary = stable_declaration
                        .and_then(|declaration| self.index.declaration_anchor(declaration))
                        .is_none_or(|anchor| anchor.sibling == 0);
                    return self.source_constructor_call(SourceConstructorRequest {
                        expression,
                        arguments: &args,
                        owner,
                        primary,
                        context_args,
                        parameters: member.params.clone(),
                        stable_declaration,
                        outer,
                        argument_slots,
                        omitted: Vec::new(),
                        vararg: member.call_sig.vararg_index,
                    });
                }
                self.external_constructor_call(ExternalConstructorRequest {
                    expression,
                    arguments: &args,
                    owner,
                    outer,
                    member,
                    context_args,
                    argument_slots,
                    omitted: Vec::new(),
                    annotation,
                })
            }
            ResolvedConstructor::PlainSlots {
                owner,
                outer,
                member,
                annotation,
                context_args,
                argument_slots,
                omitted,
            } => {
                let vararg = member.call_sig.vararg_index;
                let stable_declaration = member.stable_declaration.or_else(|| {
                    super::redeclared_members::redeclared_constructor_declaration(
                        self.index,
                        self.source.raw(),
                        owner,
                        member.constructor_declaration_params(),
                    )
                });
                crate::trace_compiler!(
                    "fir",
                    "slotted constructor owner={owner} stable={:?} module_classifier={:?} external={:?}",
                    stable_declaration,
                    self.index.classifier_declaration(owner),
                    member.external_identity,
                );
                if stable_declaration.is_some()
                    || self.index.classifier_declaration(owner).is_some()
                {
                    let primary = stable_declaration
                        .and_then(|declaration| self.index.declaration_anchor(declaration))
                        .is_none_or(|anchor| anchor.sibling == 0);
                    return self.source_constructor_call(SourceConstructorRequest {
                        expression,
                        arguments,
                        owner,
                        primary,
                        context_args,
                        parameters: member.params.clone(),
                        stable_declaration,
                        outer,
                        argument_slots,
                        omitted,
                        vararg,
                    });
                }
                self.external_constructor_call(ExternalConstructorRequest {
                    expression,
                    arguments,
                    owner,
                    outer,
                    member,
                    context_args,
                    argument_slots,
                    omitted,
                    annotation,
                })
            }
            ResolvedConstructor::Synthetic {
                owner,
                outer,
                ctor,
                annotation,
                context_args,
                argument_slots,
                omitted,
                args,
            } => self.external_constructor_call(ExternalConstructorRequest {
                expression,
                arguments: &args,
                owner,
                outer,
                member: ctor.declaration,
                context_args,
                argument_slots,
                omitted,
                annotation,
            }),
        }
    }

    fn source_constructor_call(
        &mut self,
        request: SourceConstructorRequest<'_>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let SourceConstructorRequest {
            expression,
            arguments,
            owner,
            primary,
            context_args,
            mut parameters,
            stable_declaration,
            outer,
            argument_slots,
            mut omitted,
            vararg,
        } = request;
        let context_parameter_count = u32::try_from(context_args.len())
            .map_err(|_| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?;
        if argument_slots.len() != arguments.len() {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        let mut declaration = stable_declaration
            .filter(|declaration| self.index.callable_for_declaration(*declaration).is_some())
            .or_else(|| {
                self.index
                    .constructor_declaration(owner, primary, &parameters)
            })
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::MissingStableCallTarget,
                )
            })?;
        // A zero-parameter expect annotation constructor can match an actual whose
        // members all have defaults. Publish the omissions against the realized signature.
        if parameters.is_empty() && arguments.is_empty() {
            if let Some((actual, actual_parameters)) =
                self.actual_annotation_parameters(declaration)
            {
                declaration = actual;
                parameters = actual_parameters;
                omitted = (0..parameters.len()).collect();
            }
        }
        let target = self
            .index
            .callable_for_declaration(declaration)
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::MissingStableCallTarget,
                )
            })?
            .id;
        let annotation = self.module_annotation_construction(
            self.file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            target,
            &argument_slots,
            &omitted,
        )?;
        let checked_arguments = self.checked_constructor_arguments(
            expression,
            arguments,
            &parameters,
            argument_slots,
            omitted,
            vararg,
        )?;
        let checked_arguments = self.constructor_arguments_with_context(
            expression,
            &parameters,
            &context_args,
            checked_arguments,
        )?;
        let outer_receiver = self.constructor_outer_receiver(expression, outer)?;
        let origin = self.expression_origin(expression)?;
        let capture_plan = match self.info.expr_lowers.get(&expression) {
            Some(ExprLowering::ConstructorCaptures(plan)) => Some(plan.as_ref().clone()),
            _ => None,
        };
        let external_capture_arguments = self.external_constructor_capture_arguments(
            declaration,
            origin,
            self.file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            capture_plan.as_ref(),
        )?;
        let outer_parameter =
            if outer_receiver.is_some() {
                let outer = self
                    .index
                    .classifier_declaration(owner)
                    .and_then(|declaration| self.index.enclosing_owner_classifier(declaration))
                    .ok_or_else(|| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::MissingStableCallTarget,
                        )
                    })?;
                Some(self.resolved_type(
                    self.file.expr_span(expression).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    Ty::obj_name(outer.classifier),
                )?)
            } else {
                None
            };
        Ok(FirExprKind::ConstructorCall(FirConstructorCall {
            target: FirConstructorTarget::Module {
                declaration: target,
                annotation,
            },
            context_parameter_count,
            outer_parameter,
            outer_receiver,
            external_capture_arguments,
            parameter_types: self
                .published_parameter_types(self.file.expr_span(expression), &parameters)?,
            arguments: checked_arguments,
            substitutions: self.constructor_substitutions(expression, declaration)?,
        }))
    }

    fn actual_annotation_parameters(
        &self,
        expect: DeclarationId,
    ) -> Option<(DeclarationId, Vec<Ty>)> {
        let target = self.index.actual_callable_for_expect(expect)?;
        let actual = target.declaration;
        let target = target.id;
        let parameters = &self.index.signature(actual)?.parameters;
        let defaults = self.index.annotation_constructor_defaults(target)?;
        if parameters.is_empty()
            || defaults.len() != parameters.len()
            || !parameters.iter().enumerate().all(|(ordinal, _)| {
                u32::try_from(ordinal)
                    .ok()
                    .and_then(|ordinal| self.index.callable_parameter(target, ordinal))
                    .is_some_and(|parameter| parameter.flags().has_default())
            })
        {
            return None;
        }
        Some((
            actual,
            parameters.iter().map(|parameter| parameter.get()).collect(),
        ))
    }

    fn external_constructor_call(
        &mut self,
        request: ExternalConstructorRequest<'_>,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let ExternalConstructorRequest {
            expression,
            arguments,
            owner,
            outer,
            member,
            context_args,
            argument_slots,
            omitted,
            annotation,
        } = request;
        let context_parameter_count = u32::try_from(context_args.len())
            .map_err(|_| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?;
        if argument_slots.len() != arguments.len() {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        let span = self
            .file
            .expr_span(expression)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let annotation = annotation
            .map(|annotation| {
                self.checked_annotation_construction(span, annotation, &argument_slots, &omitted)
            })
            .transpose()?
            .map(Box::new);
        let vararg = member.call_sig.vararg_index;
        let checked_arguments = self.checked_constructor_arguments(
            expression,
            arguments,
            &member.params,
            argument_slots,
            omitted,
            vararg,
        )?;
        let checked_arguments = self.constructor_arguments_with_context(
            expression,
            &member.params,
            &context_args,
            checked_arguments,
        )?;
        let parameters = member
            .params
            .iter()
            .copied()
            .map(|parameter| self.resolved_type(span, parameter))
            .collect::<Result<Vec<_>, _>>()?;
        let declared_parameters = member
            .constructor_declaration_params()
            .iter()
            .copied()
            .map(|parameter| self.resolved_type(span, parameter))
            .collect::<Result<Box<[_]>, _>>()?;
        crate::trace_compiler!(
            "fir",
            "external constructor owner={owner} parameters={:?} identity={:?}",
            member.params,
            member.external_identity,
        );
        let declaration = member.external_identity.ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStableCallTarget,
            )
        })?;
        let outer_receiver = self.constructor_outer_receiver(expression, outer)?;
        let outer_parameter = outer_receiver.and_then(|receiver| {
            self.body
                .expr(receiver.value)
                .map(|expression| expression.ty)
        });
        Ok(FirExprKind::ConstructorCall(FirConstructorCall {
            target: FirConstructorTarget::External {
                declaration,
                classifier: owner,
                parameters: parameters.clone().into_boxed_slice(),
                declared_parameters,
                annotation,
            },
            context_parameter_count,
            outer_parameter,
            outer_receiver,
            external_capture_arguments: None,
            parameter_types: parameters.into_boxed_slice(),
            arguments: checked_arguments,
            substitutions: Box::new([]),
        }))
    }

    fn checked_annotation_construction(
        &self,
        span: Span,
        annotation: ResolvedAnnotationConstruction,
        argument_slots: &[usize],
        omitted: &[usize],
    ) -> Result<FirAnnotationConstruction, BodyCheckFailure> {
        if annotation.members.len() != annotation.defaults.len() {
            return Err(self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape));
        }
        let arguments = crate::libraries::AnnotationArgumentProvenance::from_selected(
            annotation.members.len(),
            argument_slots,
            omitted,
        )
        .ok_or_else(|| self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape))?;
        let members = annotation
            .members
            .into_iter()
            .map(|(name, ty)| {
                self.resolved_type(span, crate::types::stored_value_ty(ty))
                    .map(|ty| (name.into_boxed_str(), ty))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let defaults = annotation
            .defaults
            .into_iter()
            .map(|default| default.map(annotation_default_value))
            .collect::<Vec<_>>();
        Ok(FirAnnotationConstruction {
            arguments,
            members: members.into_boxed_slice(),
            defaults: defaults.into_boxed_slice(),
        })
    }

    fn module_annotation_construction(
        &self,
        span: Span,
        target: crate::fir::CallableId,
        argument_slots: &[usize],
        omitted: &[usize],
    ) -> Result<Option<Box<FirAnnotationConstruction>>, BodyCheckFailure> {
        let callable = self.index.callable(target).ok_or_else(|| {
            self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
        })?;
        let owner = self
            .index
            .declaration_anchor(callable.declaration)
            .and_then(|anchor| anchor.owner)
            .ok_or_else(|| {
                self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
            })?;
        let is_annotation = self.index.declaration_header(owner).is_some_and(|header| {
            header
                .flags
                .has(crate::fir::DeclarationFlags::ANNOTATION_CLASS)
        });
        if !is_annotation {
            return Ok(None);
        }
        let signature = self.index.signature(callable.declaration).ok_or_else(|| {
            self.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
        })?;
        let defaults = self
            .index
            .annotation_constructor_defaults(target)
            .ok_or_else(|| self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape))?;
        if defaults.len() != signature.parameters.len() {
            return Err(self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape));
        }
        let mut members = Vec::with_capacity(signature.parameters.len());
        for (ordinal, parameter) in signature.parameters.iter().enumerate() {
            let ordinal = u32::try_from(ordinal).map_err(|_| {
                self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
            })?;
            self.index
                .callable_parameter(target, ordinal)
                .ok_or_else(|| {
                    self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                })?;
            let name = self
                .index
                .callable_parameter_name(target, ordinal)
                .ok_or_else(|| {
                    self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                })?;
            members.push((name.to_owned(), parameter.get()));
        }
        self.checked_annotation_construction(
            span,
            ResolvedAnnotationConstruction {
                members,
                defaults: defaults.to_vec(),
            },
            argument_slots,
            omitted,
        )
        .map(Box::new)
        .map(Some)
    }

    fn checked_constructor_arguments(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        parameters: &[Ty],
        argument_slots: Vec<usize>,
        omitted: Vec<usize>,
        vararg: Option<usize>,
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        let span = self
            .file
            .expr_span(expression)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        self.checked_constructor_arguments_at(
            span,
            arguments,
            parameters,
            argument_slots,
            omitted,
            vararg,
        )
    }

    fn constructor_arguments_with_context(
        &mut self,
        expression: ExprId,
        parameters: &[Ty],
        context_args: &[ResolvedContextArgument],
        explicit: Box<[FirCallArgument]>,
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        let cause = self.expression_origin(expression)?;
        self.constructor_arguments_with_context_at(
            self.file.expr_span(expression),
            cause,
            parameters,
            context_args,
            explicit,
        )
    }

    fn constructor_arguments_with_context_at(
        &mut self,
        span: Option<Span>,
        cause: OriginId,
        parameters: &[Ty],
        context_args: &[ResolvedContextArgument],
        explicit: Box<[FirCallArgument]>,
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        if context_args.is_empty() {
            return Ok(explicit);
        }
        let mut checked = context_args
            .iter()
            .enumerate()
            .map(|(parameter, argument)| {
                let receiver = self.materialize_context_argument_at(span, cause, argument)?;
                Ok(FirCallArgument::Expression {
                    parameter: u32::try_from(parameter).map_err(|_| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?,
                    value: receiver.value,
                    conversion: self.receiver_conversion_at(
                        span,
                        cause,
                        receiver,
                        parameters.get(parameter).copied(),
                    )?,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        checked.extend(explicit);
        Ok(checked.into_boxed_slice())
    }

    pub(super) fn checked_constructor_arguments_at(
        &mut self,
        span: Span,
        arguments: &[ExprId],
        parameters: &[Ty],
        argument_slots: Vec<usize>,
        omitted: Vec<usize>,
        vararg: Option<usize>,
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        self.checked_constructor_arguments_forwarding(
            span,
            ForwardedConstructorArguments {
                arguments,
                parameters,
                argument_slots,
                omitted,
                vararg,
                forwarded: &[],
                packed: None,
            },
        )
    }

    /// `forwarded` arguments are evaluated at an anonymous object's construction site. The
    /// constructor receives the value and must not resolve names inside the source expression.
    fn checked_constructor_arguments_forwarding(
        &mut self,
        span: Span,
        sources: ForwardedConstructorArguments<'_>,
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        let ForwardedConstructorArguments {
            arguments,
            parameters,
            argument_slots,
            omitted,
            vararg,
            forwarded,
            packed,
        } = sources;
        if arguments.len() != argument_slots.len() {
            return Err(self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape));
        }
        let cause = self.origins.source(self.source, span);
        let mut saw_vararg = false;
        let mut saw_packed = false;
        let mut checked_arguments = arguments
            .iter()
            .zip(argument_slots)
            .filter_map(|(argument, parameter)| {
                if packed == Some(parameter) {
                    return (!std::mem::replace(&mut saw_packed, true))
                        .then(|| self.forwarded_super_array(span, parameters, parameter, cause));
                }
                Some((|| {
                    let parameter_ty = parameters.get(parameter).copied().ok_or_else(|| {
                        self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                    })?;
                    let parameter = u32::try_from(parameter).map_err(|_| {
                        self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                    })?;
                    let forwarded = forwarded.contains(argument);
                    let value = if forwarded {
                        self.forwarded_super_argument(*argument, parameter_ty, parameter)?
                    } else {
                        self.expression(*argument)?
                    };
                    if Some(parameter as usize) != vararg {
                        let target = self.resolved_type(span, parameter_ty)?;
                        return Ok(FirCallArgument::Expression {
                            parameter,
                            value,
                            conversion: if forwarded {
                                None
                            } else {
                                self.selected_value_conversion(*argument, value, target, cause)?
                            },
                        });
                    }
                    saw_vararg = true;
                    if self
                        .info
                        .resolved_whole_array_vararg_args
                        .contains(argument)
                    {
                        let target = self.resolved_type(span, parameter_ty)?;
                        return Ok(FirCallArgument::Vararg {
                            parameter,
                            origin: cause,
                            elements: vec![FirVarargElement {
                                value,
                                spread: true,
                                conversion: self
                                    .selected_value_conversion(*argument, value, target, cause)?,
                            }]
                            .into_boxed_slice(),
                        });
                    }
                    let expected = if self.file.is_spread_arg(*argument) {
                        parameter_ty
                    } else {
                        parameter_ty.array_read_elem().ok_or_else(|| {
                            self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
                        })?
                    };
                    let target = self.resolved_type(span, expected)?;
                    Ok(FirCallArgument::Vararg {
                        parameter,
                        origin: cause,
                        elements: vec![FirVarargElement {
                            value,
                            spread: self.file.is_spread_arg(*argument),
                            conversion: self
                                .selected_value_conversion(*argument, value, target, cause)?,
                        }]
                        .into_boxed_slice(),
                    })
                })())
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        // Keep synthesized omissions in parameter order. Source arguments remain in source order,
        // but defaults and an empty vararg are declaration-owned decisions and therefore have one
        // canonical order independent of which call surface produced them (ordinary construction,
        // enum entry, or constructor delegation).
        for parameter in 0..parameters.len() {
            let parameter_id = u32::try_from(parameter).map_err(|_| {
                self.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
            })?;
            if packed == Some(parameter) {
                if !saw_packed {
                    checked_arguments
                        .push(self.forwarded_super_array(span, parameters, parameter, cause)?);
                }
            } else if vararg == Some(parameter) && !saw_vararg && !omitted.contains(&parameter) {
                checked_arguments.push(FirCallArgument::Vararg {
                    parameter: parameter_id,
                    origin: self
                        .origins
                        .synthetic(cause, SyntheticOriginKind::VarargArray),
                    elements: Box::new([]),
                });
            } else if omitted.contains(&parameter) {
                checked_arguments.push(FirCallArgument::Default {
                    parameter: parameter_id,
                    origin: self
                        .origins
                        .synthetic(cause, SyntheticOriginKind::DefaultArgument),
                });
            }
        }
        Ok(checked_arguments.into_boxed_slice())
    }

    /// The vararg parameter an anonymous object's construction site packed and forwards whole.
    fn forwarded_super_array(
        &mut self,
        span: Span,
        parameters: &[Ty],
        parameter: usize,
        cause: OriginId,
    ) -> Result<FirCallArgument, BodyCheckFailure> {
        let unsupported = BodyCheckFailureKind::UnsupportedCallShape;
        let slot =
            u32::try_from(parameter).map_err(|_| self.failure(Some(span), unsupported.clone()))?;
        let ty = parameters
            .get(parameter)
            .copied()
            .ok_or_else(|| self.failure(Some(span), unsupported))?;
        let ty = self.resolved_type(span, ty)?;
        let value = self.body.add_expr(FirExpr {
            origin: cause,
            ty,
            kind: FirExprKind::ForwardedSuperArgument { slot },
        });
        Ok(FirCallArgument::Expression {
            parameter: slot,
            value,
            conversion: None,
        })
    }

    /// A forwarded super argument contributes no names to this constructor. The node names the
    /// selected superclass parameter; source casts stay around that record.
    fn forwarded_super_argument(
        &mut self,
        argument: ExprId,
        parameter_ty: Ty,
        slot: u32,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let span = self
            .file
            .expr_span(argument)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let ty = self.resolved_type(span, parameter_ty)?;
        let origin = self.expression_origin(argument)?;
        let (core, shells) = super::local_classes::peel_super_type_operators(self.file, argument);
        self.forwarded_super_shell(argument, core, shells, slot, ty, origin)
    }

    fn forwarded_super_shell(
        &mut self,
        expression: ExprId,
        core: ExprId,
        shells: u8,
        slot: u32,
        ty: ResolvedTy,
        origin: OriginId,
    ) -> Result<FirExprId, BodyCheckFailure> {
        if shells == 0 || expression == core {
            return Ok(self.body.add_expr(FirExpr {
                origin,
                ty,
                kind: FirExprKind::ForwardedSuperArgument { slot },
            }));
        }
        match self.file.expr(expression) {
            Expr::As {
                operand,
                ty: type_ref,
                nullable,
            } => {
                let target_ty = self.info.resolved_type(type_ref).ok_or_else(|| {
                    self.failure(
                        Some(type_ref.span),
                        BodyCheckFailureKind::UnresolvedTypeSyntax,
                    )
                })?;
                let target = self.resolved_type(type_ref.span, target_ty)?;
                let operand =
                    self.forwarded_super_shell(*operand, core, shells - 1, slot, target, origin)?;
                let origin = self.expression_origin(expression)?;
                Ok(self.body.add_expr(FirExpr {
                    origin,
                    ty: target,
                    kind: FirExprKind::TypeOperation {
                        operation: if *nullable {
                            FirTypeOperation::SafeCast(Default::default())
                        } else {
                            FirTypeOperation::Cast(Default::default())
                        },
                        operand,
                        target,
                    },
                }))
            }
            Expr::NotNull { operand } => {
                let operand =
                    self.forwarded_super_shell(*operand, core, shells - 1, slot, ty, origin)?;
                let origin = self.expression_origin(expression)?;
                Ok(self.body.add_expr(FirExpr {
                    origin,
                    ty,
                    kind: FirExprKind::TypeOperation {
                        operation: FirTypeOperation::NotNullAssertion,
                        operand,
                        target: ty,
                    },
                }))
            }
            _ => Ok(self.body.add_expr(FirExpr {
                origin,
                ty,
                kind: FirExprKind::ForwardedSuperArgument { slot },
            })),
        }
    }

    fn constructor_outer_receiver(
        &mut self,
        expression: ExprId,
        outer: Option<ExprId>,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        match outer {
            Some(outer) => Ok(Some(FirReceiver {
                value: self.expression(outer)?,
                conversion: None,
            })),
            None => self.implicit_receiver(expression),
        }
    }

    fn constructor_substitutions(
        &self,
        expression: ExprId,
        constructor: DeclarationId,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let Some(owner) = self
            .index
            .declaration_anchor(constructor)
            .and_then(|anchor| anchor.owner)
        else {
            return Ok(Box::new([]));
        };
        let parameters = self.index.classifier_type_arguments(owner).ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStableCallTarget,
            )
        })?;
        if parameters.is_empty() {
            return Ok(Box::new([]));
        }
        let expression_ty = self.expression_type(expression)?.get();
        if parameters.len() != expression_ty.type_args().len() {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        parameters
            .iter()
            .copied()
            .zip(expression_ty.type_args().iter().copied())
            .map(|(parameter, value)| {
                let Some(header) = self.index.type_parameter_header(parameter) else {
                    return Err(self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStableCallTarget,
                    ));
                };
                let reified = header.flags.is_reified();
                let value = ResolvedTy::new(value).map_err(|error| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnpublishableType(error),
                    )
                })?;
                Ok(FirTypeSubstitution {
                    parameter: parameter.into(),
                    reified,
                    value,
                    reified_runtime: self.reified_substitution_runtime(reified, value, None),
                    additional_bounds: Box::new([]),
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()
            .map(Vec::into_boxed_slice)
    }
}

fn class_at_stable_anchor(file: &File, range: Span) -> Option<(DeclId, &ClassDecl)> {
    file.decl_arena
        .iter()
        .enumerate()
        .find_map(|(raw, declaration)| match declaration {
            Decl::Class(class) if class.span == range => {
                Some((DeclId(u32::try_from(raw).ok()?), class))
            }
            Decl::Class(_) | Decl::Fun(_) | Decl::Property(_) => None,
        })
}

fn stable_constructor_callable(
    owner: DeclarationId,
    sibling: u32,
    index: &ResolvedModuleIndex,
) -> Option<ResolvedCallableHeader> {
    (0..index.declaration_count()).find_map(|raw| {
        let declaration = DeclarationId::from_raw(u32::try_from(raw).ok()?);
        let anchor = index.declaration_anchor(declaration)?;
        (anchor.owner == Some(owner)
            && anchor.kind == DeclarationKind::Constructor
            && anchor.sibling == sibling)
            .then(|| index.callable_for_declaration(declaration))?
    })
}

fn secondary_source_arguments(constructor: &SecondaryCtor) -> &[ExprId] {
    match &constructor.delegation {
        CtorDelegation::This(call) | CtorDelegation::Super(call) => &call.args,
        CtorDelegation::None => &[],
    }
}

fn checked_delegation_target(
    checker: &BodyFirChecker<'_>,
    class: DeclarationId,
    span: Span,
    target: &ResolvedCtorDelegationTarget,
) -> Result<FirConstructorTarget, BodyCheckFailure> {
    match target {
        ResolvedCtorDelegationTarget::ThisPrimary { .. } => {
            stable_constructor_callable(class, 0, checker.index)
                .map(|callable| FirConstructorTarget::Module {
                    declaration: callable.id,
                    annotation: None,
                })
                .ok_or_else(|| {
                    checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                })
        }
        ResolvedCtorDelegationTarget::ThisSecondary { index, .. } => {
            let sibling = u32::try_from(index + 1).map_err(|_| {
                checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
            })?;
            stable_constructor_callable(class, sibling, checker.index)
                .map(|callable| FirConstructorTarget::Module {
                    declaration: callable.id,
                    annotation: None,
                })
                .ok_or_else(|| {
                    checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                })
        }
        ResolvedCtorDelegationTarget::Super {
            owner,
            params,
            declaration_params,
            implicit_outer: _,
            stable_declaration,
            external_identity,
        } => {
            if let Some(declaration) = stable_declaration {
                return checker
                    .index
                    .callable_for_declaration(*declaration)
                    .map(|callable| FirConstructorTarget::Module {
                        declaration: callable.id,
                        annotation: None,
                    })
                    .ok_or_else(|| {
                        checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                    });
            }
            if external_identity.is_none() {
                return checker
                    .index
                    .unique_constructor_declaration(*owner, declaration_params)
                    .and_then(|declaration| checker.index.callable_for_declaration(declaration))
                    .map(|callable| FirConstructorTarget::Module {
                        declaration: callable.id,
                        annotation: None,
                    })
                    .ok_or_else(|| {
                        checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                    });
            }
            if let Some(callable) = super::redeclared_members::redeclared_constructor(
                checker.index,
                checker.source.raw(),
                *owner,
                declaration_params,
            ) {
                return Ok(FirConstructorTarget::Module {
                    declaration: callable,
                    annotation: None,
                });
            }
            let resolved = |types: &[Ty]| {
                types
                    .iter()
                    .copied()
                    .map(|parameter| checker.resolved_type(span, parameter))
                    .collect::<Result<Box<[_]>, _>>()
            };
            Ok(FirConstructorTarget::External {
                declaration: external_identity.ok_or_else(|| {
                    checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                })?,
                classifier: *owner,
                parameters: resolved(params)?,
                declared_parameters: resolved(declaration_params)?,
                annotation: None,
            })
        }
    }
}

fn add_constructor_delegation(
    checker: &mut BodyFirChecker<'_>,
    class: DeclarationId,
    transient: Option<DeclId>,
    span: Span,
    arguments: &[ExprId],
    resolved: &ResolvedCtorDelegation,
) -> Result<(), BodyCheckFailure> {
    if arguments.len() != resolved.argument_slots.len()
        || arguments.len() != resolved.argument_types.len()
    {
        return Err(checker.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape));
    }
    let target = checked_delegation_target(checker, class, span, &resolved.target)?;
    let origin = checker.origins.source(checker.source, span);
    let previous_capture_access =
        std::mem::replace(&mut checker.constructor_prefix_capture_access, true);
    let checked_sources = (|| {
        // Arguments the resolver recorded as construction-site forwards name that parameter.
        // Everything else, including ordinary local-class super arguments and lexical captures,
        // is checked here as the real expression.
        let anonymous = checker
            .index
            .declaration_header(class)
            .is_some_and(|header| {
                header
                    .flags
                    .has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT)
            });
        let forwarded = if anonymous {
            transient
                .and_then(|transient| {
                    checker
                        .info
                        .anonymous_forwarded_super_arguments
                        .get(&transient)
                        .cloned()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let packed = transient.filter(|_| anonymous).and_then(|transient| {
            matches!(checker.file.decl(transient), Decl::Class(_))
                .then(|| resolved.packed_vararg())
                .flatten()
        });
        let arguments = checker.checked_constructor_arguments_forwarding(
            span,
            ForwardedConstructorArguments {
                arguments,
                parameters: resolved.target.params(),
                argument_slots: resolved.argument_slots.clone(),
                omitted: resolved.omitted.clone(),
                vararg: resolved.vararg,
                forwarded: &forwarded,
                packed,
            },
        )?;
        let arguments = checker.constructor_arguments_with_context_at(
            Some(span),
            origin,
            resolved.target.params(),
            &resolved.context_args,
            arguments,
        )?;
        let outer_receiver = resolved
            .outer_receiver
            .as_ref()
            .map(|selected| {
                checker.materialize_constructor_prefix_receiver(origin, Some(span), selected)
            })
            .transpose()?
            .flatten();
        let external_capture_arguments = match (&resolved.target, &target) {
            (
                ResolvedCtorDelegationTarget::Super { .. },
                FirConstructorTarget::Module { declaration, .. },
            ) => {
                let declaration = checker
                    .index
                    .callable(*declaration)
                    .ok_or_else(|| {
                        checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                    })?
                    .declaration;
                let owner = checker
                    .index
                    .enclosing_classifier(declaration)
                    .ok_or_else(|| {
                        checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget)
                    })?
                    .declaration;
                if checker.index.owns_local_capture_environment(owner) {
                    if !checker.session.class_bodies.contains_key(&owner) {
                        return Err(checker
                            .failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget));
                    }
                    Some(
                        checker
                            .external_constructor_capture_arguments(
                                declaration,
                                origin,
                                span,
                                resolved.capture_plan.as_ref(),
                            )?
                            .unwrap_or_default(),
                    )
                } else {
                    None
                }
            }
            _ => None,
        };
        Ok::<_, BodyCheckFailure>((arguments, outer_receiver, external_capture_arguments))
    })();
    checker.constructor_prefix_capture_access = previous_capture_access;
    let (checked_arguments, outer_receiver, external_capture_arguments) = checked_sources?;
    if resolved.outer_receiver.is_some() != outer_receiver.is_some() {
        return Err(checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget));
    }
    let outer_parameter = match &resolved.target {
        ResolvedCtorDelegationTarget::Super {
            implicit_outer: Some(outer),
            ..
        } => Some(checker.resolved_type(span, Ty::obj_name(*outer))?),
        ResolvedCtorDelegationTarget::ThisPrimary { .. }
        | ResolvedCtorDelegationTarget::ThisSecondary { .. }
        | ResolvedCtorDelegationTarget::Super {
            implicit_outer: None,
            ..
        } => None,
    };
    if outer_parameter.is_some() != outer_receiver.is_some() {
        return Err(checker.failure(Some(span), BodyCheckFailureKind::MissingStableCallTarget));
    }
    let statement = checker.body.add_statement(FirStatement {
        origin,
        kind: FirStatementKind::ConstructorDelegation(FirConstructorCall {
            target,
            context_parameter_count: u32::try_from(resolved.context_args.len()).map_err(|_| {
                checker.failure(Some(span), BodyCheckFailureKind::UnsupportedCallShape)
            })?,
            outer_parameter,
            outer_receiver,
            external_capture_arguments,
            parameter_types: checker
                .published_parameter_types(Some(span), resolved.target.params())?,
            arguments: checked_arguments,
            substitutions: Box::new([]),
        }),
    });
    checker.body.push_root(statement);
    Ok(())
}

fn checked_constructor_parameters<'a>(
    names: impl IntoIterator<
        Item = (
            &'a str,
            Span,
            Option<ExprId>,
            crate::types::ContextParameterKind,
        ),
    >,
    semantic_types: &[ResolvedTy],
) -> Result<(Vec<CheckedBodyParameter<'a>>, Vec<CheckedBodyDefault>), CheckedBodyDriverFailure> {
    let source = names.into_iter().collect::<Vec<_>>();
    if source.len() != semantic_types.len() {
        return Err(CheckedBodyDriverFailure::ParameterShapeMismatch);
    }
    let parameters = source
        .iter()
        .zip(semantic_types.iter().copied())
        .map(|((name, span, _, context_kind), ty)| CheckedBodyParameter {
            name,
            ty,
            span: *span,
            context_kind: *context_kind,
            inline_modifier: crate::types::InlineParameterModifier::None,
            name_binding: super::CheckedBodyParameterNameBinding::Lexical,
        })
        .collect::<Vec<_>>();
    let defaults = source
        .iter()
        .enumerate()
        .filter_map(|(parameter, (_, _, value, _))| value.map(|expression| (parameter, expression)))
        .map(|(parameter, expression)| {
            Ok(CheckedBodyDefault {
                parameter: u32::try_from(parameter)
                    .map_err(|_| CheckedBodyDriverFailure::ParameterShapeMismatch)?,
                expression,
            })
        })
        .collect::<Result<Vec<_>, CheckedBodyDriverFailure>>()?;
    Ok((parameters, defaults))
}

pub(super) fn check_and_dispatch_signature_constructor_defaults(
    unit: BodyCheckUnit<'_>,
    work: DefaultArgumentProvider,
    active: &ActiveSourceDeclarations,
    origins: &mut OriginStore,
    ordinary_sink: &mut impl CheckedBodySink,
    session: &mut BodyCheckSession,
) -> Result<(), CheckedBodyDriverFailure> {
    let BodyCheckUnit {
        file,
        source,
        index,
        ..
    } = unit;
    let provider = index
        .declaration_anchor(work.provider)
        .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
    if provider.source != source || provider.kind != DeclarationKind::Constructor {
        return Err(CheckedBodyDriverFailure::SourceMismatch);
    }
    let (_, class, secondary) = active
        .constructor(file, work.provider)
        .ok_or(CheckedBodyDriverFailure::MissingBody)?;
    let signature = index
        .signature(work.target)
        .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
    let callable = index
        .callable_for_declaration(work.target)
        .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
    let context_count = usize::try_from(callable.shape.context_parameter_count)
        .map_err(|_| CheckedBodyDriverFailure::ParameterShapeMismatch)?;
    let context_receivers = signature
        .parameters
        .get(..context_count)
        .ok_or(CheckedBodyDriverFailure::ParameterShapeMismatch)?;
    let context_source = class.context_params.iter().map(|parameter| {
        (
            parameter.name.as_str(),
            parameter.ty.span,
            parameter.default,
            parameter.context_kind,
        )
    });
    let (parameters, mut defaults, span) = if let Some(constructor) = secondary {
        let (parameters, defaults) = checked_constructor_parameters(
            context_source.chain(constructor.params.iter().map(|parameter| {
                (
                    parameter.name.as_str(),
                    parameter.ty.span,
                    parameter.default,
                    crate::types::ContextParameterKind::None,
                )
            })),
            &signature.parameters,
        )?;
        (parameters, defaults, constructor.span)
    } else {
        let (parameters, defaults) = checked_constructor_parameters(
            context_source
                .clone()
                .chain(class.props.iter().map(|parameter| {
                    (
                        parameter.name.as_str(),
                        parameter.span,
                        parameter.default,
                        crate::types::ContextParameterKind::None,
                    )
                })),
            &signature.parameters,
        )?;
        (parameters, defaults, class.span)
    };
    let value_parameter_count = signature
        .parameters
        .len()
        .checked_sub(context_count)
        .ok_or(CheckedBodyDriverFailure::ParameterShapeMismatch)?;
    if work.parameters.len() != value_parameter_count {
        return Err(CheckedBodyDriverFailure::ParameterShapeMismatch);
    }
    defaults.retain(|default| {
        usize::try_from(default.parameter)
            .ok()
            .and_then(|parameter| parameter.checked_sub(context_count))
            .and_then(|parameter| work.parameters.get(parameter))
            .copied()
            .unwrap_or(false)
    });
    if defaults.is_empty() {
        return Err(CheckedBodyDriverFailure::MissingBody);
    }
    let owner = BodyOwnerId::from_raw(work.target.raw());
    let mut checker = BodyFirChecker::new(unit, owner, span, origins, session);
    checker.constructor_prefix_capture_access = true;
    checker
        .bind_signature_constructor_capture_prefix(active, work.target, span)
        .map_err(CheckedBodyDriverFailure::Check)?;
    bind_parameters_and_check_defaults(
        &mut checker,
        &parameters,
        &defaults,
        CheckedBodyReceiverShape {
            context_receivers,
            extension_receiver: None,
        },
    )
    .map_err(CheckedBodyDriverFailure::Check)?;
    // The default expressions carry their source lines, as a function's defaults do: a value
    // class's `constructor-impl$default` maps each masked fill to its expression's line.
    checker
        .body
        .attach_debug_lines(source, file, checker.origins);
    checker.body.set_default_fragment();
    ordinary_sink.accept(owner, checker.body);
    Ok(())
}

/// The source a constructor body is checked against: the transiently parsed file, its semantic
/// tables, and the stable declarations it belongs to.
pub(super) struct ConstructorBodySource<'a> {
    pub(super) file: &'a File,
    pub(super) info: &'a TypeInfo,
    pub(super) source: SourceFileId,
    pub(super) index: &'a ResolvedModuleIndex,
    pub(super) active: Option<&'a ActiveSourceDeclarations>,
}

pub(super) fn check_and_dispatch_constructor_body(
    constructor_source: ConstructorBodySource<'_>,
    work: BodyWorkItem,
    origins: &mut OriginStore,
    ordinary_sink: &mut impl CheckedBodySink,
    session: &mut BodyCheckSession,
) -> Result<(), CheckedBodyDriverFailure> {
    let ConstructorBodySource {
        file,
        info,
        source,
        index,
        active,
    } = constructor_source;
    let anchor = index
        .declaration_anchor(work.declaration)
        .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
    if anchor.source != source {
        return Err(CheckedBodyDriverFailure::SourceMismatch);
    }
    let class_declaration = anchor
        .owner
        .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
    let (transient_class, class, active_secondary) = match active {
        Some(active) => active
            .constructor(file, work.declaration)
            .ok_or(CheckedBodyDriverFailure::MissingBody)?,
        None => {
            index
                .declaration_anchor(class_declaration)
                .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
            let range = index
                .declaration_range(class_declaration)
                .ok_or(CheckedBodyDriverFailure::MissingBody)?;
            let (transient_class, class) =
                class_at_stable_anchor(file, range).ok_or(CheckedBodyDriverFailure::MissingBody)?;
            (transient_class, class, None)
        }
    };
    if anchor.sibling == 0 {
        let signature = index
            .signature(work.declaration)
            .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
        let callable = index
            .callable_for_declaration(work.declaration)
            .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
        let context_count = callable.shape.context_parameter_count as usize;
        let context_receivers = signature
            .parameters
            .get(..context_count)
            .ok_or(CheckedBodyDriverFailure::ParameterShapeMismatch)?;
        let (parameters, _defaults) = checked_constructor_parameters(
            (0..signature.parameters.len()).map(|ordinal| {
                let context = (ordinal < context_count)
                    .then(|| class.context_params.get(ordinal))
                    .flatten();
                let source = ordinal
                    .checked_sub(context_count)
                    .and_then(|ordinal| class.props.get(ordinal));
                (
                    index
                        .callable_parameter_name(callable.id, ordinal as u32)
                        .expect("a resolved constructor parameter has a stable name"),
                    context.map_or_else(
                        || source.map_or(class.span, |parameter| parameter.span),
                        |parameter| parameter.ty.span,
                    ),
                    source.and_then(|parameter| parameter.default),
                    context.map_or(crate::types::ContextParameterKind::None, |parameter| {
                        parameter.context_kind
                    }),
                )
            }),
            &signature.parameters,
        )?;
        let mut checker = BodyFirChecker::new(
            BodyCheckUnit {
                file,
                info,
                source,
                index,
            },
            work.owner,
            class.span,
            origins,
            session,
        );
        bind_parameters_and_check_defaults(
            &mut checker,
            &parameters,
            &[],
            CheckedBodyReceiverShape {
                context_receivers,
                extension_receiver: None,
            },
        )
        .map_err(CheckedBodyDriverFailure::Check)?;
        if let Some(resolved) = info.resolved_primary_ctor_delegation(transient_class) {
            add_constructor_delegation(
                &mut checker,
                class_declaration,
                Some(transient_class),
                class.span,
                &class.base_args,
                resolved,
            )
            .map_err(CheckedBodyDriverFailure::Check)?;
        } else if class.base_class.is_some() {
            return Err(CheckedBodyDriverFailure::MissingCallable);
        }
        let classifier = index
            .classifier_header(class_declaration)
            .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
        if classifier.interface_delegations.len() != class.interface_delegations.len() {
            return Err(CheckedBodyDriverFailure::ParameterShapeMismatch);
        }
        for (ordinal, (delegation, resolved)) in class
            .interface_delegations
            .iter()
            .zip(classifier.interface_delegations.iter())
            .enumerate()
        {
            let members = info
                .interface_delegate_calls
                .get(&delegation.value)
                .and_then(crate::resolve::CheckedInterfaceDelegate::selected)
                .map(Box::from)
                .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
            checker
                .body
                .add_interface_delegate_calls(crate::fir::FirInterfaceDelegateCalls {
                    classifier: class_declaration,
                    delegation: u32::try_from(ordinal)
                        .map_err(|_| CheckedBodyDriverFailure::ParameterShapeMismatch)?,
                    members,
                });
            match resolved.source {
                crate::fir::ResolvedInterfaceDelegateSource::ConstructorParameter(_)
                | crate::fir::ResolvedInterfaceDelegateSource::ConstructorProperty(_) => {}
                crate::fir::ResolvedInterfaceDelegateSource::ConstructorBodyInitializer => {
                    // The delegate is evaluated by this constructor, where a captured value
                    // is its parameter.
                    let previous_capture_access =
                        std::mem::replace(&mut checker.constructor_prefix_capture_access, true);
                    // Its receivers are those the resolver placed in this constructor.
                    checker
                        .construction_site_receiver_frames
                        .push(transient_class);
                    let value =
                        checker.value_at_coerced_boundary(delegation.value, resolved.interface);
                    checker
                        .construction_site_receiver_frames
                        .pop()
                        .expect("interface delegate receiver frame");
                    checker.constructor_prefix_capture_access = previous_capture_access;
                    let value = value.map_err(CheckedBodyDriverFailure::Check)?;
                    let origin = checker
                        .expression_origin(delegation.value)
                        .map_err(CheckedBodyDriverFailure::Check)?;
                    let storage =
                        checker.delegate_storage(delegation.value, value, resolved.interface)?;
                    let statement = checker.body.add_statement(FirStatement {
                        origin,
                        kind: FirStatementKind::InterfaceDelegationInitializer {
                            classifier: class_declaration,
                            delegation: u32::try_from(ordinal)
                                .map_err(|_| CheckedBodyDriverFailure::ParameterShapeMismatch)?,
                            value,
                            storage,
                        },
                    });
                    checker.body.push_root(statement);
                }
            }
        }
        // The delegation's operands carry their source lines, as a secondary constructor's do.
        checker
            .body
            .attach_debug_lines(source, file, checker.origins);
        ordinary_sink.accept(work.owner, checker.body);
        return Ok(());
    }
    let secondary_index = usize::try_from(anchor.sibling - 1)
        .map_err(|_| CheckedBodyDriverFailure::ParameterShapeMismatch)?;
    let constructor = active_secondary
        .or_else(|| class.secondary_ctors.get(secondary_index))
        .ok_or(CheckedBodyDriverFailure::MissingBody)?;
    if active.is_none() && Some(constructor.span) != index.declaration_range(work.declaration) {
        return Err(CheckedBodyDriverFailure::BodyRangeMismatch);
    }
    let signature = index
        .signature(work.declaration)
        .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
    let callable = index
        .callable_for_declaration(work.declaration)
        .ok_or(CheckedBodyDriverFailure::MissingCallable)?;
    let context_count = callable.shape.context_parameter_count as usize;
    let context_receivers = signature
        .parameters
        .get(..context_count)
        .ok_or(CheckedBodyDriverFailure::ParameterShapeMismatch)?;
    let (parameters, _defaults) = checked_constructor_parameters(
        class
            .context_params
            .iter()
            .map(|parameter| {
                (
                    parameter.name.as_str(),
                    parameter.ty.span,
                    parameter.default,
                    parameter.context_kind,
                )
            })
            .chain(constructor.params.iter().map(|parameter| {
                (
                    parameter.name.as_str(),
                    parameter.ty.span,
                    parameter.default,
                    crate::types::ContextParameterKind::None,
                )
            })),
        &signature.parameters,
    )?;
    let mut checker = BodyFirChecker::new(
        BodyCheckUnit {
            file,
            info,
            source,
            index,
        },
        work.owner,
        constructor.span,
        origins,
        session,
    );
    bind_parameters_and_check_defaults(
        &mut checker,
        &parameters,
        &[],
        CheckedBodyReceiverShape {
            context_receivers,
            extension_receiver: None,
        },
    )
    .map_err(CheckedBodyDriverFailure::Check)?;
    match info.resolved_ctor_delegation(transient_class, secondary_index) {
        Some(resolved) => add_constructor_delegation(
            &mut checker,
            class_declaration,
            None,
            constructor.span,
            secondary_source_arguments(constructor),
            resolved,
        )
        .map_err(CheckedBodyDriverFailure::Check)?,
        None if class.is_enum() && matches!(&constructor.delegation, CtorDelegation::None) => {
            // Enum name/ordinal forwarding is compiler-supplied representation with no source
            // argument or overload decision. The target backend owns that implicit physical call.
        }
        None => return Err(CheckedBodyDriverFailure::MissingCallable),
    }
    if let Some(root) = constructor.body {
        let expression = checker
            .expression(root)
            .map_err(CheckedBodyDriverFailure::Check)?;
        let origin = checker
            .expression_origin(root)
            .map_err(CheckedBodyDriverFailure::Check)?;
        let statement = checker.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(expression),
        });
        checker.body.push_root(statement);
    }
    // A secondary constructor's body statements carry their source lines, as a function body's do.
    checker
        .body
        .attach_debug_lines(source, file, checker.origins);
    ordinary_sink.accept(work.owner, checker.body);
    Ok(())
}
