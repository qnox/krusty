// A `!!` whose value is discarded checks the reference the call left and pops it, so an element
// of another class put in through an unchecked cast is never cast.
fun discardIn(block: () -> Unit) = block()

fun pick(texts: List<String>) {
    texts[1]!!!!
    for (i in 0 until 1) texts[1]!!
}

class Box<T>(val value: T) {
    fun get(): T = value
}

fun scalars(longs: List<Long>, doubles: List<Double?>, ints: List<Int>, box: Box<Long>) {
    longs[0]!!
    doubles[0]!!
    ints.get(0)!!
    box.get()!!
    box.value!!
}

class Holder(texts: List<String>) {
    init {
        texts[1]!!
    }
}

fun box(): String {
    val texts: MutableList<String> = mutableListOf("a", "b")
    (texts as MutableList<Any?>)[1] = 5
    val m: MutableMap<String, String> = mutableMapOf()
    (m as MutableMap<String, Any?>)["k"] = 3

    texts[1]!!
    texts.get(1)!!
    m.getValue("k")!!
    texts[1]!! as Any
    discardIn { texts[1]!! }
    discardIn { m.getValue("k")!! }
    val longs: MutableList<Long> = mutableListOf(1L)
    (longs as MutableList<Any?>)[0] = "x"
    val doubles: MutableList<Double?> = mutableListOf(1.0)
    (doubles as MutableList<Any?>)[0] = "x"
    val ints: MutableList<Int> = mutableListOf(1)
    (ints as MutableList<Any?>)[0] = "x"

    pick(texts)
    scalars(longs, doubles, ints, Box(1L))
    Holder(texts)
    return "OK"
}
