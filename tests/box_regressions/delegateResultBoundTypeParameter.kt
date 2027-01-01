// A type parameter that only the result mentions is solved from its bound once the bound's own
// variable is: `Map.getValue` declares `<V, V1 : V>` and returns `V1`.
import kotlin.reflect.KProperty

class Box<V>(val v: V)

@Suppress("UNCHECKED_CAST")
fun <V, V1 : V> pick(box: Box<V>): V1 = box.v as V1

@Suppress("UNCHECKED_CAST")
fun <V, V1 : V, V2 : V1> pickTwice(box: Box<V>): V2 = box.v as V2

fun <E, T : List<E>> wrap(element: E): T? = null

@Suppress("UNCHECKED_CAST")
operator fun <V, V1 : V> Box<V>.getValue(owner: Any?, property: KProperty<*>): V1 = v as V1

val top by mapOf("top" to "t")

class C {
    val member by mapOf("member" to "m")
    val own by Box("o")

    fun read(): String = member + own
}

fun box(): String {
    val local by mapOf("local" to "l")
    val first = pick(Box("p"))
    val second = pickTwice(Box("q"))
    val wrapped = wrap("w")
    val elements: List<String>? = wrapped
    val result = top + C().read() + local + first + second + (elements?.size ?: 0)
    return if (result == "tmolpq0") "OK" else result
}
