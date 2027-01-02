// A `var` member extension is written, compound-assigned and incremented on an implicit extension
// receiver, as it is read there.
class Log {
    var text = ""
    fun add(entry: String) { text += entry }
}

class Scope {
    private var Log.size: Long
        get() = text.length.toLong()
        set(value) { add("$value;") }

    var <T> Box<T>.count: Int
        get() = items
        set(value) { items = value }

    fun assigned(log: Log): String = with(log) { size = 3L; text }

    fun compounded(log: Log): String = with(log) { size += 1L; text }

    fun incremented(log: Log): String = with(log) {
        size++
        ++size
        val before = size++
        "$text$before"
    }

    fun generic(box: Box<String>): Int = with(box) {
        count = 4
        count += 2
        count++
        count
    }

    fun Log.own(): String {
        size = 9L
        return text
    }

    fun extended(log: Log): String = log.own()

    private var Box<Long>.weight: Int
        get() = items
        set(value) { items = value }

    // The write alone names the builder's type argument.
    fun built(): Int {
        val box: Box<Long> = build { weight = 8 }
        return box.items
    }

    // Without a declared result type the write is still the only evidence, also in a nested lambda.
    fun nested() = build { with(this) { weight = 1 } }

    fun iterated() = build { listOf(2).forEach { weight = it } }

    fun twoReceivers() = two { other ->
        weight = 3
        other.items += 1
    }

    fun stored() = hold { this.last = 4L }

    fun storedByName() = hold { last = 5L }

    fun inferred(): String {
        val numbers = "${nested().items}${iterated().items}${twoReceivers().items}"
        return "$numbers${stored().last}${storedByName().last}"
    }
}

fun <T> two(block: Box<T>.(Box<T>) -> Unit): Box<T> = Box<T>().apply { block(this) }

class Holder<T> {
    var last: T? = null
}

fun <T> hold(block: Holder<T>.() -> Unit): Holder<T> = Holder<T>().apply(block)

fun <T> build(block: Box<T>.() -> Unit): Box<T> = Box<T>().apply(block)

class Box<T> {
    var items = 0
}

fun box(): String {
    val scope = Scope()
    val result = scope.assigned(Log()) + scope.compounded(Log()) + scope.incremented(Log()) +
        scope.generic(Box<String>()) + scope.extended(Log()) + scope.built() +
        scope.inferred()
    return if (result == "3;1;1;3;5;479;812445") "OK" else result
}
