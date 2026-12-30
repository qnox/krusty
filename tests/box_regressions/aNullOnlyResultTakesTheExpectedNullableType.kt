// A generic result whose only input is `null` is typed by the nullable result expected of the call,
// so nothing checks the value against `Nothing?`.

fun <T> read(t: T, r: Any?): T = r as T

fun elvis(): String? = read(null, "O") ?: read(null, "fail")

fun box(): String {
    val direct: String? = read(null, "K")
    val any: Any? = read(null, 1)
    if (any != 1) return "fail: $any"
    return elvis()!! + direct
}
