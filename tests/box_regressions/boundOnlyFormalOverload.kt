open class Col<T>(val tag: String)

class IdCol<T>(tag: String) : Col<T>(tag)

class Id<T : Any>

class Holder {
    fun <T : Any> reference(column: Col<T>, onDelete: Int? = null): String = "plain" + column.tag

    fun <T : Any, E : Id<T>> reference(column: IdCol<E>, onDelete: Int? = null): String =
        "id" + column.tag

    fun <T : Any, E : Id<T>> optional(column: IdCol<E>): String = reference(column, 1)

    fun <T : Any> plain(column: Col<T>): String = reference(column, 1)
}

fun box(): String {
    val holder = Holder()
    val viaBound = holder.optional(IdCol<Id<String>>("K"))
    if (viaBound != "idK") return "bound: $viaBound"
    val viaPlain = holder.plain(Col<String>("O"))
    if (viaPlain != "plainO") return "plain: $viaPlain"
    return "OK"
}
