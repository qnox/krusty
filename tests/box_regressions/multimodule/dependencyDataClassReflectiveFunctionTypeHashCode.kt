// WITH_STDLIB
// A dependency's data class with a reflective function-typed property: its generated hashCode calls
// `kotlin.reflect.KFunction1.hashCode`, a member no library serializes. The language declares the
// classifier, whose supertypes (`KFunction`, `Function1`) provide the member.
// MODULE: lib
// FILE: lib.kt
package lib

import kotlin.reflect.KFunction1

data class Holder(val reference: KFunction1<Int, Int>?)

fun hashOf(): Int = Holder(null).hashCode()

// MODULE: main(lib)
// FILE: main.kt
import lib.hashOf

fun box(): String {
    hashOf()
    return "OK"
}
