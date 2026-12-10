// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

package initialization

private class StaticFailure {
    companion {
        val value: String = throw IllegalStateException("static")
    }
}

private class CompanionFailure {
    companion {
        val before = "before"
    }

    companion object {
        init {
            throw AssertionError("companion")
        }
    }

    companion {
        val after = "after"
    }
}

private fun failureOf(read: () -> Any?): Throwable? {
    try {
        read()
    } catch (failure: Throwable) {
        return failure
    }
    return null
}

fun box(): String {
    val first = failureOf { StaticFailure.value }
    if (first?.let { it::class.simpleName } != "ExceptionInInitializerError") return "first: $first"
    if (first?.message != null || first?.cause?.message != "static") return "cause: $first"

    val second = failureOf { StaticFailure.value }
    if (second?.let { it::class.simpleName } != "NoClassDefFoundError") return "second: $second"
    if (second?.message != "Could not initialize class initialization.StaticFailure") return "message: $second"

    val error = failureOf { CompanionFailure.after }
    if (error !is AssertionError || error.message != "companion") return "error: $error"
    val repeat = failureOf { CompanionFailure.Companion }
    if (repeat?.let { it::class.simpleName } != "NoClassDefFoundError") return "repeat: $repeat"
    if (repeat?.message != "Could not initialize class initialization.CompanionFailure") return "message: $repeat"
    return "OK"
}
