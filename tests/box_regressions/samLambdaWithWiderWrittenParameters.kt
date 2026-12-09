// A lambda converted to a SAM may write parameter types wider than the method's specialized ones.
// The conversion still implements the interface method specialized to the converted type:
// `Comparator<String> { a: CharSequence, b: CharSequence -> … }` is instantiated at
// `(String, String)`, not at the types the lambda writes.
fun interface Measure<T> { fun of(value: T): Int }

fun measureAll(measure: Measure<String>, values: List<String>): Int = values.sumOf { measure.of(it) }

// A type parameter with several bounds erases to its first bound, which the written parameter (the
// second bound) need not widen to: the instantiated slot keeps the implementation's own type.
interface Left
interface Right
class Both : Left, Right
fun interface Pair2<T> { fun of(first: T, second: T): Int }

fun <T> measureBothBounds(value: T): Int where T : Left, T : Right {
    val pair = Pair2<T> { a: Right, b: Right -> if (a === b) 1 else 0 }
    return pair.of(value, value)
}

fun box(): String {
    val byLength = Comparator<String> { a: CharSequence, b: CharSequence -> a.length - b.length }
    if (byLength.compare("aa", "b") <= 0) return "comparator"
    val expected: Comparator<String> = Comparator { a: CharSequence, b: CharSequence -> b.length - a.length }
    if (expected.compare("aa", "b") >= 0) return "expected"
    val measure = Measure<String> { value: CharSequence -> value.length }
    if (measure.of("four") != 4) return "measure"
    if (measureAll(Measure { value: CharSequence -> value.length + 1 }, listOf("a", "bb")) != 5) return "argument"
    if (measureBothBounds(Both()) != 1) return "bounds"
    return "OK"
}
