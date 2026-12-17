import kotlin.reflect.KClass

open class Base(val tag: String)
class Sub : Base("sub")

fun defaulted(
    a: Any =
        1,
    b: String? =
        "hi",
    c: Base =
        Sub(),
    d: KClass<*> =
        Sub::class,
    e: String? =
        null,
): String = "$a:$b:${c.tag}:${d == Sub::class}:$e"

class Holder(
    val a: Any =
        1,
    val d: KClass<*> =
        Sub::class,
    val e: String? =
        null,
)

annotation class Tagged(
    val kClass: KClass<*> =
        Sub::class,
    val s: String =
        "ok",
)

fun box(): String {
    if (defaulted() != "1:hi:sub:true:null") return "Fail fun"
    val holder = Holder()
    if (holder.a != 1 || holder.d != Sub::class || holder.e != null) return "Fail class"
    val tagged = Tagged()
    if (tagged.kClass != Sub::class || tagged.s != "ok") return "Fail annotation"
    return "OK"
}
