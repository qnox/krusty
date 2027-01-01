//! The values a folded `KCallable.name` read binds but does not use.
//!
//! What such a read still evaluates follows the reference release. A value the release drops must
//! not be captured by the local function or local class that only writes it there.

use super::*;

/// The bare name written before `::` in `reference`, the receiver of a `name` read: the only
/// receiver that such a read can leave unevaluated. A call, a cast or any other receiver
/// expression runs and captures what it reads. `name` is a member of every callable reference, so
/// the read always selects `KCallable.name`.
pub(super) fn plain_read_value(file: &File, reference: ExprId) -> Option<ExprId> {
    if file.class_literal_references.contains(&reference.0) {
        return None;
    }
    let Expr::CallableRef { receiver, .. } = file.expr(reference) else {
        return None;
    };
    receiver.filter(|&value| matches!(file.expr(value), Expr::Name(_)))
}

/// The references of the file's `name` reads, and the names written as their receivers.
pub(super) fn of(file: &File) -> crate::fx_hash::HashSet<ExprId> {
    let mut receivers = crate::fx_hash::HashSet::default();
    for expression in &file.expr_arena {
        let Expr::Member { receiver, name } = expression else {
            continue;
        };
        if name != "name" || !matches!(file.expr(*receiver), Expr::CallableRef { .. }) {
            continue;
        }
        receivers.insert(*receiver);
        receivers.extend(plain_read_value(file, *receiver));
    }
    receivers
}

impl Checker<'_> {
    /// Record that `expression`, the name `name`, is a value a name read binds and drops.
    pub(super) fn note_dropped_value_read(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
    ) {
        let dropped = self.name_read_receivers.contains(&expression)
            && self
                .lookup(scope, name)
                .is_some_and(|local| self.drops_name_reads(scope, name, &local));
        if dropped {
            self.dropped_value_reads.insert(expression);
        }
    }

    /// Whether `expression` binds or reads a receiver only for a name read that drops it. A smart
    /// cast is evaluated, and before 2.5.0 so is every receiver but a `this` named `<this>`.
    pub(super) fn discards_receiver_read(&self, expression: ExprId) -> bool {
        self.name_read_receivers.contains(&expression)
            && !self.selected_value_smartcasts.contains_key(&expression)
            && !self.narrowed_this_member.contains_key(&expression)
            && !(self.file.language.name_read_keeps_bound_value_reads
                && self.labelled_lambda_receiver_reads.contains(&expression))
    }

    /// Whether a name read drops the read of the local `name`: a delegated read is a call and a
    /// smart-cast read is a cast, which every release evaluates.
    pub(super) fn drops_name_reads(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        local: &Local,
    ) -> bool {
        !self.file.language.name_read_keeps_bound_value_reads
            && local.delegate_storage_ty.is_none()
            && local.ty == local.declared_ty
            && scope.local_narrowing(name).is_none()
    }
}
