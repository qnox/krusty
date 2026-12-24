// A `while` exits when its condition is false. `e != null && e !is Header` is false when `e`
// is null or a `Header`, so the value after the loop is `Header?`. Elvis leaves `Header`, and
// the key's text is the `String` the later `!`, empty list, and `dropLast` calls see.

interface Element {
    val parent: Element?
}

interface Header : Element {
    val key: Word?
}

interface Word {
    val text: String
}

class Plain(override val parent: Element?) : Element

class Table(override val parent: Element?, override val key: Word?) : Element, Header

class Literal(override val text: String) : Word

fun <T> none(): List<T> = emptyList()

fun complete(position: Element): String {
    var e: Element? = position
    while (e != null && e !is Header) e = e.parent
    val header = e ?: return "none"
    val key = header.key ?: return "empty"
    val full = key.text
    if (!full.startsWith("tool.ruff")) return "other"
    val raw = full.removePrefix("tool.ruff").trimStart('.')
    val parts = if (raw.isEmpty()) none() else raw.split('.')
    val prefix = if (parts.isEmpty()) none() else parts.dropLast(1)
    return if (prefix.isEmpty()) "root" else prefix.joinToString(".")
}

fun box(): String {
    val lint = Table(null, Literal("tool.ruff.lint.ru"))
    if (complete(Plain(lint)) != "lint") return "walk"
    if (complete(Plain(Plain(lint))) != "lint") return "nested"
    if (complete(Plain(null)) != "none") return "miss"
    if (complete(Table(null, null)) != "empty") return "nokey"
    if (complete(Table(null, Literal("other"))) != "other") return "prefix"
    if (complete(Table(null, Literal("tool.ruff"))) != "root") return "root"
    return "OK"
}
