//! An indexed `get` reads its receiver's type arguments like any member call, so an element a
//! Java value fixed into a generic result is guarded where an extension or a declaration with a
//! non-null type consumes it, as kotlinc guards it.

use super::common;

const SOURCE: &str = "\
import java.util.Date\n\
import java.util.Optional\n\
\n\
private fun <T> wrap(value: T): List<T> = listOf(value)\n\
\n\
private fun Date.describe(): String = \"date\"\n\
\n\
fun direct(box: Optional<Date>): String = listOf(box.get())[0].describe()\n\
\n\
fun viaSource(box: Optional<Date>): String = wrap(box.get())[0].describe()\n\
\n\
fun viaLocal(box: Optional<Date>): String {\n\
    val values = listOf(box.get())\n\
    return values[0].describe()\n\
}\n\
";

#[test]
fn an_indexed_get_keeps_the_marks_of_its_receivers_elements() {
    common::assert_class_code_matches_kotlinc("IndexedGetEnhanced", SOURCE, "IndexedGetEnhancedKt");
}
