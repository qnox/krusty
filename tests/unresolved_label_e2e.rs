//! An unresolvable `return@label` or `this@label` is `UNRESOLVED_LABEL` on the `@`, compared with
//! kotlinc's complete report, names included.

use super::common;

#[test]
fn an_unresolved_label_is_named_on_return_and_this() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "fun a(xs: List<Int>) {\n\
             \x20   xs.forEach { return@nope }\n\
             \x20   val v = 1 ?: return@gone\n\
             \x20   val t = this@absent\n\
             }\n\
             fun b(): Int { run { return@b 1 }; return@c 2 }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}
