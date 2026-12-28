// A library body calls `hashCode`, `equals` and `toString` on a `KClass` parameter, the interface
// that declares them itself; the program passes class literals of its own classes.
// MODULE: lib
import kotlin.reflect.KClass

fun hashOf(type: KClass<*>): Int = type.hashCode()

fun same(type: KClass<*>, other: KClass<*>): Boolean = type == other

fun describe(type: KClass<*>): String = type.toString()

// MODULE: main(lib)
class Mine

class Other

fun box(): String {
    if (hashOf(Mine::class) != Mine::class.hashCode()) return "hash"
    if (!same(Mine::class, Mine::class)) return "same"
    if (same(Mine::class, Other::class)) return "different"
    if (describe(Mine::class) != Mine::class.toString()) return "describe: ${describe(Mine::class)}"
    return "OK"
}
