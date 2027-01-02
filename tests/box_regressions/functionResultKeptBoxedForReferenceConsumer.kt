fun asNullable(block: () -> Int): Int? = block()

fun asAny(block: () -> Long): Any = block()

fun asComparable(block: () -> Int): Comparable<Int> = block()

fun initialized(block: () -> Char): Any? {
    val boxed: Char? = block()
    return boxed
}

fun reassigned(block: () -> Int): Int? {
    var boxed: Int? = null
    boxed = block()
    return boxed
}

fun unsigned(block: () -> UInt): Any = block()

fun box(): String {
    if (asNullable { 1 } != 1) return "fail nullable"
    if (asAny { 2L } != 2L) return "fail any"
    if (asComparable { 3 }.compareTo(3) != 0) return "fail comparable"
    if (initialized { 'a' } != 'a') return "fail initialized"
    if (reassigned { 4 } != 4) return "fail reassigned"
    if (unsigned { 5u }.toString() != "5") return "fail unsigned"
    return "OK"
}
