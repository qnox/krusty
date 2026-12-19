//! A private suspend inline function that hands its `crossinline` suspend parameter to a suspend
//! lambda is inlined from its compiled body, as kotlinc does: the caller's suspend lambda becomes
//! its own class and the callee's lambda is regenerated into an `$inlined$` class beside it.

use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/crossinlineSuspendLambdaRetainedByPrivateInline.kt");

fn byte_identical(class: &str) {
    match common::byte_diff_against_kotlinc_cp(
        "crossinline_suspend_regeneration",
        PROGRAM,
        class,
        &[common::stdlib_jar()],
    ) {
        None => eprintln!("skip ({class}: reference toolchain unavailable)"),
        Some(Ok(())) => {}
        Some(Err(e)) => panic!("{e}"),
    }
}

#[test]
fn the_program_runs() {
    let jdk = common::jdk_modules();
    let cp = [common::stdlib_jar(), jdk.clone()];
    assert_eq!(
        common::compile_and_run_box(PROGRAM, "Main", &cp, Some(jdk.as_path()))
            .expect("the program must compile and run"),
        "OK"
    );
}

#[test]
fn the_caller_lambda_is_its_own_suspend_lambda_class() {
    byte_identical("Counter$counted$1");
}

#[test]
fn the_callee_declaring_class_is_unchanged() {
    byte_identical("Counter");
}

#[test]
fn the_facade_requests_its_accessors_in_kotlincs_order() {
    byte_identical("Crossinline_suspend_regenerationKt");
}

#[test]
fn the_regenerated_scope_lambda_matches_kotlinc() {
    byte_identical("Crossinline_suspend_regenerationKt$once$2");
}

const NESTED_PROGRAM: &str = include_str!("box_regressions/crossinlineSuspendLambdaInInlineFun.kt");

/// A private `suspend inline` function whose `crossinline` suspend parameter reaches a suspend
/// lambda through an inlined stdlib `map` and a scope function: kotlinc regenerates the caller's
/// lambda into `Packer$packAll$1` and the callee's lambdas into `$inlined$` classes, loads the
/// captured values as the inlined body's locals, and requests the facade's accessors with the
/// classes before the facade's own functions.
#[test]
fn a_crossinline_suspend_lambda_through_map_and_a_scope_is_regenerated_like_kotlinc() {
    for class in [
        "Packer",
        "Packer$packAll$1",
        "Packer$packAll$1$invokeSuspend$$inlined$mapConcurrent$1",
        "Packer$packAll$1$invokeSuspend$$inlined$mapConcurrent$1$1",
        "ProgKt",
        "ProgKt$mapConcurrent$2",
        "ProgKt$mapConcurrent$2$1$1",
        "ProgKt$myAsync$1",
        "ProgKt$runSuspend$$inlined$Continuation$1",
    ] {
        match common::byte_diff_against_kotlinc_cp(
            "prog",
            NESTED_PROGRAM,
            class,
            &[common::stdlib_jar()],
        ) {
            None => eprintln!("skip ({class}: reference toolchain unavailable)"),
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("{e}"),
        }
    }
}

const SUSPENDING_MAP: &str = "suspend fun step(s: String): String = s\n\n\
    suspend fun f(l: List<String>): List<String> = l.map { step(it) }\n\n\
    fun box(): String = \"OK\"\n";

/// A suspending lambda handed to the standard library's `map` is inlined from `map`'s bytecode into
/// the suspend function, whose coroutine kotlinc builds over the inlined code with the `$i$f$map`
/// and `$i$a$` marker locals the inliner declares.
#[test]
fn a_suspending_map_inlines_the_library_bytecode_into_the_suspend_function() {
    for class in ["MKt", "MKt$f$1"] {
        match common::byte_diff_against_kotlinc_cp(
            "m",
            SUSPENDING_MAP,
            class,
            &[common::stdlib_jar()],
        ) {
            None => eprintln!("skip ({class}: reference toolchain unavailable)"),
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("{e}"),
        }
    }
}
