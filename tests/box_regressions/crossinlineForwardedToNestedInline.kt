interface MergerItem {
    val label: String
}

class TextItem(override val label: String) : MergerItem

class SublistMerger<A : Any>(initial: List<A>, val dest: MutableList<A>) {
    var rem: List<A> = initial

    inline fun merge(create: (List<A>) -> A?) {
        val item = create(rem)
        if (item != null) {
            dest.add(item)
        }
    }

    fun finish() {}
}

fun <A : Any> List<A>.mergeInto(dest: MutableList<A>, f: SublistMerger<A>.() -> Unit) {
    val merger = SublistMerger(this, dest)
    merger.f()
    merger.finish()
}

fun <A : Any> List<A>.mergeWith(f: SublistMerger<A>.() -> Unit): List<A> {
    val dest = mutableListOf<A>()
    mergeInto(dest, f)
    return dest
}

inline fun <A : Any> List<A>.mergeOnly(crossinline create: (List<A>) -> A?): List<A> =
    mergeWith { merge(create) }

inline fun <P : Any> List<P>.mergeSpecific(crossinline mergeTargets: (List<P>) -> P): P {
    val xs = mergeOnly { mergeTargets(it) }
    return xs.first()
}

fun takeUnit(f: () -> Unit) {
    f()
}

fun takeString(f: () -> String): String = f()

inline fun innerApply(create: (String) -> String): String = create("x")

inline fun outerUnit(crossinline create: (String) -> String) {
    takeUnit { innerApply(create) }
}

inline fun callerUnit(crossinline mergeTargets: (String) -> String) {
    outerUnit { mergeTargets(it) }
}

inline fun <T, R> List<T>.mapEach(transform: (T) -> R): List<R> {
    val out = mutableListOf<R>()
    for (item in this) {
        val mapped = transform(item)
        out.add(mapped)
    }
    return out
}

inline fun outerMap(crossinline create: (String) -> String): String =
    takeString { listOf("m").mapEach(create)[0] }

inline fun callerMap(crossinline f: (String) -> String): String =
    outerMap { f(it) }

interface ForwardStep {
    fun step(): String
}

inline fun outerAnon(crossinline create: (String) -> String): String =
    object : ForwardStep {
        override fun step(): String = innerApply(create)
    }.step()

inline fun callerAnon(crossinline f: (String) -> String): String =
    outerAnon { f(it) }

fun box(): String {
    val items: List<MergerItem> = listOf(TextItem("a"), TextItem("b"))
    val merged = items.mergeSpecific { list ->
        TextItem(list.joinToString("+") { it.label })
    }
    if (merged.label != "a+b") return "FAIL1:${merged.label}"

    var unitSeen = ""
    callerUnit { unitSeen = it; it }
    if (unitSeen != "x") return "FAIL2:$unitSeen"

    val mapped = callerMap { "map:$it" }
    if (mapped != "map:m") return "FAIL3:$mapped"

    val anon = callerAnon { "anon:$it" }
    if (anon != "anon:x") return "FAIL4:$anon"

    return "OK"
}
