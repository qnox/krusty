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

fun box(): String {
    val table = Value.Table(mapOf("a" to Value.Text("x")))
    if (table.size != 1) return "Fail size ${table.size}"
    val g: Map<String, Value> = table
    if (g["a"] == null) return "Fail viaMap null"
    if (g["a"] != Value.Text("x")) return "Fail viaMap ${g["a"]}"
    val r1: Any? = table.get("a")
    val r2: Any? = table.containsKey("a")
    val r3: Any? = table.values.size
    val all = "r1=$r1 r2=$r2 r3=$r3 idx=${table["a"]}"
    if (all != "r1=Text(text=x) r2=true r3=1 idx=Text(text=x)") return all
    if (table["a"] != Value.Text("x")) return "Fail any ${table["a"]}"
    return "OK"
}
