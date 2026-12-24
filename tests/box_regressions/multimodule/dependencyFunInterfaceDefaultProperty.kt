// WITH_STDLIB
// A lambda converted to a fun interface a dependency declares inherits the dependency's concrete
// property: its getter and setter answer through the dependency's own default bodies, whether the
// library or the consumer reads them.
// MODULE: lib
// FILE: Library.kt
package fixture

interface Named {
    val tag: String get() = "tag"
}

fun interface Labeled : Named {
    fun run(): String
    val label: String get() = run() + "!"
}

fun readLabel(labeled: Labeled): String = labeled.label

fun readTag(labeled: Labeled): String = labeled.tag

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val labeled = Labeled { "OK" }
    if (readLabel(labeled) != "OK!") return "FAIL library label: " + readLabel(labeled)
    if (labeled.label != "OK!") return "FAIL consumer label: " + labeled.label
    if (readTag(labeled) != "tag") return "FAIL inherited tag: " + readTag(labeled)
    return "OK"
}
