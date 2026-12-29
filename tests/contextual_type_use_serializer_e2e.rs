//! `@Contextual` written on a property's TYPE (`val at: @Contextual T`) marks that type contextual,
//! exactly as `@Contextual val at: T` marks the property: its serializer is the run-time
//! `ContextualSerializer`, resolved from the `SerializersModule`. krusty only read the annotation
//! from the property, so a type-use `@Contextual` of a type with no serializer of its own left the
//! plugin's placeholders and the whole file was rejected as "not yet supported by the IR backend".
//!
//! The whole-program form of these cases is the shared regression
//! `tests/box_regressions/serialization/typeUseContextual.kt`, which runs on every lane. The tests
//! here keep the `Json` wire-format checks, which need the JSON runtime and the JVM differential.

use super::serialization_test_support::both_compilers_box;

const STAMP_SERIALIZER: &str = "import kotlinx.serialization.*\n\
import kotlinx.serialization.descriptors.*\n\
import kotlinx.serialization.encoding.*\n\
import kotlinx.serialization.modules.*\n\
\n\
class Stamp(val millis: Long) {\n\
\x20   override fun equals(other: Any?) = other is Stamp && other.millis == millis\n\
\x20   override fun hashCode() = millis.hashCode()\n\
}\n\
\n\
object StampSerializer : KSerializer<Stamp> {\n\
\x20   override val descriptor = PrimitiveSerialDescriptor(\"Stamp\", PrimitiveKind.LONG)\n\
\x20   override fun serialize(encoder: Encoder, value: Stamp) = encoder.encodeLong(value.millis)\n\
\x20   override fun deserialize(decoder: Decoder) = Stamp(decoder.decodeLong())\n\
}\n\
\n";

/// A property whose type is written `@Contextual Stamp`.
#[test]
fn a_type_use_contextual_property_is_served_by_the_serializers_module() {
    let main = format!(
        "{STAMP_SERIALIZER}\
@Serializable\n\
data class Event(val name: String, val at: @Contextual Stamp)\n\
\n\
fun box(): String {{\n\
\x20   val json = kotlinx.serialization.json.Json {{ serializersModule = SerializersModule {{ contextual(StampSerializer) }} }}\n\
\x20   val value = Event(\"x\", Stamp(42))\n\
\x20   val text = json.encodeToString(Event.serializer(), value)\n\
\x20   if (text != \"{{\\\"name\\\":\\\"x\\\",\\\"at\\\":42}}\") return \"FAIL: \" + text\n\
\x20   return if (json.decodeFromString(Event.serializer(), text) == value) \"OK\" else \"FAIL: round trip\"\n\
}}\n"
    );
    assert_eq!(both_compilers_box(&main, "type_use_contextual"), "OK");
}

/// The same marker on a collection's type argument.
#[test]
fn a_type_use_contextual_type_argument_is_served_by_the_serializers_module() {
    let main = format!(
        "{STAMP_SERIALIZER}\
@Serializable\n\
data class Series(val stamps: List<@Contextual Stamp>)\n\
\n\
fun box(): String {{\n\
\x20   val json = kotlinx.serialization.json.Json {{ serializersModule = SerializersModule {{ contextual(StampSerializer) }} }}\n\
\x20   val value = Series(listOf(Stamp(1), Stamp(2)))\n\
\x20   val text = json.encodeToString(Series.serializer(), value)\n\
\x20   if (text != \"{{\\\"stamps\\\":[1,2]}}\") return \"FAIL: \" + text\n\
\x20   return if (json.decodeFromString(Series.serializer(), text) == value) \"OK\" else \"FAIL: round trip\"\n\
}}\n"
    );
    assert_eq!(
        both_compilers_box(&main, "type_use_contextual_argument"),
        "OK"
    );
}

/// The shared all-lane program, run against kotlinc on the JVM.
#[test]
fn the_shared_type_use_contextual_program_runs_on_the_jvm() {
    const SHARED: &str = include_str!("box_regressions/serialization/typeUseContextual.kt");
    assert_eq!(
        both_compilers_box(SHARED, "type_use_contextual_shared"),
        "OK"
    );
}
