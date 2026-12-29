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

@Serializable(with = SiblingObjectSerializer::class)
object SiblingObject

object SiblingObjectSerializer : KSerializer<SiblingObject> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("SiblingObject")

    override fun serialize(encoder: Encoder, value: SiblingObject) = encoder.encodeString("sibling")

    override fun deserialize(decoder: Decoder): SiblingObject =
        if (decoder.decodeString().isEmpty()) SiblingObject else SiblingObject
}

fun siblingIntrinsicNames(): String = listOf(
    serializer<SiblingPlain>().descriptor.serialName,
    serializer<SiblingGeneric<String>>().descriptor.serialName,
    serializer<SiblingCustom>().descriptor.serialName,
    serializer<SiblingObject>().descriptor.serialName,
).joinToString(",")

// FILE: Main.kt
import dep.DepObject
import dep.Entry
import dep.GenericBox
import dep.Reading
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.EmptySerializersModule
import kotlinx.serialization.serializer

interface SettingValueSerializer<T : Any> {
    val serializer: KSerializer<T>
}

object ReadingSettingSerializerDescriptor : SettingValueSerializer<Reading> {
    override val serializer: KSerializer<Reading> = serializer()
}

object DepObjectSetting : SettingValueSerializer<DepObject> {
    override val serializer: KSerializer<DepObject> = serializer()
}

@Serializable
class MainPlain(val y: Int)

@Serializable
class MainGeneric<T>(val inner: T)

@Serializable(with = MainObjectSerializer::class)
object MainObject

object MainObjectSerializer : KSerializer<MainObject> {
    override val descriptor: SerialDescriptor = buildClassSerialDescriptor("MainObject")

    override fun serialize(encoder: Encoder, value: MainObject) = encoder.encodeString("main")

    override fun deserialize(decoder: Decoder): MainObject =
        if (decoder.decodeString().isEmpty()) MainObject else MainObject
}

fun box(): String {
    val external = listOf(
        ReadingSettingSerializerDescriptor.serializer.descriptor.serialName,
        DepObjectSetting.serializer.descriptor.serialName,
        serializer<Reading>().descriptor.serialName,
        serializer<Reading?>().descriptor.serialName,
        serializer<Entry>().descriptor.serialName,
        serializer<GenericBox<Int>>().descriptor.serialName,
        serializer<DepObject>().descriptor.serialName,
        serializer<Int>().descriptor.serialName,
        serializer<Int?>().descriptor.serialName,
        serializer<String>().descriptor.serialName,
    ).joinToString("|")
    val expectedExternal =
        "dep.Reading|dep.DepObject|dep.Reading|dep.Reading?|dep.Entry|dep.GenericBox|dep.DepObject|kotlin.Int|kotlin.Int?|kotlin.String"
    if (external != expectedExternal) return "external: $external"

    val module = EmptySerializersModule()
    val viaModule = listOf(
        module.serializer<Reading>().descriptor.serialName,
        module.serializer<Entry?>().descriptor.serialName,
        module.serializer<MainPlain>().descriptor.serialName,
        module.serializer<Int>().descriptor.serialName,
    ).joinToString("|")
    if (viaModule != "dep.Reading|dep.Entry?|MainPlain|kotlin.Int") return "module: $viaModule"

    val sibling = siblingIntrinsicNames()
    val local = listOf(
        serializer<SiblingPlain>().descriptor.serialName,
        serializer<SiblingGeneric<Int>>().descriptor.serialName,
        serializer<SiblingCustom>().descriptor.serialName,
        serializer<SiblingObject>().descriptor.serialName,
        serializer<MainPlain>().descriptor.serialName,
        serializer<MainGeneric<String>>().descriptor.serialName,
        serializer<MainObject>().descriptor.serialName,
    ).joinToString(",")
    val actualLocal = "$sibling|$local"
    val expectedLocal =
        "SiblingPlain,SiblingGeneric,SiblingCustom,SiblingObject|SiblingPlain,SiblingGeneric,SiblingCustom,SiblingObject,MainPlain,MainGeneric,MainObject"
    if (actualLocal != expectedLocal) return "local: $actualLocal"
    return "OK"
}
