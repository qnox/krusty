// A library that declares an annotation class and applies it, read by a program linked against its
// KLIB.
// MODULE: lib
// FILE: Marks.kt
package fixture

@Target(AnnotationTarget.FUNCTION, AnnotationTarget.PROPERTY, AnnotationTarget.CLASS)
@Retention(AnnotationRetention.RUNTIME)
annotation class Mark(val name: String, val count: Int = 1)

@Mark("function")
fun marked(): String = "marked"

@Mark("counted", count = 3)
fun counted(): String = "counted"

@Mark("class")
class Holder(@Mark("property") val size: Int)

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (marked() != "marked") return "marked"
    if (counted() != "counted") return "counted"
    if (Holder(2).size != 2) return "size"
    return "OK"
}
