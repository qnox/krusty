// MODULE: lib
// FILE: Pick.kt
package fixture.blockvalue

fun pick(current: String?, count: Int): String =
    when {
        current == null -> "none"
        else -> if (count > 0) "many" else { current }
    }

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.blockvalue

fun box(): String {
    if (pick(null, 1) != "none") return "absent"
    if (pick("a", 1) != "many") return "many"
    if (pick("a", 0) != "a") return "current"
    return "OK"
}
