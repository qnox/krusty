// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `@JvmOverloads` exists only on the JVM (kotlinc rejects it outside common sources
// on Native and Wasm); verifies that Kotlin callers ignore a dependency's Java-only `@JvmOverloads`
// bytecode wrappers and resolve against the `@Metadata` declaration (`$default` bridge).
// MODULE: lib
// FILE: Lib.kt
package dep

import kotlin.jvm.JvmOverloads

class Element(val debugName: String, val tag: String?, val flag: Boolean)

@JvmOverloads
fun makeElement(
    debugName: String,
    tag: String? = null,
    extra: Any? = null,
    flag: Boolean = false,
): Element = Element("$debugName:$extra", tag, flag)

fun sibling(a: String): String = "one:$a"

@JvmOverloads
fun sibling(a: String, b: Int, c: Int = 7): String = "three:$a:$b:$c"

@JvmOverloads
fun String.decorate(prefix: String = "[", suffix: String = "]"): String = "$prefix$this$suffix"

// MODULE: main(lib)
// FILE: Main.kt
import dep.*

fun box(): String {
    val e1 = makeElement("A")
    if (e1.debugName != "A:null" || e1.tag != null || e1.flag) return "fail e1"
    val e2 = makeElement("B", "t")
    if (e2.debugName != "B:null" || e2.tag != "t" || e2.flag) return "fail e2"
    val e3 = makeElement("C", flag = true)
    if (e3.debugName != "C:null" || e3.tag != null || !e3.flag) return "fail e3"
    val s1 = sibling("x")
    if (s1 != "one:x") return "fail s1: $s1"
    val s2 = sibling("y", 2)
    if (s2 != "three:y:2:7") return "fail s2: $s2"
    val d1 = "hi".decorate()
    if (d1 != "[hi]") return "fail d1: $d1"
    val d2 = "hi".decorate("<")
    if (d2 != "<hi]") return "fail d2: $d2"
    return "OK"
}
