//! A function type delegated to a value of a class that declares `invoke` itself.

use super::common;

const SOURCE: &str = "\
object E : (Int) -> Int {
    override fun invoke(p1: Int): Int = p1 + 1
}

val doubling = object : (Int) -> Int by E {}

class Wrapper(e: E) : (Int) -> Int by e

fun main() {
    println(doubling(1))
    println(Wrapper(E)(2))
}
";

/// The forwarder calls the delegate at its own class, as kotlinc does (`E.invoke`), not through the
/// function interface it implements.
#[test]
fn a_delegated_function_type_calls_the_delegates_own_invoke() {
    common::assert_classes_identical_to_kotlinc(
        "delegate_function_type_own_member",
        SOURCE,
        &[
            "E",
            "Delegate_function_type_own_memberKt$doubling$1",
            "Wrapper",
        ],
    );
}
