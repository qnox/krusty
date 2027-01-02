// A declared function type reaches a `try`'s result as it reaches the branches of an `if`: each
// reference is cast to the function type once, inside the `try`.
fun len(s: String) = s.length

fun declared(): Int {
    val h: (String) -> Int = try { ::len } finally { }
    return h("x")
}

fun caught(): Int {
    val h: (String) -> Int = try { ::len } catch (e: Exception) { ::len }
    return h("xy")
}

fun returned(): (String) -> Int = try { ::len } finally { }

fun elvis(f: ((String) -> Int)?): Int {
    val h: (String) -> Int = f ?: try { ::len } finally { }
    return h("xyz")
}

fun box(): String {
    val sum = declared() + caught() + returned()("x") + elvis(null)
    return if (sum == 7) "OK" else "fail: $sum"
}
