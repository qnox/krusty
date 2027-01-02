// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: kotlinc-wasm skips the null check on `t as (T & Any)` (KT-49422; upstream
// casts/castToDefinitelyNotNullType.kt ignores WASM_JS and WASM_WASI).

@Suppress("UNCHECKED_CAST")
fun <T> castUnbounded(t: T) = t as (T & Any)

@Suppress("UNCHECKED_CAST")
fun <T : CharSequence?> castNullableBound(t: T) = t as (T & Any)

fun <T> maybe(x: T, take: Boolean) = if (take) x!! else null

fun <T : Any> castNonNullBound(t: Any?) = t as T

@Suppress("UNCHECKED_CAST")
fun <T> castListOfDnn(x: Any?) = x as List<T & Any>

class Holder<T> {
    @Suppress("UNCHECKED_CAST")
    fun cast(t: T) = t as (T & Any)
}

fun expectNpe(block: () -> Unit): Boolean =
    try {
        block()
        false
    } catch (_: NullPointerException) {
        true
    }

fun box(): String {
    if (maybe("a", true) != "a" || maybe("a", false) != null) return "fail maybe"
    if (castUnbounded("ok") != "ok") return "fail 1"
    if (!expectNpe { castUnbounded<Any?>(null) }) return "fail 2"
    if (castNullableBound<CharSequence?>("cs") != "cs") return "fail 3"
    if (!expectNpe { castNullableBound<CharSequence?>(null) }) return "fail 4"
    if (castNonNullBound<String>("nn") != "nn") return "fail 5"
    if (!expectNpe { castNonNullBound<String>(null) }) return "fail 6"
    if (castListOfDnn<String>(listOf("x")) != listOf("x")) return "fail 7"
    if (!expectNpe { castListOfDnn<String>(null) }) return "fail 8"
    val holder = Holder<String?>()
    if (holder.cast("h") != "h") return "fail 9"
    if (!expectNpe { holder.cast(null) }) return "fail 10"
    return "OK"
}
