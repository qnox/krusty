// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Required
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.json.Json

// A `@Required` property is a required element even though it declares a default: the descriptor
// reports it so, it is written when it equals the default, and input without it is rejected.
@Serializable
class Request(
    val id: Int,
    @Required val version: Int = 2,
    @Required val tag: String = id.toString(),
    val note: String = "n",
) {
    @Required
    var flag: Boolean = true
}

@OptIn(ExperimentalSerializationApi::class)
private fun elements(descriptor: SerialDescriptor) = (0 until descriptor.elementsCount).joinToString {
    descriptor.getElementName(it) + if (descriptor.isElementOptional(it)) "?" else ""
}

private fun rejected(input: String): Boolean =
    try {
        Json.decodeFromString(Request.serializer(), input)
        false
    } catch (e: IllegalArgumentException) {
        true
    }

fun box(): String {
    val described = elements(Request.serializer().descriptor)
    if (described != "id, version, tag, note?, flag") return described
    val written = Json.encodeToString(Request.serializer(), Request(1))
    if (written != """{"id":1,"version":2,"tag":"1","flag":true}""") return written
    if (!rejected("""{"id":1,"tag":"t","flag":true}""")) return "version"
    if (!rejected("""{"id":1,"version":3,"flag":true}""")) return "tag"
    if (!rejected("""{"id":1,"version":3,"tag":"t"}""")) return "flag"
    val read = Json.decodeFromString(Request.serializer(), """{"id":1,"version":3,"tag":"t","flag":false}""")
    if (read.version != 3 || read.tag != "t" || read.note != "n" || read.flag) return "read"
    return "OK"
}
