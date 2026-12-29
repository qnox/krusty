// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

// A `@Serializable` companion object declares the only `serializer()` on itself: the serializable
// class around it, which may name only the same custom serializer, adds none.
object Other : KSerializer<Any> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Any", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: Any) {}
    override fun deserialize(decoder: Decoder): Any = ""
}

sealed class Plain {
    @Serializable(Other::class)
    companion object : Plain()
}

@Serializable(Other::class)
sealed class Annotated {
    @Serializable(Other::class)
    companion object : Annotated()
}

fun box(): String {
    val plain = Plain.serializer().descriptor.serialName
    val annotated = Annotated.serializer().descriptor.serialName
    return if (plain == "Any" && annotated == "Any") "OK" else plain + annotated
}
