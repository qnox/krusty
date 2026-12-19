interface Echo<T> { fun echo(x: T): T }
fun box(): String {
    open class Next : Echo<Int> { override fun echo(x: Int): Int = x + 1 }
    class Last : Next() { override fun echo(x: Int): Int = super.echo(x) + 10 }
    val yes = object : () -> Boolean { override fun invoke(): Boolean = true }
    val next = Next()
    if (next.echo(1) * 2 != 4) return "direct"
    val last: Echo<Int> = Last()
    if (last.echo(1) != 12) return "bridge"
    val function: () -> Boolean = yes
    if (!function()) return "object"
    return "OK"
}
