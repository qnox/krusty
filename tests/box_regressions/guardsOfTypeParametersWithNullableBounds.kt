interface Marker
open class Base

fun <T> nonNullFirst(t: T): String where T : Base, T : Marker? = "a"
fun <T> nullableFirst(t: T): String where T : Marker?, T : Base = "b"
fun <T, U : T> throughOuter(u: U): String where T : Base, T : Marker? = "c"
fun <T> T.asReceiver(): String where T : Base, T : Marker? = "d"
fun <T : Marker?> definitelyNonNull(t: T & Any): String = "e"

class Holder<T>(val value: T) where T : Base, T : Marker? {
    fun accept(t: T): String = "f"
}

class Both : Base(), Marker

fun box(): String {
    val v = Both()
    val result = nonNullFirst(v) + nullableFirst(v) + throughOuter<Both, Both>(v) +
        v.asReceiver() + definitelyNonNull(v) + Holder(v).accept(v)
    return if (result == "abcdef") "OK" else result
}
