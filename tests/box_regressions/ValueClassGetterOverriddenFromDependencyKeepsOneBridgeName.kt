// A class overriding a dependency's value-class-typed property: the override's JVM getter carries
// the value class's mangled name once, and no second bridge repeats it.
// MODULE: lib
OPTIONAL_JVM_INLINE_ANNOTATION
value class OpId(val value: String)

interface Operation {
    val id: OpId
    val label: String get() = "plain"
}

open class Base {
    open val id: OpId = OpId("x")
}

// MODULE: main(lib)
interface GenId<T> {
    val id: T
}

private data class Custom(override val id: OpId) : Operation {
    override val label: String = "custom"
}

class InheritedGen : Base(), GenId<OpId>

class InheritedDirect : Base(), Operation

open class LocalBase {
    open val id: OpId = OpId("y")
}

class LocalInheritedGen : LocalBase(), GenId<OpId>

fun box(): String {
    val op: Operation = Custom(OpId("a"))
    val gen: GenId<OpId> = InheritedGen()
    val direct: Operation = InheritedDirect()
    val localGen: GenId<OpId> = LocalInheritedGen()
    val actual = "${op.id.value}:${op.label}:${gen.id.value}:${direct.id.value}:${localGen.id.value}"
    return if (actual == "a:custom:x:x:y") "OK" else "Fail: $actual"
}
