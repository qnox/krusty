use crate::ir::{Callee, IrExpr, IrTypeOp};
use crate::types::{Ty, TyKind};

use super::tests::lower_single_source;

#[test]
fn generic_call_result_boundary_keeps_declared_and_selected_types() {
    let ir = lower_single_source(
        "interface ResultShape\n\
         class SelectedResult : ResultShape\n\
         class OtherResult : ResultShape\n\
         fun <T> produce(): T = OtherResult() as T\n\
         fun nested(flag: Boolean): ResultShape =\n\
             if (flag) (if (flag) produce() else SelectedResult()) else OtherResult()\n",
        "GenericCallResultBoundary",
    );

    let boundaries = ir
        .declaration_result_coercions
        .iter()
        .filter_map(|&coercion| {
            let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } = ir.expr(coercion)
            else {
                return None;
            };
            let IrExpr::Call {
                callee: call_callee,
                ..
            } = ir.expr(*arg)
            else {
                return None;
            };
            let Callee::Local { function, .. } = &**call_callee else {
                return None;
            };
            (ir.functions[*function as usize].name == "produce").then_some((
                *arg,
                *type_operand,
                ir.call_declared_ret.get(arg).copied(),
            ))
        })
        .collect::<Vec<_>>();

    assert_eq!(boundaries.len(), 1, "{boundaries:?}");
    let (call, selected, declared) = boundaries[0];
    assert_eq!(selected, Ty::obj("SelectedResult"));
    assert!(matches!(
        declared.map(Ty::kind),
        Some(TyKind::TyParam(_, _))
    ));
    assert_eq!(ir.logical_type(call), None);
    assert_eq!(
        ir.logical_type(
            ir.declaration_result_coercions
                .iter()
                .copied()
                .find(|&id| { matches!(ir.expr(id), IrExpr::TypeOp { arg, .. } if *arg == call) })
                .expect("produce result boundary")
        ),
        Some(Ty::obj("SelectedResult"))
    );
}

#[test]
fn property_field_read_keeps_the_declared_result_of_its_getter() {
    let ir = lower_single_source(
        "private class Box<T>(val value: T)\n\
         fun read(box: Box<Int>): Int = box.value\n",
        "GenericFieldResultBoundary",
    );
    let declared = ir
        .declaration_result_coercions
        .iter()
        .filter_map(|&coercion| match ir.expr(coercion) {
            IrExpr::TypeOp { arg, .. }
                if matches!(ir.expr(*arg), IrExpr::Checked(operation)
                    if matches!(**operation, crate::ir::IrCheckedOperation::PropertyRead { .. })) =>
            {
                Some(ir.call_declared_ret.get(arg).copied())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(declared.len(), 1, "{declared:?}");
    assert!(matches!(
        declared[0].map(Ty::kind),
        Some(TyKind::TyParam(_, _))
    ));
}

/// `inline fun <T> foo(z: Z<T>) = z.s` called as `foo(z as Z<Data>)`. The property's own type
/// parameter and the function's are different identities, so the template already coerces the
/// read. After inlining, that coercion is the frame's value, and the type parameter the call
/// site still has to check is the one recorded on the frame.
#[test]
fn inlined_generic_property_result_keeps_an_erased_type_parameter() {
    let ir = lower_single_source(
        "class Z<T>(val s: T)\n\
         class Data(val x: Int)\n\
         inline fun <T> foo(z: Z<T>) = z.s\n\
         fun read(z: Z<String>): Data = foo(z as Z<Data>)\n",
        "InlinedGenericPropertyResult",
    );
    let arg = ir
        .declaration_result_coercions
        .iter()
        .find_map(|&coercion| match ir.expr(coercion) {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if *type_operand == Ty::obj("Data") => Some(*arg),
            _ => None,
        })
        .expect("call-site coercion to Data");
    let mut expression = arg;
    let mut erased = None;
    let terminal = loop {
        if erased.is_none() {
            erased = ir.erased_inline_declaration_type(expression);
        }
        match ir.expr(expression) {
            IrExpr::Block {
                value: Some(value), ..
            } => expression = *value,
            _ => break expression,
        }
    };
    assert!(
        erased.is_some_and(|declared| declared.non_null().is_ty_param()),
        "the inline frame must keep the function's erased result, saw {erased:?}"
    );
    assert!(
        matches!(
            ir.expr(terminal),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                ..
            }
        ),
        "the frame value is the template's own result coercion, not the property read"
    );
}
