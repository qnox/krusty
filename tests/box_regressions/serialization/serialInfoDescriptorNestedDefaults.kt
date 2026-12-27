// WITH_STDLIB
// WITH_SERIALIZATION
package demo.nestedinfo

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo
import kotlinx.serialization.Serializable

annotation class Leaf(val x: Int = 1)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Info(val leaf: Leaf = Leaf(), val more: Array<Leaf> = [])

@Serializable
class Holder(
    @Info val first: Int,
    @Info(
        Leaf(2),
        [Leaf(3),
            Leaf()],
    )
    val second: Int,
)

@OptIn(ExperimentalSerializationApi::class)
fun box(): String {
    val descriptor = Holder.serializer().descriptor
    val result = (0..1).joinToString(";") { index ->
        val info = descriptor.getElementAnnotations(index).single() as Info
        "${info.leaf.x}${info.more.joinToString("") { it.x.toString() }}"
    }
    return if (result == "1;231") "OK" else result
}

