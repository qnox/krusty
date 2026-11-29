// WITH_STDLIB

// MODULE: lib
// FILE: lib.kt

import kotlin.reflect.KClass

typealias Provider<T> = (KClass<T>) -> T
typealias Transform<T> = (T) -> T

class Rule private constructor(private val provider: Provider<*>) {
    fun name(): String = provider.invoke(String::class).toString()

    companion object {
        fun create(provider: Provider<*>): Rule = Rule(provider)
    }
}

fun starParameter(block: Function1<*, *>) {}
fun starResult(block: Function0<*>): Any? = block.invoke()
fun aliasedStarParameter(block: Transform<*>) {}

// MODULE: main(lib)
// FILE: main.kt

fun box(): String {
    val rule = Rule.create { type -> type }
    if (rule.name() != "class kotlin.String") return "FAIL1: ${rule.name()}"
    starParameter { value -> value }
    aliasedStarParameter { value -> value }
    if (starResult { 42 } != 42) return "FAIL2"
    return "OK"
}
