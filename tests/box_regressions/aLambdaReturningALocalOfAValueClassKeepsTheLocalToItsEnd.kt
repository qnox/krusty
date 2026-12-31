// WITH_STDLIB
// OPTIONAL_JVM_INLINE_ANNOTATION

// A local that a lambda returns boxed is in scope until the lambda returns.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Long)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String)

@Suppress("UNCHECKED_CAST")
fun <T> unchecked(value: Any?): T = value as T

fun count(value: Long): Count = Count(value)

fun run(block: () -> Any?): Any? = block()

fun interface Source {
    fun next(): Any?
}

fun local(): Any? = run { val made: Count = count(1); made }
fun generic(boxed: Any): Any? = run { val made: Count = unchecked(boxed); made }
fun text(): Any? = run { val made: Label = unchecked(Label("a")); made }
fun nothing(): Any? = run { val made: Label? = null; made }
fun early(first: Boolean): Any? = run { val one = count(1); if (first) return@run one; val two = count(2); two }
fun nested(): Any? = run { val outer = count(1); run { val inner = outer; inner }; outer }
fun converted(): Any? = Source { val made = count(1); made }.next()

fun box(): String {
    val one: Any = Count(1)
    if (local() != one) return "local"
    if (generic(one) != one) return "generic"
    if (text() != Label("a")) return "text"
    if (nothing() != null) return "nothing"
    if (early(true) != one || early(false) != Count(2)) return "early"
    if (nested() != one) return "nested"
    if (converted() != one) return "converted"
    return "OK"
}
