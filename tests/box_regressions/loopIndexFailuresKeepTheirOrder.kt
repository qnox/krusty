// Loops whose indices are inside their arrays by the loop's own bounds, beside loops that are not.
// Every access outside an array still throws, at the iteration that reaches it and after everything
// the program did before it.

var trace = ""

fun called(text: String) {
    trace += text
}

// The failure is at the first index past the end, after the writes before it.
fun pastTheEnd(a: IntArray): Boolean {
    try {
        for (i in 0..a.size) a[i] = i + 1
    } catch (failure: IndexOutOfBoundsException) {
        return true
    }
    return false
}

// A call ahead of the access happens on the failing iteration too.
fun callFirst(a: IntArray, n: Int): Boolean {
    try {
        for (i in 0 until n) {
            called("c")
            a[i] = i
        }
    } catch (failure: IndexOutOfBoundsException) {
        return true
    }
    return false
}

// So does a write to another array.
fun writeFirst(a: IntArray, b: IntArray): Boolean {
    var k = 0
    try {
        while (k < a.size) {
            a[k] = 7
            b[k] = a[k]
            k++
        }
    } catch (failure: IndexOutOfBoundsException) {
        return true
    }
    return false
}

// A loop that never runs reaches no access.
fun neverRuns(a: IntArray, n: Int): Int {
    var s = 0
    for (i in 0 until n) s += a[i]
    var k = a.size
    while (k < a.size) s += a[k++]
    return s
}

fun fromOneBelow(a: IntArray): Boolean {
    var k = -1
    try {
        while (k < a.size) {
            a[k] = 0
            k++
        }
    } catch (failure: IndexOutOfBoundsException) {
        return k == -1
    }
    return false
}

fun replacedInTheLoop(first: IntArray): Boolean {
    var a = first
    var k = 0
    try {
        while (k < a.size) {
            a = IntArray(2 - k)
            a[k] = 1
            k++
        }
    } catch (failure: IndexOutOfBoundsException) {
        return k == 1
    }
    return false
}

fun sizeReadBeforeTheReplacement(first: IntArray): Boolean {
    var a = first
    val n = a.size
    a = IntArray(1)
    try {
        for (i in 0 until n) a[i] = i
    } catch (failure: IndexOutOfBoundsException) {
        return a.size == 1
    }
    return false
}

// The step wraps past `Int.MAX_VALUE` to a negative counter that passes the condition.
fun wrappingStep(a: IntArray): Boolean {
    var i = 1
    try {
        while (i < a.size) {
            a[i] = 1
            i += Int.MAX_VALUE
        }
    } catch (failure: IndexOutOfBoundsException) {
        return i == Int.MIN_VALUE
    }
    return false
}

fun wrappingCounter(a: IntArray): Boolean {
    var i = 0
    try {
        while (i < 2) {
            a[i * 2_000_000_000] = 1
            i++
        }
    } catch (failure: IndexOutOfBoundsException) {
        return i == 1
    }
    return false
}

// A `break` in a condition leaves the loop without the condition ever answering.
fun breakInCondition(a: IntArray, i: Int, stop: Boolean): Boolean {
    if (i < 0) return false
    try {
        do {
        } while (if (stop) break else i >= a.size)
        a[i] = 1
    } catch (failure: IndexOutOfBoundsException) {
        return true
    }
    return false
}

fun sieve(n: Int): Int {
    val composite = BooleanArray(n + 1)
    var count = 0
    for (i in 2..n) {
        if (!composite[i]) {
            count++
            var j = i.toLong() * i
            while (j <= n) {
                composite[j.toInt()] = true
                j += i
            }
        }
    }
    return count
}

fun backwards(a: IntArray): Int {
    var s = 0
    for (i in a.size - 1 downTo 0) s = s * 10 + a[i]
    for (i in a.indices) a[i] += 1
    for (v in a) s += v
    return s
}

fun box(): String {
    val a = IntArray(3)
    if (!pastTheEnd(a) || a[0] + a[1] + a[2] != 6) return "past the end"

    trace = ""
    if (!callFirst(IntArray(2), 5) || trace != "ccc") return "call first: $trace"

    val long = IntArray(3)
    if (!writeFirst(long, IntArray(1)) || long[1] != 7 || long[2] != 0) return "write first"

    if (neverRuns(IntArray(0), 0) != 0 || neverRuns(IntArray(2), -4) != 0) return "never runs"
    if (!fromOneBelow(IntArray(2))) return "from one below"
    if (!replacedInTheLoop(IntArray(3))) return "replaced in the loop"
    if (!sizeReadBeforeTheReplacement(IntArray(3))) return "size read before"
    if (!wrappingStep(IntArray(3))) return "wrapping step"
    if (!wrappingCounter(IntArray(3))) return "wrapping counter"
    if (!breakInCondition(IntArray(2), 2, true)) return "break in condition"
    if (sieve(1000) != 168) return "sieve"
    if (backwards(intArrayOf(1, 2, 3)) != 330) return "backwards"
    return "OK"
}
