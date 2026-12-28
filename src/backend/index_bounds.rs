//! Proves array indices inside their arrays, so the access needs no check of its own.
//!
//! `for (i in 0 until a.size) a[i]`, `while (k < a.size) a[k++]` and `if (!f[i])` under
//! `for (i in 2..n)` over `BooleanArray(n + 1)` can never be outside their arrays. The proof reads
//! the structured body of one declaration: what each condition says on the edge it guards, what
//! each assignment moves, how long each allocated array is, and which relations a loop keeps from
//! one iteration to the next. An access proven on every path carries
//! [`IrIndexCheck::Proven`](crate::ir::IrIndexCheck::Proven); every other access is left as it is,
//! so it fails where and when it did before.
//!
//! The arithmetic is Kotlin's: a sum, difference or product is only related to its operands where
//! it provably does not wrap, and a narrowing conversion only keeps a value that provably fits.

mod facts;
mod walk;

use std::collections::BTreeMap;

use crate::ir::{Callee, ExprId, IrCheckedOperation, IrExpr, IrFile, IrIndexCheck, IrIntrinsic};
use crate::libraries::CompilerIntrinsic;
use crate::types::Ty;

use super::CheckedBackendCallables;

/// What one expression does with an array, when it is an operation on one.
#[derive(Clone, Copy, Debug)]
enum ArrayOperation {
    Read {
        array: ExprId,
        index: ExprId,
    },
    Write {
        array: ExprId,
        index: ExprId,
        value: ExprId,
    },
    Length {
        array: ExprId,
    },
}

/// The array operation `expression` performs, whether common lowering wrote it as one or it is a
/// call of the dependency member the provider realizes as one.
fn array_operation(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    expression: ExprId,
) -> Option<ArrayOperation> {
    if let IrExpr::Checked(operation) = ir.expr(expression) {
        let IrCheckedOperation::ExternalPropertyRead {
            target,
            receiver: Some(array),
            ..
        } = &**operation
        else {
            return None;
        };
        let getter = callables.property(*target)?.getter;
        let operation = callables.callable(getter)?.compiler_operation()?;
        return (operation == CompilerIntrinsic::ArraySize && is_array(ir, *array))
            .then_some(ArrayOperation::Length { array: *array });
    }
    let IrExpr::Call {
        callee,
        dispatch_receiver: Some(array),
        args,
    } = ir.expr(expression)
    else {
        return None;
    };
    let operation = match &**callee {
        Callee::Intrinsic { operation, .. } => match operation {
            IrIntrinsic::ArrayGet { .. } => CompilerIntrinsic::ArrayGet,
            IrIntrinsic::ArraySet { .. } => CompilerIntrinsic::ArraySet,
            IrIntrinsic::ArraySize => CompilerIntrinsic::ArraySize,
            _ => return None,
        },
        Callee::External {
            target,
            defaults,
            extension_receiver_parameter: None,
            ..
        } if defaults.is_empty() => callables.callable(*target)?.compiler_operation()?,
        _ => return None,
    };
    if !is_array(ir, *array) {
        return None;
    }
    let array = *array;
    match (operation, args.as_slice()) {
        (CompilerIntrinsic::ArrayGet, &[index]) => Some(ArrayOperation::Read { array, index }),
        (CompilerIntrinsic::ArraySet, &[index, value]) => Some(ArrayOperation::Write {
            array,
            index,
            value,
        }),
        (CompilerIntrinsic::ArraySize, []) => Some(ArrayOperation::Length { array }),
        _ => None,
    }
}

fn is_array(ir: &IrFile, array: ExprId) -> bool {
    ir.checked_type(array)
        .is_some_and(|ty| ty.non_null().array_read_elem().is_some())
}

/// Mark every array access of `ir`'s emitted bodies whose index is inside its array on every path
/// that reaches it.
pub fn prove(ir: &mut IrFile, callables: &CheckedBackendCallables) {
    // Two bodies may share a node: it is proven only where every body that has it proves it.
    let mut proofs = BTreeMap::new();
    for root in crate::ir::emitted_declaration_roots(ir) {
        for (access, proven) in walk::index_proofs(ir, callables, root) {
            *proofs.entry(access).or_insert(true) &= proven;
        }
    }
    for (access, proven) in proofs {
        if proven {
            mark(ir, access);
        }
    }
}

/// Rewrite `access` as the array operation that needs no check of its index.
fn mark(ir: &mut IrFile, access: ExprId) {
    let IrExpr::Call {
        callee,
        dispatch_receiver,
        args,
    } = ir.expr(access)
    else {
        return;
    };
    let (receiver, args) = (*dispatch_receiver, args.clone());
    let operation = match &**callee {
        Callee::Intrinsic { operation, ret } => (*operation, *ret),
        // A dependency member the provider realizes as the array operation becomes that
        // operation, as the targets read it, so that the node can carry the proof.
        Callee::External { ret, .. } => match (receiver, args.len()) {
            (Some(array), 1) => {
                let element_null_is_class_cast = ir
                    .checked_type(array)
                    .map(|array| ir.array_read_null_check(array))
                    .unwrap_or_default();
                (
                    IrIntrinsic::ArrayGet {
                        element_null_is_class_cast,
                        index: IrIndexCheck::Required,
                    },
                    *ret,
                )
            }
            _ => (IrIntrinsic::array_set(), Ty::Unit),
        },
        _ => return,
    };
    let (mut operation, ret) = operation;
    match &mut operation {
        IrIntrinsic::ArrayGet { index, .. } | IrIntrinsic::ArraySet { index } => {
            *index = IrIndexCheck::Proven;
        }
        _ => return,
    }
    ir.exprs[access as usize] = IrExpr::Call {
        callee: Box::new(Callee::Intrinsic { operation, ret }),
        dispatch_receiver: receiver,
        args,
    };
}
