// WITH_STDLIB
// WITH_SERIALIZATION
// FILE: Declarations.kt
import kotlinx.serialization.Serializable

@Serializable
class Point(val x: Int, val y: Int)

@Serializable
class Holder<T>(val value: T)

// FILE: Main.kt
import kotlinx.serialization.builtins.serializer

fun box(): String {
    if (Point.serializer().descriptor.elementsCount != 2) return "plain"
    val holder = Holder.serializer(Int.serializer())
    if (holder.descriptor.elementsCount != 1) return "generic"
    return "OK"
}
