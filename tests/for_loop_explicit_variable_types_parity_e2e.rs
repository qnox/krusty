use super::common;

const SOURCE: &str = include_str!("box_regressions/forLoopExplicitVariableTypes.kt");

#[test]
fn for_loop_explicit_variable_types_match_kotlinc_and_run_ok() {
    match common::byte_diff_against_kotlinc(
        "ForLoopExplicitVariableTypes",
        SOURCE,
        "ForLoopExplicitVariableTypesKt",
    ) {
        None => panic!("ForLoopExplicitVariableTypesKt: reference toolchain unavailable"),
        Some(Ok(())) => {}
        Some(Err(error)) => panic!("ForLoopExplicitVariableTypesKt: {error}"),
    }

    assert_eq!(
        common::compile_and_run_box(
            SOURCE,
            "ForLoopExplicitVariableTypes",
            std::slice::from_ref(&common::stdlib_jar()),
            Some(common::jdk_modules().as_path()),
        )
        .expect("forLoopExplicitVariableTypes must compile and run"),
        "OK"
    );
}
