// WITH_STDLIB
class Holder(source: Collection<Int>) {
    val copy = ArrayList<Int>(source)
    var sum = 0

    init {
        for (i in 0 until copy.size) sum += copy[i]
    }
}

fun box(): String {
    val holder = Holder(listOf(1, 2, 3))
    return if (holder.sum == 6) "OK" else "sum=${holder.sum}"
}
