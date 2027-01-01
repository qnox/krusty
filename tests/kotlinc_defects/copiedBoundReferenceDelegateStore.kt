// WITH_SERIALIZATION
// WITH_STDLIB
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

class Source { val text: String = "OK" }
fun make() = Source()

@Serializable
class Holder(val id: Int = 1) {
    val text: String by make()::text
}

fun box(): String =
    try {
        Json.decodeFromString(Holder.serializer(), "{}").text
    } catch (e: NullPointerException) {
        "NPE"
    }
