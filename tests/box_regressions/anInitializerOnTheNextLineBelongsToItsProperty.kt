// FILE: Main.kt
package repro
object Spec {
val mapped: Map<String, Int>
= mapOf("x" to 1)
val plain: String = "s"
}
class Holder {
val items: List<Int>
= listOf(1, 2)
}
val topLevel: String
= "top"
fun box(): String {
val local: Int
= 7
if (Spec.mapped["x"] != 1) return "fail object"
if (Spec.plain != "s") return "fail sibling"
if (Holder().items.size != 2) return "fail class"
if (topLevel != "top") return "fail top level"
if (local != 7) return "fail local"
return "OK"
}
