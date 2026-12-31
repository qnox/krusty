use super::*;

/// A type parameter is compared as the types its bounds admit, so a condition outside them can
/// never be equal to the subject, nor can a parameter condition outside the subject's type.
#[test]
fn a_condition_outside_a_type_parameters_bounds_is_not_comparable() {
    let (errors, _) = check(
        "open class Base\n\
         fun <T : Base> a(x: T) = when (x) { \"s\" -> 1; else -> 2 }\n\
         fun <T : String> b(x: T) = when (x) { 1 -> 1; else -> 2 }\n\
         fun <T : Int> c(x: T, l: Long) = when (x) { l -> 1; else -> 2 }\n\
         fun <T : String> d(x: Int, t: T) = when (x) { t -> 1; else -> 2 }\n\
         fun <T : Long> e(x: T) = when (x) { 1 -> 1; else -> 2 }",
    );
    assert_eq!(
        errors,
        [
            "when condition type 'String' is not comparable to subject 'T'",
            "when condition type 'Int' is not comparable to subject 'T'",
            "when condition type 'Long' is not comparable to subject 'T'",
            "when condition type 'T' is not comparable to subject 'Int'",
            "when condition type 'Int' is not comparable to subject 'T'",
        ]
    );
}

/// Context-sensitive resolution reads a bare entry name against the parameter's enum bound, in a
/// `when` condition as in `==`.
#[test]
fn a_bare_entry_name_resolves_against_a_type_parameters_enum_bound() {
    ok(
        "// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType\n\
        enum class E { A, B }\n\
        fun <T : E> f(x: T) = when (x) { A -> 1; else -> 0 }",
    );
}
