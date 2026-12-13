//! Materialize the checker-owned substitutions for a selected FIR call.

use super::*;

pub(in crate::fir::body_check) struct CheckedTypeArgument<'a> {
    pub(in crate::fir::body_check) ordinal: usize,
    pub(in crate::fir::body_check) value: Ty,
    pub(in crate::fir::body_check) approximation: Option<Ty>,
    pub(in crate::fir::body_check) additional_bounds: &'a [Ty],
    pub(in crate::fir::body_check) reified_runtime: Option<Ty>,
}

impl<'a> CheckedTypeArgument<'a> {
    pub(in crate::fir::body_check) fn from_selected(
        generic: &'a crate::resolve::SelectedGenericCall,
        ordinal: usize,
        value: Ty,
    ) -> Self {
        Self {
            ordinal,
            value,
            approximation: generic.published_approximation(ordinal),
            additional_bounds: generic.additional_bounds(ordinal),
            reified_runtime: generic.reified_runtime(ordinal),
        }
    }
}

impl BodyFirChecker<'_> {
    pub(in crate::fir::body_check) fn call_substitutions(
        &self,
        expression: ExprId,
        declaration: DeclarationId,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        self.module_substitutions(
            self.file.expr_span(expression),
            declaration,
            self.checked_type_arguments(expression),
        )
    }

    pub(in crate::fir::body_check) fn checked_type_arguments(
        &self,
        expression: ExprId,
    ) -> impl Iterator<Item = CheckedTypeArgument<'_>> {
        let selection = self
            .operator_selection
            .as_ref()
            .filter(|selection| selection.expression == expression);
        let selected = selection
            .and_then(|selection| selection.generic.as_deref())
            .into_iter()
            .flat_map(|generic| {
                generic
                    .materialized_arguments()
                    .map(move |(ordinal, value)| {
                        CheckedTypeArgument::from_selected(generic, ordinal, value)
                    })
            });
        let ordinary = self
            .info
            .materialized_call_type_arguments(expression)
            .filter(move |_| selection.is_none())
            .map(move |(ordinal, value)| CheckedTypeArgument {
                ordinal,
                value,
                approximation: self
                    .info
                    .published_call_type_argument_approximation(expression, ordinal),
                additional_bounds: self
                    .info
                    .resolved_call_type_argument_bounds(expression, ordinal),
                reified_runtime: self
                    .info
                    .resolved_call_type_argument_reified_runtime(expression, ordinal),
            });
        selected.chain(ordinary)
    }

    pub(in crate::fir::body_check) fn module_substitutions<'a>(
        &self,
        span: Option<crate::diag::Span>,
        declaration: DeclarationId,
        arguments: impl Iterator<Item = CheckedTypeArgument<'a>>,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        arguments
            .map(|argument| {
                let CheckedTypeArgument { ordinal, .. } = argument;
                let ordinal = u32::try_from(ordinal).map_err(|_| {
                    self.failure(
                        span,
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?;
                let parameter =
                    self.index
                        .type_parameter(declaration, ordinal)
                        .ok_or_else(|| {
                            crate::trace_compiler!(
                                "fir",
                                "missing type parameter declaration={declaration:?} ordinal={ordinal} name={:?}",
                                self.index.declaration_name(declaration),
                            );
                            self.failure(
                                span,
                                BodyCheckFailureKind::MissingStableCallTarget,
                            )
                        })?;
                let header = self
                    .index
                    .type_parameter_header(parameter)
                    .ok_or_else(|| {
                        self.failure(
                            span,
                            BodyCheckFailureKind::MissingStableCallTarget,
                        )
                    })?;
                let reified = header.flags.is_reified();
                self.checked_substitution(span, parameter.into(), reified, argument)
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()
            .map(Vec::into_boxed_slice)
    }

    pub(in crate::fir::body_check) fn external_substitutions<'a>(
        &self,
        span: Option<crate::diag::Span>,
        callable: ExternalCallableId,
        reified_ordinals: &[u32],
        arguments: impl Iterator<Item = CheckedTypeArgument<'a>>,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        arguments
            .map(|argument| {
                let ordinal = u32::try_from(argument.ordinal)
                    .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
                self.checked_substitution(
                    span,
                    FirTypeParameterRef::External { callable, ordinal },
                    reified_ordinals.contains(&ordinal),
                    argument,
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Vec::into_boxed_slice)
    }

    fn checked_substitution(
        &self,
        span: Option<crate::diag::Span>,
        parameter: FirTypeParameterRef,
        reified: bool,
        argument: CheckedTypeArgument<'_>,
    ) -> Result<FirTypeSubstitution, BodyCheckFailure> {
        let resolve = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        let value = resolve(argument.value)?;
        let additional_bounds = argument
            .additional_bounds
            .iter()
            .copied()
            .map(resolve)
            .collect::<Result<Vec<_>, _>>()?
            .into_boxed_slice();
        Ok(FirTypeSubstitution {
            parameter,
            reified,
            value,
            reified_runtime: self.reified_substitution_runtime(
                reified,
                value,
                argument.reified_runtime,
            ),
            additional_bounds,
        })
    }
    pub(in crate::fir::body_check) fn operator_substitutions(
        &self,
        span: Option<crate::diag::Span>,
        callee: &FirCallTarget,
        operator: &crate::resolve::ResolvedOperatorCall,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let Some(generic) = operator.generic.as_deref() else {
            return Ok(Box::new([]));
        };
        let arguments = generic
            .materialized_arguments()
            .map(|(ordinal, value)| CheckedTypeArgument::from_selected(generic, ordinal, value));
        match callee {
            FirCallTarget::Module(callable) => {
                let declaration = self
                    .index
                    .callable(*callable)
                    .ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                    })?
                    .declaration;
                self.module_substitutions(span, declaration, arguments)
            }
            FirCallTarget::External { declaration, .. } => {
                let reified: &[u32] = match operator.call.as_ref() {
                    crate::resolve::ResolvedCall::Member(selected) => {
                        &selected.member.call_sig.reified_type_parameter_ordinals
                    }
                    crate::resolve::ResolvedCall::Extension(selected) => {
                        &selected.callable.reified_type_parameter_ordinals
                    }
                    crate::resolve::ResolvedCall::MemberExtension {
                        reified_type_parameter_ordinals,
                        ..
                    } => reified_type_parameter_ordinals,
                    _ => return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)),
                };
                self.external_substitutions(span, *declaration, reified, arguments)
            }
            _ => Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)),
        }
    }
}
