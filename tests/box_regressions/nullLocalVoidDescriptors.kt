inline fun <T> idInline(x: T): T = x

inline fun nothingInline(x: Nothing?): Nothing? = x

fun funNull() = null

val propNull = null

fun box(): String {
    val a = null
    val b: Nothing? = null
    val c: Any? = null
    val d = idInline(null)
    val e = nothingInline(null)
    val f = null.let { it }
    val g = funNull()
    val h = propNull
    if (a != null || b != null || c != null || d != null || e != null || f != null || g != null || h != null) {
        return "Fail"
    }
    return "OK"
}
