// MODULE: lib
// FILE: Library.kt
package fixtures

sealed interface Value {
    data class Text(val text: String) : Value
    data class Items(val items: List<Value>) : Value
    data class Table(private val backing: Map<String, Value>) : Value, Map<String, Value> by backing
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.Value

fun readAsAny(table: Value.Table): Any? = table["a"]

fun readAsValue(table: Value.Table): Value? = table["a"]

fun readAsTable(table: Value.Table): Any = table["t"] as Value.Table

fun readAsItems(table: Value.Table): Int = (table["i"] as Value.Items).items.size

fun readAsItemsOrNull(table: Value.Table): Value.Items? = table["i"] as? Value.Items

fun isItems(table: Value.Table): Boolean = table["i"] is Value.Items

fun sameAs(table: Value.Table, other: Any?): Boolean = table["a"] == other

fun box(): String {
    val inner = Value.Table(mapOf("a" to Value.Text("x")))
    val table = Value.Table(
        mapOf(
            "a" to Value.Text("x"),
            "t" to inner,
            "i" to Value.Items(listOf(Value.Text("1"), Value.Text("2"))),
        ),
    )
    if (readAsAny(table) != Value.Text("x")) return "Fail any"
    if (readAsValue(table) != Value.Text("x")) return "Fail value"
    if (readAsTable(table) != inner) return "Fail table"
    if (readAsItems(table) != 2) return "Fail items"
    if (readAsItemsOrNull(table)?.items?.size != 2) return "Fail items or null"
    if (!isItems(table)) return "Fail is"
    if (!sameAs(table, Value.Text("x"))) return "Fail same"
    return "OK"
}
