//! `++`, `--` and the augmented assignments of a local variable. Checked FIR keeps the shape of the
//! reads and writes they make, and the syntax says which operator wrote them, which kotlinc's IR
//! records on each element.

use super::function::{plugin_span, BodyEncoder, ValueSlot};
use super::Refusal;
use crate::diag::Span;
use crate::fir::{FirExprId, FirExprKind, FirStatementId, FirStatementKind};
use krusty_plugin_api::ir::{
    BlockIr, BlockOrigin, CallOrigin, ExpressionIr, ExpressionKind, StatementIr, UpdateOrigin,
    VariableIr,
};

/// What the syntax wrote where an update is.
#[derive(Clone, Copy)]
pub(super) struct Update {
    pub origin: UpdateOrigin,
    /// The variable written, before or after the operator.
    pub target: Span,
}

impl Update {
    pub(super) fn is_increment(self) -> bool {
        matches!(
            self.origin,
            UpdateOrigin::PrefixIncrement
                | UpdateOrigin::PrefixDecrement
                | UpdateOrigin::PostfixIncrement
                | UpdateOrigin::PostfixDecrement
        )
    }

    fn is_prefix(self) -> bool {
        matches!(
            self.origin,
            UpdateOrigin::PrefixIncrement | UpdateOrigin::PrefixDecrement
        )
    }

    /// The `++` or `--` of the increment written at `whole`.
    pub(super) fn operator_span(self, whole: Span) -> Span {
        if self.is_prefix() {
            Span::new(whole.lo, whole.lo + 2)
        } else {
            Span::new(whole.hi - 2, whole.hi)
        }
    }
}

impl BodyEncoder<'_, '_> {
    /// The block of an increment of a local variable written at `whole`, or `None` when `value`
    /// is not one: a block which saves the old value of a postfix form, writes the variable and
    /// yields the old or the new value.
    pub(super) fn local_increment(
        &mut self,
        value: FirExprId,
        update: Update,
        whole: Span,
    ) -> Result<Option<ExpressionIr>, Refusal> {
        let body = self.observed.body;
        let Some(expression) = body.expr(value) else {
            return Ok(None);
        };
        let FirExprKind::Block {
            statements,
            result: Some(result),
        } = &expression.kind
        else {
            return Ok(None);
        };
        let (temporary, write) = match &**statements {
            [write] => (None, *write),
            [temporary, write] => (Some(*temporary), *write),
            _ => return Ok(None),
        };
        let Some(write) = self.expression_statement(write) else {
            return Ok(None);
        };
        let Some(FirExprKind::ValueWrite {
            target,
            value: updated,
            conversion,
        }) = body.expr(write).map(|write| &write.kind)
        else {
            return Ok(None);
        };
        let saved = self.values.len();
        let encoded = (|| {
            let mut block = Vec::with_capacity(statements.len() + 1);
            if let Some(temporary) = temporary {
                block.push(self.saved_value(temporary, update, whole)?);
            }
            let target = self.value(*target, whole)?;
            let mut to = self.converted(*updated, *conversion, whole)?;
            let operator = plugin_span(self.offsets, update.operator_span(whole));
            let ExpressionKind::Call(call) = &mut to.kind else {
                return Err(self.refuse(whole, "an increment which is not a call"));
            };
            call.origin = CallOrigin::Update(update.origin);
            to.span = operator;
            if update.is_prefix() {
                if let Some(Some(operand)) = call.arguments.first_mut() {
                    self.as_updated_read(operand, update);
                }
            }
            let write_span = if update.is_prefix() {
                update.target
            } else {
                whole
            };
            block.push(StatementIr::Expression(ExpressionIr {
                span: plugin_span(self.offsets, write_span),
                kind: ExpressionKind::SetValue {
                    value: target,
                    to: Box::new(to),
                    origin: Some(update.origin),
                },
            }));
            let mut result = self.expression(*result)?;
            if update.is_prefix() {
                self.as_updated_read(&mut result, update);
            }
            block.push(StatementIr::Expression(result));
            Ok(ExpressionIr {
                span: plugin_span(self.offsets, whole),
                kind: ExpressionKind::Block(Box::new(BlockIr {
                    ty: self.ty(expression.ty.get(), whole)?,
                    origin: BlockOrigin::Update(update.origin),
                    statements: block,
                })),
            })
        })();
        self.values.truncate(saved);
        encoded.map(Some)
    }

    /// The variable a postfix form saves the old value in.
    fn saved_value(
        &mut self,
        statement: FirStatementId,
        update: Update,
        whole: Span,
    ) -> Result<StatementIr, Refusal> {
        let body = self.observed.body;
        let Some(FirStatementKind::Local {
            target,
            ty,
            initializer: Some(initializer),
            conversion,
            ..
        }) = body.statement(statement).map(|statement| &statement.kind)
        else {
            return Err(self.refuse(whole, "an increment which does not save its old value"));
        };
        let mut initializer = self.converted(*initializer, *conversion, whole)?;
        self.as_updated_read(&mut initializer, update);
        self.values.push(ValueSlot::Local(*target));
        Ok(StatementIr::Variable(VariableIr {
            span: plugin_span(self.offsets, whole),
            name: "<unary>".to_string(),
            ty: self.ty(ty.get(), whole)?,
            mutable: false,
            temporary: true,
            initializer: Some(initializer),
        }))
    }

    /// `write`, the encoding of the assignment an augmented assignment written at `whole` makes of
    /// a local variable.
    pub(super) fn augmented_write(
        &self,
        write: &mut ExpressionKind,
        update: Update,
        whole: Span,
    ) -> Result<(), Refusal> {
        let ExpressionKind::SetValue { to, origin, .. } = write else {
            return Err(self.refuse(whole, "an augmented assignment which is not a write"));
        };
        *origin = Some(update.origin);
        self.augmented_call(to, update, whole)
    }

    /// `call`, the operator an augmented assignment written at `whole` selected, such as `plus`
    /// or `plusAssign`: kotlinc gives it the statement's offsets and marks it and the read it
    /// starts from with the operator.
    pub(super) fn augmented_call(
        &self,
        call: &mut ExpressionIr,
        update: Update,
        whole: Span,
    ) -> Result<(), Refusal> {
        let ExpressionKind::Call(operator) = &mut call.kind else {
            return Err(self.refuse(whole, "an augmented assignment which is not a call"));
        };
        operator.origin = CallOrigin::Update(update.origin);
        call.span = plugin_span(self.offsets, whole);
        if let Some(Some(receiver)) = operator.arguments.first_mut() {
            self.as_updated_read(receiver, update);
        }
        Ok(())
    }

    /// `read` of the updated variable, when it is a plain one, as the update's own.
    fn as_updated_read(&self, read: &mut ExpressionIr, update: Update) {
        match &mut read.kind {
            ExpressionKind::GetValue(value) => {
                read.kind = ExpressionKind::GetUpdatedValue(*value, update.origin);
                read.span = plugin_span(self.offsets, update.target);
            }
            ExpressionKind::TypeOperator(operation) => {
                self.as_updated_read(&mut operation.argument, update);
            }
            _ => {}
        }
    }

    fn expression_statement(&self, statement: FirStatementId) -> Option<FirExprId> {
        match self.observed.body.statement(statement)?.kind {
            FirStatementKind::Expression(expression) => Some(expression),
            _ => None,
        }
    }
}
