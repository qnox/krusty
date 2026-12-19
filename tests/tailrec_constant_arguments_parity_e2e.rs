use super::common;

const SOURCE: &str = include_str!("box_regressions/tailrecConstantArguments.kt");

#[test]
fn tailrec_constant_arguments_match_kotlinc_and_run_ok() {
    match common::byte_diff_against_kotlinc(
        "TailrecConstantArguments",
        SOURCE,
        "TailrecConstantArgumentsKt",
    ) {
        None => panic!("TailrecConstantArgumentsKt: reference toolchain unavailable"),
        Some(Ok(())) => {}
        Some(Err(error)) => panic!("TailrecConstantArgumentsKt: {error}"),
    }

    assert_eq!(
        common::compile_and_run_box(
            SOURCE,
            "TailrecConstantArguments",
            std::slice::from_ref(&common::stdlib_jar()),
            Some(common::jdk_modules().as_path()),
        )
        .expect("tailrecConstantArguments must compile and run"),
        "OK"
    );
}
