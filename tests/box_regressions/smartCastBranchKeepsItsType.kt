// A conditional typed below `Any` casts its smart-cast branch to that type, even where it is read
// as `Any`.
interface Named {
    fun name(): String
}

class First : Named {
    override fun name() = "first"
}

class Second : Named {
    override fun name() = "second"
}

fun conditional(x: Any, c: Boolean): Any {
    val y: Any = if (c && x is String) x else "b"
    return y
}

fun returned(x: Any): Any = if (x is String) x else "b"

fun selected(x: Any, n: Int): Any {
    val y: Any = when {
        n == 0 && x is First -> x
        n == 1 -> Second()
        else -> Second()
    }
    return y
}

fun nullable(x: Any): Any? {
    val y: Any? = if (x is String) x else null
    return y
}

fun mixed(x: Any): Any {
    val y: Any = if (x is String) x else 1
    return y
}

fun nested(x: Any, c: Boolean): Any {
    val y: Any = if (c) {
        if (x is String) x else "a"
    } else "b"
    return y
}

fun box(): String {
    if (conditional("O", true) != "O" || conditional("O", false) != "b") return "conditional"
    if (returned("O") != "O") return "returned"
    if ((selected(First(), 0) as Named).name() != "first") return "selected"
    if ((selected(First(), 1) as Named).name() != "second") return "other"
    if (nullable("O") != "O" || nullable(1) != null) return "nullable"
    if (mixed(2) != 1) return "mixed"
    if (nested("O", true) != "O") return "nested"
    return "OK"
}
