// WITH_STDLIB
import kotlin.reflect.typeOf

inline fun <reified T> describe(value: T): String = typeOf<T>().toString()

// An intersection nested in an inferred reified argument is approximated by the declared variance
// of the classifier holding it, so the inline body can realize `typeOf` for it. The spelling of the
// approximation is the backend's (`Any` on the JVM, the common supertype on Native).
fun box(): String {
    val list = describe(listOf(1, "x"))
    if (!list.contains("List")) return "fail list: " + list
    val map = describe(mapOf("id" to 1, "title" to "Hello"))
    if (!map.contains("Map")) return "fail map: " + map
    val set = describe(setOf(1, "x"))
    if (!set.contains("Set")) return "fail set: " + set
    return "OK"
}
