// A subscript is a call of the `get` operator, so the type the context expects binds a type
// parameter only its result mentions, as it does for a named call.
interface Row

@Suppress("UNCHECKED_CAST")
inline operator fun <reified T> Row.get(name: String): T = (if (T::class == Int::class) 7 else name) as T

class Shelf {
    @Suppress("UNCHECKED_CAST")
    operator fun <T> get(name: String): T = name as T
}

class Pair2(val a: Int, val b: String?)

fun take(i: Int, s: String?) = "$i$s"

fun box(): String {
    val row = object : Row {}
    val declared: Int = row["a"]
    if (declared != 7) return "declared: $declared"
    if (take(row["a"], row["b"]) != "7b") return "arguments: ${take(row["a"], row["b"])}"
    val made = listOf(row).map { Pair2(it["a"], it["b"]) }
    if (made[0].a != 7 || made[0].b != "b") return "constructor: ${made[0].a} ${made[0].b}"
    val shelf = Shelf()
    val text: String = shelf["k"]
    if (text != "k") return "member: $text"
    return "OK"
}
