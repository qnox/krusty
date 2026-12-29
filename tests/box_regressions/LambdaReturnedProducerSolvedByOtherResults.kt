// A lambda with no function type from its context relates all its returned values to one result,
// so a returned producer nothing else constrains (`none()`) takes the result the other values
// solve, whichever of them comes first.
fun <E> none(): List<E> = emptyList()

var flag = true

fun invoke(lambda: Any): Any = (lambda as () -> Any)()

fun box(): String {
    val early = x@{
        if (flag) return@x none()
        listOf("OK")
    }
    val late = x@{
        if (flag) return@x listOf("OK")
        none<String>()
    }
    val tail = x@{
        if (flag) return@x listOf("OK")
        none()
    }
    // The producer keeps its own classifier: the result is `List<String>`, not `MutableList<String>`.
    val widened = x@{
        if (flag) return@x none()
        mutableListOf("OK")
    }
    val asArgument = invoke(x@{
        if (flag) return@x listOf("OK")
        none<String>()
    })
    val earlyResult: List<String> = early()
    if (earlyResult.isNotEmpty()) return "fail early"
    val lateResult: List<String> = late()
    val tailResult: List<String> = tail()
    if (lateResult != listOf("OK") || tailResult != listOf("OK")) return "fail late"
    val widenedResult: List<String> = widened()
    if (widenedResult != listOf<String>()) return "fail widened"
    return if (asArgument == listOf("OK")) "OK" else "fail argument"
}
