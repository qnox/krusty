// MODULE: lib
package fixture

class Holder private constructor(val label: String, val summary: String, private val count: Int) {
    class Builder {
        var tag: String = "default"
    }

    constructor(vararg parts: String, init: Builder.() -> Unit = {}) : this(
        parts.joinToString(","),
        readTag(init),
        parts.size,
    )

    constructor(prefix: Int, vararg parts: String, suffix: String = "end") : this(
        "$prefix:" + parts.joinToString(","),
        suffix,
        parts.size,
    )

    companion object {
        private fun readTag(init: Builder.() -> Unit): String = Builder().apply(init).tag
    }
}

open class BaseConfig(val items: List<String>, val tag: String) {
    class Options {
        var tag: String = "base"
    }

    constructor(vararg items: String, configure: Options.() -> Unit = {}) : this(
        items.toList(),
        readTag(configure),
    )

    companion object {
        private fun readTag(configure: Options.() -> Unit): String = Options().apply(configure).tag
    }
}

// MODULE: main(lib)
package fixture

fun box(): String {
    val base = BaseConfig("s1", "s2")
    if (base.items != listOf("s1", "s2") || base.tag != "base") {
        return "base: ${base.items}/${base.tag}"
    }

    val zero = Holder()
    if (zero.label != "" || zero.summary != "default") return "zero: ${zero.label}/${zero.summary}"

    val one = Holder("a")
    if (one.label != "a" || one.summary != "default") return "one: ${one.label}/${one.summary}"

    val two = Holder("a", "b")
    if (two.label != "a,b" || two.summary != "default") return "two: ${two.label}/${two.summary}"

    val threeWithLambda = Holder("a", "b", "c") { tag = "custom" }
    if (threeWithLambda.label != "a,b,c" || threeWithLambda.summary != "custom") {
        return "threeWithLambda: ${threeWithLambda.label}/${threeWithLambda.summary}"
    }

    val arr = arrayOf("x", "y")
    val spread = Holder(*arr)
    if (spread.label != "x,y" || spread.summary != "default") {
        return "spread: ${spread.label}/${spread.summary}"
    }

    val namedDefault = Holder("m", "n", init = { tag = "named" })
    if (namedDefault.label != "m,n" || namedDefault.summary != "named") {
        return "namedDefault: ${namedDefault.label}/${namedDefault.summary}"
    }

    val leading = Holder(7, "p", "q")
    if (leading.label != "7:p,q" || leading.summary != "end") {
        return "leading: ${leading.label}/${leading.summary}"
    }

    val leadingExplicit = Holder(7, "p", "q", suffix = "done")
    if (leadingExplicit.label != "7:p,q" || leadingExplicit.summary != "done") {
        return "leadingExplicit: ${leadingExplicit.label}/${leadingExplicit.summary}"
    }

    return "OK"
}
