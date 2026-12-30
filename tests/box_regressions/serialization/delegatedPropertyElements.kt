// WITH_STDLIB
// WITH_SERIALIZATION
package demo.delegated

import kotlin.properties.ReadOnlyProperty
import kotlinx.serialization.Serializable

object Named {
    operator fun getValue(owner: Any?, property: kotlin.reflect.KProperty<*>): String = "object"
}

val stored: ReadOnlyProperty<Any?, String> = ReadOnlyProperty { _, _ -> "stored" }

@Serializable
class Delegated(val id: Int = 2) {
    val named: String by Named
    val kept: String by stored
    val lazily: String by lazy { "lazy" }
    val own: Int by ::id
    val last: Int = 7
}

fun box(): String {
    val descriptor = Delegated.serializer().descriptor
    val elements = (0 until descriptor.elementsCount).joinToString { descriptor.getElementName(it) }
    if (elements != "id, last") return elements
    val value = Delegated()
    val read = "${value.named} ${value.kept} ${value.lazily} ${value.own}"
    return if (read == "object stored lazy 2") "OK" else read
}
