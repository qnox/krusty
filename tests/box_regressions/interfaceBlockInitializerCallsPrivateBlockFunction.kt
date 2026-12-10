// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +CompanionBlocks +CompanionExtensions
interface I {
    companion {
        private fun make() = "OK"
        val value: String = make()
    }
}

fun box(): String = I.value
