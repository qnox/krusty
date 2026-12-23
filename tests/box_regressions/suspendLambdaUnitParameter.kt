class Counter(private var remaining: Int) {
    fun next(): Boolean = remaining-- > 0
}

fun box(): String {
    val counter = Counter(3)
    var depth = 0
    val walk = DeepRecursiveFunction<Unit, Int> {
        if (counter.next()) {
            depth++
            callRecursive(Unit) + 1
        } else {
            0
        }
    }
    val result = walk(Unit)
    return if (result == 3 && depth == 3) "OK" else "fail: $result $depth"
}
