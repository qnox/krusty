// `val parent = anchor?.parent` is non-null only when `anchor` was. A when guard
// `is File if anchor.prev is Table` therefore reads `anchor` as non-null, and the
// arm's second `prev` read does too. The properties stay open: only the receiver
// is smart-cast.

interface Element {
    val parent: Element?
    val prev: Element?
}

interface File : Element

interface Table : Element {
    val header: Word?
}

interface Word {
    val text: String
}

open class Base(
    override val parent: Element?,
    override val prev: Element?,
) : Element

class Doc(parent: Element?, prev: Element?) : Base(parent, prev), File

class Sheet(
    parent: Element?,
    prev: Element?,
    override val header: Word?,
) : Base(parent, prev), Table

class Literal(override val text: String) : Word

fun read(anchor: Element?): String {
    val parent = anchor?.parent
    return when (parent) {
        is File if anchor.prev is Table -> {
            val table = anchor.prev as Table
            val key = table.header ?: return "empty"
            key.text
        }
        else -> "other"
    }
}

fun box(): String {
    val word = Literal("lint")
    val sheet = Sheet(null, null, word)
    val doc = Doc(null, null)
    if (read(Base(doc, sheet)) != "lint") return "doc"
    if (read(null) != "other") return "null"
    if (read(Base(Base(null, null), null)) != "other") return "plain"
    if (read(Base(Doc(null, null), Sheet(null, null, null))) != "empty") return "empty"
    if (read(Base(Doc(null, null), Base(null, null))) != "other") return "sibling"
    return "OK"
}
