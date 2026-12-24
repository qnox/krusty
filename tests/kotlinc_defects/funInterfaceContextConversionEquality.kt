// LANGUAGE: +ContextParameters +CallableReferencesToContextual

fun interface Named {
    fun name(): String
}

fun named(f: Named): Named = f

context(prefix: String)
fun prefixed(): String = prefix + "!"

fun box(): String {
    val first: Named = context("A") { named(::prefixed) }
    val equal: Named = context("A") { named(::prefixed) }
    val different: Named = context("B") { named(::prefixed) }
    if (first.name() != "A!" || different.name() != "B!") return "FAIL names"
    return "equal=${first == equal} different=${first == different}"
}
