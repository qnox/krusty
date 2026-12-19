// WITH_STDLIB
var log = ""
fun mark(s: String): Int { log = log + s; return 1 }
fun box(): String {
try { mark("a") } finally { mark("b") }
try { throw RuntimeException("x") } catch (e: RuntimeException) { mark("c") } finally { mark("d") }
val r = try { mark("e") } finally { mark("f") }
if (r != 1) return "fr"
return if (log == "abcdef") "OK" else log
}
