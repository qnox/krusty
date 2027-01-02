fun top(): Boolean = true

fun name(value: Any): String? = value::class.simpleName

class P(val n: Number = if (top()) 1 else 2L)

fun f(n: Any = if (top()) 1 else 2L): Any = n

fun nestedElse(c: Boolean, d: Boolean): Any = if (c) if (d) 1 else 2L else 3

fun nestedBlock(c: Boolean, d: Boolean): Any = if (c) { if (d) 1 else 2L } else "z"

fun nestedWhen(c: Boolean, d: Boolean): Any = when { c -> if (d) 1 else 2L; else -> "z" }

fun elvisFallback(c: Boolean, s: String?): Any = s ?: if (c) 1 else 2L

fun lambdaResult(c: Boolean): () -> Number = { if (c) 1 else 2L }

fun lambdaLocal(c: Boolean): () -> Number = { val q = 3; if (c) 1 else 2L }

fun anonymousFunction(c: Boolean): () -> Number = fun(): Number { return if (c) 1 else 2L }

// A lambda whose result a call's type variable still owns adapts the literal to its sibling.
fun <T> run(block: () -> T): T = block()

fun callOwnedLambda(c: Boolean): Any = run { if (c) 1 else 2L }

// An undeclared conditional and a call argument still adapt it.
fun undeclared(c: Boolean) = if (c) 1 else 2L

fun argument(c: Boolean): String? = name(if (c) 1 else 2L)

// An elvis inside a branch takes the type of its other operand, as a call does.
fun elvisInBranch(c: Boolean, l: Long?): Any {
    val x: Number = if (c) l ?: 7 else 1
    return x
}

// The value stored through `set` is a call argument.
fun arrayElement(c: Boolean): Any {
    val a = arrayOf<Number>(0)
    a[0] = if (c) 1 else 2L
    return a[0]
}

fun box(): String {
    val results = listOf(
        name(P().n),
        name(f()),
        name(nestedElse(true, true)),
        name(nestedBlock(true, true)),
        name(nestedWhen(true, true)),
        name(elvisFallback(true, null)),
        name(lambdaResult(true)()),
        name(lambdaLocal(true)()),
        name(anonymousFunction(true)()),
        name(callOwnedLambda(true)),
        name(undeclared(true)),
        argument(true),
        name(elvisInBranch(true, null)),
        name(arrayElement(true)),
    )
    val expected = listOf(
        "Int", "Int", "Int", "Int", "Int", "Int", "Int", "Int", "Int", "Long", "Long", "Long", "Long",
        "Long",
    )
    return if (results == expected) "OK" else results.toString()
}
