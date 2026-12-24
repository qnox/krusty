// Same-file generic calls inside a library's bodies keep their checked type arguments for top-level
// and member callees, with defaults and across inline boundaries.
// MODULE: lib
// FILE: LocalGenerics.kt
package fixture

fun <T> identityValue(value: T): T = value

fun <A, B> makePair(first: A, second: B): Pair<A, B> = first to second

fun <T> pick(first: T, second: T = first): T = second

class Holder {
    fun <R> apply(value: Int, block: (Int) -> R): R = block(value)

    fun <T> choose(first: T, fallback: T = first): T = fallback
}

fun topLevelDirect(): String = identityValue<String>("a") + ":" + identityValue(2)

fun <T> topLevelForward(value: T): Pair<T, String> = makePair(identityValue(value), "ok")

fun topLevelDefault(): Int = pick(9)

fun memberDefault(): String = Holder().choose("def")

inline fun <reified T, R> Holder.mapped(value: Any, crossinline block: (T) -> R): R =
    apply(4) { block(value as T) }

inline fun forwardViaInline(value: String): String = identityValue(value)

inline fun <T> forwardGeneric(value: T): T = identityValue(value)

inline fun <reified T : Any> reifiedSmartCastToGeneric(value: Any?): T? =
    if (value is T) identityValue<T>(value) else null

fun expandedSameFile(): String = forwardViaInline("inlined")

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (topLevelDirect() != "a:2") return "topLevelDirect"
    if (topLevelForward(7) != Pair(7, "ok")) return "topLevelForward"
    if (topLevelDefault() != 9) return "topLevelDefault"
    if (memberDefault() != "def") return "memberDefault"
    if (expandedSameFile() != "inlined") return "expandedSameFile"
    if (forwardGeneric("generic") != "generic") return "forwardGeneric"
    if (reifiedSmartCastToGeneric<String>("smart") != "smart") return "smartMatch"
    if (reifiedSmartCastToGeneric<String>(42) != null) return "smartMiss"
    if (reifiedSmartCastToGeneric<String>(null) != null) return "smartNull"
    val mapped = Holder().mapped<String, String>("z") { it + "!" }
    if (mapped != "z!") return mapped
    return "OK"
}
