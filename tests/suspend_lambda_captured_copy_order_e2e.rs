//! An inline call written in a suspend lambda copies each captured field the inlined lambda reads
//! into a local after the call's operands and before the callee's frame opens. A guarded callee such
//! as `use` opens its frame with the exception local, so the copy comes ahead of that local.

use super::common;

#[test]
fn captured_fields_are_copied_before_a_guarded_inline_frame_like_kotlinc() {
    const SRC: &str = r#"import java.io.StringReader

fun suspendLambdas(sb: StringBuilder, text: StringReader): suspend () -> Unit = {
    text.buffered().use { reader -> reader.forEachLine { sb.appendLine(it) } }
}

fun twoCaptures(sb: StringBuilder, prefix: String, text: StringReader): suspend () -> Unit = {
    text.buffered().use { reader -> reader.forEachLine { sb.appendLine(prefix + it) } }
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("SuspendLambdaCapturedCopyOrder.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
