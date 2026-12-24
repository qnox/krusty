// FILE: Model.kt
package model
class Outer { class Nested(val value: String) }
// FILE: Main.kt
import model.Outer
fun box(): String = Outer.Nested("OK").value
