//! A property whose type is inferred from a `param.member` initializer (`var c = from.i`, where
//! `from` is a constructor parameter of another user class) now resolves. The collection-phase
//! literal-type inferencer previously resolved a member read only through the classpath, which can't
//! see the module's own classes, so the property's type erased to `Error` and the file was skipped.

use crate::common;

#[test]
fn property_type_from_asserted_initializer() {
    let src = r#"
class Settings {
    val separator = System.getProperty("path.separator")!!
    fun value(): String = separator
}

fun box(): String {
    return if (Settings().value().isNotEmpty()) "OK" else "FAIL"
}
"#;
    common::expect_box_ok_with_stdlib(src, "PropInferAsserted");
}
