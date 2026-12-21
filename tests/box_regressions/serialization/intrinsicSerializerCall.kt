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

// MODULE: main(lib)
// FILE: Declarations.kt
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.serializer

@Serializable
class SiblingPlain(val x: Int)

@Serializable
class SiblingGeneric<T>(val value: T)

@Serializable(with = SiblingCustomSerializer::class)
class SiblingCustom(val label: String)

object SiblingCustomSerializer : KSerializer<SiblingCustom> {
    override val descriptor = buildClassSerialDescriptor("SiblingCustom")
    override fun serialize(encoder: Encoder, value: SiblingCustom) = encoder.encodeString(value.label)
    override fun deserialize(decoder: Decoder) = SiblingCustom(decoder.decodeString())
}

fun siblingIntrinsicNames(): String = listOf(
    serializer<SiblingPlain>().descriptor.serialName,
    serializer<SiblingGeneric<String>>().descriptor.serialName,
    serializer<SiblingCustom>().descriptor.serialName,
).joinToString(",")

// FILE: Main.kt
import dep.Entry
import dep.GenericBox
import dep.Reading
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.serializer

interface SettingValueSerializer<T : Any> {
    val serializer: KSerializer<T>
}

object ReadingSettingSerializerDescriptor : SettingValueSerializer<Reading> {
    override val serializer: KSerializer<Reading> = serializer()
}

@Serializable
class MainPlain(val y: Int)

@Serializable
class MainGeneric<T>(val inner: T)

fun box(): String {
    val external = listOf(
        ReadingSettingSerializerDescriptor.serializer.descriptor.serialName,
        serializer<Reading>().descriptor.serialName,
        serializer<Reading?>().descriptor.serialName,
        serializer<Entry>().descriptor.serialName,
        serializer<GenericBox<Int>>().descriptor.serialName,
        serializer<Int>().descriptor.serialName,
        serializer<Int?>().descriptor.serialName,
    ).joinToString("|")
    val expectedExternal =
        "dep.Reading|dep.Reading|dep.Reading?|dep.Entry|dep.GenericBox|kotlin.Int|kotlin.Int?"
    if (external != expectedExternal) return "external: $external"

    val sibling = siblingIntrinsicNames()
    val local = listOf(
        serializer<SiblingPlain>().descriptor.serialName,
        serializer<SiblingGeneric<Int>>().descriptor.serialName,
        serializer<SiblingCustom>().descriptor.serialName,
        serializer<MainPlain>().descriptor.serialName,
        serializer<MainGeneric<String>>().descriptor.serialName,
    ).joinToString(",")
    val actualLocal = "$sibling|$local"
    val expectedLocal =
        "SiblingPlain,SiblingGeneric,SiblingCustom|SiblingPlain,SiblingGeneric,SiblingCustom,MainPlain,MainGeneric"
    if (actualLocal != expectedLocal) return "local: $actualLocal"
    return "OK"
}
