// TARGET_BACKEND: JVM_IR, NATIVE
// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")

private class StaticFailure {
    companion {
        val value: String = throw IllegalStateException("static")
    }
}

fun box(): String {
    try {
        return StaticFailure.value
    } catch (failure: ExceptionInInitializerError) {
        if (failure.cause?.message != "static") return "cause: ${failure.cause}"
    }

    return try {
        StaticFailure.value
    } catch (failure: NoClassDefFoundError) {
        if (failure.message == "Could not initialize class StaticFailure") "OK" else failure.toString()
    }
}
