// A safe call to a SAME-MODULE extension function (`recv?.ext()`): the checker resolves the module
// extension on the non-null receiver and the lowerer emits the static extension call guarded by the
// null check. Member/classpath lookups don't see module extensions, so this is its own path.

fun String.shout(): String = this + "!"
fun maybe(s: String?): String = s?.shout() ?: "none"
fun box(): String {
if (maybe("hi") != "hi!") return "f1"
if (maybe(null) != "none") return "f2"
return "OK"
}
