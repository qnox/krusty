//! An inline function whose expression body constructs an ordinary class over several lines keeps
//! kotlinc's shape: only an anonymous object's construction is narrowed to the declared result
//! inside the inline frame and ends the expansion on its closing `nop`.

use super::common;

const SOURCE: &str = "open class Box(val value: Int)\n\
inline fun make(value: Int): Box =\n\
\x20   Box(\n\
\x20       value\n\
\x20   )\n\
fun run(): Int = make(1).value\n";

#[test]
fn a_multi_line_ordinary_constructor_in_an_inline_expression_body_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "InlineExpressionBodyConstructor",
        SOURCE,
        &["InlineExpressionBodyConstructorKt", "Box"],
    );
}
