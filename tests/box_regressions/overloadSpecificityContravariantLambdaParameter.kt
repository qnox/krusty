// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmName` is a JVM-only annotation; the overloads share one erased JVM signature and other targets have no equivalent. The same choice runs on every target in overloadSpecificityContravariantLambdaParameterDistinctReturns.

// A generic overload whose lambda parameter type is a type variable of its own is less specific
// than the overload that fixes that parameter at the variable's bound.
@kotlin.jvm.JvmName("catchItBase")
inline fun <A> catchIt(block: () -> A, catch: (Throwable) -> A): A =
    try { block() } catch (t: Throwable) { catch(t) }

@kotlin.jvm.JvmName("catchItT")
inline fun <reified T : Throwable, A> catchIt(block: () -> A, catch: (T) -> A): A =
    try { block() } catch (t: Throwable) { if (t is T) catch(t) else throw t }

open class X

@kotlin.jvm.JvmName("pickX")
fun pick(c: (X) -> Unit): String = "X"

@kotlin.jvm.JvmName("pickT")
fun <T> pick(c: (T) -> Unit): String = "T"

@kotlin.jvm.JvmName("pickGenericFirst")
fun <T> pickReversed(c: (T) -> Unit): String = "T"

@kotlin.jvm.JvmName("pickReversedX")
fun pickReversed(c: (X) -> Unit): String = "X"

fun xHandler(x: X) {}

fun box(): String {
    // A type variable without a declared bound is reached only through a contravariant position
    // as well, so the overload over `X` is the more specific one.
    val handler: (X) -> Unit = {}
    if (pick { x: X -> } != "X") return "fail lambda"
    if (pick(handler) != "X") return "fail value"
    if (pick(::xHandler) != "X") return "fail reference"
    if (pickReversed { x: X -> } != "X") return "fail reversed lambda"
    if (pickReversed(handler) != "X") return "fail reversed value"

    if (catchIt({ 1 }, { 2 }) != 1) return "fail value"
    if (catchIt({ error("x"); 1 }, { 3 }) != 3) return "fail handler"
    val typed = catchIt<IllegalStateException, Int>({ error("x") }, { 4 })
    if (typed != 4) return "fail typed: $typed"
    return "OK"
}
