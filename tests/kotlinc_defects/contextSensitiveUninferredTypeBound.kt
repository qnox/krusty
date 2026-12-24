// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType

enum class Result { OK, OTHER }

fun <T : Result> choose(value: T): T = value

fun <T : Result> isOk(value: T): Boolean = value == OK

fun box(): String {
    if (!isOk(choose<Result>(OK))) return "explicit type"
    if (!isOk(choose(Result.OK))) return "qualified value"
    choose(OK)
    return "OK"
}
