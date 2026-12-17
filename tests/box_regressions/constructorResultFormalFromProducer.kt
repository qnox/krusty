interface Params<R>
interface Transformation<in B, out R>
sealed class XResult<out X>
typealias XTransformation<B, R> = Transformation<B, XResult<R>>

class ParametersRequest<B, out R>(
    val params: Params<out B>,
    val transformation: XTransformation<in B, R>,
)

class Requests<out R>(val parametersRequests: Collection<ParametersRequest<*, R>> = emptyList())

object IdTransformation : XTransformation<Any, Any>

@Suppress("UNCHECKED_CAST")
fun <R> idTransform(): XTransformation<R, R> = IdTransformation as XTransformation<R, R>

class ParametersQuery<R>(private val myParameters: Params<out R>) {
    fun decompose(): Requests<R> =
        Requests(parametersRequests = listOf(ParametersRequest(myParameters, idTransform())))
}

class Mapped<B, out R>(val values: List<B>, val transform: (B) -> R) {
    fun first(): R = transform(values[0])
}

fun <T> identityFunction(): (T) -> T = { it }

class Both<B, D, out R>(val b: B, val d: D, val f: (B) -> R, val g: (D) -> R) {
    fun second(): R = g(d)
}

fun box(): String {
    val requests = ParametersQuery<String>(object : Params<String> {}).decompose()
    if (requests.parametersRequests.size != 1) return "requests"

    val mapped = Mapped(listOf("O"), identityFunction())
    val first: String = mapped.first()
    // A producer's result must not fix a variable that a postponed lambda also constrains:
    // `R` is the join of the lambda's `Any` and the producer's `Int`, never just `Int`.
    val both = Both("s", 1, { x: String -> x as Any }, identityFunction())
    if (both.second() != 1) return "both"
    return first + "K"
}
