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

/// Entries that leave out some value class arguments and write others. Only run: a parameter over
/// `N(val n: String?)` is declared as its carrier here and as `N` by kotlinc.
const OMITTED: &str = r#"
@JvmInline
value class I(val i: Int)

@JvmInline
value class S(val s: String)

@JvmInline
value class N(val n: String?)

enum class Kept(val i: I = I(9), val s: S? = S("d"), val n: N = N(null)) {
    X,
    Z(s = null),
    W(n = N("w")),
}

fun box(): String {
    val got = Kept.values().joinToString { "${it.i};${it.s};${it.n}" }
    return if (got == "I(i=9);S(s=d);N(n=null), I(i=9);null;N(n=null), I(i=9);S(s=d);N(n=w)") {
        "OK"
    } else {
        got
    }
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

#[test]
fn an_enum_entry_crosses_only_the_parameters_it_supplies() {
    assert_eq!(
        common::compile_and_run_with_stdlib(OMITTED, "EnumEntryOmitted").as_deref(),
        Some("OK")
    );
}
