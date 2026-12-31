// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*
import kotlinx.serialization.descriptors.*
import kotlinx.serialization.encoding.*

// Each object is a `KSerializer<Point>` through `@Serializer(forClass = ...)` and writes every member
// itself: with no supertype written, beside an interface, beside a superclass, and naming the
// serializer supertype already.
class Point(val x: Int, val y: Int)

@OptIn(ExperimentalSerializationApi::class)
@Serializer(forClass = Point::class)
object PointSerializer {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Point", PrimitiveKind.INT)

    override fun serialize(encoder: Encoder, value: Point) {
        encoder.encodeInt(value.x)
    }

    override fun deserialize(decoder: Decoder): Point = Point(decoder.decodeInt(), 0)
}

fun describe(serializer: KSerializer<Point>): String = serializer.descriptor.serialName

interface Named

open class Root

@OptIn(ExperimentalSerializationApi::class)
@Serializer(forClass = Point::class)
object Listed : Named {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Listed", PrimitiveKind.INT)
    override fun serialize(encoder: Encoder, value: Point) {}
    override fun deserialize(decoder: Decoder): Point = Point(0, 0)
}

@OptIn(ExperimentalSerializationApi::class)
@Serializer(forClass = Point::class)
object Based : Root() {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Based", PrimitiveKind.INT)
    override fun serialize(encoder: Encoder, value: Point) {}
    override fun deserialize(decoder: Decoder): Point = Point(0, 0)
}

@OptIn(ExperimentalSerializationApi::class)
@Serializer(forClass = Point::class)
object Written : KSerializer<Point> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor("Written", PrimitiveKind.INT)
    override fun serialize(encoder: Encoder, value: Point) {}
    override fun deserialize(decoder: Decoder): Point = Point(0, 0)
}

fun box(): String {
    val serializers = listOf<KSerializer<Point>>(PointSerializer, Listed, Based, Written)
    val names = serializers.joinToString { describe(it) }
    return if (names == "Point, Listed, Based, Written") "OK" else names
}
