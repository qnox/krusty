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

// A suspend function type on the left makes the fallback lambda a suspend lambda.
fun suspendOr(f: (suspend () -> Unit)?) = f ?: { }

// An integer literal in the fallback is an `Int`: the lambda is not held to the left result type,
// and the two function types join.
fun literalOr(f: ((Int) -> Long)?): Any {
    val r = (f ?: { x -> 3 })(1)
    return r
}

// With an inferred result the signature joins the two function types as the body does.
fun inferredOr(f: ((Int) -> Long)?) = (f ?: { x -> 3 })(1)

fun box(): String {
    if (suspendOr(null) == null) return "suspend left"
    if (literalOr(null) !is Int) return "literal: ${literalOr(null)}"
    if (literalOr { 4L } != 4L) return "given literal"
    if ((inferredOr(null) as Any) !is Int) return "inferred: ${inferredOr(null)}"
    if ((inferredOr { 4L } as Any) != 4L) return "given inferred"
    if (unitOr(null) != 1) return "unit left: ${unitOr(null)}"
    if (execOr(null) != "s2") return "unrelated: ${execOr(null)}"
    if (unitOr({}) != Unit) return "given unit"
    val made = Remote().go()
    if (made !is Local || made.host != "x" || made.auth != 1 || made.t != 2L) return "default"
    val given = Remote { h, _, _ -> object : Exec { override fun toString() = h } }.go()
    if (given is Local) return "given"
    return "OK"
}
