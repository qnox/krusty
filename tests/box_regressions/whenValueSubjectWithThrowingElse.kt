// WITH_STDLIB
var r = "f"
fun w(x: Int) { when (x) { 1 -> r = "a"; 2 -> r = "b"; else -> throw AssertionError() } }
fun box(): String { w(1); val a = r; w(2); return if (a == "a" && r == "b") "OK" else "fail" }
