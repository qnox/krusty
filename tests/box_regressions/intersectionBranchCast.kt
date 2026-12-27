// A conditional whose branches join at several interfaces below one shared interface has that
// shared interface as its runtime class, so every branch casts to it, as kotlinc's does.
interface Node {
    fun name(): String
}

interface Styled : Node

interface Backed : Node

class Paragraph : Styled, Backed {
    override fun name() = "p"
}

class Link : Styled, Backed {
    override fun name() = "a"
}

fun ifJoin(wrap: Boolean): Node {
    val x = if (wrap) Paragraph() else Link()
    return x
}

fun whenJoin(n: Int): Node {
    val x = when (n) {
        0 -> Paragraph()
        1 -> Link()
        else -> Paragraph()
    }
    return x
}

fun tryJoin(): Node {
    val x = try {
        Paragraph()
    } catch (e: Exception) {
        Link()
    }
    return x
}

fun elvisJoin(p: Paragraph?): Node {
    val x = p ?: Link()
    return x
}

fun box(): String {
    val names = ifJoin(true).name() + whenJoin(1).name() + tryJoin().name() + elvisJoin(null).name()
    return if (names == "papa") "OK" else "fail: $names"
}
