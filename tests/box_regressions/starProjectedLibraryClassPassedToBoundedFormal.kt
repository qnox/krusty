// A library value typed `KClass<*>` is passed where `fun <T : Any> f(KClass<T>)` is expected. The
// star reads as the star of `KClass`'s declared bound, `Any`, so the call captures it as a
// non-null `T` rather than rejecting `Any?` against the formal's `Any` bound.
// MODULE: lib
import kotlin.reflect.KClass

class Qualifier(val type: KClass<*>) {
    fun current(): KClass<*> = type
}

fun libraryType(): KClass<*> = String::class

// MODULE: main(lib)
import kotlin.reflect.KClass

object Mocks {
    inline fun <reified T : Any> make(): T = throw UnsupportedOperationException()

    fun <T : Any> make(kClass: KClass<T>): String = kClass.simpleName ?: "?"
}

fun box(): String {
    val qualifier = Qualifier(Int::class)
    val property = Mocks.make(qualifier.type)
    val method = Mocks.make(qualifier.current())
    val function = Mocks.make(libraryType())
    return if (property == "Int" && method == "Int" && function == "String") "OK" else "$property $method $function"
}
