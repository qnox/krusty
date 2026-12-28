// An anonymous object's construction site builds the superclass vararg array, whatever its
// contributions are, and forwards it as one constructor parameter.
open class Words(val label: String, vararg val words: String) {
    fun joined(): String {
        var result = label
        for (word in words) result += word
        return result
    }
}

open class IntWords(vararg val values: Int)

open class Actions(vararg val actions: () -> String)

var trace = ""

fun step(value: String): String {
    trace += value
    return value
}

fun box(): String {
    val literals = object : Words("a", "b", "c") {}
    if (literals.joined() != "abc") return "literals ${literals.joined()}"

    val local = "l"
    val mixed = object : Words(step("x"), local, step("y"), "z") {}
    if (mixed.joined() != "xlyz" || trace != "xy") return "mixed ${mixed.joined()} $trace"

    val none = object : Words("e") {}
    if (none.joined() != "e") return "none ${none.joined()}"

    var seen = ""
    fun mark(value: String): String {
        seen += value
        return value
    }
    val marked = object : Words(mark("m"), mark("n"), mark("o")) {}
    if (marked.joined() != "mno" || seen != "mno") return "marked ${marked.joined()} $seen"

    val array = arrayOf("p", "q")
    val spread = object : Words("s", *array, "r") {}
    array[0] = "changed"
    if (spread.joined() != "spqr") return "spread ${spread.joined()}"

    val named = object : Words(label = "n", words = arrayOf("m")) {}
    if (named.joined() != "nm") return "named ${named.joined()}"

    val ints = intArrayOf(1, 2)
    val intsNamed = object : IntWords(values = ints) {}
    ints[0] = 9
    if (intsNamed.values[0] != 1) return "intsNamed ${intsNamed.values[0]}"

    val captured = "K"
    val lambdas = object : Actions({ "O" }, { captured }) {}
    val result = lambdas.actions[0]() + lambdas.actions[1]()
    return result
}
