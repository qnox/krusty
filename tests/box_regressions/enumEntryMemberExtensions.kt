// An enum entry body declares member extensions, or overrides the enum's, and calls them from its
// own members and from an inner class.
enum class En {
    E1 {
        val String.doubled: String get() = this + this

        fun String.wrap(end: String): String = this + doubled + end

        // A property and a function of one name.
        val String.same: String get() = "p"
        fun String.same(): String = "f"

        fun <T> T.listed(): List<T> = listOf(this)

        private var seen = 0

        var Int.stored: Int
            get() = seen
            set(value) { seen = value + this }

        override fun Int.twice(): Int = this * 2

        override val Int.next: Int get() = this + 1

        inner class In {
            fun read(): String = "i".wrap("n") + 2.twice() + 2.next + "s".same + "s".same()
        }

        override fun x(): String {
            1.stored = 4
            val listed: List<String> = "l".listed()
            val inLambda: List<String> = listOf("a").map { it.doubled }
            return "O".doubled + "w".wrap("!") + listed + 5.twice() + 5.next + 1.stored +
                inLambda + In().read() + "s".same + "s".same()
        }
    };

    open fun Int.twice(): Int = 0
    abstract val Int.next: Int
    abstract fun x(): String
}

fun box(): String {
    val result = En.E1.x()
    return if (result == "OOwww![l]1065[aa]iiin43pfpf") "OK" else result
}
