interface Signal {
    fun fire(): String
}

interface Helper {
    fun ping(): String
}

private var callback: Signal? = null

private fun install(signal: Signal) {
    callback = signal
}

open class AlarmShape(val mode: Mode) {
    enum class Mode { A, B }

    private var note: String = ""

    constructor(tag: String) : this(Mode.A) {
        install(object : Signal {
            override fun fire(): String = "$mode:${tick(tag)}"
        })
    }

    private fun tick(tag: String): String {
        note = tag
        return note
    }
}

open class ConsoleShape protected constructor(val initial: Signal) {
    private inner class Inner {
        fun label(): String = initial.fire()
    }

    constructor(prefix: String) : this(
        object : Signal {
            override fun fire(): String = "$prefix:delegated"
        }
    )

    fun readInner(): String = Inner().label()
}

open class SecondaryDefaultShape(val signal: Signal) {
    class Nested {
        fun tag(): String = "nested"
    }

    constructor(
        name: String,
        custom: Signal = object : Signal {
            override fun fire(): String = "sec-def:$name:${Nested().tag()}"
        },
    ) : this(custom)
}

open class PrimaryDefaultShape(
    val name: String,
    val signal: Signal = object : Signal {
        override fun fire(): String = "prim-def:$name"
    },
) {
    class Nested {
        fun tag(): String = "nested"
    }
}

open class BaseCarrier(val signal: Signal)

open class SuperArgShape(name: String) : BaseCarrier(
    object : Signal {
        override fun fire(): String = "super:$name"
    }
) {
    class Nested {
        fun tag(): String = "nested"
    }
}

open class PrimaryDelegateShape(name: String) : Helper by object : Helper {
    override fun ping(): String = "prim-del:$name"
} {
    class Nested {
        fun tag(): String = "nested"
    }
}

enum class EnumEntryArgShape(val label: String, val signal: Signal) {
    ONE(
        "enum-arg",
        object : Signal {
            override fun fire(): String = ONE.label
        },
    ),
    TWO(
        "enum-body",
        object : Signal {
            override fun fire(): String = TWO.label
        },
    ) {
        val extra: Signal = object : Signal {
            override fun fire(): String = "${TWO.label}:prop"
        }

        fun makeExtra(): Signal = object : Signal {
            override fun fire(): String = "${TWO.label}:fn"
        }

        override fun readBodySignals(): String = "${extra.fire()}|${makeExtra().fire()}"
    };

    class Nested {
        fun tag(): String = "enum-nested"
    }

    open fun readBodySignals(): String = ""
}

open class MethodBesidePrimaryDefaultShape(
    val name: String,
    val signal: Signal = object : Signal {
        override fun fire(): String = "meth-prim:$name"
    },
) {
    class Nested {
        fun tag(): String = "meth-nested"
    }

    fun helper(x: Int): Int = x + 1
}

open class TwoSecondaryCtorDefaultShape(val signal: Signal) {
    constructor(count: Int) : this(
        object : Signal {
            override fun fire(): String = "sec-count:$count"
        }
    )

    constructor(
        name: String,
        custom: Signal = object : Signal {
            override fun fire(): String = "two-sec:$name"
        },
    ) : this(custom)
}

fun defaultFirst(
    a: String,
    s: Signal = object : Signal {
        override fun fire(): String = "f1:$a"
    },
): String = s.fire()

fun defaultSecond(
    b: String,
    s: Signal = object : Signal {
        override fun fire(): String = "f2:$b"
    },
): String = s.fire()

fun String.extDefaultFirst(
    s: Signal = object : Signal {
        override fun fire(): String = object : Signal {
            override fun fire(): String = "e1:${this@extDefaultFirst}"
        }.fire()
    },
): String = s.fire()

fun String.extDefaultSecond(
    s: Signal = object : Signal {
        override fun fire(): String = object : Signal {
            override fun fire(): String = "e2:${this@extDefaultSecond}"
        }.fire()
    },
): String = s.fire()

fun box(): String {
    AlarmShape("ok")
    if (callback?.fire() != "A:ok") return "fail-alarm:${callback?.fire()}"
    val console = ConsoleShape("c")
    if (console.readInner() != "c:delegated") return "fail-console:${console.readInner()}"
    val secDef = SecondaryDefaultShape("s")
    if (secDef.signal.fire() != "sec-def:s:nested") return "fail-secdef:${secDef.signal.fire()}"
    val primDef = PrimaryDefaultShape("p")
    if (primDef.signal.fire() != "prim-def:p" || PrimaryDefaultShape.Nested().tag() != "nested") {
        return "fail-primdef"
    }
    val sup = SuperArgShape("x")
    if (sup.signal.fire() != "super:x" || SuperArgShape.Nested().tag() != "nested") {
        return "fail-super"
    }
    val pd = PrimaryDelegateShape("d")
    if (pd.ping() != "prim-del:d" || PrimaryDelegateShape.Nested().tag() != "nested") {
        return "fail-primdel"
    }
    if (EnumEntryArgShape.ONE.signal.fire() != "enum-arg"
        || EnumEntryArgShape.TWO.signal.fire() != "enum-body"
        || EnumEntryArgShape.Nested().tag() != "enum-nested"
    ) {
        return "fail-enum"
    }
    if (EnumEntryArgShape.TWO.readBodySignals() != "enum-body:prop|enum-body:fn") {
        return "fail-enum-read:${EnumEntryArgShape.TWO.readBodySignals()}"
    }
    val methPrim = MethodBesidePrimaryDefaultShape("mp")
    if (methPrim.signal.fire() != "meth-prim:mp" || methPrim.helper(4) != 5 || MethodBesidePrimaryDefaultShape.Nested().tag() != "meth-nested") {
        return "fail-methprim"
    }
    val twoSec1 = TwoSecondaryCtorDefaultShape(7)
    val twoSec2 = TwoSecondaryCtorDefaultShape("ts")
    if (twoSec1.signal.fire() != "sec-count:7" || twoSec2.signal.fire() != "two-sec:ts") {
        return "fail-twosec"
    }
    if (defaultFirst("one") != "f1:one" || defaultSecond("two") != "f2:two") {
        return "fail-funs"
    }
    if ("left".extDefaultFirst() != "e1:left" || "right".extDefaultSecond() != "e2:right") {
        return "fail-ext"
    }
    return "OK"
}
