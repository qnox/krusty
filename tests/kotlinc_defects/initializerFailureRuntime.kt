// LANGUAGE: +CompanionBlocksAndExtensions

class Broken {
    companion {
        val value: String = error("class initialization")
    }
}

private fun access(): String = try {
    Broken.value
    "returned"
} catch (failure: Throwable) {
    failure::class.simpleName ?: "unnamed"
}

fun box(): String = access() + ";" + access()
