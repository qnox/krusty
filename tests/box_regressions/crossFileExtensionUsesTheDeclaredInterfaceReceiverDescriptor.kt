// FILE: Extensions.kt
interface I
fun I.tag(): String = "OK"
// FILE: Main.kt
class C : I
fun box(): String = C().tag()
