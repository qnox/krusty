fun pending(): Result<String> = Result.success("OK")

fun orMissing(flag: Boolean, result: Result<String>?): String {
    run { if (flag) println() }
    return result?.getOrThrow() ?: "missing"
}

fun box(): String {
    if (orMissing(false, null) != "missing") return "null receiver"
    return orMissing(false, pending())
}
