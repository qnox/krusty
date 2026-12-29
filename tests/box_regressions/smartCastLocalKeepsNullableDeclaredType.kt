import kotlin.contracts.*

sealed interface Ref
class Cls(val names: List<String>) : Ref
class Other : Ref

class Holder(val schema: Ref?)

@OptIn(ExperimentalContracts::class)
fun <T> T?.notNull(): T {
    contract { returns() implies (this@notNull != null) }
    return this ?: throw IllegalStateException()
}

@OptIn(ExperimentalContracts::class)
fun Any?.isCls(): Cls {
    contract { returns() implies (this@isCls is Cls) }
    return this as Cls
}

fun a(h: Holder): List<String> {
    h.schema.notNull()
    h.schema.isCls()
    val r = h.schema
    return r.names
}

class H(val p: Any?)

fun k(x: Any?) {
    if (x is Int || x is Long) {
        val t = x
        println(t)
    }
}

fun k3(h: H) {
    if (h.p is Int || h.p is Long) {
        val t = h.p
        println(t)
    }
}

fun k4(x: Any?) {
    if (x is String || x is StringBuilder) {
        val t = x
        println(t.length)
        println(t)
    }
}

fun box(): String {
    k(1)
    k3(H(2L))
    k4("s")
    val names = a(Holder(Cls(listOf("x", "y"))))
    return if (names == listOf("x", "y")) "OK" else "Fail $names"
}
