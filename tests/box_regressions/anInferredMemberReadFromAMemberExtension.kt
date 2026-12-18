// An inferred member read from inside a member EXTENSION of the same class.
// 
// Every read through a receiver funnels through one member lookup, and that lookup consults the
// symbol table, which holds the marker while the member's own type is being determined. Asking
// there answers the bare-name, implicit-receiver and narrowed-`this` spellings alike. Without it
// the extension's own return settled to `Unit`.
// 
// A marker operand is also not a type mismatch: `Int + <not determined>` is a declaration still
// being determined, and reporting it names a placeholder the source never wrote.

class Counter {
  var step = 5
  val base = 10.toLong()
  fun Long.scaled() = this.toInt() + step
  fun run() = base.scaled()
}
fun box(): String = if (Counter().run() == 15) "OK" else "FAIL"
