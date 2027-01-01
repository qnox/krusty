//! `ResolveTopLevelLambdasAsSyntheticCallArgument` makes a lambda that is no call argument share
//! its returns' constraint system as a call argument does. Without it the returns stand apart and
//! an unconstrained producer among them cannot infer its type.

use super::common;

#[test]
fn a_top_level_lambda_keeps_its_returns_apart_when_the_feature_is_off() {
    // kotlinc takes the disabled feature from its argument and krusty from this directive.
    let source = "// LANGUAGE: -ResolveTopLevelLambdasAsSyntheticCallArgument
fun expectAny(a: Any) {}

var b: Boolean = false

fun <E> myEmptyList(): List<E> = TODO()

fun main() {
    expectAny(x@{
        if (b) return@x myEmptyList()

        myEmptyList<String>()
    })
}

val x: Any = x@{
    if (b) return@x myEmptyList()

    myEmptyList<String>()
}
";
    common::assert_errors_match_kotlinc(
        &[("Main.kt", source)],
        &["-XXLanguage:-ResolveTopLevelLambdasAsSyntheticCallArgument".to_string()],
    );
}
