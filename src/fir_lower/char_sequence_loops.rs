//! kotlinc's `CharSequenceIterationHandler`: an indexed loop over a `CharSequence` other than a
//! `String` reads the selected `CharSequence.length` before every iteration, since the sequence may
//! change length while the loop runs, and reads each element with the selected
//! `CharSequence.get`.

use crate::fir::{FirCallTarget, FirCharSequenceIndexing, FirPropertyTarget};
use crate::ir::{ExprId, IrBinOp, IrCheckedArgument, IrExpr, IrTypeOp};
use crate::types::Ty;

use super::{BodyLowering, FirLoweringFailure};

impl BodyLowering<'_> {
    /// The condition `index < receiver.length` and the element `receiver.get(index)` of an indexed
    /// loop over the `CharSequence` the leaf `receiver` (of type `receiver_ty`) reads, with its
    /// counter in `index`.
    pub(super) fn char_sequence_indexing(
        &mut self,
        indexing: &FirCharSequenceIndexing,
        receiver: ExprId,
        receiver_ty: Ty,
        index: u32,
    ) -> Result<(ExprId, ExprId), FirLoweringFailure> {
        let length_receiver =
            self.indexed_member_receiver(&indexing.length, receiver, receiver_ty)?;
        let length = self.member_property_read_on(&indexing.length, length_receiver)?;
        let index_read = self.ir.add_expr(IrExpr::GetValue(index));
        let condition = self
            .ir
            .add_expr(IrExpr::primitive_bin_op(IrBinOp::Lt, index_read, length));
        let get_receiver = self.indexed_member_receiver(&indexing.length, receiver, receiver_ty)?;
        let element = self.indexed_member_get(&indexing.get, get_receiver, index)?;
        Ok((condition, element))
    }

    /// Call the selected `operator fun get(index: Int)` member on `receiver` with `index`.
    pub(super) fn indexed_member_get(
        &mut self,
        get: &FirCallTarget,
        receiver: ExprId,
        index: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let index_read = self.ir.add_expr(IrExpr::GetValue(index));
        self.loop_call(
            get,
            super::source_calls::DispatchOperand::plain(Some(receiver)),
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

    /// A read of the receiver leaf as the type `property`'s selected declaration is declared on: an
    /// implicit cast when it is typed as anything else.
    pub(super) fn indexed_member_receiver(
        &mut self,
        property: &FirPropertyTarget,
        receiver: ExprId,
        receiver_ty: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let FirPropertyTarget::External {
            receiver: Some(declared_receiver),
            ..
        } = property
        else {
            return Err(FirLoweringFailure::UnsupportedLoopMember);
        };
        let declared_receiver = declared_receiver.get();
        let read = self.ir.add_expr(self.ir.expr(receiver).clone());
        if receiver_ty == declared_receiver {
            return Ok(read);
        }
        Ok(self
            .ir
            .add_expr(IrExpr::type_op(IrTypeOp::Cast, read, declared_receiver)))
    }
}
