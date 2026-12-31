fun box(): String {
    val pair = 1 to 2
    if (pair.copy() != (1 to 2)) return "Fail pair none ${pair.copy()}"
    if (pair.copy(first = 3) != (3 to 2)) return "Fail pair first ${pair.copy(first = 3)}"
    if (pair.copy(second = 9) != (1 to 9)) return "Fail pair second ${pair.copy(second = 9)}"
    if (pair.copy(7, 8) != (7 to 8)) return "Fail pair all ${pair.copy(7, 8)}"
    if (pair.copy(second = 5, first = 4) != (4 to 5)) return "Fail pair named ${pair.copy(second = 5, first = 4)}"

    val indexed = IndexedValue(3, "x")
    if (indexed.copy() != IndexedValue(3, "x")) return "Fail indexed none ${indexed.copy()}"
    if (indexed.copy(index = 4) != IndexedValue(4, "x")) return "Fail indexed index ${indexed.copy(index = 4)}"
    if (indexed.copy(value = "y") != IndexedValue(3, "y")) return "Fail indexed value ${indexed.copy(value = "y")}"
    if (indexed.copy(5, "z") != IndexedValue(5, "z")) return "Fail indexed all ${indexed.copy(5, "z")}"

    val triple = Triple(1, 2, 3)
    if (triple.copy() != Triple(1, 2, 3)) return "Fail triple none ${triple.copy()}"
    if (triple.copy(second = 9) != Triple(1, 9, 3)) return "Fail triple second ${triple.copy(second = 9)}"
    if (triple.copy(third = 0, first = 7) != Triple(7, 2, 0)) return "Fail triple named ${triple.copy(third = 0, first = 7)}"
    return "OK"
}
