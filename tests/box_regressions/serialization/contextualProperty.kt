// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*

class Stamp(val value: Long)

class Tagged<T>(val value: T)

@Serializable
class Letter(
    @Contextual val sent: Stamp,
    @Contextual val received: Stamp? = null,
    @Contextual val tagged: Tagged<Int>? = null,
)

fun box(): String {
    val d = Letter.serializer().descriptor
    val elements = listOf(
        d.getElementDescriptor(0),
        d.getElementDescriptor(1),
        d.getElementDescriptor(2),
    )
    for (element in elements) {
        if (element.kind.toString() != "CONTEXTUAL") return "kind ${element.serialName} ${element.kind}"
    }
    if (!d.getElementDescriptor(1).isNullable) return "not nullable"
    return "OK"
}
