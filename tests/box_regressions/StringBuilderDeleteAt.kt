fun box(): String {
    val sb = StringBuilder("abcd")
    val same = sb.deleteAt(1)
    if (same !== sb) return "fail identity"
    if (sb.toString() != "acd") return "fail middle: " + sb
    if (sb.deleteAt(0).toString() != "cd") return "fail first: " + sb
    if (sb.deleteAt(1).toString() != "c") return "fail last: " + sb
    // An index outside 0 until length raises and leaves the builder as it was.
    for (index in intArrayOf(-1, 1, 5)) {
        try {
            sb.deleteAt(index)
            return "fail no exception at " + index
        } catch (e: IndexOutOfBoundsException) {
            if (sb.toString() != "c") return "fail changed at " + index + ": " + sb
        }
    }
    // One UTF-16 unit goes, so deleting half of a pair leaves the other half.
    val pair = StringBuilder("a😀b")
    pair.deleteAt(1)
    if (pair.length != 3 || pair[1] != '\uDE00') return "fail pair: " + pair.length
    return "OK"
}
