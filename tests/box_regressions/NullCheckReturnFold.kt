// kotlinc folds `if (x != null) return x` into a `dup`/`ifnull` pair with the `pop` at the null
// target when the method also compares an int against zero, which makes its constant-condition
// pass delete the dead code after the return.
class Holder(var name: String?) {
    fun pick(fallback: String?, n: Int): String? {
        val current = name
        if (current != null) return current
        return if (n > 0) fallback else null
    }

    fun first(items: List<String?>): String? {
        for (item in items) {
            if (item != null) return item
        }
        return null
    }
}

fun box(): String {
    val holder = Holder(null)
    if (holder.pick("a", 1) != "a") return "fail 1"
    if (holder.pick("a", 0) != null) return "fail 2"
    holder.name = "n"
    if (holder.pick("a", 1) != "n") return "fail 3"
    if (holder.first(listOf(null, "x")) != "x") return "fail 4"
    if (holder.first(listOf(null)) != null) return "fail 5"
    return "OK"
}
