// An expected `Box<out List<CharSequence>>` only bounds the variable of `Box<List<T>>` from above
// (`T <: CharSequence`): the argument still decides it, so `T` is `String`, not `CharSequence`.
class Box<out V>(val value: V, val name: String)

inline fun <reified T> make(a: T): Box<List<T>> = Box(listOf(a), T::class.simpleName!!)

fun box(): String {
    val x: Box<out List<CharSequence>> = make("a")
    return if (x.name == "String") "OK" else x.name
}
