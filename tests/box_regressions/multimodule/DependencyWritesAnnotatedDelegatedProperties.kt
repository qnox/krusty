// A library whose delegated member properties carry annotations on the property and on its getter,
// read by a program linked against its KLIB.
// MODULE: lib
// FILE: Annotated.kt
package fixture

class Annotated {
    @Suppress("UNUSED_VARIABLE")
    @get:Suppress("UNUSED_PARAMETER")
    val size: Int by lazy { 6 }

    @get:Deprecated("kept for the program")
    val label: String by lazy { "label" }
}

// MODULE: main(lib)
// FILE: main.kt
import fixture.Annotated

fun box(): String {
    val annotated = Annotated()
    if (annotated.size != 6) return "size ${annotated.size}"
    @Suppress("DEPRECATION")
    if (annotated.label != "label") return "label ${annotated.label}"
    return "OK"
}
