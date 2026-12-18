fun sum(vararg xs: Int): Int { var s = 0; for (x in xs) s += x; return s }
fun concat(vararg ss: String): String { var r = ""; for (s in ss) r = r + s; return r }
fun box(): String {
if (sum(1, 2, 3, 4) != 10) return "f1"
if (sum() != 0) return "f2"
if (concat("a", "b", "c") != "abc") return "f3"
return "OK"
}
