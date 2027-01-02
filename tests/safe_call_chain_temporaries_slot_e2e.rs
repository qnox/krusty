//! kotlinc's `JvmSafeCallChainFoldingLowering` folds `a?.f()?.g() ?: rhs` into one `when` whose
//! conditions each declare a temporary (`{ val t = <call>; t != null }`) in a transparent scope.
//! A temporary is declared before its initializer is evaluated, so the selector of each link, and
//! the vararg array or inline body in it, sits above the temporary that holds the link's own
//! result. Every temporary of the chain lives to its end, the right side of an elvis included, and
//! a stable binding as the first receiver has none (the optimizer reads it in place). A later
//! local that reuses a freed slot keeps the gap open, so the numbers are visible in the class.

use super::common;

fn assert_chain_matches_kotlinc(stem: &str, functions: &str) {
    let source = format!("{functions}\n");
    common::assert_class_code_matches_kotlinc(stem, &source, &format!("{stem}Kt"));
}

#[test]
fn a_chain_over_a_stable_binding_declares_each_links_result_before_its_selector() {
    assert_chain_matches_kotlinc(
        "ChainStableReceiver",
        "\
fun one(o: String?): String? { val d = o?.trimEnd('.') ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n\
fun two(o: String?): String? { val d = o?.trimEnd('.')?.trim() ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n\
fun twoLast(o: String?): String? { val d = o?.trim()?.trimEnd('.') ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n\
fun three(o: String?): String? { val d = o?.trim()?.trim()?.trimEnd('.') ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n\
fun threeFirst(o: String?): String? { val d = o?.trimEnd('.')?.trim()?.trim() ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n",
    );
}

#[test]
fn a_chain_without_an_elvis_has_no_temporary_for_its_last_result() {
    assert_chain_matches_kotlinc(
        "ChainWithoutElvis",
        "\
fun first(o: String?): String? { val d = o?.trimEnd('.')?.trim(); val z = \"q\".trimEnd('y'); return d + z }\n\
fun last(o: String?): String? { val d = o?.trim()?.trimEnd('.'); val z = \"q\".trimEnd('y'); return d + z }\n\
fun single(o: String?): String? { val d = o?.trimEnd('.'); val z = \"q\".trimEnd('y'); return d + z }\n",
    );
}

#[test]
fn a_chain_over_a_cast_or_a_call_holds_the_receiver_temporary_too() {
    assert_chain_matches_kotlinc(
        "ChainUnstableReceiver",
        "\
fun cast(o: Any?): String? { val d = (o as? String)?.trimEnd('.') ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n\
fun castTwo(o: Any?): String? { val d = (o as? String)?.trim()?.trimEnd('.') ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n\
fun castFirst(o: Any?): String? { val d = (o as? String)?.trimEnd('.')?.trim() ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n\
fun call(o: Any?): String? { val d = o?.toString()?.trimEnd('.') ?: return null; val z = \"q\".trimEnd('x'); return d + z }\n",
    );
}

#[test]
fn an_elvis_over_a_chain_with_a_primitive_or_a_value_on_the_right_declares_the_same_temporaries() {
    assert_chain_matches_kotlinc(
        "ChainElvisResults",
        "\
fun primitive(o: String?): Int { val d = o?.trimEnd('.')?.length ?: return 0; val z = \"q\".trimEnd('y'); return d + z.length }\n\
fun primitiveLast(o: String?): Int { val d = o?.trim()?.trimEnd('.')?.length ?: return 0; val z = \"q\".trimEnd('y'); return d + z.length }\n\
fun value(o: String?): String { val d = o?.trimEnd('.')?.trim() ?: \"q\".trimEnd('x'); val z = \"q\".trimEnd('y'); return d + z }\n\
fun valueLast(o: String?): String { val d = o?.trim()?.trimEnd('.') ?: \"q\".trimEnd('x'); val z = \"q\".trimEnd('y'); return d + z }\n",
    );
}

#[test]
fn an_inline_selector_in_a_chain_starts_above_the_temporaries_declared_before_it() {
    assert_chain_matches_kotlinc(
        "ChainInlineSelector",
        "\
fun letFirst(o: String?): String { val d = o?.let { it.trimEnd('.') } ?: return \"\"; val z = \"q\".trimEnd('y'); return d + z }\n\
fun letMiddle(o: String?): String { val d = o?.let { it.trimEnd('.') }?.trim() ?: return \"\"; val z = \"q\".trimEnd('y'); return d + z }\n\
fun letLast(o: String?): String { val d = o?.trim()?.let { it.trimEnd('.') } ?: return \"\"; val z = \"q\".trimEnd('y'); return d + z }\n\
fun takeIfLast(o: String?): String { val d = o?.trimEnd('.')?.takeIf { it.isNotBlank() } ?: return \"\"; val z = \"q\".trimEnd('y'); return d + z }\n",
    );
}
