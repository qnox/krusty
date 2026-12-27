//! `kotlin.time.Duration` has a built-in element serializer, `DurationSerializer`, which the
//! runtime ships beside `InstantSerializer` and `UuidSerializer`. krusty's builtin table did not
//! list it, so a `Duration`-typed property left the plugin's `serialize-body` placeholder and the
//! whole file was rejected as "not yet supported by the IR backend".
//!
//! The whole program, with its exact ISO strings and a round trip through a hand-written encoder,
//! is `tests/box_regressions/serialization/durationProperty.kt`, which every lane runs. The tests
//! here add the JVM `Json` wire format on top of it.

use super::serialization_test_support::both_compilers_box;

/// The shared regression program, compiled by krusty and kotlinc and run on the JVM.
#[test]
fn the_shared_duration_program_runs_on_the_jvm() {
    const MAIN: &str = include_str!("box_regressions/serialization/durationProperty.kt");
    assert_eq!(both_compilers_box(MAIN, "duration_shared_program"), "OK");
}

/// A `Duration`-typed property of a `@Serializable` class.
#[test]
fn a_duration_property_serializes_through_the_builtin() {
    const MAIN: &str = "import kotlin.time.Duration\n\
import kotlin.time.Duration.Companion.seconds\n\
import kotlinx.serialization.Serializable\n\
import kotlinx.serialization.json.Json\n\
\n\
@Serializable\n\
data class Timed(val name: String, val took: Duration)\n\
\n\
fun box(): String {\n\
\x20   val value = Timed(\"x\", 90.seconds)\n\
\x20   val json = Json.encodeToString(Timed.serializer(), value)\n\
\x20   if (json != \"{\\\"name\\\":\\\"x\\\",\\\"took\\\":\\\"PT1M30S\\\"}\") return \"FAIL: \" + json\n\
\x20   val back = Json.decodeFromString(Timed.serializer(), json)\n\
\x20   return if (back == value) \"OK\" else \"FAIL: round trip \" + back\n\
}\n";
    assert_eq!(both_compilers_box(MAIN, "duration_property"), "OK");
}

/// The same type reached through a collection element and a nullable property.
#[test]
fn a_duration_element_and_a_nullable_duration_serialize_through_the_builtin() {
    const MAIN: &str = "import kotlin.time.Duration\n\
import kotlin.time.Duration.Companion.milliseconds\n\
import kotlinx.serialization.Serializable\n\
import kotlinx.serialization.json.Json\n\
\n\
@Serializable\n\
data class Laps(val laps: List<Duration>, val best: Duration? = null)\n\
\n\
fun box(): String {\n\
\x20   val value = Laps(listOf(1500.milliseconds, 20.milliseconds), 20.milliseconds)\n\
\x20   val json = Json.encodeToString(Laps.serializer(), value)\n\
\x20   if (json != \"{\\\"laps\\\":[\\\"PT1.500S\\\",\\\"PT0.020S\\\"],\\\"best\\\":\\\"PT0.020S\\\"}\") return \"FAIL: \" + json\n\
\x20   val back = Json.decodeFromString(Laps.serializer(), json)\n\
\x20   return if (back == value) \"OK\" else \"FAIL: round trip \" + back\n\
}\n";
    assert_eq!(both_compilers_box(MAIN, "duration_element"), "OK");
}
