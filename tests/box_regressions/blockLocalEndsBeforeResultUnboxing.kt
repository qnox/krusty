// A block's locals end before its trailing call result is unboxed for the block's consumer.
class Holder {
    val n = 1

    fun invoked(): Int = {
        val l = listOf(n)
        l[0]
    }()

    fun branch(c: Boolean): Int {
        val x: Int = if (c) {
            val l = listOf(n)
            l[0]
        } else 0
        return x
    }

    fun tried(): Int {
        val x = try {
            val l = listOf(n)
            l[0]
        } finally {
        }
        return x
    }
}

fun box(): String {
    val holder = Holder()
    if (holder.invoked() != 1) return "invoked"
    if (holder.branch(true) != 1 || holder.branch(false) != 0) return "branch"
    if (holder.tried() != 1) return "tried"
    return "OK"
}
