// Classes of a library implement `CharSequence`, `Comparable`, `Iterable`, `Iterator`,
// `Collection`, `List` and `Map`; each is read through the interface it implements.
// MODULE: lib
class Collected : CharSequence {
    private val chars = CharArray(16)
    private var count = 0

    override val length: Int get() = count

    override fun get(index: Int): Char = chars[index]

    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        chars.concatToString(startIndex, endIndex)

    override fun toString(): String = chars.concatToString(0, count)

    fun add(c: Char) {
        chars[count++] = c
    }
}

// Its `subSequence` answers text no cut of its characters gives, so a read that skips it shows.
class Marked(private val s: String) : CharSequence {
    override val length: Int get() = s.length
    override fun get(index: Int): Char = s[index]
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        Marked("<" + s.substring(startIndex, endIndex) + ">")
    override fun toString(): String = "Marked($s)"
}

class Version(val major: Int) : Comparable<Version> {
    override fun compareTo(other: Version): Int = major.compareTo(other.major)
}

class Countdown(private var from: Int) : Iterator<Int> {
    override fun hasNext(): Boolean = from > 0
    override fun next(): Int = from--
}

class Bag(private val size: Int) : Iterable<Int> {
    override fun iterator(): Iterator<Int> = Countdown(size)
}

class Numbers(private val values: List<Int>) : AbstractCollection<Int>() {
    override val size: Int get() = values.size
    override fun iterator(): Iterator<Int> = values.iterator()
}

class Row(private val values: List<Int>) : AbstractList<Int>() {
    override val size: Int get() = values.size
    override fun get(index: Int): Int = values[index]
}

class Registry : AbstractMap<String, Int>() {
    override val entries: Set<Map.Entry<String, Int>> = setOf(
        object : Map.Entry<String, Int> {
            override val key: String get() = "one"
            override val value: Int get() = 1
        },
    )
}

// MODULE: main(lib)
fun text(value: CharSequence): String =
    "empty=" + value.isEmpty() + " length=" + value.length + " first=" + value[0] + " sub=" + value.subSequence(0, 2) + " all=" + value

class Local(private val s: String) : CharSequence {
    override val length: Int get() = s.length
    override fun get(index: Int): Char = s[index]
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        Local("[" + s.substring(startIndex, endIndex) + "]")
    override fun toString(): String = "Local($s)"
}

fun cuts(value: CharSequence): String =
    "" + value.subSequence(0, 2) + " " + value.drop(3) + " " + value.take(3) + " " + value.trim() +
        " " + value.substring(1..3) + " " + value.removePrefix("h")

fun order(left: Comparable<Version>, right: Version): Int = left.compareTo(right)

fun drain(iterator: Iterator<Int>): Int {
    var total = 0
    while (iterator.hasNext()) total += iterator.next()
    return total
}

fun total(values: Iterable<Int>): Int {
    var total = 0
    for (value in values) total += value
    return total
}

fun describe(values: Collection<Int>): String = "size=" + values.size + " has2=" + values.contains(2) + " empty=" + values.isEmpty()

fun at(values: List<Int>, index: Int): Int = values[index]

fun lookup(values: Map<String, Int>): String = "size=" + values.size + " one=" + values["one"] + " has=" + values.containsKey("one")

fun box(): String {
    val collected = Collected()
    if (text("ab") != "empty=false length=2 first=a sub=ab all=ab") return "FAIL: control"
    collected.add('H')
    collected.add('i')
    val read = text(collected)
    if (read != "empty=false length=2 first=H sub=Hi all=Hi") return "FAIL: CharSequence: $read"
    val runtime = cuts(StringBuilder(" hi "))
    if (runtime != " h    hi hi hi   hi ") return "FAIL: StringBuilder: $runtime"
    val marked = cuts(Marked("hello"))
    if (marked != "Marked(<he>) Marked(<lo>) Marked(<hel>) Marked(<hello>) Marked(<ell>) Marked(<ello>)") {
        return "FAIL: Marked: $marked"
    }
    val local = cuts(Local("hello"))
    if (local != "Local([he]) Local([lo]) Local([hel]) Local([hello]) Local([ell]) Local([ello])") {
        return "FAIL: Local: $local"
    }
    if (order(Version(1), Version(2)) >= 0) return "FAIL: Comparable"
    if (drain(Countdown(3)) != 6) return "FAIL: Iterator"
    if (total(Bag(4)) != 10) return "FAIL: Iterable"
    val numbers = describe(Numbers(listOf(1, 2, 3)))
    if (numbers != "size=3 has2=true empty=false") return "FAIL: Collection: $numbers"
    if (at(Row(listOf(5, 6, 7)), 1) != 6) return "FAIL: List"
    val registry = lookup(Registry())
    if (registry != "size=1 one=1 has=true") return "FAIL: Map: $registry"
    return "OK"
}
