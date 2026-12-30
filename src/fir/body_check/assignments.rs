//! Checked assignment convention calls.

use super::*;
use crate::resolve::CompoundAssignmentTarget;

/// How `receiver.name op= value` evaluates its receiver once.
pub(super) enum CompoundMemberReceiver {
    /// The receiver is saved in a local declared by this statement.
    Snapshot(FirStatementId),
    /// The receiver is a read of an immutable binding, repeated for the get and the set.
    StableRead,
}

impl BodyFirChecker<'_> {
    /// The `target.assign(value)` an overloaded `=` calls, inside the guard of a safe assignment.
    pub(super) fn overloaded_assignment_statement(
        &mut self,
        statement: StmtId,
        call: ExprId,
        origin: OriginId,
    ) -> Result<FirStatementId, BodyCheckFailure> {
        let call = match self.file.stmt(statement) {
            Stmt::AssignMember {
                receiver,
                safe: true,
                ..
            } => self.guarded_unit_call(*receiver, origin, |checker| checker.expression(call))?,
            _ => self.expression(call)?,
        };
        Ok(self.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(call),
        }))
    }

    /// `build_call` run only when `receiver` is present, which it reads once.
    fn guarded_unit_call(
        &mut self,
        receiver: ExprId,
        origin: OriginId,
        build_call: impl FnOnce(&mut Self) -> Result<FirExprId, BodyCheckFailure>,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let ty = ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type");
        let kind = self.guard_safe_index(receiver, origin, ty, build_call)?;
        Ok(self.body.add_expr(FirExpr { origin, ty, kind }))
    }

    pub(super) fn compound_assignment_statement(
        &mut self,
        statement: StmtId,
        target: CompoundAssignmentTarget,
        origin: OriginId,
    ) -> Result<FirStatementId, BodyCheckFailure> {
        let safe_receiver = match self.file.stmt(statement) {
            Stmt::AssignSafeIndex { receiver, .. } => Some(*receiver),
            Stmt::AssignMember {
                receiver,
                safe: true,
                ..
            } => Some(*receiver),
            _ => None,
        };
        let (receiver_source, argument_source) = match self.file.stmt(statement) {
            Stmt::Assign { value, .. }
            | Stmt::AssignMember { value, .. }
            | Stmt::AssignIndex { value, .. } => {
                let Expr::Binary { lhs, rhs, .. } = self.file.expr(*value) else {
                    return Err(self.failure(
                        self.file.stmt_spans.get(statement.0 as usize).copied(),
                        BodyCheckFailureKind::UnsupportedStatement(StatementForm::CompoundAssign),
                    ));
                };
                (*lhs, *rhs)
            }
            Stmt::CompoundAssign { target, value, .. } => (*target, *value),
            Stmt::AssignSafeIndex { value, .. } => {
                let Expr::Binary { lhs, rhs, .. } = self.file.expr(*value) else {
                    return Err(self.failure(
                        self.file.stmt_spans.get(statement.0 as usize).copied(),
                        BodyCheckFailureKind::UnsupportedStatement(StatementForm::CompoundAssign),
                    ));
                };
                (*lhs, *rhs)
            }
            Stmt::Local { .. }
            | Stmt::LocalLateinit { .. }
            | Stmt::LocalDelegate { .. }
            | Stmt::Destructure { .. }
            | Stmt::IncDec { .. }
            | Stmt::Return(_, _)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::While { .. }
            | Stmt::DoWhile { .. }
            | Stmt::For { .. }
            | Stmt::ForEach { .. }
            | Stmt::Expr(_)
            | Stmt::LocalFun(_)
            | Stmt::LocalClass(_)
            | Stmt::LocalTypeAlias(_) => {
                return Err(self.failure(
                    self.file.stmt_spans.get(statement.0 as usize).copied(),
                    BodyCheckFailureKind::UnsupportedStatement(StatementForm::CompoundAssign),
                ));
            }
        };
        let call = if let Some(receiver) = safe_receiver {
            self.guarded_unit_call(receiver, origin, |checker| {
                checker.in_place_assignment_expression(
                    statement,
                    receiver_source,
                    argument_source,
                    target,
                    origin,
                )
            })?
        } else {
            self.in_place_assignment_expression(
                statement,
                receiver_source,
                argument_source,
                target,
                origin,
            )?
        };
        Ok(self.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(call),
        }))
    }

    pub(super) fn in_place_assignment_expression(
        &mut self,
        statement: StmtId,
        receiver_source: ExprId,
        argument_source: ExprId,
        target: CompoundAssignmentTarget,
        origin: OriginId,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let span = self.file.stmt_spans.get(statement.0 as usize).copied();
        let receiver = self.expression(receiver_source)?;
        if let crate::resolve::ResolvedCall::LocalFunction(selected) = target.call.as_ref() {
            let call = self.local_operator_call_on_value(
                span,
                origin,
                crate::resolve::capture_field_order::CaptureReadSite::Stmt(statement),
                selected,
                receiver,
                std::slice::from_ref(&argument_source),
            )?;
            return Ok(self.body.add_expr(FirExpr {
                origin,
                ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
                kind: call,
            }));
        }
        if matches!(
            target.call.as_ref(),
            crate::resolve::ResolvedCall::MemberExtension { .. }
        ) {
            let mut call =
                self.with_operator_selection(receiver_source, Some(&target), |checker| {
                    checker.member_extension_operator_call_on_value(
                        receiver_source,
                        target.call.as_ref(),
                        receiver,
                        std::slice::from_ref(&argument_source),
                    )
                })?;
            self.guard_operator_extension_receiver(receiver_source, &mut call)?;
            return Ok(self.body.add_expr(FirExpr {
                origin,
                ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
                kind: FirExprKind::Call(call),
            }));
        }
        // Provider origin is linkage only: the selected `plusAssign`/`plus` may be declared in this
        // module or on the classpath (`MutableList.plusAssign`), and both must produce a checked
        // call. Routing through the shared operator-target mapping is what keeps a dependency
        // operator from being reported as a missing STABLE target — it never had one.
        let selected = self.selected_call_target(span, Some(target.call.as_ref()))?;
        if selected.vararg.is_some() || selected.value_parameters.len() != 1 {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        }
        let parameter_types = selected.parameter_types();
        let cause = self.statement_origin(statement)?;
        let mut arguments = selected
            .context_arguments
            .iter()
            .enumerate()
            .map(|(parameter, argument)| {
                let receiver = self.materialize_context_argument(
                    receiver_source,
                    cause,
                    argument.as_ref().ok_or_else(|| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?,
                )?;
                Ok(FirCallArgument::Expression {
                    parameter: u32::try_from(parameter).map_err(|_| {
                        self.failure(span, BodyCheckFailureKind::UnsupportedCallShape)
                    })?,
                    value: receiver.value,
                    conversion: receiver.conversion,
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()?;
        let argument = self.expression(argument_source)?;
        let conversion = self.selected_value_conversion(
            argument_source,
            argument,
            selected.value_parameters[0],
            cause,
        )?;
        arguments.push(FirCallArgument::Expression {
            parameter: u32::try_from(selected.context_arguments.len())
                .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?,
            value: argument,
            conversion,
        });
        let bound = FirReceiver {
            value: receiver,
            conversion: None,
        };
        let substitutions = self.operator_substitutions(span, &selected.target, &target)?;
        let mut call = FirCall {
            target: selected.target,
            dispatch_receiver: (!selected.extension).then_some(bound),
            extension_receiver: selected.extension.then_some(bound),
            parameter_types,
            arguments: arguments.into_boxed_slice(),
            substitutions,
            delegated_forwarder: None,
        };
        self.guard_operator_extension_receiver(receiver_source, &mut call)?;
        Ok(self.body.add_expr(FirExpr {
            origin,
            ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
            kind: FirExprKind::Call(call),
        }))
    }

    /// Bind the receiver of `receiver.name op= value` once, before the read inside `value`.
    ///
    /// An enclosing access increment has already substituted that receiver for every access in
    /// the block, including a prefix re-read after this write. A fresh local whose substitution
    /// is dropped at the end of the write would evaluate the receiver again on that re-read.
    ///
    /// An immutable binding or a singleton declaration already has a stable receiver identity.
    /// The member assignment reuses that checked read for its get and set; the first singleton
    /// read still initializes the object before the right operand is evaluated. Index operands
    /// retain their separately owned binding strategy.
    pub(super) fn bind_compound_member_receiver(
        &mut self,
        receiver: ExprId,
        name: &str,
        value: ExprId,
        origin: OriginId,
    ) -> Result<Option<CompoundMemberReceiver>, BodyCheckFailure> {
        if self.expression_substitutions.contains_key(&receiver)
            || !self.is_compound_member_assignment(receiver, name, value)
        {
            return Ok(None);
        }
        let bound = self.explicit_receiver(receiver)?;
        // A receiver the get and set both dispatch on unnarrowed is read without its smart cast.
        let bound = self.unnarrowed_receiver(receiver, bound)?;
        let initializer = bound.value;
        // A smart-cast receiver is a cast value rather than the binding itself, so it is saved.
        if bound.conversion.is_none()
            && (self.is_immutable_binding_read(initializer)
                || matches!(
                    self.body
                        .expr(initializer)
                        .map(|expression| &expression.kind),
                    Some(FirExprKind::SingletonValue { .. })
                ))
        {
            self.expression_substitutions.insert(receiver, initializer);
            return Ok(Some(CompoundMemberReceiver::StableRead));
        }
        let ty = match self.info.unnarrowed_dispatch_calls.get(&receiver) {
            Some(&unnarrowed) => ResolvedTy::new(unnarrowed).map_err(|error| {
                self.failure(
                    self.file.expr_span(receiver),
                    BodyCheckFailureKind::UnpublishableType(error),
                )
            })?,
            None => self.expression_type(receiver)?,
        };
        let target = self.allocate_local();
        self.body.record_foldable_temporary(target);
        let declaration = self.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Local {
                target,
                ty,
                mutable: false,
                lateinit: false,
                deferred: false,
                initializer: Some(initializer),
                conversion: bound.conversion,
            },
        });
        let replacement = self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: FirExprKind::ValueRead(target),
        });
        self.expression_substitutions.insert(receiver, replacement);
        Ok(Some(CompoundMemberReceiver::Snapshot(declaration)))
    }

    /// Bind the receiver and index operands of `array[indices] op= value` once, before the read
    /// inside `value`, and substitute every shared occurrence. An operand already substituted by an
    /// enclosing access is left alone; an immutable binding read
    /// ([`Self::is_immutable_binding_read`]) becomes its own substitution and takes no slot. Constant
    /// temporaries are folded during lowering after constant evaluation. The caller removes each
    /// returned substitution after the write and keeps the declarations.
    pub(super) fn bind_compound_index_operands(
        &mut self,
        array: ExprId,
        indices: &[ExprId],
        value: ExprId,
        origin: OriginId,
    ) -> Result<Vec<(ExprId, Option<FirStatementId>)>, BodyCheckFailure> {
        let mut bindings = Vec::new();
        if !self.is_compound_index_assignment(array, indices, value) {
            return Ok(bindings);
        }
        for operand in std::iter::once(array).chain(indices.iter().copied()) {
            if self.expression_substitutions.contains_key(&operand) {
                continue;
            }
            let initializer = self.expression(operand)?;
            if self.is_immutable_binding_read(initializer) {
                self.expression_substitutions.insert(operand, initializer);
                bindings.push((operand, None));
                continue;
            }
            let ty = self.expression_type(operand)?;
            let (declaration, replacement, target) = self.bind_temporary(origin, ty, initializer);
            self.body.record_foldable_temporary(target);
            self.expression_substitutions.insert(operand, replacement);
            bindings.push((operand, Some(declaration)));
        }
        Ok(bindings)
    }

    /// Whether `expression` is a plain read of a lexical `val`, a parameter, or a `this` receiver
    /// of this body or of an enclosing one: a value no evaluation between two reads can change.
    /// A counted loop's variable is not one: kotlinc's loop lowering makes it the induction
    /// variable, which its temporary folding sees as a `var`.
    ///
    /// A `val` a local classifier or a suspend lambda captured is not one: kotlinc's temporary
    /// survives once local declaration lowering has turned that read into a capture-field read,
    /// while a receiver is never saved in a temporary at all.
    pub(super) fn is_immutable_binding_read(&self, expression: FirExprId) -> bool {
        let immutable = |binding: &LocalBinding| !binding.mutable && !binding.lateinit;
        match self
            .body
            .expr(expression)
            .map(|expression| &expression.kind)
        {
            Some(
                FirExprKind::ImplicitReceiver { .. }
                | FirExprKind::EnclosingReceiver { .. }
                | FirExprKind::CapturedImplicitReceiver { .. },
            ) => true,
            // A local classifier's captured `this@Outer` is still that receiver, not a value.
            Some(
                FirExprKind::ClassStorageRead { owner, field }
                | FirExprKind::EnclosingClassStorageRead {
                    owner,
                    field,
                    shared_cell: false,
                    ..
                },
            ) => self
                .class_receivers
                .iter()
                .any(|binding| binding.owner == *owner && binding.field == *field),
            Some(FirExprKind::ValueRead(value)) => {
                !self.counted_loop_variables.contains(value)
                    && self
                        .scopes
                        .iter()
                        .flat_map(|scope| scope.values())
                        .any(|binding| binding.value == *value && immutable(binding))
            }
            // A callable lifted to a method receives its captures as parameters; a suspend lambda
            // is a class of its own and reads them from capture fields instead.
            Some(FirExprKind::CapturedValueRead {
                enclosing_depth,
                source,
            }) => {
                self.body.lifting_site().is_none_or(|site| site.lifted)
                    && self.outer_values.values().any(|(depth, binding)| {
                        depth == *enclosing_depth && binding.value == *source && immutable(&binding)
                    })
            }
            _ => false,
        }
    }

    /// Build a direct backing-field write with a checked RHS and any boundary conversion.
    pub(super) fn backing_field_write_kind(
        &mut self,
        target: crate::fir::PropertyId,
        dispatch_receiver: Option<FirReceiver>,
        value: ExprId,
        cause: OriginId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let expected = self
            .index
            .property(target)
            .and_then(|header| self.index.signature(header.declaration))
            .map(|signature| signature.result);
        let checked = self.expression(value)?;
        let conversion = match expected {
            Some(expected) => {
                self.selected_coerced_value_conversion(value, checked, expected, cause)?
            }
            None => None,
        };
        Ok(FirExprKind::BackingFieldWrite {
            target,
            dispatch_receiver,
            value: checked,
            conversion,
        })
    }

    /// The parser represents `receiver.name op= rhs` as a write whose value contains the matching
    /// read and deliberately reuses the same receiver expression identity.
    fn is_compound_member_assignment(&self, receiver: ExprId, name: &str, value: ExprId) -> bool {
        let Expr::Binary { lhs, .. } = self.file.expr(value) else {
            return false;
        };
        matches!(
            self.file.expr(*lhs),
            Expr::Member {
                receiver: read_receiver,
                name: read_name,
            } if *read_receiver == receiver && read_name == name
        )
    }
}
