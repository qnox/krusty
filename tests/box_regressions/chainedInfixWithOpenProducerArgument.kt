interface Phase<I, O> {
    fun run(input: I): O
}

class Parse : Phase<String, Int> {
    override fun run(input: String): Int = input.length
}

// The producer is a `Phase<T, T>`: its one variable is fixed by the input `Int` the phase before it
// produces, and then fixes the output of the whole step.
class Identity<T> : Phase<T, T> {
    override fun run(input: T): T = input
}

class Twice : Phase<Int, Int> {
    override fun run(input: Int): Int = input * 2
}

infix fun <I, M, O> Phase<I, M>.then(next: Phase<M, O>): Phase<I, O> {
    val first = this
    return object : Phase<I, O> {
        override fun run(input: I): O = next.run(first.run(input))
    }
}

fun box(): String {
    val single = Parse() then Identity()
    val chained = Parse() then Identity() then Twice() then Identity()
    if (single.run("abc") != 3) return "single"
    val result: Int = chained.run("abcd")
    if (result != 8) return "chained: $result"
    return "OK"
}
