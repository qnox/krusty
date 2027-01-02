//! Final source-argument mapping for already selected calls.

use super::*;

#[cfg(test)]
#[path = "numeric_class_tests.rs"]
mod numeric_class_tests;
#[cfg(test)]
#[path = "vararg_default_tests.rs"]
mod vararg_default_tests;
use crate::resolve::ResolvedContextArgument;

/// What a platform-value check names: the producer's description, and the Kotlin property whose
/// read it is when the description depends on how the read is realized.
struct PlatformValueName {
    message: Box<str>,
    kotlin_property: Option<Box<str>>,
}

impl PlatformValueName {
    fn of_property(
        property: &str,
        message: String,
        producer: crate::libraries::PropertyProducer,
    ) -> Self {
        Self {
            message: message.into(),
            kotlin_property: (producer == crate::libraries::PropertyProducer::KotlinAccessor)
                .then(|| property.into()),
        }
    }
}

/// Name kotlinc puts in `checkNotNullExpressionValue` for one property read.
fn property_platform_check_name(
    property: &str,
    getter_name: Option<&str>,
    producer: crate::libraries::PropertyProducer,
) -> String {
    producer.platform_check_name(property, getter_name)
}

#[cfg(test)]
thread_local! {
    static OMIT_RECORDED_SAM_PUBLICATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While this guard is alive, a recorded fun-interface conversion does not materialize.
///
/// Production cannot build that mismatch today — the same map was just checked — so the
/// regression arms it explicitly.
#[cfg(test)]
pub(super) struct OmitRecordedSamPublication;

#[cfg(test)]
impl OmitRecordedSamPublication {
    pub(super) fn arm() -> Self {
        OMIT_RECORDED_SAM_PUBLICATION.with(|flag| flag.set(true));
        Self
    }
}

#[cfg(test)]
impl Drop for OmitRecordedSamPublication {
    fn drop(&mut self) {
        OMIT_RECORDED_SAM_PUBLICATION.with(|flag| flag.set(false));
    }
}

/// The expression a block chain actually yields. A recorded SAM conversion names that lambda, not
/// the block written around it.
fn sam_conversion_producer(file: &crate::ast::File, mut expression: ExprId) -> ExprId {
    while let Expr::Block {
        trailing: Some(trailing),
        ..
    } = file.expr(expression)
    {
        expression = *trailing;
    }
    expression
}

/// The selected parameters one source call's arguments are checked against: their types, the
/// leading parameters no source argument names, and the vararg parameter, if any.
#[derive(Clone, Copy)]
struct SourceCallParameters<'a> {
    types: &'a [Ty],
    offset: usize,
    vararg_index: Option<usize>,
}

impl BodyFirChecker<'_> {
    /// Whether an exact-Unit expression is an effect that still needs the language-level singleton
    /// at a value boundary. Stored reads and `Unit` itself already produce that value; calls,
    /// function-value invocations, and Unit `when`/`try` use their statement-valued Unit
    /// convention. (A Unit `if` converts each branch instead.) This decision is published as a
    /// FIR conversion so common lowering never reconstructs it from call or storage identities.
    pub(super) fn unit_effect_requires_value(&self, value: FirExprId) -> bool {
        let Some(expression) = self.body.expr(value) else {
            return false;
        };
        if expression.ty.get().canonical_semantic() != Ty::Unit {
            return false;
        }
        match &expression.kind {
            FirExprKind::Call(_)
            | FirExprKind::LocalCall { .. }
            | FirExprKind::FunctionInvoke { .. }
            | FirExprKind::When { .. }
            | FirExprKind::Try { .. } => true,
            FirExprKind::ClassStorageSharedWrite { .. }
            | FirExprKind::ClassStorageCaptureSharedWrite { .. }
            | FirExprKind::ConstructorCaptureSharedWrite { .. }
            | FirExprKind::CapturedClassStorageSharedWrite { .. }
            | FirExprKind::CapturedValueWrite { .. }
            | FirExprKind::ValueWrite { .. }
            | FirExprKind::PropertyWrite { .. }
            | FirExprKind::BackingFieldWrite { .. } => true,
            FirExprKind::Block {
                result: Some(result),
                ..
            } => self.unit_effect_requires_value(*result),
            FirExprKind::Block { result: None, .. } => true,
            FirExprKind::ImplicitConversion { conversion, .. }
                if matches!(conversion.kind, FirConversionKind::CoerceToUnit) =>
            {
                false
            }
            _ => false,
        }
    }

    pub(super) fn published_parameter_types(
        &self,
        span: Option<crate::diag::Span>,
        parameters: &[Ty],
    ) -> Result<Box<[ResolvedTy]>, BodyCheckFailure> {
        parameters
            .iter()
            .copied()
            .map(|parameter| {
                ResolvedTy::new(parameter.approximate_lambda_captures()).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Vec::into_boxed_slice)
    }

    /// Return the call-site-specialized semantic parameter list for one selected declaration.
    ///
    /// Resolver selection records inferred/explicit type arguments separately from the declaration
    /// signature. Checked FIR must join those facts before publishing argument conversions: using a
    /// probe-time parameter here can, for example, leave `identity<Long>(value = 1)` with an `Int`
    /// context slot even though the selected declaration slot is `Long`.
    pub(super) fn selected_call_parameters(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        fallback: &[Ty],
    ) -> Result<Vec<Ty>, BodyCheckFailure> {
        let Some(declaration) = declaration else {
            return Ok(fallback.to_vec());
        };
        let signature = self.index.signature(declaration).ok_or_else(|| {
            crate::trace_compiler!(
                "fir",
                "missing call signature declaration={declaration:?} name={:?}",
                self.index.declaration_name(declaration),
            );
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStableCallTarget,
            )
        })?;
        let mut substitutions = HashMap::default();
        let mut approximations = HashMap::default();
        for super::calls::substitutions::CheckedTypeArgument {
            ordinal,
            value,
            approximation,
            ..
        } in self.checked_type_arguments(expression)
        {
            let ordinal = u32::try_from(ordinal).map_err(|_| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
            let parameter = self
                .index
                .type_parameter(declaration, ordinal)
                .ok_or_else(|| {
                    crate::trace_compiler!(
                        "fir",
                        "missing parameter specialization declaration={declaration:?} ordinal={ordinal}",
                    );
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStableCallTarget,
                    )
                })?;
            let name = self
                .index
                .type_parameter_semantic_name(parameter)
                .ok_or_else(|| {
                    crate::trace_compiler!(
                        "fir",
                        "missing parameter semantic name declaration={declaration:?} ordinal={ordinal}",
                    );
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStableCallTarget,
                    )
                })?;
            substitutions.insert(name.to_owned(), value);
            if let Some(approximation) = approximation {
                approximations.insert(name.to_owned(), approximation);
            }
        }
        if signature.parameters.len() != fallback.len() {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            ));
        }
        // `fallback` is the resolver's selected member shape and therefore already contains
        // substitutions contributed by the dispatch receiver (`Box<Int>.set(..., T)` → `Int`).
        // Callable type arguments are recorded separately, so apply those on top. Starting again
        // from the declaration signature here discarded the receiver substitution and forced
        // lowering to reconstruct it from syntax/receiver types.
        // A slot inferred to an intersection publishes its approximation wherever the declaration
        // names that slot's type parameter.
        Ok(fallback
            .iter()
            .copied()
            .zip(signature.parameters.iter())
            .map(|(parameter, declared)| {
                let parameter =
                    crate::symbol_resolver::ty_subst_keep_unbound(parameter, &substitutions);
                crate::types::ty_replace_formals_along(declared.get(), parameter, &|name| {
                    approximations.get(name).copied()
                })
            })
            .collect())
    }

    pub(super) fn call_arguments(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        parameters: &[Ty],
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        self.call_arguments_from(expression, arguments, parameters, 0, None)
    }

    pub(super) fn with_operator_selection<T>(
        &mut self,
        expression: ExprId,
        selection: Option<&crate::resolve::ResolvedOperatorCall>,
        check: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let Some(selection) = selection else {
            return check(self);
        };
        let prior = self.operator_selection.replace(CheckedOperatorSelection {
            expression,
            generic: selection.generic.clone(),
            arguments: selection.arguments.clone(),
        });
        let result = check(self);
        self.operator_selection = prior;
        result
    }

    fn selected_argument_commitment(
        &self,
        expression: ExprId,
    ) -> Option<&crate::resolve::SelectedArgumentCommitment> {
        match &self.operator_selection {
            Some(selection) if selection.expression == expression => selection.arguments.as_deref(),
            _ => self.info.resolved_call_arg_slots.get(&expression),
        }
    }

    pub(super) fn call_arguments_from(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        parameters: &[Ty],
        parameter_offset: usize,
        vararg: Option<ArgumentVararg>,
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        let vararg_index = vararg.map(ArgumentVararg::index);
        let cause = self.expression_origin(expression)?;
        let Some(slots) = self.selected_argument_commitment(expression).cloned() else {
            return arguments
                .iter()
                .enumerate()
                .map(|(source, argument)| {
                    let parameter = vararg_index
                        .filter(|vararg| source >= *vararg)
                        .unwrap_or(source);
                    self.checked_source_call_argument(
                        expression,
                        cause,
                        *argument,
                        parameter,
                        SourceCallParameters {
                            types: parameters,
                            offset: parameter_offset,
                            vararg_index,
                        },
                    )
                })
                .collect::<Result<Vec<_>, BodyCheckFailure>>()
                .map(Vec::into_boxed_slice);
        };
        let mut checked = Vec::with_capacity(arguments.len().max(slots.len()));
        let mut saw_vararg = false;
        for argument in arguments {
            let parameter = match slots.iter().position(|slot| *slot == Some(*argument)) {
                Some(parameter) => parameter,
                None => vararg_index.ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?,
            };
            saw_vararg |= vararg_index == Some(parameter);
            checked.push(self.checked_source_call_argument(
                expression,
                cause,
                *argument,
                parameter,
                SourceCallParameters {
                    types: parameters,
                    offset: parameter_offset,
                    vararg_index,
                },
            )?);
        }
        if let Some(parameter) = vararg_index.filter(|_| !saw_vararg) {
            checked.push(self.omitted_vararg_argument(
                expression,
                cause,
                parameter,
                parameter_offset,
            )?);
        }
        for (parameter, slot) in slots.iter().enumerate() {
            if slot.is_none() && vararg_index != Some(parameter) {
                let ordinal =
                    self.call_parameter_ordinal(expression, parameter, parameter_offset)?;
                // A dependency default the provider states as a CONSTANT is passed as an ordinary
                // argument rather than left for a default-call ABI to fill. It is the same value
                // either way — a constant has no side effects and depends on no other argument —
                // and this form needs no `$default` symbol, which is what a klib cannot name.
                if let Some(value) = self.library_default_literal(
                    expression,
                    parameter,
                    parameters,
                    parameter_offset,
                )? {
                    checked.push(FirCallArgument::Expression {
                        parameter: ordinal,
                        value,
                        conversion: None,
                    });
                    continue;
                }
                checked.push(FirCallArgument::Default {
                    parameter: ordinal,
                    origin: self
                        .origins
                        .synthetic(cause, SyntheticOriginKind::DefaultArgument),
                });
            }
        }
        Ok(checked.into_boxed_slice())
    }

    /// The checked constant a dependency default resolves to at this call site, when the provider
    /// stated one.
    ///
    /// Its type is the PARAMETER's, not the literal's own: `message: String? = null` passes a
    /// `null` typed `String?`, and an `Int` default filling a `Long` parameter is already ruled out
    /// by the fit check resolution made before recording it.
    fn library_default_literal(
        &mut self,
        expression: ExprId,
        parameter: usize,
        parameters: &[Ty],
        parameter_offset: usize,
    ) -> Result<Option<FirExprId>, BodyCheckFailure> {
        let Some(value) = self
            .info
            .resolved_library_default_literals
            .get(&expression)
            .and_then(|literals| {
                literals
                    .iter()
                    .find(|(ordinal, _)| *ordinal == parameter)
                    .map(|(_, value)| value.clone())
            })
        else {
            return Ok(None);
        };
        // Provider defaults are parallel to VALUE parameters. `parameters` is the physical FIR
        // signature and may begin with context/receiver parameters, so translate the value ordinal
        // at this one boundary. The call argument ordinal uses the same offset independently.
        let physical = parameter.checked_add(parameter_offset).ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )
        })?;
        let ty = parameters.get(physical).copied().ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )
        })?;
        let constant = match value {
            crate::libraries::DefaultValue::Null => FirConstant::Null,
            crate::libraries::DefaultValue::Bool(value) => FirConstant::Boolean(value),
            crate::libraries::DefaultValue::Char(value) => FirConstant::Char(value),
            crate::libraries::DefaultValue::Int(value) => FirConstant::Int(value),
            crate::libraries::DefaultValue::Long(value) => FirConstant::Long(value),
            crate::libraries::DefaultValue::Float(value) => FirConstant::Float(value),
            crate::libraries::DefaultValue::Double(value) => FirConstant::Double(value),
            crate::libraries::DefaultValue::Str(value) => FirConstant::String(value),
            // Resolution never records a declaration, class literal, array, or nested annotation as
            // a call literal. Seeing one here means the checked call facts disagree.
            crate::libraries::DefaultValue::Object(_)
            | crate::libraries::DefaultValue::EnumEntry { .. }
            | crate::libraries::DefaultValue::KClass(_)
            | crate::libraries::DefaultValue::Array { .. }
            | crate::libraries::DefaultValue::Annotation { .. } => {
                return Err(self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                ));
            }
        };
        let cause = self.expression_origin(expression)?;
        let origin = self
            .origins
            .synthetic(cause, SyntheticOriginKind::DefaultArgument);
        let ty = ResolvedTy::new(ty).map_err(|error| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnpublishableType(error),
            )
        })?;
        Ok(Some(self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: FirExprKind::Constant(constant),
        })))
    }

    fn checked_source_call_argument(
        &mut self,
        expression: ExprId,
        cause: OriginId,
        argument: ExprId,
        parameter: usize,
        shape: SourceCallParameters<'_>,
    ) -> Result<FirCallArgument, BodyCheckFailure> {
        let SourceCallParameters {
            types: parameters,
            offset: parameter_offset,
            vararg_index,
        } = shape;
        let parameter_id = self.call_parameter_ordinal(expression, parameter, parameter_offset)?;
        let physical_parameter = parameter
            .checked_add(parameter_offset)
            .and_then(|parameter| parameters.get(parameter))
            .copied()
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        let value = self.expression(argument)?;
        if vararg_index != Some(parameter) {
            let target = self.resolved_type(
                self.file
                    .expr_span(expression)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                physical_parameter,
            )?;
            return Ok(FirCallArgument::Expression {
                parameter: parameter_id,
                value,
                conversion: self.selected_value_conversion(argument, value, target, cause)?,
            });
        }
        if self
            .info
            .resolved_whole_array_vararg_args
            .contains(&argument)
        {
            let target = self.resolved_type(
                self.file
                    .expr_span(expression)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                physical_parameter,
            )?;
            return Ok(FirCallArgument::Vararg {
                parameter: parameter_id,
                origin: cause,
                elements: vec![FirVarargElement {
                    value,
                    spread: true,
                    conversion: self.selected_value_conversion(argument, value, target, cause)?,
                }]
                .into_boxed_slice(),
            });
        }
        let expected = if self.file.is_spread_arg(argument) {
            physical_parameter
        } else {
            physical_parameter.array_read_elem().ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?
        };
        let target = self.resolved_type(
            self.file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
            expected,
        )?;
        Ok(FirCallArgument::Vararg {
            parameter: parameter_id,
            origin: cause,
            elements: vec![FirVarargElement {
                value,
                spread: self.file.is_spread_arg(argument),
                conversion: self.selected_value_conversion(argument, value, target, cause)?,
            }]
            .into_boxed_slice(),
        })
    }

    fn selected_argument_conversion(
        &mut self,
        argument: ExprId,
        value: crate::fir::FirExprId,
        cause: OriginId,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        let Some(selected) = self.info.resolved_sam_conversions.get(&argument).cloned() else {
            return Ok(None);
        };
        let span = self.file.expr_span(argument);
        let nullable = self.info.semantic_ty(argument).is_nullable();
        let mut conversion = self.published_sam_conversion(
            span,
            &selected.signature,
            nullable,
            selected.source_suspend,
        )?;
        if let Some(operand) = selected.operand {
            self.publish_sam_operand(&mut conversion, argument, value, operand)?;
        }
        let conversion = self.body.add_sam_conversion(conversion);
        Ok(Some(FirConversion {
            origin: cause,
            kind: FirConversionKind::Sam(conversion),
        }))
    }

    /// Publish the representation-changing part of an assignment the ordinary checker already
    /// accepted. This does not decide assignability: `TypeInfo` owns that decision, while the
    /// checked target type supplied by the enclosing declaration determines the exact FIR boundary.
    pub(super) fn selected_value_conversion(
        &mut self,
        expression: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
        cause: OriginId,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        let actual = self
            .body
            .expr(value)
            .map(|expression| expression.ty)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?;
        self.selected_value_conversion_from(expression, value, actual, target, cause)
    }

    pub(super) fn selected_value_conversion_from(
        &mut self,
        expression: ExprId,
        value: crate::fir::FirExprId,
        actual: ResolvedTy,
        target: ResolvedTy,
        cause: OriginId,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        if let Some(site) = self.info.platform_narrowings.get(&expression).copied() {
            if matches!(
                site.position,
                PlatformNarrowing::Declaration | PlatformNarrowing::UnnamedArms
            ) && is_value_boundary(self.file.expr(expression))
                && !(site.merges_into_any
                    && merges_into_any(self.file.expr(expression), target.get()))
            {
                self.guard_platform_conditional(
                    expression,
                    value,
                    target,
                    site.position == PlatformNarrowing::Declaration,
                )?;
            } else {
                // kotlinc checks a value that is already a subtype of the declared type as its
                // own non-null type, except an array: the check hands its array on as the
                // declared array type.
                let checked_as = if site.widens_to_expected && !target.get().is_reference_array() {
                    ResolvedTy::new(actual.get().non_null()).unwrap_or(target)
                } else {
                    target
                };
                return Ok(Some(self.platform_producer_conversion(
                    expression, value, cause, checked_as,
                )));
            }
        }
        if self
            .info
            .selected_numeric_conversions
            .get(&expression)
            .copied()
            == Some(target.get())
        {
            let conversion = FirConversion {
                origin: cause,
                kind: FirConversionKind::NumericConversion { to: target },
            };
            // An expected numeric type reaches every result edge of a conditional. Publish that
            // topology in checked FIR so constant evaluation can fold each converted constant and
            // common lowering never has to rediscover an `if`/`when`/block shape.
            if self.distribute_numeric_conditional(expression, value, target, conversion)? {
                return Ok(None);
            }
            return Ok(Some(conversion));
        }
        if self
            .info
            .selected_numeric_class_conversions
            .get(&expression)
            .copied()
            == Some(target.get())
        {
            return Ok(Some(FirConversion {
                origin: cause,
                kind: FirConversionKind::NumericClassConversion { to: target },
            }));
        }
        if let Some(conversion) = self.selected_argument_conversion(expression, value, cause)? {
            return Ok(Some(conversion));
        }
        if let Some((from, to, keeps_null)) = self
            .info
            .selected_function_value_conversions
            .get(&expression)
            .copied()
            .filter(|(_, selected_target, _)| *selected_target == target.get())
        {
            let span = self.file.expr_span(expression);
            let info = self.info;
            let name = info
                .generated_class_names
                .conversions
                .get(&expression)
                .ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::UnnamedFunctionValueConversion)
                })?;
            // The converted value is never itself a lambda or reference with a class of its own,
            // so its node carries the name of the class its conversion compiles to.
            self.record_class_name_provenance(&name.provenance, value);
            return Ok(Some(FirConversion {
                origin: cause,
                kind: FirConversionKind::FunctionValue {
                    from: ResolvedTy::new(from).map_err(|error| {
                        self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                    })?,
                    to: ResolvedTy::new(to).map_err(|error| {
                        self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                    })?,
                    ordinal: name.ordinal,
                    keeps_null,
                },
            }));
        }
        if self
            .info
            .selected_value_smartcasts
            .get(&expression)
            .copied()
            == Some(target.get())
        {
            return Ok(Some(FirConversion {
                origin: cause,
                kind: checked_smart_cast(actual, target),
            }));
        }
        Ok(self.selected_stored_type_conversion(value, actual, target, cause))
    }

    /// Publish the representation conversion from `actual` to `target` for a stored binding or
    /// argument, inserting `CoerceToUnit` when an exact-`Unit` effect must materialize `Unit`.
    pub(super) fn selected_stored_type_conversion(
        &self,
        value: FirExprId,
        actual: ResolvedTy,
        target: ResolvedTy,
        cause: OriginId,
    ) -> Option<FirConversion> {
        // An exact Unit-to-Unit boundary can still change representation: a Unit-returning
        // function is effect-only, while an argument, local, field, or other stored value requires
        // the language-level singleton. Record that semantic boundary in FIR instead of asking
        // lowering to recognize a call shape and manufacture the value.
        if actual.get().canonical_semantic() == Ty::Unit
            && target.get().canonical_semantic() == Ty::Unit
            && self.unit_effect_requires_value(value)
        {
            return Some(FirConversion {
                origin: cause,
                kind: FirConversionKind::CoerceToUnit,
            });
        }
        self.selected_type_conversion(actual, target, cause)
    }

    /// Put one already-selected numeric conversion on every value edge of a conditional. Returns
    /// `false` without mutation when `source` is not a supported conditional boundary, so the
    /// caller can retain the ordinary conversion around the whole value.
    fn distribute_numeric_conditional(
        &mut self,
        source: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
        conversion: FirConversion,
    ) -> Result<bool, BodyCheckFailure> {
        match self.file.expr(source).clone() {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                let (then_value, then_conversion, else_value, else_conversion) = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::Conditional {
                        then_branch,
                        then_conversion,
                        else_branch,
                        else_conversion,
                        ..
                    } => (
                        *then_branch,
                        *then_conversion,
                        *else_branch,
                        *else_conversion,
                    ),
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                // A branch conversion to the conditional's original result must happen before a
                // later conversion of the conditional as a whole. Keep that sequence intact.
                if then_conversion.is_some() || else_conversion.is_some() {
                    return Ok(false);
                }
                let then_value =
                    self.numeric_conditional_branch(then_branch, then_value, target, conversion)?;
                let else_value =
                    self.numeric_conditional_branch(else_branch, else_value, target, conversion)?;
                let checked = self
                    .body
                    .expr_mut(value)
                    .expect("the checked conditional expression still exists");
                let FirExprKind::Conditional {
                    then_branch,
                    else_branch,
                    ..
                } = &mut checked.kind
                else {
                    unreachable!("the checked conditional shape was validated above")
                };
                *then_branch = then_value;
                *else_branch = else_value;
                checked.ty = target;
                Ok(true)
            }
            Expr::When { arms, .. } => {
                let values = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::When { branches, .. } if branches.len() == arms.len() => branches
                        .iter()
                        .map(|branch| branch.result)
                        .collect::<Vec<_>>(),
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                let converted = arms
                    .iter()
                    .zip(values)
                    .map(|(arm, value)| {
                        self.numeric_conditional_branch(arm.body, value, target, conversion)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let checked = self
                    .body
                    .expr_mut(value)
                    .expect("the checked when expression still exists");
                let FirExprKind::When { branches, .. } = &mut checked.kind else {
                    unreachable!("the checked when shape was validated above")
                };
                for (branch, converted) in branches.iter_mut().zip(converted) {
                    branch.result = converted;
                }
                checked.ty = target;
                Ok(true)
            }
            Expr::Block {
                trailing: Some(trailing),
                ..
            } => {
                let result = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::Block {
                        result: Some(result),
                        ..
                    } => *result,
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                let converted =
                    self.numeric_conditional_branch(trailing, result, target, conversion)?;
                let checked = self
                    .body
                    .expr_mut(value)
                    .expect("the checked block expression still exists");
                let FirExprKind::Block { result, .. } = &mut checked.kind else {
                    unreachable!("the checked block shape was validated above")
                };
                *result = Some(converted);
                checked.ty = target;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn numeric_conditional_branch(
        &mut self,
        source: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
        conversion: FirConversion,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        if self.distribute_numeric_conditional(source, value, target, conversion)? {
            return Ok(value);
        }
        let origin = self.expression_origin(source)?;
        Ok(self.convert_fir_value(
            value,
            target,
            Some(FirConversion {
                origin,
                kind: conversion.kind,
            }),
        ))
    }

    /// Put a checked platform-type boundary on the producer selected by Kotlin's conditional
    /// rules. A declared expected type reaches `if`/`when` branches and an Elvis fallback, while an
    /// Elvis left operand remains the nullable probe. A `try` hands it to its body and every
    /// `catch`, never its `finally`. A block hands the type on to its trailing value
    /// (`when (val x = ...)` is a block declaring the subject before the `when`).
    fn guard_platform_conditional(
        &mut self,
        source: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
        named: bool,
    ) -> Result<(), BodyCheckFailure> {
        match self.file.expr(source).clone() {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                let (then_value, else_value) = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::Conditional {
                        then_branch,
                        else_branch,
                        ..
                    } => (*then_branch, *else_branch),
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                let then_value =
                    self.guard_platform_branch(then_branch, then_value, target, named)?;
                let else_value =
                    self.guard_platform_branch(else_branch, else_value, target, named)?;
                let FirExprKind::Conditional {
                    then_branch,
                    else_branch,
                    ..
                } = &mut self
                    .body
                    .expr_mut(value)
                    .expect("the checked conditional expression still exists")
                    .kind
                else {
                    unreachable!("the checked conditional shape was validated above")
                };
                *then_branch = then_value;
                *else_branch = else_value;
                self.retype_guarded_conditional(value, target);
            }
            Expr::When { arms, .. } => {
                let values = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::When { branches, .. } if branches.len() == arms.len() => branches
                        .iter()
                        .map(|branch| branch.result)
                        .collect::<Vec<_>>(),
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                let guarded = arms
                    .iter()
                    .zip(values)
                    .map(|(arm, value)| self.guard_platform_branch(arm.body, value, target, named))
                    .collect::<Result<Vec<_>, _>>()?;
                let FirExprKind::When { branches, .. } = &mut self
                    .body
                    .expr_mut(value)
                    .expect("the checked when expression still exists")
                    .kind
                else {
                    unreachable!("the checked when shape was validated above")
                };
                for (branch, guarded) in branches.iter_mut().zip(guarded) {
                    branch.result = guarded;
                }
                self.retype_guarded_conditional(value, target);
            }
            Expr::Elvis { rhs, .. } => {
                let rhs_value = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::Elvis { rhs, .. } => *rhs,
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                let guarded = self.guard_platform_branch(rhs, rhs_value, target, named)?;
                let FirExprKind::Elvis { rhs, .. } = &mut self
                    .body
                    .expr_mut(value)
                    .expect("the checked Elvis expression still exists")
                    .kind
                else {
                    unreachable!("the checked Elvis shape was validated above")
                };
                *rhs = guarded;
            }
            Expr::Try { body, catches, .. } => {
                let (body_value, catch_values) = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::Try {
                        body,
                        catches: checked,
                        ..
                    } if checked.len() == catches.len() => (
                        *body,
                        checked.iter().map(|catch| catch.body).collect::<Vec<_>>(),
                    ),
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                let body_value = self.guard_platform_branch(body, body_value, target, named)?;
                let catch_values = catches
                    .iter()
                    .zip(catch_values)
                    .map(|(clause, value)| {
                        self.guard_platform_branch(clause.body, value, target, named)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let FirExprKind::Try {
                    body,
                    catches: checked,
                    ..
                } = &mut self
                    .body
                    .expr_mut(value)
                    .expect("the checked try expression still exists")
                    .kind
                else {
                    unreachable!("the checked try shape was validated above")
                };
                *body = body_value;
                for (catch, guarded) in checked.iter_mut().zip(catch_values) {
                    catch.body = guarded;
                }
            }
            Expr::Block {
                trailing: Some(trailing),
                ..
            } => {
                let result = match &self
                    .body
                    .expr(value)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::UnsupportedCallShape))?
                    .kind
                {
                    FirExprKind::Block {
                        result: Some(result),
                        ..
                    } => *result,
                    _ => {
                        return Err(self.failure(None, BodyCheckFailureKind::UnsupportedCallShape));
                    }
                };
                let guarded = self.guard_platform_branch(trailing, result, target, named)?;
                let FirExprKind::Block { result, .. } = &mut self
                    .body
                    .expr_mut(value)
                    .expect("the checked block expression still exists")
                    .kind
                else {
                    unreachable!("the checked block shape was validated above")
                };
                *result = Some(guarded);
            }
            _ => {}
        }
        Ok(())
    }

    /// Every branch of a guarded conditional now yields `target`, so the join is no longer the
    /// platform type its unchecked branches gave it: kotlinc's expected type reaches each branch, and
    /// the value leaves the conditional already unboxed.
    fn retype_guarded_conditional(&mut self, value: crate::fir::FirExprId, target: ResolvedTy) {
        let Some(expression) = self.body.expr_mut(value) else {
            return;
        };
        if expression.ty.get().is_platform_nullable() {
            expression.ty = target;
        }
    }

    fn guard_platform_branch(
        &mut self,
        source: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
        named: bool,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        match self.file.expr(source).clone() {
            Expr::If { .. } | Expr::When { .. } | Expr::Elvis { .. } | Expr::Try { .. } => {
                self.guard_platform_conditional(source, value, target, named)?;
                Ok(value)
            }
            // A block produces its value through its trailing expression, past its statements and
            // any nested block, as `conditional_branch::branch_value_expression` reads it. A
            // conditional or block there is guarded in place; any other unchecked Java value is
            // guarded around the innermost block, which kotlinc's check cannot name.
            Expr::Block {
                trailing: Some(trailing),
                ..
            } => {
                if is_value_boundary(self.file.expr(trailing)) {
                    self.guard_platform_conditional(source, value, target, named)?;
                    return Ok(value);
                }
                if !self.info.produces_unchecked_java_value(trailing) {
                    return Ok(value);
                }
                let cause = self.expression_origin(source)?;
                let conversion = self.platform_narrowing_conversion(None, cause, target);
                Ok(self.body.add_implicit_conversion(value, target, conversion))
            }
            Expr::Block { .. } => Ok(value),
            _ if !self.info.produces_unchecked_java_value(source) => Ok(value),
            _ => {
                let cause = self.expression_origin(source)?;
                let conversion = if named {
                    self.platform_producer_conversion(source, value, cause, target)
                } else {
                    self.platform_narrowing_conversion(None, cause, target)
                };
                Ok(self.body.add_implicit_conversion(value, target, conversion))
            }
        }
    }

    fn guard_receiver_platform_narrowing(
        &mut self,
        receiver: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
    ) -> Result<bool, BodyCheckFailure> {
        let Some(site) = self.info.platform_narrowings.get(&receiver).copied() else {
            return Ok(false);
        };
        if matches!(
            site.position,
            PlatformNarrowing::Declaration | PlatformNarrowing::UnnamedArms
        ) && is_value_boundary(self.file.expr(receiver))
            && !(site.merges_into_any && merges_into_any(self.file.expr(receiver), target.get()))
        {
            self.guard_platform_conditional(
                receiver,
                value,
                target,
                site.position == PlatformNarrowing::Declaration,
            )?;
            return Ok(true);
        }
        Ok(false)
    }

    /// A member access's explicit dispatch `receiver`. Resolution commits a Java value received by
    /// a value class to that class's non-null type (see `resolve::value_classes`), and it is guarded
    /// against that type like an argument.
    pub(super) fn explicit_dispatch_receiver(
        &mut self,
        receiver: ExprId,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let mut checked = self.explicit_receiver(receiver)?;
        if checked.conversion.is_none() && self.info.platform_narrowings.contains_key(&receiver) {
            let span = self
                .file
                .expr_span(receiver)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            let received = self.info.semantic_ty(receiver).platform_lower_bound();
            let target = self.resolved_type(span, received)?;
            if !self.guard_receiver_platform_narrowing(receiver, checked.value, target)? {
                let cause = self.expression_origin(receiver)?;
                checked.conversion =
                    Some(self.platform_producer_conversion(receiver, checked.value, cause, target));
            }
        }
        Ok(checked)
    }

    /// An operator convention's explicit `receiver` (`map[k] = v`, `list += x`, `map + pair`) is the
    /// argument of the selected extension's receiver parameter. A Java value the checker committed
    /// to that non-null parameter is guarded like a written extension call's receiver.
    pub(super) fn guard_operator_extension_receiver(
        &mut self,
        receiver: ExprId,
        call: &mut FirCall,
    ) -> Result<(), BodyCheckFailure> {
        let Some(checked) = call.extension_receiver.as_mut() else {
            return Ok(());
        };
        if checked.conversion.is_some() || !self.info.platform_narrowings.contains_key(&receiver) {
            return Ok(());
        }
        let span = self
            .file
            .expr_span(receiver)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let received = self.info.semantic_ty(receiver).platform_lower_bound();
        let target = self.resolved_type(span, received)?;
        if !self.guard_receiver_platform_narrowing(receiver, checked.value, target)? {
            let cause = self.expression_origin(receiver)?;
            checked.conversion =
                Some(self.extension_receiver_conversion(receiver, checked.value, cause, target));
        }
        Ok(())
    }

    /// An extension call's explicit `receiver`, converted as the argument of the receiver
    /// parameter it is. Besides a smart cast of its own value, a Java value the checker committed
    /// to a receiver type that rejects `null` is guarded (`System.getProperty(key).ext()` checks
    /// `getProperty(...)`).
    pub(super) fn explicit_extension_receiver(
        &mut self,
        call: ExprId,
        receiver: ExprId,
        parameter: Ty,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let mut checked = self.explicit_receiver(receiver)?;
        if checked.conversion.is_none()
            && self
                .info
                .selected_numeric_class_conversions
                .get(&receiver)
                .copied()
                == Some(parameter)
        {
            let span = self
                .file
                .expr_span(receiver)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            let target = self.resolved_type(span, parameter)?;
            let cause = self.expression_origin(call)?;
            checked.conversion = Some(FirConversion {
                origin: cause,
                kind: FirConversionKind::NumericClassConversion { to: target },
            });
        }
        if checked.conversion.is_none() && self.info.platform_narrowings.contains_key(&receiver) {
            let span = self
                .file
                .expr_span(receiver)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            let guard_target = self.resolved_type(span, parameter.platform_lower_bound())?;
            if !self.guard_receiver_platform_narrowing(receiver, checked.value, guard_target)? {
                let target = self.resolved_type(span, parameter)?;
                let cause = self.expression_origin(call)?;
                checked.conversion = Some(self.extension_receiver_conversion(
                    receiver,
                    checked.value,
                    cause,
                    target,
                ));
            }
        }
        Ok(checked)
    }

    /// The explicit `receiver` of an extension property accessor, checked: a Java value the
    /// checker committed to the accessor's receiver parameter, which rejects `null`, is guarded like
    /// a written extension call's receiver. `cause` is the read or write the guard belongs to.
    pub(super) fn guard_receiver_at(
        &mut self,
        cause: OriginId,
        receiver: ExprId,
        parameter: Option<Ty>,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let value = self.expression(receiver)?;
        let Some(parameter) = parameter else {
            return Ok(FirReceiver {
                value,
                conversion: None,
            });
        };
        if !self.info.platform_narrowings.contains_key(&receiver) {
            return Ok(FirReceiver {
                value,
                conversion: None,
            });
        }
        let span = self
            .file
            .expr_span(receiver)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let target = self.resolved_type(span, parameter)?;
        let conversion = Some(self.extension_receiver_conversion(receiver, value, cause, target));
        Ok(FirReceiver { value, conversion })
    }

    /// [`Self::guard_receiver_at`] for the read `expression`.
    pub(super) fn guard_receiver(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
        parameter: Option<Ty>,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let cause = self.expression_origin(expression)?;
        self.guard_receiver_at(cause, receiver, parameter)
    }

    /// [`Self::platform_producer_conversion`] for a value that reaches an extension receiver. The
    /// guard can narrow inside the value too (a conditional's branches), and every narrowing it
    /// records is a receiver assertion.
    fn extension_receiver_conversion(
        &mut self,
        receiver: ExprId,
        value: crate::fir::FirExprId,
        cause: OriginId,
        target: ResolvedTy,
    ) -> FirConversion {
        let start = self.body.platform_narrowing_count();
        let conversion = self.platform_producer_conversion(receiver, value, cause, target);
        self.body.consume_narrowings_at(
            start,
            crate::fir::FirPlatformNarrowingSite::ExtensionReceiver,
        );
        conversion
    }

    /// The implicit not-null cast over the checked `value` of `source`. kotlinc names the check
    /// only when the cast's operand is a call (`name(...)`, a property accessor included) or a
    /// field read (`checkNotNullExpressionValue`); over any other operand — a local or captured
    /// value, a `try`, a conditional merged in argument position — it keeps the value in a
    /// temporary and uses the message-less `checkNotNull(Object)`.
    pub(super) fn platform_producer_conversion(
        &mut self,
        source: ExprId,
        value: crate::fir::FirExprId,
        cause: OriginId,
        target: ResolvedTy,
    ) -> FirConversion {
        // Reordered named arguments, and omitted defaulted arguments (the call becomes the
        // `$default` stub's), make the call a composite expression, so the check cannot name that
        // composite producer.
        let message = if self.call_composes_arguments(source) || self.reads_local_storage(value) {
            None
        } else {
            self.platform_narrowing_message(source)
        };
        self.platform_narrowing_conversion(message, cause, target)
    }

    /// Whether the checked `value` reads a local value, directly or through the storage a lambda
    /// or local class captured it into. Such a read is not a call or a declared field, so its
    /// implicit not-null cast has no name.
    fn reads_local_storage(&self, value: crate::fir::FirExprId) -> bool {
        self.body.expr(value).is_some_and(|expression| {
            matches!(
                expression.kind,
                FirExprKind::ValueRead(_)
                    | FirExprKind::CapturedValueRead { .. }
                    | FirExprKind::LateinitRead { .. }
                    | FirExprKind::ClassStorageRead { .. }
                    | FirExprKind::ClassStorageSharedRead { .. }
                    | FirExprKind::ConstructorCaptureRead { .. }
                    | FirExprKind::ClassStorageCaptureRead { .. }
                    | FirExprKind::EnclosingClassStorageRead { .. }
                    | FirExprKind::CapturedClassStorageRead { .. }
            )
        })
    }

    fn call_composes_arguments(&self, source: ExprId) -> bool {
        matches!(self.file.expr(source), Expr::Call { .. })
            && self
                .info
                .resolved_call_arg_slots
                .get(&source)
                .is_some_and(|commitment| {
                    commitment
                        .argument_bindings
                        .windows(2)
                        .any(|pair| pair[0].parameter > pair[1].parameter)
                        || commitment
                            .slots
                            .iter()
                            .zip(&commitment.declares_default)
                            .any(|(slot, declares_default)| slot.is_none() && *declares_default)
                })
    }

    fn platform_narrowing_conversion(
        &mut self,
        name: Option<PlatformValueName>,
        cause: OriginId,
        target: ResolvedTy,
    ) -> FirConversion {
        let (message, kotlin_property) = match name {
            Some(name) => (Some(name.message), name.kotlin_property),
            None => (None, None),
        };
        let narrowing = self.body.add_platform_narrowing(FirPlatformNarrowing {
            message,
            kotlin_property,
            site: crate::fir::FirPlatformNarrowingSite::Value,
        });
        FirConversion {
            origin: cause,
            kind: FirConversionKind::PlatformNarrowing {
                narrowing,
                to: target,
            },
        }
    }

    /// kotlinc names the platform value by the callable that produced it. A call, including an
    /// index `get`, is `name(...)`. A Java bean property names its accessor method the same way.
    /// A declared Kotlin property is `<get-name>(...)`. A physical field is the bare field name.
    fn platform_narrowing_message(&self, source: ExprId) -> Option<PlatformValueName> {
        let described = |message: Box<str>| PlatformValueName {
            message,
            kotlin_property: None,
        };
        match self.file.expr(source) {
            Expr::Call { callee, .. } => match self.file.expr(*callee) {
                // A function value invoked through its operator names `invoke`, not the
                // property or local that holds it.
                Expr::Name(_) | Expr::Member { .. }
                    if matches!(
                        self.info.expr_lowers.get(&source),
                        Some(crate::resolve::ExprLowering::Invoke { .. })
                    ) =>
                {
                    Some(described("invoke(...)".into()))
                }
                Expr::Name(name) | Expr::Member { name, .. } => {
                    Some(described(format!("{name}(...)").into()))
                }
                _ => None,
            },
            Expr::Index { .. } => self.callable_assertion_name(source).map(described),
            Expr::Member { name, .. } | Expr::Name(name) => self
                .property_assertion_name(source)
                .or_else(|| Some(described(name.clone().into_boxed_str()))),
            _ => None,
        }
    }

    fn property_assertion_name(&self, source: ExprId) -> Option<PlatformValueName> {
        let spelled = match self.file.expr(source) {
            Expr::Member { name, .. } | Expr::Name(name) => Some(name.clone()),
            _ => None,
        };
        if let Some(target) = self.info.resolved_super_call(source) {
            let producer = target.property_producer?;
            let property = spelled.as_deref()?;
            return Some(PlatformValueName::of_property(
                property,
                property_platform_check_name(property, Some(&target.name), producer),
                producer,
            ));
        }
        Some(match self.info.expr_lowers.get(&source)? {
            ExprLowering::MemberPropertyRead {
                name,
                accessor,
                producer,
                ..
            } => PlatformValueName::of_property(
                name,
                property_platform_check_name(
                    name,
                    accessor.as_ref().map(|getter| getter.name.as_str()),
                    *producer,
                ),
                *producer,
            ),
            ExprLowering::TopLevelPropertyGet(access)
            | ExprLowering::ExtensionPropertyGet { access } => PlatformValueName::of_property(
                &access.property.name,
                property_platform_check_name(
                    &access.property.name,
                    Some(access.property.getter.name.as_str()),
                    access.property.producer,
                ),
                access.property.producer,
            ),
            ExprLowering::MemberExtensionPropertyRead { .. } => {
                let property = spelled?;
                PlatformValueName::of_property(
                    &property,
                    format!("<get-{property}>(...)"),
                    crate::libraries::PropertyProducer::KotlinAccessor,
                )
            }
            _ => return None,
        })
    }

    fn callable_assertion_name(&self, source: ExprId) -> Option<Box<str>> {
        let name = match self.info.resolved_calls.get(&source)? {
            ResolvedCall::Member(member) => member.member.name.clone(),
            ResolvedCall::Companion(member) => member.name.clone(),
            ResolvedCall::Extension(call) => call.callable.name.to_string(),
            ResolvedCall::TopLevel(call) => call.callable.name.to_string(),
            ResolvedCall::MemberExtension { name, .. } => name.clone(),
            ResolvedCall::LocalFunction(_) => return None,
        };
        Some(format!("{name}(...)").into())
    }

    /// Whether a coerced value boundary with expected type `target` requires narrowing an erased
    /// `Nothing`-typed `!!` (`NotNullAssertion`), matching `kotlinc`'s `Fir2IrImplicitCastInserter`:
    /// nullable targets, supertypes of `kotlin.Any` (needing no narrowing), `Unit`, and `Nothing`
    /// leave the assertion unnarrowed so it diverges cleanly.
    fn needs_bottom_not_null_narrowing(&self, target: Ty) -> bool {
        let semantic = target.canonical_semantic();
        if target.upper_bound_admits_null() || semantic == Ty::Unit || semantic == Ty::Nothing {
            return false;
        }
        let any = Ty::obj_name(crate::types::wk::any());
        !self.is_declared_upcast(any, target)
    }

    /// Whether `value` is a `Nothing`-typed `NotNullAssertion` (or ends in one through an `Elvis`
    /// RHS chain, or at a lambda root block when `allow_block` holds).
    fn has_bottom_not_null_assertion(
        &self,
        value: crate::fir::FirExprId,
        allow_block: bool,
    ) -> bool {
        let Some(expr) = self.body.expr(value) else {
            return false;
        };
        match expr.kind {
            FirExprKind::TypeOperation {
                operation: FirTypeOperation::NotNullAssertion,
                ..
            } => expr.ty.get() == Ty::Nothing,
            FirExprKind::Elvis { rhs, .. } => self.has_bottom_not_null_assertion(rhs, false),
            FirExprKind::Block {
                result: Some(trailing),
                ..
            } if allow_block => self.has_bottom_not_null_assertion(trailing, false),
            _ => false,
        }
    }

    /// Boundary conversion for a coerced value position (return, explicit local/property/default,
    /// condition, assignment, or delegate), including narrowing a trailing `Nothing`-typed `!!`.
    pub(super) fn selected_coerced_value_conversion(
        &mut self,
        expression: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
        cause: OriginId,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        self.selected_boundary_conversion(expression, value, target, cause, true, false)
    }

    pub(super) fn selected_boundary_conversion(
        &mut self,
        expression: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
        cause: OriginId,
        coerced: bool,
        allow_block: bool,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        if let Some(conversion) =
            self.selected_value_conversion(expression, value, target, cause)?
        {
            return Ok(Some(conversion));
        }
        if coerced
            && self.needs_bottom_not_null_narrowing(target.get())
            && self.has_bottom_not_null_assertion(value, allow_block)
        {
            return Ok(Some(FirConversion {
                origin: cause,
                kind: FirConversionKind::BottomNotNullAssertion { to: target },
            }));
        }
        Ok(None)
    }

    /// Materialize one frontend-committed value boundary. The target and any representation-changing
    /// conversion were already selected by resolution; this only embeds that checked decision in FIR.
    pub(super) fn value_at_selected_boundary(
        &mut self,
        expression: ExprId,
        target: ResolvedTy,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        let value = self.expression(expression)?;
        let origin = self.expression_origin(expression)?;
        let Some(conversion) = self.selected_value_conversion(expression, value, target, origin)?
        else {
            return Ok(value);
        };
        Ok(self.body.add_implicit_conversion(value, target, conversion))
    }

    /// Materialize a declaration body's root value, narrowing trailing `Nothing`-typed assertions
    /// only when the declaration wrote an explicit type.
    pub(super) fn root_value_at_boundary(
        &mut self,
        expression: ExprId,
        target: ResolvedTy,
        explicit_target: bool,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        if explicit_target {
            self.value_at_coerced_boundary(expression, target)
        } else {
            self.value_at_selected_boundary(expression, target)
        }
    }

    /// Materialize one coerced value boundary (return, explicit local/property/default, condition,
    /// or interface delegate) preserving checked `Nothing` assertions via an explicit conversion.
    pub(super) fn value_at_coerced_boundary(
        &mut self,
        expression: ExprId,
        target: ResolvedTy,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        self.coerced_boundary_value(expression, target, false)
    }

    /// Materialize a lambda result boundary preserving trailing `Nothing`-typed `!!` conversions.
    pub(super) fn lambda_result_at_coerced_boundary(
        &mut self,
        expression: ExprId,
        target: ResolvedTy,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        self.coerced_boundary_value(expression, target, true)
    }

    fn coerced_boundary_value(
        &mut self,
        expression: ExprId,
        target: ResolvedTy,
        allow_block: bool,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        let value = self.expression(expression)?;
        let origin = self.expression_origin(expression)?;
        let Some(conversion) = self.selected_boundary_conversion(
            expression,
            value,
            target,
            origin,
            true,
            allow_block,
        )?
        else {
            return Ok(value);
        };
        Ok(self.body.add_implicit_conversion(value, target, conversion))
    }

    /// Check an assigned value against `target` and return both the checked FIR expression and any
    /// selected boundary conversion.
    pub(super) fn checked_assigned_value(
        &mut self,
        value: ExprId,
        target: ResolvedTy,
        cause: OriginId,
    ) -> Result<(crate::fir::FirExprId, Option<FirConversion>), BodyCheckFailure> {
        let checked = self.expression(value)?;
        let conversion = self.selected_coerced_value_conversion(value, checked, target, cause)?;
        Ok((checked, conversion))
    }

    /// The value a block yields, including a fun-interface conversion recorded on a trailing lambda.
    ///
    /// The block's checked type may already be the interface while that lambda is still the
    /// function value. Publishing the recorded conversion makes the block yield the interface
    /// instance.
    pub(super) fn trailing_value_with_recorded_sam(
        &mut self,
        block: ExprId,
        trailing: ExprId,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        let value = self.expression(trailing)?;
        if !self.branch_has_recorded_sam(trailing) {
            return Ok(value);
        }
        let target = self.expression_type(block)?;
        self.with_recorded_sam_conversion(trailing, value, target)
    }

    /// Whether `expression`, or the value a block chain yields, has a recorded fun-interface
    /// conversion.
    pub(super) fn branch_has_recorded_sam(&self, expression: ExprId) -> bool {
        let producer = sam_conversion_producer(self.file, expression);
        self.info.resolved_sam_conversions.contains_key(&producer)
    }

    /// Embed a checker-recorded fun-interface conversion on the value that produces it.
    ///
    /// `if` and `when` arms, and the block that is such an arm, type the lambda as the interface
    /// while the published child is still the function. The conversion stays on the lambda, so the
    /// arm has to carry it or the interface-typed join check-casts the function object. A recorded
    /// conversion that cannot be published is a frontend error: a function-typed target, or a
    /// record that does not materialize a conversion, must not degrade to the original value.
    pub(super) fn with_recorded_sam_conversion(
        &mut self,
        producer: ExprId,
        value: crate::fir::FirExprId,
        target: ResolvedTy,
    ) -> Result<crate::fir::FirExprId, BodyCheckFailure> {
        let producer = sam_conversion_producer(self.file, producer);
        if !self.info.resolved_sam_conversions.contains_key(&producer) {
            return Ok(value);
        }
        if self.value_has_sam_conversion(value) {
            return Ok(value);
        }
        let span = self.file.expr_span(producer);
        if target.get().non_null().is_fun() {
            return Err(self.failure(span, BodyCheckFailureKind::UnpublishedRecordedSamConversion));
        }
        let origin = self.expression_origin(producer)?;
        #[cfg(test)]
        let conversion = if OMIT_RECORDED_SAM_PUBLICATION.with(|flag| flag.get()) {
            None
        } else {
            self.selected_argument_conversion(producer, value, origin)?
        };
        #[cfg(not(test))]
        let conversion = self.selected_argument_conversion(producer, value, origin)?;
        let Some(conversion) = conversion else {
            return Err(self.failure(span, BodyCheckFailureKind::UnpublishedRecordedSamConversion));
        };
        Ok(self.body.add_implicit_conversion(value, target, conversion))
    }

    fn value_has_sam_conversion(&self, value: crate::fir::FirExprId) -> bool {
        let Some(expression) = self.body.expr(value) else {
            return false;
        };
        match &expression.kind {
            crate::fir::FirExprKind::ImplicitConversion { value, conversion } => {
                matches!(conversion.kind, FirConversionKind::Sam(_))
                    || self.value_has_sam_conversion(*value)
            }
            crate::fir::FirExprKind::Block {
                result: Some(result),
                ..
            } => self.value_has_sam_conversion(*result),
            _ => false,
        }
    }

    /// Whether `actual` is a subtype of `target` as the hierarchy-free check proves it, or as any
    /// bound the declaration of a type parameter lists for it does (a `where` bound included).
    fn is_declared_upcast(&self, actual: Ty, target: Ty) -> bool {
        use crate::assignable::{is_subtype, NullOracle, TyCtx};
        if is_subtype(&TyCtx::new(), &NullOracle, actual, target) {
            return true;
        }
        let crate::types::TyKind::TyParam(name, _) = actual.non_null().kind() else {
            return false;
        };
        self.index
            .type_parameter_by_semantic_name(name.as_str())
            .and_then(|parameter| self.index.type_parameter_header(parameter))
            .is_some_and(|header| {
                header.bounds.iter().any(|bound| {
                    bound.ty.get() != actual && self.is_declared_upcast(bound.ty.get(), target)
                })
            })
    }

    pub(super) fn selected_type_conversion(
        &self,
        actual: ResolvedTy,
        target: ResolvedTy,
        cause: OriginId,
    ) -> Option<FirConversion> {
        use crate::types::ValueConversion;
        let kind = match crate::types::value_conversion(actual.get(), target.get())? {
            ValueConversion::CoerceToUnit => FirConversionKind::CoerceToUnit,
            ValueConversion::NumericWidening => FirConversionKind::NumericWidening { to: target },
            // Resolution has selected the declaration on one exact constituent of a semantic
            // intersection. Preserve the source value and publish the selected dispatch view as
            // an explicit checked conversion; lowering must not rediscover the member owner.
            ValueConversion::IntersectionView => checked_smart_cast(actual, target),
            ValueConversion::ReferenceNarrowing => {
                let upcast = self.is_declared_upcast(actual.get(), target.get());
                match checked_smart_cast(actual, target) {
                    FirConversionKind::SmartCast {
                        to,
                        same_erased_upper_bound,
                        ..
                    } => FirConversionKind::SmartCast {
                        to,
                        same_erased_upper_bound,
                        upcast,
                    },
                    other => other,
                }
            }
            ValueConversion::NullabilityWidening => {
                FirConversionKind::NullabilityWidening { to: target }
            }
        };
        Some(FirConversion {
            origin: cause,
            kind,
        })
    }

    /// An omitted `vararg` with no declared default is an empty array. A declared default is a
    /// real omission: the `$default` stub evaluates it, and the mask bit for that parameter is set.
    fn omitted_vararg_argument(
        &mut self,
        expression: ExprId,
        cause: OriginId,
        parameter: usize,
        parameter_offset: usize,
    ) -> Result<FirCallArgument, BodyCheckFailure> {
        let ordinal = self.call_parameter_ordinal(expression, parameter, parameter_offset)?;
        if self.omitted_vararg_declares_default(expression, parameter)? {
            return Ok(FirCallArgument::Default {
                parameter: ordinal,
                origin: self
                    .origins
                    .synthetic(cause, SyntheticOriginKind::DefaultArgument),
            });
        }
        Ok(FirCallArgument::Vararg {
            parameter: ordinal,
            origin: self
                .origins
                .synthetic(cause, SyntheticOriginKind::VarargArray),
            elements: Box::new([]),
        })
    }

    /// The declaration-owned default flag recorded for this selected call's parameter.
    /// A missing call record or slot is a frontend failure: guessing `false` would pack an empty
    /// array instead of evaluating a declared default.
    fn omitted_vararg_declares_default(
        &self,
        expression: ExprId,
        parameter: usize,
    ) -> Result<bool, BodyCheckFailure> {
        let commitment = self
            .selected_argument_commitment(expression)
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        commitment
            .declares_default
            .get(parameter)
            .copied()
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })
    }

    fn call_parameter_ordinal(
        &self,
        expression: ExprId,
        parameter: usize,
        parameter_offset: usize,
    ) -> Result<u32, BodyCheckFailure> {
        u32::try_from(parameter.checked_add(parameter_offset).ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )
        })?)
        .map_err(|_| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnsupportedCallShape,
            )
        })
    }

    pub(super) fn call_arguments_with_context<'a>(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        parameters: &[Ty],
        context: impl Iterator<Item = Option<&'a ResolvedContextArgument>>,
        vararg: Option<ArgumentVararg>,
    ) -> Result<Box<[FirCallArgument]>, BodyCheckFailure> {
        let vararg_index = vararg.map(ArgumentVararg::index);
        let context = context.collect::<Vec<_>>();
        let cause = self.expression_origin(expression)?;
        let mut checked = context
            .iter()
            .enumerate()
            .filter_map(|(parameter, argument)| {
                let argument = (*argument)?;
                Some((parameter, argument))
            })
            .map(|(parameter, argument)| {
                let receiver = self.materialize_context_argument(expression, cause, argument)?;
                Ok(FirCallArgument::Expression {
                    parameter: parameter as u32,
                    value: receiver.value,
                    conversion: self.receiver_conversion(
                        expression,
                        cause,
                        receiver,
                        parameters.get(parameter).copied(),
                    )?,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        let explicit_context = context
            .iter()
            .enumerate()
            .filter_map(|(parameter, argument)| argument.is_none().then_some(parameter))
            .collect::<Vec<_>>();
        if explicit_context.is_empty() {
            checked.extend(self.call_arguments_from(
                expression,
                arguments,
                parameters,
                context.len(),
                vararg,
            )?);
            return Ok(checked.into_boxed_slice());
        }
        let slots = self
            .selected_argument_commitment(expression)
            .cloned()
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        let ordinary_count = slots
            .len()
            .checked_sub(explicit_context.len())
            .ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
        let mut saw_vararg = false;
        for argument in arguments {
            let visible_parameter = match slots.iter().position(|slot| *slot == Some(*argument)) {
                Some(parameter) => parameter,
                None => vararg_index.ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?,
            };
            if visible_parameter < ordinary_count {
                saw_vararg |= vararg_index == Some(visible_parameter);
                checked.push(self.checked_source_call_argument(
                    expression,
                    cause,
                    *argument,
                    visible_parameter,
                    SourceCallParameters {
                        types: parameters,
                        offset: context.len(),
                        vararg_index,
                    },
                )?);
                continue;
            }
            let explicit = visible_parameter - ordinary_count;
            let parameter = *explicit_context.get(explicit).ok_or_else(|| {
                self.failure(
                    self.file.expr_span(expression),
                    BodyCheckFailureKind::UnsupportedCallShape,
                )
            })?;
            let value = self.expression(*argument)?;
            if !self
                .file
                .language
                .reference
                .has(crate::kotlin_version::Quirk::ContextArgumentEvaluatedBeforeExtensionReceiver)
            {
                self.body.record_receiver_ordered_context_argument(value);
            }
            let target = self.resolved_type(
                self.file
                    .expr_span(expression)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                *parameters.get(parameter).ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?,
            )?;
            checked.push(FirCallArgument::Expression {
                parameter: u32::try_from(parameter).map_err(|_| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?,
                value,
                conversion: self.selected_value_conversion(*argument, value, target, cause)?,
            });
        }
        if let Some(parameter) = vararg_index.filter(|_| !saw_vararg) {
            checked.push(self.omitted_vararg_argument(
                expression,
                cause,
                parameter,
                context.len(),
            )?);
        }
        for (parameter, slot) in slots.iter().take(ordinary_count).enumerate() {
            if slot.is_none() && vararg_index != Some(parameter) {
                let ordinal = self.call_parameter_ordinal(expression, parameter, context.len())?;
                if let Some(value) =
                    self.library_default_literal(expression, parameter, parameters, context.len())?
                {
                    checked.push(FirCallArgument::Expression {
                        parameter: ordinal,
                        value,
                        conversion: None,
                    });
                    continue;
                }
                checked.push(FirCallArgument::Default {
                    parameter: ordinal,
                    origin: self
                        .origins
                        .synthetic(cause, SyntheticOriginKind::DefaultArgument),
                });
            }
        }
        Ok(checked.into_boxed_slice())
    }

    pub(super) fn receiver_conversion(
        &self,
        expression: ExprId,
        cause: OriginId,
        receiver: FirReceiver,
        target: Option<Ty>,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        self.receiver_conversion_at(self.file.expr_span(expression), cause, receiver, target)
    }

    pub(super) fn receiver_conversion_at(
        &self,
        span: Option<Span>,
        cause: OriginId,
        receiver: FirReceiver,
        target: Option<Ty>,
    ) -> Result<Option<FirConversion>, BodyCheckFailure> {
        // A bound view converts nothing, so a selected operation on a wider scalar than the bound
        // (`x + 2L` with `x: T`, `T : Int`) still widens the value.
        let view = match receiver.conversion {
            Some(FirConversion {
                kind: FirConversionKind::BoundView { .. },
                ..
            }) => receiver.conversion,
            Some(conversion) => return Ok(Some(conversion)),
            None => None,
        };
        let target =
            target.ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        let actual = self
            .body
            .expr(receiver.value)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        let target = ResolvedTy::new(target)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let actual_is_unit = actual.ty.get().canonical_semantic() == Ty::Unit
            || actual.ty.get().non_null().kotlin_class_internal()
                == Some(crate::types::type_name("kotlin/Unit"));
        if actual_is_unit && target.get().is_reference() {
            return Ok(view.or_else(|| {
                self.unit_effect_requires_value(receiver.value)
                    .then_some(FirConversion {
                        origin: cause,
                        kind: FirConversionKind::CoerceToUnit,
                    })
            }));
        }
        let selected = self.selected_type_conversion(actual.ty, target, cause);
        Ok(match (view, selected) {
            (
                Some(_),
                Some(FirConversion {
                    kind: FirConversionKind::NumericWidening { .. },
                    ..
                }),
            ) => selected,
            (Some(view), _) => Some(view),
            (None, selected) => selected,
        })
    }
}

impl BodyFirChecker<'_> {
    /// `I { … }` — a fun-interface SAM constructor. The single operand is converted to the interface
    /// by exactly the conversion an argument in SAM position would get.
    pub(super) fn sam_constructor_call(
        &mut self,
        expression: ExprId,
        args: &[ExprId],
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let Some(ExprLowering::SamConstructor {
            sam,
            source_suspend,
            operand: converted,
            ..
        }) = self.info.expr_lowers.get(&expression).cloned()
        else {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        };
        let [operand] = args else {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        };
        let cause = self.expression_origin(expression)?;
        let mut conversion = self.published_sam_conversion(span, &sam, false, source_suspend)?;
        let value = self.expression(*operand)?;
        if let Some((argument, converted)) = converted {
            self.publish_sam_operand(&mut conversion, argument, value, converted)?;
        }
        let conversion = self.body.add_sam_conversion(conversion);
        Ok(FirExprKind::ImplicitConversion {
            value,
            conversion: FirConversion {
                origin: cause,
                kind: FirConversionKind::Sam(conversion),
            },
        })
    }

    /// Publish the function-value conversion `value`, checked from `argument`, takes before the
    /// interface of `conversion` wraps it, and name the class it compiles to.
    fn publish_sam_operand(
        &mut self,
        conversion: &mut FirSamConversion,
        argument: ExprId,
        value: crate::fir::FirExprId,
        operand: crate::resolve::SamOperandConversion,
    ) -> Result<(), BodyCheckFailure> {
        let span = self.file.expr_span(argument);
        let info = self.info;
        let name = info
            .generated_class_names
            .conversions
            .get(&argument)
            .ok_or_else(|| {
                self.failure(span, BodyCheckFailureKind::UnnamedFunctionValueConversion)
            })?;
        self.record_class_name_provenance(&name.provenance, value);
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        conversion.source_suspend = conversion.suspend;
        conversion.operand = Some(crate::fir::FirSamOperandConversion {
            from: resolved(operand.from)?,
            to: resolved(operand.to)?,
            ordinal: name.ordinal,
            keeps_null: operand.keeps_null,
        });
        Ok(())
    }

    /// The checked FIR for a conversion to the functional interface `sam` selected, naming the
    /// abstract method it implements by that method's declaration identity. A provider member
    /// published without an identity cannot be named, so such a conversion is rejected.
    pub(super) fn published_sam_conversion(
        &self,
        span: Option<Span>,
        sam: &crate::symbol_resolver::SamSignature,
        nullable: bool,
        source_suspend: bool,
    ) -> Result<FirSamConversion, BodyCheckFailure> {
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        let resolved_all = |types: &[crate::types::Ty]| {
            types
                .iter()
                .copied()
                .map(resolved)
                .collect::<Result<Box<[_]>, _>>()
        };
        let method = |declaration| -> Result<_, BodyCheckFailure> {
            Ok(match declaration {
                Some(crate::symbol_resolver::SamMethodDeclaration::Module(declaration)) => {
                    Some(crate::fir::FirSamMethod::Declared(
                        crate::fir::ResolvedFunctionOverrideTarget::Module(
                            self.index
                                .callable_for_declaration(declaration)
                                .ok_or_else(|| {
                                    self.failure(
                                        span,
                                        BodyCheckFailureKind::MissingStableCallTarget,
                                    )
                                })?
                                .id,
                        ),
                    ))
                }
                Some(crate::symbol_resolver::SamMethodDeclaration::External(callable)) => {
                    Some(crate::fir::FirSamMethod::Declared(
                        crate::fir::ResolvedFunctionOverrideTarget::External(callable),
                    ))
                }
                Some(crate::symbol_resolver::SamMethodDeclaration::FunctionTypeInvoke) => {
                    Some(crate::fir::FirSamMethod::FunctionTypeInvoke)
                }
                None => None,
            })
        };
        let method_target = method(sam.declaration)?
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
        let frames = |declarations: &[crate::symbol_resolver::SamMethodFrame]| {
            declarations
                .iter()
                .map(|declaration| {
                    Ok(crate::fir::FirSamMethodFrame {
                        method: method(declaration.declaration)?,
                        parameters: resolved_all(&declaration.parameters)?,
                        result: resolved(declaration.result)?,
                        answers_function_invoke: declaration.answers_function_invoke,
                    })
                })
                .collect::<Result<Box<[_]>, BodyCheckFailure>>()
        };
        Ok(FirSamConversion {
            classifier: sam.internal,
            method: sam.method.as_str().into(),
            method_target,
            parameters: resolved_all(&sam.params)?,
            contravariant_parameters: sam.contravariant_params.clone().into_boxed_slice(),
            result: resolved(sam.ret)?,
            declared_parameters: resolved_all(&sam.declared_params)?,
            declared_result: resolved(sam.declared_ret)?,
            interface_parameters: resolved_all(&sam.interface_params)?,
            interface_result: resolved(sam.interface_ret)?,
            context_count: u32::try_from(sam.context_count)
                .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?,
            has_receiver: sam.has_receiver,
            suspend: sam.suspend,
            source_suspend,
            operand: None,
            requires_object_dispatch: sam.requires_object_dispatch,
            intersection_argument: sam.intersection_argument,
            overridden_results: resolved_all(&sam.overridden_results)?,
            dispatch_methods: frames(&sam.dispatch_methods)?,
            default_methods: frames(&sam.default_methods)?,
            nullable,
            kotlin_interface: sam.kotlin_interface,
            parameter_identities: sam.parameter_identities.clone(),
            type_parameters: sam
                .type_parameters
                .iter()
                .map(|parameter| {
                    Ok(crate::fir::FirSamTypeParameter {
                        name: parameter.name.as_str().into(),
                        bounds: parameter
                            .bounds
                            .iter()
                            .map(|&(ty, is_interface)| {
                                Ok(crate::fir::ResolvedTypeParameterBound {
                                    ty: resolved(ty)?,
                                    is_interface,
                                })
                            })
                            .collect::<Result<Box<[_]>, _>>()?,
                    })
                })
                .collect::<Result<Box<[_]>, _>>()?,
        })
    }
}

/// A conditional committed to exactly `Any` is checked once on its merged value. Any other declared
/// type reaches every branch (`is_value_boundary`), but kotlinc infers a conditional's result
/// against `Any` without pushing it down, so its branches keep their flexible types and the join
/// is what the not-null cast guards (`checkNotNull`, not the per-call `checkNotNullExpressionValue`).
fn merges_into_any(expression: &Expr, target: Ty) -> bool {
    matches!(expression, Expr::If { .. } | Expr::When { .. })
        && matches!(target.kind(), crate::types::TyKind::Obj(name, _) if crate::types::same(name, crate::types::wk::any()))
}

/// A conditional, a `try`, or a block producing its trailing value: the shapes whose value a
/// declared platform narrowing guards where it is produced rather than as a whole. kotlinc casts a
/// `try`'s body and each `catch` to the `try`'s expected type the way it casts `if`/`when` arms.
fn is_value_boundary(expression: &Expr) -> bool {
    matches!(
        expression,
        Expr::If { .. }
            | Expr::When { .. }
            | Expr::Elvis { .. }
            | Expr::Try { .. }
            | Expr::Block { .. }
    )
}

/// Publish the runtime erasure alongside the flow-selected type, before IR realization.
pub(super) fn checked_smart_cast(actual: ResolvedTy, to: ResolvedTy) -> FirConversionKind {
    FirConversionKind::SmartCast {
        to,
        same_erased_upper_bound: crate::erased_upper_bound::same_checked_type_erasure(
            actual.get(),
            to.get(),
        ),
        upcast: false,
    }
}
