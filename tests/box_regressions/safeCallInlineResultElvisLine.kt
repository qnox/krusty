fun orMissing(result: Result<String>?): String {
    return result?.getOrThrow() ?: "missing"
}

fun completed(): Result<String> = Result.success("OK")

fun box(): String {
    if (orMissing(null) != "missing") return "null receiver"
    return orMissing(completed())
}
