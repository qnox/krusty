//! With `ParseLambdaWithSuspendModifier` off, `suspend { … }` is a call to the built-in `suspend`
//! function, and a `return@suspend` leaving its lambda through the call's implicit label is
//! `RETURN_FOR_BUILT_IN_SUSPEND`. An explicit label is accepted. Every program goes through kotlinc
//! and the complete reports are compared, names included.

use super::common;

/// The feature is switched off for kotlinc by its flag and for krusty by the source directive,
/// which is how a reference-only flag reaches krusty in this harness.
fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            &format!("// LANGUAGE: -ParseLambdaWithSuspendModifier\n{source}"),
        )],
        &[
            "-Xrender-internal-diagnostic-names".to_string(),
            "-XXLanguage:-ParseLambdaWithSuspendModifier".to_string(),
        ],
    );
}

#[test]
fn a_return_through_the_implicit_label_of_the_builtin_suspend_is_named() {
    assert_matches_kotlinc(
        "fun bar() {\n\
         \x20   suspend {\n\
         \x20       return@suspend\n\
         \x20   }\n\
         \n\
         \x20   suspend {\n\
         \x20       run {\n\
         \x20           return@suspend\n\
         \x20       }\n\
         \x20   }\n\
         \n\
         \x20   suspend l@{\n\
         \x20       return@l\n\
         \x20   }\n\
         \n\
         \x20   suspend suspend@{\n\
         \x20       return@suspend\n\
         \x20   }\n\
         \n\
         \x20   val x = suspend@{\n\
         \x20       suspend {\n\
         \x20           return@suspend\n\
         \x20       }\n\
         \x20   }\n\
         }\n",
    );
}
