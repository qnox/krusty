var constructed = 0

object Counter {
    var n = 0
    init { constructed++ }
}

fun box(): String {
    if (constructed != 0) return "fail: constructed early $constructed"
    for (i in 0 until 5) Counter.n += i
    if (constructed != 1) return "fail: constructed $constructed"
    return if (Counter.n == 10 && Counter === Counter) "OK" else "fail: ${Counter.n}"
}
