//! `kotlin.native.Platform.getAvailableProcessors()` reads the process environment's
//! `KOTLIN_NATIVE_AVAILABLE_PROCESSORS` before it asks the system for the processor count.
//!
//! PLATFORM-SPECIFIC: `kotlin.native.Platform` exists only on Native, and the override is a fact of
//! the process the program runs in, which a shared `box()` program cannot set. kotlinc-native builds
//! and runs the program first, in each environment; krusty's Native lane must answer the same.
use super::common;

const PROGRAM: &str = "\
import kotlin.experimental.ExperimentalNativeApi\n\
\n\
@OptIn(ExperimentalNativeApi::class)\n\
fun main() {\n\
    println(kotlin.native.Platform.getAvailableProcessors())\n\
}\n";

const OVERRIDE: &str = "KOTLIN_NATIVE_AVAILABLE_PROCESSORS";

/// What kotlinc-native's own build of [`PROGRAM`] prints in `environment`.
fn reference_answer(environment: &[(&str, &str)]) -> String {
    common::kotlinc_native_program_in_environment(&[], &[], PROGRAM, environment)
}

/// What krusty's Native lane builds of [`PROGRAM`] prints in `environment`.
fn krusty_answer(stem: &str, environment: &[(&str, &str)]) -> Option<String> {
    let target = krusty_native::NativeTarget::host()?;
    if !krusty_native::can_link(target) {
        return None;
    }
    let image = common::native_backend::native_image(&[(stem, PROGRAM)], target)
        .unwrap_or_else(|outcome| panic!("{stem}: the native backend must lower it: {outcome:?}"));
    let output = common::native_backend::run_native_image_in_environment(
        &image,
        stem,
        &[],
        b"",
        environment,
    )
    .unwrap_or_else(|outcome| panic!("{stem}: it must run: {outcome:?}"));
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn the_count_comes_from_the_system_when_the_override_is_unset() {
    let reference = reference_answer(&[]);
    assert!(
        reference
            .trim()
            .parse::<u32>()
            .is_ok_and(|count| count >= 1),
        "kotlinc-native answered {reference:?}"
    );
    if let Some(answer) = krusty_answer("AvailableProcessorsUnset", &[]) {
        assert_eq!(answer, reference);
    }
}

#[test]
fn the_override_replaces_the_count() {
    for value in ["3", "11"] {
        let environment = [(OVERRIDE, value)];
        let reference = reference_answer(&environment);
        assert_eq!(
            reference,
            format!("{value}\n"),
            "kotlinc-native with {value}"
        );
        if let Some(answer) = krusty_answer("AvailableProcessorsOverride", &environment) {
            assert_eq!(answer, reference, "krusty with {value}");
        }
    }
}
