// WITH_STDLIB
// WITH_SERIALIZATION
import kotlin.reflect.typeOf
import kotlinx.serialization.Serializable
import kotlinx.serialization.serializer

@Serializable
class Box(val value: Int)

// The runtime finds a plain class's serializer from its type.
fun box(): String {
    val name = serializer(typeOf<Box>()).descriptor.serialName
    return if (name == "Box") "OK" else "FAIL $name"
}
