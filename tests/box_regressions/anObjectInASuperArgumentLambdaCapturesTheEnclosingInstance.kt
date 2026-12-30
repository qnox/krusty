// WITH_STDLIB

interface Reader {
    fun read(): String
}

fun <T> build(block: () -> T): T = block()

open class Holder(val reader: Reader)

class Host {
    val image = "i"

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
    val got = Host().read() + "abc".extension()
    return if (got == "iii3") "OK" else "fail: $got"
}
