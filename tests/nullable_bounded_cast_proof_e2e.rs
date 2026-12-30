//! A cast to a type parameter bounded by a nullable type proves nothing about nullability: the value
//! may still be null, so the members of its class stay out of reach. kotlinc rejects the same three
//! reads, as unsafe calls.

use super::common;

#[test]
fn a_cast_to_a_nullable_bounded_parameter_keeps_the_value_nullable() {
    const SRC: &str = "interface A\n\
open class K {\n\
    val p: String = \"p\"\n\
}\n\
fun <T : K?, R : A?> generic(k: T): String {\n\
    k as R\n\
    return k.p\n\
}\n\
fun <R : A?> declared(k: K?): String {\n\
    k as R\n\
    return k.p\n\
}\n\
fun <T : K?, R : A?> tested(k: T): String {\n\
    k as R\n\
    if (k is A?) return k.p\n\
    return \"\"\n\
}\n";
    let jdk = common::jdk_modules();
    let diagnostics =
        common::front_end_diagnostics(SRC, &[common::stdlib_jar()], Some(jdk.as_path()));
    let unresolved = "unresolved reference 'p' on receiver of type 'A?'.";
    assert_eq!(diagnostics, [unresolved, unresolved, unresolved]);
}
