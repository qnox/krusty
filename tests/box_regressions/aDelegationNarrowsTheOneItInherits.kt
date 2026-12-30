// A class delegates an interface that narrows the one its superclass delegates, so its forwarders
// override the superclass's: a call through the superclass, declared in another file, reaches them,
// also where the two carry values differently.

// FILE: base.kt
interface Reading {
    val level: Any
    fun next(): Any
    fun scaled(by: Int): Any
    fun kept(): String
}

class Words : Reading {
    override val level: Any get() = "low"
    override fun next(): Any = "word"
    override fun scaled(by: Int): Any = "word" + by
    override fun kept(): String = "words"
}

open class Recorded(reading: Reading) : Reading by reading

fun describe(recorded: Recorded): String =
    "${recorded.level} ${recorded.next()} ${recorded.scaled(2)} ${recorded.kept()}"

fun describe(reading: Reading): String =
    "${reading.level} ${reading.next()} ${reading.scaled(2)} ${reading.kept()}"

// FILE: narrow.kt
interface Counting : Reading {
    override val level: Int
    override fun next(): Int
    override fun scaled(by: Int): Long
}

class Numbers(override val level: Int) : Counting {
    override fun next(): Int = level + 1
    override fun scaled(by: Int): Long = level.toLong() * by
    override fun kept(): String = "numbers"
}

open class Counted(reading: Reading, counting: Counting) : Recorded(reading), Counting by counting

class Doubled(counting: Counting) : Counted(Words(), counting) {
    override val level: Int get() = super.level * 2
    override fun next(): Int = super.next() * 2
}

fun describe(counting: Counting): Long = counting.level + counting.next() + counting.scaled(2)

// FILE: main.kt
fun box(): String {
    val words = describe(Recorded(Words()))
    if (words != "low word word2 words") return words
    val counted = Counted(Words(), Numbers(5))
    val all = listOf(describe(counted as Recorded), describe(counted as Reading), "${describe(counted as Counting)}")
    if (all != listOf("5 6 10 numbers", "5 6 10 numbers", "21")) return "$all"
    val doubled = Doubled(Numbers(5))
    val twice = listOf(describe(doubled as Recorded), describe(doubled as Reading), "${describe(doubled as Counting)}")
    if (twice != listOf("10 12 10 numbers", "10 12 10 numbers", "32")) return "$twice"
    return "OK"
}
