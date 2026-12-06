fun box(): String {
    val one = sequenceOf("O")
    val iterator = one.iterator()
    if (!iterator.hasNext()) return "FAIL: empty"
    val first = iterator.next()
    if (iterator.hasNext()) return "FAIL: more than one"
    val again = one.toList()
    if (again.size != 1) return "FAIL: second pass " + again.size
    return first + sequenceOf('K').joinToString("")
}
