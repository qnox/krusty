// kotlinc makes a local function, named after the referenced declaration, of every `::` reference
// an inline call takes as a literal. It takes a number in the sequence lambdas are numbered in
// when that name is already taken, and always for a constructor. A reference kept as a value
// takes nothing, and nor does one invoked where it is written.

class Word(val text: String)

fun length(text: String): Int = text.length

inline fun measure(f: (String) -> Int): Int = f("ab")

inline fun build(f: (String) -> Word): Word = f("xyz")

fun keep(f: (String) -> Int): Int = f("abcd")

fun constructed(): Int {
    val built = build(::Word).text.length
    return built + keep { it.length }
}

fun declared(): Int {
    fun twice(text: String): Int = text.length * 2
    val first = measure(::twice)
    return first + keep { it.length }
}

fun kept(): Int {
    val reference = ::length
    val inlined = measure(::length)
    return reference("abc") + inlined + measure(::length) + keep(::length) + keep { it.length }
}

fun nested(): Int {
    val first = measure(::length)
    val inner = measure { measure(::length) + keep { it.length } }
    return first + inner + measure(::length) + keep { it.length }
}

fun scoped(): Int {
    val word = "ab"
    val first = word.let(::length)
    val second = word.run(::length)
    val third = with(word, ::length)
    word.also(::length)
    word.apply(::length)
    return first + second + third + (::length)("abc") + keep { it.length }
}

fun box(): String {
    val results = listOf(constructed(), declared(), kept(), nested(), scoped())
    return if (results == listOf(7, 8, 15, 14, 13)) "OK" else results.toString()
}
