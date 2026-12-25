// A library function passes a star-projected `KClass<*>` to a constructor whose class applies a
// type parameter bounded by `Any` to it, as kotlinx.serialization's `polymorphicIfInterface` passes
// its receiver to `PolymorphicSerializer`: the call captures the star at the parameter's bound.
// On Native and Wasm the library body is lowered from its KLIB.
// MODULE: lib
import kotlin.reflect.KClass

class Holder<T : Any>(val type: KClass<T>)

fun hold(type: KClass<*>): Holder<out Any> = Holder(type)

// MODULE: main(lib)
import kotlin.reflect.KClass

fun box(): String {
    val held: KClass<*> = hold(String::class).type
    return if (held == String::class) "OK" else "FAIL"
}
