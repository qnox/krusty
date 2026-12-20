//! Two overloads that pass a trailing lambda to the same function type, one of them only after a
//! defaulted leading parameter, are equally specific; Kotlin prefers the one whose call uses no
//! default argument. The signature pass shapes the lambda before selection is final, and an
//! expression-bodied caller's result type depends on that selection.

use super::common;

/// A family the selector cannot decide keeps the lambda unshaped. The direct `(Int) -> Unit`
/// overload selects on its own, but the defaulted-slot family's `(String) -> Unit` and
/// `(Boolean) -> Unit` overloads tie, so the call is ambiguous rather than committed to `Int`.
#[test]
fn an_undecided_family_keeps_the_call_ambiguous() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "fun pick(block: (Int) -> Unit) = \"int\"\n\
             fun pick(n: Int = 0, block: (String) -> Unit) = \"string\"\n\
             fun pick(m: Long = 0, block: (Boolean) -> Unit) = \"boolean\"\n\
             fun shaped(): String = pick { it + 1 }\n",
        )],
        &[],
    );
}

/// Incomparable lambda receivers tie the same way: `String.() -> Unit` and `Int.() -> Unit` leave
/// `{ length }` unshaped, so kotlinc reports the ambiguity and then the unresolved `length`.
#[test]
fn incomparable_lambda_receivers_keep_the_call_ambiguous() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "fun pick(block: String.() -> Unit) = \"string\"\n\
             fun pick(n: Int = 0, block: Int.() -> Unit) = \"int\"\n\
             fun test() = pick { length }\n",
        )],
        &[],
    );
}
