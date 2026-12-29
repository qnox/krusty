// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*

@Serializable
class Box(
    val plain: (Int) -> String,
    val listed: List<() -> Unit>,
    val suspending: (suspend Int.(String) -> Unit)? = null,
    val extensions: List<Int.() -> Unit> = emptyList(),
)

fun box(): String {
    val d = Box.serializer().descriptor
    val elements = listOf(
        d.getElementDescriptor(0),
        d.getElementDescriptor(1).getElementDescriptor(0),
        d.getElementDescriptor(2),
        d.getElementDescriptor(3).getElementDescriptor(0),
    )
    for (element in elements) {
        if (element.kind.toString() != "OPEN") return "kind ${element.serialName} ${element.kind}"
    }
    if (!d.getElementDescriptor(2).isNullable) return "not nullable"
    return "OK"
}
