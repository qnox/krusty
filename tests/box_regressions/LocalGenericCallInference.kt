class Box<T>(val t: T)

class Value

class Buildee<T> {
    fun materialize(): T = Value() as T
}

fun <T> build(block: Buildee<T>.() -> Unit): Buildee<T> = Buildee<T>().apply(block)

fun <T> share(first: T, second: T) {}

fun built(): Buildee<Value> {
    val topLevel = build {
        share(Value(), materialize())
    }
    val local = build {
        fun <T> keep(first: T, second: T) {}
        keep(Value(), materialize())
    }
    val both: List<Buildee<Value>> = listOf(topLevel, local)
    return both.first()
}

// The builder's variable is the only evidence for `to`'s second parameter here.
fun <K, V> transform(transformer: (Set<K>) -> Map<K, V?>) {}

fun outerVariableAlone() {
    transform { ids -> mapOf("" to ids.first { true }) }
}

fun take(value: String) = value

fun <S, D : S> unreached() {
    fun <T : S> foo(): T = TODO()

    val x = foo() as D
}

fun box(): String {
    built()
    outerVariableAlone()
    fun <T> give(): T = "O" as T
    fun <T> id(x: T): T = x
    fun <T> wrap(x: T): Box<T> = Box(x)
    fun <T> count(vararg xs: T): List<T> = xs.toList()
    fun <T> again(x: T, n: Int): T = if (n == 0) x else again(x, n - 1)

    fun declared(): String = give()
    val assigned: String = give()
    val argument = take(give())
    val cast = give() as String?
    val long: Long = id(2)
    val boxed: Box<Any> = wrap("K")
    val none: List<Any> = count()
    val all = declared() + assigned + argument + cast + long + boxed.t + none.size + again("q", 2)
    return if (all == "OOOO2K0q") "OK" else all
}
