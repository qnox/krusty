//! A serial descriptor records the serial-info annotations a separately compiled library declares,
//! taking an omitted element's value from the library's recorded default.

use super::serialization_test_support::both_compilers_box_against_dependency;

const DEPENDENCY: &str = r#"package dep

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo

enum class Mode { PLAIN, FANCY }

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Note(
    val text: String = "d",
    val mode: Mode = Mode.PLAIN,
    val tags: Array<String> = ["x"],
)

annotation class Leaf(val x: Int = 7)
"#;

const CONSUMER: &str = r#"
import dep.Leaf
import dep.Mode
import dep.Note
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo
import kotlinx.serialization.Serializable

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Info(val leaf: Leaf)

@Serializable
@Note
class Holder(
    @Note("a", Mode.FANCY, ["b"]) val first: Int,
    @Note(mode = Mode.FANCY) val second: Int,
    @Info(Leaf(1)) val third: Int,
    @Info(Leaf()) val fourth: Int,
)

@OptIn(ExperimentalSerializationApi::class)
fun box(): String {
    val descriptor = Holder.serializer().descriptor
    val leaves = listOf(2, 3).joinToString(" ") { index ->
        (descriptor.getElementAnnotations(index).single() as Info).leaf.x.toString()
    }
    return leaves + ";" + listOf(
        descriptor.annotations,
        descriptor.getElementAnnotations(0),
        descriptor.getElementAnnotations(1),
    ).joinToString(";") { annotations ->
        val note = annotations.single() as Note
        "${note.text} ${note.mode} ${note.tags.joinToString()}"
    }
}
"#;

#[test]
fn a_library_serial_info_annotation_reaches_the_descriptor() {
    let outcome =
        both_compilers_box_against_dependency(DEPENDENCY, CONSUMER, "library_serial_info");
    assert_eq!(outcome, "1 7;d PLAIN x;a FANCY b;d FANCY x");
}
