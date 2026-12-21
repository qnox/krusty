use super::common;

const SOURCE: &str = include_str!("box_regressions/forInUnsignedArrays.kt");

#[test]
fn for_in_unsigned_arrays_match_kotlinc_and_run_ok() {
    match common::byte_diff_against_kotlinc("ForInUnsignedArrays", SOURCE, "ForInUnsignedArraysKt")
    {
        None => panic!("ForInUnsignedArraysKt: reference toolchain unavailable"),
        Some(Ok(())) => {}
        Some(Err(error)) => panic!("ForInUnsignedArraysKt: {error}"),
    }

    assert_eq!(
        common::compile_and_run_box(
            SOURCE,
            "ForInUnsignedArrays",
            std::slice::from_ref(&common::stdlib_jar()),
            Some(common::jdk_modules().as_path()),
        )
        .expect("forInUnsignedArrays must compile and run"),
        "OK"
    );
}
