// An inherited interface default and an interface-delegation member are the fake overrides of
// their supertypes, so a class writes them in supertype order: the default's forwarder before the
// delegated members when its interface is listed first, after them when it is listed second.
interface Value {
    fun unwrap(): Any

    fun text(): String = "text"

    fun number(): Int = 1
}

interface Source {
    fun read(): Int
}

class ListedFirst(
    private val map: Map<String, Value>,
) : Value,
    Map<String, Value> by map {
    override fun unwrap(): Any = map
}

class ListedLast(
    private val map: Map<String, Value>,
) : Map<String, Value> by map,
    Value {
    override fun unwrap(): Any = map
}

class PlainFirst(
    private val source: Source,
) : Value,
    Source by source {
    override fun unwrap(): Any = source
}

class PlainLast(
    private val source: Source,
) : Source by source,
    Value {
    override fun unwrap(): Any = source
}

fun box(): String {
    val map = mapOf("k" to object : Value {
        override fun unwrap(): Any = 0
    })
    val source =
        object : Source {
            override fun read(): Int = 7
        }
    val first = ListedFirst(map)
    val last = ListedLast(map)
    if (first.text() != "text" || first.number() != 1 || first.size != 1) return "Fail: first"
    if (last.text() != "text" || last.number() != 1 || last["k"] == null) return "Fail: last"
    val plainFirst = PlainFirst(source)
    val plainLast = PlainLast(source)
    if (plainFirst.read() != 7 || plainFirst.text() != "text") return "Fail: plain first"
    if (plainLast.read() != 7 || plainLast.number() != 1) return "Fail: plain last"
    return "OK"
}
