fun pick(b: Boolean): String? = if (b) "hi" else null
fun len(s: String): Int = s.length
fun box(): String {
val x: String? = pick(true)
if (x!! != "hi") return "f1"
if (len(pick(true)!!) != 2) return "f2"
return "OK"
}
