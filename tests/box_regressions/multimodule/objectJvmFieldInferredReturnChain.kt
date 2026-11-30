// TARGET_BACKEND: JVM_IR
// WITH_STDLIB
// PLATFORM-SPECIFIC: `kotlin.jvm.JvmField` exists only on the JVM; there the compiled object stores
// the property in a static field and the provider publishes it in the object's own namespace.
// A dependency object's `@JvmField` property, read through a declaration whose return type is
// inferred, chains into a member of its value.
// MODULE: lib
// FILE: Library.kt
package lib

class Label(val text: String) {
    fun upper(): String = text.uppercase()
}

object Labels {
    @JvmField
    val first = Label("first")

    @JvmField
    val count = 3

    @JvmField
    val make: (String) -> Label = { Label(it) }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Labels

fun firstText() = Labels.first.text

fun firstUpper() = Labels.first.upper().length

fun madeText() = Labels.make("made").text

fun madeUpper() = Labels.make("made").upper()

fun countText() = Labels.count.toString()

fun box(): String {
    if (firstText() != "first") return "fail text: ${firstText()}"
    if (firstUpper() != 5) return "fail upper: ${firstUpper()}"
    if (madeText() != "made") return "fail made text: ${madeText()}"
    if (madeUpper() != "MADE") return "fail made upper: ${madeUpper()}"
    if (countText() != "3") return "fail count: ${countText()}"
    return "OK"
}
