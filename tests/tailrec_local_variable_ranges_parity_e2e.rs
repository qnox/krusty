use super::common;

const SOURCE: &str = include_str!("box_regressions/tailrecLocalVariableRanges.kt");

#[test]
fn tailrec_local_variable_ranges_match_kotlinc_and_run_ok() {
    match common::byte_diff_against_kotlinc(
        "TailrecLocalVariableRanges",
        SOURCE,
        "TailrecLocalVariableRangesKt",
    ) {
        None => panic!("TailrecLocalVariableRangesKt: reference toolchain unavailable"),
        Some(Ok(())) => {}
        Some(Err(error)) => panic!("TailrecLocalVariableRangesKt: {error}"),
    }

    assert_eq!(
        common::compile_and_run_box(
            SOURCE,
            "TailrecLocalVariableRanges",
            std::slice::from_ref(&common::stdlib_jar()),
            Some(common::jdk_modules().as_path()),
        )
        .expect("tailrecLocalVariableRanges must compile and run"),
        "OK"
    );
}
