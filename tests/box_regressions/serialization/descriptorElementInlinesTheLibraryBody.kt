// WITH_STDLIB
// WITH_SERIALIZATION

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.descriptors.element
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

@Serializable
data class Twig(val id: Int)

object Branch : KSerializer<String> {
    override val descriptor: SerialDescriptor =
        buildClassSerialDescriptor("Branch") {
            element<String>("type")
            element<Int>("size")
            element<Twig>("twig", isOptional = true)
        }

    override fun serialize(encoder: Encoder, value: String) {}

    override fun deserialize(decoder: Decoder): String = ""
}

fun box(): String {
    val descriptor = Branch.descriptor
    if (descriptor.elementsCount != 3) return "count ${descriptor.elementsCount}"
    if (descriptor.getElementName(1) != "size") return "name"
    if (descriptor.getElementDescriptor(0).serialName != "kotlin.String") return "string"
    if (descriptor.getElementDescriptor(2).serialName != "Twig") return "twig"
    if (!descriptor.isElementOptional(2)) return "optional"
    if (descriptor.isElementOptional(0)) return "required"
    return "OK"
}
