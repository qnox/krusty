// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.descriptors.*
import kotlinx.serialization.encoding.*

class Token

object TokenSerializer : KSerializer<Token> {
    override val descriptor = PrimitiveSerialDescriptor("Token", PrimitiveKind.STRING)
    override fun serialize(encoder: Encoder, value: Token) {}
    override fun deserialize(decoder: Decoder) = Token()
}

typealias Label = String

// The result of a function type, suspend or not, keeps its own spelling.
@Serializable
class Spelt(
    @Contextual val suspending: (suspend () -> @Serializable(with = TokenSerializer::class) Token)? = null,
    @Contextual val plain: (() -> @Serializable(with = TokenSerializer::class) Token)? = null,
    @Contextual val labelled: (suspend (Label) -> List<Label>)? = null,
)

// A type-use `@Contextual` counts wherever the type stands.
@Serializable
class Used(
    val listed: List<@Contextual () -> Int>,
    val tokens: List<@Contextual Token>,
    val keyed: Map<String, @Contextual Token?>,
    val token: @Contextual Token,
    val function: @Contextual (() -> Int)? = null,
)

// An uncached element is nullable where its property is.
@Serializable
class Uncached<T>(
    @Contextual val items: List<T>? = null,
    @Contextual val call: (suspend (T) -> String)? = null,
)

@Serializable
class Contextually(
    @Contextual val plain: () -> Int,
    @Contextual val nullable: ((Int) -> String)? = null,
    @Contextual val suspending: (suspend Int.(String) -> Unit)? = null,
    @Contextual val mixed: ((List<Int>) -> Long?)? = null,
)

@Serializable
class Polymorph(
    @Polymorphic val plain: () -> Int,
    @Polymorphic val nullable: ((Int) -> String)? = null,
)

@Serializable
class Generic<T>(@Contextual val sink: (T) -> Unit)

@Serializable
class UnitProperties(val one: Unit, val many: List<Unit>, val maybe: Unit? = null)

fun box(): String {
    val contextual = Contextually.serializer().descriptor
    for (i in 0 until contextual.elementsCount) {
        val kind = contextual.getElementDescriptor(i).kind.toString()
        if (kind != "CONTEXTUAL") return "contextual $i $kind"
    }
    val polymorph = Polymorph.serializer().descriptor
    for (i in 0 until polymorph.elementsCount) {
        val kind = polymorph.getElementDescriptor(i).kind.toString()
        if (kind != "OPEN") return "polymorphic $i $kind"
    }
    val generic = Generic.serializer(String.serializer()).descriptor
    val sink = generic.getElementDescriptor(0).kind.toString()
    if (sink != "CONTEXTUAL") return "generic $sink"
    val spelt = Spelt.serializer().descriptor
    for (i in 0 until spelt.elementsCount) {
        val kind = spelt.getElementDescriptor(i).kind.toString()
        if (kind != "CONTEXTUAL") return "spelt $i $kind"
    }
    val used = Used.serializer().descriptor
    for (i in 0 until used.elementsCount) {
        val element = used.getElementDescriptor(i)
        val kind = when (i) {
            0, 1 -> element.getElementDescriptor(0).kind.toString()
            2 -> element.getElementDescriptor(1).kind.toString()
            else -> element.kind.toString()
        }
        if (kind != "CONTEXTUAL") return "used $i $kind"
    }
    val uncached = Uncached.serializer(String.serializer()).descriptor
    for (i in 0 until uncached.elementsCount) {
        if (!uncached.getElementDescriptor(i).isNullable) return "uncached $i not nullable"
    }
    val units = UnitProperties.serializer().descriptor
    val unit = units.getElementDescriptor(0).serialName
    if (unit != "kotlin.Unit") return "unit $unit"
    return "OK"
}
