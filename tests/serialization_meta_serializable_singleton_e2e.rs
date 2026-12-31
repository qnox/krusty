//! A `@MetaSerializable` annotation gives an object and a sealed hierarchy their serializers, and
//! their descriptors record the annotation, as kotlinc compiles them.
//!
//! PLATFORM-SPECIFIC: the assertions are on JVM class files.

use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::{plugin_and_runtime, structure};

const SOURCE: &str = r#"
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.MetaSerializable

@OptIn(ExperimentalSerializationApi::class)
@MetaSerializable
@Target(AnnotationTarget.CLASS)
annotation class SingleResource(val path: String)

@SingleResource("/object")
object Single

@OptIn(ExperimentalSerializationApi::class)
@MetaSerializable
@Target(AnnotationTarget.CLASS)
annotation class ShapeResource(val path: String)

@OptIn(ExperimentalSerializationApi::class)
@MetaSerializable
@Target(AnnotationTarget.CLASS)
annotation class SquareResource(val path: String)

@ShapeResource("/shape")
sealed class Shape

@SquareResource("/square")
class Square(val side: Int) : Shape()
"#;

#[test]
fn meta_serializable_object_and_sealed_classes_compile_as_kotlinc_does() {
    let Some((plugin, classpath)) = plugin_and_runtime() else {
        eprintln!("skipping: serialization plugin or runtime jar not available locally");
        return;
    };
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    for class in ["Single", "Shape", "Square", "Square$$serializer"] {
        let Some(built) = compare_with_kotlinc_plugin(
            "MetaSerializableSingletons",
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
