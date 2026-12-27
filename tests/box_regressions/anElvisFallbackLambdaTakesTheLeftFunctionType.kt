interface Exec
class Local(val host: String, val auth: Int, val t: Long) : Exec
class Remote(val f: ((host: String, auth: Int, t: Long) -> Exec)? = null) {
    fun go(): Exec {
        val factory = f ?: { h, a, t -> Local(host = h, auth = a, t = t) }
        return factory("x", 1, 2L)
    }
}

fun box(): String {
    val made = Remote().go()
    if (made !is Local || made.host != "x" || made.auth != 1 || made.t != 2L) return "default"
    val given = Remote { h, _, _ -> object : Exec { override fun toString() = h } }.go()
    if (given is Local) return "given"
    return "OK"
}
