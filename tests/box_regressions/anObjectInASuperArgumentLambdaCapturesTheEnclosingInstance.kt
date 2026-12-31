// WITH_STDLIB

interface Reader {
    fun read(): String
}

fun <T> build(block: () -> T): T = block()

open class Holder(val reader: Reader)

open class TextHolder(val text: String)

open class OuterHolder(val holder: Holder)

class Host {
    val image = "i"

    inner class Inner {
        fun direct(): String = object : TextHolder(build { image }) {}.text

        fun nested(): String = object : Holder(build {
            object : Reader {
                override fun read(): String = image
            }
        }) {}.reader.read()
    }

    fun read(): String {
        val property = object : Holder(build {
            object : Reader {
                val field = image
                override fun read(): String = field
            }
        }) {}
        val explicit = object : Holder(build {
            object : Reader {
                override fun read(): String = this@Host.image
            }
        }) {}
        val nested = object : Holder(build {
            build {
                object : Reader {
                    override fun read(): String = image
                }
            }
        }) {}
        return property.reader.read() + explicit.reader.read() + nested.reader.read()
    }

    fun nestedSuper(): String =
        object : OuterHolder(build {
            object : Holder(build {
                object : Reader {
                    override fun read(): String = image
                }
            }) {}
        }) {}.holder.reader.read()

    fun outerAlsoCaptures(): String {
        val outer = object : Holder(build {
            object : Reader {
                override fun read(): String = image
            }
        }) {
            fun own() = image
        }
        return outer.reader.read() + outer.own()
    }
}

fun String.extension(): String {
    val holder = object : Holder(build {
        object : Reader {
            override fun read(): String = length.toString()
        }
    }) {}
    return holder.reader.read()
}

fun box(): String {
    val host = Host()
    val got = host.read() +
        host.Inner().direct() +
        host.Inner().nested() +
        host.nestedSuper() +
        host.outerAlsoCaptures() +
        "abc".extension()
    return if (got == "iiiiiiii3") "OK" else "fail: $got"
}
