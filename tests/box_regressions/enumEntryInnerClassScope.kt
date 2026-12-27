// An inner class of an enum entry body sees the enum's members and every property of the entry,
// whether it is declared before or after the class.
open class Base {
    val inherited = "i"
}

enum class En(val constructed: String) {
    E1("c") {
        val before = "b"

        inner class In {
            val own = before + constructed + later + member
            fun read() = own + before + constructed + later + member
        }

        val later = "l"
        override fun x() = In().read()
    };

    val member = "m"
    abstract fun x(): String
}

fun box(): String {
    val result = En.E1.x()
    return if (result == "bclmbclm") "OK" else result
}
