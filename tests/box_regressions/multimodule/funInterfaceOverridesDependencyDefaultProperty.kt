// WITH_STDLIB
// A fun interface of the consumer that overrides a dependency interface's concrete property needs
// no default of the dependency: the converted object answers the property with the override.
// MODULE: lib
// FILE: Library.kt
package fixture

interface Base {
    val label: String get() = "base"
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun interface Labeled : Base {
    override val label: String get() = run() + "!"
    fun run(): String
}

fun box(): String {
    val labeled = Labeled { "OK" }
    if (labeled.label != "OK!") return "FAIL " + labeled.label
    return "OK"
}
