// A generic call compared with `null` takes no type from it: `null` is not a result to read the
// value at, so nothing checks what the call returns.

var entered = 0

fun <T> same(t: T): T {
    entered++
    return t
}

fun box(): String {
    if (same(null) != null) return "fail 1"
    if (null != same(null)) return "fail 2"
    if (same(null) != same(null)) return "fail 3"
    return if (entered == 4) "OK" else "fail: $entered"
}
