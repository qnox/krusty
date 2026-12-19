// MODULE: lib
open class Base {
    var flag: Boolean = false

    fun flip(next: Boolean): Base {
        flag = next
        return this
    }
}

fun makeBase(next: Boolean): Base {
    val res = object : Base() {
        override fun toString() = if (flag) "OK" else "BAD"
    }
    res.flag = !next
    return res.flip(next)
}

// MODULE: main(lib)
fun box(): String = makeBase(true).toString()
