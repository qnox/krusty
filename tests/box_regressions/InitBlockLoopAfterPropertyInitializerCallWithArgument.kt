// WITH_STDLIB
class Holder(source: Collection<Int>) {
    val copy = ArrayList<Int>(source)
    var sum = 0

    init {
        for (i in 0 until copy.size) sum += copy[i]
    }
}

class Twice {
    val text: String
    var total = 0

    init {
        val label = "a"
        text = label
    }

    init {
        val base = 10
        total = listOf(1, 2, 3).fold(base) { acc, x -> acc + x }
    }
}

fun box(): String {
    val holder = Holder(listOf(1, 2, 3))
    if (holder.sum != 6) return "sum=${holder.sum}"
    val twice = Twice()
    if (twice.text != "a") return "text=${twice.text}"
    return if (twice.total == 16) "OK" else "total=${twice.total}"
}
