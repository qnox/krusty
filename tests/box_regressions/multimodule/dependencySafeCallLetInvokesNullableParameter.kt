// MODULE: lib
// FILE: Wrap.kt
package fixture.safecall

fun wrap(onDone: ((Int) -> Int)?): ((Int, String) -> Int)? =
    onDone?.let { { number, _ -> onDone(number) + 1 } }

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.safecall

fun box(): String {
    val wrapped = wrap { it * 2 } ?: return "missing"
    if (wrapped(5, "x") != 11) return "wrapped"
    if (wrap(null) != null) return "absent"
    return "OK"
}
