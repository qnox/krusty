class Box<T>(val v: T)

fun box(): String {
    val f: (Nothing?) -> Box<Nothing?> = ::Box
    return if (f(null).v == null) "OK" else "fail"
}
