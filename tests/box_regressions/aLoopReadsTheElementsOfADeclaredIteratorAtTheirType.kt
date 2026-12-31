// A `for` loop over a class's own iterator reads each element at the type the loop has: `next()`
// declared as `T` leaves a reference, which holds a boxed `Name`, `Num` or `UInt`.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Num(val n: Int)

class Once<T>(private val items: List<T>) {
    private var i = 0
    operator fun hasNext(): Boolean = i < items.size
    operator fun next(): T = items[i++]
}

class Seq<T>(private val items: List<T>) {
    operator fun iterator(): Once<T> = Once(items)
}

interface Step<T> {
    operator fun hasNext(): Boolean
    operator fun next(): T
}

class Steps<T>(private val items: List<T>) {
    operator fun iterator(): Step<T> = object : Step<T> {
        private var i = 0
        override fun hasNext(): Boolean = i < items.size
        override fun next(): T = items[i++]
    }
}

class Own<I>(private val of: I) {
    operator fun iterator(): I = of
}

class Numbers(private val items: List<Num>) : Iterator<Num> {
    private var i = 0
    override fun hasNext(): Boolean = i < items.size
    override fun next(): Num = items[i++]
}

class Cursor<T>(val items: List<T>) {
    var i = 0
}

operator fun <T> Cursor<T>.hasNext(): Boolean = i < items.size

operator fun <T> Cursor<T>.next(): T = items[i++]

class Cursors<T>(val items: List<T>)

operator fun <T> Cursors<T>.iterator(): Cursor<T> = Cursor(items)

fun names() = listOf(Name("a"), Name("b"))

fun members(): String {
    var s = ""
    var total = 0u
    for (n in Seq(names())) s += n.text
    for (n in Seq(listOf(1u, 2u))) total += n
    for (n in Seq(listOf(Num(5)))) s += n.n
    for (n in Seq(listOf<Num?>(Num(5), null))) s += n?.n
    for (n in Seq(listOf(7))) s += n
    for (n: Any in Seq(names())) s += n.toString()
    return s + total
}

fun interfaces(): String {
    var s = ""
    var total = 0u
    for (n in Steps(names())) s += n.text
    for (n in Steps(listOf(1u, 2u))) total += n
    for (n in Steps(listOf('c'))) s += n
    for (n in Own(Once(names()))) s += n.text
    for (n in Own(Numbers(listOf(Num(4))))) s += n.n
    return s + total
}

fun extensions(): String {
    var s = ""
    var total = 0u
    for (n in Cursors(names())) s += n.text
    for (n in Cursors(listOf(1u, 2u))) total += n
    for (n in Cursors(listOf(8L))) s += n
    return s + total
}

fun <T : Name> bounded(items: Seq<T>): String {
    var s = ""
    for (n in items) s += n.text
    return s
}

fun box(): String {
    val s = members() + " " + interfaces() + " " + extensions() + " " + bounded(Seq(names()))
    return if (s == "ab55null7Name(text=a)Name(text=b)3 abcab43 ab83 ab") "OK" else s
}
