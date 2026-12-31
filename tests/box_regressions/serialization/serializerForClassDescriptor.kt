// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*
import kotlinx.serialization.descriptors.*
import kotlinx.serialization.encoding.*

// A `@Serializer(forClass = ...)` object that declares no `descriptor` gets one that describes the
// served class's own stored properties: the constructor ones and the mutable ones, without the
// private, transient, computed and inherited ones.
open class Base(var fromBase: Int) {
    var baseBody = 1
}

class Point(
    val a: Int,
    var b: String = "d",
    private val hidden: Int = 1,
    internal val inner: Int = 2,
) : Base(a) {
    var body = 3
    val readOnly = 4
    var privateSetter = 5
        private set
    val computed: Int
        get() = 6
    var computedVar: Int
        get() = body
        set(value) { body = value }
    private var secret = 7
    internal var internalVar = 8

    @Transient
    var skipped = 9

    @SerialName("renamed")
    var named = 10
    lateinit var late: String
}

@Serializer(forClass = Point::class)
object PointSerializer {
    override fun serialize(encoder: Encoder, value: Point) {
        encoder.encodeInt(value.a)
    }

    override fun deserialize(decoder: Decoder): Point = Point(decoder.decodeInt())
}

fun box(): String {
    val descriptor = PointSerializer.descriptor
    val elements = (0 until descriptor.elementsCount).joinToString {
        descriptor.getElementName(it) + if (descriptor.isElementOptional(it)) "?" else ""
    }
    val expected = "a, b?, inner?, body?, privateSetter?, internalVar?, renamed?, late"
    if (elements != expected) return elements
    if (descriptor.serialName != "Point") return descriptor.serialName
    return "OK"
}
