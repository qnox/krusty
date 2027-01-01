// A reified inline function's `T::class` becomes a class literal of the call site's argument,
// which kotlinc maps like any type the caller names: the caller lists a nested argument
// in its `InnerClasses` table even though only the copied body mentions it.
// MODULE: lib
import kotlin.reflect.KClass

interface Ser<T>

class Registry {
    var registered: String = ""

    fun <T : Any> register(type: KClass<T>, serializer: Ser<T>) {
        registered = type.simpleName ?: ""
    }
}

inline fun <reified T : Any> Registry.register(serializer: Ser<T>) = register(T::class, serializer)

sealed class Value {
    class Entry : Value()
}

object EntrySer : Ser<Value.Entry>

// MODULE: main(lib)
fun box(): String {
    val registry = Registry()
    registry.apply {
        register(EntrySer)
    }
    return if (registry.registered == "Entry") "OK" else "Fail: ${registry.registered}"
}
