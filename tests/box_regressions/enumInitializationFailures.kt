// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions

package initialization

private var entriesBuilt = 0

private fun recordEntry(): String {
    entriesBuilt++
    return "entry"
}

private enum class EnumStaticFailure(val tag: String) {
    ENTRY(recordEntry());

    companion {
        val before: String = throw IllegalStateException("enum static")
    }

    companion object
}

private enum class EnumCompanionFailure(val tag: String) {
    ENTRY(recordEntry());

    companion {
        val before = "before"
    }

    companion object {
        init {
            throw AssertionError("enum companion")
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
    val first = failureOf { EnumStaticFailure.ENTRY }
    if (first?.let { it::class.simpleName } != "ExceptionInInitializerError") return "first: $first"
    if (first?.cause?.message != "enum static") return "cause: $first"
    if (entriesBuilt != 1) return "entries after first: $entriesBuilt"
    val repeat = failureOf { EnumStaticFailure.ENTRY }
    if (repeat?.let { it::class.simpleName } != "NoClassDefFoundError") return "repeat: $repeat"
    if (entriesBuilt != 1) return "entries repeated: $entriesBuilt"

    val error = failureOf { EnumCompanionFailure.ENTRY }
    if (error !is AssertionError || error.message != "enum companion") return "error: $error"
    if (entriesBuilt != 2) return "entries after companion: $entriesBuilt"
    val companion = failureOf { EnumCompanionFailure.Companion }
    if (companion?.let { it::class.simpleName } != "NoClassDefFoundError") return "companion repeat: $companion"
    if (entriesBuilt != 2) return "companion rebuilt: $entriesBuilt"
    return "OK"
}
