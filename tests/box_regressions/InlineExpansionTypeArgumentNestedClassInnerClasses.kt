// An inline function the module declares is expanded in place, and kotlinc's inliner still maps
// each checked type argument of the call, so a nested class that is only a type argument
// (`List<Holder.Item>`) gets its `InnerClasses` row in the caller.
inline fun <T> keep(value: T): T = value

inline fun <T> take(block: () -> T): T = block()

class Caller {
    fun first(count: Int): Int = keep(Holder.make(count)).size

    fun second(count: Int): Int = take { Holder.make(count) }.size

    fun third(): Int {
        keep<List<Holder.Item>>(emptyList())
        return 3
    }

    fun fourth(): Int {
        keep<MutableList<out Holder.Other>>(mutableListOf())
        keep<(Holder.Other) -> Unit> {}
        return 4
    }
}

private object Holder {
    fun make(count: Int): List<Item> = List(count) { Item(it) }

    data class Item(val value: Int)

    data class Other(val value: Int)
}

fun box(): String {
    val caller = Caller()
    val total = caller.first(2) + caller.second(3) + caller.third() + caller.fourth()
    return if (total == 12) "OK" else "total: $total"
}
