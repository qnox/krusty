fun nestedElse(n: Long, c: Boolean, d: Boolean): Long {
    val value = if (c) n else if (d) 0 else 1
    return value
}

fun nestedThen(n: Long, c: Boolean, d: Boolean): Long {
    val value = if (c) (if (d) 2 else 3) else n
    return value
}

fun declared(c: Boolean, d: Boolean): Long {
    val value: Long = if (c) 4 else if (d) 5 else 6
    return value
}

fun whenLeaves(n: Long, c: Int): Long {
    val value = if (c == 0) n else when (c) {
        1 -> 7
        2 -> 8
        else -> 9
    }
    return value
}

fun elvisForm(n: Long?, c: Boolean): Long {
    val value = n ?: if (c) 10 else 11
    return value
}

fun box(): String {
    if (nestedElse(5L, true, true) != 5L) return "nestedElse n"
    if (nestedElse(5L, false, true) != 0L) return "nestedElse 0"
    if (nestedElse(5L, false, false) != 1L) return "nestedElse 1"
    if (nestedThen(5L, true, true) != 2L) return "nestedThen 2"
    if (nestedThen(5L, true, false) != 3L) return "nestedThen 3"
    if (nestedThen(5L, false, false) != 5L) return "nestedThen n"
    if (declared(true, true) != 4L) return "declared 4"
    if (declared(false, true) != 5L) return "declared 5"
    if (declared(false, false) != 6L) return "declared 6"
    if (whenLeaves(5L, 0) != 5L) return "whenLeaves n"
    if (whenLeaves(5L, 1) != 7L) return "whenLeaves 7"
    if (whenLeaves(5L, 3) != 9L) return "whenLeaves 9"
    if (elvisForm(null, true) != 10L) return "elvis 10"
    if (elvisForm(null, false) != 11L) return "elvis 11"
    if (elvisForm(12L, false) != 12L) return "elvis n"
    return "OK"
}
