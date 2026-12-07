package fixture

class Holder(private val base: Int) {
    private inline fun <reified T : Any> make(build: (Int) -> T): T = build(base)

    fun text(): String = make { "v=$it" }

    fun next(): Int = make { it + 1 }
}
