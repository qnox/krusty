// A local function or local class captures a value it only name-reads before 2.5.0, and not from
// 2.5.0. A `this` named `<this>` is not captured on either.
class Outer {
    fun member() = 1

    fun anonymousObject(): String = object {
        val name = this@Outer::member.name
    }.name

    fun anonymousObjectImplicit(): String = object {
        val name = ::member.name
    }.name
}

fun localFunction(p: String): String {
    fun read(): String {
        return p::length.name
    }
    return read()
}

fun localValue(): String {
    val s = "x"
    fun read() = s::length.name
    return read()
}

fun parameterDefault(p: String): String {
    fun read(q: String = p::length.name) = q
    return read()
}

fun nestedFunctions(p: String): String {
    fun outer(): String {
        fun inner() = p::length.name
        return inner()
    }
    return outer()
}

fun anonymousObject(p: String): String = object {
    val name = p::length.name
}.name

fun objectMethod(p: String): String = object {
    fun read() = p::length.name
}.read()

fun localClass(p: String): String {
    class Reader {
        fun read() = p::length.name
    }
    return Reader().read()
}

fun lambdaInObject(p: String): String = object {
    val read = { p::length.name }
    val name = read()
}.name

fun objectInFunction(p: String): String {
    fun read() = object {
        val name = p::length.name
    }.name
    return read()
}

fun labelledReceiverInObject(): String = with("x") {
    object {
        val name = ::length.name
    }.name
}

fun labelledThisInObject(): String = with("x") {
    object {
        val name = this@with::length.name
    }.name
}

fun labelledReceiverInFunction(): String = with("x") {
    fun read() = ::length.name
    read()
}

fun String.extensionObject(): String = object {
    val name = ::length.name
}.name

fun String.extensionFunction(): String {
    fun read() = this::length.name
    return read()
}

fun alsoRead(p: String): String {
    fun read() = p::length.name + p
    return read()
}

fun delegated(): String {
    val d by lazy { "x" }
    fun read() = d::length.name
    return read()
}

// A receiver that runs, unlike a plain read, still captures what it reads.
fun calledReceiver(p: String): String = object {
    fun read() = p.trim()::length.name
}.read()

fun calledReceiverInClass(p: String): String {
    class Reader {
        fun read() = p.trim()::length.name
    }
    return Reader().read()
}

fun castReceiver(p: Any): String = object {
    fun read() = (p as String)::length.name
}.read()

fun assertedReceiver(p: String?): String = object {
    fun read() = p!!::length.name
}.read()

// A name read is not a constant to metadata, even over a literal receiver.
fun literalReceiver(): String = object {
    val name = "s"::length.name
}.name

fun box(): String {
    val names = listOf(
        Outer().anonymousObject(),
        Outer().anonymousObjectImplicit(),
        localFunction("p"),
        localValue(),
        parameterDefault("p"),
        nestedFunctions("p"),
        anonymousObject("p"),
        objectMethod("p"),
        localClass("p"),
        lambdaInObject("p"),
        objectInFunction("p"),
        labelledReceiverInObject(),
        labelledThisInObject(),
        labelledReceiverInFunction(),
        "n".extensionObject(),
        "n".extensionFunction(),
        alsoRead("p"),
        delegated(),
        calledReceiver("p"),
        calledReceiverInClass("p"),
        castReceiver("p"),
        assertedReceiver("p"),
        literalReceiver(),
    )
    val expected = "member,member,length,length,length,length,length,length,length,length," +
        "length,length,length,length,length,length,lengthp,length," +
        "length,length,length,length,length"
    return if (names.joinToString(",") == expected) "OK" else names.toString()
}
