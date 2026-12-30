// PLATFORM-SPECIFIC: `@Jvm` is a JVM-only annotation; other targets have no equivalent.
// TARGET_BACKEND: JVM
// WITH_STDLIB

@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")

import kotlin.internal.LowPriorityInOverloadResolution

class Cell<T>(val tag: T)

object Extensions {
    @JvmName("pickNotNull")
    fun <K, V : Any> Cell<Map<K, V>>.pick(compute: (K) -> V): String = "not-null"

    @LowPriorityInOverloadResolution
    @JvmName("pickAny")
    fun <K, V> Cell<Map<K, V>>.pick(compute: (K) -> V): String = "any"

    fun <K, V : Any> use(cell: Cell<Map<K, V>>, value: V): String = cell.pick { value }
    fun <K> loose(cell: Cell<Map<K, String?>>): String = cell.pick { null }
}

fun box(): String {
    val a = Extensions.use(Cell(mapOf(1 to "x")), "y")
    val b = Extensions.loose(Cell(mapOf(1 to null)))
    return if (a == "not-null" && b == "any") "OK" else "$a $b"
}
