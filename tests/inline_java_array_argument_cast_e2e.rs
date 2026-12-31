//! Differential bytecode-identity check for a Java array result received as a wider array type:
//! kotlinc casts it to the receiving erasure after its not-null assertion.

use super::common;

#[test]
fn a_java_array_result_is_cast_to_the_receiving_erasure_like_kotlinc() {
    let stem = "InlineJavaArrayArgumentCast";
    let source = include_str!("box_regressions/InlineJavaArrayArgumentCast.kt");
    let classpath = [common::stdlib_jar()];
    match common::byte_diff_against_kotlinc_cp(
        stem,
        source,
        "InlineJavaArrayArgumentCastKt",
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
