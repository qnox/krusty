//! A platform-typed property read straight from its static field names the field in the check
//! kotlinc writes (`checkNotNullExpressionValue(value, "p")`), as a read of an instance field
//! already does; a read through the getter names `<get-p>(...)`.
use super::common;

const SOURCE: &str = r#"val topLevel = System.lineSeparator()

object Holder {
    val inObject = System.lineSeparator()

    fun read(): Boolean = inObject.isEmpty()
}

class Box {
    val inClass = System.lineSeparator()

    fun read(): Boolean = inClass.isEmpty()
}

fun fromFacade(): Boolean = topLevel.isEmpty()

fun fromOtherClass(): Boolean = Holder.inObject.isEmpty()

fun box(): String {
    if (fromFacade() || Holder.read() || Box().read() || fromOtherClass()) return "fail"
    return "OK"
}
"#;

#[test]
fn a_static_field_read_names_the_property_in_its_platform_check() {
    common::assert_class_code_matches_kotlinc(
        "DirectStaticFieldPlatformCheck",
        SOURCE,
        "DirectStaticFieldPlatformCheckKt",
    );
}
