// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.Serializable
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

@Serializable
data class Point(val x: Int, val y: Int)

// A reified `encodeToString` and `decodeFromString` select the serializer from the type argument and
// call the format's `StringFormat` member through its runtime declaration.
fun box(): String {
    val text = Json.encodeToString(Point(1, 2))
    if (text != "{\"x\":1,\"y\":2}") return "FAIL encode $text"
    val point = Json.decodeFromString<Point>(text)
    if (point != Point(1, 2)) return "FAIL decode $point"
    return "OK"
}
