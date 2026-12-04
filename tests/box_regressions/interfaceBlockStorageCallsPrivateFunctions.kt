// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks
interface I {
    companion {
        private fun prefix() = "O"
        val first = prefix()
    }

    companion object {}

    companion {
        private fun suffix() = "K"
        val second = suffix()
    }
}

fun box(): String = I.first + I.second
