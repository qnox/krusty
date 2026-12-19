data class P(val x: Int, val y: String)
fun box(): String {
val p = P(1, "a")
val q = p.copy(y = "b")
val r = p.copy(x = 9)
val s = p.copy(2, "c")
val t = p.copy()
if (q.x != 1 || q.y != "b") return "f1"
if (r.x != 9 || r.y != "a") return "f2"
if (s.x != 2 || s.y != "c") return "f3"
if (t.x != 1 || t.y != "a") return "f4"
return "OK"
}
