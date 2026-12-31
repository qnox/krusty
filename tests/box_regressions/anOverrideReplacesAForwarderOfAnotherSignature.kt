// A class that delegates a generic interface has members of its own, typed by the interface's
// arguments. An override in a subclass replaces them, also where its signature differs from both
// the interface's and the superclass's: a call through the superclass reaches the override.

// FILE: cell.kt
import kotlin.coroutines.*

interface Cell<T> {
    var value: T
    val label: Any
    val count: Any
    fun next(): T
    fun put(value: T): Any
    fun pair(first: T, second: Any): Any?
    suspend fun later(value: T): Any
    fun kept(value: T): Any = "kept $value"
}

class Stored(override var value: Int) : Cell<Int> {
    override val label: Any get() = "stored"
    override val count: Any get() = 1
    override fun next(): Int = value + 1
    override fun put(value: Int): Any = "put $value"
    override fun pair(first: Int, second: Any): Any? = "$first $second"
    override suspend fun later(value: Int): Any = "later $value"
}

open class Delegating(cell: Cell<Int>) : Cell<Int> by cell

open class Generic<E : Comparable<E>>(cell: Cell<E>) : Cell<E> by cell

fun describe(cell: Delegating): String {
    cell.value = 4
    return "${cell.value} ${cell.label} ${cell.count} ${cell.next()} ${cell.put(1)} ${cell.pair(2, "b")} ${cell.kept(3)}"
}

fun <E : Comparable<E>> describe(cell: Generic<E>, value: E): String {
    cell.value = value
    return "${cell.value} ${cell.label} ${cell.count} ${cell.next()} ${cell.put(value)} ${cell.pair(value, "b")} ${cell.kept(value)}"
}

fun later(cell: Delegating): Any? {
    var result: Any? = null
    val block: suspend () -> Any = { cell.later(5) }
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

// FILE: main.kt
class Narrow(cell: Cell<Int>) : Delegating(cell) {
    override var value: Int
        get() = super.value * 10
        set(value) {
            super.value = value + 1
        }
    override val label: String get() = "narrow"
    override val count: Int get() = 2
    override fun next(): Int = 9
    override fun put(value: Int): String = "narrow $value"
    override fun pair(first: Int, second: Any): Int = first * 100
    override suspend fun later(value: Int): String = "narrow later $value"
    override fun kept(value: Int): Long = value * 1000L
}

class Texts(cell: Cell<String>) : Generic<String>(cell) {
    override var value: String = "own"
    override val label: String get() = "texts"
    override val count: Int get() = 3
    override fun next(): String = "next"
    override fun put(value: String): Int = value.length
    override fun pair(first: String, second: Any): String = "$second$first"
    override fun kept(value: String): String = "texts $value"
}

class Text(override var value: String) : Cell<String> {
    override val label: Any get() = "text"
    override val count: Any get() = 1
    override fun next(): String = value
    override fun put(value: String): Any = value
    override fun pair(first: String, second: Any): Any? = null
    override suspend fun later(value: String): Any = value
}

fun local(): Delegating {
    open class Between(cell: Cell<Int>) : Delegating(cell)
    return object : Between(Stored(1)) {
        override fun put(value: Int): String = "local $value"
        override val label: String get() = "local"
    }
}

fun box(): String {
    val narrow = describe(Narrow(Stored(3)))
    if (narrow != "50 narrow 2 9 narrow 1 200 3000") return narrow
    val texts = describe(Texts(Text("t")), "abc")
    if (texts != "abc texts 3 next 3 babc texts abc") return texts
    val local = describe(local())
    if (local != "4 local 1 5 local 1 2 b kept 3") return local
    val later = later(Narrow(Stored(3)))
    return if (later == "narrow later 5") "OK" else "$later"
}
