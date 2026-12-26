class OpResult(val message: String?)

fun work() {}

fun outcome(): OpResult =
    runCatching { work() }.fold(
        onSuccess = { OpResult(null) },
        onFailure = { e -> OpResult(e.message ?: e.toString()) },
    )

fun box(): String {
    if (outcome().message != null) return "fail"
    return "OK"
}
