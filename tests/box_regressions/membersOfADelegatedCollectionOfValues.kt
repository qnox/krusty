// A class that delegates a collection of value-class elements names some of the members it
// generates after those elements. A call and an operator on such a class reach that member with the
// element as it is.

// FILE: parents.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

class Unsigned(numbers: MutableList<UInt>) : MutableList<UInt> by numbers

class Names(names: MutableSet<Name>) : MutableSet<Name> by names

class ByNumber(names: MutableMap<UInt, String>) : MutableMap<UInt, String> by names

class Counts(counts: MutableMap<String, UInt>) : MutableMap<String, UInt> by counts

class Plain(numbers: MutableList<Int>) : MutableList<Int> by numbers

class Elements<T>(elements: MutableSet<T>) : MutableSet<T> by elements

class Each<T>(all: Iterator<T>) : Iterator<T> by all

// FILE: main.kt
class Own(numbers: MutableList<UInt>) : MutableList<UInt> by numbers

fun unsigned(numbers: Unsigned): String {
    val calls = "${numbers.contains(2u)} ${2u in numbers} ${numbers.indexOf(3u)} ${numbers.lastIndexOf(1u)}"
    return "$calls ${numbers.remove(1u)} ${numbers.removeAt(0)} ${numbers.set(0, 7u)} ${numbers[0]}"
}

fun own(numbers: Own): String =
    "${numbers.contains(2u)} ${numbers.remove(1u)} ${numbers.removeAt(0)} ${numbers.indexOf(3u)}"

fun names(names: Names): String =
    "${Name("a") in names} ${names.remove(Name("a"))} ${names.contains(Name("a"))} ${names.size}"

fun byNumber(names: ByNumber): String =
    "${names[1u]} ${names.containsKey(2u)} ${names.remove(1u)} ${names[1u]} ${names.containsValue("two")}"

fun counts(counts: Counts): String {
    val one: UInt? = counts["one"]
    return "$one ${counts.containsValue(2u)} ${counts.remove("one")} ${counts["one"]} ${counts.size}"
}

fun plain(numbers: Plain): String =
    "${numbers.contains(2)} ${numbers.remove(1)} ${numbers.removeAt(0) + 1} ${numbers.indexOf(3)}"

fun elements(elements: Elements<UInt>): String = "${1u in elements} ${elements.remove(1u)} ${elements.size}"

fun each(texts: Each<String>, numbers: Each<UInt>): String {
    var lengths = 0
    for (text in texts) lengths += text.length
    for (number in numbers) lengths += number.toInt()
    return lengths.toString()
}

fun box(): String {
    fun three() = mutableListOf(1u, 2u, 3u)
    fun two() = mutableSetOf(Name("a"), Name("b"))
    val answers = listOf(
        unsigned(Unsigned(three())) to "true true 2 0 true 2 3 7",
        own(Own(three())) to "true true 2 0",
        names(Names(two())) to "true true false 1",
        byNumber(ByNumber(mutableMapOf(1u to "one", 2u to "two"))) to "one true one null true",
        counts(Counts(mutableMapOf("one" to 1u, "two" to 2u))) to "1 true 1 null 1",
        plain(Plain(mutableListOf(1, 2, 3))) to "true true 3 0",
        elements(Elements(mutableSetOf(1u, 2u))) to "true true 1",
        each(Each(listOf("a", "bc").iterator()), Each(listOf(4u, 5u).iterator())) to "12",
    )
    for ((answer, expected) in answers) if (answer != expected) return "$answer, not $expected"
    return "OK"
}
