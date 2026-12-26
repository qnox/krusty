// MODULE: lib
// FILE: Library.kt
package fixtures

sealed interface Value {
    data class Text(val text: String) : Value
    data class Table(private val backing: Map<String, Value>) : Value, Map<String, Value> by backing
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.Value

fun requiredValue(table: Value.Table): Value = table["a"]!!

fun requiredAny(table: Value.Table): Any = table["a"]!!

fun requiredText(table: Value.Table): String = (table["a"]!! as Value.Text).text

fun requiredLength(table: Value.Table): Int = table["a"]!!.toString().length

fun box(): String {
    val table = Value.Table(mapOf("a" to Value.Text("x")))
    if (requiredValue(table) != Value.Text("x")) return "Fail value"
    if (requiredAny(table) != Value.Text("x")) return "Fail any"
    if (requiredText(table) != "x") return "Fail text"
    if (requiredLength(table) != "Text(text=x)".length) return "Fail length"
    try {
        requiredValue(Value.Table(mapOf()))
        return "Fail missing"
    } catch (e: Exception) {
        return "OK"
    }
}
