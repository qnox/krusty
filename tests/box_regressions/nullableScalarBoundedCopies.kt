// A copy, a `when` subject or an elvis of a nullable scalar-bounded type parameter narrowed to
// non-null is represented as the parameter is, and `T & Any` in a signature is too.
fun <T : Int?> copied(x: T): Int = if (x != null) { val y = x; y + y } else 0

fun <T : Long?> copiedLong(x: T): Long = if (x != null) { val y = x; y + y } else 0L

fun <T : Int?> subject(x: T): Int = if (x != null) when (x) { in 1..3 -> 1; else -> 2 } else 0

fun <T : Int?> declared(x: T & Any): Int {
    val y: T & Any = x
    return y + y
}

fun <T : Int?> parameter(x: T & Any): Int = x + 1

fun <T : Int?> listed(l: List<T & Any>): Int {
    val y = l[0]
    return y + 1
}

fun <T : Int?> receiver(x: T) = x?.run { this + 1 }

fun <T : Long?> argument(x: T) = x?.let { 1L + it }

fun <T : Int?> converted(x: T) = x?.let { it.toLong() }

fun <T : Int?> mapped(l: List<T & Any>) = l.map { it + 1 }

fun <T : Int?> templated(x: T) = "${x ?: 7}"

fun <T : Int?> defaulted(x: T): String {
    val y = x ?: 7
    return "$y"
}

fun <T : Int?> either(x: T): String {
    val y = if (x != null) x else 7
    return "$y"
}

fun box(): String {
    if (copied(2) != 4 || copied(null) != 0) return "copy"
    if (copiedLong(2L) != 4L) return "long copy"
    if (subject(2) != 1 || subject(5) != 2) return "subject"
    if (declared<Int?>(2) != 4) return "declared"
    if (parameter<Int?>(2) != 3) return "parameter"
    if (listed(listOf(2)) != 3) return "listed"
    if (receiver(2) != 3 || argument(2L) != 3L || converted(2) != 2L) return "lambda"
    if (mapped(listOf(1, 2)) != listOf(2, 3)) return "mapped"
    if (templated(2) != "2" || templated(null) != "7") return "template"
    if (defaulted(null) != "7" || either(3) != "3") return "join"
    return "OK"
}
