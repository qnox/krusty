// A decreasing or reversed loop negates its step; a step of a type parameter's type must too.
fun <T : Int> down(x: T): Int {
    var s = 0
    for (i in 9 downTo 0 step x) s = s * 10 + i
    return s
}

fun <T : Int> backwards(x: T): Int {
    var s = 0
    for (i in (1..9 step x).reversed()) s = s * 10 + i
    return s
}

fun <T : Long> longDown(x: T): Long {
    var s = 0L
    for (i in 9L downTo 0L step x) s = s * 10L + i
    return s
}

fun box(): String {
    if (down(3) != 9630) return "down ${down(3)}"
    if (backwards(3) != 741) return "backwards ${backwards(3)}"
    if (longDown(3L) != 9630L) return "long ${longDown(3L)}"
    return "OK"
}
