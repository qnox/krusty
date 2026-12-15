// WITH_STDLIB
fun check(b: Boolean): Int { if (b) throw RuntimeException("bad"); return 7 }
fun box(): String {
if (check(false) != 7) return "f1"
val e = IllegalStateException("unused")
return "OK"
}
