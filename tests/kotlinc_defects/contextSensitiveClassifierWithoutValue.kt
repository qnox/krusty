// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType

enum class Result { Passed }
class Passed
fun render(result: Result): String = if (result == Result.Passed) "OK" else "unexpected result"

fun box(): String {
    val result: Result = Passed
    if (render(result) != "OK") return "initializer"
    return render(Passed)
}
