// A safe call through a generic extension whose result a lambda fixes is typed from that lambda,
// not from the enclosing call's open parameter: the expectation of a safe call describes its
// nullable lift, not the declaration's own result.
fun <T, R> T.via(f: (T) -> R): R = f(this)

fun fromSafe(s: String?) = Pair(1, s?.via { it.length })

fun fromDirect(s: String) = Pair(1, s.via { it.length })

fun listed(s: String) = listOf(s.via { it.length })

fun box(): String {
    val some = fromSafe("abc")
    val none = fromSafe(null)
    val direct = fromDirect("ab")
    val items = listed("a")
    return if (some.second == 3 && none.second == null && direct.second == 2 && items == listOf(1)) {
        "OK"
    } else {
        "fail: $some $none $direct $items"
    }
}
