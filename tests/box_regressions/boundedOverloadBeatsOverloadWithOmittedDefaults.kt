class Col<T>(val tag: String)

class Id<T : Any>

class Holder {
    fun <T : Any> reference(column: Col<T>, onDelete: Int? = null, unused: Boolean = false): String =
        "plain" + column.tag

    fun <T : Any, E : Id<T>> reference(column: Col<E>, onDelete: Int? = null): String =
        "id" + column.tag

    fun <T : Any, E : Id<T>> optional(column: Col<E>): String = reference(column, 1)

    fun <T : Any> plain(column: Col<T>): String = reference(column, 1)
}

fun box(): String {
    val holder = Holder()
    val viaBound = holder.optional(Col<Id<String>>("K"))
    if (viaBound != "idK") return "bound: $viaBound"
    val viaPlain = holder.plain(Col<String>("O"))
    if (viaPlain != "plainO") return "plain: $viaPlain"
    return "OK"
}
