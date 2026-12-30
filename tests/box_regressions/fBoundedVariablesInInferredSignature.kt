interface BaseP<out T : Any?, out A : BaseP<T, A>>
interface PN<out T : Any?> : BaseP<T, PN<T>>
interface CPN<out T> : PN<T>, BaseC<T, PN<T>, CPN<T>>
interface BaseC<out T, out A : BaseP<T, A>, out C : BaseC<T, A, C>> : BaseP<T, A>

class Plant<T>(val value: T) : PN<T>
class Creator<S, T, A : BaseP<T, A>, C : BaseC<T, A, C>>

fun <V, A : BaseP<V, A>> take(a: A): Int = 1
fun <V, A : BaseP<V, A>> run(f: () -> A, g: (A) -> Unit): Int = 2
fun <V, A : BaseP<V, A>, C : BaseC<V, A, C>> contains(
    f: (String) -> Creator<String, V, A, C>,
    g: C.() -> Unit,
): Int = 3

// A variable no argument constrains is still open inside the bound of another one: `PN<W>` is a
// `BaseP<W, PN<W>>` for any `W`, nullable or not.
fun <W> boundFromArgument(b: PN<W>) = take(b)

fun <W> boundFromPostponedLambdas(b: PN<W>, g: (PN<W>) -> Unit) = run({ b }, g)

// `C` has only the upper constraint of the lambda's receiver here; its own bound is no violation.
fun <W> boundFromReceiverLambda(g: PN<W>.() -> Unit) =
    contains({ _ -> null as Creator<String, W, PN<W>, CPN<W>> }, g)

fun box(): String {
    if (boundFromArgument(Plant<String?>(null)) != 1) return "fail argument"
    if (boundFromPostponedLambdas(Plant("x")) {} != 2) return "fail lambdas"
    if (boundFromReceiverLambda<String> {} != 3) return "fail receiver"
    return "OK"
}
