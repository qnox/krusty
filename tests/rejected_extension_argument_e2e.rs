//! What a rejected extension call reports about the arguments it does admit.

use super::common;

/// A rejected extension call checks an argument for a formal nothing has bound against what the
/// declared bound admits, so a nullable one passes and only the other argument is reported.
#[test]
fn a_rejected_extension_call_admits_nullable_arguments_at_a_nullable_bounded_formal() {
    let sources = [(
        "Rejected.kt",
        r#"class Box
fun <T> Box.put(value: T, count: Int) {}

fun <U> use(box: Box, text: String?, other: U) {
    box.put(text, "a")
    box.put(null, "b")
    box.put(other, "c")
}
"#,
    )];
    let reference_args = common::language_directives::kotlinc_args(sources[0].1);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        [
            "Rejected.kt:5:19: argument type mismatch: actual type is 'String', but 'Int' was expected.",
            "Rejected.kt:6:19: argument type mismatch: actual type is 'String', but 'Int' was expected.",
            "Rejected.kt:7:20: argument type mismatch: actual type is 'String', but 'Int' was expected.",
        ]
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}
