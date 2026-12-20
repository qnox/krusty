class Col<T>(val tag: String)

class Id<T : Any>

fun <T : Any> reference(column: Col<T>, onDelete: Int? = null, unused: Boolean = false): String =
    "plain" + column.tag

fun <T : Any, E : Id<T>> reference(column: Col<E>, onDelete: Int? = null): String =
    "id" + column.tag

fun box(): String {
    val viaBound = reference(Col<Id<String>>("K"), 1)
    if (viaBound != "idK") return "bound: $viaBound"
    val viaPlain = reference(Col<String>("O"), 1)
    if (viaPlain != "plainO") return "plain: $viaPlain"
    return "OK"
}
