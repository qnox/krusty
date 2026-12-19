interface MergerItem {
    val label: String
}

class TextItem(override val label: String) : MergerItem

class NumberItem(val number: Int) : MergerItem {
    override val label: String = number.toString()
}

class SublistMerger<A : Any>(initial: List<A>, val dest: MutableList<A>) {
    var rem: List<A> = initial

    inline fun <reified R : A> merge(create: (List<R>) -> A?) {
        val sp = rem.filterIsInstance<R>()
        create(sp)?.let { dest.add(it) }
    }

    fun finish() {}
}

fun <A : Any> List<A>.mergeInto(dest: MutableList<A>, f: SublistMerger<A>.() -> Unit) {
    SublistMerger(this, dest).apply {
        f()
        finish()
    }
}

fun <A : Any> List<A>.mergeWith(f: SublistMerger<A>.() -> Unit): List<A> =
    mutableListOf<A>().also { dest -> mergeInto(dest, f) }

inline fun <A : Any, reified R : A> List<A>.mergeOnly(crossinline create: (List<R>) -> A?): List<A> =
    mergeWith { merge<R>(create) }

inline fun <P : Any, reified T : P> List<P>.mergeSpecific(crossinline mergeTargets: (List<T>) -> P): P {
    val xs = mergeOnly<_, T> { mergeTargets(it) }
    return xs.first()
}

fun takeString(f: () -> String): String = f()

inline fun innerApply(create: (String) -> String): String = create("x")

inline fun outerMap(crossinline create: (String) -> String): String =
    takeString { listOf("m").map(create).single() }

inline fun callerMap(crossinline f: (String) -> String): String =
    outerMap { f(it) }

inline fun outerDefault(tag: String = "a", crossinline create: (String) -> String): String =
    takeString { tag + ":" + innerApply(create) }

fun box(): String {
    val items: List<MergerItem> = listOf(NumberItem(1), TextItem("a"), TextItem("b"))
    val merged = items.mergeSpecific<MergerItem, TextItem> { list ->
        TextItem(list.joinToString("+") { it.label })
    }
    if (merged.label != "a+b") return "FAIL1:${merged.label}"

    val mapped = callerMap { "map:$it" }
    if (mapped != "map:m") return "FAIL2:$mapped"

    val defaulted = outerDefault { "def:$it" }
    if (defaulted != "a:def:x") return "FAIL3:$defaulted"

    return "OK"
}
