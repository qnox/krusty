interface Marker
open class Base

fun <T> nonNullFirst(t: T): String where T : Base, T : Marker? = "a"
fun <T> nullableFirst(t: T): String where T : Marker?, T : Base = "b"
fun <T, U : T> throughOuter(u: U): String where T : Base, T : Marker? = "c"
fun <T> T.asReceiver(): String where T : Base, T : Marker? = "d"
fun <T> recursive(t: T): String where T : Comparable<T>, T : Marker? = "g"
fun <T : Marker?> definitelyNonNull(t: T & Any): String = "e"

class Holder<T>(val value: T) where T : Base, T : Marker? {
    fun accept(t: T): String = "f"
}

class Both : Base(), Marker

class Ordered : Comparable<Ordered>, Marker {
    override fun compareTo(other: Ordered): Int = 0
}

fun box(): String {
    val v = Both()
    val result = nonNullFirst(v) + nullableFirst(v) + throughOuter<Both, Both>(v) +
        v.asReceiver() + definitelyNonNull(v) + Holder(v).accept(v) + recursive(Ordered())
    return if (result == "abcdefg") "OK" else result
}
