// An inline function with a default whose body calls another inline function: kotlinc's `$default`
// stub copies the body over its own call, and the copy's locals start in the stub's first mask
// slot, the marker slot included, so the nested frame's locals sit right behind the parameters.

class Cell {
    private val slot = longArrayOf(0)

    private inline fun update(change: (Long) -> Long): Long {
        val old = slot[0]
        slot[0] = change(old)
        return old
    }

    internal inline fun advance(step: Long, scale: Long = 1L): Long = update { it + step * scale }
}

fun box(): String = "OK"
