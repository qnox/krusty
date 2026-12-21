interface ErasedTarget<T> {
    fun g(x: String = "default"): String
    fun h(x: T): T
}

open class ErasedBase<T> {
    open fun g(x: T): T = x
    open fun h(x: String): String = x
}

class ErasedDiamond : ErasedBase<String>(), ErasedTarget<String>

fun box(): String {
    val target: ErasedTarget<String> = ErasedDiamond()
    val g = target.g() + ":" + target.g("ok")
    val h = target.h("val")
    return if (g == "default:ok" && h == "val") "OK" else "$g/$h"
}
