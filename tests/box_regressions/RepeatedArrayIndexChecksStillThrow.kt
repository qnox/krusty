// WITH_STDLIB
// An index checked once against an array is still checked against every other array, for every
// other index, and again wherever the first check may not have run.

fun outside(block: () -> Unit): Boolean =
    try {
        block()
        false
    } catch (e: IndexOutOfBoundsException) {
        true
    }

fun readTwice(a: IntArray, i: Int): Int = a[i] + a[i]

fun copyThenRead(from: IntArray, to: IntArray, i: Int): Int {
    to[i] = from[i]
    return from[i] + to[i]
}

fun readAfterBranch(a: IntArray, b: IntArray, i: Int, first: Boolean): Int {
    val seen = if (first) a[i] else b[i]
    return seen + a[i] + b[i]
}

fun readOtherIndex(a: IntArray, i: Int, j: Int): Int = a[i] + a[j] + a[i]

fun readReplaced(i: Int): Int {
    var a = IntArray(4) { it + 1 }
    val before = a[i]
    a = IntArray(1) { 10 }
    return before + a[i]
}

fun sumWhileInside(a: IntArray, b: IntArray, n: Int): Int {
    var sum = 0
    var i = 0
    while (i < n) {
        if (a[i] <= b[i]) sum += a[i] else sum += b[i]
        i++
    }
    return sum
}

fun readAfterHandled(a: IntArray, i: Int): Int {
    val first = try {
        a[i]
    } catch (e: IndexOutOfBoundsException) {
        -1
    }
    return first + a[i]
}

fun box(): String {
    val four = IntArray(4) { it + 1 }
    val two = IntArray(2) { 10 * (it + 1) }

    if (readTwice(four, 3) != 8) return "fail 1"
    if (!outside { readTwice(four, 4) }) return "fail 2"
    if (!outside { readTwice(four, -1) }) return "fail 3"

    if (copyThenRead(four, IntArray(4), 2) != 6) return "fail 4"
    if (!outside { copyThenRead(four, two, 2) }) return "fail 5"
    if (!outside { copyThenRead(two, four, 2) }) return "fail 6"

    if (readAfterBranch(four, two, 1, true) != 2 + 2 + 20) return "fail 7"
    if (readAfterBranch(four, two, 1, false) != 20 + 2 + 20) return "fail 8"
    if (!outside { readAfterBranch(four, two, 3, true) }) return "fail 9"
    if (!outside { readAfterBranch(two, four, 3, false) }) return "fail 10"

    if (readOtherIndex(four, 0, 3) != 1 + 4 + 1) return "fail 11"
    if (!outside { readOtherIndex(four, 0, 4) }) return "fail 12"
    if (!outside { readOtherIndex(four, 4, 0) }) return "fail 13"

    if (readReplaced(0) != 11) return "fail 14"
    if (!outside { readReplaced(3) }) return "fail 15"

    if (sumWhileInside(four, two, 2) != 1 + 2) return "fail 16"
    if (!outside { sumWhileInside(four, two, 3) }) return "fail 17"
    if (!outside { sumWhileInside(two, four, 3) }) return "fail 18"

    if (readAfterHandled(four, 2) != 6) return "fail 19"
    if (!outside { readAfterHandled(four, 9) }) return "fail 20"

    return "OK"
}
