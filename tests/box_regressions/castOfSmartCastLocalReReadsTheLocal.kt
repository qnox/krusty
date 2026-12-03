// A cast of a smart-cast local: kotlinc null-checks the local and then reads it again for the cast,
// where it does not duplicate the loaded reference.
fun asMutable(list: List<String>?): MutableList<String> {
    if (list !is MutableList<*>) return mutableListOf()
    return list as MutableList<String>
}

fun box(): String {
    val list = arrayListOf("O")
    asMutable(list).add("K")
    return list[0] + list[1]
}
