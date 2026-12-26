// A generic overload whose lambda parameter type is a type variable of its own is less specific
// than the overload that fixes that parameter at the variable's bound.
@kotlin.jvm.JvmName("catchItBase")
inline fun <A> catchIt(block: () -> A, catch: (Throwable) -> A): A =
    try { block() } catch (t: Throwable) { catch(t) }

@kotlin.jvm.JvmName("catchItT")
inline fun <reified T : Throwable, A> catchIt(block: () -> A, catch: (T) -> A): A =
    try { block() } catch (t: Throwable) { if (t is T) catch(t) else throw t }

fun box(): String {
    if (catchIt({ 1 }, { 2 }) != 1) return "fail value"
    if (catchIt({ error("x"); 1 }, { 3 }) != 3) return "fail handler"
    val typed = catchIt<IllegalStateException, Int>({ error("x") }, { 4 })
    if (typed != 4) return "fail typed: $typed"
    return "OK"
}
