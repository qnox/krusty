// WITH_STDLIB

// MODULE: lib
// FILE: lib.kt

import kotlin.reflect.KClass

typealias Sink<T> = (KClass<T>) -> Unit

class Rule private constructor(private val sink: Sink<*>) {
    fun fire(): Int {
        @Suppress("UNCHECKED_CAST")
        (sink as Sink<String>).invoke(String::class)
        return 1
    }

    companion object {
        fun create(sink: Sink<*>): Rule = Rule(sink)
    }
}

fun starParameter(block: Function1<*, Unit>) {}

fun starParameterAndResult(block: Function1<*, *>) {}

fun starResult(block: Function0<*>): Any? = block.invoke()

// MODULE: main(lib)
// FILE: main.kt

fun box(): String {
    var seen = 0
    val rule = Rule.create { type -> if (type == type) seen++ }
    rule.fire()
    starParameter { value -> value.hashCode() }
    starParameterAndResult { value -> value.toString() }
    if (starResult { 42 } != 42) return "FAIL2"
    return if (seen == 1) "OK" else "FAIL: $seen"
}
