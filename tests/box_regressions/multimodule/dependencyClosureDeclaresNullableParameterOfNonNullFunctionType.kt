// MODULE: lib
// FILE: Length.kt
package fixture.widenedparameter

fun lengthOf(text: String): Int {
    val measure: (String) -> Int = { value: String? -> value!!.length }
    return measure(text)
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.widenedparameter

fun box(): String {
    if (lengthOf("") != 0) return "empty"
    if (lengthOf("abc") != 3) return "three"
    return "OK"
}
