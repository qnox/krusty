class Box<T>(val v: T)

fun <T> factory(): (Nothing?) -> Box<T?> = ::Box

fun box(): String {
    val b = factory<Int>()(null)
    return if (b.v == null) "OK" else "fail"
}
