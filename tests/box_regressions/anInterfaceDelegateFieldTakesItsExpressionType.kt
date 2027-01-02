// WITH_STDLIB

interface I {
    fun f(): String
}

open class Named(private val name: String) : I {
    override fun f() = name
}

fun make() = Named("m")

val present: Named? = Named("a")

class Constructed : I by Named("c")
class Called : I by make()
class Asserted : I by present!!

fun box(): String {
    val answer = Constructed().f() + Called().f() + Asserted().f()
    return if (answer == "cma") "OK" else answer
}
