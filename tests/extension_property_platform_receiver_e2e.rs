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
