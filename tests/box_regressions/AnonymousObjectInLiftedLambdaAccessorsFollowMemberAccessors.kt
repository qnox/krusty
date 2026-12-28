// An anonymous object a lambda constructs is visited with the lambda kotlinc lifts into the class,
// after the class's other members: the accessors it needs follow those another member's object
// asks for, even though the lambda is written first.
class Owner(private val first: Int, private val second: Int) {
    fun lifted(): () -> Any = {
        object : Any() {
            override fun toString() = first.toString()
        }
    }

    fun direct(): Any = object : Any() {
        override fun toString() = second.toString()
    }
}

// A lambda that only constructs a class declared elsewhere does not move that class's accessors.
class Builder(private val first: Int, private val second: Int) {
    inner class Early {
        override fun toString() = first.toString()
    }

    fun lifted(): () -> Any = { Early() }

    fun direct(): Any = object : Any() {
        override fun toString() = second.toString()
    }
}

fun box(): String {
    val owner = Owner(1, 2)
    val text = owner.lifted()().toString() + owner.direct().toString()
    if (text != "12") return "Fail: $text"
    val builder = Builder(3, 4)
    val built = builder.lifted()().toString() + builder.direct().toString()
    return if (built == "34") "OK" else "Fail: $built"
}
