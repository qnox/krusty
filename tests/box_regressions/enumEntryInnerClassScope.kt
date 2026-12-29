// An inner class of an enum entry body sees the enum's members and every property of the entry,
// whether it is declared before or after the class. Its own and inherited members hide the
// entry's.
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
    },
    E2("d") {
        val first = "f"

        inner class In : Base() {
            val first = "OK"
            val second: String = "OK"
            fun read(): String = first + second + inherited
            fun inferred() = first + second + inherited
        }

        val second = 3
        val inherited = 4
        override fun x(): String = In().read() + In().inferred()
    },
    E3("e") {
        val v = "e"

        inner class In {
            val v = "i"

            inner class D {
                val q = v
                fun r() = v

                inner class E {
                    fun s(): String = v + constructed
                }
            }
        }

        override fun x(): String = In().D().q + In().D().r() + In().D().E().s()
    };

    val member = "m"
    abstract fun x(): String
}

fun box(): String {
    val result = En.E1.x()
    if (result != "bclmbclm") return result
    val own = En.E2.x()
    if (own != "OKOKiOKOKi") return own
    val deeper = En.E3.x()
    return if (deeper == "iiie") "OK" else deeper
}
