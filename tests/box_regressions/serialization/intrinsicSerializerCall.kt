// WITH_STDLIB
// WITH_SERIALIZATION
// MODULE: lib
// FILE: Dep.kt
package dep

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder

@Serializable(with = ReadingSerializer::class)
sealed class Reading {
    data class Number(val value: Int) : Reading()
    data class Text(val value: String) : Reading()
}

object ReadingSerializer : KSerializer<Reading> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("dep.Reading")

    override fun serialize(encoder: Encoder, value: Reading) = encoder.encodeString(
        when (value) {
            is Reading.Number -> value.value.toString()
            is Reading.Text -> value.value
        }
    )

    override fun deserialize(decoder: Decoder): Reading = Reading.Text(decoder.decodeString())
}

@Serializable
data class Entry(val id: Int)

@Serializable
class GenericBox<T>(val value: T)

@Serializable(with = DepObjectSerializer::class)
object DepObject

object DepObjectSerializer : KSerializer<DepObject> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("dep.DepObject")

    override fun serialize(encoder: Encoder, value: DepObject) = encoder.encodeString("dep")

    override fun deserialize(decoder: Decoder): DepObject =
        if (decoder.decodeString().isEmpty()) DepObject else DepObject
}

// MODULE: main(lib)
// FILE: Declarations.kt
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.serializer

@Serializable(with = SiblingObjectSerializer::class)
object SiblingObject

object SiblingObjectSerializer : KSerializer<SiblingObject> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("SiblingObject")

    override fun serialize(encoder: Encoder, value: SiblingObject) = encoder.encodeString("sibling")

    override fun deserialize(decoder: Decoder): SiblingObject =
        if (decoder.decodeString().isEmpty()) SiblingObject else SiblingObject
}

fun siblingIntrinsicNames(): String = serializer<SiblingObject>().descriptor.serialName

// FILE: Main.kt
import dep.DepObject
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.serializer

interface SettingValueSerializer<T : Any> {
    val serializer: KSerializer<T>
}

object DepObjectSetting : SettingValueSerializer<DepObject> {
    override val serializer: KSerializer<DepObject> = serializer()
}

@Serializable(with = MainObjectSerializer::class)
object MainObject

object MainObjectSerializer : KSerializer<MainObject> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("MainObject")

    override fun serialize(encoder: Encoder, value: MainObject) = encoder.encodeString("main")

    override fun deserialize(decoder: Decoder): MainObject =
        if (decoder.decodeString().isEmpty()) MainObject else MainObject
}

fun box(): String {
    val actual = listOf(
        DepObjectSetting.serializer.descriptor.serialName,
        serializer<DepObject>().descriptor.serialName,
        serializer<Int>().descriptor.serialName,
        serializer<String>().descriptor.serialName,
        siblingIntrinsicNames(),
        serializer<SiblingObject>().descriptor.serialName,
        serializer<MainObject>().descriptor.serialName,
    ).joinToString("|")
    val expected =
        "dep.DepObject|dep.DepObject|kotlin.Int|kotlin.String|SiblingObject|SiblingObject|MainObject"
    if (actual != expected) return "actual: $actual"
    return "OK"
}
