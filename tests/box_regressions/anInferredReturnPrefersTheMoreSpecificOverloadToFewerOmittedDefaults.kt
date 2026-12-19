fun f(a: Int = 0, b: Long = 0, x: String): String = "O"
fun f(c: Boolean = false, x: Any): String = "f"
fun g(a: Int = 0, x: String = ""): String = "K"
fun g(x: Any = 1): String = "g"
fun h(a: Int = 0, b: Int = 0, x: String?): String = ""
fun h(x: Any?): String = "h"
fun n() = f(x = "") + g(x = "") + h(x = null)
fun m(): String = h(x = null)
fun box(): String = n() + m()
