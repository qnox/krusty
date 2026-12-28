//! Dropping the operand locals a dependency inline call's splice contract does not need.

use super::super::BodyLowering;
use crate::ir::{ExprId, IrExpr, IrTypeOp};

impl BodyLowering<'_> {
    /// Drop an operand local the splice contract does not need.
    ///
    /// A dependency inline call keeps its non-lambda operands in source-order locals so that a
    /// captured lambda operand can reference them. A root operand that is already a plain value —
    /// a local read or a constant — and is used exactly once by this very call needs no local of
    /// its own: re-reading it where the call consumes it is the same value in the same order. So
    /// does the last operand local whatever its value, unless it suspends. A receiver with no
    /// supplied value arguments can suspend in place: there is no intervening operand evaluation,
    /// and coroutine lowering still identifies the suspension within the receiver.
    /// Evaluating the folded value where the call consumes it still runs it after every surviving
    /// statement. The target then reads an `@InlineOnly` callee's argument in place as kotlinc does.
    /// A direct element of a vararg operand also folds back because the array is built when that
    /// argument is evaluated, so the element runs after the
    /// arguments before it and is stored into the array instead of into a local of its own.
    /// Keeping a foldable local costs a slot and a copy the reference compiler does not emit, and
    /// shifts every local the spliced body goes on to use.
    ///
    /// Only a value whose source is not written by any surviving statement qualifies, so folding it
    /// back cannot move a read across a write.
    pub(super) fn fold_back_unneeded_operand_locals(
        &mut self,
        statements: Vec<ExprId>,
        receiver: Option<ExprId>,
        args: Vec<ExprId>,
    ) -> (Vec<ExprId>, Option<ExprId>, Vec<ExprId>) {
        let reads_of = |lowering: &Self, slot: u32, expression: ExprId| -> usize {
            let mut seen = 0;
            lowering.for_each_value_read(expression, &mut |read| {
                if read == slot {
                    seen += 1;
                }
            });
            seen
        };
        let mut statements = statements;
        let mut receiver = receiver;
        let mut args = args;
        // Walk back from the last statement: an operand whose evaluation has effects folds back
        // only while it is the last statement left, so it still runs after every one before it.
        let mut index = statements.len();
        while index > 0 {
            index -= 1;
            let IrExpr::Variable {
                index: slot,
                init: Some(init),
                ..
            } = self.ir.expr(statements[index]).clone()
            else {
                continue;
            };
            // A representation coercion of a constant or of a local read (`4` read as `Int!`)
            // evaluates nothing of its own, so it folds back like the value it wraps.
            let mut plain = init;
            while let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } = self.ir.expr(plain)
            {
                plain = *arg;
            }
            let sole_receiver = || {
                args.is_empty()
                    && receiver
                        .is_some_and(|operand| self.reads_slot_through_coercions(operand, slot))
            };
            let source = match self.ir.expr(plain) {
                IrExpr::GetValue(source) => Some(*source),
                IrExpr::Const(_) => None,
                _ if index + 1 == statements.len()
                    && (sole_receiver()
                        || !self.operand_suspends(init)
                        || (receiver.is_some_and(|operand| {
                            self.reads_slot_through_coercions(operand, slot)
                        }) && args
                            .iter()
                            .all(|&argument| self.evaluates_nothing(argument)))) =>
                {
                    None
                }
                _ => continue,
            };
            // Replacement is a root call operand, or one direct element of its vararg array.
            // Require exactly one such read, and fail closed if the slot is also read by a nested
            // operand or surviving statement; otherwise removing the declaration would leave that
            // nested read dangling.
            let root_uses = args
                .iter()
                .chain(receiver.iter())
                .filter(|&&operand| self.reads_slot_through_coercions(operand, slot))
                .count();
            // One direct `GetValue` element of a vararg array is the same single use as a root
            // operand: folding it back evaluates the element while the array is filled.
            let element_uses = args
                .iter()
                .chain(receiver.iter())
                .map(|&operand| {
                    let IrExpr::Vararg { elements, .. } = self.ir.expr(operand) else {
                        return 0;
                    };
                    let elements = elements.clone();
                    elements
                        .iter()
                        .filter(|&&element| {
                            matches!(self.ir.expr(element), IrExpr::GetValue(read) if *read == slot)
                        })
                        .count()
                })
                .sum::<usize>();
            let all_uses: usize = args
                .iter()
                .chain(receiver.iter())
                .map(|&operand| reads_of(self, slot, operand))
                .sum::<usize>()
                + statements
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, &statement)| reads_of(self, slot, statement))
                    .sum::<usize>();
            let rewritten = source.is_some_and(|source| {
                statements.iter().enumerate().any(|(other, &statement)| {
                    other != index && self.writes_value(statement, source)
                })
            });
            let uses = root_uses + element_uses;
            if uses != 1 || all_uses != uses || rewritten {
                continue;
            }
            statements.remove(index);
            let mut vararg_elements = Vec::new();
            for operand in args.iter_mut().chain(receiver.iter_mut()) {
                if matches!(self.ir.expr(*operand), IrExpr::GetValue(read) if *read == slot) {
                    *operand = init;
                    continue;
                }
                // A coercion of the read stays, around the folded value.
                let mut wrapper = *operand;
                while let IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } = self.ir.expr(wrapper)
                {
                    if matches!(self.ir.expr(*arg), IrExpr::GetValue(read) if *read == slot) {
                        if let IrExpr::TypeOp { arg, .. } = &mut self.ir.exprs[wrapper as usize] {
                            *arg = init;
                        }
                        break;
                    }
                    wrapper = *arg;
                }
                let IrExpr::Vararg { elements, .. } = self.ir.expr(*operand) else {
                    continue;
                };
                let indexes = elements
                    .clone()
                    .into_iter()
                    .enumerate()
                    .filter(|(_, element)| {
                        matches!(self.ir.expr(*element), IrExpr::GetValue(read) if *read == slot)
                    })
                    .map(|(index, _)| index)
                    .collect::<Vec<_>>();
                if !indexes.is_empty() {
                    vararg_elements.push((*operand, indexes));
                }
            }
            for (operand, indexes) in vararg_elements {
                let IrExpr::Vararg { elements, .. } = &mut self.ir.exprs[operand as usize] else {
                    continue;
                };
                for index in indexes {
                    elements[index] = init;
                }
            }
        }
        (statements, receiver, args)
    }

    /// Whether evaluating `operand` runs nothing: a constant, a local read, a lambda literal or a
    /// callable reference that binds no value, under representation coercions. A suspending
    /// receiver evaluated ahead of such operands stays in its operand position, as kotlinc
    /// evaluates it, with nothing on the operand stack across its suspension.
    fn evaluates_nothing(&self, operand: ExprId) -> bool {
        match self.ir.expr(operand) {
            IrExpr::Const(_) | IrExpr::GetValue(_) | IrExpr::Lambda { .. } => true,
            IrExpr::CallableReference(reference) => {
                reference.captures.is_empty() && reference.bound_receiver.is_none()
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                ..
            } => self.evaluates_nothing(*arg),
            _ => false,
        }
    }

    /// Whether `operand` is a read of `slot`, possibly under representation coercions.
    fn reads_slot_through_coercions(&self, operand: ExprId, slot: u32) -> bool {
        let mut current = operand;
        loop {
            match self.ir.expr(current) {
                IrExpr::GetValue(read) => return *read == slot,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => current = *arg,
                _ => return false,
            }
        }
    }
}
