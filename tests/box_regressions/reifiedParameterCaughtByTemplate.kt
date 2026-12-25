inline fun <reified E : Throwable> attempt(block: () -> Unit): String =
    try {
        block()
        "none"
    } catch (e: E) {
        "caught"
    }

fun fail(thrown: Boolean) {
    if (thrown) throw IllegalStateException()
}

fun box(): String {
    val caught = attempt<IllegalStateException> { fail(true) }
    val none = attempt<IllegalStateException> { fail(false) }
    return if (caught == "caught" && none == "none") "OK" else "fail:$caught:$none"
}
