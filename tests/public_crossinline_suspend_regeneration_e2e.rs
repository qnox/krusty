//! A public inline function whose `crossinline` suspend parameter is captured by the anonymous
//! objects it builds (a `Flow.map`) is inlined from its compiled body, as kotlinc does: each call
//! regenerates the objects into `$inlined$` classes of its own, with the parameter's literal (a
//! lambda or a callable reference) placed in the object that invokes it.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/crossinlineSuspendObjectInPublicInline.kt");
const STEM: &str = "crossinline_suspend_object_in_public_inline";

fn byte_identical(class: &str) {
    match common::byte_diff_against_kotlinc_cp(STEM, PROGRAM, class, &[common::stdlib_jar()]) {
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
fn every_call_regenerates_the_objects_of_the_callee_like_kotlinc() {
    let facade = "Crossinline_suspend_object_in_public_inlineKt";
    for suffix in [
        "",
        "$map$1",
        "$map$1$collect$1",
        "$map$1$collect$2",
        "$map$1$collect$2$emit$1",
        "$fromLambda$$inlined$map$1",
        "$fromLambda$$inlined$map$1$2",
        "$fromReference$$inlined$map$1",
        "$fromReference$$inlined$map$1$2",
        "$flowOf$1",
        "$flowOf$1$collect$1",
        "$box$1",
        "$box$1$1",
        "$box$1$2",
        "$blocking$$inlined$Continuation$1",
    ] {
        byte_identical(&format!("{facade}{suffix}"));
    }
}

const FLOW_MAP: &str = include_str!("box_regressions/flowMapRegeneratedFromPublicCrossinline.kt");
const FLOW_MAP_STEM: &str = "flow_map_regenerated_from_public_crossinline";

#[test]
fn a_flow_map_over_callable_references_runs() {
    let jdk = common::jdk_modules();
    let cp = [common::stdlib_jar(), jdk.clone()];
    assert_eq!(
        common::compile_and_run_box(FLOW_MAP, "Main", &cp, Some(jdk.as_path()))
            .expect("the program must compile and run"),
        "OK"
    );
}

#[test]
fn a_flow_map_over_callable_references_regenerates_its_objects_like_kotlinc() {
    let facade = "Flow_map_regenerated_from_public_crossinlineKt";
    let classes = [
        format!("{facade}$map$$inlined$unsafeTransform$1"),
        format!("{facade}$map$$inlined$unsafeTransform$1$2"),
        format!("{facade}$map$$inlined$unsafeTransform$1$2$1"),
        format!("{facade}$topLevelCtor$$inlined$map$1"),
        format!("{facade}$topLevelCtor$$inlined$map$1$2"),
        format!("{facade}$topLevelDefaultCtor$$inlined$map$1$2"),
        "ViewModel".to_string(),
        "ViewModel$special$$inlined$map$1$2".to_string(),
        "ViewModel$special$$inlined$map$2$2".to_string(),
        "ViewModel$special$$inlined$map$3$2".to_string(),
    ];
    for class in classes {
        match common::byte_diff_against_kotlinc_cp(
            FLOW_MAP_STEM,
            FLOW_MAP,
            &class,
            &[common::stdlib_jar()],
        ) {
            None => eprintln!("skip ({class}: reference toolchain unavailable)"),
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("{e}"),
        }
    }
}

const RESULT_COMPANION: &str =
    include_str!("box_regressions/continuationLambdaMapsResultCompanion.kt");
const RESULT_COMPANION_STEM: &str = "continuation_lambda_maps_result_companion";

#[test]
fn a_lambda_moved_into_a_continuation_object_keeps_its_nested_classes_in_the_host_class() {
    let jdk = common::jdk_modules();
    let cp = [common::stdlib_jar(), jdk.clone()];
    assert_eq!(
        common::compile_and_run_box(RESULT_COMPANION, "Main", &cp, Some(jdk.as_path()))
            .expect("the program must compile and run"),
        "OK"
    );
    let facade = "Continuation_lambda_maps_result_companionKt";
    for class in [
        facade.to_string(),
        format!("{facade}$box$$inlined$Continuation$1"),
    ] {
        match common::byte_diff_against_kotlinc_cp(
            RESULT_COMPANION_STEM,
            RESULT_COMPANION,
            &class,
            &[common::stdlib_jar()],
        ) {
            None => eprintln!("skip ({class}: reference toolchain unavailable)"),
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("{e}"),
        }
    }
}
