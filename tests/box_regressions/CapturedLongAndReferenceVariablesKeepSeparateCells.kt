// WITH_STDLIB
// A lambda that captures a `var` of type `Long` and a `var` of a reference type keeps each in a cell
// the collector traces for what it holds: the reference cell is not the `Long` cell's layout.
private fun make(): (Int) -> Int {
    var count = 0L
    var text = "a"
    return { limit ->
        while (text.length <= limit) {
            count++
            text += "b"
        }
        count.toInt()
    }
}

fun box(): String {
    val step = make()
    var total = 0
    val garbage = ArrayList<String>()
    repeat(20000) { i ->
        total += step(i / 2)
        garbage.add("x$i".repeat(20))
        if (garbage.size > 100) garbage.clear()
    }
    return if (total > 0) "OK" else "FAIL $total"
}
