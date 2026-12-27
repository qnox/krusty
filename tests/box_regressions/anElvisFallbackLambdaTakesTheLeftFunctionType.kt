interface Exec
class Local(val host: String, val auth: Int, val t: Long) : Exec
class Remote(val f: ((host: String, auth: Int, t: Long) -> Exec)? = null) {
    fun go(): Exec {
        val factory = f ?: { h, a, t -> Local(host = h, auth = a, t = t) }
        return factory("x", 1, 2L)
    }
}

// A fallback lambda whose value does not fit the left function type keeps the value: the two
// function types join, and the lambda returns their common supertype.
fun unitOr(f: (() -> Unit)?): Any? = (f ?: { 1 })()

fun execOr(f: ((Int) -> Exec)?): Any = (f ?: { x -> "s$x" })(2)

fun box(): String {
    if (unitOr(null) != 1) return "unit left: ${unitOr(null)}"
    if (execOr(null) != "s2") return "unrelated: ${execOr(null)}"
    if (unitOr({}) != Unit) return "given unit"
    val made = Remote().go()
    if (made !is Local || made.host != "x" || made.auth != 1 || made.t != 2L) return "default"
    val given = Remote { h, _, _ -> object : Exec { override fun toString() = h } }.go()
    if (given is Local) return "given"
    return "OK"
}
