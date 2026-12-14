// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `@JvmOverloads` bridge statics on a Kotlin file facade exist only in JVM class
// files, and the classfile provider that reads them is JVM only.
// WITH_STDLIB
// Java-facing `@JvmOverloads` stubs on a library facade must not shadow the Kotlin metadata
// declaration or strip its default-argument contract across module boundaries.
// MODULE: dep
// FILE: Dep.kt
package dep

@JvmOverloads
fun makeTag(name: String, active: Boolean = false, count: Int = 1): String =
    "$name:$active:$count"

@JvmInline
value class Label(val raw: String)

@JvmOverloads
fun formatLabel(label: Label, suffix: String = "!"): String =
    "${label.raw}$suffix"

@JvmOverloads
@JvmName("buildItem")
fun createItem(key: String, weight: Int = 7): String =
    "$key=$weight"

// MODULE: main(dep)
// FILE: Main.kt
import dep.*

fun box(): String {
    val a = makeTag("a")
    if (a != "a:false:1") return "fail a: $a"
    val b = makeTag("b", true)
    if (b != "b:true:1") return "fail b: $b"
    val c = makeTag("c", count = 3)
    if (c != "c:false:3") return "fail c: $c"
    val l = formatLabel(Label("x"))
    if (l != "x!") return "fail l: $l"
    val item = createItem("k")
    if (item != "k=7") return "fail item: $item"
    return "OK"
}
