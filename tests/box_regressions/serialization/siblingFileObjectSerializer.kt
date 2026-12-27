// WITH_STDLIB
// WITH_SERIALIZATION
// MODULE: main
// FILE: Declarations.kt
import kotlinx.serialization.Serializable

@Serializable(with = MarkSerializer::class)
sealed interface Mark {
    data class Text(val text: String) : Mark
}

// FILE: MarkSerializer.kt
import kotlinx.serialization.KSerializer
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

object MarkSerializer : KSerializer<Mark> {
    override val descriptor: SerialDescriptor =
        PrimitiveSerialDescriptor("Mark", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: Mark) =
        encoder.encodeString((value as Mark.Text).text)
    override fun deserialize(decoder: Decoder): Mark = Mark.Text(decoder.decodeString())
}

// FILE: Main.kt
fun box(): String =
    if (Mark.serializer() === MarkSerializer) "OK" else "not the singleton"
