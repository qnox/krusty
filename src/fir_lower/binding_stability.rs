//! Inventory of source binding reassignment facts published on common-IR reads.
//!
//! Declaration forms differ structurally in checked FIR, but they all feed one backend-independent
//! contract. Keeping that union here prevents consumers such as `when` lowering and JVM emission
//! from growing subtly different definitions of an immutable binding.
//!
//! Common lowering uses these facts to decide the semantic snapshot/reuse shape (hold a value in a
//! recorded temporary, or re-read a stable binding). The JVM backend's bytecode temporaries pass
//! owns removing physical store/load pairs; it consumes the lowered shape and never re-decides it.

use crate::fx_hash::HashMap;

use crate::fir::{
    FirBody, FirDestructureEntry, FirExprId, FirExprKind, FirLoopHeader, FirStatementKind,
    LocalValueId,
};
use crate::ir::{ExprId, IrBindingStability, IrExpr};

use super::BodyLowering;

pub(super) fn inventory(body: &FirBody) -> HashMap<crate::fir::LocalValueId, IrBindingStability> {
    let mut bindings = HashMap::default();
    let mut record = |value, stability| {
        let previous = bindings.insert(value, stability);
        debug_assert!(
            previous.is_none_or(|previous| previous == stability),
            "one checked local value has conflicting binding stability"
        );
    };

    for parameter in body.parameters() {
        record(parameter.value, IrBindingStability::Stable);
    }

    for raw in 0..body.statement_count() {
        let statement = body
            .statement(crate::fir::FirStatementId::from_raw(raw as u32))
            .expect("FIR statement index");
        match &statement.kind {
            FirStatementKind::Local {
                target,
                mutable,
                lateinit,
                ..
            } => record(
                *target,
                if *mutable || *lateinit {
                    IrBindingStability::Mutable
                } else {
                    IrBindingStability::Stable
                },
            ),
            FirStatementKind::Destructure { entries, .. } => {
                for entry in entries {
                    if let FirDestructureEntry::Binding {
                        target, mutable, ..
                    } = entry
                    {
                        record(
                            *target,
                            if *mutable {
                                IrBindingStability::Mutable
                            } else {
                                IrBindingStability::Stable
                            },
                        );
                    }
                }
            }
            FirStatementKind::Loop { header, .. } => {
                if let Some(variable) = loop_variable(header) {
                    record(variable, IrBindingStability::Stable);
                }
                if let FirLoopHeader::WithIndex(with_index) = header {
                    record(with_index.index, IrBindingStability::Mutable);
                }
            }
            _ => {}
        }
    }

    for raw in 0..body.expression_count() {
        let expression = body
            .expr(crate::fir::FirExprId::from_raw(raw as u32))
            .expect("FIR expression index");
        if let FirExprKind::Try { catches, .. } = &expression.kind {
            for catch in catches {
                record(catch.parameter, IrBindingStability::Stable);
            }
        }
    }

    bindings
}

/// The variable a loop declares for each element it reads.
fn loop_variable(header: &FirLoopHeader) -> Option<crate::fir::LocalValueId> {
    match header {
        FirLoopHeader::Range { variable, .. }
        | FirLoopHeader::Progression { variable, .. }
        | FirLoopHeader::Iterable { variable, .. }
        | FirLoopHeader::Iterator { variable, .. } => Some(*variable),
        FirLoopHeader::WithIndex(with_index) => loop_variable(&with_index.nested),
        FirLoopHeader::While { .. } | FirLoopHeader::DoWhile { .. } => None,
    }
}

impl BodyLowering<'_> {
    pub(super) fn local_value_is_mutable(&self, value: crate::fir::LocalValueId) -> bool {
        self.binding_stability.get(&value) == Some(&IrBindingStability::Mutable)
    }

    /// The value slot `lowered` reads when it is a plain read of a binding published as stable
    /// (see [`crate::ir::IrFile::binding_read_stability`]). Such a read is already its own snapshot:
    /// kotlinc's `irLetS` binds an immutable `IrGetValue` without a temporary, and
    /// `JvmOptimizationLowering` removes an `IR_TEMPORARY_VARIABLE` initialized from one.
    /// Authenticated receiver parameters, including lifted receiver captures, are immutable bindings
    /// too. Mutable bindings, shared cells, conversions and unauthenticated reads need a snapshot.
    pub(super) fn stable_value_read(&self, lowered: crate::ir::ExprId) -> Option<u32> {
        self.ir.stable_value_read(lowered)
    }

    /// Lower a checked read of `value`, publishing its binding stability, crossinline origin,
    /// and smart-cast narrowing onto the common-IR node.
    pub(super) fn lower_value_read(
        &mut self,
        expression_id: FirExprId,
        value: LocalValueId,
    ) -> ExprId {
        if let Some(element) = self.shared_local_type(value) {
            self.shared_cell_read(self.value_slot(value), element)
        } else {
            let read = self.ir.add_expr(IrExpr::GetValue(self.value_slot(value)));
            if let Some(stability) = self.binding_stability.get(&value).copied() {
                self.ir.binding_read_stability.insert(read, stability);
            }
            self.record_crossinline_read(read, self.crossinline_parameter_slot(value));
            if self.body.is_smart_cast_read(expression_id) {
                self.ir.mark_smart_cast_read(read);
            }
            read
        }
    }
}
