// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// The runtime's Json parser lowers from its KLIB on every lane: a nested document of objects,
// arrays, null and strings.
fun box(): String {
    val element = Json.parseToJsonElement("""{"a":[1,null,"x"],"b":{"c":"d"}}""")
    if (element !is JsonObject) return "FAIL root: $element"
    val a = element["a"] as? JsonArray ?: return "FAIL a: ${element["a"]}"
    if (a.size != 3) return "FAIL size: ${a.size}"
    if (a[1] !== JsonNull) return "FAIL null: ${a[1]}"
    if ((a[2] as? JsonPrimitive)?.content != "x") return "FAIL x: ${a[2]}"
    val c = (element["b"] as? JsonObject)?.get("c") as? JsonPrimitive ?: return "FAIL c"
    if (c.content != "d") return "FAIL d: ${c.content}"
    return "OK"
}
