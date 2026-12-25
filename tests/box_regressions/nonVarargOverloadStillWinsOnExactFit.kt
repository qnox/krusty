// The vararg candidate is tried only AFTER an exact fit, so the lambda overload still wins when the
// argument actually is a predicate.

fun box(): String {
val p: String = "abcxx".trimEnd { it == 'x' }
if (p != "abc") return "f1: " + p
return "OK"
}
