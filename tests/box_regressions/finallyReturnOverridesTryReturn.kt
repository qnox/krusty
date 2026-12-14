// WITH_STDLIB
// A `return` inside both the `try` body and the `finally`: the finally's `return` overrides the
// try's, and the finally still runs. Regression: inlining the finally at the try's `return` used
// to re-inline the same finally at the finally's own `return`, recursing until the stack overflowed.
var log = ""
fun foo(): Int {
try { log = log + "Done"; return 0 } finally { log = log + "Finally"; return 1 }
}
fun box(): String {
val r = foo()
return if (r == 1 && log == "DoneFinally") "OK" else "r=" + r + " log=" + log
}
