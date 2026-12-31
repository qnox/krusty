//! The legacy `suspend { … }` call form and `@Synchronized` on a suspend function or lambda, judged
//! like kotlinc against its complete error list: MODIFIER_FORM_FOR_NON_BUILT_IN_SUSPEND,
//! NON_MODIFIER_FORM_FOR_BUILT_IN_SUSPEND and SYNCHRONIZED_ON_SUSPEND_ERROR, with the
//! `ParseLambdaWithSuspendModifier` feature off and on.

use super::common;
use super::diagnostics_parity_support::errors;

const MODIFIER_FORM: &str =
    "calls in the form of 'suspend {}' are deprecated because 'suspend' in \
    this context will have the meaning of a modifier. Surround the lambda with parentheses: \
    'suspend({ ... })'.";
const NON_MODIFIER_FORM: &str = "'suspend' function can only be called in the form of a modifier \
    of a lambda: suspend { ... }.";
const SYNCHRONIZED: &str =
    "'@Synchronized' annotation is not applicable to 'suspend' functions and lambdas.";

fn assert_errors_match_kotlinc(
    file: &str,
    source: &str,
    suspend_modifier: bool,
    expected: &[(usize, usize, &str)],
) {
    let stdlib = common::stdlib_jar();
    let sign = if suspend_modifier { '+' } else { '-' };
    let result = common::compiler_diagnostics_with_reference_args(
        &[(file, source)],
        std::slice::from_ref(&stdlib),
        &[format!("-XXLanguage:{sign}ParseLambdaWithSuspendModifier")],
    );
    assert_ne!(result.krusty_code, 0, "krusty silently accepted source");
    assert_ne!(
        result.reference_code, 0,
        "kotlinc unexpectedly accepted source"
    );
    let mut krusty_errors = errors(&result.krusty_stderr);
    krusty_errors.extend(errors(&result.krusty_stdout));
    let kotlinc_errors = errors(&result.reference_stderr);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        krusty_errors
            .iter()
            .map(|error| (error.line, error.column, error.message.as_str()))
            .collect::<Vec<_>>(),
        expected
    );
}

fn with_feature(source: &str, suspend_modifier: bool) -> String {
    let sign = if suspend_modifier { '+' } else { '-' };
    format!("// LANGUAGE: {sign}ParseLambdaWithSuspendModifier\n{source}")
}

const NON_BUILT_IN: &str = "\
fun <R> suspend(block: suspend () -> R): suspend () -> R = block

class A {
    infix fun <R> suspend(block: suspend () -> R): suspend () -> R = block
}

@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Ann

fun bar() {
    suspend {
        println()
    }
    @Ann suspend {
        println()
    }
    suspend() {
        println()
    }
    suspend({ println() })
    suspend<Unit> {
        println()
    }
    A().suspend {
        println()
    }
    A().suspend() {
        println()
    }
    A().suspend({ println() })
    A().suspend<Unit> {
        println()
    }
    with(A()) {
        suspend {
            println()
        }
        suspend() {
            println()
        }
    }
    A() suspend {
        println()
    }
    A() suspend ({
        println()
    })
}
";

#[test]
fn a_call_named_suspend_that_is_not_the_built_in_is_rejected_in_the_modifier_form_like_kotlinc() {
    assert_errors_match_kotlinc(
        "ModifierFormForNonBuiltIn.kt",
        &with_feature(NON_BUILT_IN, false),
        false,
        &[
            (13, 5, MODIFIER_FORM),
            (16, 10, MODIFIER_FORM),
            (26, 9, MODIFIER_FORM),
            (37, 9, MODIFIER_FORM),
            (44, 9, MODIFIER_FORM),
        ],
    );
}

#[test]
fn with_the_suspend_modifier_only_a_member_or_infix_call_keeps_the_modifier_form_like_kotlinc() {
    assert_errors_match_kotlinc(
        "ModifierFormForNonBuiltInAfter.kt",
        &with_feature(NON_BUILT_IN, true),
        true,
        &[(26, 9, MODIFIER_FORM), (44, 9, MODIFIER_FORM)],
    );
}

const BUILT_IN: &str = "\
fun bar() {
    suspend {
        println()
    }
    kotlin.suspend {
        println()
    }
    suspend() {
        println()
    }
    suspend({ println() })
    suspend<Unit> {
        println()
    }
    val w: (suspend () -> Int) -> Any? = ::suspend
}

fun main(suspend: WLambdaInvoke) {
    suspend {}
}

class WLambdaInvoke {
    operator fun invoke(l: () -> Unit) {}
}
";

#[test]
fn the_built_in_suspend_is_rejected_outside_the_modifier_form_like_kotlinc() {
    assert_errors_match_kotlinc(
        "NonModifierFormForBuiltIn.kt",
        &with_feature(BUILT_IN, false),
        false,
        &[
            (6, 12, NON_MODIFIER_FORM),
            (9, 5, NON_MODIFIER_FORM),
            (12, 5, NON_MODIFIER_FORM),
            (13, 5, NON_MODIFIER_FORM),
            (16, 44, NON_MODIFIER_FORM),
            (20, 5, MODIFIER_FORM),
        ],
    );
}

#[test]
fn with_the_suspend_modifier_a_suspend_variable_is_invoked_like_any_other_like_kotlinc() {
    assert_errors_match_kotlinc(
        "NonModifierFormForBuiltInAfter.kt",
        &with_feature(BUILT_IN, true),
        true,
        &[
            (6, 12, NON_MODIFIER_FORM),
            (9, 5, NON_MODIFIER_FORM),
            (12, 5, NON_MODIFIER_FORM),
            (13, 5, NON_MODIFIER_FORM),
            (16, 44, NON_MODIFIER_FORM),
        ],
    );
}

const SYNCHRONIZED_SOURCE: &str = "\
@Synchronized
suspend fun foo(f: () -> Unit): Unit = f()

fun builder(c: suspend () -> Unit) {}

val a: suspend () -> Unit
    get() = @Synchronized {}
val b: suspend () -> Unit = @Synchronized {}
val c = builder(@Synchronized {})
val d = @Synchronized suspend {}

fun test() {
    @Synchronized
    suspend fun foo(f: () -> Unit): Unit = f()

    val b: suspend () -> Unit = @Synchronized {}
    val c = builder(@Synchronized {})
    @Synchronized
    fun plain() {}
    val plainLambda: () -> Unit = @Synchronized {}
}
";

#[test]
fn synchronized_on_a_suspend_function_or_lambda_is_rejected_like_kotlinc() {
    assert_errors_match_kotlinc(
        "SynchronizedOnSuspend.kt",
        &with_feature(SYNCHRONIZED_SOURCE, false),
        false,
        &[
            (2, 1, SYNCHRONIZED),
            (8, 13, SYNCHRONIZED),
            (9, 29, SYNCHRONIZED),
            (10, 17, SYNCHRONIZED),
            (11, 9, "this annotation is not applicable to target 'expression'. Applicable targets: function, getter, setter"),
            (14, 5, SYNCHRONIZED),
            (17, 33, SYNCHRONIZED),
            (18, 21, SYNCHRONIZED),
        ],
    );
}

#[test]
fn with_the_suspend_modifier_synchronized_on_a_suspend_lambda_is_rejected_like_kotlinc() {
    assert_errors_match_kotlinc(
        "SynchronizedOnSuspendAfter.kt",
        &with_feature(SYNCHRONIZED_SOURCE, true),
        true,
        &[
            (2, 1, SYNCHRONIZED),
            (8, 13, SYNCHRONIZED),
            (9, 29, SYNCHRONIZED),
            (10, 17, SYNCHRONIZED),
            (11, 9, SYNCHRONIZED),
            (14, 5, SYNCHRONIZED),
            (17, 33, SYNCHRONIZED),
            (18, 21, SYNCHRONIZED),
        ],
    );
}

#[test]
fn a_safe_call_named_suspend_written_with_only_a_lambda_is_rejected_like_kotlinc() {
    let source = "\
class Holder {
    fun <R> suspend(block: () -> R) {}
}

fun use(holder: Holder?) {
    holder?.suspend {
    }
    holder?.suspend({ })
    holder?.suspend<Unit> { }
}
";
    assert_errors_match_kotlinc(
        "SafeSuspendCall.kt",
        &with_feature(source, false),
        false,
        &[(7, 13, MODIFIER_FORM)],
    );
}
