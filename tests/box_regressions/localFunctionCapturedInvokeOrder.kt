interface StringCallback {
    val cb: (String) -> Boolean
}

interface StringRunner {
    fun run(s: String): Boolean
}

interface StringMapper {
    val mapper: (String) -> String
}

interface OrderedWithDirectRead {
    val cb: (String) -> String
    val after: String
}

interface ValueHolder {
    val y: String
}

interface ConstructorAndMethod {
    val cb: (String) -> String
    fun run(s: String): String
}

interface Invoker {
    operator fun invoke(value: String): String
}

class TagInvoker(private val tag: String) : Invoker {
    override operator fun invoke(value: String): String = tag + ":" + value
}

class PairBox(val x: String)

class Sink {
    var text: String = ""
}

interface DestructureAndMethod {
    val value: String
    fun also(): String
}

fun makePrefixCallback(prefix: () -> String): StringCallback {
    fun helper(x: String): Boolean = x.startsWith(prefix())
    return object : StringCallback {
        override val cb: (String) -> Boolean = ::helper
    }
}

fun makeReverseOrderMapper(
    first: () -> String,
    second: () -> String,
    suffix: String,
): StringMapper {
    fun format(x: String): String = second() + x + first() + suffix
    return object : StringMapper {
        override val mapper: (String) -> String = ::format
    }
}

fun makeImplicitExtensionRunner(prefix: String.() -> Boolean): StringRunner {
    fun String.helper(): Boolean = prefix()
    return object : StringRunner {
        override fun run(s: String): Boolean = s.helper()
    }
}

fun makeOperatorInvokeMapper(tag: String): StringMapper {
    val invoker = TagInvoker(tag)
    fun transform(x: String): String = invoker(x)
    return object : StringMapper {
        override val mapper: (String) -> String = ::transform
    }
}

fun makeOrderWithDirectRead(p: () -> String, extra: String): OrderedWithDirectRead {
    fun helper(s: String): String = p() + s
    return object : OrderedWithDirectRead {
        override val cb: (String) -> String = ::helper
        override val after: String = extra
    }
}

fun makeConstructorDirectCall(p: () -> String): ValueHolder {
    fun helper(s: String): String = p() + s
    return object : ValueHolder {
        override val y: String = helper("x")
    }
}

fun makeConstructorAndMethodUse(p: () -> String): ConstructorAndMethod {
    fun helper(s: String): String = p() + s
    return object : ConstructorAndMethod {
        override val cb: (String) -> String = ::helper
        override fun run(s: String): String = helper(s)
    }
}

fun makeDestructureInInit(prefix: () -> String): ValueHolder {
    operator fun PairBox.component1(): String = prefix() + ":" + x
    return object : ValueHolder {
        override val y: String
        init {
            val (a) = PairBox("ok")
            y = a
        }
    }
}

fun makeDestructureInitAndMethod(prefix: () -> String): DestructureAndMethod {
    operator fun PairBox.component1(): String = prefix() + ":" + x
    return object : DestructureAndMethod {
        override val value: String
        init {
            val (a) = PairBox("i")
            value = a
        }
        override fun also(): String {
            val (b) = PairBox("m")
            return b
        }
    }
}

fun makeOperatorPlusInInit(prefix: () -> String): ValueHolder {
    operator fun PairBox.plus(other: String): String = prefix() + ":" + x + ":" + other
    return object : ValueHolder {
        override val y: String = PairBox("a") + "b"
    }
}

fun makePlusAssignInInit(prefix: () -> String): String {
    val sink = Sink()
    operator fun PairBox.plusAssign(other: String) {
        sink.text = prefix() + ":" + x + ":" + other
    }
    val obj = object : ValueHolder {
        override val y: String
        init {
            val box = PairBox("a")
            box += "b"
            y = "done"
        }
    }
    return obj.y + ":" + sink.text
}

fun box(): String {
    val c1 = makePrefixCallback { "hel" }
    if (!c1.cb("hello") || c1.cb("world")) return "FAIL1"

    val c2 = makeReverseOrderMapper({ "B" }, { "A" }, "!")
    if (c2.mapper("-") != "A-B!") return "FAIL2"

    val c3 = makeImplicitExtensionRunner { startsWith("ok") }
    if (!c3.run("okay") || c3.run("no")) return "FAIL3"

    val c4 = makeOperatorInvokeMapper("k")
    if (c4.mapper("v") != "k:v") return "FAIL4"

    val c5 = makeOrderWithDirectRead({ "P" }, "Z")
    if (c5.cb("Q") + c5.after != "PQZ") return "FAIL5"

    val c6 = makeConstructorDirectCall { "C" }
    if (c6.y != "Cx") return "FAIL6"

    val c7 = makeConstructorAndMethodUse { "M" }
    if (c7.cb("1") + c7.run("2") != "M1M2") return "FAIL7"

    val c8 = makeDestructureInInit { "D" }
    if (c8.y != "D:ok") return "FAIL8"

    val c9 = makeDestructureInitAndMethod { "DM" }
    if (c9.value + "|" + c9.also() != "DM:i|DM:m") return "FAIL9"

    val c10 = makeOperatorPlusInInit { "P" }
    if (c10.y != "P:a:b") return "FAIL10"

    if (makePlusAssignInInit { "PA" } != "done:PA:a:b") return "FAIL11"

    return "OK"
}
