fun localClass(): String {
    class Local {
        val inside = this.hashCode() == hashCode() && this.equals(this) && !this.equals(Any())
        fun selfString(): String = this.toString()
        fun selfHash(): Int = this.hashCode()
        fun selfEquals(other: Any?): Boolean = this.equals(other)
    }
    val a = Local()
    val b = Local()
    if (!a.inside) return "fail: local inside"
    if (a.hashCode() != a.selfHash()) return "fail: local hashCode"
    if (!a.equals(a) || !a.selfEquals(a)) return "fail: local equals self"
    if (a.equals(b) || a.selfEquals(b)) return "fail: local equals other"
    if (a.toString() != a.selfString()) return "fail: local toString"
    if (!a.toString().contains("Local")) return "fail: local toString text"
    return "OK"
}

private val anonymous = object {
    fun inferred(y: Int) = this.hashCode() + y > Int.MIN_VALUE
    fun selfHash(): Int = this.hashCode()
    fun selfEquals(other: Any?): Boolean = this.equals(other)
    fun selfString(): String = this.toString()
    val viaGetter get() = this.hashCode() == selfHash()
}

fun anonymousObject(): String {
    if (!anonymous.inferred(1)) return "fail: anonymous inferred"
    if (anonymous.hashCode() != anonymous.selfHash()) return "fail: anonymous hashCode"
    if (!anonymous.equals(anonymous) || !anonymous.selfEquals(anonymous)) return "fail: anonymous equals self"
    if (anonymous.equals(Any()) || anonymous.selfEquals(Any())) return "fail: anonymous equals other"
    if (anonymous.toString() != anonymous.selfString()) return "fail: anonymous toString"
    if (!anonymous.viaGetter) return "fail: anonymous getter"
    return "OK"
}

fun localObjectExpression(): String {
    val o = object {
        fun h() = this.hashCode()
        fun same(other: Any?) = this.equals(other)
    }
    if (o.h() != o.hashCode()) return "fail: local object hashCode"
    if (!o.same(o) || o.same(Any())) return "fail: local object equals"
    return "OK"
}

fun box(): String {
    val results = listOf(localClass(), anonymousObject(), localObjectExpression())
    return results.firstOrNull { it != "OK" } ?: "OK"
}
