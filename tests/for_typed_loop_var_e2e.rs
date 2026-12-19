//! A `for`-loop variable may carry an explicit type — `for (i: Int in xs)`, including a widened
//! nullable or supertype type `for (c: Char? in str)` / `for (x: Any in uintArrayOf(1u))`. The
//! variable keeps its declared type in the loop body and converts from the element representation.
//! Round-tripped on the JVM.

use super::common;

const LIST_INTERFACE_DECLARATIONS: &str = "\
package sample.model

interface Token {
    fun mark()
}
interface Owner
interface TokenList : List<Token>, Owner
interface TokenOwner {
    val tokens: TokenList
}
";

const LIST_INTERFACE_USAGE: &str = "\
package sample.render

import sample.model.Token
import sample.model.TokenOwner

object Printer {
    private fun StringBuilder.printToken(token: Token) {
        token.mark()
    }

    private fun StringBuilder.printTokens(owner: TokenOwner) {
        for (token in owner.tokens) {
            printToken(token)
        }
    }
}
";

fn run(src: &str) -> Option<String> {
    common::compile_and_run_with_stdlib(src, "Main")
}

#[test]
fn typed_int_loop_var_over_array() {
    const SRC: &str = "fun box(): String {\n\
    var s = 0\n\
    for (i: Int in intArrayOf(1, 2, 3)) { s += i }\n\
    return if (s == 6) \"OK\" else \"fail $s\"\n\
}\n";
    assert_eq!(run(SRC).expect("typed loop var"), "OK");
}

#[test]
fn typed_loop_var_over_range() {
    const SRC: &str = "fun box(): String {\n\
    var s = 0\n\
    for (i: Int in 1..3) { s += i }\n\
    return if (s == 6) \"OK\" else \"fail $s\"\n\
}\n";
    assert_eq!(run(SRC).expect("typed loop var over range"), "OK");
}

#[test]
fn nullable_typed_loop_var_downto() {
    const SRC: &str = "fun box(): String {\n\
    var s = 0\n\
    for (i: Int? in 4 downTo 1) { s += i!! }\n\
    return if (s == 10) \"OK\" else \"fail $s\"\n\
}\n";
    assert_eq!(run(SRC).expect("nullable typed loop var"), "OK");
}

#[test]
fn mixed_int_long_until_uses_a_long_counted_loop() {
    const SRC: &str = "fun box(): String {\n\
    for (i in 0 until Long.MIN_VALUE) error(\"unreachable: $i\")\n\
    return \"OK\"\n\
}\n";
    common::expect_front_end_ok_files_with_stdlib(&[SRC], "mixed Int/Long until loop");
}

#[test]
fn source_interface_inheriting_list_is_iterable() {
    common::expect_front_end_ok_files_with_stdlib(
        &[LIST_INTERFACE_DECLARATIONS, LIST_INTERFACE_USAGE],
        "SourceInterfaceInheritingListIsIterable",
    );
}

#[test]
fn source_class_inheriting_array_list_is_iterable() {
    const SRC: &str = "\
class TokenList : ArrayList<String>()

fun box(): String {
    val tokens = TokenList()
    tokens.add(\"O\")
    tokens.add(\"K\")
    var result = \"\"
    for (token in tokens) {
        result += token
    }
    return result
}
";
    common::expect_box_ok_with_stdlib(SRC, "SourceClassInheritingArrayListIsIterable");
}

#[test]
fn classpath_interface_inheriting_list_preserves_element_type() {
    let Some(diagnostics) = common::checker_diags_against_ref(
        "classpath_interface_inheriting_list_preserves_element_type",
        LIST_INTERFACE_DECLARATIONS,
        LIST_INTERFACE_USAGE,
    ) else {
        return;
    };
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn explicit_value_class_loop_variable_widening_over_arrays() {
    const SRC: &str = "fun box(): String {\n\
    var primSum = 0u\n\
    for (x: Any in uintArrayOf(1u, 2u, 3u)) { primSum += (x as UInt) }\n\
    for (x: UInt? in uintArrayOf(1u, 2u, 3u)) { primSum += x!! }\n\
    var refSum = 0u\n\
    for (x: Any in arrayOf(1u, 2u, 3u)) { refSum += (x as UInt) }\n\
    for (x: UInt? in arrayOf(1u, 2u, 3u)) { refSum += x!! }\n\
    return if (primSum == 12u && refSum == 12u) \"OK\" else \"fail $primSum/$refSum\"\n\
}\n";
    assert_eq!(run(SRC).expect("value-class array upcast"), "OK");
}
