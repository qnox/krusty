// MODULE: lib
// FILE: Library.kt
package fixtures

class Holder<E>(val value: E) {
    fun orElse(other: E): E = if (value == null) other else value

    fun describe(): String {
        if (value != null) return value.toString()
        return "none"
    }
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.Holder

fun box(): String {
    val present = Holder("O").orElse("x")
    val absent = Holder<String?>(null).orElse("K")
    if (Holder<String?>(null).describe() != "none") return "Fail none"
    if (Holder(1).describe() != "1") return "Fail one"
    return present + absent
}
