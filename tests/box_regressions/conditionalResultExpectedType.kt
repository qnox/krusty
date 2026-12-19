// A conditional (`if`, `when`, elvis) whose branches all fit its expected type is typed by that
// type, so each branch converts to it where the branch is produced, as kotlinc emits the casts.
open class Keys : AbstractSet<String>() {
    override val size: Int get() = 0
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

class Table(private var cached: Keys? = null, private val flag: Boolean = true) {
    val viaGetter: Set<String>
        get() = cached ?: Keys().also { cached = it }

    fun viaIf(): Set<String> = if (flag) Keys() else Keys()

    fun viaWhen(): Set<String> = when {
        flag -> Keys()
        else -> Keys()
    }

    fun viaElvis(): Set<String> = cached ?: Keys()

    fun viaLocal(): Set<String> {
        val keys: Set<String> = cached ?: Keys()
        return keys
    }

    fun viaSafeCall(other: Keys?): Set<String>? = other ?: Keys()
}

fun box(): String {
    val table = Table()
    if (table.viaGetter.size != 0) return "fail getter"
    if (table.viaIf().size != 0) return "fail if"
    if (table.viaWhen().size != 0) return "fail when"
    if (table.viaElvis().size != 0) return "fail elvis"
    if (table.viaLocal().size != 0) return "fail local"
    if (table.viaSafeCall(null)?.size != 0) return "fail nullable"
    return "OK"
}
