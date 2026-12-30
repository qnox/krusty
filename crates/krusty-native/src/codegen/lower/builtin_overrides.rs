//! A supertype's member called on a value known to be a builtin scalar.
//!
//! `Comparable.compareTo` called on a receiver declared `Long` can only run `Long.compareTo`. The
//! callable's facts name what each builtin class runs for the member, as the member hierarchy
//! proves it (`BackendCallableFact::builtin_implementations`), so the call is that class's own
//! operation on the scalars, with neither operand boxed for an interface dispatch.

use super::compiler_intrinsics::DeclaredOperands;
use super::*;

impl BodyLowering<'_, '_, '_> {
    /// The call of `realization` on `dispatch_receiver` as the operation the receiver's builtin
    /// class overrides it with, when the receiver is such a scalar and every argument holds the
    /// override's parameter type beneath the boxing the supertype's parameter asks for. `None`
    /// for any other call.
    pub(super) fn builtin_override_call(
        &mut self,
        site: u32,
        realization: &krusty::backend::BackendCallableFact,
        dispatch_receiver: Option<u32>,
        args: &[u32],
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let receiver = dispatch_receiver?;
        let held = self.checked_type(receiver)?;
        if !held.is_builtin_scalar() || self.physical_type(receiver) != Some(held) {
            return None;
        }
        let declaration = realization
            .builtin_implementations
            .iter()
            .find(|implementation| implementation.receiver == held)?
            .declaration
            .as_ref()?;
        let operation = declaration.operation?;
        if args.len() != declaration.params.len() || declaration.ret != ret {
            return None;
        }
        let operands = args
            .iter()
            .zip(&declaration.params)
            .map(|(&argument, &parameter)| {
                let operand = self.beneath_coercions(argument)?;
                (self.physical_type(operand) == Some(parameter)).then_some(operand)
            })
            .collect::<Option<Vec<u32>>>()?;
        // An unsigned comparison takes both operands as arguments: the class's `compareTo` is
        // realized as the comparison of two carriers, not as a member of the carrier.
        let (receiver, operands) = match operation {
            krusty::backend::BackendCompilerIntrinsic::UnsignedCompare { .. } => {
                (None, [&[receiver], operands.as_slice()].concat())
            }
            _ => (Some(receiver), operands),
        };
        self.compiler_intrinsic_call(
            site,
            Some(operation),
            receiver,
            &operands,
            DeclaredOperands {
                operation: super::super::dependency_intrinsics::declaration_operation(
                    Some(operation),
                    None,
                ),
                receiver: Some(held),
                params: &declaration.params,
                extension_receiver_parameter: None,
            },
            ret,
        )
    }

    /// The expression `argument` only coerces, when nothing else is evaluated on the way.
    fn beneath_coercions(&self, mut argument: u32) -> Option<u32> {
        loop {
            argument = match self.file.ir.expr(argument) {
                IrExpr::Block {
                    stmts,
                    value: Some(value),
                } if stmts.is_empty() => *value,
                IrExpr::Block { .. } => return None,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => *arg,
                _ => return Some(argument),
            };
        }
    }
}
