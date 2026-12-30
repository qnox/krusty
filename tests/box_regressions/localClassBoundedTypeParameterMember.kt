// WITH_STDLIB
interface Named { fun name(): String }
typealias NamedAlias = Named

fun box(): String {
    class Holder {
        fun <T : Any> identity(value: T): T = value
        fun <T : Named> nameOf(value: T): String = value.name()
        fun <T : NamedAlias> aliasNameOf(value: T): String = value.name()
        val <T : Number> T.doubled: Int get() = toInt() * 2
        fun twice(n: Int): Int = n.doubled
    }
    val holder = Holder()
    if (holder.identity("a") != "a") return "FAIL identity"
    val named = object : Named { override fun name() = "n" }
    if (holder.nameOf(named) != "n") return "FAIL nameOf"
    if (holder.aliasNameOf(named) != "n") return "FAIL aliasNameOf"
    if (holder.twice(21) != 42) return "FAIL doubled"
    return "OK"
}
