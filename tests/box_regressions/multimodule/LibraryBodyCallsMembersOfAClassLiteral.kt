// MODULE: lib
// FILE: Library.kt
package library

import kotlin.reflect.KClass

class Key(val type: KClass<*>, val flag: Boolean) {
    override fun hashCode(): Int = type.hashCode() * 31 + flag.hashCode()

    override fun equals(other: Any?): Boolean = other is Key && other.type == type && other.flag == flag

    override fun toString(): String = type.toString() + "/" + flag
}

// MODULE: main(lib)
// FILE: main.kt
import library.Key

fun box(): String {
    val keys = HashMap<Key, Int>()
    keys[Key(String::class, true)] = 1
    keys[Key(Int::class, true)] = 2
    if (keys[Key(String::class, true)] != 1) return "lookup of a stored key"
    if (keys.containsKey(Key(String::class, false))) return "a key differing in its flag"
    if (Key(String::class, true).hashCode() != Key(String::class, true).hashCode()) return "hash code of equal keys"
    if (Key(String::class, true) == Key(Int::class, true)) return "keys of two classes"
    // The text of a class literal differs by platform (and by kotlin-reflect on the JVM), so the
    // library body's text is compared with the one this module reads from the same literal.
    val expected = String::class.toString() + "/true"
    if (Key(String::class, true).toString() != expected) return Key(String::class, true).toString()
    return "OK"
}
