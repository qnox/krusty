// WITH_STDLIB
// A cast to `Nothing?` lets only `null` through and a cast to `Nothing` lets nothing through,
// written directly or through a reified type parameter.
fun toNull(value: Any?): Any? = value as Nothing?

fun toNothing(value: Any?): Nothing = value as Nothing

inline fun <reified T> reified(value: Any?): T = value as T

inline fun <reified T> isOne(value: Any?): Boolean = value is T

fun outcome(block: () -> Any?): String =
    try {
        "value " + block()
    } catch (e: ClassCastException) {
        "cast"
    } catch (e: NullPointerException) {
        "null"
    }

fun box(): String {
    val one: Any? = 1
    val none: Any? = null
    val answers = listOf(
        outcome { toNull(one) },
        outcome { toNull(none) },
        outcome { toNothing(one) },
        outcome { reified<Nothing?>(one) },
        outcome { reified<Nothing?>(none) },
    )
    val expected = listOf("cast", "value null", "cast", "cast", "value null")
    if (answers != expected) return "casts: $answers"
    // kotlinc-wasm raises `ClassCastException` where the JVM and kotlinc-native raise
    // `NullPointerException` for `null as Nothing`.
    val nothing = outcome { toNothing(none) }
    if (nothing != "cast" && nothing != "null") return "null as Nothing: $nothing"
    if (one is Nothing? || none !is Nothing? || isOne<Nothing?>(one)) return "is Nothing?"
    return "OK"
}
