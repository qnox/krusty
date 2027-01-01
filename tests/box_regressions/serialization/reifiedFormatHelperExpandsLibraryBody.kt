// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.Serializable
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

@Serializable
class Point(val x: Int, val y: String?)

class Codec(private val json: Json) {
    fun write(point: Point): String = json.encodeToString(point)
    fun writeAll(points: List<Point>): String = json.encodeToString(points)
    fun read(text: String): Point = json.decodeFromString(text)
}

fun box(): String {
    val codec = Codec(Json)
    val text = codec.write(Point(1, "a"))
    if (text != "{\"x\":1,\"y\":\"a\"}") return "write: $text"
    val back = codec.read(text)
    if (back.x != 1 || back.y != "a") return "read: ${back.x} ${back.y}"
    val all = codec.writeAll(listOf(Point(2, null)))
    if (all != "[{\"x\":2,\"y\":null}]") return "writeAll: $all"
    return "OK"
}
