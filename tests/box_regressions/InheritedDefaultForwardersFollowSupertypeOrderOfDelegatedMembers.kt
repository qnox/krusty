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

interface V {
    fun u(): Any

    fun t(): String = "t"

    fun n(): Int = 1
}

interface S {
    fun r(): Int

    val q: String
}

interface V2 : V {
    override fun t(): String = "2"

    fun z(): Int = 1
}

class F(
    val c: S,
) : V,
    S by c,
    V2 {
    override fun u(): Any = 1
}

class I(
    val c: S,
) : V,
    V2,
    S by c {
    override fun u(): Any = 1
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
    val s =
        object : S {
            override fun r(): Int = 5

            override val q: String = "q"
        }
    val f = F(s)
    if (f.t() != "2" || f.n() != 1 || f.r() != 5 || f.q != "q" || f.z() != 1) return "Fail: F"
    val i = I(s)
    if (i.t() != "2" || i.n() != 1 || i.r() != 5 || i.q != "q" || i.z() != 1) return "Fail: I"
    return "OK"
}
