package caller

import owner.newCounter

fun observed(): String {
    val counter = newCounter("FAIL")
    counter.count = "OK"
    return counter.count
}
