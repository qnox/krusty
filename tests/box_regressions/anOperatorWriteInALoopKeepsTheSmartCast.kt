// `+=` and `++` in a loop keep the variable's smart cast at the loop entry and after it.
fun increments(): Int {
    var x: Int? = null
    x = 0
    while (x < 3) {
        x++
    }
    return x + 1
}

fun appends(): Int {
    var ids: MutableList<String>? = null
    var i = 0
    while (i < 2) {
        ids = mutableListOf()
        var pos = 0
        while (pos < 2) {
            ids += "x"
            pos++
        }
        i++
    }
    for (j in 0 until 2) ids?.add("y")
    return ids?.size ?: 0
}

fun appendsAfterAGuard(): Int {
    var ids: MutableList<String>? = null
    if (ids == null) ids = mutableListOf()
    for (j in 0 until 2) ids += "y"
    return ids.size
}

fun concatenates(): Int {
    var s: String? = null
    s = ""
    do {
        s += "y"
    } while (s.length < 3)
    return s.length
}

fun box(): String {
    val results = "${increments()} ${appends()} ${appendsAfterAGuard()} ${concatenates()}"
    return if (results == "4 4 2 3") "OK" else results
}
