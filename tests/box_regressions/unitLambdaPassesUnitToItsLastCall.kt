// The last call of a lambda declared to return `Unit` infers its result as `Unit` when only that
// call's lambdas constrain it. What the inner lambda produced is then `Unit`, which `gen` observes.
var last: Any? = null

fun <T> gen(action: () -> T): T {
    val result = action()
    last = result
    return result
}

fun <T : CharSequence> chars(action: () -> T): T = gen(action)

fun <T> nullable(action: () -> T): T? = gen(action)

fun <T> seeded(seed: T, action: () -> T): T = gen(action)

fun <T> either(first: () -> T, second: () -> T): T = gen(first).also { second() }

fun <T : Any> tapped(action: () -> T, tap: (T) -> Unit): T = gen(action).also(tap)

fun <S, T : S> Iterable<T>.folded(operation: (S, T) -> S): S {
    var result: S = first()
    for (item in this) result = operation(result, item)
    last = result
    return result
}

fun unit(action: () -> Unit) = action()

fun <R> pass(action: () -> R): R = action()

fun s(): String = "s"

fun observed(block: () -> Unit): Any? {
    last = null
    block()
    return last
}

fun direct(): Unit = gen { s() }

fun check(flag: Boolean, x: String?): String {
    if (observed { unit { gen { s() } } } != Unit) return "direct tail"
    if (observed { direct() } != Unit) return "expression body"
    if (observed { unit { gen { gen { s() } } } } != Unit) return "nested"
    if (observed { unit { x.let { gen { s() } } } } != Unit) return "through let"
    if (observed { unit { if (flag) gen { s() } } } != if (flag) Unit else null) return "if without else"
    if (observed { unit { if (flag) gen { s() } else gen { s() } } } != Unit) return "if with else"
    if (observed { unit { when { flag -> gen { s() }; else -> s() } } } != if (flag) Unit else null) {
        return "when"
    }
    if (observed { unit { x?.let { null } ?: gen { s() } } } != Unit) return "elvis"
    var tapped = ""
    unit { tapped({ s() }) { tapped = "$it" } }
    if (tapped != "kotlin.Unit") return "lambda input: $tapped"

    if (observed { unit { chars { s() } } } != "s") return "bound excludes Unit"
    if (observed { unit { nullable { s() } } } != "s") return "nullable result"
    if (observed { unit { seeded("a") { s() } } } != "s") return "value argument"
    val typed: () -> String = { "t" }
    if (observed { unit { either({ s() }, typed) } } != "s") return "function value argument"
    if (observed { unit { either(::s) { s() } } } != "s") return "reference argument"
    if (observed { unit { either({ s() }, fun(): String = "t") } } != "s") return "anonymous fun"
    if (observed { unit { either({ s() }) { s() } } } != Unit) return "two lambdas"
    if (observed { unit { either(second = { s() }, first = { s() }) } } != Unit) return "named"
    if (observed { unit { gen<String> { s() } } } != "s") return "type argument"
    if (observed { unit { try { gen { s() } } finally { } } } != "s") return "try"
    if (observed { unit { gen { s() }; Unit } } != "s") return "statement"

    // The receiver bounds `S` from below through `T`, so the call does not take `Unit`.
    if (observed { unit { listOf(1, 2).folded { a, b -> a + b } } } != 4) return "bounded by the receiver"

    // A valueless return makes the result `Unit`, and the tail still infers from its own lambda.
    if (observed { pass { if (flag) return@pass; gen { s() } }; Unit } != if (flag) null else "s") {
        return "valueless return"
    }
    val label: () -> Unit = {
        val inferred = l@ {
            if (flag) return@l
            gen { s() }
        }
        inferred()
    }
    if (observed(label) != if (flag) null else "s") return "labelled literal"
    return "OK"
}

fun box(): String {
    val set = check(true, "x")
    if (set != "OK") return "flag set, $set"
    val unset = check(false, "x")
    return if (unset == "OK") "OK" else "flag unset, $unset"
}
