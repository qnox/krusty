//! Captured `var`s live in shared cells, as kotlinc's `SharedVariablesLowering` and checked FIR
//! lowering keep them.
//!
//! A `var` that a closure, local function or local class nested in its body mentions is declared
//! as a cell holding its value. The body reads and writes the cell's element; a closure captures
//! the cell itself, and its own body reads and writes the element through that capture.

use super::*;
use crate::metadata::klib_ir::tree::KlibIrVariable;

impl<'a> BodyLowering<'a> {
    /// The statements of this body declare the variables a nested declaration may capture.
    pub(super) fn capturing_nested_reads_of(&mut self, statements: &'a [KlibIrStatement]) {
        let uses = self.arena.lexical_frame_value_uses(statements);
        // A value is assigned when this frame or a declaration nested in it stores to it.
        self.assigned = uses.writes.union(&uses.nested_writes).copied().collect();
        self.nested_reads = uses.nested;
        self.nested_writes = uses.nested_writes;
        self.frame_stores = uses.stores;
        self.frame_values_recorded = true;
        // A parameter its closure's function type states non-null stays so until assigned.
        for symbol in std::mem::take(&mut self.proven_parameters) {
            if !self.assigned.contains(&symbol) {
                self.null_proven
                    .insert(super::safe_calls::NullProvenRead::Value(symbol));
            }
        }
    }

    /// `local`, the slot of `variable`, kept in a shared cell when it is a `var` a nested
    /// declaration mentions, or a `val` declared without an initializer that one mentions: a
    /// closure called in place, as `run`'s block is, may assign it.
    pub(super) fn shared_if_captured(
        &self,
        variable: &KlibIrVariable,
        local: super::super::local_values::LocalValue,
    ) -> super::super::local_values::LocalValue {
        let var = variable.base.flags & super::super::local_values::IS_VAR != 0
            || variable.initializer.is_none();
        super::super::local_values::LocalValue {
            shared: var && self.nested_reads.contains(&variable.base.symbol),
            ..local
        }
    }

    /// The initializer of `local`'s declaration: the cell holding `initial`, for a shared one.
    pub(super) fn cell_initializer(
        &mut self,
        local: super::super::local_values::LocalValue,
        initial: ExprId,
    ) -> ExprId {
        if local.shared {
            self.ir.add_expr(IrExpr::RefNew {
                elem: local.ty,
                init: Some(initial),
            })
        } else {
            initial
        }
    }

    /// A cell for a shared `local` declared without an initializer: its element keeps the
    /// holder's default until the first assignment, as kotlinc creates it.
    pub(super) fn empty_cell(&mut self, local: super::super::local_values::LocalValue) -> ExprId {
        self.ir.add_expr(IrExpr::RefNew {
            elem: local.ty,
            init: None,
        })
    }

    /// The element of the cell in slot `index`.
    pub(super) fn cell_read(&mut self, index: u32, element: Ty) -> ExprId {
        let holder = self.ir.add_expr(IrExpr::GetValue(index));
        self.ir.add_expr(IrExpr::RefGet {
            holder,
            elem: element,
        })
    }

    /// Store `value` in the cell in slot `index`.
    pub(super) fn cell_write(&mut self, index: u32, element: Ty, value: ExprId) -> ExprId {
        let holder = self.ir.add_expr(IrExpr::GetValue(index));
        self.ir.add_expr(IrExpr::RefSet {
            holder,
            elem: element,
            value,
        })
    }

    /// The element type of the shared cell through which this frame reaches `symbol`: a shared
    /// local, a closure's capture of a cell, or an object's field holding one.
    pub(super) fn cell_element(&self, symbol: &KlibIrSymbol) -> Option<Ty> {
        if let Some(field) = self.captures.get(symbol) {
            return field.cell;
        }
        match self.locals.get(symbol) {
            Some(local) => local.shared.then_some(local.ty),
            None => self.captured_cell(symbol).map(|(_, element)| element),
        }
    }

    /// The shared cell through which this frame reaches `symbol`, read as a value, with its
    /// element type.
    pub(super) fn cell_holder(&mut self, symbol: &KlibIrSymbol) -> Option<(ExprId, Ty)> {
        if let Some(field) = self.captures.get(symbol).copied() {
            let element = field.cell?;
            return Some((self.capture_field(field), element));
        }
        let (index, element) = match self.locals.get(symbol) {
            Some(local) if local.shared => (local.index, local.ty),
            Some(_) => return None,
            None => self.captured_cell(symbol)?,
        };
        Some((self.ir.add_expr(IrExpr::GetValue(index)), element))
    }

    /// The slot and element type of `symbol` when this closure captured it as a shared cell.
    pub(super) fn captured_cell(&self, symbol: &KlibIrSymbol) -> Option<(u32, Ty)> {
        let value = self.header.value(symbol)?;
        let receivers = self.header.parameter_count() - self.header.params().len();
        let position = value.index.checked_sub(u32::try_from(receivers).ok()?)?;
        let element = self
            .ir
            .shared_capture_parameters
            .get(&(self.function.function, position))?;
        Some((value.index, *element))
    }
}
