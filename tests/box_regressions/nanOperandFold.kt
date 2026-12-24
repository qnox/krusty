// WITH_STDLIB

const val folded = Double.NaN.toInt()

fun compare(): Int = 0.toByte().compareTo(Float.NaN)
fun convert(): Int = Double.NaN.toInt()
fun equal(): Boolean = Double.NaN == Double.NaN
fun boxed(): Boolean = Double.NaN.equals(Double.NaN)
fun less(): Boolean = Double.NaN < 0.0
fun text(): String = "n=" + Double.NaN

fun box(): String {
    if (folded != 0) return "constant conversion"
    if (compare() >= 0) return "floating comparison"
    if (convert() != 0) return "integer conversion"
    if (equal()) return "IEEE equality"
    if (!boxed()) return "boxed equality"
    if (less()) return "IEEE ordering"
    if (text() != "n=NaN") return "string conversion"
    return "OK"
}
