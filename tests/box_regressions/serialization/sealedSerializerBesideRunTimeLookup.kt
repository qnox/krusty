// WITH_STDLIB
// WITH_SERIALIZATION
import kotlin.reflect.typeOf
import kotlinx.serialization.Serializable
import kotlinx.serialization.serializer

@Serializable
class Box(val value: Int)

@Serializable
sealed class Shape {
    @Serializable
    class Circle(val radius: Int) : Shape()
}

// The sealed serializer walks a map inside a library body while the run-time lookup is linked too.
fun box(): String {
    if (!(Shape.serializer().descriptor.serialName == "Shape")) return "FAIL"
    if (!(serializer(typeOf<Box>()).descriptor.serialName == "Box")) return "FAIL"
    return "OK"
}
