//! A local initialized from a value whose upper bound admits `null` (captured star projection
//! or unbounded type parameter) must retain its nullability instead of narrowing to non-null.

use super::*;

#[test]
fn captured_star_and_unbounded_type_param_locals_do_not_narrow_non_null() {
    let mut diagnostics = DiagSink::new();
    let _ = crate::frontend::analyze_source_standalone(
        r#"
sealed interface Value<T> {
    val unwrappedValue: T
}

fun badStar(v: Value<*>): Int {
    val x = v.unwrappedValue
    return x.hashCode()
}

fun <T> badGeneric(t: T): Int {
    val x: Any? = t
    return x.hashCode()
}
"#,
        &mut diagnostics,
    );
    let messages: Vec<_> = diagnostics.diags.iter().map(|d| d.msg.as_str()).collect();
    assert_eq!(
        messages,
        [
            "Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Any?'.",
            "Only safe (?.) or non-null asserted (!!.) calls are allowed on a nullable receiver of type 'Any?'.",
        ]
    );
}
