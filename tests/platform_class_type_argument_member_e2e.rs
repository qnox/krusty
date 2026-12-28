//! A class type argument bound to a Java platform type keeps its mark through a non-null bound:
//! `C<String!>.v` is `String!` for `class C<T : Any>(val v: T)`, so a read that reaches a non-null
//! receiver is checked and named `<get-v>(...)`, as kotlinc does.
use super::common;

const SOURCE: &str = r#"class C<T : Any>(val v: T)

class D<T>(val v: T)

fun <T : Any> make(t: T) = C(t)

fun inferred(): Boolean {
    val c = C(System.lineSeparator())
    return c.v.isEmpty()
}

fun direct(): Boolean = C(System.lineSeparator()).v.isEmpty()

fun viaCall(): Boolean = make(System.lineSeparator()).v.isEmpty()

fun unbounded(): Boolean = D(System.lineSeparator()).v.isEmpty()

fun result(): String = C(System.lineSeparator()).v

fun box(): String {
    if (inferred()) return "fail inferred"
    if (direct()) return "fail direct"
    if (viaCall()) return "fail viaCall"
    if (unbounded()) return "fail unbounded"
    return if (result().length > 0) "OK" else "fail result"
}
"#;

#[test]
fn a_class_type_argument_keeps_its_platform_mark_through_a_non_null_bound() {
    common::assert_class_code_matches_kotlinc(
        "PlatformClassTypeArgumentMember",
        SOURCE,
        "PlatformClassTypeArgumentMemberKt",
    );
}
