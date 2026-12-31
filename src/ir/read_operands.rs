//! What kotlinc's Wasm lowering reads off an operand to decide whether an implicit read of it is
//! checked.
//!
//! An implicit cast that kotlinc-wasm lowers checks its operand's class only where the operand is
//! declared with a type parameter: a call whose declaration returns one, a field of one, or a value
//! whose own type is one. Any other read changes the representation and nothing else. A library
//! inline body is serialized with its own type parameters already erased, so the value a lambda
//! parameter takes from one is not declared with a type parameter there.

use super::{ExprId, IrExpr, IrFile, IrTypeOp};
use crate::kotlin_version::Quirk;

impl IrFile {
    /// Whether the operand `operand` of an implicit read is declared with a type parameter, as
    /// kotlinc-wasm decides before it checks the read.
    ///
    /// A coercion to a type parameter that checked lowering or a KLIB body adds keeps the operand's
    /// own declaration: it changes no representation and kotlinc has no node for it. A
    /// declaration-result coercion is the checked read of its call, so the declaration is the
    /// call's own.
    pub fn operand_is_declared_type_parameter(&self, operand: ExprId) -> bool {
        let mut operand = operand;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = self.expr(operand)
        {
            if !type_operand.non_null().is_ty_param()
                || self.declaration_result_coercions.contains(&operand)
            {
                break;
            }
            operand = *arg;
        }
        self.call_declared_ret
            .get(&operand)
            .copied()
            .or_else(|| self.logical_type(operand))
            .is_some_and(|ty| ty.non_null().is_ty_param())
    }

    /// Whether the implicit read of `operand` narrows it without a class check: the compilation
    /// reproduces [`Quirk::ErasedLibraryReadIsUnchecked`] and the operand is not declared with a
    /// type parameter.
    pub fn read_narrows_unchecked(&self, operand: ExprId) -> bool {
        self.reference.has(Quirk::ErasedLibraryReadIsUnchecked)
            && !self.operand_is_declared_type_parameter(operand)
    }
}
