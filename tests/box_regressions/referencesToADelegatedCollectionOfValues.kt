// A callable reference to a member of a class that delegates a collection passes the element as
// the class's own member takes it, a value class among them.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

class Unsigned(numbers: MutableList<UInt>) : MutableList<UInt> by numbers

open class Several(numbers: MutableCollection<UInt>) : MutableCollection<UInt> by numbers

class Nine(numbers: MutableCollection<UInt>) : Several(numbers) {
    override fun contains(element: UInt): Boolean = element == 9u
}

class Names(names: MutableSet<Name>) : MutableSet<Name> by names

class Plain(numbers: MutableList<Int>) : MutableList<Int> by numbers

class Texts<T : CharSequence>(texts: MutableList<T>) : MutableList<T> by texts

class Numbered(numbers: MutableMap<String, Int>) : MutableMap<String, Int> by numbers

fun contains(numbers: Unsigned): (UInt) -> Boolean = numbers::contains

fun contains(numbers: Several): (UInt) -> Boolean = numbers::contains

fun box(): String {
    val numbers = Unsigned(mutableListOf(1u, 2u, 3u, 7u))
    if (!contains(numbers)(2u) || contains(numbers)(5u)) return "contains"
    val nine = Nine(mutableListOf(1u))
    if (contains(nine)(1u) || !contains(nine)(9u) || 1u in nine) return "overridden contains"
    val indexOf = Unsigned::indexOf
    if (indexOf(numbers, 3u) != 2) return "indexOf: ${indexOf(numbers, 3u)}"
    val removeAt: (Int) -> UInt = numbers::removeAt
    if (removeAt(0) + 1u != 2u) return "removeAt"
    val remove: (UInt) -> Boolean = numbers::remove
    if (!remove(7u) || remove(1u)) return "remove"
    val set: (Int, UInt) -> UInt = numbers::set
    if (set(0, 5u) + 1u != 3u || numbers[0] != 5u) return "set"

    val plain = Plain(mutableListOf(1, 2, 4))
    val removePlainAt: (Int) -> Int = plain::removeAt
    if (removePlainAt(1) + 1 != 3) return "plain removeAt"
    val removePlain: (Int) -> Boolean = plain::remove
    if (removePlain(2) || !removePlain(4) || plain.size != 1) return "plain remove"

    val named: (Name) -> Boolean = Names(mutableSetOf(Name("a")))::contains
    if (!named(Name("a")) || named(Name("b"))) return "named"
    val text: (Int) -> String = Texts(mutableListOf("a", "b"))::get
    if (text(1) != "b") return "text"
    val number: (String) -> Int? = Numbered(mutableMapOf("a" to 1))::get
    if (number("a") != 1 || number("b") != null) return "number"
    return "OK"
}
