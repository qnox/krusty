// WITH_STDLIB

// MODULE: lib
// FILE: lib.kt
package a

import kotlin.reflect.KClass

annotation class Two<K, V>(val s: String)
annotation class Nesting(val two: Two<String, List<String>> = Two("two"))
annotation class WithKClass<K : Any>(val k: KClass<K>)

// MODULE: main(lib)
// FILE: main.kt
package test

import a.*

fun box(): String {
    val direct = Two<String, Int>("direct")
    if (direct.s != "direct") return "direct: ${direct.s}"
    if (Nesting().two.s != "two") return "default"
    if (WithKClass(String::class).k != String::class) return "literal"
    return "OK"
}
