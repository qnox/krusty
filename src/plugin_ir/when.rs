//! A checked `when` as fir2ir builds it: its subject in a variable the conditions read, several
//! conditions of one branch joined by `||`, a guard by `&&`, and a failing last branch where an
//! exhaustive `when` has no `else`.

use krusty_plugin_api::ir::{
    BlockIr, BlockOrigin, BranchIr, CallIr, CallOrigin, CallableIdentity, CallableKind, Callee,
    ExpressionIr, ExpressionKind, StatementIr, ValueId, VariableIr, WhenIr, WhenOrigin,
};

use super::function::{external_callable_identity, plugin_span, BodyEncoder, ValueSlot};
use super::operators::{and_when, bool_const, or_when};
use super::Refusal;
use crate::diag::Span;
use crate::fir::{
    FirConversion, FirExprId, FirExprKind, FirRuntimeFunction, FirStatementId, FirStatementKind,
    FirWhenBranch, FirWhenCondition, LocalValueId, OriginId,
};
use crate::types::{EqualityMode, Ty};

/// A checked `when` as the encoder reads it.
pub(super) struct CheckedWhen<'a> {
    pub(super) subject: Option<FirExprId>,
    pub(super) subject_variable: Option<LocalValueId>,
    pub(super) branches: &'a [FirWhenBranch],
    pub(super) result_ty: Ty,
    pub(super) deeply_exhaustive: bool,
    pub(super) subject_failure: Option<&'a FirRuntimeFunction>,
}

/// The variable that holds the subject, and the subject's checked type.
#[derive(Clone, Copy)]
struct Subject {
    expression: FirExprId,
    value: ValueId,
    ty: Ty,
}

impl BodyEncoder<'_, '_> {
    /// Whether a block of `statements` ending in `result` is `when (val name = …)`: the declaration
    /// of the subject and the `when` that reads it.
    pub(super) fn declared_when_subject(
        &self,
        statements: &[FirStatementId],
        result: Option<FirExprId>,
    ) -> bool {
        let body = self.observed.body;
        let declared = match statements {
            [only] => match body.statement(*only).map(|statement| &statement.kind) {
                Some(FirStatementKind::Local { target, .. }) => *target,
                _ => return false,
            },
            _ => return false,
        };
        matches!(
            result.and_then(|result| body.expr(result)).map(|node| &node.kind),
            Some(FirExprKind::When {
                subject_variable: Some(variable),
                ..
            }) if *variable == declared
        )
    }

    /// The result of a `when` or `if` branch. A statement written without braces is the branch's
    /// result itself, not a block around it.
    pub(super) fn branch_result(
        &mut self,
        value: FirExprId,
        conversion: Option<FirConversion>,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        match self
            .unbraced_statement(value)
            .filter(|_| conversion.is_none())
        {
            Some(statement) => self.expression(statement),
            None => self.converted(value, conversion, span),
        }
    }

    /// A branch's result in a `when` that has no value.
    fn discarded_branch_result(
        &mut self,
        value: FirExprId,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        match self.unbraced_statement(value) {
            Some(statement) => self.discarded(statement, span),
            None => self.discarded(value, span),
        }
    }

    /// The statement an unbraced branch is, which the body holds as a block of one.
    fn unbraced_statement(&self, value: FirExprId) -> Option<FirExprId> {
        let body = self.observed.body;
        let node = body.expr(value)?;
        let FirExprKind::Block {
            statements,
            result: None,
        } = &node.kind
        else {
            return None;
        };
        let [only] = statements.as_ref() else {
            return None;
        };
        let FirStatementKind::Expression(expression) = body.statement(*only)?.kind else {
            return None;
        };
        let block = self.span(node.origin).ok()?;
        let written = self.span(body.expr(expression)?.origin).ok()?;
        (block == written).then_some(expression)
    }

    pub(super) fn when_expression(
        &mut self,
        when: CheckedWhen<'_>,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let saved = self.values.len();
        let reads = self.subject_reads.len();
        let encoded = self.when_branches(when, span);
        self.values.truncate(saved);
        self.subject_reads.truncate(reads);
        encoded
    }

    fn when_branches(
        &mut self,
        when: CheckedWhen<'_>,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ir_span = plugin_span(self.offsets, self.calls.expanded_span(span));
        let mut declaration = None;
        let subject = match (when.subject, when.subject_variable) {
            (None, _) => None,
            // `when (val name = …)`: the enclosing block declares the variable.
            (Some(expression), Some(variable)) => Some(Subject {
                expression,
                value: self.value(variable, span)?,
                ty: self.subject_ty(expression, span)?,
            }),
            (Some(expression), None) => {
                let (variable, subject) = self.when_temporary(expression, span)?;
                declaration = Some(variable);
                Some(subject)
            }
        };
        let has_else = when
            .branches
            .iter()
            .any(|branch| branch.conditions.is_empty() && branch.guard.is_none());
        // A `when` that can fall through has no value, so no branch's value is used.
        let discards = !has_else && !when.deeply_exhaustive;
        let mut branches = Vec::with_capacity(when.branches.len() + 1);
        for branch in when.branches {
            let condition = self.when_condition(branch, subject)?;
            let result = if discards {
                self.discarded_branch_result(branch.result, span)?
            } else {
                self.branch_result(branch.result, None, span)?
            };
            let condition = match condition {
                Some(condition) => condition,
                None => bool_const(result.span, true),
            };
            branches.push(BranchIr {
                span: krusty_plugin_api::ir::Span {
                    start: condition.span.start,
                    end: result.span.end,
                },
                condition,
                result,
            });
        }
        if when.deeply_exhaustive && !has_else {
            let result = self.when_failure(when.subject_failure, subject, ir_span, span)?;
            branches.push(BranchIr {
                span: ir_span,
                condition: bool_const(ir_span, true),
                result,
            });
        }
        // fir2ir types a `when` by its checked result only where it is exhaustive.
        let ty = self.ty(
            if when.deeply_exhaustive {
                when.result_ty
            } else {
                Ty::Unit
            },
            span,
        )?;
        let expression = ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::When(Box::new(WhenIr {
                ty,
                origin: WhenOrigin::When,
                branches,
            })),
        };
        Ok(match declaration {
            None => expression,
            Some(variable) => ExpressionIr {
                span: ir_span,
                kind: ExpressionKind::Block(Box::new(BlockIr {
                    ty: self.ty(when.result_ty, span)?,
                    origin: BlockOrigin::When,
                    statements: vec![variable, StatementIr::Expression(expression)],
                })),
            },
        })
    }

    fn subject_ty(&self, expression: FirExprId, span: Span) -> Result<Ty, Refusal> {
        self.observed
            .body
            .expr(expression)
            .map(|node| node.ty.get())
            .ok_or_else(|| self.refuse(span, "a `when` subject missing from its body"))
    }

    /// fir2ir's temporary holding the subject `expression`.
    fn when_temporary(
        &mut self,
        expression: FirExprId,
        span: Span,
    ) -> Result<(StatementIr, Subject), Refusal> {
        let ty = self.subject_ty(expression, span)?;
        let initializer = self.expression(expression)?;
        let value = ValueId(self.values.len() as u32);
        self.values.push(ValueSlot::Temporary);
        let name = format!("tmp{}_subject", self.temporaries);
        self.temporaries += 1;
        let variable = StatementIr::Variable(VariableIr {
            span: initializer.span,
            name,
            ty: self.ty(ty, span)?,
            mutable: false,
            temporary: true,
            initializer: Some(initializer),
        });
        let subject = Subject {
            expression,
            value,
            ty,
        };
        Ok((variable, subject))
    }

    /// What `branch` tests, or `None` for `else`.
    fn when_condition(
        &mut self,
        branch: &FirWhenBranch,
        subject: Option<Subject>,
    ) -> Result<Option<ExpressionIr>, Refusal> {
        let mut conditions = Vec::with_capacity(branch.conditions.len());
        for condition in branch.conditions.iter() {
            conditions.push(match *condition {
                FirWhenCondition::SubjectEquals {
                    candidate,
                    mode,
                    numeric,
                    nullable_ieee754,
                } => self.subject_equals(
                    candidate,
                    mode,
                    numeric.is_some(),
                    nullable_ieee754.map(|ty| ty.get()),
                    subject,
                    branch.origin,
                )?,
                FirWhenCondition::Predicate(candidate) => {
                    if let Some(subject) = subject {
                        let span = self.condition_span(candidate, branch.origin)?;
                        self.subject_reads
                            .push((subject.expression, subject.value, span));
                    }
                    self.expression(candidate)?
                }
            });
        }
        // fir2ir joins a branch's conditions from the right.
        let mut condition = conditions.pop();
        while let Some(earlier) = conditions.pop() {
            condition = condition.map(|later| or_when(earlier.span, earlier, later));
        }
        let Some(guard) = branch.guard else {
            return Ok(condition);
        };
        let guard = self.expression(guard)?;
        Ok(Some(match condition {
            Some(condition) => and_when(condition.span, condition, guard),
            None => guard,
        }))
    }

    fn condition_span(
        &self,
        candidate: FirExprId,
        branch: OriginId,
    ) -> Result<krusty_plugin_api::ir::Span, Refusal> {
        let origin = self
            .observed
            .body
            .expr(candidate)
            .map_or(branch, |node| node.origin);
        let span = self.span(origin).or_else(|_| self.span(branch))?;
        Ok(plugin_span(self.offsets, self.calls.expanded_span(span)))
    }

    /// `subject == candidate`, both at the condition's offsets.
    fn subject_equals(
        &mut self,
        candidate: FirExprId,
        mode: EqualityMode,
        converted: bool,
        nullable_ieee754: Option<Ty>,
        subject: Option<Subject>,
        branch: OriginId,
    ) -> Result<ExpressionIr, Refusal> {
        let span = self.span(branch)?;
        let Some(subject) = subject else {
            return Err(self.refuse(span, "a `when` condition without its subject"));
        };
        if converted {
            return Err(self.refuse(span, "a `when` comparison that converts its operands"));
        }
        let at = self.condition_span(candidate, branch)?;
        let candidate_ty = self
            .observed
            .body
            .expr(candidate)
            .map(|node| node.ty.get())
            .ok_or_else(|| self.refuse(span, "a `when` condition missing from its body"))?;
        let operands = match nullable_ieee754 {
            Some(operand) => (operand, operand),
            None => (subject.ty, candidate_ty),
        };
        let mode = if nullable_ieee754.is_some() {
            EqualityMode::Ieee754
        } else {
            mode
        };
        let candidate = self.expression(candidate)?;
        let read = ExpressionIr {
            span: at,
            kind: ExpressionKind::GetValue(subject.value),
        };
        self.equality_call(
            mode,
            operands,
            CallOrigin::Eqeq,
            (read, candidate),
            at,
            span,
        )
    }

    /// The call an exhaustive `when` without `else` fails with, which gets the subject where the
    /// checker selected a function that takes it.
    fn when_failure(
        &mut self,
        selected: Option<&FirRuntimeFunction>,
        subject: Option<Subject>,
        at: krusty_plugin_api::ir::Span,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let (identity, arguments) = match (selected, subject) {
            (Some(function), Some(subject)) => {
                let platform = self.observed.symbols.semantic_platform();
                let Some(realization) = platform.external_callable(function.function) else {
                    return Err(
                        self.refuse(span, "a failure function the platform does not describe")
                    );
                };
                let (identity, _) = external_callable_identity(platform, &realization, None)
                    .map_err(|what| self.refuse(span, what))?;
                let read = ExpressionIr {
                    span: at,
                    kind: ExpressionKind::GetValue(subject.value),
                };
                (identity, vec![Some(read)])
            }
            (Some(_), None) => {
                return Err(self.refuse(span, "a `when` failure without its subject"))
            }
            (None, _) => (
                CallableIdentity {
                    kind: CallableKind::Function {
                        name: "noWhenBranchMatchedException".into(),
                    },
                    package: "kotlin.internal.ir".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: Vec::new(),
                },
                Vec::new(),
            ),
        };
        Ok(ExpressionIr {
            span: at,
            kind: ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(identity)),
                origin: CallOrigin::None,
                ty: self.ty(Ty::Nothing, span)?,
                type_arguments: Vec::new(),
                arguments,
            })),
        })
    }
}
