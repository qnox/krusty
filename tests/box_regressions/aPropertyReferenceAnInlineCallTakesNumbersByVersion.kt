// WITH_STDLIB
// Before 2.5 a property reference an inline call takes always takes a number among the lambdas and
// leaves its property's name free. From 2.5 it claims the name, as a function reference does.
class Word(val length: Int)

var shared = 1

inline fun <T> measure(read: (Word) -> T): T = read(Word(2))

inline fun <T> produce(make: () -> T): T = make()

fun keep(make: () -> Int): Int = make()

fun taken(): Int = measure(Word::length) + keep { 3 }

fun claimed(): Int {
    val first = measure(Word::length)
    fun length() = 4
    return first + length() + keep { 3 }
}

fun bound(): Int {
    val word = Word(5)
    return produce(word::length) + produce(::shared) + keep { 3 }
}

fun scoped(): Int = Word(6).let(Word::length) + keep { 3 }

fun invoked(): Int = (Word::length)(Word(7)) + keep { 3 }

fun box(): String {
    val results = listOf(taken(), claimed(), bound(), scoped(), invoked())
    return if (results == listOf(5, 9, 9, 9, 10)) "OK" else "FAIL: $results"
}
