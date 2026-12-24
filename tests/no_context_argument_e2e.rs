//! A context parameter no value in scope fills is `NO_CONTEXT_ARGUMENT`, naming the parameter as
//! kotlinc renders it (`c: String`) for calls and for top-level property reads and writes. Every
//! program goes through kotlinc and the complete reports, names included, are compared.

use super::common;

#[test]
fn a_missing_context_argument_is_named_for_calls_and_top_level_properties() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "// LANGUAGE: +ContextParameters\n\
             context(c: String) fun f(): Int = c.length\n\
             context(c: String) val p: Int get() = c.length\n\
             context(c: String) var q: Int\n\
             \x20   get() = c.length\n\
             \x20   set(v) { println(c) }\n\
             fun call() { f() }\n\
             fun read(): Int = p\n\
             fun write() { q = 1 }\n\
             fun filled() = with(\"x\") { f() + p }\n",
        )],
        &[
            "-Xrender-internal-diagnostic-names".to_string(),
            "-XXLanguage:+ContextParameters".to_string(),
        ],
    );
}
