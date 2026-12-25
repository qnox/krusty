data class Plain(val x: Unit)
data class Nullable(val x: Unit?)
data class Generic<T : Unit>(val x: T)
data class GenericNull<T : Unit?>(val x: T)
data class Priv(private val x: Unit) {
    fun peek(): Boolean = component1() is Unit
}

fun <T : Unit> idUnitBound(x: T): T = x

fun box(): String {
    val p = Plain(Unit)
    val (u) = p
    p.component1()
    val isUnit = p.component1() is Unit
    val asAny: Any = p.component1()
    val ref = Plain::component1

    val n = Nullable(null)
    val (un) = n

    val g = Generic(Unit)
    val (gu) = g
    val gn = GenericNull<Unit?>(null)
    val (gnu) = gn
    val gi: Any = idUnitBound(Unit)

    val priv = Priv(Unit)
    val copied = p.copy(x = Unit)

    val ok = isUnit && u == Unit && asAny == Unit && ref(p) == Unit && un == null && gu == Unit && gnu == null && gi == Unit && priv.peek() && copied == p
    return if (ok) "OK" else "fail"
}
