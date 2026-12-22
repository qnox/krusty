// FILE: Model.kt
package model
class W {
    fun pick(a: Int, b: String): String = "first"
    fun pick(a: Boolean, b: Long): String = "second"
}
// FILE: Extension.kt
package extensions
import model.W
fun W.pick(a: String, b: Int): String = "extension" + a + b
// FILE: Main.kt
import extensions.pick
import model.W
fun box(): String {
    val receiver: W? = W()
    val result = receiver?.pick(b = 1, a = "A") ?: "none"
    return if (result == "extensionA1") "OK" else result
}
