//! Which source calls kotlinc's JVM codegen realizes so that they state their own line before
//! their operands, decided here from the builtin-call, safe-call and elvis provenance common IR
//! keeps.
//!
//! kotlinc's intrinsic functions mark the call's line before they generate any operand. When the
//! receiver or first operand starts on another line (`h(\n a,\n b,\n).size`), that operand marks
//! its line at the same offset, and the line table keeps both entries. An ordinary call
//! (`String.length`, a property getter, `toString()`) marks its line only at its invoke, after its
//! operands. So does an inline one: a conversion that realizes an inlined getter (`Char.code`),
//! and every unsigned operator and conversion, which the standard library declares `inline` over
//! the signed carrier.

use crate::default_call_operands::DefaultCallOperands;
use krusty::fir::{FirBinaryOperation, FirUnaryOperation, SyntheticOriginKind};
use krusty::ir::{
    Callee, ExprId, IrBuiltinCall, IrBuiltinCallKind, IrExpr, IrFile, IrIntrinsic, IrNodeOrigin,
};
use krusty::types::Ty;

/// Whether `expression` states its own line before its operands, keeping that entry where an
/// operand marks another line at the same offset. `realized` says which calls JVM realization
/// implemented with one of kotlinc's intrinsic methods.
pub(crate) fn states_line_before_operands(
    ir: &IrFile,
    realized: &DefaultCallOperands,
    expression: ExprId,
) -> bool {
    // `typeOf<T>()` is kotlinc's `TypeOf` intrinsic wherever it is realized, a reified body's
    // included.
    if is_type_of(ir, expression) {
        return true;
    }
    if let Some(call) = ir.builtin_calls.get(&expression) {
        return is_intrinsic_call(ir, expression, call);
    }
    // A safe call states its line where it declares the receiver temporary, before the receiver,
    // unless an elvis folds it (`JvmSafeCallChainFoldingLowering`).
    realized.is_intrinsic_call(expression)
        || ir.safe_calls.contains(&expression) && !is_elvis_operand(ir, expression)
}

/// Whether kotlinc realizes `call` as an intrinsic call of its own.
fn is_intrinsic_call(ir: &IrFile, expression: ExprId, call: &IrBuiltinCall) -> bool {
    let signed = !is_unsigned(call.result) && !call.operands.iter().any(|&ty| is_unsigned(ty));
    match call.kind {
        IrBuiltinCallKind::Unary(operation) => operation != FirUnaryOperation::Identity && signed,
        IrBuiltinCallKind::Binary(operation) => {
            !matches!(
                operation,
                FirBinaryOperation::BooleanAnd | FirBinaryOperation::BooleanOr
            ) && signed
        }
        // A widening or narrowing between two primitives. An unboxing is no intrinsic call, nor is
        // a conversion that realizes an inlined getter.
        IrBuiltinCallKind::NumericConversion => {
            let inlined = matches!(
                ir.fir_origins.get(&expression),
                Some(IrNodeOrigin::Synthetic {
                    kind: SyntheticOriginKind::InlinedCall,
                    ..
                })
            );
            let primitive_change = matches!(call.operands[..], [from]
                if from.is_numeric_or_char() && call.result.is_numeric_or_char()
                    && from != call.result);
            !inlined && primitive_change && signed
        }
        IrBuiltinCallKind::Intrinsic => matches!(
            ir.expr(expression),
            IrExpr::Call { callee, .. } if matches!(
                **callee,
                Callee::Intrinsic {
                    operation: IrIntrinsic::ArraySize
                        | IrIntrinsic::ArrayGet { .. }
                        | IrIntrinsic::ArraySet { .. }
                        | IrIntrinsic::StringGet
                        | IrIntrinsic::PrimitiveCompare { .. },
                    ..
                }
            )
        ),
    }
}

fn is_type_of(ir: &IrFile, expression: ExprId) -> bool {
    matches!(
        ir.expr(expression),
        IrExpr::Call { callee, .. } if matches!(
            **callee,
            Callee::Intrinsic { operation: IrIntrinsic::TypeOf { .. }, .. }
        )
    )
}

fn is_unsigned(ty: Ty) -> bool {
    ty.non_null().canonical_semantic().is_unsigned()
}

/// Whether `value` is the left value an elvis's temporary holds, through any coercion around it.
pub(crate) fn is_elvis_operand(ir: &IrFile, value: ExprId) -> bool {
    ir.elvis_temporaries.keys().any(|&temporary| {
        let IrExpr::Variable {
            init: Some(mut init),
            ..
        } = *ir.expr(temporary)
        else {
            return false;
        };
        loop {
            if init == value {
                return true;
            }
            match ir.expr(init) {
                IrExpr::TypeOp { arg, .. } => init = *arg,
                _ => return false,
            }
        }
    })
}

/// The line `inv()`'s intrinsic restates where it pushes the all-bits mask, after its receiver.
pub(crate) fn inversion_mask_line(ir: &IrFile, expression: ExprId) -> Option<u32> {
    let call = ir.builtin_calls.get(&expression)?;
    (call.kind == IrBuiltinCallKind::Unary(FirUnaryOperation::BitwiseNot)
        && is_intrinsic_call(ir, expression, call))
    .then(|| ir.source_line(expression))
    .flatten()
    .filter(|&line| line != 0)
}

#[cfg(test)]
mod tests {
    use super::states_line_before_operands;
    use crate::default_call_operands::DefaultCallOperands;
    use krusty::ir::{
        Callee, IrBuiltinCall, IrBuiltinCallKind, IrConst, IrExpr, IrFile, IrIntrinsic,
    };
    use krusty::libraries::InlineKind;
    use krusty::types::{type_name, Ty};

    #[test]
    fn array_set_intrinsic_states_line_before_operands() {
        let mut ir = IrFile::default();
        let array = ir.add_expr(IrExpr::GetValue(0));
        let index = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let value = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::array_set(),
                ret: Ty::Unit,
            }),
            dispatch_receiver: Some(array),
            args: vec![index, value],
        });
        ir.builtin_calls.insert(
            call,
            IrBuiltinCall {
                kind: IrBuiltinCallKind::Intrinsic,
                operands: vec![Ty::Int, Ty::Int],
                result: Ty::Unit,
            },
        );

        assert!(states_line_before_operands(
            &ir,
            &DefaultCallOperands::default(),
            call,
        ));
    }

    #[test]
    fn realized_intrinsic_call_states_line_before_operands() {
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: type_name("java/lang/Object"),
                name: "clone".to_string(),
                descriptor: "()Ljava/lang/Object;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: Some(receiver),
            args: Vec::new(),
        });
        let ordinary = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: type_name("java/lang/Object"),
                name: "toString".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: Some(receiver),
            args: Vec::new(),
        });
        let mut realized = DefaultCallOperands::default();
        realized.record_intrinsic_call(call);

        assert!(states_line_before_operands(&ir, &realized, call));
        assert!(!states_line_before_operands(&ir, &realized, ordinary));

        let unrecorded_static = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name("kotlin/jvm/internal/ArrayIteratorKt"),
                name: "iterator".to_string(),
                descriptor: "([Ljava/lang/Object;)Ljava/util/Iterator;".to_string(),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![receiver],
        });
        assert!(!states_line_before_operands(
            &ir,
            &DefaultCallOperands::default(),
            unrecorded_static,
        ));
    }
}
