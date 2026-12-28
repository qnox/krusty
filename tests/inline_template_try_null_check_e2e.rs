//! A source inline function whose body null-checks a parameter before a `try` is expanded the way
//! kotlinc expands it: the null check keeps its reload because a line number stands at its target,
//! so the template's own temporaries are still folded away.

use super::common;

const TEMPLATE_WITH_TRY: &str = "\
enum class Occupation { A, B }\n\
\n\
private inline fun <reified T : Enum<T>> safe(value: String?): T? {\n\
    if (value == null) return null\n\
    return try {\n\
        enumValueOf<T>(value)\n\
    } catch (_: IllegalArgumentException) {\n\
        null\n\
    }\n\
}\n\
\n\
class Reader {\n\
    fun read(s: String?): Occupation? = safe<Occupation>(s)\n\
}\n\
";

#[test]
fn a_try_after_a_null_check_in_an_inline_template_folds_its_argument_temporary() {
    common::assert_class_code_matches_kotlinc(
        "InlineTemplateTryNullCheck",
        TEMPLATE_WITH_TRY,
        "Reader",
    );
}
