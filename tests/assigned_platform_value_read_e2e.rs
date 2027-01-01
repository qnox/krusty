//! Differential bytecode-identity check for reading a non-null variable after a Java result was
//! assigned to it: kotlinc asserts the result at the assignment only.

use super::common;

#[test]
fn a_read_after_assigning_a_java_result_is_not_asserted_again() {
    let stem = "AssignedPlatformValueRead";
    let source = include_str!("box_regressions/AssignedPlatformValueRead.kt");
    let classpath = [common::stdlib_jar()];
    match common::byte_diff_against_kotlinc_cp(
        stem,
        source,
        "AssignedPlatformValueReadKt",
        &classpath,
    ) {
        Some(Ok(())) => {}
        Some(Err(error)) => panic!("{stem}: {error}"),
        None => panic!("{stem}: reference kotlinc unavailable"),
    }
    let output =
        common::compile_and_run_box(source, stem, &classpath, Some(&common::jdk_modules()))
            .unwrap_or_else(|| panic!("{stem}: box runner failed to compile/execute"));
    assert_eq!(output, "OK");
}
