// kotlinc orders a class's inherited type-safe collection bridges by its supertype declaration
// order: an interface listed before the superclass puts `contains` ahead of the superclass's
// `indexOf` and `lastIndexOf`, and one listed after leaves the superclass's order alone.
interface Box<T> : List<T>

class Before : Box<String>, AbstractList<String>() {
    override fun get(index: Int): String = if (index == 0) "O" else "K"
    override val size: Int get() = 2
}

class After : AbstractList<String>(), Box<String> {
    override fun get(index: Int): String = if (index == 0) "O" else "K"
    override val size: Int get() = 2
}

fun probe(list: List<String>): String =
    if (list.size == 2 && list[0] + list[1] == "OK") "OK" else "fail"

fun box(): String {
    val before = probe(Before())
    if (before != "OK") return "Before: $before"
    return probe(After())
}
