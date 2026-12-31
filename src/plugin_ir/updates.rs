//! `++`, `--` and the augmented assignments of a local variable or a property. Checked FIR keeps the
//! reads and writes they make, and the syntax says which operator wrote them, which kotlinc's IR
//! records on each element.

use super::function::{plugin_span, BodyEncoder, ValueSlot};
use super::Refusal;
use crate::diag::Span;
use crate::fir::{FirExpr, FirExprId, FirExprKind, FirStatementId, FirStatementKind, LocalValueId};
use crate::types::Ty;
use krusty_plugin_api::ir::{
    BlockIr, BlockOrigin, CallOrigin, ExpressionIr, ExpressionKind, StatementIr, UpdateOrigin,
    ValueId, VariableIr,
};

/// The value `read` reads, under its casts.
fn updated_value(read: &ExpressionIr) -> &ExpressionKind {
    match &read.kind {
        ExpressionKind::TypeOperator(operation) => updated_value(&operation.argument),
        kind => kind,
    }
}

/// The property write an update makes, and the variables checked FIR saves values in on the way
/// there.
struct PropertyUpdate {
    write: FirExprId,
    saved: Vec<(LocalValueId, FirExprId)>,
}

/// What the syntax wrote where an update is.
#[derive(Clone, Copy)]
pub(super) struct Update {
    pub origin: UpdateOrigin,
    /// The variable or property written, before or after the operator.
    pub target: Span,
    /// For a property written through a receiver, where the receiver and the name stand.
    pub written: Option<Written>,
}

#[derive(Clone, Copy)]
pub(super) struct Written {
    pub receiver: Span,
    /// The first offset of the property's name.
    pub name: u32,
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

    /// A read of the property through its getter.
    fn read_span(self) -> Span {
        Span::new(
            self.written.map_or(self.target.lo, |written| written.name),
            self.target.hi,
        )
    }

    /// The write of the property through its setter, by the update written at `whole`.
    fn write_span(self, whole: Span) -> Span {
        Span::new(
            self.written.map_or(self.target.lo, |written| written.name),
            whole.hi,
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
        let Some(Some(receiver)) = operator.arguments.first_mut() else {
            return Err(self.refuse(whole, "an augmented assignment without a receiver"));
        };
        self.as_updated_read(receiver, update);
        if !matches!(updated_value(receiver), ExpressionKind::GetUpdatedValue(..)) {
            return Err(self.refuse(
                whole,
                "an augmented assignment operator called on a property",
            ));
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

    /// The elements of an update of a property written at `whole`, or `None` when `value` is not
    /// one. kotlinc calls the getter and the setter on one receiver, saved in a variable unless it
    /// is `this` or an object, and a postfix form saves the old value too.
    pub(super) fn property_update(
        &mut self,
        value: FirExprId,
        update: Update,
        whole: Span,
    ) -> Result<Option<ExpressionIr>, Refusal> {
        let mut saved = Vec::new();
        let Some(write) = self.find_property_write(value, &mut saved) else {
            return Ok(None);
        };
        let outer = self.values.len();
        let encoded = self.encode_property_update(PropertyUpdate { write, saved }, update, whole);
        self.values.truncate(outer);
        encoded.map(Some)
    }

    fn find_property_write(
        &self,
        id: FirExprId,
        saved: &mut Vec<(LocalValueId, FirExprId)>,
    ) -> Option<FirExprId> {
        match &self.observed.body.expr(id)?.kind {
            FirExprKind::PropertyWrite { .. } => Some(id),
            FirExprKind::Block { statements, result } => {
                for &statement in statements.iter() {
                    match &self.observed.body.statement(statement)?.kind {
                        FirStatementKind::Local {
                            target,
                            initializer: Some(initializer),
                            ..
                        } => saved.push((*target, *initializer)),
                        FirStatementKind::Expression(expression) => {
                            if let Some(write) = self.find_property_write(*expression, saved) {
                                return Some(write);
                            }
                        }
                        _ => {}
                    }
                }
                self.find_property_write((*result)?, saved)
            }
            _ => None,
        }
    }

    /// The type of the property read an update starts from: the old value a postfix form saves,
    /// and otherwise the read the operator is called on.
    fn updated_read_type(
        &self,
        updated: &FirExpr,
        saved: &[(LocalValueId, FirExprId)],
    ) -> Option<Ty> {
        let body = self.observed.body;
        let read_type = |id: FirExprId| {
            let read = body.expr(id)?;
            matches!(read.kind, FirExprKind::PropertyRead { .. }).then(|| read.ty.get())
        };
        let mut operand = match &updated.kind {
            FirExprKind::Call(call) => {
                call.extension_receiver
                    .as_ref()
                    .or(call.dispatch_receiver.as_ref())?
                    .value
            }
            FirExprKind::Unary { operand, .. } => *operand,
            FirExprKind::Binary { lhs, .. } => *lhs,
            _ => return None,
        };
        while let Some(FirExprKind::ImplicitConversion { value, .. }) =
            body.expr(operand).map(|operand| &operand.kind)
        {
            operand = *value;
        }
        match body.expr(operand).map(|operand| &operand.kind)? {
            FirExprKind::ValueRead(local) => saved
                .iter()
                .find(|(saved, _)| saved == local)
                .and_then(|&(_, initializer)| read_type(initializer)),
            _ => read_type(operand),
        }
    }

    fn encode_property_update(
        &mut self,
        property: PropertyUpdate,
        update: Update,
        whole: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let body = self.observed.body;
        let Some(FirExprKind::PropertyWrite {
            target,
            dispatch_receiver,
            extension_receiver: None,
            context_arguments,
            value,
            conversion,
            substitutions,
            ..
        }) = body.expr(property.write).map(|write| &write.kind)
        else {
            return Err(self.refuse(whole, "an update of an extension property"));
        };
        if !context_arguments.is_empty() || !substitutions.is_empty() {
            return Err(self.refuse(
                whole,
                "an update of a property with context or type arguments",
            ));
        }
        let Some(updated) = body.expr(*value) else {
            return Err(self.refuse(whole, "an update without a value"));
        };
        // The type the property is read as. The operator's result may be a subtype of it.
        let Some(ty) = self.updated_read_type(updated, &property.saved) else {
            return Err(self.refuse(whole, "an update without a read of its property"));
        };

        // A receiver checked FIR saved is read back through that variable; the value it saved is
        // the receiver written.
        let mut receiver = *dispatch_receiver;
        let mut hidden_receiver = None;
        if let Some(receiver) = &mut receiver {
            if let Some(FirExprKind::ValueRead(local)) =
                body.expr(receiver.value).map(|value| &value.kind)
            {
                if let Some(&(_, initializer)) =
                    property.saved.iter().find(|(saved, _)| saved == local)
                {
                    hidden_receiver = Some(*local);
                    receiver.value = initializer;
                }
            }
        }
        let saves_receiver = receiver.as_ref().is_some_and(|receiver| {
            update.written.is_some_and(|written| {
                !self.calls.is_explicit_this(written.receiver)
                    && !matches!(
                        body.expr(receiver.value).map(|value| &value.kind),
                        Some(FirExprKind::SingletonValue { .. })
                    )
            })
        });

        let mut read = self.property_call(target, receiver.as_ref(), None, ty, whole)?;
        read.origin = CallOrigin::Update(update.origin);
        let receiver_span = update
            .written
            .map_or(update.target, |written| written.receiver);
        if let (Some(_), Some(Some(argument))) = (&receiver, read.arguments.first_mut()) {
            argument.span = plugin_span(self.offsets, receiver_span);
        }
        let mut block = Vec::new();
        if saves_receiver {
            let (Some(receiver), Some(Some(argument))) = (&receiver, read.arguments.first_mut())
            else {
                return Err(self.refuse(whole, "an update without its receiver"));
            };
            let ty = body
                .expr(receiver.value)
                .map(|value| value.ty.get())
                .ok_or_else(|| self.refuse(whole, "an update without its receiver"))?;
            let slot = ValueId(self.values.len() as u32);
            let saved = std::mem::replace(
                argument,
                ExpressionIr {
                    span: plugin_span(self.offsets, receiver_span),
                    kind: ExpressionKind::GetValue(slot),
                },
            );
            let span = if update.is_increment() {
                whole
            } else {
                update.target
            };
            block.push(StatementIr::Variable(VariableIr {
                span: plugin_span(self.offsets, span),
                name: "<receiver>".to_string(),
                ty: self.ty(ty, whole)?,
                mutable: false,
                temporary: true,
                initializer: Some(saved),
            }));
            self.values
                .push(hidden_receiver.map_or(ValueSlot::Temporary, ValueSlot::Local));
        }
        let get = ExpressionIr {
            span: plugin_span(self.offsets, update.read_span()),
            kind: ExpressionKind::Call(Box::new(read.clone())),
        };

        let postfix = update.is_increment() && !update.is_prefix();
        let mut old_value = None;
        if postfix {
            let slot = ValueId(self.values.len() as u32);
            block.push(StatementIr::Variable(VariableIr {
                span: plugin_span(self.offsets, whole),
                name: "<unary>".to_string(),
                ty: self.ty(ty, whole)?,
                mutable: false,
                temporary: true,
                initializer: Some(get.clone()),
            }));
            let hidden = property.saved.iter().find(|(saved, initializer)| {
                Some(*saved) != hidden_receiver
                    && matches!(
                        body.expr(*initializer).map(|value| &value.kind),
                        Some(FirExprKind::PropertyRead { .. })
                    )
            });
            self.values
                .push(hidden.map_or(ValueSlot::Temporary, |&(local, _)| ValueSlot::Local(local)));
            old_value = Some(ExpressionIr {
                span: plugin_span(self.offsets, whole),
                kind: ExpressionKind::GetValue(slot),
            });
        }

        let mut to = self.converted(*value, *conversion, whole)?;
        let ExpressionKind::Call(operator) = &mut to.kind else {
            return Err(self.refuse(whole, "an update which is not a call"));
        };
        operator.origin = CallOrigin::Update(update.origin);
        let Some(Some(operand)) = operator.arguments.first_mut() else {
            return Err(self.refuse(whole, "an update operator without a receiver"));
        };
        *operand = old_value.clone().unwrap_or_else(|| get.clone());
        to.span = plugin_span(
            self.offsets,
            if update.is_increment() {
                update.operator_span(whole)
            } else {
                whole
            },
        );

        let mut write = self.property_call(
            target,
            receiver.as_ref(),
            Some((*value, *conversion)),
            Ty::Unit,
            whole,
        )?;
        write.origin = CallOrigin::Update(update.origin);
        if receiver.is_some() {
            // The setter's receiver is the getter's.
            let (Some(set), Some(Some(got))) =
                (write.arguments.first_mut(), read.arguments.first())
            else {
                return Err(self.refuse(whole, "an update without its receiver"));
            };
            *set = Some(got.clone());
        }
        let Some(assigned) = write.arguments.last_mut() else {
            return Err(self.refuse(whole, "a property write without a value"));
        };
        *assigned = Some(to);
        let write = ExpressionIr {
            span: plugin_span(self.offsets, update.write_span(whole)),
            kind: ExpressionKind::Call(Box::new(write)),
        };

        if !update.is_increment() && block.is_empty() {
            return Ok(write);
        }
        block.push(StatementIr::Expression(write));
        if update.is_increment() {
            block.push(StatementIr::Expression(old_value.unwrap_or(get)));
        }
        let block_ty = if update.is_increment() { ty } else { Ty::Unit };
        Ok(ExpressionIr {
            span: plugin_span(self.offsets, whole),
            kind: ExpressionKind::Block(Box::new(BlockIr {
                ty: self.ty(block_ty, whole)?,
                origin: BlockOrigin::Update(update.origin),
                statements: block,
            })),
        })
    }
}
