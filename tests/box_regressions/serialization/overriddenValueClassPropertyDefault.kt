// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

OPTIONAL_JVM_INLINE_ANNOTATION
@Serializable
value class OpId(val value: String) {
    companion object {
        operator fun invoke(): OpId = OpId("generated")
    }
}

// An overriding property is read through its getter, which a value class's mangled accessor
// declares as the carrier, and its default is compared with the value class's own equality.
@Serializable
sealed class Op {
    abstract val id: OpId
}

@Serializable
class Step(
    override val id: OpId = OpId(),
    val name: String,
) : Op()

fun box(): String {
    val json = Json { encodeDefaults = false }
    val explicit = json.encodeToString(Op.serializer(), Step(OpId("fixed"), "a"))
    if (explicit != "{\"type\":\"Step\",\"id\":\"fixed\",\"name\":\"a\"}") return "Fail explicit: $explicit"
    val defaulted = json.encodeToString(Op.serializer(), Step(name = "b"))
    if (defaulted != "{\"type\":\"Step\",\"name\":\"b\"}") return "Fail default: $defaulted"
    return "OK"
}
