// A callable reference passed to a `crossinline` parameter that a library's inline function
// captures in the object it makes (`compareBy`'s `Comparator`).

class Word(val text: String) {
    val size: Int get() = text.length
    fun last(): Char = text[text.length - 1]
}

fun length(text: String): Int = text.length

fun List<Word>.texts(): String = joinToString { it.text }

class Shift(val by: Int) {
    fun of(text: String): Int = by * text.length
}

fun box(): String {
    val words = listOf("ccc", "a", "bb")
    var reads = 0
    fun shift(): Shift {
        reads++
        return Shift(-1)
    }
    var out = words.sortedWith(compareBy(String::length)).joinToString()
    out += "; " + words.sortedWith(compareByDescending(::length)).joinToString()
    out += "; " + words.sortedBy(String::length).joinToString()
    out += "; " + words.sortedWith(compareBy(shift()::of)).joinToString()
    val boxed = listOf(Word("xy"), Word("z"), Word("aaa"))
    out += "; " + boxed.sortedWith(compareBy(Word::size)).texts()
    out += "; " + boxed.sortedWith(compareBy<Word>(Word::last).thenBy(Word::size)).texts()
    val expected = "a, bb, ccc; ccc, bb, a; a, bb, ccc; ccc, bb, a; z, xy, aaa; aaa, xy, z"
    return if (out == expected && reads == 1) "OK" else "$reads $out"
}
