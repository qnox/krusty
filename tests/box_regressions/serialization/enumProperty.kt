// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

// An enum property reaches the runtime's enum serializer factories, one for a plain enum and
// one when an entry carries a `@SerialName`. Each is a generic function of the enum class.
enum class Plain { LOW, HIGH }

enum class Named { LOW, @SerialName("hi") HIGH }

@Serializable
data class Holder(val plain: Plain = Plain.LOW, val named: Named = Named.LOW)

fun box(): String {
    val holder = Holder(Plain.HIGH, Named.HIGH)
    val text = Json.encodeToString(Holder.serializer(), holder)
    if (text != "{\"plain\":\"HIGH\",\"named\":\"hi\"}") return "encoded $text"
    val back = Json.decodeFromString(Holder.serializer(), text)
    if (back != holder) return "decoded $back"
    return "OK"
}
