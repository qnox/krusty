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
