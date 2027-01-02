// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: java.util.concurrent.ConcurrentMap and ConcurrentHashMap are JVM classes; their type arguments are platform types.
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentMap

fun <K, V> ConcurrentMap<K, V>.pick(key: K): String = "concurrent:" + key
fun <K, V> MutableMap<K, V>.pick(key: K): Int = 1

private val map = ConcurrentHashMap<String, Int>()

// The more specific `ConcurrentMap` extension wins in the declared and the inferred type alike.
private val property = map.pick("p")
private fun inferred(key: String) = map.pick(key)

fun box(): String {
    val viaProperty: String = property
    val viaInferred: String = inferred("i")
    if (viaProperty != "concurrent:p" || viaInferred != "concurrent:i") return "FAIL"
    return "OK"
}
