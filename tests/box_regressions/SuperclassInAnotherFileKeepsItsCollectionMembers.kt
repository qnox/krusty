// TARGET_BACKEND: JVM
// WITH_STDLIB
// FULL_JDK
// PLATFORM-SPECIFIC: the throwing stubs of a read-only collection are `java.util` methods, read back
// through Java reflection.
// A subclass of a class another file declares writes none of the stubs that class already has, so
// they cannot replace the members it implements.
// FILE: base.kt
package p

open class Writable<K, V> : AbstractMap<K, V>() {
    override val entries: Set<Map.Entry<K, V>> get() = emptySet()
    fun put(key: K, value: V): V? = value
}

open class Middle : Writable<String, Int>()

abstract class Partial<E> : AbstractList<E>() {
    override val size: Int get() = 0
    fun add(element: E): Boolean = true
}

open class Words : Partial<String>() {
    override fun get(index: Int): String = ""
}

// FILE: main.kt
import p.*

class Low : Middle()

class Strings : Words()

fun box(): String {
    // Called as Java sees them: a stub repeated in the subclass would throw here.
    val any = Any::class.java
    val put = java.util.Map::class.java.getMethod("put", any, any)
    if (put.invoke(Low(), "a", 1) != 1) return "put through two files"
    val add = java.util.Collection::class.java.getMethod("add", any)
    if (add.invoke(Strings(), "x") != true) return "add"
    for (type in listOf(Low::class.java, Strings::class.java)) {
        val written = type.declaredMethods.filter { it.name == "clear" || it.name == "put" || it.name == "add" }
        if (written.isNotEmpty()) return "${type.simpleName} repeats ${written.map { it.name }.sorted()}"
    }
    return "OK"
}
