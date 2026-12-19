// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: it reads JDK classes that the other targets' reference compilers reject.
import kotlin.reflect.KClass
annotation class Mark(val k: KClass<*>, val ks: Array<KClass<*>>)
enum class E { A }
annotation class EnumMark(val e: E, val k: KClass<*>)
fun box(): String {
val a = Mark(Int::class, arrayOf(String::class, Int::class))
val b = Mark(Integer::class, arrayOf(String::class, Int::class))
if (a != b) return "not-equal"
if (a.hashCode() == b.hashCode()) return "hash-same"
if (a.k != Int::class || a.k != Integer::class) return "read-k"
if (a.ks[0] != String::class) return "read-ks"
val reordered = Mark(Int::class, arrayOf(Int::class, String::class))
if (a == reordered) return "order"
val tagged = EnumMark(E.A, String::class)
if (tagged.e != E.A || tagged.k != String::class) return "enum"
if (!tagged.toString().contains("EnumMark(")) return "tostring"
return "OK"
}
