//! A context parameter no value in scope fills is `NO_CONTEXT_ARGUMENT`, naming the parameter as
//! kotlinc renders it (`c: String`) for calls and for top-level property reads and writes. Every
//! program goes through kotlinc and the complete reports, names included, are compared.

use super::common;

#[test]
fn an_underscore_context_parameter_is_named_underscore() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "context(_: String) fun f() {}\n\
             fun call() { f() }\n",
        )],
        &[
            "-Xrender-internal-diagnostic-names".to_string(),
            "-XXLanguage:+ContextParameters".to_string(),
        ],
    );
}
