// WITH_STDLIB
// A type parameter bounded by a nullable value class over a reference holds the carrier.

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)
class Bounded<T : V?>(val value: T)
OPTIONAL_JVM_INLINE_ANNOTATION
value class W<T : V?>(val value: T)

class Reader<T : V?>(val value: T) {
    override fun toString() = "$value"

    fun checkReads(o: Any?, list: MutableList<Any?>): String {
        val prefixed = "x" + value
        val templated = "x$value"
        val stringified = value.toString()
        println(value)
        val hashed = value.hashCode()
        val same = value == o
        list.add(value)
        val erased: Any? = value
        return "$prefixed|$templated|$stringified|$hashed|$same|$erased|${list.single()}"
    }
}

data class Holder<T : V?>(val a: T)

fun bounded(holder: Bounded<V?>): String = holder.value!!.s
fun <T : V?> id(t: T): T = t

fun box(): String {
    val got = bounded(Bounded(V("a"))) + id(V("b")).s
    if (got != "ab") return "fail bounded: $got"
    if (Bounded<V?>(null).value != null) return "fail missing"

    val wrapped = W(V("d"))
    if (wrapped.value!!.s != "d") return "fail wrapped"
    if (wrapped.toString() != "W(value=V(s=d))") return "fail toString: $wrapped"
    if (W<V?>(null).toString() != "W(value=null)") return "fail toString null"
    if (wrapped != W(V("d")) || wrapped == W(V("e")) || wrapped == W<V?>(null)) return "fail equals"
    if (W<V?>(null) != W<V?>(null)) return "fail equals null"
    if (wrapped.hashCode() != W(V("d")).hashCode()) return "fail hashCode"

    val list = mutableListOf<Any?>()
    val reader = Reader(V("a"))
    val nullReader = Reader<V?>(null)
    val nullList = mutableListOf<Any?>()
    if (reader.toString() != "V(s=a)") return "fail reader toString: $reader"
    if (nullReader.toString() != "null") return "fail null reader toString: $nullReader"
    val readCheck = reader.checkReads(V("a"), list)
    val expected = "xV(s=a)|xV(s=a)|V(s=a)|${V("a").hashCode()}|true|V(s=a)|V(s=a)"
    if (readCheck != expected) return "fail reader checks: $readCheck"
    if (nullReader.checkReads(null, nullList) != "xnull|xnull|null|0|true|null|null") {
        return "fail null reader checks"
    }

    val d1 = Holder(V("a"))
    val d2 = Holder(V("a"))
    val dNull = Holder<V?>(null)
    if (d1.toString() != "Holder(a=V(s=a))" || dNull.toString() != "Holder(a=null)") {
        return "fail data toString: $d1 $dNull"
    }
    if (d1 != d2 || d1 == Holder(V("b")) || d1 == dNull || dNull != Holder<V?>(null)) {
        return "fail data equals"
    }
    if (d1.hashCode() != d2.hashCode() || dNull.hashCode() != 0) {
        return "fail data hashCode"
    }
    return "OK"
}
