// WITH_STDLIB
class ScopedBox<T>(var value: T)

inline fun <T> makeScopedBox(
    default: T,
    crossinline apply: T.() -> Unit = {}
): ScopedBox<T> {
    return ScopedBox(default).also { it.value.apply() }
}

inline fun <reified T> makeReifiedScopedBox(
    default: T,
    crossinline apply: T.() -> Unit = {}
): ScopedBox<T> {
    return ScopedBox(default).also { it.value.apply() }
}

class ScopedHolder {
    inline fun <T> wrap(
        default: T,
        crossinline apply: T.() -> Unit = {}
    ): ScopedBox<T> {
        return ScopedBox(default).also { it.value.apply() }
    }
}

interface ScopedConfig {
    companion object {
        val label: String
        init {
            var tmp = ""
            label = ScopedBox("O").also { tmp = it.value }.value + tmp.lowercase()
        }
    }
}

fun box(): String {
    var seen = ""
    val a = makeScopedBox("K") { seen = this }.value
    var b = ""
    val r = makeReifiedScopedBox("!") { b = this }
    var cSeen = ""
    val c = ScopedHolder().wrap("x") { cSeen = this }.value
    val cfg = ScopedConfig.label
    if (a != "K" || seen != "K" || b != "!" || r.value != "!" || c != "x" || cSeen != "x" || cfg != "Oo") {
        return "fail: $a/$seen/$b/${r.value}/$c/$cSeen/$cfg"
    }
    return "OK"
}
