// An entry's member extensions are reached as any class's are: from an inferred result, through an
// implicit receiver, and from a lambda inlined into the member.

interface Probe {
    fun inferred(): String
    fun throughReceiver(): Any
    fun fromLambda(): Int
    fun privately(): String
}

enum class En : Probe {
    E1 {
        val String.foo: String get() = this + "p"
        fun String.foo(): String = this + "f"
        fun Int.trp(): Int = 1
        val Int.dbl: Int get() = 2
        private fun own(): String = "own"

        override fun inferred() = "x".foo + "x".foo()
        override fun throughReceiver(): Any = with(3) { trp() + dbl }
        override fun fromLambda(): Int = run { 5.trp() }
        override fun privately(): String = run { own() }
    }
}

fun box(): String {
    val entry: Probe = En.E1
    if (entry.inferred() != "xpxf") return "Fail 1: ${entry.inferred()}"
    if (entry.throughReceiver() != 3) return "Fail 2"
    if (entry.fromLambda() != 1) return "Fail 3"
    if (entry.privately() != "own") return "Fail 4"
    return "OK"
}
