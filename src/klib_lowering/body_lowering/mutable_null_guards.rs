//! Non-null facts about mutable locals inside checked loop regions.

use super::safe_calls::NullProvenRead;
use super::{BodyLowering, Lowered};
use crate::ir::ExprId;
use crate::metadata::klib_ir::tree::{KlibIrExprId, KlibIrExprKind, KlibIrStatement};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbolKind};
use crate::types::Ty;

use super::super::ir_builtins::{BuiltinCallDisposition, BuiltinOperator};

impl BodyLowering<'_> {
    /// A guard can prove a mutable local only across a condition that does not write its slot.
    pub(super) fn mutable_condition_proofs(
        &self,
        condition: KlibIrExprId,
        outcome: bool,
    ) -> Vec<NullProvenRead> {
        let mut proofs = Vec::new();
        self.collect_condition_proofs(condition, outcome, &mut proofs);
        self.retain_unwritten_guards(&[KlibIrStatement::Expression(condition)], &mut proofs);
        proofs
    }

    /// The mutable guards a statement can read and those that survive it. A direct assignment
    /// evaluates its RHS before the store. A compound statement is eligible only when none of
    /// its evaluated paths can write the guarded slot, including re-entry through a nested loop.
    pub(super) fn mutable_proofs_before_statement(
        &self,
        statement: &KlibIrStatement,
        remaining: &mut Vec<NullProvenRead>,
    ) -> Vec<NullProvenRead> {
        if remaining.is_empty() {
            return Vec::new();
        }
        if let KlibIrStatement::Expression(expression) = *statement {
            if let KlibIrExprKind::SetValue { symbol, value, .. } =
                &self.arena.expr(expression).kind
            {
                self.retain_unwritten_guards(&[KlibIrStatement::Expression(*value)], remaining);
                let before_store = remaining.clone();
                remaining.retain(
                    |proof| !matches!(proof, NullProvenRead::MutableLocal(slot) if slot == symbol),
                );
                return before_store;
            }
        }
        self.retain_unwritten_guards(std::slice::from_ref(statement), remaining);
        remaining.clone()
    }

    pub(super) fn retain_unwritten_guards(
        &self,
        statements: &[KlibIrStatement],
        proofs: &mut Vec<NullProvenRead>,
    ) {
        if proofs.is_empty() {
            return;
        }
        let (_, writes) = self.arena.lexical_frame_value_uses(statements);
        proofs.retain(|proof| {
            matches!(proof, NullProvenRead::MutableLocal(symbol) if !writes.contains(symbol))
        });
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
                    // Both checked equality operations against a literal null are false
                    // exactly when the other operand is non-null.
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
                        proofs.extend(self.mutable_local_proof(tested));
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

    fn mutable_local_proof(&self, read: KlibIrExprId) -> Option<NullProvenRead> {
        let KlibIrExprKind::GetValue { symbol, .. } = &self.arena.expr(read).kind else {
            return None;
        };
        let local = self.locals.get(symbol)?;
        (self.frame_values_recorded
            && local.mutable
            && local.ty.is_nullable()
            && !local.shared
            && !self.nested_reads.contains(symbol))
        .then(|| NullProvenRead::MutableLocal(symbol.clone()))
    }

    /// Lower an evaluated region with its scoped mutable proofs.
    pub(super) fn with_mutable_guards(
        &mut self,
        proofs: Vec<NullProvenRead>,
        lower: impl FnOnce(&mut Self) -> Lowered<ExprId>,
    ) -> Lowered<ExprId> {
        let entered: Vec<_> = proofs
            .into_iter()
            .filter(|proof| self.null_proven.insert(proof.clone()))
            .collect();
        let result = lower(self);
        for proof in entered {
            self.null_proven.remove(&proof);
        }
        result
    }

    /// A receiver or operand can use the proof only for its own lexical slot.
    pub(super) fn narrow_guarded_local(
        &mut self,
        read: KlibIrExprId,
        lowered: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> Option<ExprId> {
        let proof = self.mutable_local_proof(read)?;
        if !self.null_proven.contains(&proof) {
            return None;
        }
        self.definitely_non_null_view(lowered, actual, expected)
    }
}
