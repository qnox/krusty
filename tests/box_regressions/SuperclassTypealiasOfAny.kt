// A superclass written as a typealias of `Any` is still a declared supertype: kotlinc records `Any`
// abbreviated by the alias in the class metadata.
typealias Root = Any

interface Named {
    val name: String
}

class Plain : Root() {
    fun f() = 1
}

class WithInterface : Root(), Named {
    override val name: String = "named"
}

class Generic<T>(val value: T) : Root()

fun box(): String {
    if (Plain().f() != 1) return "FAIL f"
    if (WithInterface().name != "named") return "FAIL name"
    if (Generic("x").value != "x") return "FAIL value"
    return "OK"
}
