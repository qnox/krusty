//! A regenerated object named inside an inlined lambda's body.
//!
//! kotlinc numbers the copies an inline call makes under the function that holds the call. When
//! the call is written in the body of a lambda passed to an inline function, that function is the
//! lambda (`box$lambda$0`), though the copy is still enclosed by the method the body was inlined
//! into.

use super::common;

const SOURCE: &str = "\
inline fun capture(crossinline f: (String) -> String): () -> String = { f(\"K\") }
fun direct(): String = capture { it + \"x\" }()
fun inLambda(): String = run { capture { it + \"x\" } }()
fun inNestedLambda(): String = run { run { capture { it + \"y\" } } }()
fun box(): String {
    val outer = capture { it + \"z\" }
    return if (direct() + inLambda() + inNestedLambda() + outer() == \"\") \"fail\" else \"OK\"
}
";

#[test]
fn a_regenerated_object_in_an_inlined_lambda_is_named_after_the_lambda() {
    common::assert_classes_identical_to_kotlinc(
        "InlineLambdaRegeneratedObjectNames",
        SOURCE,
        &[
            "InlineLambdaRegeneratedObjectNamesKt",
            "InlineLambdaRegeneratedObjectNamesKt$direct$$inlined$capture$1",
            "InlineLambdaRegeneratedObjectNamesKt$inLambda$lambda$0$$inlined$capture$1",
            "InlineLambdaRegeneratedObjectNamesKt$inNestedLambda$lambda$0$0$$inlined$capture$1",
            "InlineLambdaRegeneratedObjectNamesKt$box$$inlined$capture$1",
        ],
    );
}

const OPERAND_SOURCE: &str = "\
interface Named {
    fun name(): String
}
inline fun <reified T> make(): Named = object : Named {
    val type = T::class
    override fun name() = \"made\"
}
fun box(): String = make<String>().name().let { if (it == \"made\") \"OK\" else it }
";

/// The receiver of the inline call is evaluated before its lambda's body begins, so a copy made
/// there is not named after the lambda.
#[test]
fn a_regenerated_object_in_an_inline_call_operand_is_not_named_after_the_lambda() {
    common::assert_classes_identical_to_kotlinc(
        "InlineLambdaOperandObjectNames",
        OPERAND_SOURCE,
        &[
            "InlineLambdaOperandObjectNamesKt",
            "InlineLambdaOperandObjectNamesKt$box$$inlined$make$1",
            "Named",
        ],
    );
}
