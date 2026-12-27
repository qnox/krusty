// MODULE: lib
package lib.sub

typealias Done = Unit
typealias Total<A> = Pair<A, A>

fun finish(block: () -> Unit): Done = block()
fun <A> total(value: A): Total<A> = Pair(value, value)

// MODULE: main(lib)
// Each inferred result is reached through a call written with its package, whose declaration
// spelled its result through a typealias: kotlinc records that alias as the result's abbreviation
// in `@Metadata`, as it does for the same call through an import.
class Results {
    fun done() = lib.sub.finish { }
    fun total() = lib.sub.total("O")
    val property = lib.sub.finish { }
}

fun box(): String {
    val results = Results()
    results.done()
    if (results.property != Unit) return "fail property"
    return results.total().first + "K"
}
