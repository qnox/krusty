//! An `@InlineOnly` call whose argument is a Java value committed to a declared non-null
//! parameter: kotlinc lowers that implicit check through a temporary the argument stores, so it
//! evaluates every argument before the body instead of reading them where the body loads them.

use super::common;

const SOURCE: &str = "\
import java.io.ByteArrayOutputStream\n\
\n\
fun decode(out: ByteArrayOutputStream): String = String(out.toByteArray(), Charsets.UTF_8)\n\
\n\
fun asserted(out: ByteArrayOutputStream): String = String(out.toByteArray()!!, Charsets.UTF_8)\n\
";

#[test]
fn a_platform_argument_keeps_the_stored_path() {
    common::assert_class_code_matches_kotlinc(
        "InPlacePlatformArgument",
        SOURCE,
        "InPlacePlatformArgumentKt",
    );
}
