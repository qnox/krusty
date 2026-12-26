//! A `return` of a Java value in expression position (`x ?: return java()`) is committed to the
//! declared non-null result like a return statement: kotlinc checks it with
//! `Intrinsics.checkNotNullExpressionValue`.

use super::common;

const SOURCE: &str = "\
fun pair(s: String?): Pair<String, String>? = if (s == null) null else Pair(s, s)\n\
\n\
fun destructured(s: String?): java.util.Optional<String> {\n\
    val (x, y) = pair(s) ?: return java.util.Optional.empty()\n\
    return java.util.Optional.of(x + y)\n\
}\n\
\n\
fun plain(s: String?): java.util.Optional<String> {\n\
    val p = pair(s) ?: return java.util.Optional.empty()\n\
    return java.util.Optional.of(p.first)\n\
}\n\
\n\
fun discarded(s: String?): java.util.Optional<String> {\n\
    pair(s) ?: return java.util.Optional.empty()\n\
    return java.util.Optional.empty()\n\
}\n\
";

#[test]
fn a_platform_value_returned_from_an_elvis_is_checked() {
    common::assert_class_code_matches_kotlinc(
        "ElvisReturnPlatform",
        SOURCE,
        "ElvisReturnPlatformKt",
    );
}
