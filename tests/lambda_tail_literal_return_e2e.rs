//! A lambda whose last statement is itself a lambda literal takes that literal's type as its
//! result, so a valueless `return@outer` written inside the literal is `RETURN_TYPE_MISMATCH` next
//! to its `RETURN_NOT_ALLOWED`. A tail that is a call, or a `return` with a value, reports only the
//! latter. Every program goes through kotlinc and the complete reports are compared, names
//! included.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_valueless_return_inside_a_tail_lambda_literal_is_a_type_mismatch() {
    assert_matches_kotlinc(
        "fun a() {\n\
         \x20   val plain = l@{ { return@l } }\n\
         \x20   val suspending = l@{ suspend { return@l } }\n\
         \x20   val valued = l@{ { return@l 1 } }\n\
         }\n",
    );
}

#[test]
fn a_tail_call_with_a_lambda_argument_reports_only_the_prohibited_return() {
    assert_matches_kotlinc(
        "fun <T> id(block: () -> T): () -> T = block\n\
         fun <T> suspendId(block: suspend () -> T): suspend () -> T = block\n\
         fun a() {\n\
         \x20   val call = l@{ id { return@l } }\n\
         \x20   val suspendCall = l@{ suspendId { return@l } }\n\
         }\n",
    );
}

#[test]
fn the_builtin_suspend_label_resolves_to_the_enclosing_lambda_when_the_modifier_parses() {
    assert_matches_kotlinc(
        "fun bar() {\n\
         \x20   suspend {\n\
         \x20       return@suspend\n\
         \x20   }\n\
         \n\
         \x20   suspend {\n\
         \x20       run {\n\
         \x20           return@suspend\n\
         \x20       }\n\
         \x20   }\n\
         \n\
         \x20   suspend l@{\n\
         \x20       return@l\n\
         \x20   }\n\
         \n\
         \x20   suspend suspend@{\n\
         \x20       return@suspend\n\
         \x20   }\n\
         \n\
         \x20   val x = suspend@{\n\
         \x20       suspend {\n\
         \x20           return@suspend\n\
         \x20       }\n\
         \x20   }\n\
         }\n",
    );
}
