open class Plain private constructor(val x: Int, val y: String) {
    private constructor(y: String) : this(1, y)
    private constructor(z: Long, w: String = "w") : this(1, w)

    fun own() = Plain("own")
    fun anon() = object { fun make() = Plain(5L) }.make()

    class Sub : Plain("sub")
    class Sub2 : Plain(3, "s2")

    companion object {
        fun make() = Plain(7L, "c")
        fun other() = Plain("c2")
    }
}

class Defaults private constructor(val a: Int = 1, val b: String = "b") {
    companion object {
        fun make() = Defaults()
        fun given() = Defaults(2, "c")
    }
}

fun box(): String {
    val p = Plain.make()
    if (p.y != "c") return "make"
    if (p.own().y != "own") return "own"
    if (p.anon().y != "w") return "anon"
    if (Plain.other().y != "c2") return "other"
    if (Plain.Sub().y != "sub") return "sub"
    if (Plain.Sub2().y != "s2") return "sub2"
    if (Defaults.make().b != "b") return "defaults"
    return if (Defaults.given().b == "c") "OK" else "given"
}
