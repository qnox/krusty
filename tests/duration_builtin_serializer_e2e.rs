//! `kotlin.time.Duration` has a built-in element serializer, `DurationSerializer`, which the
//! runtime ships beside `InstantSerializer` and `UuidSerializer`. krusty's builtin table did not
//! list it, so a `Duration`-typed property left the plugin's `serialize-body` placeholder and the
//! whole file was rejected as "not yet supported by the IR backend".
//!
//! PLATFORM-SPECIFIC (for now): kotlinx.serialization ships Native and Wasm runtimes, but no box
//! lane provisions or links one, and the Native backend rejects a call into a non-stdlib KLIB
//! (`Json.encodeToString` is "not supported by the native backend yet"). Until those lanes can
//! compile against the runtime KLIB, these programs run through the JVM differential here instead
//! of from `tests/box_regressions/`; they move there once every lane can run them.

use super::serialization_test_support::both_compilers_box;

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
