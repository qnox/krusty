// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val x: Int)

interface IZAny {
    fun foo(): Any
}

interface IZNull {
    fun foo(): Z?
}

open class BZ {
    open fun foo(): Z = Z(42)
}

open class CZ : BZ(), IZAny

class DZ : CZ()

class DZ2 : CZ(), IZNull

open class CZNull : BZ(), IZNull

class DZNull : CZNull()

fun box(): String {
    val a: IZAny = DZ()
    val n: IZNull = DZNull()
    val n2: IZNull = DZ2()
    return if ((a.foo() as Z).x == 42 && n.foo()?.x == 42 && n2.foo()?.x == 42) "OK" else "FAIL"
}
