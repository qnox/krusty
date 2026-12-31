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
        ).joinToString(" ")
    return if (result == "oo ok oo os od om oo") "OK" else result
}
