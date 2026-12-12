// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*

@Serializable
class Box(val a: Int, val b: String)

fun box(): String {
    val d = Box.serializer().descriptor
    if (d.serialName != "Box") return "name ${d.serialName}"
    if (d.elementsCount != 2) return "count ${d.elementsCount}"
    return "OK"
}
