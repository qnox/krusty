// A returned `try` typed as the value class's box boxes its value in each branch, and a nested
// conditional there where it has merged.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String?)

fun branches(c: Boolean): Label? =
    try { if (c) Label(null) else Label("q") } catch (e: RuntimeException) { if (c) Label("d") else Label("e") }

fun orNull(c: Boolean): Label? =
    try { if (c) Label(null) else null } catch (e: RuntimeException) { Label("d") }

fun inside(c: Boolean): Label? =
    if (c) try { if (c) Label(null) else Label("i") } finally { } else Label("j")

fun box(): String {
    val got = "${branches(true)};${branches(false)};${orNull(true)};${orNull(false)};" +
        "${inside(true)};${inside(false)}"
    val expected = "Label(text=null);Label(text=q);Label(text=null);null;Label(text=null);Label(text=j)"
    return if (got == expected) "OK" else got
}
