open class Base(val parent: Base?) {
    fun describe(): String = if (parent == null) "root" else "child"
}

open class GenericBase(val items: List<String>, val extra: Base?) {
    fun summary(): String = items.joinToString(",") + ":" + (extra?.describe() ?: "none")
}

fun makeDirectNull(): Base = object : Base(null) {}

fun makeParenNull(): Base = object : Base((null)) {}

fun makeCastNull(): Base = object : Base(null as Base?) {}

fun makeSafeCastNull(): Base = object : Base(null as? Base) {}

fun makeGenericNull(items: List<String>): GenericBase = object : GenericBase(items, null) {}

fun makeGenericNamedNull(items: List<String>): GenericBase =
    object : GenericBase(extra = null, items = items) {}

fun box(): String {
    val a = makeDirectNull().describe()
    if (a != "root") return "a=$a"
    val b = makeParenNull().describe()
    if (b != "root") return "b=$b"
    val c = makeCastNull().describe()
    if (c != "root") return "c=$c"
    val c2 = makeSafeCastNull().describe()
    if (c2 != "root") return "c2=$c2"
    val items = listOf("alpha", "beta")
    val d = makeGenericNull(items).summary()
    if (d != "alpha,beta:none") return "d=$d"
    val e = makeGenericNamedNull(items).summary()
    if (e != "alpha,beta:none") return "e=$e"
    return "OK"
}
