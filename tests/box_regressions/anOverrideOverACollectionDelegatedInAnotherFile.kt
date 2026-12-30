// A class extending one that implements a dependency's interface by delegation overrides its
// members: the parent's member is replaced through every type the object is used at, where the
// parent stands in another file as well as where it stands in this one.

// FILE: parent.kt
open class Numbers(numbers: MutableCollection<Int>) : MutableCollection<Int> by numbers

open class Inheriting(numbers: MutableCollection<Int>) : Numbers(numbers)

open class Text(text: CharSequence) : CharSequence by text

open class Table(table: MutableMap<String, Int>) : MutableMap<String, Int> by table

// FILE: main.kt
class Doubled(numbers: MutableCollection<Int>) : Numbers(numbers) {
    override val size: Int get() = 20
    override fun add(element: Int): Boolean = element > 5
    override fun contains(element: Int): Boolean = element == 7
    override fun remove(element: Int): Boolean = element == 8
}

class Further(numbers: MutableCollection<Int>) : Inheriting(numbers) {
    override val size: Int get() = 50
    override fun contains(element: Int): Boolean = element == 9
}

class Longer(text: CharSequence) : Text(text) {
    override val length: Int get() = 30
    override fun get(index: Int): Char = 'x'
}

class Fuller(table: MutableMap<String, Int>) : Table(table) {
    override val size: Int get() = 60
    override val keys: MutableSet<String> get() = mutableSetOf("full")
    override fun get(key: String): Int? = key.length
    override fun containsKey(key: String): Boolean = key == "full"
}

open class HereNumbers(numbers: MutableCollection<Int>) : MutableCollection<Int> by numbers

class HereDoubled(numbers: MutableCollection<Int>) : HereNumbers(numbers) {
    override val size: Int get() = 70
    override fun contains(element: Int): Boolean = element == 5
}

fun <T> generic(items: MutableCollection<T>, item: T): String =
    "${items.size} ${items.contains(item)} ${items.add(item)} ${items.remove(item)}"

fun ofParent(numbers: Numbers): String =
    "${numbers.size} ${numbers.contains(7)} ${numbers.add(3)} ${numbers.remove(8)}"

fun ofText(text: CharSequence): String = "${text.length} ${text[0]}"

fun ofTextParent(text: Text): String = "${text.length} ${text[1]}"

fun <K, V> ofMap(table: Map<K, V>, key: K): String =
    "${table.size} ${table.keys} ${table[key]} ${table.containsKey(key)}"

fun ofTable(table: Table): String = "${table.size} ${table.keys} ${table["abc"]} ${table.containsKey("a")}"

fun box(): String {
    val doubled = Doubled(mutableListOf(1, 2, 3))
    if (generic(doubled, 7) != "20 true true false") return "doubled: ${generic(doubled, 7)}"
    if (ofParent(doubled) != "20 true false true") return "doubled parent: ${ofParent(doubled)}"
    val further = Further(mutableListOf(1, 2, 3))
    if (generic(further, 9) != "50 true true true") return "further: ${generic(further, 9)}"
    if (ofParent(further) != "50 false true false") return "further parent: ${ofParent(further)}"
    val longer = Longer("ab")
    if (ofText(longer) != "30 x") return "longer: ${ofText(longer)}"
    if (ofTextParent(longer) != "30 x") return "longer parent: ${ofTextParent(longer)}"
    val fuller = Fuller(mutableMapOf("a" to 1))
    if (ofMap(fuller, "full") != "60 [full] 4 true") return "fuller: ${ofMap(fuller, "full")}"
    if (ofTable(fuller) != "60 [full] 3 false") return "fuller parent: ${ofTable(fuller)}"
    val here = HereDoubled(mutableListOf(1, 2, 3))
    if (generic(here, 5) != "70 true true true") return "here: ${generic(here, 5)}"
    val parent = Numbers(mutableListOf(1, 2, 3))
    if (generic(parent, 2) != "3 true true true") return "parent: ${generic(parent, 2)}"
    return "OK"
}
