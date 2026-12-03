// An inlined function's local of a non-reified type parameter stays erased and holds the box it was
// given: widening it to `Any?` reads that box, which kotlinc still casts to `Object`.
inline fun <T> widened(f: () -> T): Any? {
    val next = f()
    return next as Any?
}

inline fun <T> passed(value: T): Any? {
    val held = value
    return held as Any?
}

fun box(): String {
    val boxed = widened { 1 + "".length }
    if (boxed != 1) return "fail: widened $boxed"
    val text = widened { "a" + "".length }
    if (text != "a0") return "fail: text $text"
    val held = passed(2 + "".length)
    if (held != 2) return "fail: passed $held"
    return "OK"
}
