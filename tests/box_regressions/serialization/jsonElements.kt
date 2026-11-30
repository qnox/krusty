// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.json.*

fun box(): String {
    val element = buildJsonObject {
        put("x", 1)
        put("name", "a")
    }
    val text = element.toString()
    if (text != "{\"x\":1,\"name\":\"a\"}") return "FAIL encode: $text"
    val parsed = Json.parseToJsonElement(text).jsonObject
    if (parsed["x"]?.jsonPrimitive?.int != 1) return "FAIL parse x: $parsed"
    if (parsed["name"]?.jsonPrimitive?.content != "a") return "FAIL parse name: $parsed"
    return "OK"
}
