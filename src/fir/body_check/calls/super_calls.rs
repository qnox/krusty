//! Translation of checker-selected `super` calls into checked FIR.

use super::super::*;

impl BodyFirChecker<'_> {
    /// The function a `super` call selected: its current-module callable, or its dependency
    /// callable. A function selection with neither has no stable target to call. An accessor has
    /// no callable of its own; its [`crate::fir::FirSuperCallKind`] names its property instead.
    fn super_declaration(
        &self,
        span: Option<Span>,
        target: &crate::resolve::ResolvedSuperCall,
        kind: crate::fir::FirSuperCallKind,
    ) -> Result<Option<crate::fir::ResolvedFunctionOverrideTarget>, BodyCheckFailure> {
        if kind != crate::fir::FirSuperCallKind::Function {
            return Ok(None);
        }
        match (target.stable_declaration, target.external_declaration) {
            (Some(declaration), _) => self
                .index
                .callable_for_declaration(declaration)
                .map(|callable| crate::fir::ResolvedFunctionOverrideTarget::Module(callable.id)),
            (None, Some(external)) => Some(crate::fir::ResolvedFunctionOverrideTarget::External(
                external,
            )),
            (None, None) => None,
        }
        .map(Some)
        .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))
    }

    /// Check a `super`-qualified call against the supertype declaration the checker already selected.
    ///
    /// `super` is not a receiver expression: the recorded [`ImplicitReceiverSelection`] names which
    /// enclosing instance supplies `this` (a labeled `super@Outer` targets an outer one), and the
    /// callable is fixed to one supertype declaration, so dispatch must stay non-virtual.
    pub(in crate::fir::body_check) fn selected_super_call(
        &mut self,
        expression: ExprId,
        arguments: &[ExprId],
        target: &crate::resolve::ResolvedSuperCall,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let cause = self.expression_origin(expression)?;
        self.selected_super_call_at(
            span,
            cause,
            Some(expression),
            arguments,
            target,
            crate::fir::FirSuperCallKind::Function,
        )
    }

    /// Whether this `super` dispatch targets an enclosing class rather than the current storage
    /// owner (so JVM lowering needs an `access$...$s...` bridge on that outer class). Inside the
    /// class's own scope-scoped blocks (`with(x) { super.f() }`, member extensions, or receiver
    /// lambdas), the receiver is not the innermost stack rung (`!receiver.current`), yet execution
    /// still dispatches directly from the same class when inside that class's own methods.
    pub(in crate::fir::body_check) fn is_enclosing_super_dispatch(
        &self,
        receiver: &crate::resolve::ImplicitReceiverSelection,
    ) -> bool {
        if let (Some(current), Some(target)) = (self.current_storage_owner(), receiver.classifier) {
            if current == target {
                return false;
            }
            if self
                .index
                .declaration_anchor(current)
                .is_some_and(|anchor| {
                    anchor.kind == crate::fir::DeclarationKind::EnumEntry
                        && anchor.owner == Some(target)
                })
            {
                return false;
            }
            return true;
        }
        !receiver.current
    }

    /// The classifier whose instance supplies the receiver of the selected `super` access.
    pub(in crate::fir::body_check) fn super_dispatch_owner(
        &self,
        span: Option<Span>,
        target: &crate::resolve::ResolvedSuperCall,
    ) -> Result<crate::types::TypeName, BodyCheckFailure> {
        target
            .receiver
            .ty
            .non_null()
            .obj_internal()
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))
    }

    /// As [`Self::selected_super_call`], but for a site that is a STATEMENT rather than an
    /// expression (`super.p = v`, whose selected setter is an ordinary super call whose single
    /// argument is the assigned value).
    pub(in crate::fir::body_check) fn selected_super_call_at(
        &mut self,
        span: Option<Span>,
        cause: OriginId,
        expression: Option<ExprId>,
        arguments: &[ExprId],
        target: &crate::resolve::ResolvedSuperCall,
        kind: crate::fir::FirSuperCallKind,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let dispatch_receiver = self
            .materialize_implicit_receiver(cause, span, &target.receiver)?
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        let parameters = target
            .params
            .iter()
            .copied()
            .map(|parameter| {
                ResolvedTy::new(parameter).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let checked = match expression {
            Some(expression) => self
                .call_arguments_from(
                    expression,
                    arguments,
                    &target.params,
                    0,
                    ArgumentVararg::of_source_parameters(target.vararg_index),
                )?
                .into_vec(),
            None => {
                if arguments.len() != target.params.len() {
                    return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
                }
                arguments
                    .iter()
                    .enumerate()
                    .map(|(parameter, argument)| {
                        let value = self.expression(*argument)?;
                        Ok(FirCallArgument::Expression {
                            parameter: u32::try_from(parameter).map_err(|_| {
                                self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                            })?,
                            value,
                            conversion: self.selected_value_conversion(
                                *argument,
                                value,
                                parameters[parameter],
                                cause,
                            )?,
                        })
                    })
                    .collect::<Result<Vec<_>, BodyCheckFailure>>()?
            }
        };
        let result = ResolvedTy::new(target.ret)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let dispatch_owner = self.super_dispatch_owner(span, target)?;
        // The declaration's physical parameters derive the descriptor only for a source
        // declaration, which publishes none, and must then be parallel to the call's parameters.
        // A provider-described declaration keeps its own ABI shape (a dependency suspend member
        // ends with the classfile's CPS continuation), which the target consumes as published.
        if target.descriptor.is_empty() && target.physical_params.len() != parameters.len() {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        }
        let declaration_parameters = target
            .physical_params
            .iter()
            .copied()
            .map(|parameter| {
                ResolvedTy::new(parameter).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let declared_parameters = target
            .declared_params
            .as_deref()
            .map(|declared| {
                declared
                    .iter()
                    .map(|parameter| {
                        ResolvedTy::new(*parameter).map_err(|error| {
                            self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                        })
                    })
                    .collect::<Result<Box<[_]>, _>>()
            })
            .transpose()?;
        Ok(FirExprKind::Call(FirCall {
            target: FirCallTarget::Super {
                qualifier: target.qualifier,
                owner: target.owner,
                dispatch_owner,
                enclosing_dispatch: self.is_enclosing_super_dispatch(&target.receiver),
                kind,
                name: target.name.clone(),
                parameters: declaration_parameters.into_boxed_slice(),
                declared_parameters,
                result,
                interface: target.interface,
                realization: target.realization,
                descriptor: target.descriptor.clone(),
                physical_result: ResolvedTy::new(target.physical_ret).map_err(|error| {
                    self.failure(span, BodyCheckFailureKind::UnpublishableType(error))
                })?,
                declaration: self.super_declaration(span, target, kind)?,
                overridden_declarations: target.overridden_declarations.clone(),
                source_member: target.source_member,
                suspend: target.suspend,
            },
            dispatch_receiver: Some(dispatch_receiver),
            extension_receiver: None,
            parameter_types: parameters.into_boxed_slice(),
            arguments: checked.into_boxed_slice(),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        }))
    }
}
