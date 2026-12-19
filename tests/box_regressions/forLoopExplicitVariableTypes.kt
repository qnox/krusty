fun sink(x: Any?) {}

fun literalRanges(): Int {
    var s = 0
    for (i: Int? in 1..3) {
        if (i != null) s += i
    }
    for (i: Int? in 1..3) {
        s += i!!
    }
    for (i: Int? in 1..3) {
        val v = i?.toInt() ?: break
        s += v
    }
    for (i: Int? in 1..3) {
        sink(i)
    }
    for (i: Int? in 1..3) {
        s += 1
    }
    for (i: Int? in 1 until 5) {
        if (i != null) s += i
    }
    for (i: Int? in 4 downTo 1) {
        if (i != null) s += i
    }
    for (i: Int in 1..3) {
        s += i
    }
    return s
}

fun overflowGuarded(a: Int, b: Int): Int {
    var s = 0
    for (i: Int? in a..b) {
        if (i != null) s += i
    }
    for (i: Int? in a..b) {
        sink(i)
    }
    for (i: Number in a..b) {
        s += i.toInt()
    }
    for (i: Number in a..b) {
        sink(i)
    }
    for (i: Any? in a..b) {
        if (i is Int) s += i
    }
    for (i: Any? in a..b) {
        sink(i)
    }
    return s
}

fun progressionLoops(prog: IntProgression): Int {
    var s = 0
    for (i: Int? in prog) {
        if (i != null) s += i
    }
    for (i: Number in prog) {
        s += i.toInt()
    }
    for (i: Any? in prog) {
        if (i is Int) s += i
    }
    return s
}

fun charAndLong(): Int {
    var s = 0
    for (c: Char? in 'a'..'c') {
        if (c != null) s += c.code
    }
    for (c: Char? in "abc") {
        if (c != null) s += c.code
    }
    for (l: Long? in 1L..3L) {
        if (l != null) s += l.toInt()
    }
    return s
}

fun arraysAndCollections(arr: IntArray, list: List<Int>): Int {
    var s = 0
    for (i: Int? in arr) {
        if (i != null) s += i
    }
    for (i: Int? in arr.indices) {
        if (i != null) s += i
    }
    for (i: Int? in list.indices) {
        if (i != null) s += i
    }
    for (i: Int? in list) {
        if (i != null) s += i
    }
    return s
}

fun unsignedLoops(ua: UInt, ub: UInt): UInt {
    var s = 0u
    for (u: UInt? in 1u..3u) {
        if (u != null) s += u
    }
    for (u: UInt? in ua..ub) {
        if (u != null) s += u
    }
    for (u: UInt? in ua..ub) {
        sink(u)
    }
    return s
}

fun box(): String {
    if (literalRanges() != 47) return "fail literalRanges: ${literalRanges()}"
    if (overflowGuarded(1, 3) != 18) return "fail overflowGuarded: ${overflowGuarded(1, 3)}"
    if (progressionLoops(1..3) != 18) return "fail progressionLoops: ${progressionLoops(1..3)}"
    if (charAndLong() != 594) return "fail charAndLong: ${charAndLong()}"
    val arr = intArrayOf(1, 2, 3)
    val list = listOf(1, 2, 3)
    if (arraysAndCollections(arr, list) != 18) return "fail arrays: ${arraysAndCollections(arr, list)}"
    if (unsignedLoops(1u, 3u) != 12u) return "fail unsignedLoops: ${unsignedLoops(1u, 3u)}"
    return "OK"
}
