use super::common;

const SOURCE: &str = include_str!("box_regressions/elseIfChainSwitch.kt");

#[test]
fn else_if_chains_match_kotlinc_switches_and_run_ok() {
    match common::byte_diff_against_kotlinc("ElseIfChainSwitch", SOURCE, "ElseIfChainSwitchKt") {
        None => panic!("ElseIfChainSwitchKt: reference toolchain unavailable"),
        Some(Ok(())) => {}
        Some(Err(error)) => panic!("ElseIfChainSwitchKt: {error}"),
    }

    assert_eq!(
        common::compile_and_run_box(
            SOURCE,
            "ElseIfChainSwitch",
            std::slice::from_ref(&common::stdlib_jar()),
            Some(common::jdk_modules().as_path()),
        )
        .expect("elseIfChainSwitch must compile and run"),
        "OK"
    );
}
