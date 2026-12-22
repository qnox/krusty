fun Int.dbl(): Int = this * 2
fun String.dbl(): String = this + this
fun Int.plusX(x: Int): Int = this + x
fun box(): String {
if (3.dbl() != 6) return "f1"
if ("a".dbl() != "aa") return "f2"
if (3.plusX(4) != 7) return "f3"
return "OK"
}
