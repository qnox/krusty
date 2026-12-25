//! A library inline body is bracketed by `beforeInlineCall`/`afterInlineCall`, so FixStack saves
//! the operands the caller already pushed, only when the body has a loop, a try/catch or a
//! suspension point (`requiresEmptyStackOnEntry`). A straight-line body such as `apply` or `also`
//! runs over the caller's operands: the receiver of a field write stays on the operand stack while
//! the value is built, and no local above the method's locals is written.

use super::common;

const FIELD_WRITE: &str = "\
class Builder {\n\
    fun build(): String = \"x\"\n\
}\n\
\n\
class Holder {\n\
    private var item: String? = null\n\
\n\
    fun item(configure: Builder.() -> Unit) {\n\
        item = Builder().apply(configure).build()\n\
    }\n\
}\n\
";

const FUNCTION_VALUE_ARGUMENT: &str = "\
class Builder {\n\
    fun build(): String = \"x\"\n\
}\n\
\n\
class Holder {\n\
    private var item: String? = null\n\
\n\
    fun item(configure: (Builder) -> Unit) {\n\
        item = Builder().also(configure).build()\n\
    }\n\
}\n\
";

#[test]
fn a_straight_line_library_body_runs_over_the_receiver_of_a_field_write() {
    common::assert_class_code_matches_kotlinc("LibraryInlineBracketApply", FIELD_WRITE, "Holder");
}

#[test]
fn a_library_body_given_a_function_value_runs_over_the_receiver_of_a_field_write() {
    common::assert_class_code_matches_kotlinc(
        "LibraryInlineBracketAlso",
        FUNCTION_VALUE_ARGUMENT,
        "Holder",
    );
}
