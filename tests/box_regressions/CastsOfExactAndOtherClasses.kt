// WITH_STDLIB
// `as`, `is` and `!!` against an object of exactly the named class, of a subclass of it, of another
// class, and `null`, each inside and outside a `try`.
open class Base
class Derived : Base()
class Other

fun isBase(value: Any?): Boolean = value is Base
fun isBaseOrNull(value: Any?): Boolean = value is Base?
fun isNotInt(value: Any?): Boolean = value !is Int
fun asBase(value: Any?): Base = value as Base
fun asBaseOrNull(value: Any?): Base? = value as Base?
fun asInt(value: Any?): Int = value as Int
fun asString(value: Any?): String = value as String
fun <T : Any> present(value: T?): T = value!!

fun failure(block: () -> Unit): String =
    try {
        block()
        "none"
    } catch (e: NullPointerException) {
        "null"
    } catch (e: ClassCastException) {
        "cast"
    }

// kotlinc-wasm raises `ClassCastException` where the JVM and kotlinc-native raise
// `NullPointerException` for `null as T`, so a cast of `null` asks only that it fails.
fun box(): String {
    val base = Base()
    val derived = Derived()
    val checks = listOf(isBase(base), isBase(derived), isBase(Other()), isBase(null))
    if (checks != listOf(true, true, false, false)) return "is Base: $checks"
    val nullable = listOf(isBaseOrNull(base), isBaseOrNull(derived), isBaseOrNull(Other()), isBaseOrNull(null))
    if (nullable != listOf(true, true, false, true)) return "is Base?: $nullable"
    if (isNotInt(1) || !isNotInt("1") || !isNotInt(null)) return "!is Int"

    if (asBase(base) !== base || asBase(derived) !== derived) return "as Base changed the object"
    if (asBaseOrNull(derived) !== derived || asBaseOrNull(null) != null) return "as Base? changed the value"
    if (asInt(7) + asString("ab").length != 9) return "as Int or as String changed the value"
    if (present(base) !== base || present("a") != "a") return "!! changed the value"

    val failures = listOf(
        failure { asBase(Other()) },
        failure { asBaseOrNull("a") },
        failure { asInt("a") },
        failure { asString(1) },
        failure { present<Base>(null) },
    )
    if (failures != listOf("cast", "cast", "cast", "cast", "null")) return "failures: $failures"
    if (failure { asBase(null) } == "none" || failure { asInt(null) } == "none") return "a cast of null passed"
    return "OK"
}
