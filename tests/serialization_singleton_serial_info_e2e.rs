//! The descriptor of an object, a sealed class and an enum records the serial-info annotations on
//! the declaration (and on an enum's entries). kotlinc passes them to the serializer it builds for
//! each, so the class holding that construction is compared whole, line numbers included.
//!
//! PLATFORM-SPECIFIC: the assertions are on JVM class files.

use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::{plugin_and_runtime, structure};

const SOURCE: &str = r#"
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class SingleInfo(val name: String)

@Serializable
@SingleInfo("object")
object Single

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class ShapeInfo(val name: String)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class DotInfo(val name: String)

@Serializable
@ShapeInfo("sealed")
sealed class Shape {
    @Serializable
    class Square(val side: Int) : Shape()

    @Serializable
    @DotInfo("dot")
    object Dot : Shape()
}

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class ColorInfo(val name: String)

@Serializable
@ColorInfo("color")
enum class Color {
    @ColorInfo("red") RED,
    BLUE,
}

@Serializable
enum class Renamed {
    @SerialName("first") ONE,
    TWO,
}
"#;

/// A plain enum's entry annotation, and annotations two declarations share: the implementation
/// class belongs to the first declaration in source order that constructs it.
const SHARED: &str = r#"
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo
import kotlinx.serialization.Serializable

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class Tag(val name: String, val n: Int = 7)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class Mark(val name: String)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Note(val name: String)

enum class Plain { @Tag("a") A, B }

@Serializable
class H(val p: Plain)

@Serializable
@Mark("x")
class C(val x: Int)

@Serializable
@Mark("b")
object Two

@Serializable
@Note("e")
enum class E { A }

@Serializable
@Note("o")
object O
"#;

#[test]
fn singleton_serializers_record_serial_info_as_kotlinc_does() {
    let Some((plugin, classpath)) = plugin_and_runtime() else {
        eprintln!("skipping: serialization plugin or runtime jar not available locally");
        return;
    };
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    for class in ["Single", "Shape", "Shape$Dot", "Color", "Renamed"] {
        let Some(built) = compare_with_kotlinc_plugin(
            "SingletonSerialInfo",
            SOURCE,
            class,
            &classpath,
            "25",
            &extra,
        ) else {
            eprintln!("skipping: reference kotlinc or javap unavailable");
            return;
        };
        assert_eq!(
            structure(&built.krusty),
            structure(&built.reference),
            "{class}"
        );
    }
}

#[test]
fn plain_enum_entries_and_shared_annotations_match_kotlinc() {
    let Some((plugin, classpath)) = plugin_and_runtime() else {
        eprintln!("skipping: serialization plugin or runtime jar not available locally");
        return;
    };
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    for class in [
        "H",
        "H$$serializer",
        "C$$serializer",
        "C$$serializer$annotationImpl$Mark$0",
        "Two",
        "E",
        "E$annotationImpl$Note$0",
        "O",
    ] {
        let Some(built) = compare_with_kotlinc_plugin(
            "SharedSerialInfo",
            SHARED,
            class,
            &classpath,
            "25",
            &extra,
        ) else {
            eprintln!("skipping: reference kotlinc or javap unavailable");
            return;
        };
        assert_eq!(
            structure(&built.krusty),
            structure(&built.reference),
            "{class}"
        );
    }
}
