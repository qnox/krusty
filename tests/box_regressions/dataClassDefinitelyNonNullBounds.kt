interface Marker

interface Action {
    fun run()
}

class Mark : Marker

class Both : CharSequence, Action {
    override val length: Int get() = 2

    override fun get(index: Int): Char = 'a'

    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = this

    override fun run() {}
}

data class DnnProperty<T>(val data: T & Any)

data class DnnBound<T, U : T & Any>(val x: U, val y: T & Any)

data class DnnExplicitBound<T : CharSequence?, U : T & Any, V : U>(val x: U, val y: V, val z: T & Any)

data class DnnMultiBound<T>(val x: T & Any) where T : CharSequence?, T : Action?

data class NonNullFirst<T>(val x: T) where T : Marker, T : Any?

data class NonNullSecond<T>(val x: T) where T : Any?, T : Marker

data class NullableBoth<T>(val x: T) where T : Marker?, T : Any?

fun <T, U : T & Any> idDnn(x: U): U = x

fun <T : CharSequence?, U : T & Any> idDnnBound(x: U): U = x

fun text(value: String): String = value

fun box(): String {
    val property = DnnProperty("a")
    if (property.copy("b").data != "b" || property.hashCode() != "a".hashCode()) return "Fail property"
    if (property != DnnProperty("a")) return "Fail property equals"

    val bound = DnnBound<String?, String>("x", "y")
    if (bound.copy(x = "z").x != "z" || bound != DnnBound<String?, String>("x", "y")) return "Fail bound"
    if (bound.hashCode() != DnnBound<String?, String>("x", "y").hashCode()) return "Fail bound hash"

    val explicit = DnnExplicitBound<String?, String, String>(text("x"), text("y"), text("z"))
    if (explicit.copy().z != "z" || explicit != DnnExplicitBound<String?, String, String>(text("x"), text("y"), text("z"))) {
        return "Fail explicit"
    }

    val run = Both()
    val multi = DnnMultiBound<Both?>(run)
    if (multi.copy().x !== run || multi.hashCode() != run.hashCode()) return "Fail multi"

    val mark = Mark()
    val first = NonNullFirst(mark)
    val second = NonNullSecond(mark)
    if (first.copy().x !== mark || second.copy().x !== mark) return "Fail copy"
    if (first.hashCode() != mark.hashCode() || second.hashCode() != mark.hashCode()) return "Fail hash"
    if (first != NonNullFirst(mark) || second != NonNullSecond(mark)) return "Fail equals"

    val both = NullableBoth<Marker?>(null)
    if (both.hashCode() != 0 || both.copy(null) != both) return "Fail nullable"

    if (idDnn<String?, String>("a") != "a" || idDnnBound<String?, String>("b") != "b") return "Fail id"
    return "OK"
}
