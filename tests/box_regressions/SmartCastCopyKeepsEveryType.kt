// A `val` copied from a value that smart casts proved to have two types has both of them.
interface Named {
    val name: String
}

interface Sized {
    val size: Int
}

class Both(override val name: String, override val size: Int) : Named, Sized

fun direct(x: Any): String {
    if (x is Named && x is Sized) {
        val t = x
        return t.name + t.size
    }
    return "no"
}

fun lambda(x: Any): String {
    if (x is Named && x is Sized) {
        val t = x
        val read = { t.name + t.size }
        return read()
    }
    return "no"
}

fun localFunction(x: Any): String {
    if (x is Named && x is Sized) {
        val t = x
        fun read() = t.name + t.size
        return read()
    }
    return "no"
}

fun anonymous(x: Any): String {
    if (x is Named && x is Sized) {
        val t = x
        return object {
            fun read() = t.name + t.size
        }.read()
    }
    return "no"
}

fun declared(x: Any): String {
    if (x is Named && x is Sized) {
        class Reader {
            fun read(): String = x.name + x.size
        }
        return Reader().read()
    }
    return "no"
}

fun inferred(x: Any): String {
    if (x is Named && x is Sized) {
        class Reader {
            val name = x.name

            fun read() = name + x.size
        }
        return Reader().read()
    }
    return "no"
}

fun copyOfCopy(x: Any): String {
    if (x is Named && x is Sized) {
        val t = x
        val u = t
        return u.name + u.size
    }
    return "no"
}

fun box(): String {
    val value = Both("a", 1)
    val results = direct(value) + lambda(value) + localFunction(value) + anonymous(value) +
        declared(value) + inferred(value) + copyOfCopy(value)
    return if (results == "a1a1a1a1a1a1a1") "OK" else results
}
