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

class Outer<T : V?>(val value: T)
class NonNullReader<T : V>(val value: T) {
    override fun toString() = "$value"
}
class NonNullOuter<T : V>(val value: T)
data class NonNullHolder<T : V>(val a: T)

fun <T : V?> template(b: Outer<T>) = "${b.value}"
fun <T : V?> equal(b: Outer<T>) = b.value == b.value
fun <T : V?> hash(b: Outer<T>) = b.value.hashCode()
fun <T : V?> text(b: Outer<T>) = b.value.toString()
fun <T : V?> erased(b: Outer<T>): Any? = b.value
fun <T : V> nonNullTemplate(b: NonNullOuter<T>) = "${b.value}"
fun <T : V> nonNullEqual(b: NonNullOuter<T>) = b.value == b.value
fun <T : V> nonNullErased(b: NonNullOuter<T>): Any = b.value

fun bounded(holder: Bounded<V?>): String = holder.value!!.s
fun <T : V?> id(t: T): T = t

OPTIONAL_JVM_INLINE_ANNOTATION
value class IntVal(val raw: Int)
class IntBox<T : IntVal?>(val value: T)
fun <T : IntVal?> readIntBox(b: IntBox<T>) = b.value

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

    val outer = Outer(V("a"))
    val got2 = "${template(outer)}|${equal(outer)}|${hash(outer)}|${text(outer)}|${erased(outer)}"
    if (got2 != "V(s=a)|true|${V("a").hashCode()}|V(s=a)|V(s=a)") return "fail outer reads: $got2"
    val none = Outer<V?>(null)
    val got3 = "${template(none)}|${equal(none)}|${hash(none)}|${text(none)}|${erased(none)}"
    if (got3 != "null|true|0|null|null") return "fail outer null reads: $got3"

    val nonNull = NonNullOuter(V("a"))
    val got4 = "${NonNullReader(V("a"))}|${NonNullHolder(V("a"))}|${nonNullTemplate(nonNull)}|" +
        "${nonNullEqual(nonNull)}|${nonNullErased(nonNull)}"
    if (got4 != "V(s=a)|NonNullHolder(a=V(s=a))|V(s=a)|true|V(s=a)") return "fail non-null: $got4"

    if (readIntBox(IntBox(IntVal(7))) != IntVal(7)) return "fail int box"
    if (readIntBox(IntBox<IntVal?>(null)) != null) return "fail int box null"
    return "OK"
}
