use super::*;

/// A function-typed extension receiver relates its parameters contravariantly and its result
/// covariantly, so a reference with the wrong variance does not select the operator.
#[test]
fn function_extension_operator_rejects_wrong_variance() {
    let source = "\
open class Base
class Sub : Base()
fun wrongFn(x: Sub): Base = x
operator fun ((Base) -> Sub).unaryPlus(): Int = 1
fun use(): Int = +::wrongFn
";
    let (files, types, diagnostics) = retained_standalone_source_set(&[source]);
    let unary = files[0]
        .expr_arena
        .iter()
        .enumerate()
        .find_map(|(index, expression)| {
            matches!(expression, Expr::Unary { op: UnOp::Plus, .. }).then_some(ExprId(index as u32))
        })
        .expect("unary expression");
    assert!(types[0]
        .resolved_operator_call(unary, "unaryPlus")
        .is_none());
    assert_eq!(diagnostics.diags.len(), 1, "{:?}", diagnostics.diags);
    let error = &diagnostics.diags[0];
    assert_eq!(
        error.msg,
        "operator cannot be applied to 'KFunction1<Sub, Base>'"
    );
    assert_eq!(
        &source[error.span.lo as usize..error.span.hi as usize],
        "+::wrongFn"
    );
}
