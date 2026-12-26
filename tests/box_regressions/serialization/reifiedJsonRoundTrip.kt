// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.Serializable
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

// The reified round trip of a `@Serializable` class selects the serializer from the type argument
// and calls the format's two-argument member, on a format the program builds.
@Serializable
data class Point(val x: Int, val y: Int)

fun box(): String {
    val json = Json { encodeDefaults = true }
    val text = json.encodeToString(Point(1, 2))
    if (text != "{\"x\":1,\"y\":2}") return "encoded $text"
    val back = json.decodeFromString<Point>(text)
    if (back != Point(1, 2)) return "decoded $back"
    return "OK"
}
