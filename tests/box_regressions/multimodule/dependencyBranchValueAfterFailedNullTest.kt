// MODULE: lib
// FILE: Branches.kt
package fixture.branchvalue

fun viaIf(current: String?): String = if (current == null) "none" else current

fun viaWhen(current: String?, count: Int): String =
    when {
        current == null -> "none"
        count > 0 -> "many"
        else -> current
    }

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.branchvalue

fun box(): String {
    if (viaIf(null) != "none") return "if absent"
    if (viaIf("a") != "a") return "if present"
    if (viaWhen(null, 1) != "none") return "when absent"
    if (viaWhen("a", 1) != "many") return "when many"
    if (viaWhen("a", 0) != "a") return "when present"
    return "OK"
}
