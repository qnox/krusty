// A dependency body that passes a star-projected class value to a generic constructor
// (`Named(k)` with `k: KClass<*>`, the argument captured as `Any`) runs on every lane: the producer
// writes the argument uncast, and every class argument has one representation.
// MODULE: lib
import kotlin.reflect.KClass

class Named<T : Any>(private val baseClass: KClass<T>) {
    fun label(): String? = baseClass.simpleName
}

fun nameOf(k: KClass<*>): String? = Named(k).label()

// MODULE: main(lib)
fun box(): String {
    if (nameOf(String::class) != "String") return "FAIL ${nameOf(String::class)}"
    return "OK"
}
