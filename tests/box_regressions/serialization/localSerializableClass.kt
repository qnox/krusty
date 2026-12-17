// WITH_STDLIB
// WITH_SERIALIZATION
package demo.localser

import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationStrategy
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.encoding.CompositeEncoder
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.modules.SerializersModule

@OptIn(ExperimentalSerializationApi::class)
private class ListEncoder : Encoder, CompositeEncoder {
    override val serializersModule: SerializersModule
        get() = error("unused")
    val values = mutableListOf<Any>()

    override fun beginStructure(descriptor: SerialDescriptor): CompositeEncoder = this
    override fun beginCollection(descriptor: SerialDescriptor, collectionSize: Int): CompositeEncoder = this
    override fun endStructure(descriptor: SerialDescriptor) {}
    override fun shouldEncodeElementDefault(descriptor: SerialDescriptor, index: Int): Boolean = true
    override fun encodeNotNullMark() {}
    override fun encodeNull(): Unit = error("unused")
    override fun encodeBoolean(value: Boolean): Unit = error("unused")
    override fun encodeByte(value: Byte): Unit = error("unused")
    override fun encodeShort(value: Short): Unit = error("unused")
    override fun encodeChar(value: Char): Unit = error("unused")
    override fun encodeInt(value: Int) {
        values.add(value)
    }
    override fun encodeLong(value: Long): Unit = error("unused")
    override fun encodeFloat(value: Float): Unit = error("unused")
    override fun encodeDouble(value: Double): Unit = error("unused")
    override fun encodeString(value: String) {
        values.add(value)
    }
    override fun encodeEnum(enumDescriptor: SerialDescriptor, index: Int): Unit = error("unused")
    override fun encodeInline(descriptor: SerialDescriptor): Encoder = this
    override fun <T> encodeSerializableValue(serializer: SerializationStrategy<T>, value: T): Unit = error("unused")
    override fun <T : Any> encodeNullableSerializableValue(serializer: SerializationStrategy<T>, value: T?): Unit = error("unused")
    override fun encodeBooleanElement(descriptor: SerialDescriptor, index: Int, value: Boolean): Unit = error("unused")
    override fun encodeByteElement(descriptor: SerialDescriptor, index: Int, value: Byte): Unit = error("unused")
    override fun encodeShortElement(descriptor: SerialDescriptor, index: Int, value: Short): Unit = error("unused")
    override fun encodeCharElement(descriptor: SerialDescriptor, index: Int, value: Char): Unit = error("unused")
    override fun encodeIntElement(descriptor: SerialDescriptor, index: Int, value: Int) {
        values.add(value)
    }
    override fun encodeLongElement(descriptor: SerialDescriptor, index: Int, value: Long): Unit = error("unused")
    override fun encodeFloatElement(descriptor: SerialDescriptor, index: Int, value: Float): Unit = error("unused")
    override fun encodeDoubleElement(descriptor: SerialDescriptor, index: Int, value: Double): Unit = error("unused")
    override fun encodeStringElement(descriptor: SerialDescriptor, index: Int, value: String) {
        values.add(value)
    }
    override fun encodeInlineElement(descriptor: SerialDescriptor, index: Int): Encoder = this
    override fun <T> encodeSerializableElement(descriptor: SerialDescriptor, index: Int, serializer: SerializationStrategy<T>, value: T): Unit = error("unused")
    override fun <T : Any> encodeNullableSerializableElement(descriptor: SerialDescriptor, index: Int, serializer: SerializationStrategy<T>, value: T?): Unit = error("unused")
}

@OptIn(ExperimentalSerializationApi::class)
private class ListDecoder(private val values: List<Any>) : Decoder, CompositeDecoder {
    override val serializersModule: SerializersModule
        get() = error("unused")
    private var index = 0

    override fun beginStructure(descriptor: SerialDescriptor): CompositeDecoder = this
    override fun endStructure(descriptor: SerialDescriptor) {}
    override fun decodeSequentially(): Boolean = false
    override fun decodeCollectionSize(descriptor: SerialDescriptor): Int = -1
    override fun decodeElementIndex(descriptor: SerialDescriptor): Int =
        if (index < values.size) index else CompositeDecoder.DECODE_DONE
    override fun decodeNotNullMark(): Boolean = true
    override fun decodeNull(): Nothing? = error("unused")
    override fun decodeBoolean(): Boolean = error("unused")
    override fun decodeByte(): Byte = error("unused")
    override fun decodeShort(): Short = error("unused")
    override fun decodeChar(): Char = error("unused")
    override fun decodeInt(): Int = values[index++] as Int
    override fun decodeLong(): Long = error("unused")
    override fun decodeFloat(): Float = error("unused")
    override fun decodeDouble(): Double = error("unused")
    override fun decodeString(): String = values[index++] as String
    override fun decodeEnum(enumDescriptor: SerialDescriptor): Int = error("unused")
    override fun decodeInline(descriptor: SerialDescriptor): Decoder = this
    override fun <T> decodeSerializableValue(deserializer: DeserializationStrategy<T>): T = error("unused")
    override fun <T : Any> decodeNullableSerializableValue(deserializer: DeserializationStrategy<T?>): T? = error("unused")
    override fun decodeBooleanElement(descriptor: SerialDescriptor, index: Int): Boolean = error("unused")
    override fun decodeByteElement(descriptor: SerialDescriptor, index: Int): Byte = error("unused")
    override fun decodeCharElement(descriptor: SerialDescriptor, index: Int): Char = error("unused")
    override fun decodeShortElement(descriptor: SerialDescriptor, index: Int): Short = error("unused")
    override fun decodeIntElement(descriptor: SerialDescriptor, index: Int): Int = values[this.index++] as Int
    override fun decodeLongElement(descriptor: SerialDescriptor, index: Int): Long = error("unused")
    override fun decodeFloatElement(descriptor: SerialDescriptor, index: Int): Float = error("unused")
    override fun decodeDoubleElement(descriptor: SerialDescriptor, index: Int): Double = error("unused")
    override fun decodeStringElement(descriptor: SerialDescriptor, index: Int): String = values[this.index++] as String
    override fun decodeInlineElement(descriptor: SerialDescriptor, index: Int): Decoder = this
    override fun <T> decodeSerializableElement(descriptor: SerialDescriptor, index: Int, deserializer: DeserializationStrategy<T>, previousValue: T?): T = error("unused")
    override fun <T : Any> decodeNullableSerializableElement(descriptor: SerialDescriptor, index: Int, deserializer: DeserializationStrategy<T?>, previousValue: T?): T? = error("unused")
}

private fun <T> roundTrip(serializer: KSerializer<T>, value: T): Pair<T, List<Any>> {
    val encoder = ListEncoder()
    serializer.serialize(encoder, value)
    val decoded = serializer.deserialize(ListDecoder(encoder.values))
    return decoded to encoder.values
}

class Holder {
    fun make(): String {
        @Serializable
        class MemberLocal(val tag: String)
        val d = MemberLocal.serializer().descriptor
        val (decoded, encoded) = roundTrip(MemberLocal.serializer(), MemberLocal("ok"))
        return "${d.serialName}:${d.elementsCount}:${decoded.tag}:$encoded"
    }
}

val fromGetter: String
    get() {
        @Serializable
        class GetterLocal(val code: Int)
        val (decoded, encoded) = roundTrip(GetterLocal.serializer(), GetterLocal(7))
        return "${GetterLocal.serializer().descriptor.serialName}:${decoded.code}:$encoded"
    }

fun inLambda(): String {
    val f = {
        @Serializable
        class LambdaLocal(val a: Int, val b: String)
        val (decoded, encoded) = roundTrip(LambdaLocal.serializer(), LambdaLocal(2, "hi"))
        "${LambdaLocal.serializer().descriptor.serialName}:${decoded.a}:${decoded.b}:$encoded"
    }
    return f()
}

fun box(): String {
    @Serializable
    class BoxLocal(val x: Int)
    if (BoxLocal.serializer().descriptor.serialName != "demo.localser.box.BoxLocal") {
        return "fail box: ${BoxLocal.serializer().descriptor.serialName}"
    }
    val (boxDecoded, boxEncoded) = roundTrip(BoxLocal.serializer(), BoxLocal(1))
    if (boxDecoded.x != 1 || boxEncoded != listOf<Any>(1)) return "fail box roundTrip: $boxEncoded"
    val member = Holder().make()
    if (member != "demo.localser.Holder.make.MemberLocal:1:ok:[ok]") {
        return "fail member: $member"
    }
    val getter = fromGetter
    if (getter != "demo.localser.<get-fromGetter>.GetterLocal:7:[7]") {
        return "fail getter: $getter"
    }
    val lambda = inLambda()
    if (lambda != "demo.localser.inLambda.<anonymous>.LambdaLocal:2:hi:[2, hi]") {
        return "fail lambda: $lambda"
    }
    return "OK"
}
