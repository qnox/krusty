// A class overriding a dependency's value-class-typed property: the override's JVM getter carries
// the value class's mangled name once, and no second bridge repeats it.
// MODULE: lib
import kotlin.jvm.JvmInline

@JvmInline
value class OpId(val value: String)

interface Operation {
    val id: OpId
    val label: String get() = "plain"
}

// MODULE: main(lib)
import kotlin.jvm.JvmInline

private data class Custom(override val id: OpId) : Operation {
    override val label: String = "custom"
}

fun box(): String {
    val op: Operation = Custom(OpId("a"))
    return if (op.id.value == "a" && op.label == "custom") "OK" else "Fail: ${op.id.value} ${op.label}"
}
