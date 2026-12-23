// The runtime contract: the narrowed receiver really holds the value the chain proved present.
// FILE: Use.kt
class Item(val name: String)
fun pick(a: Item?): String {
  val n = a?.name
  return n?.let { "${a.name}=$it" } ?: "none"
}
fun box(): String {
  val present = pick(Item("x"))
  val absent = pick(null)
  return if (present == "x=x" && absent == "none") "OK" else "$present/$absent"
}
