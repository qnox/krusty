// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks
interface I {
    companion {
        private fun prefix() = "O"
        private val seed = prefix()
        val first = seed
    }

    companion object {}

    companion {
        private fun suffix() = "K"
        val second = seed + suffix()
    }
}

fun box(): String = if (I.first == "O" && I.second == "OK") "OK" else "${I.first}:${I.second}"
