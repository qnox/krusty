fun interface Interceptor {
    fun intercept(chain: String): String

    companion object {
        inline operator fun invoke(crossinline block: (chain: String) -> String): Interceptor =
            Interceptor { block(it) }
    }
}

fun interface Named {
    fun name(x: String): String

    companion object {
        operator fun invoke(x: Int): String = "int$x"

        operator fun invoke(block: (String, String) -> String): String = "two"

        operator fun invoke(block: (String) -> Int): String = "companion"
    }
}

fun interface Source<T> {
    fun get(): T

    companion object {
        operator fun <T> invoke(block: () -> T): String = "companion"
    }
}

fun interface Extended {
    fun get(): String

    companion object
}

operator fun Extended.Companion.invoke(block: () -> String): String = "extension"

fun interface Typed<T> {
    fun get(): T

    companion object {
        operator fun <T> invoke(block: () -> Int): String = "companion"
    }
}

fun interface Boxed<T> {
    fun get(): T

    companion object {
        operator fun <T> invoke(block: () -> Int): String = "invoked"
    }
}

fun interface Mapper {
    fun map(x: Any?): Any?

    companion object {
        operator fun invoke(block: Any?): String = "mapper"
    }
}

fun interface Echo {
    fun echo(x: String): String

    companion object {
        operator fun invoke(block: (String) -> String): String = "echo"
    }
}

fun interface Nullish {
    fun f(x: Int): Any?

    companion object {
        operator fun invoke(b: Any?): String = "nullish"
    }
}

fun shown(x: Any?): String = if (x is String) x else "constructed"

fun fromInitializer(f: (Int) -> Int): String {
    val fn: ((Int) -> Int)? = f
    return shown(Nullish(fn))
}

fun afterCheck(fn: ((Int) -> Int)?): String = if (fn != null) shown(Nullish(fn)) else "-"

fun initializerThenCheck(f: (Int) -> Int): String {
    val fn: ((Int) -> Int)? = f
    return if (fn != null) shown(Nullish(fn)) else "-"
}

// A copy of a local known non-null only from its initializer is still the nullable function.
fun copied(f: (Int) -> Int): String {
    val fn: ((Int) -> Int)? = f
    val h = fn
    var i = fn
    val j = h
    return shown(Nullish(h)) + " " + shown(Nullish(i)) + " " + shown(Nullish(j))
}

fun copiedThenAssigned(f: (Int) -> Int): String {
    val fn: ((Int) -> Int)? = f
    var h = fn
    h = f
    return shown(Nullish(h))
}

val property = Named { x -> x }

fun add(interceptor: Interceptor) = interceptor.intercept("K")

inline fun addLambda(crossinline block: (String) -> String) =
    add(Interceptor { chain -> block(chain) })

fun box(): String {
    val identity: (String) -> String = { it }
    if (addLambda { "O" + it } != "OK") return "interceptor"
    if (Named(1) != "int1") return "value"
    if (Named { x, y -> x + y } != "two") return "arity"
    if (Named { x -> x }.name("a") != "a") return "lambda"
    if (Named(identity).name("b") != "b") return "function value"
    if (property.name("c") != "c") return "property"
    if (Source { 1 }.get() != 1) return "generic"
    if (Extended { "e" }.get() != "e") return "extension"
    val number: () -> Int = { 1 }
    if (Typed<String>(number) != "companion") return "explicit argument"
    if (Typed<Int>(number).get() != 1) return "explicit fit"
    val one: () -> Int = { 1 }
    if (Boxed<String>(one) != "invoked") return "unfit type argument"
    if (Mapper(identity) != "mapper") return "unfit parameter"
    if ((Echo) { it } != "echo") return "parenthesized"
    val increment: (Int) -> Int = { it + 1 }
    if (fromInitializer(increment) != "nullish") return "initializer cast"
    if (afterCheck(increment) != "constructed") return "checked"
    if (initializerThenCheck(increment) != "constructed") return "initializer then check"
    if (copied(increment) != "nullish nullish nullish") return "copied: " + copied(increment)
    if (copiedThenAssigned(increment) != "constructed") return "copy assigned"
    return "OK"
}
