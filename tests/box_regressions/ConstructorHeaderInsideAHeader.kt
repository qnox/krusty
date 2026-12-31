// A classifier declared in a constructor header has an instance of its own, but the instances
// whose headers enclose it are still unbuilt: a name they also declare is the outer one.
open class V(val owner: String)

open class W(val w: String)

class H {
    val owner = "o"

    fun lambda() = object : V(run { object : V(owner) {}.owner } + owner) {}.owner

    fun member() = object : V(object { fun g(): String = owner }.g() + "k") {}.owner

    fun companioned() = object : C(object : C(owner) {}.owner + owner) {}.owner

    fun secondary(): String {
        class L(val owner: String) {
            constructor() : this(object : V(owner) {}.owner + "s")
        }
        return L().owner
    }

    fun default(): String {
        class D(val a: String = object : V(owner) {}.owner + "d")
        return D().a
    }

    fun ownName(): String {
        class M : W(object : V(owner) {}.owner + "m") {
            val owner = "x"
        }
        return M().w
    }

    // The class declares the name too; the object in its header reads the enclosing value.
    fun shadowedByProperty(): String {
        val loc = "l"
        class L(val loc: String) : V(loc) {
            constructor() : this(object : V(loc) {}.owner + "p")
        }
        return L().owner
    }

    fun shadowedByParameter(): String {
        val p = 1
        class M(p: Int, val q: String = object : V("$p") {}.owner)
        return M(3).q + p
    }

    fun shadowedLocalClass(): String {
        val loc = "c"
        class L(val loc: String) {
            constructor() : this(run { class X { fun f() = loc }; X().f() })
        }
        return L().loc
    }

    // A constructor parameter is nearer than a captured value of the same name in the header, and
    // a plain one in the initializers too.
    fun parameterBesideCapture(): String {
        val loc = "c"
        class P(loc: String) : V(loc) {
            val inferred = loc
            var assigned = ""
            init {
                assigned = loc
            }
            fun captured() = loc
        }
        class Q(val loc: String) : V(loc) {
            constructor() : this(loc + "q")
        }
        val p = P("p")
        return p.owner + p.inferred + p.assigned + p.captured() + Q().owner
    }

    inner class I : V(this@H.owner + object : V(this@H.owner) {}.owner)
}

open class C(val owner: String) {
    companion object
}

fun box(): String {
    val h = H()
    val result =
        listOf(
            h.lambda(),
            h.member(),
            h.companioned(),
            h.secondary(),
            h.default(),
            h.ownName(),
            h.I().owner,
            h.shadowedByProperty(),
            h.shadowedByParameter(),
            h.shadowedLocalClass(),
            h.parameterBesideCapture(),
        ).joinToString(" ")
    return if (result == "oo ok oo os od om oo lp 31 c pppccq") "OK" else result
}
