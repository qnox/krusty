//! A conditional returned to an inline lambda is the lambda's result: it keeps its primitive type,
//! and the enclosing declaration's `Int?` boxes it once.

use super::common;

const SOURCE: &str =
    "fun labelled(c: Boolean, x: Int): Int? = run { return@run if (c) x else 0 }\n";

#[test]
fn a_labelled_lambda_result_is_boxed_once_like_kotlinc() {
    let pair = common::ModuleClassPair::compile(&[("Labelled.kt", SOURCE)], "LabelledKt");
    let (kotlinc, krusty) = pair.method_code("LabelledKt", "labelled");
    assert_eq!(krusty, kotlinc);
}
