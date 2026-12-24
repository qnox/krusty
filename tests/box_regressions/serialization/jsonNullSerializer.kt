// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.json.JsonNull

// The runtime's `JsonNull.serializer()` lowers from its KLIB, where the serialization plugin types
// the call it synthesizes by the star-projected `KSerializer`.
fun box(): String {
    val name = JsonNull.serializer().descriptor.serialName
    if (name != "kotlinx.serialization.json.JsonNull") return "FAIL $name"
    return "OK"
}
