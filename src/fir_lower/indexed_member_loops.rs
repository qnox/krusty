//! Indexed `for` loops whose size/length and element read go through selected receiver members:
//! - `CharSequenceIterationHandler`: `CharSequence` reads `CharSequence.length` before every
//!   iteration and `CharSequence.get(Int)` for each element.
//! - `ArrayIterationHandler` for unsigned arrays: reads the value class's `size` once before the
//!   loop and `get(Int)` for each element.

use crate::fir::FirIndexedMembers;
use crate::ir::{ExprId, IrBinOp, IrCheckedArgument, IrExpr, IrTypeOp};
use crate::types::Ty;

use super::{BodyLowering, FirLoweringFailure};

impl BodyLowering<'_> {
    /// The condition `index < receiver.length` and the element `receiver.get(index)` of an indexed
    /// loop over the `CharSequence` leaf `receiver` (of type `receiver_ty`), with its counter in
    /// `index`.
    pub(super) fn char_sequence_indexing(
        &mut self,
        indexing: &FirIndexedMembers,
        receiver: ExprId,
        receiver_ty: Ty,
        index: u32,
    ) -> Result<(ExprId, ExprId), FirLoweringFailure> {
        let length_receiver = self.indexed_member_receiver(indexing, receiver, receiver_ty)?;
        let length = self.member_property_read_on(&indexing.size, length_receiver)?;
        let index_read = self.ir.add_expr(IrExpr::GetValue(index));
        let condition = self
            .ir
            .add_expr(IrExpr::primitive_bin_op(IrBinOp::Lt, index_read, length));
        let element = self.indexed_member_get(indexing, receiver, receiver_ty, index)?;
        Ok((condition, element))
    }

    /// The cached `size` variable, condition `index < size`, and element `receiver.get(index)` of
    /// an indexed loop over an unsigned array leaf `receiver` (of type `receiver_ty`), with its
    /// counter in `index`.
    pub(super) fn unsigned_array_indexing(
        &mut self,
        indexing: &FirIndexedMembers,
        receiver: ExprId,
        receiver_ty: Ty,
        element_ty: Ty,
        index: u32,
    ) -> Result<(ExprId, ExprId, ExprId), FirLoweringFailure> {
        let size_receiver = self.indexed_member_receiver(indexing, receiver, receiver_ty)?;
        let size = self.member_property_read_on(&indexing.size, size_receiver)?;
        let size_slot = self.allocate_temporary();
        let size_declaration = self.ir.add_expr(IrExpr::Variable {
            index: size_slot,
            ty: Ty::Int,
            init: Some(size),
            named: false,
        });
        let index_read = self.ir.add_expr(IrExpr::GetValue(index));
        let size_read = self.ir.add_expr(IrExpr::GetValue(size_slot));
        let condition =
            self.ir
                .add_expr(IrExpr::primitive_bin_op(IrBinOp::Lt, index_read, size_read));
        let element = self.indexed_member_get(indexing, receiver, receiver_ty, index)?;
        self.ir.set_logical_type(element, element_ty);
        Ok((size_declaration, condition, element))
    }

    fn indexed_member_get(
        &mut self,
        indexing: &FirIndexedMembers,
        receiver: ExprId,
        receiver_ty: Ty,
        index: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let get_receiver = self.indexed_member_receiver(indexing, receiver, receiver_ty)?;
        let index_read = self.ir.add_expr(IrExpr::GetValue(index));
        self.loop_call(
            &indexing.get,
            super::source_calls::DispatchOperand::plain(Some(get_receiver)),
            None,
            &[IrCheckedArgument::Expression {
                parameter: 0,
                value: index_read,
                context: Default::default(),
            }],
            &[],
            &[],
        )
    }

    /// A read of the receiver leaf as the declaring class of the selected `size`/`get` members:
    /// an implicit cast when it is typed as anything else.
    fn indexed_member_receiver(
        &mut self,
        indexing: &FirIndexedMembers,
        receiver: ExprId,
        receiver_ty: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let crate::fir::FirPropertyTarget::External {
            receiver: Some(declared),
            ..
        } = &indexing.size
        else {
            return Err(FirLoweringFailure::UnsupportedLoopMember);
        };
        let declared = declared.get();
        let read = self.ir.add_expr(self.ir.expr(receiver).clone());
        if receiver_ty == declared {
            return Ok(read);
        }
        Ok(self
            .ir
            .add_expr(IrExpr::type_op(IrTypeOp::Cast, read, declared)))
    }
}
