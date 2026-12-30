// Members of a dependency's interface called on a class of another file that delegates it: the
// class's own members, reached at its element type, on the class itself and on one extending it.

// FILE: parents.kt
open class Numbers(numbers: MutableList<Int>) : MutableList<Int> by numbers

open class Unsigned(numbers: Collection<UInt>) : Collection<UInt> by numbers

open class Named(names: MutableMap<String, Int>) : MutableMap<String, Int> by names

open class Text(text: CharSequence) : CharSequence by text

class Ordered(private val rank: Int) : Comparable<Ordered> {
    override fun compareTo(other: Ordered): Int = rank - other.rank
}

// FILE: main.kt
class More(text: CharSequence) : Text(text) {
    override val length: Int get() = 77
    override fun get(index: Int): Char = 'a' + index
}

fun numbers(numbers: Numbers): String {
    val added = numbers.add(4)
    numbers.add(0, 9)
    val replaced = numbers.set(1, 8)
    var sum = 0
    for (number in numbers) sum += number
    return "$added $replaced ${numbers.size} ${numbers[2]} ${numbers.contains(77)} " +
        "${numbers.indexOf(8)} ${numbers.isEmpty()} $sum ${numbers.iterator().next() + 1}"
}

fun unsigned(numbers: Unsigned): String =
    "${numbers.size} ${numbers.contains(2u)} ${numbers.iterator().next()}"

fun named(names: Named): String {
    val previous: Int? = names.put("c", 3)
    val a: Int? = names["a"]
    return "$previous ${a!! + 1} ${names["none"]} ${names.containsKey("b")} ${names.size} ${names.keys}"
}

fun text(text: Text): String = "${text.length} ${text[1]} ${text.subSequence(0, 2)}"

fun box(): String {
    val plain = numbers(Numbers(mutableListOf(1, 2, 3)))
    if (plain != "true 1 5 2 false 1 false 26 10") return "plain: $plain"
    val unsigned = unsigned(Unsigned(listOf(1u, 2u)))
    if (unsigned != "2 true 1") return "unsigned: $unsigned"
    val named = named(Named(mutableMapOf("a" to 1, "b" to 2)))
    if (named != "null 2 null true 3 [a, b, c]") return "named: $named"
    val text = text(Text("abc"))
    if (text != "3 b ab") return "text: $text"
    val more = text(More("xyz"))
    if (more != "77 b xy") return "more: $more"
    if (Ordered(2) <= Ordered(1)) return "ordered"
    return "OK"
}
