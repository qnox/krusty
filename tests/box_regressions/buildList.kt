// `buildList` ends with the standard library's `ArrayList.build()`: the builder's elements as a
// read-only list. The list is still a `MutableList` to a type test and a cast, as kotlinc's is on
// every platform, and a write through the cast, or through a range of it, is refused.
fun box(): String {
    val list = buildList {
        add("O")
        add("K")
    }
    if (list.size != 2) return "FAIL size ${list.size}"
    if (list !is MutableList<*>) return "FAIL not a MutableList"
    try {
        (list as MutableList<String>).add("x")
        return "FAIL write accepted"
    } catch (e: UnsupportedOperationException) {
    }
    try {
        (list as MutableList<String>)[0] = "x"
        return "FAIL set accepted"
    } catch (e: UnsupportedOperationException) {
    }
    try {
        (list as MutableList<String>).remove("absent")
        return "FAIL remove accepted"
    } catch (e: UnsupportedOperationException) {
    }
    try {
        (list as MutableList<String>).sortWith(compareBy { it })
        return "FAIL sort accepted"
    } catch (e: UnsupportedOperationException) {
    }
    try {
        (list as MutableList<String>).addAll(1, listOf("x"))
        return "FAIL addAll at an index accepted"
    } catch (e: UnsupportedOperationException) {
    }
    // A sort writes every element back, so a built list refuses it even when already in order.
    val ordered = buildList {
        add("a")
        add("b")
    }
    try {
        (ordered as MutableList<String>).sort()
        return "FAIL sort of an ordered list accepted"
    } catch (e: UnsupportedOperationException) {
    }
    if (ordered[0] + ordered[1] != "ab") return "FAIL ordered after refused sort $ordered"
    // A range of the built list refuses a write before it looks at the index or the element.
    val range = (list as MutableList<String>).subList(0, 1)
    try {
        range.add(5, "x")
        return "FAIL range add accepted"
    } catch (e: UnsupportedOperationException) {
    }
    try {
        range[3] = "x"
        return "FAIL range set accepted"
    } catch (e: UnsupportedOperationException) {
    }
    try {
        range.remove("absent")
        return "FAIL range remove accepted"
    } catch (e: UnsupportedOperationException) {
    }
    try {
        range.removeAll(listOf("absent"))
        return "FAIL range removeAll accepted"
    } catch (e: UnsupportedOperationException) {
    }
    if (list.size != 2) return "FAIL size after refused writes ${list.size}"
    if (range.size != 1 || range[0] != "O") return "FAIL range after refused writes $range"
    val empty = buildList<String> { }
    if (!empty.isEmpty()) return "FAIL empty"
    val sized = buildList(3) {
        add("1")
        add("2")
    }
    if (sized.size != 2) return "FAIL sized"
    if (sized[0] + sized[1] != "12") return "FAIL sized elements"
    return list[0] + list[1]
}
