// A fixed-arity overload and its vararg twin (`remember { }` against `remember(vararg keys) { }`)
// both accept a lone trailing lambda; the fixed-arity one wins. The call sits in an expression
// body, so its declaration's result is inferred from the selection, and the twin that is not
// selected must not make the lambda's result type unknown.
interface Source
class Plain : Source {
    val name = "Plain"
}

fun <T> remember(calculation: () -> T): String = "fixed"
fun <T> remember(vararg keys: Any?, calculation: () -> T): String = "vararg"

fun <T> value(calculation: () -> T): T = calculation()
fun <T> value(vararg keys: Any?, calculation: () -> T): T = calculation()

fun lone() = remember { Plain() }
fun keyed() = remember(1, 2) { Plain() }
fun produced() = value { Plain() }

fun box(): String {
    val results = listOf(lone(), keyed(), produced().name)
    return if (results == listOf("fixed", "vararg", "Plain")) "OK" else "fail: $results"
}
