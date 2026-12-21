// An inline extension whose call omits a default inlines the compiled `$default` stub with its
// mask, as kotlinc does, for top-level and member extensions alike, default lambdas included.
inline fun Int.plusScaled(step: Int, scale: Int = 2): Int = this + step * scale

inline fun Int.withBlock(a: Int, block: () -> Int = { 3 }): Int = this + a + block()

inline fun <T> T.applyTo(n: Int = 1, f: (T) -> Int): Int = f(this) + n

class C {
    private inline fun Int.addTo(base: Int, factor: Int = 3): Int = this * factor + base

    private inline fun String.tag(prefix: String = "<", f: (String) -> String = { it }): String =
        prefix + f(this)

    fun go(x: Int): Int = x.addTo(1) + x.addTo(1, 2)

    fun tags(): String = "a".tag() + "b".tag(">") + "c".tag("[") { it.uppercase() }
}

fun skip(x: Int): Int = x.plusScaled(1)

fun give(x: Int): Int = x.plusScaled(1, 3)

fun blocks(): Int = 1.withBlock(2) + 1.withBlock(2) { 10 }

fun applied(): Int = 5.applyTo { it * 2 } + 5.applyTo(3) { it }

fun box(): String {
    if (skip(4) != 6) return "FAIL skip"
    if (give(4) != 7) return "FAIL give"
    if (C().go(2) != 7 + 5) return "FAIL go"
    if (blocks() != 6 + 13) return "FAIL blocks"
    if (applied() != 11 + 8) return "FAIL applied"
    if (C().tags() != "<a>b[C") return "FAIL tags"
    return "OK"
}
