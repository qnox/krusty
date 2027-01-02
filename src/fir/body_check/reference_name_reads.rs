//! A `KCallable.name` read of a reference literal that kotlinc replaces by the name it reads.
//!
//! The reference is never created, but the value it binds may still be evaluated and discarded.
//! Which reads survive follows the reference release: from 2.5.0 only a value that is not a plain
//! read (a call, a cast, an object instance) is evaluated; before 2.5.0 every value is, except a
//! `this` kotlinc names `<this>`. The difference is visible in what an enclosing lambda or local
//! function captures.

use super::*;
use crate::frontend::{NameReadReceiver, ReferenceNameRead};

impl BodyFirChecker<'_> {
    pub(super) fn reference_name_read(
        &mut self,
        read: ExprId,
        replacement: ReferenceNameRead,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let name = FirExprKind::Constant(FirConstant::String(crate::kt_string::KtString::from(
            &*replacement.name,
        )));
        let Some(value) = self.evaluated_name_read_receiver(read, replacement.receiver)? else {
            return Ok(name);
        };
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

    /// The bound value a folded name read still evaluates, if any. A value that is not evaluated
    /// is never checked into FIR, so nothing captures it.
    fn evaluated_name_read_receiver(
        &mut self,
        read: ExprId,
        receiver: Option<NameReadReceiver>,
    ) -> Result<Option<FirExprId>, BodyCheckFailure> {
        let keeps_reads = self.file.language.name_read_keeps_bound_value_reads;
        match receiver {
            None => Ok(None),
            Some(NameReadReceiver::Singleton(classifier)) => {
                Ok(Some(self.reference_singleton(read, classifier)?))
            }
            Some(NameReadReceiver::Implicit(reference)) => {
                if self.discards_this(reference) {
                    return Ok(None);
                }
                let receiver = self.implicit_receiver(reference)?.ok_or_else(|| {
                    self.failure(
                        self.file.expr_span(reference),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?;
                Ok(Some(receiver.value))
            }
            Some(NameReadReceiver::Expression(receiver)) => {
                let written_this = !self.file.is_escaped_name_expr(receiver)
                    && matches!(
                        self.file.expr(receiver),
                        Expr::Name(name) if name == "this" || name.starts_with("this@")
                    );
                // A smart-cast value is a cast of the read, which is not a plain read.
                let smart_cast = self.info.selected_value_smartcasts.contains_key(&receiver);
                let dropped = if written_this {
                    self.discards_this(receiver)
                } else {
                    !keeps_reads && !smart_cast && self.reads_bound_value(receiver)?
                };
                if dropped {
                    return Ok(None);
                }
                let value = self.expression(receiver)?;
                // A literal receiver has no effect to keep, so the read is the constant name,
                // which kotlinc folds further (`"s"::length.name == "length"`).
                let literal = matches!(
                    self.body.expr(value).map(|value| &value.kind),
                    Some(FirExprKind::Constant(_))
                );
                Ok((!literal).then_some(value))
            }
        }
    }

    /// Whether the `this` that `expression` reads or binds is dropped by this release. An object's
    /// `this` read in a lambda or local function, and an object reached from outside itself, are
    /// instance loads rather than `this`.
    fn discards_this(&self, expression: ExprId) -> bool {
        let nested = self.body.local_callable().is_some();
        let object_instance = self
            .info
            .implicit_receiver_selections
            .get(&expression)
            .is_some_and(|selected| {
                selected.singleton.is_some() || (nested && selected.object_receiver.is_some())
            });
        let smart_cast = self
            .info
            .selected_value_smartcasts
            .contains_key(&expression)
            || self.info.narrowed_this_member.contains_key(&expression);
        !object_instance
            && !smart_cast
            && !(self.file.language.name_read_keeps_bound_value_reads
                && self
                    .info
                    .labelled_lambda_receiver_reads
                    .contains(&expression))
    }

    /// Whether the written receiver only reads a binding: a local, a parameter or a captured
    /// value. A delegated local, a backing field and an object instance are not such reads.
    fn reads_bound_value(&self, receiver: ExprId) -> Result<bool, BodyCheckFailure> {
        let Expr::Name(name) = self.file.expr(receiver) else {
            return Ok(false);
        };
        if matches!(
            self.info.expr_lowers.get(&receiver),
            Some(ExprLowering::BackingFieldRead { .. } | ExprLowering::SingletonValue(_))
        ) {
            return Ok(false);
        }
        Ok(self.active_class_storage_read(receiver)?.is_some()
            || matches!(
                self.lexical_binding(name),
                Some(
                    outer_values::LexicalBinding::Local(_)
                        | outer_values::LexicalBinding::OuterValue { .. }
                        | outer_values::LexicalBinding::ClassValue(_)
                )
            ))
    }
}
