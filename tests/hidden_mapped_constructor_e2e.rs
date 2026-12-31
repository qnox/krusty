//! kotlinc offers no JDK constructor that `JvmBuiltInsSignatures.HIDDEN_CONSTRUCTOR_SIGNATURES`
//! names on a mapped builtin, so `String(bytes)` is the `kotlin.text` function, which decodes as
//! UTF-8, while `java.lang.String(bytes)` is still the Java constructor.

use super::common;

const SOURCE: &str = r#"
fun decoded(o: java.io.ByteArrayOutputStream): String = String(o.toByteArray())
fun declared(bytes: ByteArray): String = String(bytes)
fun range(o: java.io.ByteArrayOutputStream): String = String(o.toByteArray(), 0, 1)
fun chars(s: java.lang.StringBuilder): String = String(s.toString().toCharArray())
fun builder(s: java.lang.StringBuilder): String = String(s)
fun platformDefault(o: java.io.ByteArrayOutputStream) = java.lang.String(o.toByteArray())
"#;

#[test]
fn mapped_string_calls_resolve_like_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "HiddenMappedConstructor",
        SOURCE,
        "HiddenMappedConstructorKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("HiddenMappedConstructorKt differs from kotlinc: {diff}"));
}
