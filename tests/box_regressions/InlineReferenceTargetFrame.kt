fun mk(): MutableMap<String, Int> = HashMap()
inline fun mki(): MutableMap<String, Int> = HashMap()

class Registry {
    private val m = HashMap<String, MutableMap<String, Int>>()
    fun viaPlain(k: String) { m.getOrPut(k, ::mk)["b"] = 2 }
    fun viaInline(k: String) { m.getOrPut(k, ::mki)["b"] = 2 }
    fun viaLibrary(k: String) { m.getOrPut(k, ::mutableMapOf)["b"] = 2 }
    fun total(): Int = m.values.sumOf { it.values.sum() }
}

fun box(): String {
    val r = Registry()
    r.viaPlain("a")
    r.viaInline("b")
    r.viaLibrary("c")
    return if (r.total() == 6) "OK" else "fail ${r.total()}"
}
