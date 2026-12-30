// WITH_STDLIB
// WITH_SERIALIZATION
import kotlin.reflect.typeOf
import kotlinx.serialization.Serializable
import kotlinx.serialization.serializer

@Serializable
class Box(val value: Int)

@Serializable
enum class Color { Red, Green }

@Serializable
object Single

@Serializable
sealed class Shape {
    @Serializable
    class Circle(val radius: Int) : Shape()
}

@Serializable
class Holder<T>(val item: T)

// The serializer of a class is looked up from its type at run time, not named in the source: the
// lookup finds the serializer the compiler associated with the class on every target.
fun box(): String {
    val names = listOf(
        serializer(typeOf<Box>()).descriptor.serialName,
        serializer(typeOf<Color>()).descriptor.serialName,
        serializer(typeOf<Single>()).descriptor.serialName,
        serializer(typeOf<Shape>()).descriptor.serialName,
        serializer(typeOf<Holder<Box>>()).descriptor.serialName,
    )
    val expected = listOf("Box", "Color", "Single", "Shape", "Holder")
    if (names != expected) return "FAIL $names"
    return "OK"
}
