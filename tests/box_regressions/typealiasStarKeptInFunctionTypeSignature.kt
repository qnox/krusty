// WITH_STDLIB

// MODULE: lib
// FILE: lib.kt

import kotlin.reflect.KClass

typealias Transform<T> = (T) -> T
typealias Producer<T> = () -> T
typealias Sink<T> = (T) -> Unit
typealias Provider<T> = (KClass<T>) -> T

fun accept(block: Transform<*>): String = "transform"

fun produce(block: Producer<*>): Any? = block()

fun drain(block: Sink<*>): String = "sink"

class Rule private constructor(private val provider: Provider<*>) {
    @Suppress("UNCHECKED_CAST")
    fun provided(): String = (provider as Provider<String>).invoke(String::class)

    companion object {
        fun create(provider: Provider<*>): Rule = Rule(provider)
    }
}

// MODULE: main(lib)
// FILE: main.kt

fun box(): String {
    if (accept { value -> value.toString() } != "transform") return "FAIL1"
    if (produce { 42 } != 42) return "FAIL2"
    if (drain { value -> value.hashCode() } != "sink") return "FAIL3"
    val rule = Rule.create { type -> if (type == type) "provided" else "other" }
    if (rule.provided() != "provided") return "FAIL4: ${rule.provided()}"
    return "OK"
}
