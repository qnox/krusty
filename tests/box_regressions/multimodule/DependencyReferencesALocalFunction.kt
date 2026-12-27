// A dependency function passes a reference to a function declared in its body, which reads a
// private property and a local value of the enclosing function. On Native the body is lowered from
// the library's KLIB, where the reference takes the values the local function captures.
// MODULE: lib
class Rule<T>(private val limits: List<Int>) {
    fun check(value: T, measure: (T) -> Int): Boolean {
        fun withinLimits(candidate: T): Boolean {
            val size = measure(candidate)
            for (limit in limits) {
                if (size > limit) return false
            }
            return true
        }
        return Applier(::withinLimits).apply(value)
    }
}

class Applier<T>(private val test: (T) -> Boolean) {
    fun apply(value: T): Boolean = test(value)
}

fun describe(offset: Int, values: List<Int>): List<String> {
    val prefix = "n"
    fun label(value: Int): String = prefix + (value + offset)
    return values.map(::label)
}

// MODULE: main(lib)
fun box(): String {
    val rule = Rule<String>(listOf(5, 3))
    if (!rule.check("ab") { it.length }) return "short"
    if (rule.check("abcd") { it.length }) return "long"
    val labels = describe(10, listOf(1, 2))
    return if (labels == listOf("n11", "n12")) "OK" else labels.toString()
}
