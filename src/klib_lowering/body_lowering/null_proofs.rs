//! The non-null proofs the conditions of a body establish for the immutable values they test.
//!
//! kotlinc serializes the smart cast of a stable value to a non-null type as the bare read, with no
//! `IMPLICIT_CAST`, so the narrowing is a fact of the surrounding control flow: the branch an
//! `x != null` test guards, the right operand of `x != null && …`, and the rest of a block after
//! `if (x == null) return`. Lowering carries those facts as [`NullProvenRead`]s while it lowers the
//! code they hold for, and a read crosses to its non-null view only inside one.

use super::safe_calls::NullProvenRead;
use super::BodyLowering;
use crate::metadata::klib_ir::tree::{KlibIrExprId, KlibIrExprKind, KlibIrStatement};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbolKind};

use super::super::ir_builtins::{BuiltinCallDisposition, BuiltinOperator};

impl BodyLowering<'_> {
    /// The reads `condition` proves non-null when it evaluates to `outcome`.
    pub(super) fn condition_proofs(
        &self,
        condition: KlibIrExprId,
        outcome: bool,
    ) -> Vec<NullProvenRead> {
        let mut proofs = Vec::new();
        self.collect_condition_proofs(condition, outcome, &mut proofs);
        proofs
    }

    fn collect_condition_proofs(
        &self,
        condition: KlibIrExprId,
        outcome: bool,
        proofs: &mut Vec<NullProvenRead>,
    ) {
        match &self.arena.expr(condition).kind {
            KlibIrExprKind::Call {
                access,
                super_qualifier: None,
            } => {
                let KlibIrSignature::Public(callee) = &access.symbol.signature else {
                    return;
                };
                if access.symbol.kind != KlibIrSymbolKind::Function
                    || !access.type_arguments.is_empty()
                {
                    return;
                }
                let Ok(BuiltinCallDisposition::Common(operation)) = self
                    .builtins
                    .call_disposition(callee, || self.linker.requires_declaration(callee))
                else {
                    return;
                };
                let operands = super::calls::arguments(access);
                match (operation, operands.as_slice()) {
                    (BuiltinOperator::Not, [Some(operand)]) => {
                        self.collect_condition_proofs(*operand, !outcome, proofs);
                    }
                    // `x == null` and `x === null` are false exactly when `x` is not null.
                    (
                        BuiltinOperator::Equals | BuiltinOperator::Identical,
                        [Some(left), Some(right)],
                    ) if !outcome => {
                        let tested = if self.is_null_constant(*right) {
                            *left
                        } else if self.is_null_constant(*left) {
                            *right
                        } else {
                            return;
                        };
                        proofs.extend(self.stable_value_proof(tested));
                    }
                    _ => {}
                }
            }
            // `a && b` holds only when both do; `a || b` fails only when both fail.
            KlibIrExprKind::When {
                branches,
                origin: Some(origin),
            } => match (origin.as_str(), branches.as_slice(), outcome) {
                ("ANDAND", [first, _], true) => {
                    self.collect_condition_proofs(first.condition, true, proofs);
                    self.collect_condition_proofs(first.result, true, proofs);
                }
                ("OROR", [first, second], false) => {
                    self.collect_condition_proofs(first.condition, false, proofs);
                    self.collect_condition_proofs(second.result, false, proofs);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn is_null_constant(&self, expression: KlibIrExprId) -> bool {
        matches!(
            self.arena.expr(expression).kind,
            KlibIrExprKind::Const(KlibIrConstant::Null)
        )
    }

    /// The proof a test of `read` gives, when `read` is a read of a stable value: a parameter or
    /// an immutable local, whose narrowing no assignment can end.
    pub(super) fn stable_value_proof(&self, read: KlibIrExprId) -> Option<NullProvenRead> {
        let KlibIrExprKind::GetValue { symbol, .. } = &self.arena.expr(read).kind else {
            return None;
        };
        if self.cell_element(symbol).is_some() {
            return None;
        }
        let stable = self.header.value(symbol).is_some()
            || self
                .locals
                .get(symbol)
                .is_some_and(|local| local.stability() == crate::ir::IrBindingStability::Stable);
        stable.then(|| NullProvenRead::Value(symbol.clone()))
    }

    /// Put `proofs` in scope, and answer the ones this call added, for [`Self::leave_null_proofs`]
    /// to take out again: a proof an enclosing form already holds stays with that form.
    pub(super) fn enter_null_proofs(&mut self, proofs: Vec<NullProvenRead>) -> Vec<NullProvenRead> {
        proofs
            .into_iter()
            .filter(|proof| self.null_proven.insert(proof.clone()))
            .collect()
    }

    pub(super) fn leave_null_proofs(&mut self, entered: Vec<NullProvenRead>) {
        for proof in entered {
            self.null_proven.remove(&proof);
        }
    }

    /// The reads that `statement` proves non-null for the rest of its block: the conditions of the
    /// leading branches of an `if` that leave the block are false once control gets past it.
    pub(super) fn exit_guard_proofs(&self, statement: &KlibIrStatement) -> Vec<NullProvenRead> {
        let KlibIrStatement::Expression(mut id) = *statement else {
            return Vec::new();
        };
        while let KlibIrExprKind::TypeOperator {
            operator: crate::metadata::klib_ir::tree::KlibIrTypeOperator::ImplicitCoercionToUnit,
            argument,
            ..
        } = &self.arena.expr(id).kind
        {
            id = *argument;
        }
        let KlibIrExprKind::When {
            branches,
            origin: Some(origin),
        } = &self.arena.expr(id).kind
        else {
            return Vec::new();
        };
        if origin != "IF" {
            return Vec::new();
        }
        // Control reaches the code after the `if` through a branch that does not leave the block,
        // so a condition is false there only when every branch before it also leaves: the proofs
        // stop at the first branch that falls through.
        branches
            .iter()
            .take_while(|branch| {
                !matches!(
                    self.arena.expr(branch.condition).kind,
                    KlibIrExprKind::Const(KlibIrConstant::Boolean(true))
                ) && self.diverges(branch.result)
            })
            .flat_map(|branch| self.condition_proofs(branch.condition, false))
            .collect()
    }
}
