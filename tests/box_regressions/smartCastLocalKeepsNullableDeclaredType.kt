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

fun box(): String {
    val names = a(Holder(Cls(listOf("x", "y"))))
    return if (names == listOf("x", "y")) "OK" else "Fail $names"
}
