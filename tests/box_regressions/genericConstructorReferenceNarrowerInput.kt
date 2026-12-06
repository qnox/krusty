class Box<T>(val v: T)

fun box(): String {
    val f: (String) -> Box<Any> = ::Box
    return if (f("a").v == "a") "OK" else "fail"
}
