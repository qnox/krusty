//! The non-null proofs the conditions of a body establish for the immutable values they test.
//!
//! kotlinc serializes the smart cast of a stable value to a non-null type as the bare read, with no
//! `IMPLICIT_CAST`, so the narrowing is a fact of the surrounding control flow: the branch an
//! `x != null` test guards, the right operand of `x != null && …`, and the rest of a block after
//! `if (x == null) return`. Lowering carries those facts as [`NullProvenRead`]s while it lowers the
//! code they hold for, and a read crosses to its non-null view only inside one.

use super::safe_calls::NullProvenRead;
use super::BodyLowering;
use crate::metadata::klib_ir::tree::{
    KlibIrExprId, KlibIrExprKind, KlibIrStatement, KlibIrTypeOperator,
};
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
        self.collect_condition_proofs(condition, outcome, false, &mut proofs);
        proofs
    }

    /// [`Self::condition_proofs`], with the proofs of mutable locals too, for code that evaluates
    /// after `condition` and writes none of them. A write ends a mutable local's narrowing, so a
    /// proof of one holds only where nothing the proof covers can store to it: `region` is that
    /// code, and a block drops the proof at its first store ([`Self::end_written_proofs`]).
    pub(super) fn region_condition_proofs(
        &self,
        condition: KlibIrExprId,
        outcome: bool,
        region: &[KlibIrStatement],
    ) -> Vec<NullProvenRead> {
        let mut proofs = Vec::new();
        self.collect_condition_proofs(condition, outcome, true, &mut proofs);
        let evaluated = [KlibIrStatement::Expression(condition)];
        proofs.retain(|proof| {
            let NullProvenRead::Value(symbol) = proof else {
                return true;
            };
            !self.writes_value(&evaluated, symbol) && !self.writes_value(region, symbol)
        });
        proofs
    }

    /// The reads `condition` proves non-null in `result`, the branch it guards. A block result
    /// drops a mutable local's proof at its first store ([`Self::end_written_proofs`]), so the
    /// local is proven for the statements before that store; any other result holds the proof
    /// only when nothing in it can store to the local.
    pub(super) fn branch_condition_proofs(
        &self,
        condition: KlibIrExprId,
        result: KlibIrExprId,
    ) -> Vec<NullProvenRead> {
        let is_block = matches!(
            self.arena.expr(result).kind,
            KlibIrExprKind::Block { origin: None, .. }
        );
        if is_block {
            self.region_condition_proofs(condition, true, &[])
        } else {
            self.region_condition_proofs(condition, true, &[KlibIrStatement::Expression(result)])
        }
    }

    fn collect_condition_proofs(
        &self,
        condition: KlibIrExprId,
        outcome: bool,
        mutable: bool,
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
                        self.collect_condition_proofs(*operand, !outcome, mutable, proofs);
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
                        proofs.extend(self.tested_value_proof(tested, mutable));
                    }
                    _ => {}
                }
            }
            // `x is T` for a non-null `T` holds only for a value that is not null, and `x !is T`
            // fails exactly then.
            KlibIrExprKind::TypeOperator {
                operator,
                operand,
                argument,
            } => {
                let holds = match operator {
                    KlibIrTypeOperator::InstanceOf => outcome,
                    KlibIrTypeOperator::NotInstanceOf => !outcome,
                    _ => return,
                };
                if holds
                    && self
                        .semantic(*operand)
                        .is_ok_and(|tested| !tested.is_nullable())
                {
                    proofs.extend(self.tested_value_proof(*argument, mutable));
                }
            }
            // `a && b` holds only when both do; `a || b` fails only when both fail.
            KlibIrExprKind::When {
                branches,
                origin: Some(origin),
            } => match (origin.as_str(), branches.as_slice(), outcome) {
                ("ANDAND", [first, _], true) => {
                    self.collect_condition_proofs(first.condition, true, mutable, proofs);
                    self.collect_condition_proofs(first.result, true, mutable, proofs);
                }
                ("OROR" | "WHEN_COMMA", [first, second], false) => {
                    self.collect_condition_proofs(first.condition, false, mutable, proofs);
                    self.collect_condition_proofs(second.result, false, mutable, proofs);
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
    /// an immutable local, whose narrowing no assignment can end. With `mutable`, a `var` no
    /// nested declaration captures qualifies as well.
    pub(super) fn tested_value_proof(
        &self,
        read: KlibIrExprId,
        mutable: bool,
    ) -> Option<NullProvenRead> {
        if let Some(getter @ NullProvenRead::Getter { .. }) =
            NullProvenRead::from_read(self.arena, read)
        {
            return self.stable_getter_proof(getter);
        }
        let KlibIrExprKind::GetValue { symbol, .. } = &self.arena.expr(read).kind else {
            return None;
        };
        // A compiler temporary that names a stable value (a `when` subject) is read as that value,
        // so its test proves the value itself.
        if let Some((_, initializer)) = self.compiler_alias(symbol) {
            return self.tested_value_proof(initializer, mutable);
        }
        self.stable_value_proof(symbol, mutable)
    }

    /// `getter`'s proof, when nothing can change what the read answers: its receiver is a stable
    /// value and its accessor is the default getter of an immutable final property the library
    /// being lowered declares. kotlinc serializes the smart cast of no other property as the bare
    /// getter call.
    fn stable_getter_proof(&self, getter: NullProvenRead) -> Option<NullProvenRead> {
        let NullProvenRead::Getter { accessor, receiver } = &getter else {
            return None;
        };
        self.stable_value_proof(receiver, false)?;
        self.linker
            .reads_stable_property(&accessor.signature)
            .then_some(getter)
    }

    /// The proofs a closure or local function body inherits from the code enclosing it: those of
    /// stable values, a parameter or an immutable local, whose smart cast no assignment can end,
    /// so it holds in a nested declaration as it does where the test was made. Every other proof
    /// is a fact of the enclosing flow and ends at the declaration's frame.
    pub(super) fn inherited_null_proofs(&self) -> crate::fx_hash::HashSet<NullProvenRead> {
        self.null_proven
            .iter()
            .filter_map(|proof| match proof {
                NullProvenRead::Value(symbol) | NullProvenRead::SafeCallReceiver(symbol) => self
                    .stable_value_proof(symbol, false)
                    .or_else(|| self.unassigned_after_capture(symbol)),
                _ => None,
            })
            .collect()
    }

    /// The proof of a `var` for a closure created here, when no assignment of it can follow the
    /// closure: no nested declaration assigns it, every assignment of this frame is already
    /// lowered, and no loop encloses the closure to run one again. kotlinc keeps a smart cast of
    /// such a `var` inside the closure.
    fn unassigned_after_capture(
        &self,
        symbol: &crate::metadata::klib_ir::KlibIrSymbol,
    ) -> Option<NullProvenRead> {
        let all_stored = self.frame_stores.get(symbol).is_none_or(|stores| {
            stores
                .iter()
                .all(|store| self.lowered_stores.contains(store))
        });
        (self.loops.is_empty() && all_stored)
            .then(|| self.stable_value_proof(symbol, true))
            .flatten()
    }

    /// The proof for the value `symbol`, when it is stable (a parameter or an immutable local) or,
    /// with `mutable`, a `var` no nested declaration assigns. A closure that only reads such a
    /// `var` leaves its narrowing where the test was made, as kotlinc keeps it; one that assigns
    /// it may run between the test and the read, so kotlinc keeps no narrowing.
    pub(super) fn stable_value_proof(
        &self,
        symbol: &crate::metadata::klib_ir::KlibIrSymbol,
        mutable: bool,
    ) -> Option<NullProvenRead> {
        let local = self.locals.get(symbol);
        let unwritten_var = mutable
            && self.frame_values_recorded
            && local.is_some_and(|local| local.mutable && local.ty.is_nullable())
            && !self.nested_writes.contains(symbol);
        if self.cell_element(symbol).is_some() {
            return unwritten_var.then(|| NullProvenRead::Value(symbol.clone()));
        }
        let stable = self.header.value(symbol).is_some()
            || local
                .is_some_and(|local| local.stability() == crate::ir::IrBindingStability::Stable);
        (stable || unwritten_var).then(|| NullProvenRead::Value(symbol.clone()))
    }

    /// The proof `statement` leaves for the rest of its block when it stores a non-null value to
    /// a local declared nullable: a declaration with a non-null initializer, or an assignment of
    /// a non-null value. kotlinc narrows such a local to the stored type, and a compiler plugin
    /// relies on it where it serializes the bare read (Compose declares its `$composer` as
    /// `Composer?` and initializes it from the non-null `startRestartGroup()`).
    ///
    /// A mutable local qualifies as it does for [`Self::region_condition_proofs`]: no nested
    /// declaration captures it, and the block drops the proof before any later statement that
    /// stores to it ([`Self::suspend_written_proofs`]).
    pub(super) fn stored_value_proofs(&self, statement: &KlibIrStatement) -> Vec<NullProvenRead> {
        let (symbol, stored) = match statement {
            KlibIrStatement::Variable(variable) => {
                let variable = self.arena.variable(*variable);
                let Some(initializer) = variable.initializer else {
                    return Vec::new();
                };
                (&variable.base.symbol, initializer)
            }
            KlibIrStatement::Expression(expression) => match &self.arena.expr(*expression).kind {
                KlibIrExprKind::SetValue { symbol, value, .. } => (symbol, *value),
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        let Some(local) = self.locals.get(symbol) else {
            return Vec::new();
        };
        let stored_non_null = self
            .arena
            .expr(stored)
            .ty
            .and_then(|ty| self.semantic(ty).ok())
            .is_some_and(|ty| !ty.is_nullable() && !Self::is_type_parameter(ty));
        // A read a null test already proved non-null stores a non-null value, as kotlinc types the
        // local the smart cast initializes.
        let stored_proven = NullProvenRead::from_read(self.arena, stored)
            .is_some_and(|proof| self.null_proven.contains(&proof));
        if !local.ty.is_nullable() || !(stored_non_null || stored_proven) {
            return Vec::new();
        }
        self.stable_value_proof(symbol, true).into_iter().collect()
    }

    /// Whether lowering `statements` can store to the value `symbol`.
    fn writes_value(
        &self,
        statements: &[KlibIrStatement],
        symbol: &crate::metadata::klib_ir::KlibIrSymbol,
    ) -> bool {
        self.arena
            .lexical_frame_value_uses(statements)
            .writes
            .contains(symbol)
    }

    /// Take out of scope, before `statement` is lowered, the proofs of the values it can store to,
    /// and answer them, with the ones [`Self::end_written_proofs`] takes out after it, for the
    /// block to restore at its end. A direct assignment evaluates its right-hand side before the
    /// store, so only a write there ends a proof for it; a compound statement is eligible only when
    /// none of its evaluated paths writes the value, including re-entry through a nested loop.
    pub(super) fn suspend_written_proofs(
        &mut self,
        statement: &KlibIrStatement,
    ) -> Vec<NullProvenRead> {
        let rhs = match statement {
            KlibIrStatement::Expression(expression) => match &self.arena.expr(*expression).kind {
                KlibIrExprKind::SetValue { value, .. } => {
                    Some([KlibIrStatement::Expression(*value)])
                }
                _ => None,
            },
            _ => None,
        };
        match rhs {
            Some(rhs) => self.take_written_proofs(&rhs),
            None => self.take_written_proofs(std::slice::from_ref(statement)),
        }
    }

    /// The proofs the store of `statement` itself ends, after it has been lowered.
    pub(super) fn end_written_proofs(
        &mut self,
        statement: &KlibIrStatement,
    ) -> Vec<NullProvenRead> {
        self.take_written_proofs(std::slice::from_ref(statement))
    }

    fn take_written_proofs(&mut self, statements: &[KlibIrStatement]) -> Vec<NullProvenRead> {
        let written: Vec<NullProvenRead> = self
            .null_proven
            .iter()
            .filter(|proof| {
                matches!(proof, NullProvenRead::Value(symbol)
                    if self.writes_value(statements, symbol))
            })
            .cloned()
            .collect();
        for proof in &written {
            self.null_proven.remove(proof);
        }
        written
    }

    /// Put back the proofs a block took out for its stores, as the block ends.
    pub(super) fn restore_proofs(&mut self, proofs: Vec<NullProvenRead>) {
        self.null_proven.extend(proofs);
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

    /// The reads the contract of the call `expression` proves non-null for the code after
    /// it: `requireNotNull(value)` declares `returns() implies (value != null)`, so once it
    /// returns, kotlinc serializes the later smart-cast reads of `value` as bare reads.
    fn contract_proofs(&self, expression: KlibIrExprId) -> Vec<NullProvenRead> {
        let KlibIrExprKind::Call {
            access,
            super_qualifier: None,
        } = &self.arena.expr(expression).kind
        else {
            return Vec::new();
        };
        let KlibIrSignature::Public(callee) = &access.symbol.signature else {
            return Vec::new();
        };
        let arguments = super::calls::arguments(access);
        let operand = |position: usize| arguments.get(position).copied().flatten();
        let mut proofs = Vec::new();
        if let Ok(positions) = self.linker.non_null_after_return(callee) {
            proofs.extend(
                positions
                    .into_iter()
                    .filter_map(operand)
                    .filter_map(|read| self.tested_value_proof(read, false)),
            );
        }
        // `returns() implies value`: once the call returns, its condition operand held.
        if let Ok(positions) = self.linker.true_after_return(callee) {
            for condition in positions.into_iter().filter_map(operand) {
                proofs.extend(self.condition_proofs(condition, true));
            }
        }
        proofs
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
        let contract = self.contract_proofs(id);
        if !contract.is_empty() {
            return contract;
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
