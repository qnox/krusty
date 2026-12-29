//! Value classes inside enum entry arguments. The shared program's classes are compared byte for byte with kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassEnumEntryArgument.kt");

/// Inline lambdas in entry arguments, which declare locals there. These classes are only run: an
/// entry argument's inlined locals take other slots than kotlinc's, with or without a value class.
const INLINED: &str = r#"
var log = ""

fun note(value: Any) {
    log += "$value;"
}

@JvmInline
value class Count(val raw: Int)

enum class Kept(val count: Count) {
    A(Count(1).also { log += "$it;" }),
    B(Count(2).let { note(it); it }),
    C(run { val kept = Count(3); note(kept); kept }),
}

fun box(): String {
    if (Kept.A.count != Count(1) || Kept.B.count != Count(2) || Kept.C.count != Count(3)) {
        return "values: ${Kept.A.count} ${Kept.B.count} ${Kept.C.count}"
    }
    return if (log == "Count(raw=1);Count(raw=2);Count(raw=3);") "OK" else "log: $log"
}
"#;

#[test]
fn an_enum_entry_argument_boxes_value_classes_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassEnumEntryArgument",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassEnumEntryArgumentKt",
            "Count",
            "Name",
            "Taken",
            "Widened",
            "Defaulted",
        ],
    );
}

#[test]
fn an_inlined_lambda_in_an_enum_entry_argument_boxes_what_it_reads() {
    assert_eq!(
        common::compile_and_run_with_stdlib(INLINED, "EnumEntryInlined").as_deref(),
        Some("OK")
    );
}
