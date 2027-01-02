// WITH_STDLIB
// The block's receiver is `Scope<T>` while `T` is still being inferred, so the extension named like
// the constructor does not fit on the first try. Its error must not outlive the block's final check.
import kotlin.reflect.KClass

interface Msg

class Ser<T : Any>(
    val forClass: KClass<T>,
    val name: String,
    val supers: Array<out KClass<in T>>,
    val contextual: Boolean = supers.isEmpty(),
) {
    companion object {
        inline fun <T : Msg> scoped(vararg supers: KClass<in T>, block: Scope<T>.() -> Unit) {
            Scope(supers).block()
        }
    }
}

class Scope<T : Msg>(val supers: Array<out KClass<in T>>)

fun <T : Msg> Scope<in T>.Ser(forClass: KClass<T>, name: String, contextual: Boolean = true): Ser<T> =
    Ser(forClass, name, supers, contextual)

class M : Msg

class Collector {
    var names = ""

    fun add(text: String) {
        names += text
    }

    fun <T : Any> add(serializer: Ser<T>) {
        names += serializer.name
    }

    fun collect(kind: KClass<M>): String {
        Ser.scoped(Msg::class) {
            add(Ser(M::class, "O"))
            add(Ser(kind, "K"))
        }
        return names
    }
}

fun box(): String = Collector().collect(M::class)
