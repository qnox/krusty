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

#[test]
fn every_missing_context_parameter_of_a_call_is_its_own_error() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "context(c: String, d: Int) fun two() {}\n\
             context(c: String, d: Int, e: Long) fun three(x: Int) {}\n\
             class K {\n\
             \x20   context(c: String, d: Int) fun member() {}\n\
             }\n\
             fun call() {\n\
             \x20   two()\n\
             \x20   three(1)\n\
             \x20   K().member()\n\
             }\n",
        )],
        &[
            "-Xrender-internal-diagnostic-names".to_string(),
            "-XXLanguage:+ContextParameters".to_string(),
        ],
    );
}

#[test]
fn a_member_property_read_without_its_context_reports_each_missing_parameter() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "class K {\n\
             \x20   context(c: String, d: Int) val p: Int get() = 1\n\
             }\n\
             fun call(k: K) {\n\
             \x20   k.p\n\
             \x20   K().p\n\
             }\n",
        )],
        &[
            "-Xrender-internal-diagnostic-names".to_string(),
            "-XXLanguage:+ContextParameters".to_string(),
        ],
    );
}
