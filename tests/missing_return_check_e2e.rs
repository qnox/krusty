//! Missing-return check: a block-body function with a non-`Unit` return type must return a value on
//! every path (kotlinc rejects `fun f(): Int { }`). Covers the checker's `body_terminates` analysis.
//!
//! The REJECT cases assert a diagnostic; the ACCEPT cases assert NO diagnostic — the latter guard
//! against the analysis regressing into false positives on valid terminating shapes (exhaustive
//! `when`, `while (true)`, `Nothing`-returning calls, `try`/`finally`, `throw`).

use super::common;

fn diags(src: &str) -> Vec<String> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::front_end_diagnostics(src, &[stdlib], Some(jdk.as_path()))
}

fn assert_missing_return(src: &str) {
    let diagnostics = diags(src);
    if diagnostics == ["<skip: no stdlib>"] {
        return;
    }
    assert_eq!(diagnostics, ["missing return statement."], "source: {src}");
}

fn assert_accepts(src: &str) {
    let diagnostics = diags(src);
    if diagnostics == ["<skip: no stdlib>"] {
        return;
    }
    assert_eq!(diagnostics, Vec::<String>::new(), "source: {src}");
}

// ---- must be REJECTED ------------------------------------------------------

#[test]
fn empty_block_body() {
    assert_missing_return("fun f(): Int { }");
}

#[test]
fn body_with_no_return() {
    assert_missing_return("fun g() {}\nfun f(): Int { g() }");
}

#[test]
fn bare_trailing_value_not_returned() {
    // A block body does NOT return its trailing expression (unlike an expression body).
    assert_missing_return("fun f(): Int { 5 }");
}

#[test]
fn if_without_else_return() {
    assert_missing_return("fun f(c: Boolean): Int { if (c) return 1 }");
}

#[test]
fn if_else_one_branch_falls_through() {
    assert_missing_return("fun f(c: Boolean): Int { if (c) return 1 else { val x = 2 } }");
}

#[test]
fn when_arm_falls_through() {
    assert_missing_return(
        "fun f(x: Int): Int { when (x) { 1 -> return 1; 2 -> { } else -> return 3 } }",
    );
}

#[test]
fn nullable_return_still_required() {
    assert_missing_return("fun f(): String? { }");
}

// ---- must be ACCEPTED (guard against false positives) ----------------------

#[test]
fn plain_return() {
    assert_accepts("fun f(): Int { return 1 }");
}

#[test]
fn if_else_both_return() {
    assert_accepts("fun f(x: Int): Int { if (x > 0) return 1 else return 2 }");
}

#[test]
fn when_with_else_all_return() {
    assert_accepts("fun f(x: Int): Int { when (x) { 1 -> return 1; else -> return 2 } }");
}

#[test]
fn exhaustive_enum_when_without_else() {
    assert_accepts(
        "enum class E { A, B }\nfun f(x: E): Int { when (x) { E.A -> return 1; E.B -> return 2 } }",
    );
}

#[test]
fn trailing_throw() {
    assert_accepts("fun f(): Int { throw RuntimeException() }");
}

#[test]
fn infinite_while_true() {
    assert_accepts("fun f(): Int { while (true) { } }");
}

#[test]
fn nothing_returning_call() {
    assert_accepts("fun f(): Int { error(\"x\") }");
}

#[test]
fn try_finally_returns() {
    assert_accepts("fun f(): Int { try { return 1 } finally { println() } }");
}

#[test]
fn try_catch_both_return() {
    assert_accepts("fun f(): Int { try { return 1 } catch (e: Exception) { return 2 } }");
}

#[test]
fn unit_body_needs_no_return() {
    assert_accepts("fun f(): Unit { }");
    assert_accepts("fun f() { }");
}

#[test]
fn nothing_return_type() {
    assert_accepts("fun f(): Nothing { throw RuntimeException() }");
}

#[test]
fn early_return_in_loop_then_return() {
    assert_accepts("fun f(xs: List<Int>): Int { for (x in xs) { if (x > 0) return x }; return 0 }");
}

#[test]
fn nothing_returning_user_function_tail_call() {
    assert_accepts("fun fail(): Nothing = throw RuntimeException()\nfun f(): Int { fail() }");
    assert_accepts("fun fail(): Nothing = throw RuntimeException()\nfun f(x: Int): Int { if (x > 0) return 1 else fail() }");
}

#[test]
fn infinite_do_while() {
    assert_accepts("fun f(): Int { do { println(\"x\") } while (true) }");
}

#[test]
fn do_while_return_in_body() {
    assert_accepts("fun f(): Int { do { return 1 } while (false) }");
}

#[test]
fn do_while_break_then_return_still_needs_a_return() {
    assert_missing_return("fun f(c: Boolean): Int { do { if (c) break; return 1 } while (false) }");
}

/// Official box `try/finally12.kt`: the `finally` return covers the `break`, so the loop leaves
/// the function.
#[test]
fn do_while_finally_return_covers_break() {
    assert_accepts(
        "fun f(): String {\n\
var x: Any = 42\n\
do {\n\
try { throw Exception() } catch (e: Throwable) { x = \"OK\"; break } finally { return x.toString() }\n\
} while (false)\n\
}\n",
    );
}

#[test]
fn while_false_body_return_does_not_count() {
    assert_missing_return("fun f(): Int { while (false) { return 1 } }");
}

#[test]
fn do_while_conditional_return_can_still_fall_through() {
    assert_missing_return("fun f(): Int { do { if (false) return 1 } while (false) }");
}

// ---- endless loops ---------------------------------------------------------

/// A function the lambda of which is invoked in place, as kotlin's `run` declares.
const IN_PLACE: &str = "fun f(x: Int?): Int { run { LOOP } }";

fn in_place(body: &str) -> String {
    IN_PLACE.replace("LOOP", body)
}

#[test]
fn endless_loop_in_a_lambda_invoked_in_place_ends_the_function() {
    assert_accepts(&in_place("while (true) { if (x != null) return x }"));
    assert_accepts(&in_place("do { if (x != null) return x } while (true)"));
    assert_accepts(&in_place(
        "while (true) { while (true) { break }; if (x == null) continue; return x }",
    ));
}

#[test]
fn broken_loop_in_a_lambda_invoked_in_place_still_needs_a_return() {
    assert_missing_return(&in_place("while (true) { if (x == null) break; return x }"));
}

#[test]
fn break_out_of_an_endless_loop_still_needs_a_return() {
    assert_missing_return("fun f(): Int { while (true) { break } }");
    assert_missing_return("fun f(): Int { do { break } while (true) }");
    assert_missing_return("fun f(): Int { outer@ while (true) { while (true) { break@outer } } }");
}

#[test]
fn break_from_a_lambda_leaves_the_endless_loop() {
    assert_missing_return("fun f(x: Int?): Int { while (true) { x?.let { break } } }");
}

#[test]
fn an_unreachable_break_does_not_complete_an_endless_loop() {
    assert_accepts("fun f(): Int { while (true) { return 1; break } }");
    assert_accepts(
        "fun f(x: Int): Int { while (true) { if (x > 0) return 1 else throw Error(); break } }",
    );
    assert_accepts("fun f(x: Int): Int { while (true) { when { x > 0 -> continue; else -> return 2 }; break } }");
    assert_accepts("fun f(): Int { while (true) { while (true) { }; break } }");
    assert_missing_return("fun f(): Int { do { if (false) { break } } while (true) }");
}

#[test]
fn a_return_to_the_lambda_leaves_the_loop_but_not_the_function() {
    assert_missing_return("fun f(): Int { val x = run { while (true) { return@run 1 } } }");
    assert_missing_return("fun f(): Int { val x = run { do { return@run 1 } while (false) } }");
    assert_accepts("fun f(): Int { while (true) { run { return@run } } }");
}
