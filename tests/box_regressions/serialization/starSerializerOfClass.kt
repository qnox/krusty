// WITH_STDLIB
// WITH_SERIALIZATION
import kotlin.reflect.typeOf
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.serializer

@Serializable
class Box(val value: Int)

// A `@Serializable` class's serializer read as `KSerializer<*>` through its companion and through
// the reflective lookup by type.
fun box(): String {
    val direct: KSerializer<*> = Box.serializer()
    val reflective: KSerializer<*> = serializer(typeOf<Box>())
    if (direct.descriptor.serialName != "Box") return "FAIL direct: ${direct.descriptor.serialName}"
    if (reflective.descriptor.serialName != "Box") return "FAIL reflective: ${reflective.descriptor.serialName}"
    return "OK"
}
