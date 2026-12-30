use crate::ir::{IrExpr, IrFile};
use crate::types::Ty;

use super::lower_single_source;

fn unnamed_temporaries_of_type(ir: &IrFile, target: Ty) -> usize {
    ir.exprs
        .iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::Variable {
                    ty,
                    named: false,
                    ..
                } if *ty == target
            )
        })
        .count()
}

#[test]
fn non_null_scalar_safe_call_folds_into_value_elvis() {
    let ir = lower_single_source(
        "fun length(value: String?): Int = value?.length ?: -1\n",
        "SafeCallElvisScalar",
    );
    assert_eq!(unnamed_temporaries_of_type(&ir, Ty::nullable(Ty::Int)), 0);

    let property_ir = lower_single_source(
        "fun make(): String? = null\nval len: Int = make()?.length ?: -1\n",
        "SafeCallElvisProperty",
    );
    assert_eq!(
        unnamed_temporaries_of_type(&property_ir, Ty::nullable(Ty::Int)),
        0
    );
}

#[test]
fn discarded_statement_elvis_keeps_its_nullable_temporary() {
    let before_next = lower_single_source(
        "class E(val i: Int)\n\
         fun dropBeforeNext(e: E?) { e?.i ?: return; val x = 1 }\n",
        "SafeCallElvisDiscardedBeforeNext",
    );
    assert_eq!(
        unnamed_temporaries_of_type(&before_next, Ty::nullable(Ty::Int)),
        1
    );

    let drop_only = lower_single_source(
        "class E(val i: Int)\n\
         fun dropOnly(e: E?) { e?.i ?: return }\n",
        "SafeCallElvisDiscardedOnly",
    );
    assert_eq!(
        unnamed_temporaries_of_type(&drop_only, Ty::nullable(Ty::Int)),
        1
    );

    let do_while_break = lower_single_source(
        "class E(val i: Int)\n\
         fun o1(e: E?) { do { e?.i ?: break } while (false) }\n",
        "SafeCallElvisDoWhileBreak",
    );
    assert_eq!(
        unnamed_temporaries_of_type(&do_while_break, Ty::nullable(Ty::Int)),
        1
    );

    let for_range_return = lower_single_source(
        "class E(val i: Int)\n\
         fun o6(e: E?, x: Int) { for (k in 0..x) { val y = k; e?.i ?: return } }\n",
        "SafeCallElvisForRangeReturn",
    );
    assert_eq!(
        unnamed_temporaries_of_type(&for_range_return, Ty::nullable(Ty::Int)),
        1
    );
}

#[test]
fn reference_safe_call_keeps_its_nullable_elvis_temporary() {
    let ir = lower_single_source(
        "class Box(val name: String)\n\
         fun name(b: Box?): String = b?.name ?: \"\"\n",
        "SafeCallElvisReference",
    );
    assert_eq!(
        unnamed_temporaries_of_type(&ir, Ty::nullable(Ty::String)),
        1
    );
}
