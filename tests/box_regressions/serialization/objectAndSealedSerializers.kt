// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*

@Serializable
object Single

@Serializable
sealed class Shape {
    @Serializable
    class Dot(val x: Int) : Shape()
}

fun box(): String {
    val names = listOf(
        Single.serializer().descriptor.serialName,
        Shape.serializer().descriptor.serialName,
    )
    if (names != listOf("Single", "Shape")) return "FAIL names: $names"
    return "OK"
}
