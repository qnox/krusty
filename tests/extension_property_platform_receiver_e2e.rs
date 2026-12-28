//! A Java value read through a non-null extension property receiver is checked like the receiver of
//! an extension call: kotlinc's implicit not-null cast guards the getter's receiver argument, so a
//! local, a loop variable, a lambda parameter and a Java SAM lambda parameter all get
//! `Intrinsics.checkNotNull` before `File.extension` is read.
use super::common;

const SOURCE: &str = r#"import java.io.File

fun local(dir: File): String {
    val first = dir.listFiles()!![0]
    return first.extension
}

fun loop(dir: File) {
    for (file in dir.listFiles()!!) println(file.nameWithoutExtension)
}

fun sam(dir: File): Array<File>? = dir.listFiles { file -> file.extension == "yml" }

fun mapped(dir: File): List<String> = dir.listFiles()!!.map { it.extension }

fun safe(file: File?): String? = file?.extension
"#;

#[test]
fn a_java_value_read_through_an_extension_property_receiver_is_checked() {
    common::assert_class_code_matches_kotlinc(
        "ExtensionPropertyPlatformReceiver",
        SOURCE,
        "ExtensionPropertyPlatformReceiverKt",
    );
}

const GENERIC_RECEIVER: &str = r#"val <T : Any> T.tag: String get() = "OK"

fun generic(key: String): String = System.getProperty(key).tag
"#;

#[test]
fn a_generic_extension_property_receiver_is_not_checked() {
    common::assert_class_code_matches_kotlinc(
        "GenericExtensionPropertyPlatformReceiver",
        GENERIC_RECEIVER,
        "GenericExtensionPropertyPlatformReceiverKt",
    );
}

const OTHER_USES: &str = r#"import java.io.File

class Holder {
    val File.mem: String get() = name
    var File.cell: String
        get() = name
        set(value) { println(value) }
}

var File.mut: String
    get() = name
    set(value) { println(value) }

fun assigned(dir: File) {
    val file = dir.listFiles()!![0]
    file.mut = "a"
}

fun compound(dir: File) {
    val file = dir.listFiles()!![0]
    file.mut += "b"
}

fun safeAssigned(file: File?) {
    file?.mut = "c"
}

fun memberRead(dir: File, holder: Holder): String = with(holder) { dir.listFiles()!![0].mem }

fun memberWritten(dir: File, holder: Holder) {
    with(holder) { dir.listFiles()!![0].cell = "d" }
}

fun memberCompound(dir: File, holder: Holder) {
    with(holder) { dir.listFiles()!![0].cell += "e" }
}
"#;

#[test]
fn a_java_value_written_or_read_through_other_extension_property_receivers_is_checked() {
    common::assert_class_code_matches_kotlinc(
        "ExtensionPropertyPlatformReceiverUses",
        OTHER_USES,
        "ExtensionPropertyPlatformReceiverUsesKt",
    );
}
